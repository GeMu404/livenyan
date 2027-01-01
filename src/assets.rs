//! Caché de recursos con pool de hilos: audio y LSB en segundo plano.
//! Los píxeles de imagen los decodifica el almacén de present; aquí solo quedan
//! las duraciones de frame que el reloj del VM necesita sin armar otra RGBA.

use crate::archive::GameData;
use crate::gal;
use crate::lsb::Lsb;
use crossbeam_channel::{Receiver, Sender, unbounded};
use std::collections::HashMap;
use std::io::Cursor;
use std::mem::size_of;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Instant;

/// PCM entrelazado i16.
#[derive(Debug)]
pub struct Pcm {
    pub rate: u32,
    pub channels: u16,
    pub samples: Vec<i16>,
}

#[derive(Clone)]
pub enum Asset {
    Image(Arc<gal::Image>),
    Sound(Arc<Pcm>),
    Script { script: Arc<Lsb>, bytes: usize },
    Bytes(Arc<Vec<u8>>),
    Failed(Arc<str>),
}

impl Asset {
    fn bytes(&self) -> usize {
        match self {
            Asset::Image(i) => i.resident_bytes(),
            Asset::Sound(p) => p.samples.len() * 2,
            Asset::Script { bytes, .. } => *bytes,
            Asset::Bytes(b) => b.len(),
            Asset::Failed(_) => 0,
        }
    }
}

fn script_heap_bytes(script: &Lsb) -> usize {
    fn string_bytes(value: &String) -> usize {
        value.capacity()
    }

    fn parser_bytes(parser: &crate::lsb::LiveParser) -> usize {
        parser
            .entries
            .capacity()
            .saturating_mul(size_of::<crate::lsb::OpeData>())
            .saturating_add(parser.entries.iter().fold(0usize, |bytes, entry| {
                bytes
                    .saturating_add(string_bytes(&entry.name))
                    .saturating_add(
                        entry
                            .operands
                            .capacity()
                            .saturating_mul(size_of::<crate::lsb::Param>()),
                    )
                    .saturating_add(entry.operands.iter().fold(0usize, |bytes, operand| {
                        match operand {
                            crate::lsb::Param::Var(value) | crate::lsb::Param::Str(value) => {
                                bytes.saturating_add(string_bytes(value))
                            }
                            _ => bytes,
                        }
                    }))
            }))
    }

    fn text_bytes(text: &crate::lsb::TpWord) -> usize {
        text.decorators
            .capacity()
            .saturating_mul(size_of::<crate::lsb::tpword::Decorator>())
            .saturating_add(text.decorators.iter().fold(0usize, |bytes, decorator| {
                bytes.saturating_add(string_bytes(&decorator.ruby))
            }))
            .saturating_add(
                text.conditions
                    .capacity()
                    .saturating_mul(size_of::<String>()),
            )
            .saturating_add(text.conditions.iter().fold(0usize, |bytes, value| {
                bytes.saturating_add(string_bytes(value))
            }))
            .saturating_add(text.links.capacity().saturating_mul(size_of::<String>()))
            .saturating_add(text.links.iter().fold(0usize, |bytes, value| {
                bytes.saturating_add(string_bytes(value))
            }))
            .saturating_add(
                text.body
                    .capacity()
                    .saturating_mul(size_of::<crate::lsb::tpword::Glyph>()),
            )
            .saturating_add(text.body.iter().fold(0usize, |bytes, glyph| {
                let value = match glyph {
                    crate::lsb::tpword::Glyph::Char { ch, .. } => string_bytes(ch),
                    crate::lsb::tpword::Glyph::Event { event } => string_bytes(event),
                    crate::lsb::tpword::Glyph::Var { name, .. } => string_bytes(name),
                    crate::lsb::tpword::Glyph::Img { src, .. } => string_bytes(src),
                    _ => 0,
                };
                bytes.saturating_add(value)
            }))
    }

    fn field_bytes(field: &crate::lsb::Field) -> usize {
        match field {
            crate::lsb::Field::Expr(parser) => parser_bytes(parser),
            crate::lsb::Field::Exprs(parsers) => parsers
                .capacity()
                .saturating_mul(size_of::<crate::lsb::LiveParser>())
                .saturating_add(parsers.iter().fold(0usize, |bytes, parser| {
                    bytes.saturating_add(parser_bytes(parser))
                })),
            crate::lsb::Field::Str(value) => string_bytes(value),
            crate::lsb::Field::Page(page) => string_bytes(&page.page),
            crate::lsb::Field::Text(text) => text_bytes(text),
            crate::lsb::Field::Props(props) => props
                .capacity()
                .saturating_mul(size_of::<(u8, crate::lsb::LiveParser)>())
                .saturating_add(props.iter().fold(0usize, |bytes, (_, parser)| {
                    bytes.saturating_add(parser_bytes(parser))
                })),
            crate::lsb::Field::U32(_) | crate::lsb::Field::Byte(_) => 0,
        }
    }

    size_of::<Lsb>()
        .saturating_add(string_bytes(&script.name))
        .saturating_add(
            script
                .command_params
                .capacity()
                .saturating_mul(size_of::<Vec<u8>>()),
        )
        .saturating_add(script.command_params.iter().fold(0usize, |bytes, params| {
            bytes.saturating_add(params.capacity())
        }))
        .saturating_add(
            script
                .commands
                .capacity()
                .saturating_mul(size_of::<crate::lsb::Command>()),
        )
        .saturating_add(script.commands.iter().fold(0usize, |bytes, command| {
            bytes
                .saturating_add(
                    command
                        .fields
                        .capacity()
                        .saturating_mul(size_of::<(&'static str, crate::lsb::Field)>()),
                )
                .saturating_add(command.fields.iter().fold(0usize, |bytes, (_, field)| {
                    bytes.saturating_add(field_bytes(field))
                }))
        }))
}

enum Slot {
    Pending,
    Ready(Asset, u64),
}

#[derive(Default)]
pub struct Stats {
    pub decoded: AtomicUsize,
    pub decode_us: AtomicUsize,
    pub prefetch_hits: AtomicUsize,
    pub sync_loads: AtomicUsize,
}

struct Shared {
    data: Arc<GameData>,
    slots: Mutex<(HashMap<String, Slot>, u64, usize)>, // (slots, reloj LRU, bytes)
    delays: Mutex<HashMap<String, Vec<u32>>>,
    delay_pending: Mutex<std::collections::HashSet<String>>,
    cv: Condvar,
    stats: Stats,
    cap_bytes: usize,
}

pub struct Assets {
    sh: Arc<Shared>,
    urgent: Sender<String>,
    prefetch: Sender<String>,
}

pub const IMAGE_EXTS: &[&str] = &[".gal", ".png", ".jpg", ".bmp"];
pub const SOUND_EXTS: &[&str] = &[".ogg", ".wav", ".mid", ".midi"];
pub const ALL_EXTS: &[&str] = &[
    ".gal", ".png", ".jpg", ".bmp", ".ogg", ".wav", ".mid", ".midi", ".lsb",
];

fn ext(name: &str) -> String {
    name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()
}

fn is_streamed_video(name: &str) -> bool {
    matches!(ext(name).as_str(), "mp4" | "wmv")
}

pub fn decode(data: &GameData, name: &str) -> Asset {
    let raw = match data.read(name) {
        Ok(r) => r,
        Err(e) => return Asset::Failed(e.to_string().into()),
    };
    let fail = |e: String| Asset::Failed(format!("{name}: {e}").into());
    match ext(name).as_str() {
        "gal" | "png" | "jpg" | "jpeg" | "bmp" => {
            log::debug!("decoding image {name} ({} bytes)", raw.len());
            match if raw.starts_with(b"Gale") {
                gal::decode_runtime(&raw)
            } else {
                gal::decode_any(&raw)
            } {
                Ok(i) => {
                    log::debug!(
                        "decoded image {name}: {}x{}, {} frame(s), delays {:?}",
                        i.w,
                        i.h,
                        i.frame_count(),
                        i.delays
                    );
                    Asset::Image(Arc::new(i))
                }
                Err(e) => fail(e.to_string()),
            }
        }
        "wav" => decode_wav(&raw)
            .map(|p| Asset::Sound(Arc::new(p)))
            .unwrap_or_else(fail),
        "ogg" => decode_ogg(&raw)
            .map(|p| Asset::Sound(Arc::new(p)))
            .unwrap_or_else(fail),
        "mid" | "midi" => crate::midi::decode(&raw)
            .map(|p| Asset::Sound(Arc::new(p)))
            .unwrap_or_else(fail),
        "lsb" => match Lsb::parse(name, &raw) {
            Ok(l) => {
                let bytes = script_heap_bytes(&l);
                Asset::Script {
                    script: Arc::new(l),
                    bytes,
                }
            }
            Err(e) => fail(e.0),
        },
        _ => Asset::Bytes(Arc::new(raw)),
    }
}

fn decode_wav(d: &[u8]) -> Result<Pcm, String> {
    let r = hound::WavReader::new(Cursor::new(d)).map_err(|e| e.to_string())?;
    let spec = r.spec();
    let samples: Vec<i16> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Int, 8) => r
            .into_samples::<i8>()
            .map(|s| s.map(|sample| (sample as i16) << 8))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        (hound::SampleFormat::Int, 16) => r
            .into_samples::<i16>()
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        (hound::SampleFormat::Int, b) => r
            .into_samples::<i32>()
            .map(|s| s.map(|sample| (sample >> (b - 16)) as i16))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
        (hound::SampleFormat::Float, _) => r
            .into_samples::<f32>()
            .map(|s| s.map(|sample| (sample.clamp(-1.0, 1.0) * 32767.0) as i16))
            .collect::<Result<_, _>>()
            .map_err(|e| e.to_string())?,
    };
    Ok(Pcm {
        rate: spec.sample_rate,
        channels: spec.channels,
        samples,
    })
}

fn decode_ogg(d: &[u8]) -> Result<Pcm, String> {
    let mut r =
        lewton::inside_ogg::OggStreamReader::new(Cursor::new(d)).map_err(|e| e.to_string())?;
    let rate = r.ident_hdr.audio_sample_rate;
    let channels = r.ident_hdr.audio_channels as u16;
    let mut samples = Vec::new();
    while let Some(p) = r.read_dec_packet_itl().map_err(|e| e.to_string())? {
        samples.extend_from_slice(&p);
    }
    Ok(Pcm {
        rate,
        channels,
        samples,
    })
}

impl Assets {
    pub fn new(data: Arc<GameData>, threads: usize, cache_mb: usize) -> Self {
        let sh = Arc::new(Shared {
            data,
            slots: Mutex::new((HashMap::new(), 0, 0)),
            delays: Mutex::new(HashMap::new()),
            delay_pending: Mutex::new(std::collections::HashSet::new()),
            cv: Condvar::new(),
            stats: Stats::default(),
            cap_bytes: cache_mb * 1024 * 1024,
        });
        let (utx, urx) = unbounded::<String>();
        let (ptx, prx) = unbounded::<String>();
        for i in 0..threads.max(1) {
            let sh = sh.clone();
            let (urx, prx): (Receiver<String>, Receiver<String>) = (urx.clone(), prx.clone());
            std::thread::Builder::new()
                .name(format!("livenyan-dec{i}"))
                .spawn(move || worker(sh, urx, prx))
                .expect("spawn decoder");
        }
        Self {
            sh,
            urgent: utx,
            prefetch: ptx,
        }
    }

    pub fn data(&self) -> &Arc<GameData> {
        &self.sh.data
    }

    pub fn stats(&self) -> &Stats {
        &self.sh.stats
    }

    pub fn cache_usage(&self) -> (usize, usize) {
        let slots = self.sh.slots.lock().unwrap();
        (slots.2, self.sh.cap_bytes)
    }

    fn enqueue(&self, name: &str, urgent: bool) {
        if is_streamed_video(name) {
            return;
        }
        // Un GAL/PNG lo decodifica el store. Pedirlo aquí duplicaba la RGBA.
        if is_image(name) {
            self.request_delays(name);
            return;
        }
        let mut g = self.sh.slots.lock().unwrap();
        if g.0.contains_key(name) {
            return;
        }
        g.0.insert(name.to_string(), Slot::Pending);
        drop(g);
        let _ = if urgent {
            self.urgent.send(name.to_string())
        } else {
            self.prefetch.send(name.to_string())
        };
    }

    fn request_delays(&self, name: &str) {
        if self.sh.delays.lock().unwrap().contains_key(name) {
            return;
        }
        let mut pending = self.sh.delay_pending.lock().unwrap();
        if !pending.insert(name.to_string()) {
            return;
        }
        drop(pending);
        let _ = self.urgent.send(name.to_string());
    }

    /// Duraciones ya leídas. `None` mientras el worker todavía no terminó.
    pub fn image_delays(&self, name: &str) -> Option<Vec<u32>> {
        if let Some(delays) = self.sh.delays.lock().unwrap().get(name) {
            return Some(delays.clone());
        }
        self.request_delays(name);
        None
    }

    /// El store ya decodificó la imagen: el reloj usa esas duraciones y no relee el archivo.
    pub fn note_image_delays(&self, name: &str, delays: Vec<u32>) {
        let mut cache = self.sh.delays.lock().unwrap();
        cache.entry(name.to_string()).or_insert(delays);
    }

    /// Pide decodificar en segundo plano (no bloquea). `name` debe ser canónico.
    pub fn prefetch(&self, name: &str) {
        self.enqueue(name, false);
    }

    /// Igual que prefetch pero con prioridad.
    pub fn request(&self, name: &str) {
        self.enqueue(name, true);
    }

    /// Devuelve el recurso si ya está listo (no bloquea).
    pub fn try_get(&self, name: &str) -> Option<Asset> {
        let mut g = self.sh.slots.lock().unwrap();
        g.1 += 1;
        let clock = g.1;
        match g.0.get_mut(name) {
            Some(Slot::Ready(a, t)) => {
                *t = clock;
                Some(a.clone())
            }
            Some(Slot::Pending) => None,
            None => {
                drop(g);
                self.request(name);
                None
            }
        }
    }

    /// Obtiene el recurso; si nadie lo está decodificando lo decodifica en este hilo.
    pub fn get(&self, name: &str) -> Asset {
        if is_streamed_video(name) {
            self.sh.stats.sync_loads.fetch_add(1, Ordering::Relaxed);
            return timed_decode(&self.sh, name);
        }
        let mut g = self.sh.slots.lock().unwrap();
        loop {
            g.1 += 1;
            let clock = g.1;
            match g.0.get_mut(name) {
                Some(Slot::Ready(a, t)) => {
                    *t = clock;
                    self.sh.stats.prefetch_hits.fetch_add(1, Ordering::Relaxed);
                    return a.clone();
                }
                Some(Slot::Pending) => {
                    g = self.sh.cv.wait(g).unwrap();
                }
                None => {
                    g.0.insert(name.to_string(), Slot::Pending);
                    drop(g);
                    self.sh.stats.sync_loads.fetch_add(1, Ordering::Relaxed);
                    let a = timed_decode(&self.sh, name);
                    store(&self.sh, name, a.clone());
                    return a;
                }
            }
        }
    }

    pub fn script(&self, name: &str) -> Option<Arc<Lsb>> {
        match self.get(name) {
            Asset::Script { script, .. } => Some(script),
            Asset::Failed(e) => {
                log::error!("{e}");
                None
            }
            _ => None,
        }
    }
}

fn timed_decode(sh: &Shared, name: &str) -> Asset {
    let t = Instant::now();
    let a = decode(&sh.data, name);
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    sh.stats.decoded.fetch_add(1, Ordering::Relaxed);
    sh.stats
        .decode_us
        .fetch_add(t.elapsed().as_micros() as usize, Ordering::Relaxed);
    match &a {
        Asset::Failed(e) => log::warn!("decode failed: {e}"),
        Asset::Script { script, .. } => log::info!(
            "load script {name}: {} commands in {ms:.1} ms",
            script.commands.len()
        ),
        Asset::Image(image) => log::info!(
            "load image {name}: {}x{}, {} frame(s) in {ms:.1} ms",
            image.w,
            image.h,
            image.frame_count()
        ),
        Asset::Sound(pcm) => log::info!(
            "load sound {name}: {} Hz, {} ch, {} samples in {ms:.1} ms",
            pcm.rate,
            pcm.channels,
            pcm.samples.len()
        ),
        Asset::Bytes(bytes) => {
            log::info!("load resource {name}: {} bytes in {ms:.1} ms", bytes.len())
        }
    }
    a
}

fn is_image(name: &str) -> bool {
    matches!(ext(name).as_str(), "gal" | "png" | "jpg" | "jpeg" | "bmp")
}

fn store(sh: &Shared, name: &str, a: Asset) {
    let mut g = sh.slots.lock().unwrap();
    g.1 += 1;
    let clock = g.1;
    g.2 += a.bytes();
    g.0.insert(name.to_string(), Slot::Ready(a, clock));
    // Expulsión LRU aproximada; las referencias activas sobreviven mediante Arc.
    if g.2 > sh.cap_bytes {
        let mut v: Vec<(u64, String, usize)> =
            g.0.iter()
                .filter_map(|(k, s)| match s {
                    Slot::Ready(a, t) => Some((*t, k.clone(), a.bytes())),
                    _ => None,
                })
                .collect();
        v.sort();
        for (_, k, b) in v {
            if g.2 <= sh.cap_bytes * 3 / 4 {
                break;
            }
            g.0.remove(&k);
            g.2 -= b;
        }
    }
    drop(g);
    sh.cv.notify_all();
}

fn worker(sh: Arc<Shared>, urgent: Receiver<String>, prefetch: Receiver<String>) {
    loop {
        let name = match urgent.try_recv() {
            Ok(n) => n,
            Err(_) => crossbeam_channel::select! {
                recv(urgent) -> n => match n { Ok(n) => n, Err(_) => return },
                recv(prefetch) -> n => match n { Ok(n) => n, Err(_) => return },
            },
        };
        if is_image(&name) {
            let delays = sh
                .data
                .read(&name)
                .map(|raw| gal::peek_delays(&raw).unwrap_or_default())
                .unwrap_or_default();
            sh.delays
                .lock()
                .unwrap()
                .entry(name.clone())
                .or_insert(delays);
            sh.delay_pending.lock().unwrap().remove(&name);
            continue;
        }
        let a = timed_decode(&sh, &name);
        store(&sh, &name, a.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_assets_are_never_queued_or_cached() {
        let p =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
        let data = GameData::open(&p).unwrap();
        let assets = Assets::new(data, 1, 64);

        assets.prefetch("missing.wmv");
        assets.request("missing.WMV");
        assert!(assets.sh.slots.lock().unwrap().0.is_empty());

        assert!(matches!(assets.get("missing.wmv"), Asset::Failed(_)));
        assert!(assets.sh.slots.lock().unwrap().0.is_empty());
    }

    #[test]
    fn parsed_scripts_are_accounted_and_evicted_by_lru() {
        let p =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
        let data = GameData::open(&p).unwrap();
        let assets = Assets::new(data, 1, 0);

        let Asset::Script { script, bytes } = assets.get("sub.lsb") else {
            panic!("expected parsed script");
        };
        assert!(!script.commands.is_empty());
        assert!(bytes >= size_of::<Lsb>());
        assert_eq!(assets.cache_usage(), (0, 0));
    }

    #[test]
    fn image_decode_gate_only_matches_image_assets() {
        for name in [
            "scene.GAL",
            "button.png",
            "photo.jpeg",
            "map.bmp",
            "portrait.jpg",
        ] {
            assert!(is_image(name), "{name}");
        }
        for name in ["voice.ogg", "music.wav", "script.lsb", "data.bin"] {
            assert!(!is_image(name), "{name}");
        }
    }

    #[test]
    fn image_bytes_include_all_animation_frames() {
        let image = gal::Image::packed(
            2,
            2,
            vec![0; 16],
            vec![vec![0; 16], vec![0; 16]],
            vec![100, 100, 100],
        );

        assert_eq!(Asset::Image(Arc::new(image)).bytes(), 48);
    }

    #[test]
    fn wav_decode_rejects_truncated_samples() {
        let mut buffer = Cursor::new(Vec::new());
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: 22_050,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::new(&mut buffer, spec).unwrap();
        writer.write_sample(123_i16).unwrap();
        writer.finalize().unwrap();
        let mut wav = buffer.into_inner();
        wav.pop();

        assert!(decode_wav(&wav).is_err());
    }

    #[test]
    fn pool_decodes() {
        let p =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
        let data = GameData::open(&p).unwrap();
        let a = Assets::new(data, 2, 64);
        a.prefetch("bg.gal");
        a.prefetch("se.wav");
        assert!(matches!(a.get("bg.gal"), Asset::Image(_)));
        match a.get("se.wav") {
            Asset::Sound(p) => assert_eq!((p.rate, p.channels, p.samples.len()), (22050, 1, 2205)),
            _ => panic!("wav"),
        }
        assert!(a.script("sub.lsb").is_some());
    }

    #[test]
    fn image_prefetch_reads_delays_without_caching_pixels() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evt10");
        let data = GameData::open(&p).unwrap();
        let a = Assets::new(data, 1, 64);
        a.prefetch("anim.gal");
        let start = Instant::now();
        let delays = loop {
            if let Some(delays) = a.image_delays("anim.gal") {
                break delays;
            }
            assert!(start.elapsed().as_millis() < 2000, "delays de anim.gal");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        assert_eq!(delays, vec![67, 233, 67]);
        assert_eq!(a.cache_usage().0, 0);
        assert!(a.try_get("anim.gal").is_none());
    }

    /// El caché (ruta del renderer) decodifica TODOS los frames de un GAL animado, con las
    /// duraciones de la cabecera de frame (mismo decodificador que --gal-stats/--info).
    #[test]
    fn pool_decodes_all_gal_frames() {
        let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evt10");
        let data = GameData::open(&p).unwrap();
        let raw = data.read("anim.gal").unwrap();
        let a = Assets::new(data, 2, 64);
        match a.get("anim.gal") {
            Asset::Image(img) => {
                assert_eq!(img.extra_len(), 2);
                assert_eq!(img.delays, vec![67, 233, 67]);
                assert_eq!(&img.copy_frame(2).unwrap()[0..4], &[0, 255, 0, 255]);
                let direct = crate::gal::decode(&raw).unwrap();
                assert_eq!(
                    (direct.extra_len(), &direct.delays),
                    (img.extra_len(), &img.delays)
                );
            }
            _ => panic!("anim.gal"),
        }
        assert!(crate::gal::quick_class(&raw).starts_with("ok (3 frames"));
    }
}

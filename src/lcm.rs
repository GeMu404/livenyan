//! Lector y muestreo de pistas de imagen, texto y sonido de LiveCinema 108-113.

use encoding_rs::SHIFT_JIS;

const MAX_BYTES: usize = 1024 * 1024;
const MAX_CLIPS: usize = 4096;
const MAX_FRAMES: u32 = 216_000;

#[derive(Debug, Clone)]
pub struct Movie {
    pub width: u32,
    pub height: u32,
    pub duration_frames: u32,
    pub clips: Vec<Track>,
}

#[derive(Debug, Clone)]
pub struct Track {
    pub previous: Option<usize>,
    pub start: u32,
    pub duration: u32,
    pub order: i32,
    /// Punto de anclaje en píxeles de la fuente (centro de escala/rotación).
    /// Posición del track = dónde cae este pivot en el lienzo del cinema.
    pub pivot: [i32; 2],
    pub position_start: [i32; 2],
    pub position_end: [i32; 2],
    pub position_curve: [u8; 2],
    pub scale_x: [f64; 2],
    pub scale_y: [f64; 2],
    pub scale_curve: [u8; 2],
    pub opacity_start: i32,
    pub opacity_end: i32,
    /// Rotación en grados. Pista livemaker_player `lcm.md` / `cinema.md`:
    /// el cinema usa grados, no el 256 del host. **no confirmado** en el manual.
    pub angle: [f64; 2],
    pub angle_curve: u8,
    /// Origen y tamaño del recorte de fuente. Ancho o alto ≤ 0: sin recorte
    /// (pista `cinema.md`). El manual no describe el LCM.
    pub clip_origin: [[i32; 2]; 2],
    pub clip_size: [[i32; 2]; 2],
    pub clip_curve: [u8; 2],
    /// Campo de tiempo del clip, leído del LCM y aún no usado por el reloj.
    pub period: u32,
    pub flags: [bool; 3],
    /// Nombre del clip. v113 lo guarda tras la cabecera común; 108–112 queda vacío.
    /// `script.html`: Get/SetCinemaProp piden ese nombre.
    pub name: String,
    pub content: TrackContent,
}

#[derive(Debug, Clone)]
pub enum TrackContent {
    Image(String),
    Text {
        value: String,
        font_height: u32,
        font_style: i32,
        color: i32,
    },
    Opaque,
    /// Pista de sonido: fuente y envolvente. El volumen de disco en 108–112 ya está en 0–1000.
    Sound {
        source: String,
        volume_start: i32,
        volume_end: i32,
        pan_start: i32,
        pan_end: i32,
    },
}

/// Disparo de una pista de sonido al cruzar su frame de inicio.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundCue {
    pub index: usize,
    pub source: String,
    pub volume: i32,
    pub pan: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sprite {
    pub media: String,
    pub x: f32,
    pub y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub alpha: u8,
    pub angle_deg: f32,
    pub flip_h: bool,
    pub flip_v: bool,
    pub pivot: [f32; 2],
    /// Recorte de fuente `(left, top, width, height)`, o `None` si no hay.
    pub clip: Option<(f32, f32, f32, f32)>,
    /// Tiempo dentro de este clip, en ms. El GAL usa sus propias duraciones
    /// a partir de aquí, no el reloj del menú ni el del resto de la escena.
    pub shown_ms: f64,
}

struct ActiveTrack<'a> {
    index: usize,
    track: &'a Track,
    x: i32,
    y: i32,
    alpha: u8,
    scale_x: f64,
    scale_y: f64,
    angle: f64,
    clip: Option<(f32, f32, f32, f32)>,
    shown_ms: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TextSprite {
    pub value: String,
    pub x: f32,
    pub y: f32,
    pub alpha: u8,
    pub font_height: u32,
    pub font_style: i32,
    pub color: i32,
}

struct Reader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], String> {
        let end = self.offset.checked_add(len).ok_or("LCM offset overflow")?;
        let bytes = self.bytes.get(self.offset..end).ok_or_else(|| {
            format!(
                "truncated LCM at byte {} (need {len}, file has {})",
                self.offset,
                self.bytes.len()
            )
        })?;
        self.offset = end;
        Ok(bytes)
    }

    fn int(&mut self) -> Result<i32, String> {
        Ok(i32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn real(&mut self) -> Result<f64, String> {
        let value = f64::from_le_bytes(self.take(8)?.try_into().unwrap());
        if !value.is_finite() || value.abs() > 65_536.0 {
            return Err("invalid LCM transform value".into());
        }
        Ok(value)
    }

    fn point(&mut self) -> Result<[i32; 2], String> {
        Ok([self.int()?, self.int()?])
    }

    fn flag(&mut self) -> Result<bool, String> {
        match self.take(1)?[0] {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err("invalid LCM flag".into()),
        }
    }

    fn curve(&mut self) -> Result<u8, String> {
        let offset = self.offset;
        let value = self.take(1)?[0];
        if value > 2 {
            return Err(format!(
                "unsupported LCM interpolation curve {value} at byte {offset}"
            ));
        }
        Ok(value)
    }

    fn media(&mut self) -> Result<String, String> {
        let value = self.string()?;
        if value.contains(':') || value.starts_with(['/', '\\']) {
            return Err("invalid LCM media path".into());
        }
        Ok(value.replace('/', "\\"))
    }

    fn string(&mut self) -> Result<String, String> {
        let offset = self.offset;
        let len = self.int()?;
        if !(0..=4096).contains(&len) {
            return Err(format!(
                "invalid LCM string length {len} at offset {offset}"
            ));
        }
        let (value, errors) = SHIFT_JIS.decode_without_bom_handling(self.take(len as usize)?);
        if errors || value.contains('\0') {
            return Err("invalid LCM text encoding".into());
        }
        Ok(value.into_owned())
    }
}

fn common_header(
    bytes: &[u8],
    at: usize,
    index: usize,
    version: u32,
    tracks: &[Track],
    count: usize,
) -> bool {
    let Some(header) = bytes.get(at..at + 28) else {
        return false;
    };
    let kind = header[0];
    let is_text = kind == 1;
    let is_sound = kind == 4;
    if kind != 0 && !is_text && !is_sound {
        return false;
    }
    let int_at = |offset: usize| i32::from_le_bytes(header[offset..offset + 4].try_into().unwrap());
    let previous = int_at(1);
    let duration = int_at(5);
    let start = int_at(13);
    let period = int_at(17);
    if previous < -1
        || previous >= count as i32
        || previous == index as i32
        || !(1..=MAX_FRAMES as i32).contains(&duration)
        || !(0..=MAX_FRAMES as i32).contains(&start)
        || !(0..=MAX_FRAMES as i32).contains(&period)
        || header[25..28].iter().any(|flag| *flag != 0)
    {
        return false;
    }
    let _ = tracks;
    let mut payload = match at.checked_add(28) {
        Some(payload) => payload,
        None => return false,
    };
    if version >= 113 {
        let Some(length_bytes) = bytes.get(payload..payload + 4) else {
            return false;
        };
        let length = i32::from_le_bytes(length_bytes.try_into().unwrap());
        if !(0..=4096).contains(&length) {
            return false;
        }
        payload = match payload.checked_add(4 + length as usize) {
            Some(payload) => payload,
            None => return false,
        };
    }
    if !is_sound {
        payload = match payload.checked_add(if version < 112 { 111 } else { 135 }) {
            Some(payload) => payload,
            None => return false,
        };
    }
    let Some(length_bytes) = bytes.get(payload..payload + 4) else {
        return false;
    };
    let length = i32::from_le_bytes(length_bytes.try_into().unwrap());
    if !(0..=4096).contains(&length) {
        return false;
    }
    let content_start = payload + 4;
    let Some(content_end) = content_start.checked_add(length as usize) else {
        return false;
    };
    let Some(content_bytes) = bytes.get(content_start..content_end) else {
        return false;
    };
    let (content, errors) = SHIFT_JIS.decode_without_bom_handling(content_bytes);
    if errors || content.contains('\0') {
        return false;
    }
    match kind {
        0 | 4 if content.contains(':') || content.starts_with(['/', '\\']) => return false,
        4 => {
            if bytes.get(content_end..content_end + 18).is_none() {
                return false;
            }
        }
        1 => {
            let Some(style) = bytes.get(content_end..content_end + 19) else {
                return false;
            };
            let font_height = i32::from_le_bytes(style[5..9].try_into().unwrap());
            if !(1..=512).contains(&font_height) {
                return false;
            }
        }
        _ => {}
    }
    true
}

pub fn parse(bytes: &[u8]) -> Result<Movie, String> {
    if bytes.len() > MAX_BYTES {
        return Err("LCM exceeds 1 MiB limit".into());
    }
    let mut r = Reader { bytes, offset: 0 };
    let signature = r.take(10)?;
    let version_bytes = r.take(3)?;
    let version = std::str::from_utf8(version_bytes)
        .ok()
        .and_then(|text| text.parse::<u32>().ok())
        .ok_or("invalid LCM version")?;
    if (signature != b"LiveCinema" && signature != b"LiveMotion") || !(108..=113).contains(&version)
    {
        return Err(format!(
            "unsupported LCM/LMT version {version} (supported: 108-113)"
        ));
    }
    let width = r.int()?;
    let height = r.int()?;
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return Err("invalid LCM dimensions".into());
    }
    let background = r.int()?;
    if !(-1..=0x00ff_ffff).contains(&background) {
        return Err("invalid LCM background color".into());
    }
    let anchored = r.flag()?;
    let anchor = r.point()?;
    let _parameter = r.int()?;
    // Ancla de cinema: aún no aplicada al layout del lienzo; no bloquear el parseo.
    let _ = (anchored, anchor);

    let count = r.int()?;
    if !(0..=MAX_CLIPS as i32).contains(&count) {
        return Err("invalid LCM clip count".into());
    }
    let mut clips: Vec<Track> = Vec::with_capacity(count as usize);
    for index in 0..count as usize {
        let kind = r.take(1)?[0];
        let is_text = kind == 1;
        // Kind 0 = imagen, 1 = texto; el resto (p. ej. 2 legacy / pistas no soportadas)
        // se salta como opaco para no tumbar el cinema entero.
        let skip_opaque = kind != 0 && !is_text && kind != 4;
        let previous_raw = r.int()?;
        // El predecesor puede estar más adelante en el archivo. Pista: lcm.md
        // GetStartFromPredecessor; el manual calla → **no confirmado**.
        if previous_raw < -1 || previous_raw >= count || previous_raw == index as i32 {
            return Err("invalid LCM predecessor reference".into());
        }
        let previous = (previous_raw >= 0).then_some(previous_raw as usize);
        let duration = r.int()?;
        let order = r.int()?;
        let authored_start = r.int()?;
        let period = r.int()?;
        let _clip_parameter = r.int()?;
        // Flags de clip: leídos. La semántica no está en el manual que tenemos.
        let flags = [r.flag()?, r.flag()?, r.flag()?];
        // v113: nombre del clip tras la cabecera común. Pista livemaker_player lcm.md.
        let name = if version >= 113 {
            r.string()?
        } else {
            String::new()
        };
        if !(1..=MAX_FRAMES as i32).contains(&duration)
            || !(0..=MAX_FRAMES as i32).contains(&period)
        {
            return Err("invalid LCM clip timing".into());
        }
        if previous.is_none() && authored_start < 0 {
            return Err("negative LCM clip start".into());
        }
        let start = authored_start.max(0) as u32;

        if kind == 4 {
            let source = r.media()?;
            let volume_start = r.int()?;
            let volume_end = r.int()?;
            let pan_start = r.int()?;
            let pan_end = r.int()?;
            let _volume_curve = r.curve()?;
            let _pan_curve = r.curve()?;
            clips.push(Track {
                previous,
                start,
                duration: duration as u32,
                order,
                pivot: [0, 0],
                position_start: [0, 0],
                position_end: [0, 0],
                position_curve: [0, 0],
                scale_x: [1.0, 1.0],
                scale_y: [1.0, 1.0],
                scale_curve: [0, 0],
                opacity_start: 255,
                opacity_end: 255,
                angle: [0.0, 0.0],
                angle_curve: 0,
                clip_origin: [[0, 0], [0, 0]],
                clip_size: [[0, 0], [0, 0]],
                clip_curve: [0, 0],
                period: period as u32,
                flags,
                name,
                content: TrackContent::Sound {
                    source,
                    volume_start,
                    volume_end,
                    pan_start,
                    pan_end,
                },
            });
            continue;
        }

        if skip_opaque {
            clips.push(Track {
                previous,
                start,
                duration: duration as u32,
                order,
                pivot: [0, 0],
                position_start: [0, 0],
                position_end: [0, 0],
                position_curve: [0, 0],
                scale_x: [1.0, 1.0],
                scale_y: [1.0, 1.0],
                scale_curve: [0, 0],
                opacity_start: 255,
                opacity_end: 255,
                angle: [0.0, 0.0],
                angle_curve: 0,
                clip_origin: [[0, 0], [0, 0]],
                clip_size: [[0, 0], [0, 0]],
                clip_curve: [0, 0],
                period: period as u32,
                flags,
                name,
                content: TrackContent::Opaque,
            });
            if index + 1 < count as usize {
                let next = (r.offset..bytes.len())
                    .find(|at| {
                        common_header(bytes, *at, index + 1, version, &clips, count as usize)
                    })
                    .ok_or_else(|| {
                        format!(
                            "could not locate next LCM clip after opaque clip {index} (kind {kind})"
                        )
                    })?;
                r.offset = next;
            } else {
                r.offset = bytes.len();
            }
            continue;
        }

        let pivot = r.point()?;
        let position_start = r.point()?;
        let position_end = r.point()?;
        let position_curve = [r.curve()?, r.curve()?];
        let angle = if version < 112 {
            [r.real()?, 0.0]
        } else {
            [r.real()?, r.real()?]
        };
        let scale_x = [r.real()?, r.real()?];
        let scale_x_curve = r.curve()?;
        let opacity_start = r.int()?;
        let opacity_end = r.int()?;
        let angle_curve = r.curve()?;
        let clip_start = [r.point()?, r.point()?];
        let clip_end = [r.point()?, r.point()?];
        let clip_curve = [r.curve()?, r.curve()?];
        let scale_y = [r.real()?, r.real()?];
        let scale_y_curve = r.curve()?;
        let extra = if version < 112 {
            [0; 4]
        } else {
            [r.int()?, r.int()?, r.int()?, r.int()?]
        };
        let content = if !is_text {
            TrackContent::Image(r.media()?)
        } else {
            let value = r.string()?;
            let style = r.take(19)?;
            let font_height = i32::from_le_bytes(style[5..9].try_into().unwrap());
            let font_style = i32::from_le_bytes(style[9..13].try_into().unwrap());
            let color = i32::from_le_bytes(style[14..18].try_into().unwrap());
            if !(1..=512).contains(&font_height) {
                return Err(format!("invalid LCM text font height at clip {index}"));
            }
            TrackContent::Text {
                value,
                font_height: font_height as u32,
                font_style,
                color,
            }
        };

        // Escala negativa no tiene sentido de dibujo actual. El ángulo y el
        // recorte se guardan para el render. Extra (blur) se lee y no se usa.
        if scale_x
            .iter()
            .chain(scale_y.iter())
            .any(|scale| *scale < 0.0)
        {
            return Err(format!(
                "unsupported negative scale in LCM image clip {index}: scale=({scale_x:?}, {scale_y:?})"
            ));
        }
        if !(0..=255).contains(&opacity_start) || !(0..=255).contains(&opacity_end) {
            return Err(format!(
                "invalid LCM opacity in clip {index}: ({opacity_start}, {opacity_end})"
            ));
        }
        let _ = extra;
        clips.push(Track {
            previous,
            start,
            duration: duration as u32,
            order,
            pivot,
            position_start,
            position_end,
            position_curve,
            scale_x,
            scale_y,
            scale_curve: [scale_x_curve, scale_y_curve],
            opacity_start,
            opacity_end,
            angle,
            angle_curve,
            clip_origin: [clip_start[0], clip_end[0]],
            clip_size: [clip_start[1], clip_end[1]],
            clip_curve,
            period: period as u32,
            flags,
            name,
            content,
        });
        if is_text && index + 1 < count as usize {
            let from = r.offset;
            let next = (from..bytes.len())
                .find(|at| common_header(bytes, *at, index + 1, version, &clips, count as usize))
                .ok_or_else(|| {
                    format!("could not locate next LCM text clip after index {index}")
                })?;
            r.offset = next;
        } else if is_text {
            r.offset = bytes.len();
        }
    }
    if r.offset != bytes.len() {
        return Err("unexpected trailing data in LCM".into());
    }
    let duration_frames = resolve_starts(&mut clips)?;
    Ok(Movie {
        width: width as u32,
        height: height as u32,
        duration_frames,
        clips,
    })
}

fn resolve_starts(clips: &mut [Track]) -> Result<u32, String> {
    let n = clips.len();
    let authored: Vec<u32> = clips.iter().map(|clip| clip.start).collect();
    let previous: Vec<Option<usize>> = clips.iter().map(|clip| clip.previous).collect();
    let duration: Vec<u32> = clips.iter().map(|clip| clip.duration).collect();
    let mut starts = vec![0u32; n];
    let mut state = vec![0u8; n];
    fn visit(
        index: usize,
        authored: &[u32],
        previous: &[Option<usize>],
        duration: &[u32],
        starts: &mut [u32],
        state: &mut [u8],
    ) -> Result<u32, String> {
        match state[index] {
            2 => return Ok(starts[index]),
            1 => return Err("cyclic LCM predecessor reference".into()),
            _ => {}
        }
        state[index] = 1;
        let start = if let Some(prev) = previous[index] {
            let pred = visit(prev, authored, previous, duration, starts, state)?;
            pred.checked_add(duration[prev])
                .ok_or("LCM timeline overflow")?
        } else {
            authored[index]
        };
        let end = start
            .checked_add(duration[index])
            .ok_or("LCM timeline overflow")?;
        if end > MAX_FRAMES {
            return Err("LCM timeline exceeds frame limit".into());
        }
        starts[index] = start;
        state[index] = 2;
        Ok(start)
    }
    let mut duration_frames = 0;
    for index in 0..n {
        let start = visit(
            index,
            &authored,
            &previous,
            &duration,
            &mut starts,
            &mut state,
        )?;
        duration_frames = duration_frames.max(start.saturating_add(duration[index]));
        clips[index].start = start;
    }
    // El enlace de interpolación se conserva solo entre pistas del mismo tipo visible.
    let kinds: Vec<u8> = clips.iter().map(visual_kind).collect();
    for clip in clips.iter_mut() {
        if let Some(prev) = clip.previous
            && kinds[prev] != visual_kind(clip)
        {
            clip.previous = None;
        }
    }
    Ok(duration_frames)
}

fn visual_kind(clip: &Track) -> u8 {
    match clip.content {
        TrackContent::Image(_) => 0,
        TrackContent::Text { .. } => 1,
        TrackContent::Sound { .. } => 4,
        TrackContent::Opaque => 255,
    }
}

impl Movie {
    /// Sonidos cuyo inicio cae en `(after, through]`. `after = -1` incluye el frame 0.
    /// Pista: cinema.md GetSoundEvents; el manual calla → **no confirmado**.
    pub fn sounds_between(&self, after: i32, through: i32) -> Vec<SoundCue> {
        self.clips
            .iter()
            .enumerate()
            .filter_map(|(index, clip)| {
                let TrackContent::Sound {
                    source,
                    volume_start,
                    pan_start,
                    ..
                } = &clip.content
                else {
                    return None;
                };
                let start = clip.start as i32;
                (start > after && start <= through && !source.is_empty()).then_some(SoundCue {
                    index,
                    source: source.clone(),
                    volume: *volume_start,
                    pan: *pan_start,
                })
            })
            .collect()
    }

    /// Tramo que `REPEAT` vuelve a recorrer. Si el final retoma una fuente
    /// ya vista, ese final sigue y lo anterior no se rebobina. Si el último
    /// clip estrena fuente, la línea entera. **experimento** test2; el manual
    /// solo dice repetición.
    pub fn repeat_span(&self) -> Option<(u32, u32)> {
        let end = self.duration_frames;
        if end == 0 {
            return None;
        }
        let images: Vec<&Track> = self
            .clips
            .iter()
            .filter(|clip| matches!(clip.content, TrackContent::Image(_)))
            .collect();
        if images.is_empty() {
            return None;
        }
        let ending: Vec<&Track> = images
            .iter()
            .copied()
            .filter(|clip| clip.start.saturating_add(clip.duration) >= end)
            .collect();
        if ending.is_empty() {
            return None;
        }
        let mut suffix = ending.iter().map(|clip| clip.start).min().unwrap_or(end);
        let ending_sources: Vec<&str> = ending
            .iter()
            .filter_map(|clip| match &clip.content {
                TrackContent::Image(src) => Some(src.as_str()),
                _ => None,
            })
            .collect();
        loop {
            let mut grew = false;
            for clip in &images {
                let clip_end = clip.start.saturating_add(clip.duration);
                let TrackContent::Image(src) = &clip.content else {
                    continue;
                };
                if clip_end == suffix
                    && clip.start < suffix
                    && ending_sources.iter().any(|ending| *ending == src)
                {
                    suffix = clip.start;
                    grew = true;
                }
            }
            if !grew {
                break;
            }
        }
        let seen_before = ending_sources.iter().any(|ending| {
            images.iter().any(|clip| {
                let clip_end = clip.start.saturating_add(clip.duration);
                clip_end <= suffix
                    && matches!(&clip.content, TrackContent::Image(src) if src == ending)
            })
        });
        let start = if seen_before { suffix } else { 0 };
        let len = end.saturating_sub(start);
        (len > 0).then_some((start, len))
    }

    pub fn sprites_at(&self, elapsed_ms: f64) -> Vec<Sprite> {
        let mut sprites: Vec<_> = self
            .active_tracks(elapsed_ms)
            .into_iter()
            .filter_map(|active| {
                let TrackContent::Image(media) = &self.clips[active.index].content else {
                    return None;
                };
                Some((
                    active.track.order,
                    active.index,
                    Sprite {
                        media: media.clone(),
                        x: active.x as f32,
                        y: active.y as f32,
                        scale_x: active.scale_x as f32,
                        scale_y: active.scale_y as f32,
                        alpha: active.alpha,
                        angle_deg: active.angle as f32,
                        flip_h: active.track.flags[0],
                        flip_v: active.track.flags[1],
                        pivot: [active.track.pivot[0] as f32, active.track.pivot[1] as f32],
                        clip: active.clip,
                        shown_ms: active.shown_ms,
                    },
                ))
            })
            .collect();
        sprites.sort_by_key(|(order, index, _)| (*order, *index));
        sprites.into_iter().map(|(_, _, sprite)| sprite).collect()
    }

    pub fn texts_at(&self, elapsed_ms: f64) -> Vec<TextSprite> {
        let mut texts: Vec<_> = self
            .active_tracks(elapsed_ms)
            .into_iter()
            .filter_map(|active| {
                let TrackContent::Text {
                    value,
                    font_height,
                    font_style,
                    color,
                } = &self.clips[active.index].content
                else {
                    return None;
                };
                if value.is_empty() {
                    return None;
                }
                Some((
                    self.clips[active.index].order,
                    active.index,
                    TextSprite {
                        value: value.clone(),
                        x: active.x as f32,
                        y: active.y as f32,
                        alpha: active.alpha,
                        font_height: *font_height,
                        font_style: *font_style,
                        color: *color,
                    },
                ))
            })
            .collect();
        texts.sort_by_key(|(order, index, _)| (*order, *index));
        texts.into_iter().map(|(_, _, text)| text).collect()
    }

    fn active_tracks(&self, elapsed_ms: f64) -> Vec<ActiveTrack<'_>> {
        let frame = ((elapsed_ms.max(0.0) * 60.0 / 1000.0).round() as u32)
            .min(self.duration_frames.saturating_sub(1));
        let mut superseded = vec![false; self.clips.len()];
        for clip in &self.clips {
            if frame >= clip.start
                && let Some(previous) = clip.previous
            {
                superseded[previous] = true;
            }
        }
        self.clips
            .iter()
            .enumerate()
            .filter_map(|(index, clip)| {
                if frame < clip.start
                    || frame >= clip.start.saturating_add(clip.duration)
                    || superseded[index]
                {
                    return None;
                }
                let t = frame
                    .saturating_sub(clip.start)
                    .min(clip.duration.saturating_sub(1));
                let from = clip
                    .previous
                    .map_or(clip.position_start, |prev| self.clips[prev].position_end);
                let x = interpolate(
                    from[0],
                    clip.position_end[0],
                    clip.position_curve[0],
                    t,
                    clip.duration,
                );
                let y = interpolate(
                    from[1],
                    clip.position_end[1],
                    clip.position_curve[1],
                    t,
                    clip.duration,
                );
                let alpha_from = clip
                    .previous
                    .map_or(clip.opacity_start, |prev| self.clips[prev].opacity_end);
                let alpha = interpolate(
                    opaque(alpha_from),
                    opaque(clip.opacity_end),
                    0,
                    t,
                    clip.duration,
                )
                .clamp(0, 255) as u8;
                let scale_x_from = clip
                    .previous
                    .map_or(clip.scale_x[0], |prev| self.clips[prev].scale_x[1]);
                let scale_y_from = clip
                    .previous
                    .map_or(clip.scale_y[0], |prev| self.clips[prev].scale_y[1]);
                let scale_x = interpolate_real(
                    scale_x_from,
                    clip.scale_x[1],
                    clip.scale_curve[0],
                    t,
                    clip.duration,
                );
                let scale_y = interpolate_real(
                    scale_y_from,
                    clip.scale_y[1],
                    clip.scale_curve[1],
                    t,
                    clip.duration,
                );
                let angle_from = clip
                    .previous
                    .map_or(clip.angle[0], |prev| self.clips[prev].angle[1]);
                let angle = interpolate_real(
                    angle_from,
                    clip.angle[1],
                    clip.angle_curve,
                    t,
                    clip.duration,
                );
                let clip_rect = sample_clip(self, clip, t);
                // Posición del track = dónde cae el pivot; el draw usa esquina superior-izquierda.
                let x = (x as f64 - clip.pivot[0] as f64 * scale_x).round() as i32;
                let y = (y as f64 - clip.pivot[1] as f64 * scale_y).round() as i32;
                let shown_ms = f64::from(t) * (1000.0 / 60.0);
                Some(ActiveTrack {
                    index,
                    track: clip,
                    x,
                    y,
                    alpha,
                    scale_x,
                    scale_y,
                    angle,
                    clip: clip_rect,
                    shown_ms,
                })
            })
            .collect()
    }
}

fn sample_clip(movie: &Movie, clip: &Track, t: u32) -> Option<(f32, f32, f32, f32)> {
    let (origin_from, size_from) =
        clip.previous
            .map_or((clip.clip_origin[0], clip.clip_size[0]), |prev| {
                (
                    movie.clips[prev].clip_origin[1],
                    movie.clips[prev].clip_size[1],
                )
            });
    let left = interpolate(
        origin_from[0],
        clip.clip_origin[1][0],
        clip.clip_curve[0],
        t,
        clip.duration,
    );
    let top = interpolate(
        origin_from[1],
        clip.clip_origin[1][1],
        clip.clip_curve[1],
        t,
        clip.duration,
    );
    let width = interpolate(
        size_from[0],
        clip.clip_size[1][0],
        clip.clip_curve[0],
        t,
        clip.duration,
    );
    let height = interpolate(
        size_from[1],
        clip.clip_size[1][1],
        clip.clip_curve[1],
        t,
        clip.duration,
    );
    if width <= 0 || height <= 0 {
        None
    } else {
        Some((left as f32, top as f32, width as f32, height as f32))
    }
}

fn opaque(alpha: i32) -> i32 {
    if alpha == 0 { 255 } else { alpha }
}

fn interpolate(from: i32, to: i32, curve: u8, t: u32, duration: u32) -> i32 {
    if t == 0 {
        return from;
    }
    if duration <= 1 || t >= duration - 1 {
        return to;
    }
    let n = duration as f64;
    let t = t as f64;
    let progress = match curve {
        0 => t / (n - 1.0),
        1 => 1.0 - ((n - t - 1.0) * std::f64::consts::FRAC_PI_2 / n).sin(),
        _ => (t * std::f64::consts::FRAC_PI_2 / n).sin(),
    };
    (from as f64 + (to - from) as f64 * progress).round() as i32
}

fn interpolate_real(from: f64, to: f64, curve: u8, t: u32, duration: u32) -> f64 {
    if t == 0 {
        return from;
    }
    if duration <= 1 || t >= duration - 1 {
        return to;
    }
    let n = duration as f64;
    let t = t as f64;
    let progress = match curve {
        0 => t / (n - 1.0),
        1 => 1.0 - ((n - t - 1.0) * std::f64::consts::FRAC_PI_2 / n).sin(),
        _ => (t * std::f64::consts::FRAC_PI_2 / n).sin(),
    };
    from + (to - from) * progress
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_i32(out: &mut Vec<u8>, value: i32) {
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn push_point(out: &mut Vec<u8>, point: [i32; 2]) {
        push_i32(out, point[0]);
        push_i32(out, point[1]);
    }

    fn push_real(out: &mut Vec<u8>, value: f64) {
        out.extend_from_slice(&value.to_le_bytes());
    }

    fn simple_movie() -> Vec<u8> {
        let mut out = b"LiveCinema112".to_vec();
        push_point(&mut out, [320, 240]);
        push_i32(&mut out, -1);
        out.push(0);
        push_point(&mut out, [0, 0]);
        push_i32(&mut out, 0);
        push_i32(&mut out, 1);
        out.push(0);
        push_i32(&mut out, -1);
        push_i32(&mut out, 2);
        push_i32(&mut out, 0);
        push_i32(&mut out, 0);
        push_i32(&mut out, 1);
        push_i32(&mut out, 0);
        out.extend_from_slice(&[0, 0, 0]);
        push_point(&mut out, [0, 0]);
        push_point(&mut out, [10, 20]);
        push_point(&mut out, [30, 40]);
        out.extend_from_slice(&[0, 0]);
        push_real(&mut out, 0.0);
        push_real(&mut out, 0.0);
        push_real(&mut out, 1.0);
        push_real(&mut out, 1.0);
        out.push(0);
        push_i32(&mut out, 1);
        push_i32(&mut out, 0);
        out.push(0);
        for _ in 0..4 {
            push_point(&mut out, [0, 0]);
        }
        out.extend_from_slice(&[0, 0]);
        push_real(&mut out, 1.0);
        push_real(&mut out, 1.0);
        out.push(0);
        for _ in 0..4 {
            push_i32(&mut out, 0);
        }
        let media = "image.gal".as_bytes();
        push_i32(&mut out, media.len() as i32);
        out.extend_from_slice(media);
        out
    }

    fn text_movie() -> Vec<u8> {
        text_movie_version(112)
    }

    fn text_movie_version(version: u32) -> Vec<u8> {
        let signature = format!("LiveCinema{version}");
        let mut out = signature.into_bytes();
        push_point(&mut out, [80, 24]);
        push_i32(&mut out, -1);
        out.push(0);
        push_point(&mut out, [0, 0]);
        push_i32(&mut out, 0);
        push_i32(&mut out, 2);
        for (text, start) in [("scene A", 0), ("scene B", 2)] {
            out.push(1);
            for value in [-1, 2, 1, start, 0, 0] {
                push_i32(&mut out, value);
            }
            out.extend_from_slice(&[0; 3]);
            push_point(&mut out, [0, 0]);
            push_point(&mut out, [16, 0]);
            push_point(&mut out, [16, 0]);
            out.extend_from_slice(&[0; 2]);
            push_real(&mut out, 0.0);
            if version >= 112 {
                push_real(&mut out, 0.0);
            }
            push_real(&mut out, 1.0);
            push_real(&mut out, 1.0);
            out.push(0);
            push_i32(&mut out, 255);
            push_i32(&mut out, 255);
            out.push(0);
            for _ in 0..4 {
                push_point(&mut out, [0, 0]);
            }
            out.extend_from_slice(&[0; 2]);
            push_real(&mut out, 1.0);
            push_real(&mut out, 1.0);
            out.push(0);
            if version >= 112 {
                for _ in 0..4 {
                    push_i32(&mut out, 0);
                }
            }
            push_i32(&mut out, text.len() as i32);
            out.extend_from_slice(text.as_bytes());
            out.extend_from_slice(&[0; 5]);
            push_i32(&mut out, 24);
            push_i32(&mut out, 0);
            out.push(0);
            push_i32(&mut out, 0x00FF_FFFF);
            out.push(0);
        }
        out
    }

    fn legacy_opaque_movie() -> Vec<u8> {
        let mut out = b"LiveCinema108".to_vec();
        push_point(&mut out, [80, 24]);
        push_i32(&mut out, -1);
        out.push(0);
        push_point(&mut out, [0, 0]);
        push_i32(&mut out, 0);
        push_i32(&mut out, 1);
        out.push(2);
        for value in [-1, 1, 0, 0, 0, 0] {
            push_i32(&mut out, value);
        }
        out.extend_from_slice(&[0; 3]);
        out.extend_from_slice(&[0; 128]);
        out
    }

    #[test]
    fn parses_livemotion_with_the_same_track_layout() {
        let mut bytes = simple_movie();
        bytes[..10].copy_from_slice(b"LiveMotion");
        let movie = parse(&bytes).unwrap();
        assert_eq!(movie.clips.len(), 1);
        assert_eq!(movie.sprites_at(0.0).len(), 1);
    }

    #[test]
    fn parses_and_samples_simple_image_movie() {
        let movie = parse(&simple_movie()).unwrap();
        assert_eq!(
            (movie.width, movie.height, movie.duration_frames),
            (320, 240, 2)
        );
        assert_eq!(movie.sprites_at(0.0).len(), 1);
        let final_sprite = &movie.sprites_at(1000.0 / 60.0)[0];
        assert_eq!(
            (final_sprite.x, final_sprite.y, final_sprite.alpha),
            (30.0, 40.0, 255)
        );
        assert_eq!((final_sprite.scale_x, final_sprite.scale_y), (1.0, 1.0));
        assert_eq!(final_sprite.media, "image.gal");
        assert_eq!(final_sprite.angle_deg, 0.0);
        assert_eq!(final_sprite.clip, None);
    }

    #[test]
    fn samples_clip_angle_and_source_clip() {
        let mut movie = parse(&simple_movie()).unwrap();
        movie.clips[0].angle = [90.0, 90.0];
        movie.clips[0].clip_origin = [[2, 3], [2, 3]];
        movie.clips[0].clip_size = [[10, 12], [10, 12]];
        movie.clips[0].flags = [true, false, false];
        let sprite = &movie.sprites_at(0.0)[0];
        assert_eq!(sprite.angle_deg, 90.0);
        assert!(sprite.flip_h);
        assert_eq!(sprite.clip, Some((2.0, 3.0, 10.0, 12.0)));
    }

    #[test]
    fn samples_animated_scale_tracks() {
        let mut movie = parse(&simple_movie()).unwrap();
        movie.clips[0].scale_y = [0.0, 1.0];
        assert_eq!(movie.sprites_at(0.0)[0].scale_y, 0.0);
        assert_eq!(movie.sprites_at(1000.0 / 60.0)[0].scale_y, 1.0);
    }

    #[test]
    fn pivot_offsets_sprite_top_left_by_scaled_anchor() {
        let mut movie = parse(&simple_movie()).unwrap();
        movie.clips[0].pivot = [10, 5];
        movie.clips[0].scale_x = [2.0, 2.0];
        movie.clips[0].scale_y = [2.0, 2.0];
        // position_end en t=end es (30,40); esquina = pos - pivot*scale
        let sprite = &movie.sprites_at(1000.0 / 60.0)[0];
        assert_eq!((sprite.x, sprite.y), (10.0, 30.0));
        assert_eq!((sprite.scale_x, sprite.scale_y), (2.0, 2.0));
    }

    #[test]
    fn accepts_non_zero_pivot_without_rejecting_movie() {
        let mut bytes = simple_movie();
        // En simple_movie el pivot es el primer point tras los 3 flags del clip (ceros).
        // Sustituir [0,0] del pivot por [298,43]: tras flags hay push_point([0,0]) = 8 bytes.
        let marker = b"image.gal";
        let media_at = bytes
            .windows(marker.len())
            .position(|w| w == marker)
            .expect("media name");
        // El pivot queda 8 bytes (point) antes de position_start; se regenera el LCM.
        let _ = (media_at, &mut bytes);
        let movie = parse(&{
            let mut out = simple_movie();
            // Bytes del pivot: inmediatamente después de 3 flags (0,0,0) del primer clip.
            // Cabecera LiveCinema112 (13) + w/h (8) + bg(4) + flag(1) + anchor(8) + param(4) + count(4)
            // = 42; clip: kind(1)+prev(4)+dur(4)+order(4)+start(4)+period(4)+param(4)+flags(3)=28 → offset 70.
            let pivot_off = 13 + 8 + 4 + 1 + 8 + 4 + 4 + 1 + 4 + 4 + 4 + 4 + 4 + 4 + 3;
            assert_eq!(&out[pivot_off..pivot_off + 8], &[0u8; 8]);
            out[pivot_off..pivot_off + 4].copy_from_slice(&298i32.to_le_bytes());
            out[pivot_off + 4..pivot_off + 8].copy_from_slice(&43i32.to_le_bytes());
            out
        })
        .unwrap();
        assert_eq!(movie.clips[0].pivot, [298, 43]);
    }

    #[test]
    fn parses_and_samples_text_tracks() {
        let movie = parse(&text_movie()).unwrap();
        assert!(movie.sprites_at(0.0).is_empty());
        assert_eq!(movie.texts_at(0.0)[0].value, "scene A");
        assert_eq!(movie.texts_at(1000.0 / 60.0)[0].value, "scene A");
        assert_eq!(movie.texts_at(2.0 * 1000.0 / 60.0)[0].value, "scene B");
    }

    #[test]
    fn parses_legacy_108_text_tracks() {
        let movie = parse(&text_movie_version(108)).unwrap();
        assert_eq!(movie.clips.len(), 2);
        assert_eq!(movie.texts_at(0.0)[0].value, "scene A");
        assert_eq!(movie.texts_at(2.0 * 1000.0 / 60.0)[0].value, "scene B");
    }

    #[test]
    fn keeps_opaque_legacy_tracks_without_breaking_movie_parsing() {
        let movie = parse(&legacy_opaque_movie()).unwrap();
        assert_eq!(movie.clips.len(), 1);
        assert!(matches!(movie.clips[0].content, TrackContent::Opaque));
    }

    #[test]
    fn image_playlist_samples_each_clip_on_its_start() {
        let clip = |start: u32, dur: u32, name: &str| Track {
            previous: None,
            start,
            duration: dur,
            order: 1,
            pivot: [0, 0],
            position_start: [0, 0],
            position_end: [0, 0],
            position_curve: [0, 0],
            scale_x: [1.0, 1.0],
            scale_y: [1.0, 1.0],
            scale_curve: [0, 0],
            opacity_start: 255,
            opacity_end: 255,
            angle: [0.0, 0.0],
            angle_curve: 0,
            clip_origin: [[0, 0], [0, 0]],
            clip_size: [[0, 0], [0, 0]],
            clip_curve: [0, 0],
            period: dur,
            flags: [false, false, false],
            name: String::new(),
            content: TrackContent::Image(name.into()),
        };
        let movie = Movie {
            width: 8,
            height: 8,
            duration_frames: 160,
            clips: vec![clip(0, 96, "a.gal"), clip(96, 64, "b.gal")],
        };
        assert_eq!(movie.sprites_at(0.0)[0].media, "a.gal");
        assert_eq!(movie.sprites_at(0.0)[0].shown_ms, 0.0);
        let into_b = 96.0 * 1000.0 / 60.0;
        assert_eq!(movie.sprites_at(into_b)[0].media, "b.gal");
        assert!(movie.sprites_at(into_b)[0].shown_ms < 1.0);
        assert_eq!(movie.repeat_span(), Some((0, 160)));
    }

    #[test]
    fn repeat_span_keeps_a_returning_tail_and_replays_a_new_ending() {
        let clip = |start: u32, dur: u32, name: &str| Track {
            previous: None,
            start,
            duration: dur,
            order: 1,
            pivot: [0, 0],
            position_start: [0, 0],
            position_end: [0, 0],
            position_curve: [0, 0],
            scale_x: [1.0, 1.0],
            scale_y: [1.0, 1.0],
            scale_curve: [0, 0],
            opacity_start: 255,
            opacity_end: 255,
            angle: [0.0, 0.0],
            angle_curve: 0,
            clip_origin: [[0, 0], [0, 0]],
            clip_size: [[0, 0], [0, 0]],
            clip_curve: [0, 0],
            period: dur,
            flags: [false, false, false],
            name: String::new(),
            content: TrackContent::Image(name.into()),
        };
        let returning = Movie {
            width: 8,
            height: 8,
            duration_frames: 40,
            clips: vec![
                clip(0, 8, "click.gal"),
                clip(8, 8, "idle.gal"),
                clip(16, 8, "blink.gal"),
                clip(24, 8, "idle.gal"),
                clip(32, 8, "idle.gal"),
            ],
        };
        assert_eq!(returning.repeat_span(), Some((24, 16)));
        let fresh_end = Movie {
            width: 8,
            height: 8,
            duration_frames: 24,
            clips: vec![
                clip(0, 8, "idle.gal"),
                clip(8, 8, "idle.gal"),
                clip(16, 8, "blink.gal"),
            ],
        };
        assert_eq!(fresh_end.repeat_span(), Some((0, 24)));
    }

    fn push_image_clip(out: &mut Vec<u8>, previous: i32, duration: i32, start: i32, media: &str) {
        out.push(0);
        push_i32(out, previous);
        push_i32(out, duration);
        push_i32(out, 0);
        push_i32(out, start);
        push_i32(out, 0);
        push_i32(out, 0);
        out.extend_from_slice(&[0, 0, 0]);
        push_point(out, [0, 0]);
        push_point(out, [0, 0]);
        push_point(out, [0, 0]);
        out.extend_from_slice(&[0, 0]);
        push_real(out, 0.0);
        push_real(out, 0.0);
        push_real(out, 1.0);
        push_real(out, 1.0);
        out.push(0);
        push_i32(out, 255);
        push_i32(out, 255);
        out.push(0);
        for _ in 0..4 {
            push_point(out, [0, 0]);
        }
        out.extend_from_slice(&[0, 0]);
        push_real(out, 1.0);
        push_real(out, 1.0);
        out.push(0);
        for _ in 0..4 {
            push_i32(out, 0);
        }
        push_i32(out, media.len() as i32);
        out.extend_from_slice(media.as_bytes());
    }

    fn movie_header(count: i32) -> Vec<u8> {
        let mut out = b"LiveCinema112".to_vec();
        push_point(&mut out, [320, 240]);
        push_i32(&mut out, -1);
        out.push(0);
        push_point(&mut out, [0, 0]);
        push_i32(&mut out, 0);
        push_i32(&mut out, count);
        out
    }

    #[test]
    fn forward_predecessor_starts_after_the_later_clip() {
        let mut bytes = movie_header(2);
        // El primer clip apunta al segundo: empieza cuando termina el segundo.
        push_image_clip(&mut bytes, 1, 3, 0, "late.gal");
        push_image_clip(&mut bytes, -1, 2, 0, "root.gal");
        let movie = parse(&bytes).unwrap();
        assert_eq!(movie.clips[1].start, 0);
        assert_eq!(movie.clips[0].start, 2);
        assert_eq!(movie.duration_frames, 5);
    }

    #[test]
    fn parses_a_sound_clip_and_keeps_its_authored_start() {
        let mut bytes = movie_header(1);
        bytes.push(4);
        push_i32(&mut bytes, -1);
        push_i32(&mut bytes, 4);
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, 2);
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, 0);
        bytes.extend_from_slice(&[0, 0, 0]);
        let source = b"click.wav";
        push_i32(&mut bytes, source.len() as i32);
        bytes.extend_from_slice(source);
        push_i32(&mut bytes, 800);
        push_i32(&mut bytes, 800);
        push_i32(&mut bytes, -100);
        push_i32(&mut bytes, -100);
        bytes.extend_from_slice(&[0, 0]);
        let movie = parse(&bytes).unwrap();
        assert_eq!(movie.clips[0].start, 2);
        assert!(matches!(
            movie.clips[0].content,
            TrackContent::Sound {
                volume_start: 800,
                pan_start: -100,
                ..
            }
        ));
    }

    #[test]
    fn sounds_between_includes_starts_skipped_by_a_large_step() {
        let movie = Movie {
            width: 8,
            height: 8,
            duration_frames: 10,
            clips: vec![Track {
                previous: None,
                start: 2,
                duration: 4,
                order: 0,
                pivot: [0, 0],
                position_start: [0, 0],
                position_end: [0, 0],
                position_curve: [0, 0],
                scale_x: [1.0, 1.0],
                scale_y: [1.0, 1.0],
                scale_curve: [0, 0],
                opacity_start: 255,
                opacity_end: 255,
                angle: [0.0, 0.0],
                angle_curve: 0,
                clip_origin: [[0, 0], [0, 0]],
                clip_size: [[0, 0], [0, 0]],
                clip_curve: [0, 0],
                period: 0,
                flags: [false, false, false],
                name: String::new(),
                content: TrackContent::Sound {
                    source: "click.wav".into(),
                    volume_start: 800,
                    volume_end: 800,
                    pan_start: 0,
                    pan_end: 0,
                },
            }],
        };
        assert!(movie.sounds_between(-1, 1).is_empty());
        let cues = movie.sounds_between(1, 4);
        assert_eq!(cues.len(), 1);
        assert_eq!(cues[0].source, "click.wav");
        assert_eq!(cues[0].volume, 800);
    }

    #[test]
    fn rejects_unsupported_lcm_versions() {
        assert!(
            parse(b"LiveCinema107")
                .unwrap_err()
                .contains("unsupported LCM/LMT version")
        );
        assert!(
            parse(b"LiveCinema114")
                .unwrap_err()
                .contains("unsupported LCM/LMT version")
        );
    }

    #[test]
    fn parses_v113_clip_name_after_the_common_header() {
        let mut bytes = simple_movie();
        bytes[10..13].copy_from_slice(b"113");
        let name = b"chara";
        let mut named = bytes[..70].to_vec();
        push_i32(&mut named, name.len() as i32);
        named.extend_from_slice(name);
        named.extend_from_slice(&bytes[70..]);
        let movie = parse(&named).unwrap();
        assert_eq!(movie.clips[0].name, "chara");
        assert_eq!(movie.sprites_at(0.0)[0].media, "image.gal");
    }
}

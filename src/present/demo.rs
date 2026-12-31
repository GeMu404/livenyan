//! Juego de prueba sintético del presenter. No usa assets de un juego real.

use super::atlas::GlyphAtlas;
use super::frame::{Frame, Wipe};
use super::gpu::GpuPresenter;
use super::store::{Ready, Store};
use crate::gal;
use crate::scene::TextItem;
use crate::text::TextRenderer;
use crate::video::{Decoder, Message, OutputSize};
use std::path::Path;
use std::time::{Duration, Instant};

fn solid(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
    let mut pixels = vec![0; (w * h * 4) as usize];
    for px in pixels.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&rgba);
    }
    pixels
}

fn wait_ready_cpu(store: &Store, id: &str) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match store.state(id) {
            Ready::Cpu | Ready::Gpu => return Ok(()),
            Ready::Failed => return Err(format!("{id} failed")),
            _ => {}
        }
        if start.elapsed() > Duration::from_secs(3) {
            return Err(format!("{id} timed out"));
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

pub fn write_fixtures(dir: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let bg = gal::encode_galex_rgba(320, 180, &solid(320, 180, [32, 48, 96, 255]))
        .map_err(|e| e.to_string())?;
    let hero = gal::encode_galex_rgba(48, 64, &solid(48, 64, [240, 200, 40, 255]))
        .map_err(|e| e.to_string())?;
    let anim = gal::encode_galex_anim(
        48,
        64,
        &[
            solid(48, 64, [40, 200, 80, 255]),
            solid(48, 64, [40, 120, 220, 255]),
        ],
        &[200, 200],
    )
    .map_err(|e| e.to_string())?;
    let movie = gal::encode_galex_anim(
        64,
        36,
        &[
            solid(64, 36, [180, 40, 40, 255]),
            solid(64, 36, [40, 40, 180, 255]),
        ],
        &[250, 250],
    )
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join("bg.gal"), bg).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("hero.gal"), hero).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("anim.gal"), anim).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("movie.gal"), movie).map_err(|e| e.to_string())?;
    std::fs::write(
        dir.join("scene.txt"),
        "size 320 180\nshow bg\nshow hero\ntext TEST\nanim\nmovie\nwipe\n",
    )
    .map_err(|e| e.to_string())?;
    Ok(())
}

pub struct GamePlay {
    pub store: Store,
    atlas: GlyphAtlas,
    font: Option<TextRenderer>,
    decoder: Option<Decoder>,
    movie_size: (u32, u32),
}

impl GamePlay {
    pub fn open(dir: &Path) -> Result<Self, String> {
        write_fixtures(dir)?;
        let store = Store::new(2, 16 << 20, 16 << 20);
        store.prepare(
            "bg",
            std::fs::read(dir.join("bg.gal"))
                .map_err(|e| e.to_string())?
                .into(),
        );
        store.prepare(
            "hero",
            std::fs::read(dir.join("hero.gal"))
                .map_err(|e| e.to_string())?
                .into(),
        );
        store.prepare(
            "anim",
            std::fs::read(dir.join("anim.gal"))
                .map_err(|e| e.to_string())?
                .into(),
        );
        wait_ready_cpu(&store, "bg")?;
        wait_ready_cpu(&store, "hero")?;
        wait_ready_cpu(&store, "anim")?;
        let movie = std::fs::read(dir.join("movie.gal")).map_err(|e| e.to_string())?;
        let (decoder, mw, mh) =
            Decoder::start(&movie, OutputSize::Source, true).map_err(|e| e.to_string())?;
        let mut font = None;
        if let Some((path, index)) = crate::text::find_font(None, 0) {
            font = Some(TextRenderer::load(&path, index)?);
        }
        Ok(Self {
            store,
            atlas: GlyphAtlas::new("atlas", 256, 64),
            font,
            decoder: Some(decoder),
            movie_size: (mw, mh),
        })
    }

    pub fn frame(&mut self, tick_ms: u64) -> Frame {
        if let Some(decoder) = self.decoder.as_mut() {
            while let Ok(Message::Frame(decoded)) = decoder.try_recv() {
                self.store.update_video(
                    "movie",
                    self.movie_size.0,
                    self.movie_size.1,
                    decoded.pixels.to_vec(),
                );
            }
        }
        let mut frame = Frame::new((320, 180));
        frame.sprite("bg", 0.0, 0.0, 320.0, 180.0);
        if tick_ms < 600 {
            frame.sprite("hero", 40.0, 70.0, 48.0, 64.0);
        } else {
            let delays = self.store.delays("anim");
            let index = if delays.is_empty() {
                0
            } else {
                crate::particle::frame_at(&delays, (tick_ms - 600) as f64)
            };
            self.store.request_frame("anim", index);
            frame.sprite("anim", 200.0, 70.0, 48.0, 64.0);
        }
        if self.store.state("movie") != Ready::Missing {
            frame.sprite("movie", 240.0, 12.0, 64.0, 36.0);
        }
        if let Some(font) = self.font.as_mut() {
            self.atlas.layout(
                font,
                &[TextItem::Char("TEST".into())],
                24.0,
                (16.0, 8.0),
                [1.0, 1.0, 1.0, 1.0],
                &mut frame,
            );
            if let Some((w, h, pixels)) = self.atlas.take_pixels() {
                self.store.update_video("atlas", w, h, pixels);
            }
        }
        if tick_ms >= 1400 {
            frame.wipe = Some(Wipe {
                rects: vec![[0, 0, 160, 180]],
            });
        }
        frame
    }
}

pub fn run_window(dir: &Path, seconds: u64) -> Result<super::StatsSnapshot, String> {
    let mut play = GamePlay::open(dir)?;
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let video = sdl.video().map_err(|e| e.to_string())?;
    let window = video
        .window("livenyan present test", 640, 360)
        .position_centered()
        .build()
        .map_err(|e| e.to_string())?;
    let mut gpu = GpuPresenter::for_window(&window)?;
    let mut events = sdl.event_pump().map_err(|e| e.to_string())?;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        for event in events.poll_iter() {
            if matches!(event, sdl3::event::Event::Quit { .. }) {
                return Ok(play.store.snapshot());
            }
        }
        let frame = play.frame(start.elapsed().as_millis() as u64);
        gpu.present_window(&window, &play.store, &frame)?;
    }
    Ok(play.store.snapshot())
}

pub fn probe_game(dir: &Path) -> Result<(Vec<u8>, Vec<u8>, super::StatsSnapshot), String> {
    let mut play = GamePlay::open(dir)?;
    let mut gpu = GpuPresenter::offscreen()?;
    let start = Instant::now();
    while !(play.store.ready("bg") && play.store.ready("hero") && play.store.ready("anim")) {
        gpu.pump_uploads(&play.store)?;
        let first = play.frame(0);
        let _ = first;
        if start.elapsed() > Duration::from_secs(3) {
            return Err("game upload timed out".into());
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    let first = play.frame(0);
    gpu.submit_offscreen(&play.store, &first, 320, 180)?;
    let early = gpu.capture(&play.store, 320, 180)?;
    let later_frame = play.frame(1000);
    let wait = Instant::now();
    while play.store.uploaded_frame("anim") != Some(1) && wait.elapsed() < Duration::from_secs(2) {
        let _ = play.frame(1000);
        gpu.pump_uploads(&play.store)?;
        std::thread::sleep(Duration::from_millis(2));
    }
    gpu.submit_offscreen(&play.store, &later_frame, 320, 180)?;
    let later = play.frame(1600);
    gpu.submit_offscreen(&play.store, &later, 320, 180)?;
    let wiped = gpu.capture(&play.store, 320, 180)?;
    Ok((early, wiped, play.store.snapshot()))
}

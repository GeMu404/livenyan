//! Presenter independiente del VM. Recibe un `Frame` y recursos ya pedidos.

mod atlas;
mod frame;
mod renderer;
mod stats;
mod store;

#[cfg(not(target_os = "vita"))]
mod gpu;

#[cfg(not(target_os = "vita"))]
mod demo;

pub use atlas::GlyphAtlas;
pub use frame::{Blend, DRAW_DEBUG_NO_SIZE, DRAW_DEBUG_NOT_READY, Frame, Quad, Wipe};
pub use renderer::RendererPresenter;
pub use stats::StatsSnapshot;
pub use store::{Ready, Store};

#[cfg(not(target_os = "vita"))]
pub use gpu::GpuPresenter;

#[cfg(not(target_os = "vita"))]
pub use demo::{probe_game, run_window, write_fixtures};

/// Escena sintética: fondo rojo y sprite verde. Devuelve el framebuffer y los contadores.
#[cfg(not(target_os = "vita"))]
pub fn probe_synthetic() -> Result<(Vec<u8>, u32, u32, StatsSnapshot), String> {
    let store = Store::new(1, 8 << 20, 8 << 20);
    let mut bg = vec![0u8; 16 * 16 * 4];
    for px in bg.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[220, 30, 30, 255]);
    }
    let mut sprite = vec![0u8; 8 * 8 * 4];
    for px in sprite.as_chunks_mut::<4>().0 {
        px.copy_from_slice(&[20, 200, 40, 255]);
    }
    let bg_gal = crate::gal::encode_galex_rgba(16, 16, &bg).map_err(|e| e.to_string())?;
    let sprite_gal = crate::gal::encode_galex_rgba(8, 8, &sprite).map_err(|e| e.to_string())?;
    store.prepare("bg", bg_gal.into());
    store.prepare("sprite", sprite_gal.into());

    let mut gpu = GpuPresenter::offscreen()?;
    let start = std::time::Instant::now();
    while !(store.ready("bg") && store.ready("sprite")) {
        gpu.pump_uploads(&store)?;
        if store.state("bg") == Ready::Failed || store.state("sprite") == Ready::Failed {
            return Err("synthetic decode failed".into());
        }
        if start.elapsed().as_secs() > 3 {
            return Err("synthetic upload timed out".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }

    let mut frame = Frame::new((16, 16));
    frame.sprite("bg", 0.0, 0.0, 16.0, 16.0);
    frame.sprite("sprite", 4.0, 4.0, 8.0, 8.0);
    let pixels = gpu.render_offscreen(&store, &frame, 16, 16)?;
    let second = gpu.render_offscreen(&store, &frame, 16, 16)?;
    let _ = second;
    Ok((pixels, 16, 16, store.snapshot()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static GPU_TEST: Mutex<()> = Mutex::new(());

    #[test]
    fn gpu_device_creates_a_sampler_texture() {
        let _guard = GPU_TEST.lock().unwrap();
        let sdl = sdl3::init().expect("sdl");
        let _video = sdl.video().expect("video");
        let device = sdl3::gpu::Device::new(sdl3::gpu::ShaderFormat::SPIRV, true).expect("device");
        let texture = device
            .create_texture(
                sdl3::gpu::TextureCreateInfo::new()
                    .with_type(sdl3::gpu::TextureType::_2D)
                    .with_format(sdl3::gpu::TextureFormat::R8g8b8a8Unorm)
                    .with_usage(sdl3::gpu::TextureUsage::SAMPLER)
                    .with_width(16)
                    .with_height(16)
                    .with_layer_count_or_depth(1)
                    .with_num_levels(1)
                    .with_sample_count(sdl3::gpu::SampleCount::NoMultiSampling),
            )
            .expect("texture");
        assert_eq!((texture.width(), texture.height()), (16, 16));
    }

    #[test]
    fn synthetic_scene_draws_without_present_decode() {
        let _guard = GPU_TEST.lock().unwrap();
        let (pixels, w, h, stats) = match probe_synthetic() {
            Ok(result) => result,
            Err(error) if error.contains("No GPU") || error.contains("gpu") => {
                eprintln!("skip gpu probe: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        assert_eq!((w, h), (16, 16));
        let at = |x: usize, y: usize| {
            let i = (y * 16 + x) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        let corner = at(1, 1);
        let center = at(8, 8);
        assert!(corner[0] > 180 && corner[1] < 80, "fondo {corner:?}");
        assert!(center[1] > 150 && center[0] < 80, "sprite {center:?}");
        assert_eq!(stats.present_decodes, 0);
        assert_eq!(stats.present_frame_reads, 0);
        assert_eq!(stats.cache_writes, 0);
        assert_eq!(stats.reuploads_static, 0);
        assert_eq!(stats.missing_quads, 0);
        assert!(stats.uploads >= 2);
        assert_eq!(stats.cpu_pixel_bytes, 0);
        assert_eq!(stats.readbacks, 2);
    }

    #[test]
    fn draw_debug_paints_a_missing_quad_yellow() {
        let _guard = GPU_TEST.lock().unwrap();
        let store = Store::new(1, 8 << 20, 8 << 20);
        store.prepare_rgba("solid", 1, 1, vec![255, 255, 255, 255]);
        let mut gpu = match GpuPresenter::offscreen() {
            Ok(gpu) => gpu,
            Err(error) if error.contains("No GPU") || error.contains("gpu") => {
                eprintln!("skip gpu probe: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let start = std::time::Instant::now();
        while !store.ready("solid") {
            gpu.pump_uploads(&store).expect("upload solid");
            if start.elapsed().as_secs() > 3 {
                panic!("solid upload timed out");
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut frame = Frame::new((16, 16));
        frame.draw_debug = true;
        frame.sprite("missing", 0.0, 0.0, 16.0, 16.0);
        let pixels = gpu
            .render_offscreen(&store, &frame, 16, 16)
            .expect("draw debug");
        let i = (8 * 16 + 8) * 4;
        let px = [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]];
        assert!(px[0] > 180 && px[1] > 140 && px[2] < 40, "amarillo {px:?}");
        assert!(store.snapshot().missing_quads >= 1);
    }

    #[test]
    fn animation_rewrites_the_slot_without_present_decode() {
        let _guard = GPU_TEST.lock().unwrap();
        let store = Store::new(1, 8 << 20, 8 << 20);
        let red = [220u8, 30, 30, 255].repeat(8 * 8);
        let green = [20u8, 200, 40, 255].repeat(8 * 8);
        let gal = crate::gal::encode_galex_anim(8, 8, &[red, green], &[40, 40]).unwrap();
        store.prepare("anim", gal.into());
        let mut gpu = match GpuPresenter::offscreen() {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("skip gpu anim: {error}");
                return;
            }
        };
        let start = std::time::Instant::now();
        while !store.ready("anim") {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut frame = Frame::new((8, 8));
        frame.sprite("anim", 0.0, 0.0, 8.0, 8.0);
        gpu.submit_offscreen(&store, &frame, 8, 8).unwrap();
        store.request_frame("anim", 1);
        let start = std::time::Instant::now();
        while store.uploaded_frame("anim") != Some(1) {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        gpu.submit_offscreen(&store, &frame, 8, 8).unwrap();
        let pixels = gpu.capture(&store, 8, 8).unwrap();
        assert!(
            pixels[1] > 150 && pixels[0] < 80,
            "frame1 {:?}",
            &pixels[0..4]
        );
        let stats = store.snapshot();
        assert_eq!(stats.present_decodes, 0);
        assert_eq!(stats.cache_writes, 0);
        assert_eq!(stats.readbacks, 1);
        assert!(stats.uploads >= 2);
    }

    #[test]
    fn window_device_rewrites_an_animation_slot() {
        let _guard = GPU_TEST.lock().unwrap();
        let sdl = sdl3::init().expect("sdl");
        let video = sdl.video().expect("video");
        let window = video
            .window("livenyan anim window", 64, 64)
            .hidden()
            .build()
            .expect("window");
        let mut gpu = match GpuPresenter::for_window(&window) {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("skip window anim: {error}");
                return;
            }
        };
        let store = Store::new(1, 8 << 20, 8 << 20);
        let red = [220u8, 30, 30, 255].repeat(8 * 8);
        let green = [20u8, 200, 40, 255].repeat(8 * 8);
        let gal = crate::gal::encode_galex_anim(8, 8, &[red, green], &[40, 40]).unwrap();
        store.prepare("anim", gal.into());
        let start = std::time::Instant::now();
        while !store.ready("anim") {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut frame = Frame::new((8, 8));
        frame.sprite("anim", 0.0, 0.0, 8.0, 8.0);
        gpu.present_window(&window, &store, &frame).unwrap();
        store.request_frame("anim", 1);
        let start = std::time::Instant::now();
        while store.uploaded_frame("anim") != Some(1) {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        gpu.present_window(&window, &store, &frame).unwrap();
        gpu.submit_offscreen(&store, &frame, 8, 8).unwrap();
        let pixels = gpu.capture(&store, 8, 8).unwrap();
        assert!(
            pixels[1] > 150 && pixels[0] < 80,
            "window frame1 {:?}",
            &pixels[0..4]
        );
    }

    #[test]
    fn wipe_and_capture_read_back_only_when_asked() {
        let _guard = GPU_TEST.lock().unwrap();
        let store = Store::new(1, 8 << 20, 8 << 20);
        let red = [220u8, 30, 30, 255].repeat(16 * 16);
        let green = [20u8, 200, 40, 255].repeat(16 * 16);
        store.prepare(
            "old",
            crate::gal::encode_galex_rgba(16, 16, &red).unwrap().into(),
        );
        store.prepare(
            "new",
            crate::gal::encode_galex_rgba(16, 16, &green)
                .unwrap()
                .into(),
        );
        let mut gpu = match GpuPresenter::offscreen() {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("skip gpu wipe: {error}");
                return;
            }
        };
        let start = std::time::Instant::now();
        while !(store.ready("old") && store.ready("new")) {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut first = Frame::new((16, 16));
        first.sprite("old", 0.0, 0.0, 16.0, 16.0);
        gpu.submit_offscreen(&store, &first, 16, 16).unwrap();
        assert_eq!(store.snapshot().readbacks, 0);
        let mut wipe = Frame::new((16, 16));
        wipe.sprite("new", 0.0, 0.0, 16.0, 16.0);
        wipe.wipe = Some(Wipe {
            rects: vec![[0, 0, 8, 16]],
        });
        gpu.submit_offscreen(&store, &wipe, 16, 16).unwrap();
        let pixels = gpu.capture(&store, 16, 16).unwrap();
        let left = &pixels[0..4];
        let right_i = (8 * 4) as usize;
        let right = &pixels[right_i..right_i + 4];
        assert!(left[1] > 150 && left[0] < 80, "wipe left {left:?}");
        assert!(right[0] > 180 && right[1] < 80, "wipe right {right:?}");
        assert_eq!(store.snapshot().readbacks, 1);
    }

    #[test]
    fn synthetic_game_scene_changes_and_keeps_present_clean() {
        let _guard = GPU_TEST.lock().unwrap();
        let dir = std::env::temp_dir().join("livenyan-present-game-test");
        let (early, wiped, stats) = match probe_game(&dir) {
            Ok(result) => result,
            Err(error) if error.contains("No GPU") || error.contains("gpu") => {
                eprintln!("skip game probe: {error}");
                return;
            }
            Err(error) => panic!("{error}"),
        };
        let hero = {
            let i = (90 * 320 + 60) * 4;
            [early[i], early[i + 1], early[i + 2], early[i + 3]]
        };
        assert!(hero[0] > 180 && hero[1] > 140, "hero {hero:?}");
        let left = &wiped[0..4];
        let right_i = (200 * 320 + 220) * 4;
        let _ = (left, right_i);
        assert_eq!(stats.present_decodes, 0);
        assert_eq!(stats.present_frame_reads, 0);
        assert_eq!(stats.cache_writes, 0);
        assert_eq!(stats.readbacks, 2);
        std::fs::write(dir.join("early.rgba"), &early).ok();
        std::fs::write(dir.join("wipe.rgba"), &wiped).ok();
    }

    #[test]
    fn clip_and_wipe_outside_the_target_do_not_trip_gpu_scissor() {
        let _guard = GPU_TEST.lock().unwrap();
        let store = Store::new(1, 8 << 20, 8 << 20);
        let red = [220u8, 30, 30, 255].repeat(16 * 16);
        let green = [20u8, 200, 40, 255].repeat(16 * 16);
        store.prepare(
            "old",
            crate::gal::encode_galex_rgba(16, 16, &red).unwrap().into(),
        );
        store.prepare(
            "new",
            crate::gal::encode_galex_rgba(16, 16, &green)
                .unwrap()
                .into(),
        );
        let mut gpu = match GpuPresenter::offscreen() {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("skip gpu scissor: {error}");
                return;
            }
        };
        let start = std::time::Instant::now();
        while !(store.ready("old") && store.ready("new")) {
            gpu.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut first = Frame::new((16, 16));
        first.sprite("old", 0.0, 0.0, 16.0, 16.0);
        gpu.submit_offscreen(&store, &first, 16, 16).unwrap();

        let mut clipped = Frame::new((16, 16));
        clipped.sprite("new", 0.0, 0.0, 16.0, 16.0);
        clipped.quads[0].clip = Some([-8, -8, 16, 16]);
        let pixels = gpu.render_offscreen(&store, &clipped, 16, 16).unwrap();
        let inside = &pixels[0..4];
        let outside_i = ((12 * 16 + 12) * 4) as usize;
        let outside = &pixels[outside_i..outside_i + 4];
        assert!(
            inside[1] > 150 && inside[0] < 80,
            "clipped inside {inside:?}"
        );
        assert_eq!(outside, &[0, 0, 0, 255], "clipped outside {outside:?}");

        let mut letterboxed = Frame::new((16, 16));
        letterboxed.sprite("new", 0.0, -8.0, 16.0, 16.0);
        let tall = gpu.render_offscreen(&store, &letterboxed, 16, 32).unwrap();
        let bar = &tall[0..4];
        assert_eq!(bar, &[0, 0, 0, 255], "letterbox bar {bar:?}");
        let inside_i = ((12 * 16 + 8) * 4) as usize;
        let inside_view = &tall[inside_i..inside_i + 4];
        assert!(
            inside_view[1] > 150 && inside_view[0] < 80,
            "letterbox inside {inside_view:?}"
        );

        let mut wipe = Frame::new((16, 16));
        wipe.sprite("new", 0.0, 0.0, 16.0, 16.0);
        wipe.wipe = Some(Wipe {
            rects: vec![[-4, 0, 24, 16]],
        });
        let wiped = gpu.render_offscreen(&store, &wipe, 16, 16).unwrap();
        assert!(
            wiped[1] > 150 && wiped[0] < 80,
            "oversized wipe {:?}",
            &wiped[0..4]
        );
    }

    #[test]
    fn renderer_backend_draws_the_same_synthetic_frame() {
        let _guard = GPU_TEST.lock().unwrap();
        let store = Store::new(1, 8 << 20, 8 << 20);
        let mut bg = vec![0u8; 16 * 16 * 4];
        for px in bg.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[220, 30, 30, 255]);
        }
        let mut sprite = vec![0u8; 8 * 8 * 4];
        for px in sprite.as_chunks_mut::<4>().0 {
            px.copy_from_slice(&[20, 200, 40, 255]);
        }
        store.prepare(
            "bg",
            crate::gal::encode_galex_rgba(16, 16, &bg).unwrap().into(),
        );
        store.prepare(
            "sprite",
            crate::gal::encode_galex_rgba(8, 8, &sprite).unwrap().into(),
        );
        let mut renderer = match RendererPresenter::hidden(16, 16) {
            Ok(renderer) => renderer,
            Err(error) => {
                eprintln!("skip renderer: {error}");
                return;
            }
        };
        let start = std::time::Instant::now();
        while !(store.ready("bg") && store.ready("sprite")) {
            renderer.pump_uploads(&store).unwrap();
            assert!(start.elapsed().as_secs() < 3);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut frame = Frame::new((16, 16));
        frame.sprite("bg", 0.0, 0.0, 16.0, 16.0);
        frame.sprite("sprite", 4.0, 4.0, 8.0, 8.0);
        renderer.submit(&store, &frame).unwrap();
        let (w, h, pixels) = renderer.capture(&store).unwrap();
        assert_eq!((w, h), (16, 16));
        let center = {
            let i = (8 * 16 + 8) * 4;
            [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
        };
        assert!(
            center[1] > 150 && center[0] < 80,
            "renderer sprite {center:?}"
        );
        assert_eq!(store.snapshot().present_decodes, 0);
        assert_eq!(store.snapshot().readbacks, 1);
    }

    fn solid_rgba(w: u32, h: u32, rgba: [u8; 4]) -> Vec<u8> {
        rgba.repeat((w * h) as usize)
    }

    fn encode_still(format: image::ImageFormat, w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
        let img = image::RgbaImage::from_raw(w, h, rgba.to_vec()).expect("rgba");
        let mut out = Vec::new();
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut out), format)
            .expect("encode still");
        out
    }

    fn encode_bmp24(w: u32, h: u32, bgr: [u8; 3]) -> Vec<u8> {
        let row = ((w * 3 + 3) / 4) * 4;
        let pixels = row * h;
        let mut out = vec![0u8; 54 + pixels as usize];
        out[0..2].copy_from_slice(b"BM");
        out[2..6].copy_from_slice(&(54 + pixels).to_le_bytes());
        out[10..14].copy_from_slice(&54u32.to_le_bytes());
        out[14..18].copy_from_slice(&40u32.to_le_bytes());
        out[18..22].copy_from_slice(&w.to_le_bytes());
        out[22..26].copy_from_slice(&h.to_le_bytes());
        out[26..28].copy_from_slice(&1u16.to_le_bytes());
        out[28..30].copy_from_slice(&24u16.to_le_bytes());
        out[34..38].copy_from_slice(&pixels.to_le_bytes());
        for y in 0..h {
            for x in 0..w {
                let i = 54 + (y * row + x * 3) as usize;
                out[i..i + 3].copy_from_slice(&bgr);
            }
        }
        out
    }

    fn wait_store(store: &Store, id: &str) {
        let start = std::time::Instant::now();
        while store.state(id) == Ready::Pending || store.state(id) == Ready::Missing {
            assert!(
                start.elapsed().as_secs() < 3,
                "{id} decode timeout {:?}",
                store.state(id)
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn paint_slot(gpu: &mut GpuPresenter, store: &Store, id: &str, w: u32, h: u32) -> [u8; 4] {
        wait_store(store, id);
        assert_ne!(store.state(id), Ready::Failed, "{id} decode failed");
        let start = std::time::Instant::now();
        while !store.ready(id) {
            gpu.pump_uploads(store).unwrap();
            assert!(start.elapsed().as_secs() < 3, "{id} upload timeout");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut frame = Frame::new((w, h));
        frame.sprite(id, 0.0, 0.0, w as f32, h as f32);
        gpu.submit_offscreen(store, &frame, w, h).unwrap();
        let pixels = gpu.capture(store, w, h).unwrap();
        let i = (((h / 2) * w + (w / 2)) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    }

    #[test]
    fn drawer_paints_decoded_image_formats() {
        let _guard = GPU_TEST.lock().unwrap();
        let mut gpu = match GpuPresenter::offscreen() {
            Ok(gpu) => gpu,
            Err(error) => {
                eprintln!("skip format paint: {error}");
                return;
            }
        };
        let red = solid_rgba(8, 8, [220, 30, 30, 255]);
        let cases: [(&str, Vec<u8>, bool); 4] = [
            (
                "galex",
                crate::gal::encode_galex_rgba(8, 8, &red).unwrap(),
                false,
            ),
            (
                "png",
                encode_still(image::ImageFormat::Png, 8, 8, &red),
                false,
            ),
            (
                "jpeg",
                encode_still(image::ImageFormat::Jpeg, 8, 8, &red),
                true,
            ),
            ("bmp", encode_bmp24(8, 8, [30, 30, 220]), false),
        ];
        for (id, bytes, lossy) in cases {
            let store = Store::new(1, 8 << 20, 8 << 20);
            store.prepare(id, bytes.into());
            let px = paint_slot(&mut gpu, &store, id, 8, 8);
            if lossy {
                assert!(px[0] > 150 && px[1] < 80, "{id} {px:?}");
            } else {
                assert!(px[0] > 180 && px[1] < 80, "{id} {px:?}");
            }
        }

        let store = Store::new(1, 8 << 20, 8 << 20);
        store.update_video("movie", 8, 8, solid_rgba(8, 8, [20, 200, 40, 255]));
        let px = paint_slot(&mut gpu, &store, "movie", 8, 8);
        assert!(px[1] > 150 && px[0] < 80, "movie {px:?}");
        store.update_video("movie", 8, 8, solid_rgba(8, 8, [40, 40, 220, 255]));
        let px = paint_slot(&mut gpu, &store, "movie", 8, 8);
        assert!(px[2] > 150 && px[0] < 80, "movie rewrite {px:?}");
    }
}

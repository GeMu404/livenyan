//! Bucle principal con SDL3: ventana redimensionable, resolución lógica fija con
//! letterbox, render de la escena y entrada.

use crate::assets::{Asset, Assets, IMAGE_EXTS};
use crate::audio::Audio;
use crate::config::Config;
use crate::game::Game;
use crate::input::{Action, Keymap};
use crate::interpolation::InterpolationMode;
use crate::lft::PixelFontCatalog;
use crate::lsb::{CmdType, Prop, expr::Value};
use crate::scale_filter::ScaleFilter;
use crate::scene::{
    Kind, Obj, Scene, TextItem, menu_line_height, menu_visible_range, native_menu_size,
};
use crate::slider::{
    SliderPart, caption_align_shift, gauge_cell_len, gauge_fill_span, gauge_fraction, glyph_cell,
    slider_size,
};
use crate::text::{TextRenderer, tcolor};
use crate::vm::{Event as VmEvent, Vm};
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::Mod;
use sdl3::mouse::{MouseButton, MouseWheelDirection};
use sdl3::pixels::{Color, PixelFormat};

use sdl3::rect::Rect;
use sdl3::render::{
    BlendMode, Canvas, ClippingRect, FPoint, FRect, ScaleMode, Texture, TextureCreator,
};
use sdl3::video::{Window, WindowContext};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Instant;

mod adapter;
mod backend;
mod input;
mod menu;
mod present;
mod scene;
mod toolbar;
use adapter::{Adapter, overlay_host_chrome};
use backend::Backend;
use input::*;
use menu::*;
use present::*;
use scene::*;
use toolbar::*;

const IMAGE_TEXTURE_CACHE_LIMIT_BYTES: usize = if cfg!(target_os = "vita") {
    64 * 1024 * 1024
} else {
    128 * 1024 * 1024
};

struct Gfx {
    images: HashMap<String, (Texture, u32, u32)>,
    image_texture_cache: HashMap<String, ImageTextureCacheEntry>,
    image_texture_cache_clock: u64,
    image_texture_used_this_frame: HashSet<String>,
    animation_texture_frames: HashMap<String, usize>,
    video_textures: HashMap<String, (Texture, u64, u64, u32, u32)>,
    video_previous_textures: HashMap<String, (u64, u64, Texture, u32, u32)>,
    texts: HashMap<String, (u64, usize, Texture)>,
    debug_labels: HashMap<String, (String, Texture, u32, u32)>,
    menu_animation_starts: HashMap<String, f64>,
    menu_fonts: HashMap<String, Option<TextRenderer>>,
    pixel_fonts: Arc<PixelFontCatalog>,
    toolbar_texts: HashMap<String, (usize, Texture)>,
    crossfade_safety: HashMap<String, bool>,
    animation_delays: HashMap<String, Vec<u32>>,
    menu: Option<MenuCache>,
}

struct ImageTextureCacheEntry {
    bytes: usize,
    last_used: u64,
}

#[derive(Default)]
struct TextureMemoryStats {
    image_bytes: usize,
    video_bytes: usize,
    ui_bytes: usize,
    render_target_bytes: usize,
    image_count: usize,
    video_count: usize,
    ui_count: usize,
}

struct MenuCache {
    name: String,
    choices: Vec<String>,
    font_family: String,
    style: Vec<i64>,
    textures: Vec<Option<Texture>>,
    rows: Vec<FRect>,
}

struct Drawn {
    name: String,
    z: usize,
    rect: (f32, f32, f32, f32),
    alpha: u8,
    status: &'static str,
    extra: String,
}

pub fn run(
    game: Game,
    cfg: Config,
    assets: Arc<Assets>,
    mut vm: Vm,
    languages: Vec<crate::text_export::LanguageCatalog>,
    t0: Instant,
    snapshot: Option<(u64, std::path::PathBuf)>,
    debug_layout: bool,
    draw_debug: bool,
) -> Result<(), String> {
    let default_interpolation = if cfg.window.interpolate_animations {
        InterpolationMode::Crossfade
    } else {
        InterpolationMode::Off
    };
    let mut interpolation_mode = load_interpolation_preference(default_interpolation);
    let sdl = sdl3::init().map_err(|e| e.to_string())?;
    let video = sdl.video().map_err(|e| e.to_string())?;
    log::info!("video driver: {}", video.current_video_driver());
    let (lw, lh) = game.logical;
    let present_scale_boot = ScaleFilter::from_config(&cfg.window.scale_filter);
    let native_present = present_scale_boot.external_upscale() && snapshot.is_none();
    // Native (Lossless Scaling / Magpie / Gamescope): ventana = lógico, sin HiDPI ni
    // letterbox interno — un solo escalado externo (**interpretación** I2b).
    let (ww, wh) = if snapshot.is_some() || native_present {
        if native_present
            && cfg.window.width > 0
            && (cfg.window.width != lw || cfg.window.height != lh)
        {
            log::warn!(
                "scale_filter=native: ignoring window {}x{}, using logical {lw}x{lh}",
                cfg.window.width,
                cfg.window.height
            );
        }
        (lw, lh)
    } else if cfg.window.width > 0 && cfg.window.height > 0 {
        (cfg.window.width, cfg.window.height)
    } else {
        (lw, lh)
    };
    let mut wb = video.window(&format!("livenyan — {}", game.title), ww, wh);
    if !native_present {
        wb.resizable();
    }
    if snapshot.is_some() {
        wb.hidden();
    } else if !native_present {
        // HiDPI duplicaría píxeles antes de un upscaler externo.
        wb.high_pixel_density();
    }
    let mut window = wb.build().map_err(|e| e.to_string())?;
    if cfg.window.fullscreen {
        if native_present {
            log::warn!(
                "scale_filter=native: ignoring fullscreen (use the external scaler instead)"
            );
        } else {
            let _ = window.set_fullscreen(true);
        }
    }
    if !cfg.window.renderer.is_empty() {
        // Probar el driver antes: si no funciona en este sistema, avisar y usar el automático
        let name = std::ffi::CString::new(cfg.window.renderer.as_str()).unwrap_or_default();
        // SAFETY: `window` sigue vivo y `name` es un CString válido durante la llamada; el
        // renderer de prueba se destruye aquí mismo y no escapa del bloque.
        let ok = unsafe {
            let r = sdl3::sys::render::SDL_CreateRenderer(window.raw(), name.as_ptr());
            if r.is_null() {
                false
            } else {
                sdl3::sys::render::SDL_DestroyRenderer(r);
                true
            }
        };
        if ok {
            sdl3::hint::set("SDL_RENDER_DRIVER", &cfg.window.renderer);
        } else {
            log::warn!(
                "render driver {:?} unavailable ({}); using automatic",
                cfg.window.renderer,
                sdl3::get_error()
            );
        }
    }
    let mut backend = Backend::open(window)?;
    log::info!(
        "present backend: {}",
        if cfg!(target_os = "vita") {
            "SDL Renderer"
        } else {
            "SDL GPU / Renderer"
        }
    );
    let mut vsync_active = cfg.window.vsync || interpolation_mode != InterpolationMode::Off;
    let refresh_rate = backend
        .window()
        .get_display()
        .ok()
        .and_then(|display| display.get_mode().ok())
        .map(|mode| mode.refresh_rate)
        .filter(|rate| rate.is_finite() && *rate >= 30.0)
        .unwrap_or(60.0)
        .clamp(30.0, 360.0);
    let frame_period = std::time::Duration::from_secs_f64(1.0 / f64::from(refresh_rate));
    let requested_vsync = cfg.window.vsync || interpolation_mode != InterpolationMode::Off;
    let mut frame_pacer = requested_vsync && !vsync_active;
    log::info!("display refresh rate: {refresh_rate:.2} Hz");
    let mut frame_deadline = Instant::now();
    let mut scene_frame_ready = false;
    let mut present_scale = present_scale_boot;
    if native_present {
        log::info!(
            "present native {lw}x{lh}: 1:1 for external upscalers (Lossless Scaling / Magpie / Gamescope)"
        );
    }
    let mut filter = if present_scale.asset_nearest() {
        ScaleMode::Nearest
    } else {
        ScaleMode::Linear
    };
    let mut adapter = Adapter::new();
    let mut last_frame = crate::present::Frame::new((lw, lh));

    // Primer frame cuanto antes
    adapter
        .store
        .prepare_rgba("solid", 1, 1, vec![255, 255, 255, 255]);
    let _ = backend.pump(&adapter.store);
    let _ = backend.submit(&adapter.store, &last_frame);
    log::info!(
        "first frame after {:.1} ms",
        t0.elapsed().as_secs_f64() * 1000.0
    );

    // Fuente en segundo plano
    let (ftx, frx) = mpsc::channel();
    {
        let (fp, fi) = (cfg.text.font.clone(), cfg.text.font_index);
        std::thread::spawn(move || {
            let t = Instant::now();
            let r = crate::text::find_font(fp.as_deref(), fi)
                .ok_or_else(|| {
                    "no Japanese-capable font found (set text.font in config)".to_string()
                })
                .and_then(|(p, i)| TextRenderer::load(&p, i).map(|r| (r, p)));
            if let Ok((_, p)) = &r {
                log::info!(
                    "font {} loaded in {:.1} ms",
                    p.display(),
                    t.elapsed().as_secs_f64() * 1000.0
                );
            }
            let _ = ftx.send(r.map(|(r, _)| r));
        });
    }
    let mut font: Option<TextRenderer> = None;

    let mut audio = if cfg.audio.enabled {
        match sdl
            .audio()
            .map_err(|e| e.to_string())
            .and_then(|a| Audio::new(a, cfg.audio.volume))
        {
            Ok(a) => Some(a),
            Err(e) => {
                log::warn!("audio disabled: {e}");
                None
            }
        }
    } else {
        None
    };

    let keys = Keymap::new(&cfg.keys);
    let text_input = video.text_input();
    let mut text_input_active = false;
    let mut pump = sdl.event_pump().map_err(|e| e.to_string())?;
    let start = Instant::now();
    let mut menu_sel = 0usize;
    let mut active_menu: Option<String> = None;
    let mut mouse = (-1.0f32, -1.0f32);
    let mut first_scene_logged = false;
    let mut frame: u64 = 0;
    let mut last_dbg = -1000.0f64;
    let mut options_open = false;
    let mut toolbar_open = false;
    let mut language_picker_open =
        !cfg!(target_os = "vita") && !languages.is_empty() && snapshot.is_none();
    let mut language_selection = default_language_selection(languages.len());
    #[cfg(target_os = "vita")]
    if snapshot.is_none() && !languages.is_empty() {
        apply_language_selection(&mut vm, &languages, language_selection);
    }
    let mut export_status: Option<String> = None;
    let mut fps_meter_enabled = cfg.window.fps_meter;
    let mut fps_epoch = Instant::now();
    let mut texture_memory_log = Instant::now();
    let mut fps_present_count = 0_u32;
    let mut fps_value = 0_u32;
    let mut vm_time_sum_ms = 0.0_f64;
    let mut scene_time_sum_ms = 0.0_f64;
    let mut present_time_sum_ms = 0.0_f64;
    let mut vm_time_ms = 0.0_f64;
    let mut scene_time_ms = 0.0_f64;
    let mut present_time_ms = 0.0_f64;
    let mut vm_steps_sum = 0_u64;
    let mut vm_steps_per_frame = 0_u64;
    let mut missing_logged: std::collections::HashSet<String> = Default::default();
    let (export_tx, export_rx) = mpsc::channel::<Result<std::path::PathBuf, String>>();

    'main: loop {
        while let Ok(result) = export_rx.try_recv() {
            match result {
                Ok(directory) => match crate::text_export::export(&game.data, &directory) {
                    Ok(summary) => {
                        let catalog = directory.join("texts.toml");
                        log::info!(
                            "exported {} entries ({} dialogues, {} menu options, {} LCM files) to {}",
                            summary.entries,
                            summary.dialogues,
                            summary.menu_items,
                            summary.movies,
                            catalog.display()
                        );
                        println!(
                            "translation catalog: {} entries -> {}",
                            summary.entries,
                            catalog.display()
                        );
                        export_status = Some("Catálogo exportado (ver consola)".into());
                    }
                    Err(error) => {
                        log::error!("cannot export translation catalog: {error}");
                        eprintln!("livenyan: cannot export translation catalog: {error}");
                        export_status = Some("Error al exportar (ver consola)".into());
                    }
                },
                Err(error) => {
                    log::error!("translation folder dialog failed: {error}");
                    eprintln!("livenyan: translation folder dialog failed: {error}");
                    export_status = Some("Error al abrir carpeta (ver consola)".into());
                }
            }
        }
        let mut mouse_moved_this_frame = false;
        for ev in pump.poll_iter() {
            let ev = convert_mouse(ev, backend.window(), (lw, lh));
            log::trace!("{ev:?}");
            match ev {
                Event::Quit { .. } => break 'main,
                Event::Window {
                    win_event: WindowEvent::PixelSizeChanged(..) | WindowEvent::Resized(..),
                    ..
                } => {
                    if present_scale.external_upscale() {
                        // Mantener 1:1: si el SO/compositor cambia el tamaño, volver al lógico.
                        let _ = backend.window_mut().set_size(lw, lh);
                    }
                    // Con letterbox SDL, el resto se recalcula solo.
                }
                Event::Window {
                    win_event: WindowEvent::MouseLeave,
                    ..
                } => {
                    mouse = (-1.0, -1.0);
                    vm.mouse_move(-1.0, -1.0);
                }
                Event::KeyDown {
                    keycode: Some(k),
                    keymod,
                    repeat,
                    ..
                } => {
                    if language_picker_open {
                        match k {
                            sdl3::keyboard::Keycode::Up => {
                                language_selection = language_selection.saturating_sub(1);
                            }
                            sdl3::keyboard::Keycode::Down => {
                                language_selection = (language_selection + 1).min(languages.len());
                            }
                            sdl3::keyboard::Keycode::Return | sdl3::keyboard::Keycode::KpEnter => {
                                apply_language_selection(&mut vm, &languages, language_selection);
                                language_picker_open = false;
                            }
                            sdl3::keyboard::Keycode::Escape => {
                                language_selection = 0;
                                language_picker_open = false;
                            }
                            _ => {}
                        }
                        continue;
                    }
                    if !repeat && k == sdl3::keyboard::Keycode::F3 {
                        fps_meter_enabled = !fps_meter_enabled;
                        continue;
                    }
                    if options_open && k == sdl3::keyboard::Keycode::Escape {
                        options_open = false;
                        if !toolbar_contains(lw, mouse.0, mouse.1, false) {
                            toolbar_open = false;
                        }
                        continue;
                    }
                    if let Some(vk) = windows_vk(k) {
                        if repeat {
                            vm.set_key_repeat(vk);
                        } else {
                            vm.set_key_push(vk, true);
                        }
                    }
                    if vm.active_edit_name().is_some() {
                        if let Some(code) = edit_key_code(&k.name()) {
                            vm.edit_key(code);
                        }
                        if matches!(
                            k.name().as_str(),
                            "Return"
                                | "KP Enter"
                                | "Escape"
                                | "Tab"
                                | "Backspace"
                                | "Delete"
                                | "Left"
                                | "Right"
                                | "Home"
                                | "End"
                                | "Up"
                                | "Down"
                        ) {
                            continue;
                        }
                    }
                    if !repeat
                        && vm.active_edit_name().is_none()
                        && let Some(code) = edit_key_code(&k.name())
                    {
                        vm.slider_keydown(code);
                    }
                    let alt_enter = (keymod.intersects(Mod::LALTMOD | Mod::RALTMOD))
                        && k == sdl3::keyboard::Keycode::Return;
                    let act = if alt_enter {
                        Some(Action::Fullscreen)
                    } else {
                        keys.action(&k.name())
                    };
                    match act {
                        Some(Action::Fullscreen) if !repeat => {
                            let w = backend.window_mut();
                            let fs =
                                !matches!(w.fullscreen_state(), sdl3::video::FullscreenType::Off);
                            let _ = w.set_fullscreen(!fs);
                        }
                        Some(Action::Quit) => break 'main,
                        Some(Action::Skip) => vm.skip = true,
                        Some(Action::MenuUp) => menu_sel = menu_sel.saturating_sub(1),
                        Some(Action::MenuDown) => menu_sel += 1,
                        Some(Action::Advance) => {
                            if let Some((_, choices)) = vm.modal_menu() {
                                let i = menu_sel.min(choices.len().saturating_sub(1));
                                vm.choose(i);
                            } else {
                                vm.click();
                            }
                        }
                        _ => {}
                    }
                }
                Event::KeyUp {
                    keycode: Some(k), ..
                } => {
                    if let Some(vk) = windows_vk(k) {
                        vm.set_key_push(vk, false);
                    }
                    if keys.action(&k.name()) == Some(Action::Skip) {
                        vm.skip = false;
                    }
                }
                Event::MouseMotion { x, y, .. } => {
                    mouse_moved_this_frame = true;
                    if point_in_logical_render((x, y), (lw, lh)) {
                        mouse = (x, y);
                        vm.mouse_move(x as f64, y as f64);
                        if !language_picker_open && snapshot.is_none() {
                            update_toolbar_open(&mut toolbar_open, &mut options_open, lw, mouse);
                        }
                    } else {
                        mouse = (-1.0, -1.0);
                        vm.mouse_move(-1.0, -1.0);
                        toolbar_open = false;
                        options_open = false;
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Left,
                    x,
                    y,
                    ..
                } => {
                    if !point_in_logical_render((x, y), (lw, lh)) {
                        mouse = (-1.0, -1.0);
                        vm.mouse_move(-1.0, -1.0);
                        continue;
                    }
                    log::debug!("click at logical ({x:.0},{y:.0})");
                    mouse = (x, y);
                    if language_picker_open {
                        let (_, rows) =
                            language_picker_rects((lw, lh), languages.len(), language_selection);
                        if let Some(index) = rows.iter().find_map(|(index, rect)| {
                            (x >= rect.x
                                && x < rect.x + rect.w
                                && y >= rect.y
                                && y < rect.y + rect.h)
                                .then_some(*index)
                        }) {
                            apply_language_selection(&mut vm, &languages, index);
                            language_selection = index;
                            language_picker_open = false;
                        }
                        continue;
                    }
                    if is_toolbar_visible(toolbar_open, options_open)
                        && let Some(action) = toolbar_hit(lw, x, y, options_open)
                    {
                        match action {
                            ToolbarAction::Quit => break 'main,
                            ToolbarAction::Fullscreen => {
                                let window = backend.window_mut();
                                let fullscreen = !matches!(
                                    window.fullscreen_state(),
                                    sdl3::video::FullscreenType::Off
                                );
                                if let Err(error) = window.set_fullscreen(!fullscreen) {
                                    log::warn!("cannot change fullscreen state: {error}");
                                }
                            }
                            ToolbarAction::Options => {
                                options_open = !options_open;
                                if options_open {
                                    toolbar_open = true;
                                }
                            }
                            ToolbarAction::ToggleFpsMeter => {
                                fps_meter_enabled = !fps_meter_enabled;
                            }
                            ToolbarAction::ExportTexts => {
                                let directory = game.translations_dir();
                                match std::fs::create_dir_all(&directory) {
                                    Ok(()) => {
                                        let sender = export_tx.clone();
                                        sdl3::dialog::show_open_folder_dialog(
                                            Some(directory),
                                            false,
                                            backend.window(),
                                            Box::new(move |result, _| match result {
                                                Ok(mut paths) => {
                                                    if let Some(path) = paths.pop() {
                                                        let _ = sender.send(Ok(path));
                                                    }
                                                }
                                                Err(sdl3::dialog::DialogError::Canceled) => {}
                                                Err(error) => {
                                                    let _ = sender.send(Err(error.to_string()));
                                                }
                                            }),
                                        );
                                    }
                                    Err(error) => {
                                        let message = format!(
                                            "cannot create translation directory {}: {error}",
                                            directory.display()
                                        );
                                        log::error!("{message}");
                                        eprintln!("livenyan: {message}");
                                        export_status =
                                            Some("Error al crear carpeta (ver consola)".into());
                                    }
                                }
                            }
                            ToolbarAction::ScaleFilter(mode) => {
                                let was_native = present_scale.external_upscale();
                                present_scale = mode;
                                filter = if present_scale.asset_nearest() {
                                    ScaleMode::Nearest
                                } else {
                                    ScaleMode::Linear
                                };
                                let _ = filter;
                                if present_scale.external_upscale() {
                                    let _ = backend.window_mut().set_fullscreen(false);
                                    let _ = backend.window_mut().set_size(lw, lh);
                                    // set_resizable: si la API falla, el snap en Resized basta.
                                    log::info!(
                                        "present native {lw}x{lh}: external upscaler owns scaling"
                                    );
                                } else if was_native {
                                    log::info!(
                                        "left native present; resize/letterbox enabled again (restart clears HiDPI limits)"
                                    );
                                }
                                log::info!(
                                    "scale_filter → {} (asset={:?}, present_nearest={})",
                                    present_scale.as_str(),
                                    filter,
                                    present_scale.present_nearest()
                                );
                            }
                            ToolbarAction::Interpolation(mode) => {
                                interpolation_mode = mode;
                                if let Err(error) =
                                    save_interpolation_preference(interpolation_mode)
                                {
                                    log::error!("{error}");
                                }
                                let requested_vsync = cfg.window.vsync
                                    || interpolation_mode != InterpolationMode::Off;
                                vsync_active = requested_vsync;
                                frame_pacer = false;
                                frame_deadline = Instant::now();
                                if requested_vsync && !vsync_active {
                                    log::warn!(
                                        "renderer could not enable VSync for animation interpolation; fallback pacing uses {refresh_rate:.2} Hz"
                                    );
                                }
                            }
                        }
                    } else if is_toolbar_visible(toolbar_open, options_open)
                        && toolbar_contains(lw, x, y, options_open)
                    {
                        continue;
                    } else {
                        options_open = false;
                        toolbar_open = false;
                        vm.set_mouse_button(false, true);
                        if let Some((name, choices)) = vm.modal_menu() {
                            if let Some(i) = menu_hit(&choices, vm.scene.get(&name), lw, lh, x, y) {
                                vm.choose_at(i, x as f64, y as f64);
                            } else {
                                vm.log_menu_miss(x as f64, y as f64);
                            }
                        } else {
                            vm.click_at(x as f64, y as f64, false);
                        }
                    }
                }
                Event::MouseButtonDown {
                    mouse_btn: MouseButton::Right,
                    x,
                    y,
                    ..
                } => {
                    if !point_in_logical_render((x, y), (lw, lh)) {
                        mouse = (-1.0, -1.0);
                        vm.mouse_move(-1.0, -1.0);
                        continue;
                    }
                    vm.set_mouse_button(true, true);
                    vm.click_at(x as f64, y as f64, true);
                }
                Event::MouseButtonUp { mouse_btn, .. } => match mouse_btn {
                    MouseButton::Left => {
                        vm.set_mouse_button(false, false);
                        vm.end_slider_drag();
                    }
                    MouseButton::Right => vm.set_mouse_button(true, false),
                    _ => {}
                },
                Event::TextInput { text, .. } => {
                    vm.insert_edit_text(&text);
                }
                Event::MouseWheel { y, direction, .. } => {
                    if !point_in_logical_render((mouse.0, mouse.1), (lw, lh)) {
                        continue;
                    }
                    let y = if direction == MouseWheelDirection::Flipped {
                        -y
                    } else {
                        y
                    };
                    vm.set_mouse_wheel(y > 0.0, y < 0.0);
                    if y != 0.0 {
                        let menu_context = vm.modal_menu();
                        if let Some((name, choices)) = menu_context
                            && menu_hit(&choices, vm.scene.get(&name), lw, lh, mouse.0, mouse.1)
                                .is_some()
                        {
                            scroll_menu(
                                &mut vm,
                                &name,
                                choices.len(),
                                y.round() as i64,
                                &mut menu_sel,
                            );
                        }
                    }
                }
                _ => {}
            }
        }
        let opened_menu = vm.modal_menu();
        let menu_selection_context = opened_menu
            .as_ref()
            .map(|(name, choices)| (name.clone(), choices.len()));
        if let Some((name, choices)) = &opened_menu {
            if active_menu.as_deref() != Some(name.as_str()) {
                active_menu = Some(name.clone());
                menu_sel = vm
                    .scene
                    .get(name)
                    .map(|menu| {
                        menu_visible_range(
                            choices.len(),
                            menu.int(Prop::ROWCOUNT, 0),
                            menu.int(Prop::TOPINDEX, 0),
                        )
                        .start
                    })
                    .unwrap_or(0);
            }
            menu_sel = menu_sel.min(choices.len().saturating_sub(1));
            if mouse_moved_this_frame
                && let Some(i) = menu_hit(choices, vm.scene.get(name), lw, lh, mouse.0, mouse.1)
            {
                menu_sel = i;
            }
        } else {
            active_menu = None;
        }
        if let Some((name, choice_count)) = menu_selection_context {
            keep_menu_selection_visible(&mut vm, &name, choice_count, menu_sel);
        }
        if font.is_none()
            && let Ok(r) = frx.try_recv()
        {
            match r {
                Ok(f) => font = Some(f),
                Err(e) => log::error!("{e}"),
            }
        }

        // Con --snapshot-frame el reloj es simulado (60 fps) para que la captura sea reproducible
        let now = if snapshot.is_some() {
            frame as f64 * 1000.0 / 60.0
        } else {
            start.elapsed().as_secs_f64() * 1000.0
        };
        let vm_update_started = Instant::now();
        let seen: Vec<Obj> = vm.scene.draw_order().into_iter().cloned().collect();
        adapter.publish_image_delays(&assets, &vm, &seen);
        let vm_steps = if language_picker_open {
            0
        } else {
            vm.update(now, 20_000)
        };
        let vm_update_ms = vm_update_started.elapsed().as_secs_f64() * 1000.0;
        let opened_menu = vm.modal_menu();
        let menu_selection_context = opened_menu
            .as_ref()
            .map(|(name, choices)| (name.clone(), choices.len()));
        if let Some((name, choices)) = &opened_menu {
            if active_menu.as_deref() != Some(name.as_str()) {
                active_menu = Some(name.clone());
                menu_sel = vm
                    .scene
                    .get(name)
                    .map(|menu| {
                        menu_visible_range(
                            choices.len(),
                            menu.int(Prop::ROWCOUNT, 0),
                            menu.int(Prop::TOPINDEX, 0),
                        )
                        .start
                    })
                    .unwrap_or(0);
            }
        } else {
            active_menu = None;
        }
        if let Some((name, choice_count)) = menu_selection_context {
            keep_menu_selection_visible(&mut vm, &name, choice_count, menu_sel);
        }
        let wants_text_input = vm.active_edit_name().is_some();
        if wants_text_input != text_input_active {
            if wants_text_input {
                text_input.start(backend.window());
            } else {
                text_input.stop(backend.window());
            }
            text_input_active = wants_text_input;
        }
        for e in vm.events.drain(..) {
            match e {
                VmEvent::PlaySound {
                    channel,
                    file,
                    volume,
                    pan,
                    repeat,
                } => {
                    if let Some(a) = audio.as_mut() {
                        a.play(channel, file, volume, pan, repeat)
                    }
                }
                VmEvent::StopSound { channel } => {
                    if let Some(a) = audio.as_mut() {
                        a.stop(&channel)
                    }
                }
                VmEvent::FadeSound {
                    channel,
                    duration_ms,
                } => {
                    if let Some(a) = audio.as_mut() {
                        a.fade_out(&channel, duration_ms)
                    }
                }
            }
        }
        if let Some(a) = audio.as_mut() {
            a.update(&assets);
        }
        if vm.ended() {
            log::info!("script ended");
            break;
        }

        // Se mantiene el cuadro anterior hasta que cada GAL visible ya se puede dibujar (I13).
        let scene_render_started = Instant::now();
        let mut drawn = Vec::new();
        let mut ordered_objects: Vec<Obj> = vm.scene.draw_order().into_iter().cloned().collect();
        vm.append_wipe_incoming(&mut ordered_objects);
        let savescreen_req = vm.take_pending_savescreen();
        let output_pixels = backend.window().size_in_pixels();
        let target = scene_target_size(present_scale.external_upscale(), output_pixels, (lw, lh));
        let text_scale = outline_text_scale(target, (lw, lh));
        adapter.prepare_scene(&assets, &vm, &ordered_objects);
        for quad in &last_frame.quads {
            adapter.store.mark_needed(&quad.tex);
        }
        adapter.warm_scripts(&assets, &vm);
        adapter.request_visible_frames(&assets, &vm, &ordered_objects);
        backend.pump(&adapter.store)?;
        adapter.publish_image_delays(&assets, &vm, &ordered_objects);
        let picture_ready = adapter.picture_ready(&assets, &vm, &ordered_objects);
        if log::log_enabled!(log::Level::Debug) {
            let mut lag = 0usize;
            let mut anims = 0usize;
            for (z, object) in ordered_objects.iter().enumerate() {
                if !vm.scene.effective_visible(object)
                    || !matches!(object.kind, Kind::Image | Kind::Button | Kind::Tile)
                {
                    continue;
                }
                let src = adapter::button_source(&vm, object);
                if src.is_empty() {
                    continue;
                }
                let key = adapter::resolve_key(&assets, &vm, &src);
                let delays = adapter.store.delays(&key);
                if delays.len() < 2 {
                    continue;
                }
                anims += 1;
                let index = object.display_frame();
                let (want, uploaded, pending) = adapter.store.frame_status(&key);
                let uploaded_s = uploaded
                    .map(|frame| frame.to_string())
                    .unwrap_or_else(|| "-".into());
                if uploaded != Some(index) {
                    lag += 1;
                }
                log::debug!(
                    "anim z{z} now={now:.1} idx={index} want={want} up={uploaded_s} pending={pending} delays={} playing={} paused={}",
                    delays.len(),
                    object.get(Prop::PLAYING).is_some_and(Value::truthy),
                    object.get(Prop::PAUSED).is_some_and(Value::truthy)
                        || object.get(Prop::ANIPAUSED).is_some_and(Value::truthy),
                );
            }
            let (jobs, miss, pending_set, queued) = adapter.store.frame_debug();
            log::debug!(
                "present now={now:.1} ready={picture_ready} hold={} anims={anims} lag={lag} steps={vm_steps} jobs={jobs} miss={miss} pending_set={pending_set} queued={queued} uploads={}",
                !picture_ready,
                adapter
                    .store
                    .stats
                    .uploads
                    .load(std::sync::atomic::Ordering::Relaxed),
            );
        }
        if picture_ready {
            let menu_hover = vm
                .modal_menu()
                .and_then(|(name, choices)| {
                    menu_hit(&choices, vm.scene.get(&name), lw, lh, mouse.0, mouse.1)
                })
                .unwrap_or(usize::MAX);
            let (mut frame, next_drawn) = adapter.build_frame(
                &assets,
                &mut vm,
                &ordered_objects,
                font.as_mut(),
                &cfg,
                (lw, lh),
                debug_layout,
                draw_debug,
                interpolation_mode,
                text_scale,
                menu_hover,
            );
            drawn = next_drawn;
            overlay_host_chrome(
                &mut frame,
                &mut adapter,
                font.as_mut(),
                (lw, lh),
                snapshot.is_none()
                    && !language_picker_open
                    && is_toolbar_visible(toolbar_open, options_open),
                language_picker_open && snapshot.is_none(),
                fps_meter_enabled && snapshot.is_none() && !language_picker_open,
                options_open,
                interpolation_mode,
                present_scale,
                fps_value,
                &languages,
                language_selection,
            );
            last_frame = frame;
            backend.pump(&adapter.store)?;
            if let Some(req) = savescreen_req {
                match backend.capture(&adapter.store, &last_frame, (lw, lh)) {
                    Ok(rgba) => {
                        let path = req.path.clone();
                        if !vm.complete_savescreen(&req, lw, lh, rgba) {
                            log::warn!("SaveScreen: failed to write {path:?}");
                        }
                    }
                    Err(error) => log::warn!("SaveScreen capture: {error}"),
                }
            }
            scene_frame_ready = true;
        } else if let Some(req) = savescreen_req {
            vm.pending_savescreen = Some(req);
        }
        let scene_render_ms = scene_render_started.elapsed().as_secs_f64() * 1000.0;
        let _ = scene_frame_ready;
        backend.submit(&adapter.store, &last_frame)?;
        if texture_memory_log.elapsed() >= std::time::Duration::from_secs(5) {
            texture_memory_log = Instant::now();
            let (cpu, gpu) = adapter.store.usage();
            let (asset_cache_bytes, asset_cache_limit_bytes) = assets.cache_usage();
            let mib = |bytes: usize| bytes as f64 / (1024.0 * 1024.0);
            log::info!(
                "present store: CPU {:.1} MiB | GPU {:.1} MiB | CPU asset cache {:.1}/{:.1} MiB",
                mib(cpu as usize),
                mib(gpu as usize),
                asset_cache_bytes as f64 / (1024.0 * 1024.0),
                asset_cache_limit_bytes as f64 / (1024.0 * 1024.0)
            );
            if let Some(audio) = audio.as_ref() {
                match audio.memory_stats() {
                    Ok(stats) => log::info!(
                        "audio memory: {} active channels, {} pending plays | unique retained PCM {:.1} MiB | SDL queued {:.1} MiB",
                        stats.channels,
                        stats.pending_plays,
                        mib(stats.pcm_bytes),
                        mib(stats.queued_bytes)
                    ),
                    Err(error) => log::warn!("cannot collect audio memory stats: {error}"),
                }
            }
        }
        frame += 1;
        if log::log_enabled!(log::Level::Debug) {
            for d in drawn.iter().filter(|d| d.status.starts_with("missing")) {
                if missing_logged.insert(d.name.clone()) {
                    log::debug!("render: {} {}", d.name, d.status);
                }
            }
            if now - last_dbg >= 1000.0 {
                last_dbg = now;
                let n = drawn.iter().filter(|d| d.status == "drawn").count();
                let (ww, wh) = backend.window().size();
                // Tamaño real en píxeles, consultado en cada log (output_size() puede venir
                // afectado por la presentación lógica)
                let (pw, ph) = backend.window().size_in_pixels();
                log::debug!(
                    "render frame {frame}: {} objects, {n} drawn | window {ww}x{wh} output {pw}x{ph} logical {lw}x{lh}",
                    drawn.len(),
                );
                // Dónde cae el lienzo lógico en píxeles reales (letterbox: escala uniforme, centrado)
                let (bx, by, cw, chh) = crate::util::letterbox((pw, ph), (lw, lh));
                let k = cw / lw as f64;
                log::debug!(
                    "present in window pixels {pw}x{ph}: ({bx:.0},{by:.0} {cw:.0}x{chh:.0}) scale {k:.3}; pixel density {:.2} (pixels/window {:.2}x{:.2})",
                    backend.window().pixel_density(),
                    pw as f64 / ww.max(1) as f64,
                    ph as f64 / wh.max(1) as f64
                );
                for d in &drawn {
                    log::debug!(
                        "  z{:<3} {:<24} rect=({:.0},{:.0} {:.0}x{:.0}) alpha={} {} {}",
                        d.z,
                        d.name,
                        d.rect.0,
                        d.rect.1,
                        d.rect.2,
                        d.rect.3,
                        d.alpha,
                        d.status,
                        d.extra
                    );
                }
            }
        }
        if let Some((n, path)) = &snapshot
            && frame >= *n
        {
            let rgba = backend.capture(&adapter.store, &last_frame, (lw, lh))?;
            image::save_buffer(path, &rgba, lw, lh, image::ColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            log::info!(
                "snapshot of frame {frame} ({lw}x{lh}) written to {}",
                path.display()
            );
            println!(
                "snapshot: frame {frame}, {lw}x{lh}, {} objects ({} drawn) -> {}",
                drawn.len(),
                drawn.iter().filter(|d| d.status == "drawn").count(),
                path.display()
            );
            break;
        }
        let present_started = Instant::now();
        let present_ms = present_started.elapsed().as_secs_f64() * 1000.0;
        fps_present_count = fps_present_count.saturating_add(1);
        vm_time_sum_ms += vm_update_ms;
        scene_time_sum_ms += scene_render_ms;
        present_time_sum_ms += present_ms;
        vm_steps_sum = vm_steps_sum.saturating_add(vm_steps as u64);
        let fps_elapsed = fps_epoch.elapsed();
        if fps_elapsed >= std::time::Duration::from_millis(500) {
            let samples = f64::from(fps_present_count);
            fps_value = (samples / fps_elapsed.as_secs_f64()).round() as u32;
            vm_time_ms = vm_time_sum_ms / samples;
            scene_time_ms = scene_time_sum_ms / samples;
            present_time_ms = present_time_sum_ms / samples;
            vm_steps_per_frame = (vm_steps_sum as f64 / samples).round() as u64;
            fps_present_count = 0;
            vm_time_sum_ms = 0.0;
            scene_time_sum_ms = 0.0;
            present_time_sum_ms = 0.0;
            vm_steps_sum = 0;
            fps_epoch = Instant::now();
        }
        if !first_scene_logged && !vm.scene.is_empty() {
            first_scene_logged = true;
            log::info!(
                "first scene frame after {:.1} ms",
                t0.elapsed().as_secs_f64() * 1000.0
            );
        }
        if frame_pacer {
            frame_deadline += frame_period;
            let now = Instant::now();
            if frame_deadline > now {
                std::thread::sleep(frame_deadline - now);
            } else {
                frame_deadline = now;
            }
        } else if !cfg.window.vsync {
            std::thread::sleep(std::time::Duration::from_millis(4));
        }
        crate::log_dedup::poll();
    }
    if vm.unimpl.is_empty() {
        log::warn!("# unimplemented: none");
    } else {
        log::warn!("# unimplemented ({} unique):", vm.unimpl.len());
        for (k, n) in &vm.unimpl {
            log::warn!("#   {k} x{n}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

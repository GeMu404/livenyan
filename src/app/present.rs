use super::*;

pub(super) fn convert_mouse(
    event: sdl3::event::Event,
    window: &sdl3::video::Window,
    logical: (u32, u32),
) -> sdl3::event::Event {
    match event {
        sdl3::event::Event::MouseMotion {
            timestamp,
            window_id,
            which,
            mousestate,
            x,
            y,
            xrel,
            yrel,
        } => {
            let (x, y) = window_to_logical(window, logical, x, y);
            sdl3::event::Event::MouseMotion {
                timestamp,
                window_id,
                which,
                mousestate,
                x,
                y,
                xrel,
                yrel,
            }
        }
        sdl3::event::Event::MouseButtonDown {
            timestamp,
            window_id,
            which,
            mouse_btn,
            clicks,
            x,
            y,
        } => {
            let (x, y) = window_to_logical(window, logical, x, y);
            sdl3::event::Event::MouseButtonDown {
                timestamp,
                window_id,
                which,
                mouse_btn,
                clicks,
                x,
                y,
            }
        }
        sdl3::event::Event::MouseButtonUp {
            timestamp,
            window_id,
            which,
            mouse_btn,
            clicks,
            x,
            y,
        } => {
            let (x, y) = window_to_logical(window, logical, x, y);
            sdl3::event::Event::MouseButtonUp {
                timestamp,
                window_id,
                which,
                mouse_btn,
                clicks,
                x,
                y,
            }
        }
        other => other,
    }
}

pub(super) fn window_to_logical(
    window: &sdl3::video::Window,
    logical: (u32, u32),
    x: f32,
    y: f32,
) -> (f32, f32) {
    let (ww, wh) = window.size();
    let (bx, by, bw, bh) = crate::util::letterbox((ww, wh), logical);
    if bw <= 0.0 || bh <= 0.0 {
        return (-1.0, -1.0);
    }
    (
        ((f64::from(x) - bx) / bw * f64::from(logical.0)) as f32,
        ((f64::from(y) - by) / bh * f64::from(logical.1)) as f32,
    )
}

pub(super) fn point_in_logical_render(point: (f32, f32), logical: (u32, u32)) -> bool {
    point.0.is_finite()
        && point.1.is_finite()
        && point.0 >= 0.0
        && point.1 >= 0.0
        && point.0 < logical.0 as f32
        && point.1 < logical.1 as f32
}

/// Píxeles del target de escena. Native se queda en el lógico (I2b).
/// Si no, es el rectángulo del letterbox: ahí se estiran las imágenes y
/// el texto de contorno se rasteriza 1:1 (I14).
pub(super) fn scene_target_size(
    external_upscale: bool,
    pixels: (u32, u32),
    logical: (u32, u32),
) -> (u32, u32) {
    let (lw, lh) = (logical.0.max(1), logical.1.max(1));
    if external_upscale {
        return (lw, lh);
    }
    let (_, _, cw, ch) = crate::util::letterbox(pixels, (lw, lh));
    (cw.round().max(1.0) as u32, ch.round().max(1.0) as u32)
}

/// `target_w / lógico`. 1 en Native y cuando la ventana ya cabe en el lógico.
pub(super) fn outline_text_scale(target: (u32, u32), logical: (u32, u32)) -> f32 {
    target.0 as f32 / logical.0.max(1) as f32
}

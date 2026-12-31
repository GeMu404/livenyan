//! Ids `WP_*` del Flip (efecto de pantalla).
//!
//! **fuente primaria:** `docs/livenovel/graphic.html` (tabla del comando Flip /
//! 画面効果). El orden de la tabla se toma como id entero 0..N; `0`/`1`
//! coinciden con el uso actual en livenyan (`NONE` / `FADE`). Otros valores
//! numéricos: **no confirmado** frente a un dump de constantes del runtime.
//!
//! Política livenyan (`COMPATIBILITY.md` I6/I7):
//! - `WP_NONE`: corte.
//! - `WP_FADE`: las dos superficies, sin tocar `ALPHA`.
//! - `WP_BLIND*` / `CURTAIN*` / `SCROLL*` / `GRID*` y los recortes de
//!   dither, sudare, spot, máscara, crack, abanico y bloques: recorte
//!   (**interpretación livenyan**, I6). Param1/Param2 según `graphic.html`.
//! - Mosaico, giro, ripple, blur, twist, zoom y rubber siguen en el fundido.
//! - `WP_WHITE` / `WP_BLACK` / `WP_FLASH`: overlay de color
//!   (**interpretación**: manual describe 表→色→裏 / 白→裏).

use std::collections::HashSet;

/// Nombres `WP_*` en el orden de `graphic.html` (Flip / 画面効果).
pub const WP_NAMES: &[&str] = &[
    "WP_NONE",        // 0  ワイプなし
    "WP_FADE",        // 1  裏が(移動しながら)フェードイン
    "WP_BLINDH",      // 2
    "WP_BLINDV",      // 3
    "WP_CURTAINH",    // 4
    "WP_CURTAINV",    // 5
    "WP_SCROLLH",     // 6
    "WP_SCROLLV",     // 7
    "WP_GRID",        // 8
    "WP_GRIDH",       // 9
    "WP_GRIDV",       // 10
    "WP_DITHER",      // 11
    "WP_WHITE",       // 12  表→白→裏
    "WP_BLACK",       // 13  表→黒→裏
    "WP_FLASH",       // 14  白→裏
    "WP_MOSAIC",      // 15
    "WP_SUDAREH",     // 16
    "WP_SUDAREV",     // 17
    "WP_SPOT",        // 18
    "WP_MASKFADE",    // 19
    "WP_MASKWHITE",   // 20
    "WP_MASKBLACK",   // 21
    "WP_SMALL",       // 22
    "WP_BIG",         // 23
    "WP_RIPPLE",      // 24
    "WP_BLURWHITE",   // 25
    "WP_BLURBLACK",   // 26
    "WP_TWISTH",      // 27
    "WP_TWISTV",      // 28
    "WP_CRACK",       // 29
    "WP_ZOOMIN",      // 30
    "WP_CLOCKHAND",   // 31
    "WP_RUBBERH",     // 32
    "WP_RUBBERV",     // 33
    "WP_FAN",         // 34
    "WP_WFAN",        // 35
    "WP_CIRCLE",      // 36
    "WP_BLOCKCOIL",   // 37
    "WP_BLOCKRANDOM", // 38
];

/// Nombre documentado para `wipe`, o `None` si el id no está en la tabla.
pub fn wipe_name(wipe: i64) -> Option<&'static str> {
    let i = usize::try_from(wipe).ok()?;
    WP_NAMES.get(i).copied()
}

/// Etiqueta para logs: `12 WP_WHITE` o solo el número si es desconocido.
pub fn wipe_label(wipe: i64) -> String {
    match wipe_name(wipe) {
        Some(n) => format!("{wipe} {n}"),
        None => wipe.to_string(),
    }
}

/// Ids con overlay de color dedicado (graphic.html).
pub const WP_WHITE: i64 = 12;
pub const WP_BLACK: i64 = 13;
pub const WP_FLASH: i64 = 14;

/// Fundido de Flip sobre las dos superficies. No toca `ALPHA` de los objetos.
///
/// `graphic.html`: `WP_FADE` es la de atrás que entra. La de adelante sale.
/// El `Time` es el del comando.
#[derive(Debug, Clone)]
pub struct WipeFade {
    pub started_at: f64,
    pub dur_ms: f64,
    pub wipe: i64,
    pub param1: i64,
    pub param2: i64,
    pub reverse: bool,
    /// Máscara de `WP_MASK*` (`graphic.html` ソース).
    pub source: String,
    /// Solo en la superficie vieja.
    pub out: HashSet<String>,
    /// Solo en la superficie nueva.
    pub inn: HashSet<String>,
}

/// Wipes con forma descrita en `graphic.html` y recorte de pantalla.
pub fn geometric_wipe(wipe: i64) -> bool {
    matches!(wipe, 2..=11 | 16..=21 | 29 | 34..=38)
}

pub fn mask_wipe(wipe: i64) -> bool {
    matches!(wipe, 19..=21)
}

/// Rectángulos ya revelados de la superficie nueva.
///
/// `graphic.html`: BLIND/CURTAIN usan ancho de tira y ms entre tiras;
/// GRID usa tamaño de celda y ms entre celdas. SCROLL no lista parámetros.
/// Ancho 0 → 16 px: **interpretación livenyan**. CURTAIN abre desde los dos
/// bordes; BLIND avanza tira a tira. Reverse invierte el sentido: **no confirmado**.
pub fn revealed_rects(
    wipe: i64,
    progress: f64,
    elapsed_ms: f64,
    width: u32,
    height: u32,
    param1: i64,
    param2: i64,
    reverse: bool,
) -> Vec<(i32, i32, u32, u32)> {
    let w = width.max(1) as i32;
    let h = height.max(1) as i32;
    let p = progress.clamp(0.0, 1.0);
    match wipe {
        6 => scroll_rect(true, p, w, h, reverse),
        7 => scroll_rect(false, p, w, h, reverse),
        2 | 4 => strip_rects(
            true,
            wipe == 4,
            p,
            elapsed_ms,
            w,
            h,
            param1,
            param2,
            reverse,
        ),
        3 | 5 => strip_rects(
            false,
            wipe == 5,
            p,
            elapsed_ms,
            w,
            h,
            param1,
            param2,
            reverse,
        ),
        8..=10 => grid_rects(wipe, p, elapsed_ms, w, h, param1, param2),
        11 => cell_rects(w, h, 8, p, false),
        16 => strip_rects(true, false, p, elapsed_ms, w, h, 8, 0, reverse),
        17 => strip_rects(false, false, p, elapsed_ms, w, h, 8, 0, reverse),
        18 | 36 => circle_rects(w, h, p),
        29 => crack_rects(w, h, p, param1),
        34 | 35 => fan_rects(w, h, p, wipe == 35),
        37 | 38 => cell_rects(w, h, param1, p, wipe == 38),
        _ => vec![(0, 0, width.max(1), height.max(1))],
    }
}

fn cell_rects(w: i32, h: i32, size: i64, p: f64, random: bool) -> Vec<(i32, i32, u32, u32)> {
    let size = if size > 0 { size as i32 } else { 32 };
    let cols = (w + size - 1) / size;
    let rows = (h + size - 1) / size;
    let total = (cols * rows).max(1) as f64;
    let mut out = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let order = if random {
                let n = (col as u32).wrapping_mul(1664525) ^ (row as u32).wrapping_mul(1013904223);
                (n % 1000) as f64 / 1000.0
            } else {
                (row * cols + col) as f64 / total
            };
            if order <= p {
                let x = col * size;
                let y = row * size;
                out.push((x, y, (size.min(w - x)) as u32, (size.min(h - y)) as u32));
            }
        }
    }
    out
}

fn circle_rects(w: i32, h: i32, p: f64) -> Vec<(i32, i32, u32, u32)> {
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let radius = p * (cx.hypot(cy));
    let mut out = Vec::new();
    for y in 0..h {
        let dy = y as f64 + 0.5 - cy;
        let span = (radius * radius - dy * dy).max(0.0).sqrt();
        if span <= 0.0 {
            continue;
        }
        let x0 = (cx - span).floor().max(0.0) as i32;
        let x1 = (cx + span).ceil().min(w as f64) as i32;
        if x1 > x0 {
            out.push((x0, y, (x1 - x0) as u32, 1));
        }
    }
    out
}

fn crack_rects(w: i32, h: i32, p: f64, size: i64) -> Vec<(i32, i32, u32, u32)> {
    let size = if size > 0 { size as i32 } else { 16 };
    let cols = (w + size - 1) / size;
    let mut out = Vec::new();
    for col in 0..cols {
        let fall = ((p * h as f64) - col as f64).max(0.0).min(h as f64) as i32;
        if fall <= 0 {
            continue;
        }
        let x = col * size;
        out.push((x, 0, size.min(w - x) as u32, fall as u32));
    }
    out
}

fn fan_rects(w: i32, h: i32, p: f64, both: bool) -> Vec<(i32, i32, u32, u32)> {
    let cx = w as f64 * 0.5;
    let cy = h as f64 * 0.5;
    let limit = p * std::f64::consts::PI;
    let mut out = Vec::new();
    for y in 0..h {
        let mut run = None;
        for x in 0..w {
            let ang = (y as f64 - cy).atan2(x as f64 - cx).abs();
            let open = if both {
                ang <= limit || (std::f64::consts::PI - ang) <= limit
            } else {
                ang <= limit
            };
            match (open, run) {
                (true, None) => run = Some(x),
                (false, Some(start)) => {
                    out.push((start, y, (x - start) as u32, 1));
                    run = None;
                }
                _ => {}
            }
        }
        if let Some(start) = run {
            out.push((start, y, (w - start) as u32, 1));
        }
    }
    out
}

/// Celdas cuya luminancia de máscara ya quedó bajo el avance.
/// `graphic.html`: la máscara es una imagen. El umbral por gris es **interpretación**.
pub fn mask_rects(
    progress: f64,
    width: u32,
    height: u32,
    mask_w: u32,
    mask_h: u32,
    rgba: &[u8],
) -> Vec<(i32, i32, u32, u32)> {
    if mask_w == 0 || mask_h == 0 || rgba.len() < (mask_w * mask_h * 4) as usize {
        return vec![];
    }
    let cell = 8u32;
    let mut out = Vec::new();
    let mut y = 0;
    while y < height {
        let mut x = 0;
        while x < width {
            let mx = x * mask_w / width.max(1);
            let my = y * mask_h / height.max(1);
            let i = ((my * mask_w + mx) * 4) as usize;
            let gray = (rgba[i] as u16 + rgba[i + 1] as u16 + rgba[i + 2] as u16) / 3;
            if (gray as f64) / 255.0 <= progress {
                out.push((
                    x as i32,
                    y as i32,
                    cell.min(width - x),
                    cell.min(height - y),
                ));
            }
            x += cell;
        }
        y += cell;
    }
    out
}

fn scroll_rect(
    horizontal: bool,
    p: f64,
    w: i32,
    h: i32,
    reverse: bool,
) -> Vec<(i32, i32, u32, u32)> {
    if horizontal {
        let span = ((w as f64) * p).round() as i32;
        if span <= 0 {
            return vec![];
        }
        let x = if reverse { w - span } else { 0 };
        vec![(x, 0, span as u32, h as u32)]
    } else {
        let span = ((h as f64) * p).round() as i32;
        if span <= 0 {
            return vec![];
        }
        let y = if reverse { h - span } else { 0 };
        vec![(0, y, w as u32, span as u32)]
    }
}

fn strip_rects(
    vertical_strips: bool,
    curtain: bool,
    p: f64,
    elapsed_ms: f64,
    w: i32,
    h: i32,
    param1: i64,
    param2: i64,
    reverse: bool,
) -> Vec<(i32, i32, u32, u32)> {
    let span = if vertical_strips { w } else { h };
    let thick = if param1 > 0 { param1 as i32 } else { 16 };
    let count = ((span + thick - 1) / thick).max(1);
    let delay = param2.max(0) as f64;
    let mut out = Vec::new();
    for i in 0..count {
        let order = if curtain {
            let mid = count / 2;
            (i - mid).unsigned_abs() as i32
        } else if reverse {
            count - 1 - i
        } else {
            i
        };
        let local = if delay > 0.0 {
            ((elapsed_ms - f64::from(order) * delay) / delay.max(1.0)).clamp(0.0, 1.0)
        } else {
            p
        };
        if local <= 0.0 {
            continue;
        }
        let start = i * thick;
        let size = thick.min(span - start);
        if vertical_strips {
            let shown = ((h as f64) * local).round() as i32;
            let y = if reverse { h - shown } else { 0 };
            out.push((start, y, size as u32, shown.max(0) as u32));
        } else {
            let shown = ((w as f64) * local).round() as i32;
            let x = if reverse { w - shown } else { 0 };
            out.push((x, start, shown.max(0) as u32, size as u32));
        }
    }
    out.retain(|(_, _, rw, rh)| *rw > 0 && *rh > 0);
    out
}

fn grid_rects(
    wipe: i64,
    p: f64,
    elapsed_ms: f64,
    w: i32,
    h: i32,
    param1: i64,
    param2: i64,
) -> Vec<(i32, i32, u32, u32)> {
    let cell = if param1 > 0 { param1 as i32 } else { 16 };
    let cols = ((w + cell - 1) / cell).max(1);
    let rows = ((h + cell - 1) / cell).max(1);
    let delay = param2.max(0) as f64;
    let mut out = Vec::new();
    for row in 0..rows {
        for col in 0..cols {
            let key = match wipe {
                9 => row,
                10 => col,
                _ => row + col,
            };
            let local = if delay > 0.0 {
                ((elapsed_ms - f64::from(key) * delay) / delay.max(1.0)).clamp(0.0, 1.0)
            } else {
                p
            };
            if local <= 0.0 {
                continue;
            }
            let x = col * cell;
            let y = row * cell;
            let cw = cell.min(w - x);
            let ch = ((cell as f64) * local).round() as i32;
            out.push((x, y, cw as u32, ch.min(h - y).max(0) as u32));
        }
    }
    out.retain(|(_, _, rw, rh)| *rw > 0 && *rh > 0);
    out
}

impl WipeFade {
    pub fn progress(&self, now: f64) -> f64 {
        ((now - self.started_at) / self.dur_ms.max(1.0)).clamp(0.0, 1.0)
    }
}

/// Overlay de wipe WHITE/BLACK/FLASH.
#[derive(Debug, Clone)]
pub struct WipeFlash {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub started_at: f64,
    pub dur_ms: f64,
    /// `true` = pico a mitad (表→色→裏); `false` = decae desde opaco (白→裏).
    pub peak_mid: bool,
}

impl WipeFlash {
    pub fn white_black(now: f64, dur_ms: f64, white: bool) -> Self {
        let (r, g, b) = if white { (255, 255, 255) } else { (0, 0, 0) };
        Self {
            r,
            g,
            b,
            started_at: now,
            dur_ms: dur_ms.max(1.0),
            peak_mid: true,
        }
    }

    pub fn flash(now: f64, dur_ms: f64) -> Self {
        Self {
            r: 255,
            g: 255,
            b: 255,
            started_at: now,
            dur_ms: dur_ms.max(1.0),
            peak_mid: false,
        }
    }

    /// Momento de pasar a la superficie nueva. Blanco/negro: el manual
    /// pone el cambio en el color, a mitad del tiempo. Flash: el blanco
    /// ya cubre el primer instante.
    pub fn covers_swap(&self, now: f64) -> bool {
        let p = ((now - self.started_at) / self.dur_ms).clamp(0.0, 1.0);
        if self.peak_mid { p >= 0.5 } else { true }
    }

    /// RGBA del overlay en `now`, o `None` si ya terminó.
    pub fn rgba(&self, now: f64) -> Option<(u8, u8, u8, u8)> {
        let p = ((now - self.started_at) / self.dur_ms).clamp(0.0, 1.0);
        if p >= 1.0 {
            return None;
        }
        let a = if self.peak_mid {
            // Triángulo 0→1→0
            let t = if p < 0.5 { p * 2.0 } else { (1.0 - p) * 2.0 };
            (t * 255.0).round() as u8
        } else {
            ((1.0 - p) * 255.0).round() as u8
        };
        Some((self.r, self.g, self.b, a))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn none_and_fade_match_existing_ids() {
        assert_eq!(wipe_name(0), Some("WP_NONE"));
        assert_eq!(wipe_name(1), Some("WP_FADE"));
        assert_eq!(wipe_name(12), Some("WP_WHITE"));
        assert_eq!(wipe_name(38), Some("WP_BLOCKRANDOM"));
        assert_eq!(wipe_name(39), None);
        assert_eq!(wipe_name(-1), None);
    }

    #[test]
    fn scroll_and_blind_reveal_a_growing_region() {
        // graphic.html: SCROLLH es desplazamiento horizontal; BLINDH, tiras verticales.
        let scroll = revealed_rects(6, 0.5, 50.0, 100, 40, 0, 0, false);
        assert_eq!(scroll, vec![(0, 0, 50, 40)]);
        let blinds = revealed_rects(2, 1.0, 100.0, 32, 20, 16, 0, false);
        assert_eq!(blinds.len(), 2);
        assert_eq!(blinds[0], (0, 0, 16, 20));
        assert!(geometric_wipe(2));
        assert!(!geometric_wipe(1));
        assert!(!geometric_wipe(15));
        assert!(geometric_wipe(18));
        let spot = revealed_rects(18, 1.0, 0.0, 40, 20, 0, 0, false);
        assert!(!spot.is_empty());
        let mask = mask_rects(0.5, 16, 8, 2, 1, &[0, 0, 0, 255, 255, 255, 255, 255]);
        assert_eq!(mask.len(), 1);
    }
}

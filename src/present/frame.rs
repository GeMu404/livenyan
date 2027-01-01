//! Lista de dibujo. El presenter no lee scripts ni archivos del juego.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Alpha,
    Add,
}

#[derive(Clone, Debug)]
pub struct Quad {
    pub tex: String,
    pub dst: [f32; 4],
    pub src: [f32; 4],
    pub color: [f32; 4],
    pub blend: Blend,
    pub clip: Option<[i32; 4]>,
    pub angle: f32,
    pub center: [f32; 2],
    pub flip_h: bool,
    pub flip_v: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Wipe {
    pub rects: Vec<[i32; 4]>,
}

/// `--draw-debug`: el quad se pidió y la textura aún no está en GPU.
pub const DRAW_DEBUG_NOT_READY: [f32; 4] = [1.0, 0.85, 0.0, 0.9];
/// `--draw-debug`: el quad se pidió y el store todavía no tiene tamaño.
pub const DRAW_DEBUG_NO_SIZE: [f32; 4] = [1.0, 0.0, 0.85, 0.9];

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub logical: (u32, u32),
    pub quads: Vec<Quad>,
    pub wipe: Option<Wipe>,
    pub draw_debug: bool,
}

/// Recorte en píxeles del target. SDL GPU exige `x + w` y `y + h` dentro del target.
pub(crate) fn map_logical_clip(
    clip: [i32; 4],
    box_x: f32,
    box_y: f32,
    sx: f32,
    sy: f32,
    out_w: u32,
    out_h: u32,
) -> Option<(i32, i32, u32, u32)> {
    let [cx, cy, cw, ch] = clip;
    if cw <= 0 || ch <= 0 || out_w == 0 || out_h == 0 {
        return None;
    }
    let x = (box_x + cx as f32 * sx).round() as i32;
    let y = (box_y + cy as f32 * sy).round() as i32;
    let w = (cw as f32 * sx).round().max(1.0) as u32;
    let h = (ch as f32 * sy).round().max(1.0) as u32;
    clamp_target_rect(x, y, w, h, out_w, out_h)
}

/// Lienzo lógico ya llevado al letterbox. Fuera de él no se pinta (I2).
pub(crate) fn logical_viewport_clip(
    logical: (u32, u32),
    box_x: f32,
    box_y: f32,
    sx: f32,
    sy: f32,
    out_w: u32,
    out_h: u32,
) -> Option<(i32, i32, u32, u32)> {
    map_logical_clip(
        [0, 0, logical.0 as i32, logical.1 as i32],
        box_x,
        box_y,
        sx,
        sy,
        out_w,
        out_h,
    )
}

pub(crate) fn intersect_clip(
    a: (i32, i32, u32, u32),
    b: (i32, i32, u32, u32),
) -> Option<(i32, i32, u32, u32)> {
    let x0 = a.0.max(b.0);
    let y0 = a.1.max(b.1);
    let x1 = (a.0 + a.2 as i32).min(b.0 + b.2 as i32);
    let y1 = (a.1 + a.3 as i32).min(b.1 + b.3 as i32);
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0, y0, (x1 - x0) as u32, (y1 - y0) as u32))
    }
}

fn clamp_target_rect(
    x: i32,
    y: i32,
    w: u32,
    h: u32,
    out_w: u32,
    out_h: u32,
) -> Option<(i32, i32, u32, u32)> {
    let x0 = i64::from(x).max(0);
    let y0 = i64::from(y).max(0);
    let x1 = (i64::from(x) + i64::from(w)).min(i64::from(out_w));
    let y1 = (i64::from(y) + i64::from(h)).min(i64::from(out_h));
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0 as i32, y0 as i32, (x1 - x0) as u32, (y1 - y0) as u32))
    }
}

impl Frame {
    pub fn new(logical: (u32, u32)) -> Self {
        Self {
            logical,
            quads: Vec::new(),
            wipe: None,
            draw_debug: false,
        }
    }

    pub fn sprite(&mut self, tex: &str, x: f32, y: f32, w: f32, h: f32) {
        self.quads.push(Quad {
            tex: tex.to_string(),
            dst: [x, y, w, h],
            src: [0.0, 0.0, 1.0, 1.0],
            color: [1.0, 1.0, 1.0, 1.0],
            blend: Blend::Alpha,
            clip: None,
            angle: 0.0,
            center: [0.0, 0.0],
            flip_h: false,
            flip_v: false,
        });
    }

    pub fn solid(&mut self, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
        self.quads.push(Quad {
            tex: "solid".into(),
            dst: [x, y, w, h],
            src: [0.0, 0.0, 1.0, 1.0],
            color,
            blend: Blend::Alpha,
            clip: None,
            angle: 0.0,
            center: [0.0, 0.0],
            flip_h: false,
            flip_v: false,
        });
    }
}

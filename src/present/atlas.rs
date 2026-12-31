//! Atlas de glifos usados. Un carácter se rasteriza una vez por tamaño.

use super::frame::{Blend, Frame, Quad};
use crate::scene::TextItem;
use crate::text::TextRenderer;
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct GlyphSlot {
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    advance: f32,
    ox: i32,
    oy: i32,
}

pub struct GlyphAtlas {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pixels: Vec<u8>,
    slots: HashMap<(char, u32), GlyphSlot>,
    cursor_x: u32,
    cursor_y: u32,
    row_h: u32,
    dirty: bool,
}

impl GlyphAtlas {
    pub fn new(id: &str, width: u32, height: u32) -> Self {
        Self {
            id: id.to_string(),
            width,
            height,
            pixels: vec![0; (width * height * 4) as usize],
            slots: HashMap::new(),
            cursor_x: 1,
            cursor_y: 1,
            row_h: 0,
            dirty: true,
        }
    }

    pub fn take_pixels(&mut self) -> Option<(u32, u32, Vec<u8>)> {
        if !self.dirty {
            return None;
        }
        self.dirty = false;
        Some((self.width, self.height, self.pixels.clone()))
    }

    pub fn layout(
        &mut self,
        font: &mut TextRenderer,
        items: &[TextItem],
        px: f32,
        origin: (f32, f32),
        color: [f32; 4],
        frame: &mut Frame,
    ) {
        let key_px = (px * 4.0) as u32;
        let mut pen_x = origin.0;
        let baseline = origin.1 + px;
        for item in items {
            let TextItem::Char(text) = item else {
                continue;
            };
            for c in text.chars() {
                let slot = self.ensure(font, c, px, key_px);
                if slot.w > 0 && slot.h > 0 {
                    let u0 = slot.x as f32 / self.width as f32;
                    let v0 = slot.y as f32 / self.height as f32;
                    let u1 = (slot.x + slot.w) as f32 / self.width as f32;
                    let v1 = (slot.y + slot.h) as f32 / self.height as f32;
                    frame.quads.push(Quad {
                        tex: self.id.clone(),
                        dst: [
                            pen_x + slot.ox as f32,
                            baseline + slot.oy as f32,
                            slot.w as f32,
                            slot.h as f32,
                        ],
                        src: [u0, v0, u1, v1],
                        color,
                        blend: Blend::Alpha,
                        clip: None,
                        angle: 0.0,
                        center: [0.0, 0.0],
                        flip_h: false,
                        flip_v: false,
                    });
                }
                pen_x += slot.advance;
            }
        }
    }

    fn ensure(&mut self, font: &mut TextRenderer, c: char, px: f32, key_px: u32) -> GlyphSlot {
        if let Some(slot) = self.slots.get(&(c, key_px)) {
            return *slot;
        }
        let rendered = font.render(
            &[TextItem::Char(c.to_string())],
            (px.ceil() as u32).saturating_add(8).max(1),
            (px.ceil() as u32).saturating_add(8).max(1),
            px,
            [255, 255, 255, 255],
            false,
        );
        let (w, h, trimmed, ox, oy) = trim(&rendered.rgba, rendered.w, rendered.h);
        if self.cursor_x + w + 1 >= self.width {
            self.cursor_x = 1;
            self.cursor_y += self.row_h + 1;
            self.row_h = 0;
        }
        if h > 0 {
            blit(
                &mut self.pixels,
                self.width,
                self.cursor_x,
                self.cursor_y,
                w,
                h,
                &trimmed,
            );
            self.dirty = true;
        }
        let slot = GlyphSlot {
            x: self.cursor_x,
            y: self.cursor_y,
            w,
            h,
            advance: font.measure_text_width(&c.to_string(), px),
            ox,
            oy: oy - px as i32,
        };
        self.cursor_x += w + 1;
        self.row_h = self.row_h.max(h);
        self.slots.insert((c, key_px), slot);
        slot
    }
}

fn trim(rgba: &[u8], w: u32, h: u32) -> (u32, u32, Vec<u8>, i32, i32) {
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x = 0;
    let mut max_y = 0;
    for y in 0..h {
        for x in 0..w {
            let a = rgba[((y * w + x) * 4 + 3) as usize];
            if a > 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x < min_x {
        return (0, 0, Vec::new(), 0, 0);
    }
    let tw = max_x - min_x + 1;
    let th = max_y - min_y + 1;
    let mut out = vec![0; (tw * th * 4) as usize];
    for y in 0..th {
        for x in 0..tw {
            let si = (((min_y + y) * w + min_x + x) * 4) as usize;
            let di = ((y * tw + x) * 4) as usize;
            out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
        }
    }
    (tw, th, out, min_x as i32, min_y as i32)
}

fn blit(dst: &mut [u8], dst_w: u32, x: u32, y: u32, w: u32, h: u32, src: &[u8]) {
    for row in 0..h {
        let di = (((y + row) * dst_w + x) * 4) as usize;
        let si = (row * w * 4) as usize;
        let n = (w * 4) as usize;
        dst[di..di + n].copy_from_slice(&src[si..si + n]);
    }
}

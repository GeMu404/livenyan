//! Llama de `FireNew`.
//!
//! `graphic.html`: `PR_POWER` es la intensidad (guía 0–220) y
//! `PR_ORIGWIDTH`/`PR_ORIGHEIGHT` por el zoom dan el tamaño dibujado.
//! La difusión, la paleta y el paso de 40 ms son **interpretación livenyan**.
//! Tope de lado 1024: el producto `w * h` no puede desbordar el búfer.

/// Tope de lado del búfer de calor. **interpretación livenyan** (el manual calla).
pub const MAX_SIDE: u32 = 1024;

#[derive(Clone, Debug)]
pub struct Fire {
    pub w: u32,
    pub h: u32,
    heat: Vec<u8>,
    cool: Vec<u8>,
    rng: u64,
    pub last: f64,
}

impl Fire {
    pub fn new(w: u32, h: u32, seed: u64, now: f64) -> Self {
        let w = w.clamp(1, MAX_SIDE);
        let h = h.clamp(2, MAX_SIDE);
        let n = (w as usize) * (h as usize);
        let mut fire = Self {
            w,
            h,
            heat: vec![0; n],
            cool: vec![0; n],
            rng: seed | 1,
            last: now,
        };
        for i in 0..n {
            fire.cool[i] = (fire.unit() * 8.0) as u8;
        }
        fire
    }

    fn unit(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn step(&mut self, power: i64) {
        let w = self.w as usize;
        let h = self.h as usize;
        let power = power.clamp(0, 255) as u16;
        let base = (h - 1) * w;
        for x in 0..w {
            let spark = (self.unit() * 40.0) as u16;
            self.heat[base + x] = (power.saturating_add(spark).min(255)) as u8;
        }
        let mut next = self.heat.clone();
        for y in 0..h - 1 {
            for x in 0..w {
                let left = self.heat[(y + 1) * w + x.saturating_sub(1)] as u16;
                let mid = self.heat[(y + 1) * w + x] as u16;
                let right = self.heat[(y + 1) * w + (x + 1).min(w - 1)] as u16;
                let below = if y + 2 < h {
                    self.heat[(y + 2) * w + x] as u16
                } else {
                    mid
                };
                let cool = self.cool[y * w + x] as u16;
                let value = (left + mid + right + below) / 4;
                next[y * w + x] = value.saturating_sub(cool / 2).min(255) as u8;
            }
        }
        self.heat = next;
    }

    pub fn rgba(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.heat.len() * 4];
        for (i, heat) in self.heat.iter().copied().enumerate() {
            let (r, g, b, a) = palette(heat);
            out[i * 4] = r;
            out[i * 4 + 1] = g;
            out[i * 4 + 2] = b;
            out[i * 4 + 3] = a;
        }
        out
    }

    pub fn peak(&self) -> u8 {
        self.heat.iter().copied().max().unwrap_or(0)
    }
}

fn palette(heat: u8) -> (u8, u8, u8, u8) {
    if heat < 16 {
        return (0, 0, 0, 0);
    }
    let t = heat as u16;
    let r = (80 + t).min(255) as u8;
    let g = t.saturating_sub(40).min(220) as u8;
    let b = (t.saturating_sub(180) / 2) as u8;
    (r, g, b, heat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stronger_power_raises_the_flame() {
        let mut low = Fire::new(8, 12, 1, 0.0);
        let mut high = Fire::new(8, 12, 1, 0.0);
        for _ in 0..8 {
            low.step(20);
            high.step(180);
        }
        assert!(high.peak() > low.peak());
        assert!(high.rgba().chunks(4).any(|px| px[3] > 0));
    }

    #[test]
    fn huge_origin_stays_inside_the_buffer() {
        let fire = Fire::new(u32::MAX, u32::MAX, 1, 0.0);
        assert_eq!(fire.w, MAX_SIDE);
        assert_eq!(fire.h, MAX_SIDE);
        assert_eq!(fire.heat.len(), (MAX_SIDE as usize) * (MAX_SIDE as usize));
        assert_eq!(fire.rgba().len(), fire.heat.len() * 4);
    }
}

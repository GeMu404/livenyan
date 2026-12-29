//! Simulación de `ParticleNew`.
//!
//! `graphic.html` nombra los modos y el sentido de cada parámetro. El paso de
//! 60 Hz, la fase del vaivén y el reparto del azar visual son **interpretación
//! livenyan**: el manual no da la fórmula. Los enteros de `PM_*` son **no
//! confirmado**.

use crate::lsb::LiveParser;

/// Un paso de movimiento. El manual habla de «una vez»; el ritmo no está cerrado.
pub const STEP_MS: f64 = 1000.0 / 60.0;

#[derive(Clone, Debug)]
pub struct Particle {
    pub x: f64,
    pub y: f64,
    pub vx: f64,
    pub vy: f64,
    pub angle: f64,
    pub age_ms: f64,
    pub radius: f64,
    pub dir_x: f64,
    pub dir_y: f64,
}

#[derive(Clone, Debug)]
pub struct Emitter {
    pub born: f64,
    pub last: f64,
    pub next_emit: f64,
    pub particles: Vec<Particle>,
    pub delay: Option<LiveParser>,
    pub appear_x: Option<LiveParser>,
    pub appear_y: Option<LiveParser>,
    rng: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Motion {
    pub kind: i64,
    pub p1: f64,
    pub p2: f64,
    pub p3: f64,
    pub width: f64,
    pub height: f64,
}

impl Emitter {
    pub fn new(now: f64, seed: u64) -> Self {
        Self {
            born: now,
            last: now,
            next_emit: now,
            particles: Vec::new(),
            delay: None,
            appear_x: None,
            appear_y: None,
            rng: seed | 1,
        }
    }

    fn unit(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }

    pub fn emit(&mut self, motion: Motion, x: f64, y: f64) {
        let mut particle = Particle {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            angle: 0.0,
            age_ms: 0.0,
            radius: 0.0,
            dir_x: 0.0,
            dir_y: 1.0,
        };
        match motion.kind {
            2 => {
                let turn = self.unit() * std::f64::consts::TAU;
                particle.dir_x = turn.cos();
                particle.dir_y = turn.sin();
                particle.radius = motion.p1.max(0.0);
                particle.x = motion.width * 0.5 + particle.dir_x * particle.radius;
                particle.y = motion.height * 0.5 + particle.dir_y * particle.radius;
            }
            3 => {
                let span = motion.p3 - motion.p2;
                particle.vx = motion.p2 + self.unit() * span;
                particle.vy = 0.0;
            }
            4 => {
                particle.x = motion.width * 0.5 + (self.unit() - 0.5) * motion.p2;
            }
            _ => {}
        }
        self.particles.push(particle);
    }

    pub fn advance(&mut self, motion: Motion, steps: u32) {
        for _ in 0..steps {
            for particle in &mut self.particles {
                particle.age_ms += STEP_MS;
                match motion.kind {
                    1 => {
                        particle.y += motion.p1;
                        let phase = particle.age_ms / 400.0;
                        particle.x += phase.sin() * motion.p2 * 0.15;
                    }
                    2 => {
                        let speed = if motion.p2 == 0.0 { 1.0 } else { motion.p2 };
                        particle.radius *= speed;
                        particle.angle += motion.p3;
                        particle.x = motion.width * 0.5 + particle.dir_x * particle.radius;
                        particle.y = motion.height * 0.5 + particle.dir_y * particle.radius;
                    }
                    3 => {
                        particle.vy += motion.p1;
                        particle.x += particle.vx;
                        particle.y -= particle.vy;
                    }
                    4 => {
                        particle.y -= motion.p1;
                        particle.angle += motion.p3;
                        let sway = (particle.age_ms / 200.0 + particle.angle).sin();
                        particle.x = motion.width * 0.5 + sway * motion.p2 * 0.5;
                    }
                    _ => {}
                }
            }
            self.particles.retain(|particle| alive(particle, motion));
        }
    }
}

fn alive(particle: &Particle, motion: Motion) -> bool {
    let pad = 64.0;
    particle.x > -pad
        && particle.y > -pad
        && particle.x < motion.width + pad
        && particle.y < motion.height + pad
}

/// Frame GAL según la edad. Sin delays, el frame 0.
pub fn frame_at(delays: &[u32], age_ms: f64) -> usize {
    if delays.is_empty() {
        return 0;
    }
    let cycle: u32 = delays.iter().copied().sum();
    if cycle == 0 {
        return 0;
    }
    let mut t = (age_ms.max(0.0) as u32) % cycle;
    for (index, delay) in delays.iter().enumerate() {
        if t < *delay {
            return index;
        }
        t -= *delay;
    }
    delays.len() - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snow() -> Motion {
        Motion {
            kind: 1,
            p1: 2.0,
            p2: 4.0,
            p3: 0.0,
            width: 80.0,
            height: 40.0,
        }
    }

    #[test]
    fn snow_falls_and_leaves_the_region() {
        let mut emitter = Emitter::new(0.0, 7);
        emitter.emit(snow(), 10.0, 0.0);
        emitter.advance(snow(), 8);
        assert!(emitter.particles[0].y > 8.0);
        emitter.advance(snow(), 60);
        assert!(emitter.particles.is_empty());
    }

    #[test]
    fn star_moves_away_from_the_center() {
        let motion = Motion {
            kind: 2,
            p1: 4.0,
            p2: 1.2,
            p3: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let mut emitter = Emitter::new(0.0, 3);
        emitter.emit(motion, 0.0, 0.0);
        let before = emitter.particles[0].radius;
        emitter.advance(motion, 4);
        assert!(emitter.particles[0].radius > before);
    }
}

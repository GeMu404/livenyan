//! Backend SDL Renderer. Mismo `Frame` que el presenter GPU; en Vita es el único backend.

use super::frame::{Blend, DRAW_DEBUG_NOT_READY, Frame};
use super::store::Store;
use sdl3::pixels::{Color, PixelFormat};
use sdl3::rect::Rect;
use sdl3::render::{BlendMode, Canvas, FRect, ScaleMode, Texture, TextureCreator};
use sdl3::video::{Window, WindowContext};
use std::collections::HashMap;

pub struct RendererPresenter {
    canvas: Canvas<Window>,
    creator: TextureCreator<WindowContext>,
    textures: HashMap<String, Texture>,
    _sdl: Option<sdl3::Sdl>,
    _video: Option<sdl3::VideoSubsystem>,
}

impl RendererPresenter {
    pub fn hidden(width: u32, height: u32) -> Result<Self, String> {
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let video = sdl.video().map_err(|e| e.to_string())?;
        let window = video
            .window("livenyan present renderer", width, height)
            .hidden()
            .build()
            .map_err(|e| e.to_string())?;
        let mut presenter = Self::from_window(window)?;
        presenter._video = Some(video);
        presenter._sdl = Some(sdl);
        Ok(presenter)
    }

    pub fn from_window(window: Window) -> Result<Self, String> {
        let canvas = window.into_canvas();
        let creator = canvas.texture_creator();
        Ok(Self {
            canvas,
            creator,
            textures: HashMap::new(),
            _sdl: None,
            _video: None,
        })
    }

    pub fn window(&self) -> &Window {
        self.canvas.window()
    }

    pub fn window_mut(&mut self) -> &mut Window {
        self.canvas.window_mut()
    }

    pub fn pump_uploads(&mut self, store: &Store) -> Result<(), String> {
        for id in store.take_evicted() {
            self.textures.remove(&id);
        }
        for id in store.upload_ids() {
            let Some((w, h, pixels, frame, drop_static)) = store.take_cpu_upload(&id) else {
                continue;
            };
            self.upload(&id, w, h, &pixels)?;
            store
                .stats
                .uploads
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            store.mark_gpu(&id, frame, (w as u64) * (h as u64) * 4, drop_static);
        }
        for id in store.take_evicted() {
            self.textures.remove(&id);
        }
        Ok(())
    }

    fn upload(&mut self, id: &str, w: u32, h: u32, pixels: &[u8]) -> Result<(), String> {
        if let Some(texture) = self.textures.get_mut(id) {
            texture
                .update(None, pixels, (w * 4) as usize)
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        let mut texture = self
            .creator
            .create_texture_static(PixelFormat::RGBA32, w, h)
            .map_err(|e| e.to_string())?;
        texture
            .update(None, pixels, (w * 4) as usize)
            .map_err(|e| e.to_string())?;
        texture.set_blend_mode(BlendMode::Blend);
        texture.set_scale_mode(ScaleMode::Nearest);
        self.textures.insert(id.to_string(), texture);
        Ok(())
    }

    pub fn submit(&mut self, store: &Store, frame: &Frame) -> Result<(), String> {
        self.pump_uploads(store)?;
        let (out_w, out_h) = self.canvas.output_size().map_err(|e| e.to_string())?;
        let (bx, by, bw, bh) = crate::util::letterbox((out_w, out_h), frame.logical);
        let sx = (bw as f32) / frame.logical.0.max(1) as f32;
        let sy = (bh as f32) / frame.logical.1.max(1) as f32;
        let Some(viewport) = super::frame::logical_viewport_clip(
            frame.logical,
            bx as f32,
            by as f32,
            sx,
            sy,
            out_w,
            out_h,
        ) else {
            return Ok(());
        };
        self.canvas.set_draw_color(Color::RGB(0, 0, 0));
        self.canvas.clear();
        for quad in &frame.quads {
            let missing = !store.ready(&quad.tex) || !self.textures.contains_key(&quad.tex);
            if missing {
                store
                    .stats
                    .missing_quads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            let placeholder = missing
                && frame.draw_debug
                && store.ready("solid")
                && self.textures.contains_key("solid");
            if missing && !placeholder {
                continue;
            }
            let tex = if placeholder {
                "solid"
            } else {
                quad.tex.as_str()
            };
            let Some(texture) = self.textures.get_mut(tex) else {
                continue;
            };
            let color = if placeholder {
                DRAW_DEBUG_NOT_READY
            } else {
                quad.color
            };
            let blend = if placeholder {
                Blend::Alpha
            } else {
                quad.blend
            };
            texture.set_blend_mode(match blend {
                Blend::Alpha => BlendMode::Blend,
                Blend::Add => BlendMode::Add,
            });
            texture.set_color_mod(
                (color[0] * 255.0) as u8,
                (color[1] * 255.0) as u8,
                (color[2] * 255.0) as u8,
            );
            texture.set_alpha_mod((color[3] * 255.0) as u8);
            let tw = texture.width() as f32;
            let th = texture.height() as f32;
            let src_uv = if placeholder {
                [0.0, 0.0, 1.0, 1.0]
            } else {
                quad.src
            };
            let src = Rect::new(
                (src_uv[0] * tw).round() as i32,
                (src_uv[1] * th).round() as i32,
                (src_uv[2] * tw - src_uv[0] * tw).round().max(1.0) as u32,
                (src_uv[3] * th - src_uv[1] * th).round().max(1.0) as u32,
            );
            let dst = FRect::new(
                bx as f32 + quad.dst[0] * sx,
                by as f32 + quad.dst[1] * sy,
                quad.dst[2] * sx,
                quad.dst[3] * sy,
            );
            let clip = match quad.clip {
                Some(logical) => match super::frame::map_logical_clip(
                    logical, bx as f32, by as f32, sx, sy, out_w, out_h,
                )
                .and_then(|mapped| super::frame::intersect_clip(mapped, viewport))
                {
                    Some(hit) => hit,
                    None => continue,
                },
                None => viewport,
            };
            self.canvas
                .set_clip_rect(Rect::new(clip.0, clip.1, clip.2, clip.3));
            if placeholder || (quad.angle == 0.0 && !quad.flip_h && !quad.flip_v) {
                self.canvas
                    .copy(texture, src, dst)
                    .map_err(|e| e.to_string())?;
            } else {
                self.canvas
                    .copy_ex(
                        texture,
                        src,
                        dst,
                        f64::from(quad.angle),
                        sdl3::render::FPoint::new(quad.center[0] * sx, quad.center[1] * sy),
                        quad.flip_h,
                        quad.flip_v,
                    )
                    .map_err(|e| e.to_string())?;
            }
        }
        self.canvas.set_clip_rect(None);
        self.canvas.present();
        store
            .stats
            .submits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    pub fn capture(&mut self, store: &Store) -> Result<(u32, u32, Vec<u8>), String> {
        let (w, h) = self.canvas.output_size().map_err(|e| e.to_string())?;
        let surface = self
            .canvas
            .read_pixels(None)
            .map_err(|e| e.to_string())?
            .convert_format(PixelFormat::RGBA32)
            .map_err(|e| e.to_string())?;
        let pitch = surface.pitch() as usize;
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        surface.with_lock(|px| {
            for y in 0..h as usize {
                rgba.extend_from_slice(&px[y * pitch..y * pitch + w as usize * 4]);
            }
        });
        store
            .stats
            .readbacks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok((w, h, rgba))
    }
}

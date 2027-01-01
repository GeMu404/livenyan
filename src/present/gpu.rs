//! Backend SDL GPU. Un batch de quads por frame; la textura se muestrea, no se redecodifica.

use super::frame::{Blend, DRAW_DEBUG_NOT_READY, Frame};
use super::store::Store;
use sdl3::gpu::{
    BlendFactor, BlendOp, Buffer, BufferBinding, BufferRegion, BufferUsageFlags,
    ColorTargetBlendState, ColorTargetDescription, ColorTargetInfo, CullMode, Device, Fence,
    FillMode, Filter, GraphicsPipeline, GraphicsPipelineTargetInfo, LoadOp, PrimitiveType,
    RasterizerState, Sampler, SamplerAddressMode, SamplerCreateInfo, SamplerMipmapMode,
    ShaderFormat, ShaderStage, StoreOp, Texture, TextureCreateInfo, TextureFormat, TextureRegion,
    TextureSamplerBinding, TextureTransferInfo, TextureType, TextureUsage, TransferBuffer,
    TransferBufferLocation, TransferBufferUsage, VertexAttribute, VertexBufferDescription,
    VertexElementFormat, VertexInputRate, VertexInputState,
};
use sdl3::pixels::Color;
use sdl3::rect::Rect;
use sdl3::video::Window;
use std::collections::HashMap;

const VERT_SPV: &[u8] = include_bytes!("shaders/quad.vert.spv");
const FRAG_SPV: &[u8] = include_bytes!("shaders/quad.frag.spv");

#[repr(C)]
#[derive(Clone, Copy)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
}

struct GpuTex {
    texture: Texture<'static>,
}

pub struct GpuPresenter {
    device: Device,
    alpha: GraphicsPipeline,
    add: GraphicsPipeline,
    sampler: Sampler,
    textures: HashMap<String, GpuTex>,
    target_format: TextureFormat,
    last_frame: Option<Frame>,
    frozen: Option<Texture<'static>>,
    scene: Option<Texture<'static>>,
    last_output: Option<Texture<'static>>,
    target_size: (u32, u32),
    present_fence: Option<Fence>,
    _video: Option<sdl3::VideoSubsystem>,
    _sdl: Option<sdl3::Sdl>,
}

impl GpuPresenter {
    pub fn offscreen() -> Result<Self, String> {
        let sdl = sdl3::init().map_err(|e| e.to_string())?;
        let video = sdl.video().map_err(|e| e.to_string())?;
        let device = Device::new(ShaderFormat::SPIRV, true).map_err(|e| e.to_string())?;
        let mut presenter = Self::from_device(device, TextureFormat::R8g8b8a8Unorm)?;
        presenter._video = Some(video);
        presenter._sdl = Some(sdl);
        Ok(presenter)
    }

    pub fn for_window(window: &Window) -> Result<Self, String> {
        let device = Device::new(ShaderFormat::SPIRV, true)
            .map_err(|e| e.to_string())?
            .with_window(window)
            .map_err(|e| e.to_string())?;
        let format = device.get_swapchain_texture_format(window);
        Self::from_device(device, format)
    }

    fn from_device(device: Device, format: TextureFormat) -> Result<Self, String> {
        let vert = device
            .create_shader()
            .with_code(ShaderFormat::SPIRV, VERT_SPV, ShaderStage::Vertex)
            .with_uniform_buffers(1)
            .with_entrypoint(c"main")
            .build()
            .map_err(|e| e.to_string())?;
        let frag = device
            .create_shader()
            .with_code(ShaderFormat::SPIRV, FRAG_SPV, ShaderStage::Fragment)
            .with_samplers(1)
            .with_entrypoint(c"main")
            .build()
            .map_err(|e| e.to_string())?;
        let alpha = pipeline(&device, &vert, &frag, format, false)?;
        let add = pipeline(&device, &vert, &frag, format, true)?;
        let sampler = device
            .create_sampler(
                SamplerCreateInfo::new()
                    .with_min_filter(Filter::Nearest)
                    .with_mag_filter(Filter::Nearest)
                    .with_mipmap_mode(SamplerMipmapMode::Nearest)
                    .with_address_mode_u(SamplerAddressMode::ClampToEdge)
                    .with_address_mode_v(SamplerAddressMode::ClampToEdge)
                    .with_address_mode_w(SamplerAddressMode::ClampToEdge),
            )
            .map_err(|e| e.to_string())?;
        Ok(Self {
            device,
            alpha,
            add,
            sampler,
            textures: HashMap::new(),
            target_format: format,
            last_frame: None,
            frozen: None,
            scene: None,
            last_output: None,
            target_size: (0, 0),
            present_fence: None,
            _video: None,
            _sdl: None,
        })
    }

    fn wait_present(&mut self) -> Result<(), String> {
        if let Some(fence) = self.present_fence.take() {
            self.device
                .wait_fences(true, &[fence])
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn pump_uploads(&mut self, store: &Store) -> Result<(), String> {
        self.wait_present()?;
        for id in store.take_evicted() {
            self.textures.remove(&id);
        }
        let mut jobs = Vec::new();
        for id in store.upload_ids() {
            let Some((w, h, pixels, frame, drop_static)) = store.take_cpu_upload(&id) else {
                continue;
            };
            jobs.push((id, w, h, pixels, frame, drop_static));
        }
        if !jobs.is_empty() {
            self.upload_batch(&jobs)?;
            for (id, w, h, _, frame, drop_static) in &jobs {
                store
                    .stats
                    .uploads
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                store.mark_gpu(id, *frame, (*w as u64) * (*h as u64) * 4, *drop_static);
            }
        }
        for id in store.take_evicted() {
            self.textures.remove(&id);
        }
        Ok(())
    }

    fn upload_batch(
        &mut self,
        jobs: &[(String, u32, u32, Vec<u8>, usize, bool)],
    ) -> Result<(), String> {
        let mut transfers = Vec::with_capacity(jobs.len());
        let mut rewrites = Vec::with_capacity(jobs.len());
        for (id, w, h, pixels, _, _) in jobs {
            let need = (*w as usize).saturating_mul(*h as usize).saturating_mul(4);
            if pixels.len() < need {
                return Err(format!("upload {id}: pixels cortos"));
            }
            let mut rewrite = false;
            if let Some(existing) = self.textures.get(id) {
                if existing.texture.width() == *w && existing.texture.height() == *h {
                    rewrite = true;
                } else {
                    self.textures.remove(id);
                }
            }
            if !rewrite {
                let texture = self
                    .device
                    .create_texture(
                        TextureCreateInfo::new()
                            .with_type(TextureType::_2D)
                            .with_format(TextureFormat::R8g8b8a8Unorm)
                            .with_usage(TextureUsage::SAMPLER)
                            .with_width(*w)
                            .with_height(*h)
                            .with_layer_count_or_depth(1)
                            .with_num_levels(1)
                            .with_sample_count(sdl3::gpu::SampleCount::NoMultiSampling),
                    )
                    .map_err(|e| e.to_string())?;
                self.textures.insert(id.clone(), GpuTex { texture });
            }
            let transfer = self
                .device
                .create_transfer_buffer()
                .with_usage(TransferBufferUsage::UPLOAD)
                .with_size(need as u32)
                .build()
                .map_err(|e| e.to_string())?;
            {
                let mut map = transfer.map::<u8>(&self.device, false);
                map.mem_mut()[..need].copy_from_slice(&pixels[..need]);
                map.unmap();
            }
            transfers.push(transfer);
            rewrites.push(rewrite);
        }
        let commands = self
            .device
            .acquire_command_buffer()
            .map_err(|e| e.to_string())?;
        let copy = self
            .device
            .begin_copy_pass(&commands)
            .map_err(|e| e.to_string())?;
        for (((id, w, h, _, frame, _), transfer), rewrite) in
            jobs.iter().zip(transfers.iter()).zip(rewrites.iter())
        {
            let tex = &self.textures[id].texture;
            copy.upload_to_gpu_texture(
                TextureTransferInfo::new()
                    .with_transfer_buffer(transfer)
                    .with_offset(0),
                TextureRegion::new()
                    .with_texture(tex)
                    .with_width(*w)
                    .with_height(*h)
                    .with_depth(1),
                *rewrite || *frame > 0,
            );
        }
        self.device.end_copy_pass(copy);
        let fence = commands
            .submit_and_acquire_fence(&self.device)
            .map_err(|e| e.to_string())?;
        self.device
            .wait_fences(true, &[fence])
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn render_offscreen(
        &mut self,
        store: &Store,
        frame: &Frame,
        out_w: u32,
        out_h: u32,
    ) -> Result<Vec<u8>, String> {
        self.submit_offscreen(store, frame, out_w, out_h)?;
        self.capture(store, out_w, out_h)
    }

    pub fn submit_offscreen(
        &mut self,
        store: &Store,
        frame: &Frame,
        out_w: u32,
        out_h: u32,
    ) -> Result<(), String> {
        self.pump_uploads(store)?;
        self.ensure_targets(out_w, out_h)?;
        let commands = self
            .device
            .acquire_command_buffer()
            .map_err(|e| e.to_string())?;
        self.compose(&commands, store, frame, out_w, out_h, false)?;
        let fence = commands
            .submit_and_acquire_fence(&self.device)
            .map_err(|e| e.to_string())?;
        self.device
            .wait_fences(true, &[fence])
            .map_err(|e| e.to_string())?;
        store
            .stats
            .submits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    pub fn capture(&mut self, store: &Store, out_w: u32, out_h: u32) -> Result<Vec<u8>, String> {
        let Some(target) = self.last_output.as_ref() else {
            return Err("capture sin submit".into());
        };
        let commands = self
            .device
            .acquire_command_buffer()
            .map_err(|e| e.to_string())?;
        let transfer = self.record_download(&commands, target, out_w, out_h)?;
        let fence = commands
            .submit_and_acquire_fence(&self.device)
            .map_err(|e| e.to_string())?;
        self.device
            .wait_fences(true, &[fence])
            .map_err(|e| e.to_string())?;
        let bytes = (out_w as usize) * (out_h as usize) * 4;
        let map = transfer.map::<u8>(&self.device, false);
        let pixels = map.mem()[..bytes].to_vec();
        map.unmap();
        store
            .stats
            .readbacks
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(pixels)
    }

    pub fn present_window(
        &mut self,
        window: &Window,
        store: &Store,
        frame: &Frame,
    ) -> Result<(), String> {
        self.pump_uploads(store)?;
        let (out_w, out_h) = window.size_in_pixels();
        self.ensure_targets(out_w, out_h)?;
        let mut commands = self
            .device
            .acquire_command_buffer()
            .map_err(|e| e.to_string())?;
        let Some(swapchain) = commands
            .wait_and_acquire_swapchain_texture(window)
            .map_err(|e| e.to_string())?
        else {
            commands.cancel();
            return Ok(());
        };
        // SAFETY: la textura del swapchain es SDL-managed y vive hasta el submit de este command buffer.
        let mut target: Texture<'static> = unsafe { std::mem::transmute(swapchain) };
        self.compose_to(&commands, &mut target, store, frame, out_w, out_h)?;
        let fence = commands
            .submit_and_acquire_fence(&self.device)
            .map_err(|e| e.to_string())?;
        self.present_fence = Some(fence);
        store
            .stats
            .submits
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn ensure_targets(&mut self, out_w: u32, out_h: u32) -> Result<(), String> {
        if self.target_size == (out_w, out_h)
            && self.scene.is_some()
            && self.frozen.is_some()
            && self.last_output.is_some()
        {
            return Ok(());
        }
        self.wait_present()?;
        self.scene = Some(self.color_target(out_w, out_h)?);
        self.frozen = Some(self.color_target(out_w, out_h)?);
        self.last_output = Some(self.color_target(out_w, out_h)?);
        self.target_size = (out_w, out_h);
        Ok(())
    }

    fn color_target(&self, w: u32, h: u32) -> Result<Texture<'static>, String> {
        self.device
            .create_texture(
                TextureCreateInfo::new()
                    .with_type(TextureType::_2D)
                    .with_format(self.target_format)
                    .with_usage(TextureUsage::COLOR_TARGET | TextureUsage::SAMPLER)
                    .with_width(w)
                    .with_height(h)
                    .with_layer_count_or_depth(1)
                    .with_num_levels(1)
                    .with_sample_count(sdl3::gpu::SampleCount::NoMultiSampling),
            )
            .map_err(|e| e.to_string())
    }

    fn compose(
        &mut self,
        commands: &sdl3::gpu::CommandBuffer,
        store: &Store,
        frame: &Frame,
        out_w: u32,
        out_h: u32,
        _window: bool,
    ) -> Result<(), String> {
        let mut output = self.last_output.take().expect("output");
        let result = self.compose_to(commands, &mut output, store, frame, out_w, out_h);
        self.last_output = Some(output);
        result
    }

    fn compose_to(
        &mut self,
        commands: &sdl3::gpu::CommandBuffer,
        output: &mut Texture<'static>,
        store: &Store,
        frame: &Frame,
        out_w: u32,
        out_h: u32,
    ) -> Result<(), String> {
        if let Some(wipe) = frame.wipe.as_ref() {
            if let Some(prev) = self.last_frame.clone() {
                let mut frozen = self.frozen.take().expect("frozen");
                self.draw_frame(commands, &mut frozen, store, &prev, out_w, out_h)?;
                self.frozen = Some(frozen);
            }
            let mut scene = self.scene.take().expect("scene");
            self.draw_frame(commands, &mut scene, store, frame, out_w, out_h)?;
            self.scene = Some(scene);
            self.blit_wipe(commands, output, frame, wipe, out_w, out_h)?;
        } else {
            self.draw_frame(commands, output, store, frame, out_w, out_h)?;
            self.last_frame = Some(frame.clone());
        }
        Ok(())
    }

    fn draw_frame(
        &self,
        commands: &sdl3::gpu::CommandBuffer,
        target: &mut Texture,
        store: &Store,
        frame: &Frame,
        out_w: u32,
        out_h: u32,
    ) -> Result<(), String> {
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
        let mut vertices = Vec::new();
        let mut draws = Vec::new();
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
            let x = bx as f32 + quad.dst[0] * sx;
            let y = by as f32 + quad.dst[1] * sy;
            let w = quad.dst[2] * sx;
            let h = quad.dst[3] * sy;
            let [mut u0, mut v0, mut u1, mut v1] = if placeholder {
                [0.0, 0.0, 1.0, 1.0]
            } else {
                quad.src
            };
            if !placeholder && quad.flip_h {
                std::mem::swap(&mut u0, &mut u1);
            }
            if !placeholder && quad.flip_v {
                std::mem::swap(&mut v0, &mut v1);
            }
            let c = if placeholder {
                DRAW_DEBUG_NOT_READY
            } else {
                quad.color
            };
            let corners = oriented_corners(
                x,
                y,
                w,
                h,
                if placeholder { 0.0 } else { quad.angle },
                quad.center[0] * sx,
                quad.center[1] * sy,
            );
            let clip = match quad.clip {
                Some(logical) => match super::frame::map_logical_clip(
                    logical, bx as f32, by as f32, sx, sy, out_w, out_h,
                )
                .and_then(|mapped| super::frame::intersect_clip(mapped, viewport))
                {
                    Some((cx, cy, cw, ch)) => Rect::new(cx, cy, cw, ch),
                    None => continue,
                },
                None => Rect::new(viewport.0, viewport.1, viewport.2, viewport.3),
            };
            let base = vertices.len();
            vertices.extend_from_slice(&[
                Vertex {
                    pos: corners[0],
                    uv: [u0, v0],
                    color: c,
                },
                Vertex {
                    pos: corners[1],
                    uv: [u1, v0],
                    color: c,
                },
                Vertex {
                    pos: corners[2],
                    uv: [u1, v1],
                    color: c,
                },
                Vertex {
                    pos: corners[0],
                    uv: [u0, v0],
                    color: c,
                },
                Vertex {
                    pos: corners[2],
                    uv: [u1, v1],
                    color: c,
                },
                Vertex {
                    pos: corners[3],
                    uv: [u0, v1],
                    color: c,
                },
            ]);
            draws.push((
                tex.to_string(),
                if placeholder {
                    Blend::Alpha
                } else {
                    quad.blend
                },
                Some(clip),
                base as u32,
            ));
        }

        let vertex_bytes = (vertices.len() * std::mem::size_of::<Vertex>()) as u32;
        let vertex_buffer = if vertex_bytes == 0 {
            None
        } else {
            Some(self.upload_vertices(&vertices)?)
        };

        let color = [ColorTargetInfo::default()
            .with_texture(target)
            .with_load_op(LoadOp::CLEAR)
            .with_store_op(StoreOp::STORE)
            .with_clear_color(Color::RGB(0, 0, 0))];
        let pass = self
            .device
            .begin_render_pass(commands, &color, None)
            .map_err(|e| e.to_string())?;
        commands.push_vertex_uniform_data(0, &[out_w.max(1) as f32, out_h.max(1) as f32, 0.0, 0.0]);
        if let Some(buffer) = vertex_buffer.as_ref() {
            pass.bind_vertex_buffers(
                0,
                &[BufferBinding::new().with_buffer(buffer).with_offset(0)],
            );
            for (tex, blend, clip, first) in &draws {
                let pipeline = match blend {
                    Blend::Alpha => &self.alpha,
                    Blend::Add => &self.add,
                };
                pass.bind_graphics_pipeline(pipeline);
                if let Some(rect) = clip {
                    pass.set_scissor(*rect);
                } else {
                    pass.set_scissor(Rect::new(0, 0, out_w, out_h));
                }
                let gpu = &self.textures[tex];
                pass.bind_fragment_samplers(
                    0,
                    &[TextureSamplerBinding::new()
                        .with_texture(&gpu.texture)
                        .with_sampler(&self.sampler)],
                );
                pass.draw_primitives(6, 1, *first as usize, 0);
            }
        }
        self.device.end_render_pass(pass);
        Ok(())
    }

    fn blit_wipe(
        &self,
        commands: &sdl3::gpu::CommandBuffer,
        output: &mut Texture<'static>,
        frame: &Frame,
        wipe: &super::frame::Wipe,
        out_w: u32,
        out_h: u32,
    ) -> Result<(), String> {
        let (bx, by, bw, bh) = crate::util::letterbox((out_w, out_h), frame.logical);
        let frozen = self.frozen.as_ref().expect("frozen");
        let scene = self.scene.as_ref().expect("scene");
        let mut vertices = Vec::new();
        push_quad(&mut vertices, 0.0, 0.0, out_w as f32, out_h as f32);
        let buffer = self.upload_vertices(&vertices)?;
        let color = [ColorTargetInfo::default()
            .with_texture(output)
            .with_load_op(LoadOp::CLEAR)
            .with_store_op(StoreOp::STORE)
            .with_clear_color(Color::RGB(0, 0, 0))];
        let pass = self
            .device
            .begin_render_pass(commands, &color, None)
            .map_err(|e| e.to_string())?;
        commands.push_vertex_uniform_data(0, &[out_w.max(1) as f32, out_h.max(1) as f32, 0.0, 0.0]);
        pass.bind_vertex_buffers(
            0,
            &[BufferBinding::new().with_buffer(&buffer).with_offset(0)],
        );
        pass.bind_graphics_pipeline(&self.alpha);
        pass.set_scissor(Rect::new(0, 0, out_w, out_h));
        pass.bind_fragment_samplers(
            0,
            &[TextureSamplerBinding::new()
                .with_texture(frozen)
                .with_sampler(&self.sampler)],
        );
        pass.draw_primitives(6, 1, 0, 0);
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
            self.device.end_render_pass(pass);
            return Ok(());
        };
        pass.bind_fragment_samplers(
            0,
            &[TextureSamplerBinding::new()
                .with_texture(scene)
                .with_sampler(&self.sampler)],
        );
        for [cx, cy, cw, ch] in &wipe.rects {
            let Some((x, y, w, h)) = super::frame::map_logical_clip(
                [*cx, *cy, *cw, *ch],
                bx as f32,
                by as f32,
                sx,
                sy,
                out_w,
                out_h,
            )
            .and_then(|mapped| super::frame::intersect_clip(mapped, viewport)) else {
                continue;
            };
            pass.set_scissor(Rect::new(x, y, w, h));
            pass.draw_primitives(6, 1, 0, 0);
        }
        self.device.end_render_pass(pass);
        Ok(())
    }

    fn upload_vertices(&self, vertices: &[Vertex]) -> Result<Buffer, String> {
        let bytes = std::mem::size_of_val(vertices) as u32;
        let buffer = self
            .device
            .create_buffer()
            .with_usage(BufferUsageFlags::VERTEX)
            .with_size(bytes)
            .build()
            .map_err(|e| e.to_string())?;
        let transfer = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::UPLOAD)
            .with_size(bytes)
            .build()
            .map_err(|e| e.to_string())?;
        {
            let mut map = transfer.map::<u8>(&self.device, false);
            let raw = unsafe {
                std::slice::from_raw_parts(vertices.as_ptr() as *const u8, bytes as usize)
            };
            map.mem_mut()[..bytes as usize].copy_from_slice(raw);
            map.unmap();
        }
        let commands = self
            .device
            .acquire_command_buffer()
            .map_err(|e| e.to_string())?;
        let copy = self
            .device
            .begin_copy_pass(&commands)
            .map_err(|e| e.to_string())?;
        copy.upload_to_gpu_buffer(
            TransferBufferLocation::new()
                .with_transfer_buffer(&transfer)
                .with_offset(0),
            BufferRegion::new()
                .with_buffer(&buffer)
                .with_offset(0)
                .with_size(bytes),
            false,
        );
        self.device.end_copy_pass(copy);
        let fence = commands
            .submit_and_acquire_fence(&self.device)
            .map_err(|e| e.to_string())?;
        self.device
            .wait_fences(true, &[fence])
            .map_err(|e| e.to_string())?;
        Ok(buffer)
    }

    fn record_download(
        &self,
        commands: &sdl3::gpu::CommandBuffer,
        texture: &Texture,
        w: u32,
        h: u32,
    ) -> Result<TransferBuffer, String> {
        let bytes = (w as usize) * (h as usize) * 4;
        let transfer = self
            .device
            .create_transfer_buffer()
            .with_usage(TransferBufferUsage::DOWNLOAD)
            .with_size(bytes as u32)
            .build()
            .map_err(|e| e.to_string())?;
        let copy = self
            .device
            .begin_copy_pass(commands)
            .map_err(|e| e.to_string())?;
        // SAFETY: el copy pass, la textura y el transfer DOWNLOAD siguen vivos en este device.
        unsafe {
            sdl3::sys::gpu::SDL_DownloadFromGPUTexture(
                copy.raw(),
                &sdl3::sys::gpu::SDL_GPUTextureRegion {
                    texture: texture.raw(),
                    mip_level: 0,
                    layer: 0,
                    x: 0,
                    y: 0,
                    z: 0,
                    w,
                    h,
                    d: 1,
                },
                &sdl3::sys::gpu::SDL_GPUTextureTransferInfo {
                    transfer_buffer: transfer.raw(),
                    offset: 0,
                    pixels_per_row: w,
                    rows_per_layer: h,
                },
            );
        }
        self.device.end_copy_pass(copy);
        Ok(transfer)
    }
}

fn oriented_corners(x: f32, y: f32, w: f32, h: f32, angle: f32, cx: f32, cy: f32) -> [[f32; 2]; 4] {
    let pts = [[x, y], [x + w, y], [x + w, y + h], [x, y + h]];
    if angle == 0.0 {
        return pts;
    }
    let (ox, oy) = (x + cx, y + cy);
    let rad = angle.to_radians();
    let (s, c) = (rad.sin(), rad.cos());
    pts.map(|[px, py]| {
        let dx = px - ox;
        let dy = py - oy;
        [ox + dx * c - dy * s, oy + dx * s + dy * c]
    })
}

fn push_quad(vertices: &mut Vec<Vertex>, x: f32, y: f32, w: f32, h: f32) {
    let c = [1.0, 1.0, 1.0, 1.0];
    vertices.extend_from_slice(&[
        Vertex {
            pos: [x, y],
            uv: [0.0, 0.0],
            color: c,
        },
        Vertex {
            pos: [x + w, y],
            uv: [1.0, 0.0],
            color: c,
        },
        Vertex {
            pos: [x + w, y + h],
            uv: [1.0, 1.0],
            color: c,
        },
        Vertex {
            pos: [x, y],
            uv: [0.0, 0.0],
            color: c,
        },
        Vertex {
            pos: [x + w, y + h],
            uv: [1.0, 1.0],
            color: c,
        },
        Vertex {
            pos: [x, y + h],
            uv: [0.0, 1.0],
            color: c,
        },
    ]);
}

fn pipeline(
    device: &Device,
    vert: &sdl3::gpu::Shader,
    frag: &sdl3::gpu::Shader,
    format: TextureFormat,
    additive: bool,
) -> Result<GraphicsPipeline, String> {
    let blend = if additive {
        ColorTargetBlendState::new()
            .with_enable_blend(true)
            .with_src_color_blendfactor(BlendFactor::SrcAlpha)
            .with_dst_color_blendfactor(BlendFactor::One)
            .with_color_blend_op(BlendOp::Add)
            .with_src_alpha_blendfactor(BlendFactor::One)
            .with_dst_alpha_blendfactor(BlendFactor::One)
            .with_alpha_blend_op(BlendOp::Add)
    } else {
        ColorTargetBlendState::new()
            .with_enable_blend(true)
            .with_src_color_blendfactor(BlendFactor::SrcAlpha)
            .with_dst_color_blendfactor(BlendFactor::OneMinusSrcAlpha)
            .with_color_blend_op(BlendOp::Add)
            .with_src_alpha_blendfactor(BlendFactor::One)
            .with_dst_alpha_blendfactor(BlendFactor::OneMinusSrcAlpha)
            .with_alpha_blend_op(BlendOp::Add)
    };
    device
        .create_graphics_pipeline()
        .with_primitive_type(PrimitiveType::TriangleList)
        .with_vertex_shader(vert)
        .with_fragment_shader(frag)
        .with_vertex_input_state(
            VertexInputState::new()
                .with_vertex_buffer_descriptions(&[VertexBufferDescription::new()
                    .with_slot(0)
                    .with_pitch(std::mem::size_of::<Vertex>() as u32)
                    .with_input_rate(VertexInputRate::Vertex)])
                .with_vertex_attributes(&[
                    VertexAttribute::new()
                        .with_format(VertexElementFormat::Float2)
                        .with_location(0)
                        .with_buffer_slot(0)
                        .with_offset(0),
                    VertexAttribute::new()
                        .with_format(VertexElementFormat::Float2)
                        .with_location(1)
                        .with_buffer_slot(0)
                        .with_offset(8),
                    VertexAttribute::new()
                        .with_format(VertexElementFormat::Float4)
                        .with_location(2)
                        .with_buffer_slot(0)
                        .with_offset(16),
                ]),
        )
        .with_rasterizer_state(
            RasterizerState::new()
                .with_fill_mode(FillMode::Fill)
                .with_cull_mode(CullMode::None),
        )
        .with_target_info(
            GraphicsPipelineTargetInfo::new().with_color_target_descriptions(&[
                ColorTargetDescription::new()
                    .with_format(format)
                    .with_blend_state(blend),
            ]),
        )
        .build()
        .map_err(|e| e.to_string())
}

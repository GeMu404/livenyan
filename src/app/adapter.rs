//! Arma un `Frame` desde la escena. El presenter no lee LSB.

use super::Drawn;
use super::scene::{
    draw_alpha, gal_animation_frame, motion_ignores_host_alpha, picture_present_floor,
    picture_source_needs_decode, waits_for_picture,
};
use crate::assets::{Assets, IMAGE_EXTS};
use crate::config::Config;
use crate::interpolation::InterpolationMode;
use crate::lsb::{CmdType, Prop, expr::Value};
use crate::present::{Blend, DRAW_DEBUG_NO_SIZE, Frame, Quad, Ready, Store, Wipe};
use crate::scene::{Kind, Obj, TextItem, brightness_draw};
use crate::slider::{
    SliderPart, cg_caption_places, gauge_cell_len, gauge_fill_span, gauge_fraction, slider_size,
};
use crate::text::{TextRenderer, tcolor};
use crate::vm::Vm;
use std::collections::HashMap;
use std::sync::Arc;

pub(super) struct Adapter {
    pub store: Store,
    texts: HashMap<String, (u64, String)>,
    menu_starts: HashMap<String, f64>,
    solid_ready: bool,
    draw_debug: bool,
}

impl Adapter {
    pub(super) fn new() -> Self {
        let gpu_budget = if cfg!(target_os = "vita") {
            64 << 20
        } else {
            128 << 20
        };
        let threads = if cfg!(target_os = "vita") { 2 } else { 4 };
        let store = Store::new(threads, 32 << 20, gpu_budget);
        store.prepare_rgba("solid", 1, 1, vec![255, 255, 255, 255]);
        Self {
            store,
            texts: HashMap::new(),
            menu_starts: HashMap::new(),
            solid_ready: false,
            draw_debug: false,
        }
    }

    pub(super) fn prepare_source(&self, assets: &Assets, vm: &Vm, src: &str) {
        if src.is_empty() {
            return;
        }
        if let Some(img) = vm.vfs_image(src) {
            if self.store.state(src) == Ready::Missing {
                self.store.prepare_rgba(src, img.w, img.h, img.rgba.clone());
            }
            return;
        }
        let Some(name) = assets.data().resolve(src, IMAGE_EXTS) else {
            return;
        };
        if self.store.state(&name) != Ready::Missing {
            return;
        }
        if let Ok(bytes) = assets.data().read(&name) {
            self.store.prepare(&name, bytes.into());
        }
    }

    fn prepare_source_warm(&self, assets: &Assets, vm: &Vm, src: &str) {
        if src.is_empty() {
            return;
        }
        if vm.vfs_image(src).is_some() {
            self.prepare_source(assets, vm, src);
            return;
        }
        let Some(name) = assets.data().resolve(src, IMAGE_EXTS) else {
            return;
        };
        if self.store.state(&name) != Ready::Missing {
            return;
        }
        if let Ok(bytes) = assets.data().read(&name) {
            self.store.prepare_prefetch(&name, bytes.into());
        }
    }

    fn mark_no_size(&self, frame: &mut Frame, x: f32, y: f32, w: f32, h: f32) {
        if !self.draw_debug {
            return;
        }
        let w = if w > 0.0 { w } else { 32.0 };
        let h = if h > 0.0 { h } else { 32.0 };
        frame.solid(x, y, w, h, DRAW_DEBUG_NO_SIZE);
    }

    fn need_source(&self, assets: &Assets, vm: &Vm, src: &str) {
        if src.is_empty() {
            return;
        }
        self.prepare_source(assets, vm, src);
        self.store.mark_needed(&resolve_key(assets, vm, src));
    }

    pub(super) fn prepare_scene(&self, assets: &Assets, vm: &Vm, objects: &[Obj]) {
        self.store.begin_frame();
        for object in objects {
            if !vm.scene.effective_visible(object) {
                continue;
            }
            for source in object_sources(vm, object) {
                self.need_source(assets, vm, &source);
            }
            for item in &object.text {
                if let TextItem::Image { source, .. } = item {
                    self.need_source(assets, vm, source);
                    let key = resolve_key(assets, vm, source);
                    self.store.keep_cpu(&key);
                }
            }
            if let Some(cinema) = vm.cinema(&object.name) {
                for sprite in cinema.sprites_at(vm.now) {
                    self.need_source(assets, vm, &sprite.media);
                }
            }
        }
        if let Some((name, _)) = vm.modal_menu()
            && let Some(menu) = vm.scene.get(&name)
        {
            for prop in [
                Prop::BORDERSOURCETL,
                Prop::BORDERSOURCETC,
                Prop::BORDERSOURCETR,
                Prop::BORDERSOURCECL,
                Prop::BORDERSOURCECC,
                Prop::BORDERSOURCECR,
                Prop::BORDERSOURCEBL,
                Prop::BORDERSOURCEBC,
                Prop::BORDERSOURCEBR,
                Prop::CHECKSOURCE,
            ] {
                self.need_source(assets, vm, &menu.str(prop));
            }
        }
    }

    pub(super) fn warm_scripts(&self, assets: &Assets, vm: &Vm) {
        for name in vm.warm_image_names() {
            self.prepare_source_warm(assets, vm, &name);
        }
    }

    pub(super) fn request_visible_frames(&mut self, assets: &Assets, vm: &Vm, objects: &[Obj]) {
        for object in objects {
            if !vm.scene.effective_visible(object) {
                continue;
            }
            if let Some(cinema) = vm.cinema(&object.name) {
                for sprite in cinema.sprites_at(vm.now) {
                    let key = resolve_key(assets, vm, &sprite.media);
                    self.store.mark_needed(&key);
                    let delays = self.animation_delays(&key);
                    if let Some(frame) = gal_animation_frame(&delays, sprite.shown_ms) {
                        self.store.request_frame(&key, frame);
                    }
                }
                continue;
            }
            match object.kind {
                Kind::Image | Kind::Button | Kind::Tile => {
                    let src = button_source(vm, object);
                    if src.is_empty() {
                        continue;
                    }
                    let key = resolve_key(assets, vm, &src);
                    self.store.mark_needed(&key);
                    let frame = object.display_frame();
                    self.store.request_frame(&key, frame);
                }
                Kind::Particle => {
                    let src = object.str(Prop::SOURCE);
                    let key = resolve_key(assets, vm, &src);
                    self.store.mark_needed(&key);
                    for sprite in vm.particles_of(&object.name) {
                        let frame = vm.particle_frame(&object.name, sprite.age_ms);
                        self.store.request_frame(&key, frame);
                    }
                }
                Kind::Menu if vm.prevmenus.contains_key(&object.name) => {
                    let menu = vm.prevmenus[&object.name].clone();
                    for (i, button) in menu.buttons.iter().enumerate() {
                        if !vm.prevmenu_item_visible(&object.name, i, &button.name) {
                            continue;
                        }
                        let src = vm.prevmenu_button_image(
                            &object.name,
                            i,
                            button,
                            menu.hover == Some(i),
                        );
                        let key = resolve_key(assets, vm, src);
                        self.store.mark_needed(&key);
                        let started = *self
                            .menu_starts
                            .entry(format!("{}:{i}", object.name))
                            .or_insert(vm.now);
                        let delays = self.animation_delays(&key);
                        if let Some(frame) = gal_animation_frame(&delays, vm.now - started) {
                            self.store.request_frame(&key, frame);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn animation_delays(&self, key: &str) -> Vec<u32> {
        self.store.delays(key)
    }

    /// Publica en la caché las duraciones que el store ya decodificó.
    pub(super) fn publish_image_delays(&self, assets: &Assets, vm: &Vm, objects: &[Obj]) {
        let mut names = vm.warm_image_names();
        for object in objects {
            for source in object_sources(vm, object) {
                if !source.is_empty() {
                    names.push(source);
                }
            }
            if let Some(cinema) = vm.cinema(&object.name) {
                for sprite in cinema.sprites_at(vm.now) {
                    names.push(sprite.media);
                }
            }
        }
        for source in names {
            let key = resolve_key(assets, vm, &source);
            if self.store.size(&key).is_some() || self.store.state(&key) == Ready::Failed {
                assets.note_image_delays(&key, self.store.delays(&key));
            }
        }
    }

    pub(super) fn picture_ready(&self, assets: &Assets, vm: &Vm, objects: &[Obj]) -> bool {
        let image_ready = |source: &str| {
            if source.is_empty() {
                return true;
            }
            if vm.vfs_image(source).is_some() {
                return self.store.settled(source) || self.store.state(source) == Ready::Cpu;
            }
            let Some(name) = assets.data().resolve(source, IMAGE_EXTS) else {
                return true;
            };
            if !picture_source_needs_decode(&name) {
                return true;
            }
            matches!(
                self.store.state(&name),
                Ready::Gpu | Ready::Failed | Ready::Cpu
            )
        };
        let picture_floor = picture_present_floor(objects.iter().filter_map(|object| {
            if !vm.scene.effective_visible(object)
                || !matches!(
                    object.kind,
                    Kind::Image | Kind::Button | Kind::Tile | Kind::Slider
                )
            {
                return None;
            }
            let sourced = object_sources(vm, object).iter().any(|s| !s.is_empty());
            sourced.then_some(object.int(Prop::PRIORITY, 0))
        }));
        let in_picture = |priority: i64| match picture_floor {
            Some(floor) => waits_for_picture(priority, floor),
            None => true,
        };
        for object in objects {
            if !vm.scene.effective_visible(object) {
                continue;
            }
            if object.kind == Kind::Movie
                && object.get(Prop::PLAYING).is_some_and(Value::truthy)
                && vm.video_frame(&object.name).is_none()
            {
                return false;
            }
            let sourced_picture = matches!(
                object.kind,
                Kind::Image | Kind::Button | Kind::Tile | Kind::Slider | Kind::Particle
            ) || (object.kind == Kind::Caption
                && object.cmd == CmdType::CGCaption as u8);
            if sourced_picture && in_picture(object.int(Prop::PRIORITY, 0)) {
                for source in object_sources(vm, object) {
                    if !image_ready(&source) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub(super) fn build_frame(
        &mut self,
        assets: &Assets,
        vm: &mut Vm,
        objects: &[Obj],
        font: Option<&mut TextRenderer>,
        cfg: &Config,
        logical: (u32, u32),
        debug_layout: bool,
        draw_debug: bool,
        interpolation_mode: InterpolationMode,
        text_scale: f32,
        menu_hover: usize,
    ) -> (Frame, Vec<Drawn>) {
        let _ = interpolation_mode;
        if !self.solid_ready && self.store.state("solid") != Ready::Missing {
            self.solid_ready = true;
        }
        self.draw_debug = draw_debug && !debug_layout;
        let mut frame = Frame::new(logical);
        frame.draw_debug = self.draw_debug;
        let mut drawn = Vec::new();
        let mut font = font;
        for (z, object) in objects.iter().enumerate() {
            if !vm.scene.effective_visible(object) {
                continue;
            }
            let (x0, y0) = vm.scene.abs_pos(object);
            let (qx, qy) = vm.quake_draw_offset(&object.name);
            let (x, y) = (x0 + qx, y0 + qy);
            let (mut alpha, additive) = if motion_ignores_host_alpha(&object.str(Prop::SOURCE)) {
                (255, false)
            } else {
                draw_alpha(object.int(Prop::ALPHA, 255))
            };
            if let Some(factor) = vm.wipe_alpha_factor(&object.name) {
                alpha = (f64::from(alpha) * factor).round().clamp(0.0, 255.0) as u8;
            }
            let clip = vm.scene.display_clip(object).map(|(cx, cy, cw, ch)| {
                [
                    cx.round() as i32,
                    cy.round() as i32,
                    cw.round().max(1.0) as u32 as i32,
                    ch.round().max(1.0) as u32 as i32,
                ]
            });
            drawn.push(Drawn {
                name: object.name.clone(),
                z,
                rect: (
                    x as f32,
                    y as f32,
                    object.int(Prop::WIDTH, 0) as f32,
                    object.int(Prop::HEIGHT, 0) as f32,
                ),
                alpha,
                status: "drawn",
                extra: String::new(),
            });
            if debug_layout {
                if object.kind == Kind::Menu
                    && let Some(menu) = vm.prevmenus.get(&object.name)
                {
                    for (index, button) in menu.buttons.iter().enumerate() {
                        if !vm.prevmenu_item_visible(&object.name, index, &button.name) {
                            continue;
                        }
                        outline(
                            &mut frame,
                            x as f32 + button.x as f32,
                            y as f32 + button.y as f32,
                            button.w.max(1) as f32,
                            button.h.max(1) as f32,
                        );
                    }
                } else {
                    let (ow, oh) = (
                        object.int(Prop::WIDTH, 0).max(1) as f32,
                        object.int(Prop::HEIGHT, 0).max(1) as f32,
                    );
                    outline(&mut frame, x as f32, y as f32, ow, oh);
                    if matches!(object.kind, Kind::Image | Kind::Button | Kind::Tile) {
                        let src = button_source(vm, object);
                        if !src.is_empty() {
                            let key = resolve_key(assets, vm, &src);
                            let index = object.display_frame();
                            let (want, uploaded, pending) = self.store.frame_status(&key);
                            let delays = self.store.delays(&key).len();
                            let uploaded = uploaded
                                .map(|frame| frame.to_string())
                                .unwrap_or_else(|| "-".into());
                            let label = format!(
                                "z{z} i{index} w{want} u{uploaded} d{delays}{}",
                                if pending { " p" } else { "" }
                            );
                            push_label(
                                &mut frame,
                                self,
                                font.as_deref_mut(),
                                &label,
                                x as f32,
                                y as f32,
                            );
                        }
                    }
                }
                continue;
            }
            if let Some(cinema) = vm.cinema(&object.name) {
                let sprites = cinema.sprites_at(vm.now);
                let texts = cinema.texts_at(vm.now);
                let (movie_w, movie_h) = (cinema.movie.width, cinema.movie.height);
                for sprite in sprites {
                    let key = resolve_key(assets, vm, &sprite.media);
                    let delays = self.animation_delays(&key);
                    if let Some(frame_index) = gal_animation_frame(&delays, sprite.shown_ms) {
                        self.store.request_frame(&key, frame_index);
                    }
                    let Some((iw, ih)) = self.store.size(&key) else {
                        let (fw, fh) = sprite
                            .clip
                            .map(|(_, _, cw, ch)| (cw, ch))
                            .unwrap_or((32.0, 32.0));
                        self.mark_no_size(
                            &mut frame,
                            x as f32 + sprite.x,
                            y as f32 + sprite.y,
                            fw * sprite.scale_x,
                            fh * sprite.scale_y,
                        );
                        continue;
                    };
                    let (src_uv, clip_x, clip_y, src_w, src_h) =
                        if let Some((cl, ct, cw, ch)) = sprite.clip {
                            let left = cl.max(0.0).min(iw as f32);
                            let top = ct.max(0.0).min(ih as f32);
                            let width = cw.min(iw as f32 - left).max(0.0);
                            let height = ch.min(ih as f32 - top).max(0.0);
                            (
                                [
                                    left / iw as f32,
                                    top / ih as f32,
                                    (left + width) / iw as f32,
                                    (top + height) / ih as f32,
                                ],
                                left,
                                top,
                                width,
                                height,
                            )
                        } else {
                            ([0.0, 0.0, 1.0, 1.0], 0.0, 0.0, iw as f32, ih as f32)
                        };
                    let width = src_w * sprite.scale_x;
                    let height = src_h * sprite.scale_y;
                    if width <= 0.0 || height <= 0.0 {
                        continue;
                    }
                    let dx = x as f32 + sprite.x + clip_x * sprite.scale_x;
                    let dy = y as f32 + sprite.y + clip_y * sprite.scale_y;
                    let sprite_alpha = ((alpha as u16 * sprite.alpha as u16) / 255) as u8;
                    push_quad(
                        &mut frame,
                        &key,
                        dx,
                        dy,
                        width,
                        height,
                        src_uv,
                        [1.0, 1.0, 1.0, sprite_alpha as f32 / 255.0],
                        additive,
                        sprite.angle_deg,
                        [
                            sprite.pivot[0] * sprite.scale_x - clip_x * sprite.scale_x,
                            sprite.pivot[1] * sprite.scale_y - clip_y * sprite.scale_y,
                        ],
                        sprite.flip_h,
                        sprite.flip_v,
                        clip,
                    );
                }
                if let Some(font) = font.as_deref_mut() {
                    for (index, text) in texts.into_iter().enumerate() {
                        if text.value.is_empty() {
                            continue;
                        }
                        let id = format!("cinema:{}:{index}", object.name);
                        let stamp = format!(
                            "{}:{}:{}:{text_scale}",
                            text.value, text.font_height, text.color
                        );
                        let stale = self.texts.get(&id).is_none_or(|(_, extra)| extra != &stamp);
                        let width = (movie_w as f32 - text.x.max(0.0)).ceil().max(1.0) as u32;
                        let height = (movie_h as f32 - text.y.max(0.0))
                            .ceil()
                            .max(text.font_height as f32)
                            as u32;
                        if stale {
                            let px = font.size_for_cell_height(text.font_height as f32)
                                * text_scale.max(1.0);
                            let rendered = font.render(
                                &[TextItem::Char(text.value.clone())],
                                ((width as f32) * text_scale.max(1.0)).round().max(1.0) as u32,
                                ((height as f32) * text_scale.max(1.0)).round().max(1.0) as u32,
                                px,
                                tcolor(i64::from(text.color), 255),
                                false,
                            );
                            self.store
                                .update_video(&id, rendered.w, rendered.h, rendered.rgba);
                            self.texts.insert(id.clone(), (0, stamp));
                        }
                        push_quad(
                            &mut frame,
                            &id,
                            x as f32 + text.x,
                            y as f32 + text.y,
                            width as f32,
                            height as f32,
                            [0.0, 0.0, 1.0, 1.0],
                            [
                                1.0,
                                1.0,
                                1.0,
                                ((alpha as u16 * text.alpha as u16) / 255) as f32 / 255.0,
                            ],
                            additive,
                            0.0,
                            [0.0, 0.0],
                            false,
                            false,
                            clip,
                        );
                    }
                }
                continue;
            }
            match object.kind {
                Kind::Image | Kind::Button | Kind::Tile => {
                    let src = button_source(vm, object);
                    if src.is_empty() {
                        continue;
                    }
                    let key = resolve_key(assets, vm, &src);
                    let mut frame_index = object.display_frame();
                    if interpolation_mode != InterpolationMode::Off
                        && let Some((current, next, progress)) =
                            vm.animation_frame_blend(&object.name, &self.animation_delays(&key))
                    {
                        frame_index = current;
                        if progress > 0.0 && next != current {
                            if let Some((bw, bh, pixels)) = self.store.peek_pixels(&key, next) {
                                let blend = format!("{key}#blend");
                                self.store.update_video(&blend, bw, bh, pixels);
                            }
                        }
                    }
                    self.store.request_frame(&key, frame_index);
                    let Some((iw, ih)) = self.store.size(&key) else {
                        self.mark_no_size(
                            &mut frame,
                            x as f32,
                            y as f32,
                            object.int(Prop::WIDTH, 0) as f32,
                            object.int(Prop::HEIGHT, 0) as f32,
                        );
                        continue;
                    };
                    let ow = object.int(Prop::WIDTH, 0);
                    let oh = object.int(Prop::HEIGHT, 0);
                    let base_w = if ow > 0 { ow as f64 } else { f64::from(iw) };
                    let base_h = if oh > 0 { oh as f64 } else { f64::from(ih) };
                    let (dx, dy, dw, dh) = if object.kind == Kind::Tile {
                        (x, y, base_w as f32, base_h as f32)
                    } else {
                        let (vx, vy, vw, vh) = vm.scene.placed_rect(object, base_w, base_h);
                        (vx, vy, vw as f32, vh as f32)
                    };
                    let brightness = if motion_ignores_host_alpha(&object.str(Prop::SOURCE)) {
                        0
                    } else {
                        object.int(Prop::BRIGHTNESS, 0)
                    };
                    let (rgb, white) = brightness_draw(brightness);
                    let color = [
                        rgb as f32 / 255.0,
                        rgb as f32 / 255.0,
                        rgb as f32 / 255.0,
                        alpha as f32 / 255.0,
                    ];
                    if object.kind == Kind::Tile {
                        let mut ty = 0.0;
                        while ty < dh {
                            let mut tx = 0.0;
                            while tx < dw {
                                let cw = (iw as f32).min(dw - tx);
                                let ch = (ih as f32).min(dh - ty);
                                push_quad(
                                    &mut frame,
                                    &key,
                                    dx as f32 + tx,
                                    dy as f32 + ty,
                                    cw,
                                    ch,
                                    [0.0, 0.0, cw / iw as f32, ch / ih as f32],
                                    color,
                                    additive,
                                    0.0,
                                    [0.0, 0.0],
                                    false,
                                    false,
                                    clip,
                                );
                                tx += iw as f32;
                            }
                            ty += ih as f32;
                        }
                    } else {
                        let motion = motion_ignores_host_alpha(&object.str(Prop::SOURCE));
                        let (zx, zy) = if motion { (1.0, 1.0) } else { object.zoom_xy() };
                        let (ox, oy) = if motion {
                            (0.0, 0.0)
                        } else {
                            (
                                object.int(Prop::OFFSETX, 0) as f64 * zx,
                                object.int(Prop::OFFSETY, 0) as f64 * zy,
                            )
                        };
                        let (flip_h, flip_v) = object.flip_xy();
                        push_quad(
                            &mut frame,
                            &key,
                            dx as f32,
                            dy as f32,
                            dw,
                            dh,
                            [0.0, 0.0, 1.0, 1.0],
                            color,
                            additive,
                            object.angle_deg() as f32,
                            [ox as f32, oy as f32],
                            flip_h,
                            flip_v,
                            clip,
                        );
                    }
                    if object.kind != Kind::Tile
                        && interpolation_mode == InterpolationMode::Crossfade
                        && let Some((_, next, progress)) =
                            vm.animation_frame_blend(&object.name, &self.animation_delays(&key))
                        && progress > 0.0
                        && next != frame_index
                        && self.store.state(&format!("{key}#blend")) != Ready::Missing
                    {
                        let motion = motion_ignores_host_alpha(&object.str(Prop::SOURCE));
                        let (zx, zy) = if motion { (1.0, 1.0) } else { object.zoom_xy() };
                        let (ox, oy) = if motion {
                            (0.0, 0.0)
                        } else {
                            (
                                object.int(Prop::OFFSETX, 0) as f64 * zx,
                                object.int(Prop::OFFSETY, 0) as f64 * zy,
                            )
                        };
                        let (flip_h, flip_v) = object.flip_xy();
                        let mut blend_color = color;
                        blend_color[3] = (alpha as f32 / 255.0) * progress as f32;
                        push_quad(
                            &mut frame,
                            &format!("{key}#blend"),
                            dx as f32,
                            dy as f32,
                            dw,
                            dh,
                            [0.0, 0.0, 1.0, 1.0],
                            blend_color,
                            additive,
                            object.angle_deg() as f32,
                            [ox as f32, oy as f32],
                            flip_h,
                            flip_v,
                            clip,
                        );
                    }
                    if white > 0 {
                        frame.solid(
                            dx as f32,
                            dy as f32,
                            dw,
                            dh,
                            [
                                1.0,
                                1.0,
                                1.0,
                                (alpha as f32 / 255.0) * (white as f32 / 255.0),
                            ],
                        );
                    }
                    if object.kind == Kind::Button
                        && !object.str(Prop::TEXT).is_empty()
                        && let Some(font) = font.as_deref_mut()
                    {
                        self.push_text(
                            &mut frame,
                            font,
                            assets,
                            vm,
                            object,
                            cfg,
                            logical,
                            (dx, dy),
                            alpha,
                            additive,
                            text_scale,
                            clip,
                        );
                    }
                }
                Kind::Movie => {
                    let Some(video) = vm.video_frame_pair(&object.name, vm.now) else {
                        self.mark_no_size(
                            &mut frame,
                            x as f32,
                            y as f32,
                            object.int(Prop::WIDTH, 0) as f32,
                            object.int(Prop::HEIGHT, 0) as f32,
                        );
                        continue;
                    };
                    let pixels = if video.progress < 1.0 {
                        video
                            .previous
                            .map(|(pixels, _, _, _)| pixels)
                            .unwrap_or(video.current)
                    } else {
                        video.current
                    };
                    let id = format!("video:{}", object.name);
                    self.store.mark_needed(&id);
                    self.store
                        .update_video(&id, video.width, video.height, pixels.to_vec());
                    let ow = object.int(Prop::WIDTH, 0);
                    let oh = object.int(Prop::HEIGHT, 0);
                    let dw = if ow > 0 {
                        ow as f32
                    } else {
                        video.width as f32
                    };
                    let dh = if oh > 0 {
                        oh as f32
                    } else {
                        video.height as f32
                    };
                    push_quad(
                        &mut frame,
                        &id,
                        x as f32,
                        y as f32,
                        dw,
                        dh,
                        [0.0, 0.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, alpha as f32 / 255.0],
                        additive,
                        0.0,
                        [0.0, 0.0],
                        false,
                        false,
                        clip,
                    );
                }
                Kind::Fire => {
                    let Some((fw, fh, rgba)) = vm.fire_frame(&object.name) else {
                        self.mark_no_size(
                            &mut frame,
                            x as f32,
                            y as f32,
                            object.int(Prop::WIDTH, 0) as f32,
                            object.int(Prop::HEIGHT, 0) as f32,
                        );
                        continue;
                    };
                    let id = format!("fire:{}", object.name);
                    self.store.mark_needed(&id);
                    self.store.update_video(&id, fw, fh, rgba);
                    let (zx, zy) = object.zoom_xy();
                    push_quad(
                        &mut frame,
                        &id,
                        x as f32,
                        y as f32,
                        (fw as f64 * zx).max(1.0) as f32,
                        (fh as f64 * zy).max(1.0) as f32,
                        [0.0, 0.0, 1.0, 1.0],
                        [1.0, 1.0, 1.0, alpha as f32 / 255.0],
                        additive,
                        0.0,
                        [0.0, 0.0],
                        false,
                        false,
                        clip,
                    );
                }
                Kind::Particle => {
                    let src = object.str(Prop::SOURCE);
                    let key = resolve_key(assets, vm, &src);
                    let Some((iw, ih)) = self.store.size(&key) else {
                        self.mark_no_size(
                            &mut frame,
                            x as f32,
                            y as f32,
                            object.int(Prop::WIDTH, 0) as f32,
                            object.int(Prop::HEIGHT, 0) as f32,
                        );
                        continue;
                    };
                    for sprite in vm.particles_of(&object.name) {
                        let frame_index = vm.particle_frame(&object.name, sprite.age_ms);
                        self.store.request_frame(&key, frame_index);
                        push_quad(
                            &mut frame,
                            &key,
                            x as f32 + sprite.x as f32,
                            y as f32 + sprite.y as f32,
                            iw as f32,
                            ih as f32,
                            [0.0, 0.0, 1.0, 1.0],
                            [1.0, 1.0, 1.0, alpha as f32 / 255.0],
                            additive,
                            sprite.angle as f32,
                            [iw as f32 * 0.5, ih as f32 * 0.5],
                            false,
                            false,
                            clip,
                        );
                    }
                }
                Kind::Box => {
                    let col = object.get(Prop::COLOR).map(|v| v.as_int());
                    let fill = matches!(col, Some(c) if c >= 0 && c != 0x1FFF_FFFF);
                    let ow = object.int(Prop::WIDTH, 0);
                    let oh = object.int(Prop::HEIGHT, 0);
                    if !fill || ow <= 0 || oh <= 0 {
                        continue;
                    }
                    let c = tcolor(col.unwrap(), alpha);
                    frame.solid(
                        x as f32,
                        y as f32,
                        ow as f32,
                        oh as f32,
                        [
                            c[0] as f32 / 255.0,
                            c[1] as f32 / 255.0,
                            c[2] as f32 / 255.0,
                            c[3] as f32 / 255.0,
                        ],
                    );
                }
                Kind::Caption if object.cmd == CmdType::CGCaption as u8 => {
                    self.push_cg_caption(
                        &mut frame, assets, vm, object, x, y, alpha, additive, clip,
                    );
                }
                Kind::Message | Kind::Caption | Kind::Edit | Kind::Memo => {
                    if let Some(font) = font.as_deref_mut() {
                        self.push_text(
                            &mut frame,
                            font,
                            assets,
                            vm,
                            object,
                            cfg,
                            logical,
                            (x, y),
                            alpha,
                            additive,
                            text_scale,
                            clip,
                        );
                    }
                    if matches!(object.kind, Kind::Edit | Kind::Memo)
                        && vm.active_edit_name() == Some(object.name.as_str())
                    {
                        let height = object.int(Prop::HEIGHT, 0).max(1) as f32;
                        let width = object.int(Prop::WIDTH, 0).max(1) as f32;
                        let font_height = object
                            .get(Prop::FONTHEIGHT)
                            .map(|v| v.as_f64() as f32)
                            .filter(|v| *v > 0.0)
                            .unwrap_or(cfg.text.size);
                        let color = object
                            .get(Prop::FONTCOLOR)
                            .map(|v| tcolor(v.as_int(), alpha))
                            .unwrap_or(cfg.text.color);
                        let caret_x =
                            x as f32 + object.int(Prop::CARETX, 0).clamp(0, width as i64) as f32;
                        let caret_y = if object.kind == Kind::Memo {
                            y as f32 + object.int(Prop::CARETY, 0).max(0) as f32
                        } else {
                            y as f32
                        };
                        let caret_h = if object.kind == Kind::Memo {
                            font_height.max(1.0)
                        } else {
                            height
                        };
                        frame.solid(
                            caret_x,
                            caret_y,
                            1.0,
                            caret_h,
                            [
                                color[0] as f32 / 255.0,
                                color[1] as f32 / 255.0,
                                color[2] as f32 / 255.0,
                                color[3] as f32 / 255.0,
                            ],
                        );
                    }
                }
                Kind::Menu if vm.prevmenus.contains_key(&object.name) => {
                    let menu = vm.prevmenus[&object.name].clone();
                    for (i, button) in menu.buttons.iter().enumerate() {
                        if !vm.prevmenu_item_visible(&object.name, i, &button.name) {
                            continue;
                        }
                        let src = vm.prevmenu_button_image(
                            &object.name,
                            i,
                            button,
                            menu.hover == Some(i),
                        );
                        let key = resolve_key(assets, vm, src);
                        let started = *self
                            .menu_starts
                            .entry(format!("{}:{i}", object.name))
                            .or_insert(vm.now);
                        let delays = self.animation_delays(&key);
                        if let Some(frame_index) = gal_animation_frame(&delays, vm.now - started) {
                            self.store.request_frame(&key, frame_index);
                        }
                        self.push_image(
                            &mut frame,
                            assets,
                            vm,
                            src,
                            x + button.x as f64,
                            y + button.y as f64,
                            None,
                            alpha,
                            additive,
                            0.0,
                            [0.0, 0.0],
                            false,
                            false,
                            clip,
                        );
                    }
                }
                Kind::Slider if object.cmd == CmdType::GaugeNew as u8 => {
                    self.push_gauge(&mut frame, assets, vm, object, x, y, alpha, additive, clip);
                }
                Kind::Slider => {
                    self.push_slider(&mut frame, assets, vm, object, x, y, alpha, additive, clip);
                }
                _ => {}
            }
        }
        if let Some((name, choices)) = vm.modal_menu() {
            self.push_modal_menu(
                &mut frame,
                vm,
                font.as_deref_mut(),
                &name,
                &choices,
                logical,
                menu_hover,
                cfg,
            );
        }
        if let Some(strips) = vm.geometric_wipe_strips(logical.0, logical.1) {
            frame.wipe = Some(Wipe {
                rects: strips
                    .into_iter()
                    .map(|(x, y, w, h)| [x, y, w as i32, h as i32])
                    .collect(),
            });
        }
        if let Some((r, g, b, a)) = vm.wipe_flash_rgba()
            && a > 0
        {
            frame.solid(
                0.0,
                0.0,
                logical.0 as f32,
                logical.1 as f32,
                [
                    r as f32 / 255.0,
                    g as f32 / 255.0,
                    b as f32 / 255.0,
                    a as f32 / 255.0,
                ],
            );
        }
        (frame, drawn)
    }

    fn push_gauge(
        &mut self,
        frame: &mut Frame,
        assets: &Assets,
        vm: &Vm,
        object: &Obj,
        x: f64,
        y: f64,
        alpha: u8,
        additive: bool,
        clip: Option<[i32; 4]>,
    ) {
        let src = object.str(Prop::SOURCE);
        let key = resolve_key(assets, vm, &src);
        let Some((iw, ih)) = self.store.size(&key) else {
            if !src.is_empty() {
                self.mark_no_size(
                    frame,
                    x as f32,
                    y as f32,
                    object.int(Prop::WIDTH, 0) as f32,
                    object.int(Prop::HEIGHT, 0) as f32,
                );
            }
            return;
        };
        let horizontal = object.int(Prop::ORIENTATION, 0) == 0;
        let along = if horizontal { iw } else { ih };
        let cell = gauge_cell_len(along, object.int(Prop::BARSIZE, 0));
        if cell == 0 {
            return;
        }
        let fraction = gauge_fraction(
            object.int(Prop::MIN, 0) as f64,
            object.int(Prop::MAX, 100) as f64,
            object.int(Prop::VALUE, 0) as f64,
        );
        let reverse = object.get(Prop::REVERSE).is_some_and(Value::truthy);
        let (origin, fill) = gauge_fill_span(cell, fraction, reverse);
        if fill == 0 {
            return;
        }
        let (sx, sy, sw, sh, dx, dy, dw, dh) = if horizontal {
            (
                origin,
                0,
                fill,
                ih,
                x as f32 + origin as f32,
                y as f32,
                fill as f32,
                ih as f32,
            )
        } else {
            (
                0,
                origin,
                iw,
                fill,
                x as f32,
                y as f32 + origin as f32,
                iw as f32,
                fill as f32,
            )
        };
        push_quad(
            frame,
            &key,
            dx,
            dy,
            dw,
            dh,
            uv_rect(sx, sy, sw, sh, iw, ih),
            [1.0, 1.0, 1.0, alpha as f32 / 255.0],
            additive,
            0.0,
            [0.0, 0.0],
            false,
            false,
            clip,
        );
    }

    fn push_cg_caption(
        &mut self,
        frame: &mut Frame,
        assets: &Assets,
        vm: &Vm,
        object: &Obj,
        x: f64,
        y: f64,
        alpha: u8,
        additive: bool,
        clip: Option<[i32; 4]>,
    ) {
        let src = object.str(Prop::SOURCE);
        let key = resolve_key(assets, vm, &src);
        let Some((sheet_w, sheet_h)) = self.store.size(&key) else {
            if !src.is_empty() {
                self.mark_no_size(
                    frame,
                    x as f32,
                    y as f32,
                    object.int(Prop::WIDTH, 0) as f32,
                    object.int(Prop::HEIGHT, 0) as f32,
                );
            }
            return;
        };
        let glyph_w = object.int(Prop::GLYPHWIDTH, 0).max(0) as u32;
        let glyph_h = object.int(Prop::GLYPHHEIGHT, 0).max(0) as u32;
        let places = cg_caption_places(
            &object.str(Prop::TEXT),
            &object.str(Prop::MAPTEXT),
            glyph_w,
            glyph_h,
            sheet_w,
            sheet_h,
            object.int(Prop::WIDTH, 0).max(0) as u32,
            object.int(Prop::HALIGN, 0).clamp(0, 2) as u8,
        );
        for (gx, gy, dx) in places {
            push_quad(
                frame,
                &key,
                x as f32 + dx as f32,
                y as f32,
                glyph_w as f32,
                glyph_h as f32,
                uv_rect(gx, gy, glyph_w, glyph_h, sheet_w, sheet_h),
                [1.0, 1.0, 1.0, alpha as f32 / 255.0],
                additive,
                0.0,
                [0.0, 0.0],
                false,
                false,
                clip,
            );
        }
    }

    fn push_slider(
        &mut self,
        frame: &mut Frame,
        assets: &Assets,
        vm: &Vm,
        object: &Obj,
        x: f64,
        y: f64,
        alpha: u8,
        additive: bool,
        clip: Option<[i32; 4]>,
    ) {
        let horizontal = object.int(Prop::ORIENTATION, 0) == 0;
        let bar_key = resolve_key(assets, vm, &object.str(Prop::SOURCE));
        let thumb_key = resolve_key(assets, vm, &object.str(Prop::THUMBSOURCE));
        let button_key = resolve_key(assets, vm, &object.str(Prop::BUTTONSOURCE));
        let bar_size = self.store.size(&bar_key);
        let thumb_size = self.store.size(&thumb_key);
        let button_size = self.store.size(&button_key);
        let bar_part = SliderPart::new(bar_size, 2, horizontal);
        let thumb_part = SliderPart::new(thumb_size, 3, horizontal);
        let button_part = SliderPart::new(button_size, 6, horizontal);
        let size = slider_size(
            object.int(Prop::WIDTH, 0),
            object.int(Prop::HEIGHT, 0),
            horizontal,
            bar_part,
            thumb_part,
            button_part,
        );
        let (width, height) = (size.width, size.height);
        if width == 0 || height == 0 {
            self.mark_no_size(
                frame,
                x as f32,
                y as f32,
                object.int(Prop::WIDTH, 0) as f32,
                object.int(Prop::HEIGHT, 0) as f32,
            );
            return;
        }
        if !object.str(Prop::SOURCE).is_empty() && bar_size.is_none() {
            self.mark_no_size(frame, x as f32, y as f32, width as f32, height as f32);
        }
        if !object.str(Prop::THUMBSOURCE).is_empty() && thumb_size.is_none() {
            self.mark_no_size(frame, x as f32, y as f32, width as f32, height as f32);
        }
        if !object.str(Prop::BUTTONSOURCE).is_empty() && button_size.is_none() {
            self.mark_no_size(frame, x as f32, y as f32, width as f32, height as f32);
        }
        let state = vm.slider_visual_state(&object.name);
        let min = object.int(Prop::MIN, 0) as f64;
        let max = object.int(Prop::MAX, 100) as f64;
        let value = object.int(Prop::VALUE, min as i64) as f64;
        let fraction = if max != min {
            ((value - min) / (max - min)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let color = [1.0, 1.0, 1.0, alpha as f32 / 255.0];
        if let (Some(part), Some((iw, ih))) = (bar_part, bar_size) {
            let (bar_w, bar_h) = part.cell_size;
            let source = part.source_rect(0);
            let (dx, dy, dw, dh) = if horizontal {
                (
                    x as f32,
                    y as f32 + (height.saturating_sub(bar_h) / 2) as f32,
                    width as f32,
                    bar_h.min(height) as f32,
                )
            } else {
                (
                    x as f32 + (width.saturating_sub(bar_w) / 2) as f32,
                    y as f32,
                    bar_w.min(width) as f32,
                    height as f32,
                )
            };
            push_quad(
                frame,
                &bar_key,
                dx,
                dy,
                dw,
                dh,
                uv_rect(source.0 as u32, source.1 as u32, source.2, source.3, iw, ih),
                color,
                additive,
                0.0,
                [0.0, 0.0],
                false,
                false,
                clip,
            );
            if part.frames > 1 && fraction > 0.0 {
                let filled = part.source_rect(1);
                let (fdx, fdy, fdw, fdh) = if horizontal {
                    (x as f32, dy, width as f32 * fraction as f32, dh)
                } else {
                    let fill_height = height as f32 * fraction as f32;
                    (dx, y as f32 + height as f32 - fill_height, dw, fill_height)
                };
                push_quad(
                    frame,
                    &bar_key,
                    fdx,
                    fdy,
                    fdw,
                    fdh,
                    uv_rect(filled.0 as u32, filled.1 as u32, filled.2, filled.3, iw, ih),
                    color,
                    additive,
                    0.0,
                    [0.0, 0.0],
                    false,
                    false,
                    clip,
                );
            }
        }
        if let (Some(part), Some((iw, ih))) = (button_part, button_size) {
            let states = (part.frames / 2).max(1);
            let state = state.min(states - 1);
            let second_state = if part.frames >= 2 {
                states + state
            } else {
                state
            };
            let first_src = part.source_rect(state);
            let second_src = part.source_rect(second_state);
            let (cell_w, cell_h) = part.cell_size;
            let rects = if horizontal {
                let by = y as f32 + (height.saturating_sub(cell_h) / 2) as f32;
                [
                    (x as f32, by, first_src),
                    (
                        x as f32 + width.saturating_sub(cell_w) as f32,
                        by,
                        second_src,
                    ),
                ]
            } else {
                let bx = x as f32 + (width.saturating_sub(cell_w) / 2) as f32;
                [
                    (bx, y as f32, first_src),
                    (
                        bx,
                        y as f32 + height.saturating_sub(cell_h) as f32,
                        second_src,
                    ),
                ]
            };
            for (dx, dy, source) in rects {
                push_quad(
                    frame,
                    &button_key,
                    dx,
                    dy,
                    cell_w as f32,
                    cell_h as f32,
                    uv_rect(source.0 as u32, source.1 as u32, source.2, source.3, iw, ih),
                    color,
                    additive,
                    0.0,
                    [0.0, 0.0],
                    false,
                    false,
                    clip,
                );
            }
        }
        if let (Some(part), Some((iw, ih))) = (thumb_part, thumb_size) {
            let source = part.source_rect(state.min(part.frames - 1));
            let (tw, th) = part.cell_size;
            let (thumb_x, thumb_y) = if horizontal {
                let button_extent = button_part.map(|part| part.cell_size.0).unwrap_or(0);
                let travel =
                    width.saturating_sub(button_extent.saturating_mul(2).saturating_add(tw));
                (
                    x as f32 + button_extent as f32 + (fraction * travel as f64) as f32,
                    y as f32 + (height.saturating_sub(th) / 2) as f32,
                )
            } else {
                let button_extent = button_part.map(|part| part.cell_size.1).unwrap_or(0);
                let travel =
                    height.saturating_sub(button_extent.saturating_mul(2).saturating_add(th));
                (
                    x as f32 + (width.saturating_sub(tw) / 2) as f32,
                    y as f32 + button_extent as f32 + (fraction * travel as f64) as f32,
                )
            };
            push_quad(
                frame,
                &thumb_key,
                thumb_x,
                thumb_y,
                tw as f32,
                th as f32,
                uv_rect(source.0 as u32, source.1 as u32, source.2, source.3, iw, ih),
                color,
                additive,
                0.0,
                [0.0, 0.0],
                false,
                false,
                clip,
            );
        }
    }

    fn push_image(
        &mut self,
        frame: &mut Frame,
        assets: &Assets,
        vm: &Vm,
        src: &str,
        x: f64,
        y: f64,
        clip_src: Option<(f32, f32, f32, f32)>,
        alpha: u8,
        additive: bool,
        angle: f32,
        center: [f32; 2],
        flip_h: bool,
        flip_v: bool,
        clip: Option<[i32; 4]>,
    ) {
        if src.is_empty() {
            return;
        }
        let key = resolve_key(assets, vm, src);
        let Some((iw, ih)) = self.store.size(&key) else {
            self.mark_no_size(frame, x as f32, y as f32, 0.0, 0.0);
            return;
        };
        let src_uv = if let Some((cl, ct, cw, ch)) = clip_src {
            [
                cl / iw as f32,
                ct / ih as f32,
                (cl + cw) / iw as f32,
                (ct + ch) / ih as f32,
            ]
        } else {
            [0.0, 0.0, 1.0, 1.0]
        };
        let (dw, dh) = if let Some((_, _, cw, ch)) = clip_src {
            (cw, ch)
        } else {
            (iw as f32, ih as f32)
        };
        push_quad(
            frame,
            &key,
            x as f32,
            y as f32,
            dw,
            dh,
            src_uv,
            [1.0, 1.0, 1.0, alpha as f32 / 255.0],
            additive,
            angle,
            center,
            flip_h,
            flip_v,
            clip,
        );
    }

    fn inline_images(
        &self,
        assets: &Assets,
        vm: &Vm,
        items: &[TextItem],
    ) -> HashMap<String, Arc<crate::gal::Image>> {
        let mut images = HashMap::new();
        for item in items {
            if let TextItem::Image { source, .. } = item {
                let key = resolve_key(assets, vm, source);
                if let Some(image) = self.store.cpu_image(&key) {
                    images.insert(source.clone(), image);
                } else if let Some(image) = vm.vfs_image(source) {
                    images.insert(source.clone(), image);
                }
            }
        }
        images
    }

    fn push_text(
        &mut self,
        frame: &mut Frame,
        font: &mut TextRenderer,
        assets: &Assets,
        vm: &Vm,
        object: &Obj,
        cfg: &Config,
        logical: (u32, u32),
        (x, y): (f64, f64),
        alpha: u8,
        additive: bool,
        text_scale: f32,
        clip: Option<[i32; 4]>,
    ) {
        let items = if matches!(object.kind, Kind::Message) {
            object.text.clone()
        } else {
            let text = object.str(Prop::TEXT);
            if text.is_empty() {
                return;
            }
            vec![TextItem::Char(text)]
        };
        if items.is_empty() {
            return;
        }
        let w = if object.int(Prop::WIDTH, 0) > 0 {
            object.int(Prop::WIDTH, 0) as u32
        } else {
            logical.0.saturating_sub(x.max(0.0) as u32).max(1)
        };
        let h = if object.int(Prop::HEIGHT, 0) > 0 {
            object.int(Prop::HEIGHT, 0) as u32
        } else {
            logical.1.saturating_sub(y.max(0.0) as u32).max(1)
        };
        let font_height = object
            .get(Prop::FONTHEIGHT)
            .map(|v| v.as_f64() as f32)
            .filter(|v| *v > 4.0)
            .unwrap_or(cfg.text.size);
        let color = object
            .get(Prop::FONTCOLOR)
            .map(|v| tcolor(v.as_int(), 255))
            .unwrap_or(cfg.text.color);
        let id = format!("text:{}", object.name);
        let stamp = format!("{}:{text_scale}:{font_height}", object.text_rev);
        let stale = self
            .texts
            .get(&object.name)
            .is_none_or(|(rev, extra)| *rev != object.text_rev || extra != &stamp);
        if stale {
            let px = font.size_for_cell_height(font_height) * text_scale.max(1.0);
            let rendered = font.render_aligned_with_images(
                &items,
                ((w as f32) * text_scale.max(1.0)).round().max(1.0) as u32,
                ((h as f32) * text_scale.max(1.0)).round().max(1.0) as u32,
                px,
                color,
                object
                    .get(Prop::FONTSHADOW)
                    .map(Value::truthy)
                    .unwrap_or(cfg.text.shadow),
                [0, 0, 0, 160],
                object.get(Prop::FONTBORDER).is_some_and(Value::truthy),
                [0, 0, 0, 255],
                object.int(Prop::HALIGN, 0).clamp(0, 2) as u8,
                &self.inline_images(assets, vm, &items),
            );
            self.store
                .update_video(&id, rendered.w, rendered.h, rendered.rgba);
            self.texts
                .insert(object.name.clone(), (object.text_rev, stamp));
        }
        push_quad(
            frame,
            &id,
            x as f32,
            y as f32,
            w as f32,
            h as f32,
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, alpha as f32 / 255.0],
            additive,
            0.0,
            [0.0, 0.0],
            false,
            false,
            clip,
        );
    }

    fn push_modal_menu(
        &mut self,
        frame: &mut Frame,
        vm: &Vm,
        mut font: Option<&mut TextRenderer>,
        name: &str,
        choices: &[String],
        logical: (u32, u32),
        hover: usize,
        cfg: &Config,
    ) {
        let menu = vm.scene.get(name);
        let measured = font.as_deref_mut().map(|font| {
            let px = menu
                .and_then(|object| object.get(Prop::FONTHEIGHT))
                .map(|value| value.as_f64() as f32)
                .filter(|value| *value > 0.0)
                .unwrap_or(cfg.text.size);
            choices
                .iter()
                .map(|choice| font.measure_text_width(choice, px))
                .fold(0.0_f32, f32::max)
                + 16.0
        });
        let (rect, rows) =
            super::menu::menu_geometry_with_width(choices, menu, logical.0, logical.1, measured);
        frame.solid(rect.x, rect.y, rect.w, rect.h, [0.05, 0.05, 0.08, 0.92]);
        let Some(font) = font else {
            return;
        };
        for (index, row) in rows.iter().enumerate() {
            let label = choices.get(index).map(String::as_str).unwrap_or("");
            if label.is_empty() {
                continue;
            }
            if hover == index {
                frame.solid(row.x, row.y, row.w, row.h, [0.25, 0.35, 0.55, 0.7]);
            }
            let id = format!("menu:{name}:{index}:{label}");
            if self.store.state(&id) == Ready::Missing {
                let rendered = font.render(
                    &[TextItem::Char(label.to_string())],
                    row.w.max(1.0) as u32,
                    row.h.max(1.0) as u32,
                    cfg.text.size,
                    [255, 255, 255, 255],
                    false,
                );
                self.store
                    .update_video(&id, rendered.w, rendered.h, rendered.rgba);
            }
            push_quad(
                frame,
                &id,
                row.x,
                row.y,
                row.w,
                row.h,
                [0.0, 0.0, 1.0, 1.0],
                [1.0, 1.0, 1.0, 1.0],
                false,
                0.0,
                [0.0, 0.0],
                false,
                false,
                None,
            );
        }
    }
}

pub(super) fn overlay_host_chrome(
    frame: &mut Frame,
    adapter: &mut Adapter,
    font: Option<&mut TextRenderer>,
    (lw, lh): (u32, u32),
    toolbar: bool,
    language: bool,
    fps: bool,
    options_open: bool,
    interpolation_mode: InterpolationMode,
    present_scale: crate::scale_filter::ScaleFilter,
    fps_value: u32,
    languages: &[crate::text_export::LanguageCatalog],
    language_selection: usize,
) {
    let mut font = font;
    let _ = (interpolation_mode, present_scale);
    if toolbar {
        frame.solid(0.0, 0.0, lw as f32, 48.0, [0.08, 0.09, 0.12, 0.92]);
        for (action, rect) in super::toolbar::toolbar_button_rects(lw) {
            frame.solid(rect.x, rect.y, rect.w, rect.h, [0.18, 0.2, 0.26, 0.95]);
            let label = match action {
                super::toolbar::ToolbarAction::Quit => "Quit",
                super::toolbar::ToolbarAction::Fullscreen => "Fullscreen",
                super::toolbar::ToolbarAction::Options => "Options",
                _ => "",
            };
            if !label.is_empty() {
                push_label(
                    frame,
                    adapter,
                    font.as_deref_mut(),
                    label,
                    rect.x + 8.0,
                    rect.y + 6.0,
                );
            }
        }
        if options_open {
            frame.solid(
                lw as f32 - 374.0,
                48.0,
                360.0,
                252.0,
                [0.1, 0.11, 0.14, 0.96],
            );
        }
    }
    if language {
        let (panel, rows) =
            super::toolbar::language_picker_rects((lw, lh), languages.len(), language_selection);
        frame.solid(panel.x, panel.y, panel.w, panel.h, [0.08, 0.09, 0.12, 0.96]);
        for (index, rect) in rows {
            let label = if index == 0 {
                "Original"
            } else {
                languages
                    .get(index - 1)
                    .map(|lang| lang.name.as_str())
                    .unwrap_or("")
            };
            if index == language_selection {
                frame.solid(rect.x, rect.y, rect.w, rect.h, [0.25, 0.35, 0.55, 0.8]);
            }
            push_label(
                frame,
                adapter,
                font.as_deref_mut(),
                label,
                rect.x + 8.0,
                rect.y + 6.0,
            );
        }
    }
    if fps {
        frame.solid(8.0, lh as f32 - 28.0, 72.0, 20.0, [0.0, 0.0, 0.0, 0.55]);
        push_label(
            frame,
            adapter,
            font,
            &format!("{fps_value} fps"),
            12.0,
            lh as f32 - 26.0,
        );
    }
}

fn push_label(
    frame: &mut Frame,
    adapter: &mut Adapter,
    font: Option<&mut TextRenderer>,
    text: &str,
    x: f32,
    y: f32,
) {
    let Some(font) = font else {
        return;
    };
    if text.is_empty() {
        return;
    }
    let id = format!("ui:{text}");
    if adapter.store.state(&id) == Ready::Missing {
        let w = font.measure_text_width(text, 16.0).ceil().max(1.0) as u32 + 4;
        let rendered = font.render(
            &[TextItem::Char(text.to_string())],
            w,
            20,
            16.0,
            [255, 255, 255, 255],
            false,
        );
        adapter
            .store
            .update_video(&id, rendered.w, rendered.h, rendered.rgba);
    }
    if let Some((w, h)) = adapter.store.size(&id) {
        push_quad(
            frame,
            &id,
            x,
            y,
            w as f32,
            h as f32,
            [0.0, 0.0, 1.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
            false,
            0.0,
            [0.0, 0.0],
            false,
            false,
            None,
        );
    }
}

fn object_sources(vm: &Vm, object: &Obj) -> Vec<String> {
    let mut sources = vec![object.str(Prop::SOURCE)];
    if object.kind == Kind::Slider {
        sources.push(object.str(Prop::THUMBSOURCE));
        sources.push(object.str(Prop::BUTTONSOURCE));
    } else if object.kind == Kind::Button {
        sources.push(object.str(Prop::HOVERSOURCE));
        sources.push(object.str(Prop::PRESSEDSOURCE));
    } else if object.kind == Kind::Menu
        && let Some(menu) = vm.prevmenus.get(&object.name)
    {
        for (index, button) in menu.buttons.iter().enumerate() {
            sources.push(
                vm.prevmenu_button_image(&object.name, index, button, menu.hover == Some(index))
                    .to_string(),
            );
        }
    }
    sources
}

pub(super) fn button_source(vm: &Vm, object: &Obj) -> String {
    if object.kind == Kind::Button {
        let hover = object
            .get(Prop::HOVERSOURCE)
            .map(Value::as_str)
            .unwrap_or_default();
        if !hover.is_empty() && vm.is_hovered(&object.name) {
            return hover;
        }
    }
    object.str(Prop::SOURCE)
}

pub(super) fn resolve_key(assets: &Assets, vm: &Vm, src: &str) -> String {
    if vm.vfs_image(src).is_some() {
        src.to_string()
    } else {
        assets
            .data()
            .resolve(src, IMAGE_EXTS)
            .unwrap_or_else(|| src.to_string())
    }
}

fn uv_rect(x: u32, y: u32, w: u32, h: u32, iw: u32, ih: u32) -> [f32; 4] {
    let iw = iw.max(1) as f32;
    let ih = ih.max(1) as f32;
    [
        x as f32 / iw,
        y as f32 / ih,
        (x + w) as f32 / iw,
        (y + h) as f32 / ih,
    ]
}

fn outline(frame: &mut Frame, x: f32, y: f32, w: f32, h: f32) {
    let c = [0.3, 0.9, 1.0, 1.0];
    frame.solid(x, y, w, 1.0, c);
    frame.solid(x, y + h - 1.0, w, 1.0, c);
    frame.solid(x, y, 1.0, h, c);
    frame.solid(x + w - 1.0, y, 1.0, h, c);
}

fn push_quad(
    frame: &mut Frame,
    tex: &str,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    src: [f32; 4],
    color: [f32; 4],
    additive: bool,
    angle: f32,
    center: [f32; 2],
    flip_h: bool,
    flip_v: bool,
    clip: Option<[i32; 4]>,
) {
    frame.quads.push(Quad {
        tex: tex.to_string(),
        dst: [x, y, w, h],
        src,
        color,
        blend: if additive { Blend::Add } else { Blend::Alpha },
        clip: clip.map(|[cx, cy, cw, ch]| [cx, cy, cw, ch]),
        angle,
        center,
        flip_h,
        flip_v,
    });
}

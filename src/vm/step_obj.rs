use super::{ROOT, TimerState, Vm, translate_component_text};
use crate::assets::IMAGE_EXTS;
use crate::lsb::expr::Value;
use crate::lsb::names::Prop;
use crate::lsb::{CmdType, Command};
use crate::scene::Kind;

impl Vm {
    /// ImgNew / MesNew / BoxNew / … / WaveNew: crea el objeto en escena.
    pub(crate) fn step_obj_new(&mut self, kind: CmdType, c: &Command) -> String {
        let mut props = self.props_of(c);
        if let Some(source) = props.get(&Prop::TEXT).map(Value::as_str)
            && let Some(translated) = translate_component_text(kind, &source, &self.translations)
        {
            props.insert(Prop::TEXT, Value::Str(translated));
        }
        let name = props
            .get(&Prop::NAME)
            .map(|v| v.as_str())
            .unwrap_or_default();
        let src = props
            .get(&Prop::SOURCE)
            .map(|v| v.as_str())
            .unwrap_or_default();
        let wants_movie = kind == CmdType::Cinema
            || src.to_ascii_lowercase().ends_with(".lcm")
            || src.to_ascii_lowercase().ends_with(".lmt");
        let movie = if wants_movie {
            match self.load_lcm_movie(&src) {
                Ok(Some(movie)) => Some(movie),
                Ok(None) if kind == CmdType::Cinema => {
                    log::warn!("Cinema {name:?}: no LiveCinema .lcm/.lmt for source {src:?}");
                    None
                }
                Ok(None) => None,
                Err(e) => {
                    log::warn!("{name:?}: cannot load movie: {e}");
                    None
                }
            }
        } else {
            None
        };
        if kind != CmdType::Cinema {
            let mut sources = vec![src.clone()];
            match kind {
                CmdType::SliderNew | CmdType::ScrollbarNew | CmdType::GaugeNew => {
                    sources.extend([
                        props
                            .get(&Prop::THUMBSOURCE)
                            .map(Value::as_str)
                            .unwrap_or_default(),
                        props
                            .get(&Prop::BUTTONSOURCE)
                            .map(Value::as_str)
                            .unwrap_or_default(),
                    ]);
                }
                CmdType::Button => {
                    sources.extend([
                        props
                            .get(&Prop::HOVERSOURCE)
                            .map(Value::as_str)
                            .unwrap_or_default(),
                        props
                            .get(&Prop::PRESSEDSOURCE)
                            .map(Value::as_str)
                            .unwrap_or_default(),
                    ]);
                }
                _ => {}
            }
            for source in sources.into_iter().filter(|source| !source.is_empty()) {
                if let Some(n) = self.assets.data().resolve(&source, IMAGE_EXTS) {
                    self.assets.request(&n);
                }
            }
        }
        let detail = format!(
            "name={name:?}{}",
            if src.is_empty() {
                String::new()
            } else {
                format!(" src={src:?}")
            }
        );
        if log::log_enabled!(log::Level::Debug) {
            let resolved = if let Some(movie) = &movie {
                format!(
                    "LiveCinema {}x{} / {} frames",
                    movie.width, movie.height, movie.duration_frames
                )
            } else if src.is_empty() {
                "-".to_string()
            } else {
                self.assets
                    .data()
                    .resolve(&src, IMAGE_EXTS)
                    .unwrap_or_else(|| "NOT FOUND".into())
            };
            let g = |p: u8| {
                props
                    .get(&p)
                    .map(|v| v.as_int().to_string())
                    .unwrap_or_else(|| "-".into())
            };
            log::debug!(
                "{} {name:?} parent={:?} (exists: {}) src={src:?} -> {resolved} pos=({},{}) size={}x{} prio={} alpha={} visible={}",
                c.name(),
                props
                    .get(&Prop::PARENT)
                    .map(|v| v.as_str())
                    .unwrap_or_default(),
                props
                    .get(&Prop::PARENT)
                    .map(|v| v.as_str())
                    .filter(|p| !p.is_empty())
                    .map(|p| p == ROOT || self.scene.get(&p).is_some())
                    .unwrap_or(true),
                g(Prop::LEFT),
                g(Prop::TOP),
                g(Prop::WIDTH),
                g(Prop::HEIGHT),
                g(Prop::PRIORITY),
                g(Prop::ALPHA),
                g(Prop::VISIBLE)
            );
            if resolved == "NOT FOUND" && movie.is_none() {
                log::warn!("asset not found: {src:?} for {name}");
            }
        }
        self.clear_clock(&name);
        if kind == CmdType::Cinema && movie.is_none() {
            // Sin pista de imagen LiveCinema compatible, queda el placeholder temporizado.
            let d = props
                .get(&Prop::DURATION)
                .map(|v| v.as_f64())
                .filter(|d| *d > 0.0)
                .unwrap_or(self.opts.cinema_ms);
            self.set_cinema_deadline(&name, self.now + if self.skip { 0.0 } else { d });
            self.warn(
                "unimpl:cmd Cinema (timed placeholder, no video decode)",
                "Cinema: video not decoded; timed placeholder",
            );
        }
        if kind == CmdType::Timer {
            let d = props
                .get(&Prop::DELAY)
                .map(|v| v.as_f64())
                .unwrap_or(0.0)
                .max(1.0);
            let paused = props.get(&Prop::PAUSED).is_some_and(Value::truthy);
            self.timers.insert(
                name.clone(),
                TimerState {
                    due_at: self.now + d,
                    paused_at: paused.then_some(self.now),
                },
            );
        } else {
            self.timers.remove(&name);
        }
        if log::log_enabled!(log::Level::Debug) {
            for (p, v) in &props {
                if crate::lsb::prop_name(*p).starts_with("ON") {
                    log::debug!(
                        "event prop: {} {name}.{} (id {}) = {:?}",
                        c.name(),
                        crate::lsb::prop_name(*p),
                        p,
                        v.as_str()
                    );
                }
            }
        }
        if !src.is_empty()
            && let Some((w, h)) = self.slider_asset_size(&src)
        {
            props.entry(Prop::ORIGWIDTH).or_insert(Value::Int(w as i64));
            props
                .entry(Prop::ORIGHEIGHT)
                .or_insert(Value::Int(h as i64));
            // La hoja de CGCaption es el alfabeto, no la caja del texto.
            // `text.html` lista `PR_WIDTH`; el valor 0 como tamaño del texto
            // es **no confirmado**.
            if kind != CmdType::CGCaption {
                props.entry(Prop::WIDTH).or_insert(Value::Int(w as i64));
                props.entry(Prop::HEIGHT).or_insert(Value::Int(h as i64));
            }
        }
        // La hoja del gauge mide la barra y la de disminución. El largo visible
        // es `BARSIZE`, no el ancho entero. Manual sin nombre de `BARSIZE`:
        // **no confirmado**.
        if kind == CmdType::GaugeNew {
            let bar = props.get(&Prop::BARSIZE).map(Value::as_int).unwrap_or(0);
            if bar > 0 {
                if props
                    .get(&Prop::ORIENTATION)
                    .map(Value::as_int)
                    .unwrap_or(0)
                    == 0
                {
                    props.insert(Prop::WIDTH, Value::Int(bar));
                } else {
                    props.insert(Prop::HEIGHT, Value::Int(bar));
                }
            }
        }
        self.scene
            .create_as(&name, Kind::from_cmd(c.kind), c.kind, props);
        // Después de create: ObjDel deja el slot en Gone y watch_anim no
        // encuentra objeto. Si corre antes, el GAL nuevo nace sin anim y
        // se queda en el frame 0 (las preview de PrevMenu no pasan por aquí).
        if matches!(
            kind,
            CmdType::ImgNew | CmdType::Button | CmdType::MapImgNew | CmdType::TileNew
        ) && !src.is_empty()
            && movie.is_none()
        {
            self.watch_anim(&name, &src);
        }
        // graphic.html: el tile anima en repetición si el SOURCE es un GAL.
        if kind == CmdType::TileNew
            && let Some(object) = self.scene.get_mut(&name)
            && object.get(Prop::REPEAT).is_none()
        {
            object.props.insert(Prop::REPEAT, Value::Bool(true));
        }
        if kind == CmdType::PrevMenuNew {
            self.load_prevmenu(&name, &src);
        }
        if kind == CmdType::ParticleNew {
            self.start_particles(&name, c);
        }
        if kind == CmdType::FireNew {
            self.start_fire(&name);
        }
        if let Some(movie) = movie {
            self.start_lcm_movie(&name, movie);
        }
        self.object_defined(&name);
        detail
    }
}

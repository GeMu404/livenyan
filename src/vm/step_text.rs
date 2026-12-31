use super::{HistoryEntry, State, Vm};
use crate::lsb::Command;
use crate::lsb::expr::{Value, eval};
use crate::lsb::names::Prop;
use crate::scene::TextItem;

fn object_image_sources(object: &crate::scene::Obj) -> Vec<String> {
    let mut sources = vec![
        object.str(Prop::SOURCE),
        object.str(Prop::THUMBSOURCE),
        object.str(Prop::BUTTONSOURCE),
        object.str(Prop::HOVERSOURCE),
        object.str(Prop::PRESSEDSOURCE),
    ];
    sources.retain(|source| !source.is_empty());
    sources
}

fn message_lineage(scene: &crate::scene::Scene) -> std::collections::HashSet<String> {
    let mut keep = std::collections::HashSet::new();
    for object in scene.live() {
        if object.kind != crate::scene::Kind::Message {
            continue;
        }
        let mut current = object.name.clone();
        for _ in 0..64 {
            if !keep.insert(current.clone()) {
                break;
            }
            let Some(parent) = scene
                .get(&current)
                .map(|object| object.str(Prop::PARENT))
                .filter(|parent| !parent.is_empty())
            else {
                break;
            };
            current = parent;
        }
    }
    keep
}

fn flip_specified(scene: &crate::scene::Scene, name: &str, targets: &[String]) -> bool {
    let mut current = name.to_string();
    for _ in 0..64 {
        if targets.iter().any(|target| target == &current) {
            return true;
        }
        let Some(parent) = scene
            .get(&current)
            .map(|object| object.str(Prop::PARENT))
            .filter(|parent| !parent.is_empty())
        else {
            return false;
        };
        current = parent;
    }
    false
}

fn redact(s: &str, show: bool) -> String {
    if show {
        format!("{s:?}")
    } else {
        format!("<{} chars>", s.chars().count())
    }
}

impl Vm {
    /// TextIns: traduce, avanza el pc y reproduce. `step` retorna de inmediato.
    pub(crate) fn step_text_ins(&mut self, pc: usize, c: &Command, next: usize, show: bool) {
        let target = self.eval(c.expr("Target")).as_str();
        let mut tw = c.text().cloned().unwrap_or_default();
        let frame = self
            .frames
            .last()
            .expect("TextIns has an active script frame");
        let translation_key = format!(
            "{}:line={}:command={pc}:field=Text",
            frame.script.name, c.line_no
        );
        if let Some(translated) = self.translations.get(&translation_key)
            && !tw.replace_translation_text(translated)
        {
            log::debug!(
                "skipping translation with missing or invalid runtime placeholders: {translation_key}"
            );
        }
        let mut detail = format!("target={target:?} chars={}", tw.char_count());
        if show {
            detail += &format!(" text={}", redact(&tw.plain_text(), true));
        }
        self.trace(c, detail);
        if let Some(f) = self.frames.last_mut() {
            f.pc = next;
        }
        let wait = self.eval_bool(c.expr("Wait"), true);
        let keep_history = self.eval_bool(c.expr("Hist"), false);
        let read_script = self
            .frames
            .last()
            .map(|frame| frame.script.name.clone())
            .unwrap_or_default();
        let already_read = self.note_text_read(&read_script, pc);
        self.run_text(&target, &tw, wait, keep_history, already_read);
    }

    /// TextClr: vacía el texto mostrado del objeto.
    pub(crate) fn step_text_clr(&mut self, c: &Command) {
        let t = self.eval(c.expr("Target")).as_str();
        if let Some(o) = self.scene.get_mut(&t) {
            o.text.clear();
            o.shown = 0;
            o.text_rev += 1;
        }
    }

    /// Flip. Una sola pasada de dibujo: no hay framebuffer de atrás.
    ///
    /// **fuente primaria** `graphic.html`: `FL_OUT` manda los targets a 裏 y deja
    /// el resto en 表; `FL_STAY` deja los targets en 表 y manda el resto a 裏.
    /// Targets vacíos: `FL_STAY` intercambia 表/裏; `FL_OUT` superpone 裏 sobre 表.
    /// `Delete` borra lo que queda en 裏. El padre sigue al hijo.
    ///
    /// Los cuadros de mensaje y sus padres no cambian de superficie en un Flip
    /// sin targets (**interpretación I12**): si no, el novel system pierde el
    /// cuadro al cambiar de CG.
    ///
    /// Wipe (`WP_*`): **fuente primaria** `graphic.html`.
    /// - `0` NONE, `1` FADE; `12`–`14` WHITE/BLACK/FLASH → overlay (I7).
    /// - Recortes de I6, incluida la máscara.
    /// - Mosaico y wipes de píxel → fundido (**interpretación I6**).
    pub(crate) fn step_flip(&mut self, c: &Command) -> String {
        let wipe = self.eval(c.expr("Wipe")).as_int();
        let t = self.eval(c.expr("Time")).as_f64().max(0.0);
        let reverse = self.eval_bool(c.expr("Reverse"), false);
        let act = self.eval(c.expr("Act")).as_int();
        let del = self.eval_bool(c.expr("Delete"), false);
        let params: Vec<Value> = c.exprs("Param").iter().map(|e| eval(e, self)).collect();
        let source = self.eval(c.expr("Source")).as_str();
        if super::wipe::mask_wipe(wipe)
            && let Some(resolved) = self
                .assets
                .data()
                .resolve(&source, crate::assets::IMAGE_EXTS)
        {
            self.assets.request(&resolved);
        }
        let _stop_event = self.eval_bool(c.expr("StopEvent"), false);
        let _difference_only = self.eval_bool(c.expr("DifferenceOnly"), false);
        let targets: Vec<String> = c
            .exprs("Targets")
            .iter()
            .flat_map(|e| {
                eval(e, self)
                    .as_str()
                    .split(['\r', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            })
            .collect();
        let stay = (act == 1) != reverse;
        let plan = self.plan_flip(stay, del, &targets);
        let label = super::wipe::wipe_label(wipe);
        if wipe != 0 {
            match wipe {
                super::wipe::WP_WHITE => {
                    self.wipe_flash = Some(super::wipe::WipeFlash::white_black(self.now, t, true));
                }
                super::wipe::WP_BLACK => {
                    self.wipe_flash = Some(super::wipe::WipeFlash::white_black(self.now, t, false));
                }
                super::wipe::WP_FLASH => {
                    self.wipe_flash = Some(super::wipe::WipeFlash::flash(self.now, t));
                }
                1 => {}
                n if super::wipe::geometric_wipe(n) => {}
                _ => log::debug!("Flip wipe {label}: using fade interpretation (I6)"),
            }
        }
        // El fundido es de las dos superficies. El Time es el del comando.
        // WHITE/BLACK/FLASH siguen en su overlay.
        let color_overlay = matches!(
            wipe,
            super::wipe::WP_WHITE | super::wipe::WP_BLACK | super::wipe::WP_FLASH
        );
        if t > 0.0 && !self.skip && wipe != 0 && !color_overlay {
            let (out, inn) = if plan.fade_out {
                (plan.fade.clone(), plan.fade_in.clone())
            } else {
                (Vec::new(), plan.fade.clone())
            };
            self.wipe_fade = Some(super::wipe::WipeFade {
                started_at: self.now,
                dur_ms: t,
                wipe,
                param1: params.first().map(Value::as_int).unwrap_or(0),
                param2: params.get(1).map(Value::as_int).unwrap_or(0),
                reverse,
                source,
                out: out.into_iter().collect(),
                inn: inn.into_iter().collect(),
            });
        } else {
            self.wipe_fade = None;
        }
        self.request_flip_images(&plan);
        self.warm_stack();
        let defer = t > 0.0 && !self.skip;
        if defer {
            self.flip_plan = Some(plan);
            self.state = State::WaitUntil {
                until: self.now + t,
                skippable: true,
            };
        } else {
            self.flip_plan = None;
            self.apply_flip_plan(plan);
        }
        format!(
            "wipe={label} {t}ms act={act} reverse={reverse} targets={} delete={del}",
            targets.len()
        )
    }

    fn plan_flip(&self, stay: bool, delete: bool, targets: &[String]) -> super::FlipPlan {
        let keep = if targets.is_empty() {
            message_lineage(&self.scene)
        } else {
            std::collections::HashSet::new()
        };
        let front = self.surface_roots(false, &keep);
        let back = self.surface_roots(true, &keep);
        if targets.is_empty() {
            if stay {
                let scrap = if delete { front.clone() } else { Vec::new() };
                let park = if delete { Vec::new() } else { front.clone() };
                return super::FlipPlan {
                    fade: front,
                    fade_in: back.clone(),
                    fade_out: true,
                    park,
                    restore: back,
                    scrap,
                };
            }
            return super::FlipPlan {
                fade: back.clone(),
                fade_in: Vec::new(),
                fade_out: false,
                park: Vec::new(),
                restore: back,
                scrap: Vec::new(),
            };
        }
        let moving: Vec<String> = if stay {
            front
                .into_iter()
                .filter(|name| !flip_specified(&self.scene, name, targets))
                .collect()
        } else {
            self.scene
                .live()
                .filter(|object| !self.scene.on_back(&object.name))
                .filter(|object| flip_specified(&self.scene, &object.name, targets))
                .filter(|object| {
                    let parent = object.str(Prop::PARENT);
                    crate::scene::is_surface_parent(&parent)
                        || !flip_specified(&self.scene, &parent, targets)
                })
                .map(|object| object.name.clone())
                .collect()
        };
        let scrap = if delete { moving.clone() } else { Vec::new() };
        let park = if delete { Vec::new() } else { moving.clone() };
        super::FlipPlan {
            fade: moving,
            fade_in: Vec::new(),
            fade_out: true,
            park,
            restore: Vec::new(),
            scrap,
        }
    }

    fn surface_roots(&self, back: bool, keep: &std::collections::HashSet<String>) -> Vec<String> {
        self.scene
            .live()
            .filter(|object| !matches!(object.kind, crate::scene::Kind::Other(_)))
            .filter(|object| crate::scene::is_surface_parent(&object.str(Prop::PARENT)))
            .filter(|object| self.scene.on_back(&object.name) == back)
            .filter(|object| !keep.contains(&object.name))
            .map(|object| object.name.clone())
            .collect()
    }

    fn apply_flip_plan(&mut self, plan: super::FlipPlan) {
        for name in &plan.park {
            self.scene.mark_back(name);
        }
        for name in &plan.restore {
            self.scene.unmark_back(name);
        }
        for name in &plan.scrap {
            self.scrap_component(name);
        }
    }

    /// Blanco/negro cambian de superficie cuando el color cubre la pantalla.
    /// El overlay sigue hasta el final del tiempo.
    pub(crate) fn apply_flip_when_covered(&mut self) {
        let covered = self
            .wipe_flash
            .as_ref()
            .is_some_and(|flash| flash.covers_swap(self.now));
        if covered && let Some(plan) = self.flip_plan.take() {
            self.apply_flip_plan(plan);
        }
    }

    /// Tras WaitUntil de un Flip: aplica el cambio de pantalla.
    pub(crate) fn finish_flip_wait(&mut self) {
        self.wipe_fade = None;
        if let Some(plan) = self.flip_plan.take() {
            self.apply_flip_plan(plan);
        }
    }

    fn request_flip_images(&self, plan: &super::FlipPlan) {
        for name in self.flip_image_names(plan) {
            self.request_object_images(&name);
        }
    }

    fn flip_image_names(&self, plan: &super::FlipPlan) -> Vec<String> {
        let mut names = plan.restore.clone();
        names.extend(plan.fade_in.iter().cloned());
        names.extend(self.scene.back_names());
        names.sort();
        names.dedup();
        names
    }

    fn request_object_images(&self, name: &str) {
        let Some(object) = self.scene.get(name) else {
            return;
        };
        for source in object_image_sources(object) {
            if let Some(resolved) = self
                .assets
                .data()
                .resolve(&source, crate::assets::IMAGE_EXTS)
            {
                self.assets.request(&resolved);
            }
        }
    }

    /// DoEvent: despacha la cola y cede el turno.
    pub(crate) fn step_do_event(&mut self) {
        self.dispatch_events_from_do_event();
        self.yielded = true;
    }

    /// ClrHist: vacía el historial de texto.
    pub(crate) fn step_clr_hist(&mut self) {
        self.history.clear();
    }

    /// FormatHist: registra el nombre de formato y su objeto de mensaje.
    pub(crate) fn step_format_hist(&mut self, c: &Command) {
        let name = self.eval(c.expr("Name")).as_str();
        let target = c
            .expr("Target")
            .map(|expr| eval(expr, self).as_str())
            .filter(|target| !target.is_empty())
            .or_else(|| self.last_text_target.clone())
            .unwrap_or_default();
        self.history_formats.insert(name, target);
    }

    /// CallHist: vuelca entradas del historial en el objeto de mensaje.
    pub(crate) fn step_call_hist(&mut self, c: &Command) {
        let target = self.eval(c.expr("Target")).as_str();
        let index = self.eval(c.expr("Index")).as_int().max(0) as usize;
        let count = self.eval(c.expr("Count")).as_int();
        let cut_break = self.eval_bool(c.expr("CutBreak"), false);
        let format_name = c
            .expr("FormatName")
            .map(|expr| eval(expr, self).as_str())
            .unwrap_or_default();
        let entries: Vec<HistoryEntry> = self
            .history
            .iter()
            .skip(index)
            .take(count.max(0) as usize)
            .cloned()
            .collect();
        let mut text = Vec::new();
        let mut previous_page: Option<String> = None;
        for (entry_index, entry) in entries.into_iter().enumerate() {
            if entry_index > 0 {
                text.push(TextItem::Newline);
                if !cut_break
                    && previous_page
                        .as_deref()
                        .is_some_and(|page| page != entry.page)
                {
                    text.push(TextItem::Newline);
                }
            }
            text.extend(entry.text);
            previous_page = Some(entry.page);
        }
        if self.scene.get(&target).is_some() {
            if let Some(obj) = self.scene.get_mut(&target) {
                obj.text = text;
                obj.shown = obj.text.len();
                obj.text_rev += 1;
            }
        } else {
            self.warn(
                &format!("hist-target:{target}"),
                &format!("CallHist target message object {target:?} does not exist"),
            );
        }
        if !format_name.is_empty() && !self.history_formats.contains_key(&format_name) {
            self.warn(
                &format!("hist-format:{format_name}"),
                &format!("CallHist history format {format_name:?} is not registered"),
            );
        }
    }
}

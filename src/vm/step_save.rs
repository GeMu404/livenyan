use super::{Frame, Vm};
use crate::lsb::expr::{Value, eval};
use crate::lsb::names::Prop;
use crate::lsb::{CmdType, Command};
use crate::save::{GameSnapshot, SavedFrame, SavedObject, SavedText};
use crate::scene::{Kind, Obj, TextItem};

impl Vm {
    /// SaveCabinet / LoadCabinet: mueve componentes de 裏 al cabinet y de vuelta.
    /// `object.html`: solo 裏; el mismo nombre reutiliza el cabinet; LoadCabinet vuelve a 裏.
    pub(crate) fn step_cabinet(&mut self, kind: CmdType, c: &Command) -> String {
        let props = self.props_of(c);
        let cab = props
            .get(&Prop::NAME)
            .map(|v| v.as_str())
            .unwrap_or_default();
        let act = self.eval_bool(c.expr("Act"), false);
        let targets: Vec<String> = c
            .exprs("Targets")
            .to_vec()
            .iter()
            .map(|e| eval(e, self).as_str())
            .filter(|s| !s.is_empty())
            .collect();
        if kind == CmdType::SaveCabinet {
            // Act=false: los de 裏 nombrados; Act=true: 裏 menos los nombrados.
            let back = self.scene.back_names();
            let sel: Vec<String> = if act {
                back.into_iter().filter(|n| !targets.contains(n)).collect()
            } else {
                targets
                    .into_iter()
                    .filter(|n| self.scene.on_back(n))
                    .collect()
            };
            let mut saved = self.cabinets.remove(&cab).unwrap_or_default();
            let before = saved.len();
            for n in &sel {
                let mut all = vec![n.clone()];
                all.extend(self.scene.children(n, true));
                for k in all {
                    if saved.iter().any(|o| o.name == k) {
                        continue;
                    }
                    if let Some(o) = self.scene.take(&k) {
                        saved.push(o);
                    }
                }
            }
            let added = saved.len() - before;
            let detail = format!("{cab:?} saved {added}");
            if !saved.is_empty() {
                self.cabinets.insert(cab, saved);
            }
            detail
        } else {
            let objs = self.cabinets.remove(&cab).unwrap_or_default();
            let mut keep = vec![];
            let mut n = 0;
            for o in objs {
                // Act=false: los nombrados; Act=true: todos menos los nombrados.
                // Vacío + Act=true: todos (`object.html`).
                let named = targets.contains(&o.name);
                let want = if act { !named } else { named };
                if want {
                    let name = o.name.clone();
                    self.scene.put(o);
                    self.scene.mark_back(&name);
                    n += 1;
                } else {
                    keep.push(o);
                }
            }
            if !keep.is_empty() {
                self.cabinets.insert(cab.clone(), keep);
            }
            format!("{cab:?} restored {n}")
        }
    }

    /// GameSave: `Page`/`Label` son la ロード後コール先 (`file.html`).
    /// El snapshot apunta a la línea siguiente al GameSave.
    pub(crate) fn step_game_save(&mut self, c: &Command) -> String {
        let slot = self.eval(c.expr("No")).as_int();
        let page = c.str("Page").unwrap_or_default();
        let label = c.u32("Label").unwrap_or(0);
        let caption = self.eval(c.expr("Caption")).as_str();
        let detail = format!("slot={slot} page={page:?} label={label} caption={caption:?}");
        let snapshot = self.capture_snapshot();
        if let Err(e) = crate::save::save_game(
            &self.save_dir,
            slot,
            page,
            label,
            &caption,
            &self.globals,
            Some(snapshot),
        ) {
            log::error!("GameSave error: {e}");
        }
        detail
    }

    /// GameLoad: `true` si cargó y `step` debe retornar (el fallo sigue el flujo normal).
    pub(crate) fn step_game_load(&mut self, c: &Command, detail: &mut String) -> bool {
        let slot = self.eval(c.expr("No")).as_int();
        *detail = format!("slot={slot}");
        match crate::save::load_game(&self.save_dir, slot) {
            Ok(saved) => {
                if let Some(snapshot) = saved.snapshot {
                    self.restore_snapshot(snapshot);
                    // Slots anteriores a este cambio guardaban el PC en el GameSave.
                    self.skip_saved_gamesave();
                    self.trace(c, detail.clone());
                    // file.html: tras cargar se sigue en la línea siguiente; antes,
                    // si hay ロード後コール先, se llama esa página.
                    if !saved.page.is_empty() {
                        self.goto_script(&saved.page, saved.label, true, String::new(), vec![]);
                    }
                } else {
                    self.globals.extend(saved.globals);
                    self.trace(c, detail.clone());
                    // NySave103 no guarda PC: se conserva el salto legado a Page.
                    if self.goto_script(&saved.page, saved.label, false, String::new(), vec![]) {
                        self.yielded = true;
                        return true;
                    }
                }
                self.yielded = true;
                true
            }
            Err(e) => {
                log::error!("GameLoad error: {e}");
                false
            }
        }
    }

    fn capture_snapshot(&self) -> GameSnapshot {
        GameSnapshot {
            globals: self.globals.clone(),
            global_scopes: self.global_scopes.clone(),
            objects: self.scene.live().map(save_object).collect(),
            cabinets: self
                .cabinets
                .iter()
                .map(|(name, objects)| (name.clone(), objects.iter().map(save_object).collect()))
                .collect(),
            frames: self
                .frames
                .iter()
                .map(|frame| SavedFrame {
                    script: frame.script.name.clone(),
                    pc: Self::resume_pc(frame),
                    locals: frame.locals.clone(),
                    result_var: frame.result_var.clone(),
                    params: frame.params.clone(),
                })
                .collect(),
            var_stack: self.var_stack.clone(),
        }
    }

    fn restore_snapshot(&mut self, snapshot: GameSnapshot) {
        self.globals = snapshot.globals;
        self.global_scopes = snapshot.global_scopes;
        self.scene.clear();
        for saved in snapshot.objects {
            self.scene.put(load_object(saved));
        }
        self.cabinets = snapshot
            .cabinets
            .into_iter()
            .map(|(name, objects)| (name, objects.into_iter().map(load_object).collect()))
            .collect();
        let mut frames = Vec::new();
        for saved in snapshot.frames {
            let Some(script) = self.assets.script(&saved.script) else {
                continue;
            };
            frames.push(Frame {
                script,
                pc: saved.pc as usize,
                locals: saved.locals,
                result_var: saved.result_var,
                params: saved.params,
                saved_state: None,
                sender: None,
                event_prop: None,
                auto_scrap_sender: false,
                while_loops: Vec::new(),
            });
        }
        if !frames.is_empty() {
            self.frames = frames;
        }
        self.var_stack = snapshot.var_stack;
    }

    fn resume_pc(frame: &Frame) -> u32 {
        let pc = frame.pc;
        if frame
            .script
            .commands
            .get(pc)
            .is_some_and(|command| CmdType::from(command.kind) == CmdType::GameSave)
        {
            (pc + 1) as u32
        } else {
            pc as u32
        }
    }

    fn skip_saved_gamesave(&mut self) {
        if let Some(frame) = self.frames.last_mut()
            && frame
                .script
                .commands
                .get(frame.pc)
                .is_some_and(|command| CmdType::from(command.kind) == CmdType::GameSave)
        {
            frame.pc += 1;
        }
    }
}

fn kind_tag(kind: Kind) -> (u8, u8) {
    match kind {
        Kind::Image => (0, 0),
        Kind::Message => (1, 0),
        Kind::Box => (2, 0),
        Kind::Tile => (3, 0),
        Kind::Button => (4, 0),
        Kind::Slider => (5, 0),
        Kind::Edit => (6, 0),
        Kind::Caption => (7, 0),
        Kind::Menu => (8, 0),
        Kind::Movie => (9, 0),
        // El tag viejo de Memo era Other(MemoNew). Se conserva para leer NySave104/105.
        Kind::Memo => (255, CmdType::MemoNew as u8),
        Kind::Particle => (255, CmdType::ParticleNew as u8),
        Kind::Fire => (255, CmdType::FireNew as u8),
        Kind::Wave => (255, CmdType::WaveNew as u8),
        Kind::Other(cmd) => (255, cmd),
    }
}

fn kind_from_tag(kind: u8, other: u8) -> Kind {
    match kind {
        0 => Kind::Image,
        1 => Kind::Message,
        2 => Kind::Box,
        3 => Kind::Tile,
        4 => Kind::Button,
        5 => Kind::Slider,
        6 => Kind::Edit,
        7 => Kind::Caption,
        8 => Kind::Menu,
        9 => Kind::Movie,
        _ if other == CmdType::MemoNew as u8 => Kind::Memo,
        _ if other == CmdType::ParticleNew as u8 => Kind::Particle,
        _ if other == CmdType::FireNew as u8 => Kind::Fire,
        _ if other == CmdType::WaveNew as u8 => Kind::Wave,
        _ => Kind::Other(other),
    }
}

fn save_object(object: &Obj) -> SavedObject {
    let (kind, kind_other) = kind_tag(object.kind);
    SavedObject {
        name: object.name.clone(),
        kind,
        kind_other,
        cmd: object.cmd,
        seq: object.seq,
        props: object.props.clone(),
        text: object
            .text
            .iter()
            .map(|item| match item {
                TextItem::Char(s) => SavedText::Char(s.clone()),
                TextItem::Newline => SavedText::Newline,
                TextItem::Image { source, align } => SavedText::Image {
                    source: source.clone(),
                    align: *align,
                },
            })
            .collect(),
        shown: object.shown,
        frame: object.frame,
        archived: object.archived_flag(),
        born: object.born_frame(),
    }
}

fn load_object(saved: SavedObject) -> Obj {
    let mut props = saved.props;
    props
        .entry(Prop::NAME)
        .or_insert_with(|| Value::Str(saved.name.clone()));
    let kind = kind_from_tag(saved.kind, saved.kind_other);
    let mut object = Obj::restored(
        saved.name,
        kind,
        saved.seq,
        props,
        saved
            .text
            .into_iter()
            .map(|item| match item {
                SavedText::Char(s) => TextItem::Char(s),
                SavedText::Newline => TextItem::Newline,
                SavedText::Image { source, align } => TextItem::Image { source, align },
            })
            .collect(),
        saved.shown,
        saved.frame,
        saved.archived,
        saved.born,
    );
    object.cmd = saved.cmd;
    object
}

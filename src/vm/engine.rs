use super::*;

impl Env for Vm {
    fn get_var(&mut self, name: &str) -> Value {
        match self.lookup(name) {
            Some(v) => v.clone(),
            None => match self.system_var(name).or_else(|| named_const(name)) {
                Some(v) => v,
                None => {
                    // LiveMaker trata las variables sin declarar como 0/""; solo se registra en debug
                    if self.warned.insert(format!("undef:{name}")) {
                        log::debug!("read of undefined variable {name} (as 0/\"\")");
                    }
                    Value::Empty
                }
            },
        }
    }
    fn set_var(&mut self, name: &str, v: Value) {
        self.assign(name, v);
    }
    fn call_engine(&mut self, f: u8, a: &[Value], raw: &[Param]) -> Option<Value> {
        let s = |i: usize| a.get(i).map(|v| v.as_str()).unwrap_or_default();
        Some(match f {
            Func::GETITEM => {
                let index = a
                    .get(1)
                    .map(Value::as_int)
                    .and_then(|i| usize::try_from(i).ok());
                Value::Str(
                    index
                        .and_then(|i| self.prevmenus.get(&s(0))?.buttons.get(i))
                        .map(|b| b.name.clone())
                        .unwrap_or_default(),
                )
            }
            Func::GETPROP => {
                let p = prop_of(a.get(1)?)?;
                if p == Prop::COUNT
                    && let Some(pm) = self.prevmenus.get(&s(0))
                {
                    return Some(Value::Int(pm.buttons.len() as i64));
                }
                self.get_prop(&s(0), p)
            }
            Func::SETPROP => {
                let p = prop_of(a.get(1)?)?;
                if s(0) == ROOT {
                    return Some(Value::Bool(self.scene.set(
                        ROOT,
                        p,
                        a.get(2).cloned().unwrap_or_default(),
                    )));
                }
                let value = a.get(2).cloned().unwrap_or_default();
                if p == Prop::PAUSED && self.scene.motion_named(&s(0)) {
                    // Despausar con SetProp: pista livemaker_player. El manual
                    // no lo describe → **no confirmado**.
                    return Some(Value::Bool(self.scene.set_motion_paused(
                        &s(0),
                        value.truthy(),
                        self.now,
                    )));
                }
                Value::Bool(self.scene.set(&s(0), p, value))
            }
            // object.html: Exists("モーション名") dice si el PropMotion sigue vivo.
            Func::EXISTS => {
                Value::Bool(self.scene.get(&s(0)).is_some() || self.scene.motion_named(&s(0)))
            }
            Func::VAREXISTS => {
                let n = match raw.first() {
                    Some(Param::Var(n)) if !n.starts_with("____") => n.clone(),
                    _ => s(0),
                };
                Value::Bool(self.lookup(&n).is_some())
            }
            Func::GETVISIBLE => Value::Bool(if let Some(item) = a.get(1) {
                if matches!(item, Value::Str(_)) || usize::try_from(item.as_int()).is_ok() {
                    self.menu_item_flag(&self.visible, &s(0), Some(item), true)
                        && self.scene.get(&s(0)).is_some_and(|o| o.visible())
                } else {
                    false
                }
            } else {
                self.scene.get(&s(0)).is_some_and(|o| o.visible())
            }),
            Func::SETVISIBLE => {
                if let (Some(index), Some(value)) = (a.get(1), a.get(2)) {
                    if !matches!(index, Value::Str(_)) && usize::try_from(index.as_int()).is_err() {
                        return Some(Value::Bool(false));
                    }
                    self.set_menu_item_visible_flag(&s(0), Some(index), value.truthy());
                    Value::Bool(true)
                } else {
                    Value::Bool(self.scene.set(
                        &s(0),
                        Prop::VISIBLE,
                        Value::Bool(a.get(1).is_some_and(|v| v.truthy())),
                    ))
                }
            }
            Func::INCABINET => Value::Bool(
                self.cabinets
                    .values()
                    .any(|objs| objs.iter().any(|o| o.name == s(0))),
            ),
            Func::FILEEXISTS => Value::Bool(self.assets.data().find(&s(0)).is_some()),
            Func::GETHISTORYCOUNT => Value::Int(self.history.len() as i64),
            Func::GETGROUPINDEX => {
                let (group, item_name) = self
                    .prevmenu_button(&s(0), a.get(1))
                    .map(|button| (button.group, button.name.clone()))
                    .unwrap_or((0, String::new()));
                if group != 0 {
                    return Some(Value::Int(i64::from(group)));
                }
                let object = if item_name.is_empty() {
                    self.scene.get(&s(0))
                } else {
                    self.scene.get(&item_name).or_else(|| self.scene.get(&s(0)))
                };
                Value::Int(
                    object
                        .map(|object| object.int(Prop::GROUPINDEX, 0))
                        .unwrap_or(0),
                )
            }
            // docs/livenovel/calc.html: ListCompo(var[, tipo[, padre[, recursivo]]]).
            // Sin padre (o "ALL"): todos. Padre "": frente. Tipo 0 / omitido: todas las clases.
            Func::LISTCOMPO => {
                // calc.html: ② LT_NONE = todas; ③ "" = 表, BACKSURFACE = 裏,
                // omitido/"ALL" = todos; ④ recursivo, omitido = FALSE.
                let lt = a.get(1).map(Value::as_int).unwrap_or(0);
                let parent = a.get(2).map(|v| v.as_str());
                let recursive = a.get(3).map(|v| v.truthy()).unwrap_or(false);
                let mut list = self.scene.list_compo(parent.as_deref(), recursive);
                if lt != 0 {
                    list.retain(|name| {
                        self.scene
                            .get(name)
                            .is_some_and(|object| lt_from_cmd(object.cmd) == Some(lt))
                    });
                }
                let n = list.len() as i64;
                if let Some(Param::Var(var)) = raw.first() {
                    let var = var.clone();
                    self.assign(
                        &var,
                        Value::Array(list.into_iter().map(Value::Str).collect()),
                    );
                }
                Value::Int(n)
            }
            // Ítems de PrevMenu: (objeto, índice|nombre[, valor]). Nombre e índice a la vez
            // (GetSelected/SetSelected del novel system: オート/スキップ/閉じる).
            Func::SETENABLED | Func::SETSELECTED => {
                let v = a.get(2).map(|v| v.truthy()).unwrap_or(true);
                let menu = s(0);
                if f == Func::SETENABLED {
                    self.set_menu_item_enabled(&menu, a.get(1), v);
                } else {
                    self.set_menu_item_selected(&menu, a.get(1), v);
                }
                Value::Bool(true)
            }
            Func::GETENABLED => {
                Value::Bool(self.menu_item_flag(&self.enabled, &s(0), a.get(1), true))
            }
            Func::GETSELECTED => {
                Value::Bool(self.menu_item_flag(&self.selected, &s(0), a.get(1), false))
            }
            // calc.html: índice del texto en el menú, o -1 si no está.
            Func::INDEXOFMENU => Value::Int(self.menu_label_index(&s(0), &s(1))),
            // Menú: checkmark por índice/nombre (manual LiveNovel GetCheck/SetCheck).
            Func::SETCHECK => {
                let keys = prevmenu_item_keys(self.prevmenus.get(&s(0)), a.get(1));
                let v = a.get(2).map(|v| v.truthy()).unwrap_or(true);
                for key in keys {
                    self.checked.insert((s(0), key), v);
                }
                Value::Bool(true)
            }
            Func::GETCHECK => {
                Value::Bool(self.menu_item_flag(&self.checked, &s(0), a.get(1), false))
            }
            // calc.html: TRUE si el componente está en la pantalla de delante.
            Func::INPRIMARY => {
                Value::Bool(self.scene.get(&s(0)).is_some() && !self.scene.on_back(&s(0)))
            }
            Func::GETHISTORYMAXCOUNT => Value::Int(self.history_max),
            Func::SETHISTORYMAXCOUNT => {
                self.history_max = a.first().map(|v| v.as_int()).unwrap_or(0).max(0);
                if self.history_max > 0 {
                    while self.history.len() > self.history_max as usize {
                        self.history.pop_front();
                    }
                }
                Value::Bool(true)
            }
            // Ventana = espacio lógico (letterbox lo resuelve SDL), así que la conversión es identidad
            Func::TOSCREENX | Func::TOSCREENY | Func::TOCLIENTX | Func::TOCLIENTY => {
                a.last().cloned().unwrap_or(Value::Int(0))
            }
            // docs/livenovel/calc.html: LoadTextFile(variable, archivo) deja en la
            // variable un array de una entrada por línea y devuelve verdadero si leyó.
            Func::LOADTEXTFILE => {
                let Some(var) = (match raw.first() {
                    Some(Param::Var(name)) if !name.starts_with("____") => Some(name.clone()),
                    Some(Param::Str(name)) if !name.is_empty() => Some(name.clone()),
                    _ => None,
                }) else {
                    return Some(Value::Bool(false));
                };
                let path = a.get(1).map(Value::as_str).unwrap_or_default();
                let data = self.assets.data().clone();
                let Some(name) = data.resolve(&path, &[".txt"]) else {
                    return Some(Value::Bool(false));
                };
                let started = std::time::Instant::now();
                let Some(bytes) = data.read(&name).ok() else {
                    return Some(Value::Bool(false));
                };
                let text = crate::util::cp932(&bytes);
                let lines: Vec<Value> = text
                    .lines()
                    .map(|line| Value::Str(line.to_string()))
                    .collect();
                log::info!(
                    "load text {name}: {} bytes, {} lines in {:.1} ms",
                    bytes.len(),
                    lines.len(),
                    started.elapsed().as_secs_f64() * 1000.0
                );
                self.assign(&var, Value::Array(lines));
                Value::Bool(true)
            }
            Func::DBCREATETABLE..=Func::DBGETRECNO
            | Func::DBCLEARRECORD
            | Func::DBGETTABLECOUNT
            | Func::DBGETTABLE => {
                let d = self.assets.data().clone();
                let load = move |f: &str| {
                    let name = d.resolve(f, &[".tsv", ".txt"])?;
                    let started = std::time::Instant::now();
                    let bytes = d.read(&name).ok()?;
                    log::info!(
                        "load table {name}: {} bytes in {:.1} ms",
                        bytes.len(),
                        started.elapsed().as_secs_f64() * 1000.0
                    );
                    Some(crate::util::cp932(&bytes))
                };
                return self.db.call(f, a, &load);
            }
            // **interpretación:** siempre modo ventana lógica (0); no hay exclusive fullscreen LM.
            Func::GETDISPLAYMODE => Value::Int(0),
            Func::GETSAVECAPTION => {
                let slot = a.first().map(|v| v.as_int()).unwrap_or(-1);
                let caption = crate::save::read_save_caption(&self.save_dir, slot);
                Value::Str(caption)
            }
            // script.html `<OPENURL>` / calc OPENURL: abrir en el navegador del SO.
            Func::OPENURL => {
                let url = a.first().map(Value::as_str).unwrap_or_default();
                Value::Bool(open_external_url(&url))
            }
            // calc.html SetWallPaper: wallpaper del SO. Sin API host → FALSE honesto.
            Func::SETWALLPAPER => {
                self.warn_once(
                    "wallpaper:unsupported",
                    "SetWallPaper: desktop wallpaper not supported (returns false)",
                );
                Value::Bool(false)
            }
            // calc.html SaveScreen: captura pantalla → .gal / mem: / save:.
            Func::SAVESCREEN => Value::Bool(self.save_screen(a)),
            // calc.html CopyFile: mem:/save:/host; sobrescribe destino.
            Func::COPYFILE => {
                let src = a.first().map(Value::as_str).unwrap_or_default();
                let dst = a.get(1).map(Value::as_str).unwrap_or_default();
                Value::Bool(copy_file(self, &src, &dst))
            }
            // Manual calla. Pista livemaker_player: args → nombres; copia visible;
            // falta el nombre, se omite; sin coincidencias igual se apila el grupo vacío.
            Func::PUSHVAR => {
                let mut group = Vec::new();
                for (i, value) in a.iter().enumerate() {
                    let Some(name) = push_var_name(raw.get(i), value) else {
                        continue;
                    };
                    if let Some(current) = self.lookup(&name) {
                        group.push((name, current.clone()));
                    }
                }
                self.var_stack.push(group);
                Value::Bool(true)
            }
            // Pop reconsulta el ámbito actual; si falta, assign crea global.
            // Pila vacía: TRUE. Call/DeleteStack no tocan esta pila.
            Func::POPVAR => {
                if let Some(group) = self.var_stack.pop() {
                    for (name, value) in group {
                        self.assign(&name, value);
                    }
                }
                Value::Bool(true)
            }
            // calc.html: AssignTemp(nombre) enlaza @Temp a esa variable.
            Func::ASSIGNTEMP => {
                let name = s(0);
                self.temp_var = (!name.is_empty() && name != "@Temp").then_some(name);
                Value::Bool(true)
            }
            // calc.html: borra el stack indicado (0～, orden de apilado).
            // No se quita el frame actual: pista livemaker_player → **no confirmado**.
            Func::DELETESTACK => {
                let Some(index) = a
                    .first()
                    .map(Value::as_int)
                    .and_then(|i| usize::try_from(i).ok())
                else {
                    return Some(Value::Bool(false));
                };
                if self.frames.len() < 2 || index >= self.frames.len() - 1 {
                    Value::Bool(false)
                } else {
                    self.frames.remove(index);
                    Value::Bool(true)
                }
            }
            // calc.html ListSaveCaption(SS, NO): títulos y números; devuelve el recuento.
            Func::LISTSAVECAPTION => {
                let (captions, numbers) = list_save_captions(&self.save_dir);
                let n = captions.len() as i64;
                if let Some(name) = push_var_name(raw.first(), a.first().unwrap_or(&Value::Empty)) {
                    self.assign(&name, Value::Array(captions));
                }
                if let Some(name) = push_var_name(raw.get(1), a.get(1).unwrap_or(&Value::Empty)) {
                    self.assign(&name, Value::Array(numbers));
                }
                Value::Int(n)
            }
            // calc.html CreateObject(tipo, nombre[, padre]). Padre omitido = 表.
            Func::CREATEOBJECT => {
                let name = s(1);
                if name.is_empty() || self.scene.get(&name).is_some() {
                    return Some(Value::Bool(false));
                }
                let Some(kind) = cmd_from_lt(a.first().map(Value::as_int).unwrap_or(-1)) else {
                    return Some(Value::Bool(false));
                };
                let mut props = HashMap::new();
                props.insert(Prop::NAME, Value::Str(name.clone()));
                if let Some(parent) = a.get(2) {
                    props.insert(Prop::PARENT, Value::Str(parent.as_str()));
                }
                self.scene.create_as(
                    &name,
                    crate::scene::Kind::from_cmd(kind as u8),
                    kind as u8,
                    props,
                );
                self.object_defined(&name);
                Value::Bool(true)
            }
            Func::DELETEOBJECT => {
                let name = s(0);
                if self.scene.get(&name).is_none() {
                    Value::Bool(false)
                } else {
                    self.scrap_component(&name);
                    Value::Bool(true)
                }
            }
            // calc.html GetCinemaProp(componente, clip, COP_*). script.html: el clip
            // necesita nombre. COP_SOURCE = 65: pista livemaker_player → **no confirmado**.
            Func::GETCINEMAPROP => {
                let prop = a.get(2).map(Value::as_int).unwrap_or(-1);
                if prop != 65 {
                    self.warn_once(
                        "GetCinemaProp",
                        "GetCinemaProp: only COP_SOURCE is implemented",
                    );
                    return Some(Value::Empty);
                }
                let source = self.cinema(&s(0)).and_then(|playback| {
                    playback
                        .movie
                        .clips
                        .iter()
                        .find(|clip| clip.name == s(1))
                        .and_then(|clip| match &clip.content {
                            crate::lcm::TrackContent::Image(source)
                            | crate::lcm::TrackContent::Sound { source, .. } => {
                                Some(source.clone())
                            }
                            _ => None,
                        })
                });
                Value::Str(source.unwrap_or_default())
            }
            Func::SETCINEMAPROP => {
                let prop = a.get(2).map(Value::as_int).unwrap_or(-1);
                if prop != 65 {
                    self.warn_once(
                        "SetCinemaProp",
                        "SetCinemaProp: only COP_SOURCE is implemented",
                    );
                    return Some(Value::Empty);
                }
                let component = s(0);
                let clip_name = s(1);
                let source = s(3);
                let resolved = self
                    .assets
                    .data()
                    .resolve(&source, crate::assets::IMAGE_EXTS)
                    .unwrap_or(source);
                self.assets.request(&resolved);
                if let Some(playback) = self.cinema_mut(&component)
                    && let Some(clip) = playback
                        .movie
                        .clips
                        .iter_mut()
                        .find(|clip| clip.name == clip_name)
                {
                    clip.content = crate::lcm::TrackContent::Image(resolved);
                }
                Value::Empty
            }
            // Sin diálogo/IME de host: FALSE honesto, como SetWallPaper.
            Func::SELECTOPENFILE
            | Func::SELECTSAVEFILE
            | Func::SELECTDIRECTORY
            | Func::EXTRACTFILE
            | Func::GETIMEOPENED
            | Func::SETIMEOPENED
            | Func::ALERT => {
                self.warn_once(
                    &format!("host:{}", crate::lsb::func_name(f)),
                    &format!(
                        "{}: host UI not supported (returns false)",
                        crate::lsb::func_name(f)
                    ),
                );
                Value::Bool(false)
            }
            _ => return None,
        })
    }

    fn random(&mut self) -> f64 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng >> 11) as f64 / (1u64 << 53) as f64
    }
    fn warn_once(&mut self, key: &str, msg: &str) {
        let k = if msg.starts_with("unimplemented function") {
            format!("unimpl:func {key}")
        } else {
            key.to_string()
        };
        self.warn(&k, msg);
    }
}

/// Prefijo `mem:` / `save:` sin distinguir mayúsculas (calc.html).
pub(super) fn strip_vfs_prefix<'a>(path: &'a str, prefix: &str) -> Option<&'a str> {
    if path.len() >= prefix.len()
        && path.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
    {
        Some(&path[prefix.len()..])
    } else {
        None
    }
}

pub(super) fn read_vfs_bytes(vm: &Vm, path: &str) -> Option<Vec<u8>> {
    if let Some(name) = strip_vfs_prefix(path, "mem:") {
        return vm
            .mem_files
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone());
    }
    if let Some(name) = strip_vfs_prefix(path, "save:") {
        return crate::save::read_save_blob(&vm.save_dir, name);
    }
    let src_path = if PathBuf::from(path).is_absolute() {
        PathBuf::from(path)
    } else {
        vm.save_dir.join(path.replace('\\', "/"))
    };
    std::fs::read(&src_path).ok()
}

pub(crate) fn resample_nearest(rgba: &[u8], sw: u32, sh: u32, dw: u32, dh: u32) -> Vec<u8> {
    let mut out = vec![0u8; (dw as usize) * (dh as usize) * 4];
    if sw == 0 || sh == 0 || dw == 0 || dh == 0 {
        return out;
    }
    for y in 0..dh as usize {
        let sy = y * sh as usize / dh as usize;
        for x in 0..dw as usize {
            let sx = x * sw as usize / dw as usize;
            let si = (sy * sw as usize + sx) * 4;
            let di = (y * dw as usize + x) * 4;
            if si + 4 <= rgba.len() {
                out[di..di + 4].copy_from_slice(&rgba[si..si + 4]);
            }
        }
    }
    out
}

pub(super) fn write_vfs_bytes(vm: &mut Vm, path: &str, data: &[u8]) -> bool {
    if let Some(name) = strip_vfs_prefix(path, "mem:") {
        if name.is_empty() {
            return false;
        }
        vm.mem_files.retain(|k, _| !k.eq_ignore_ascii_case(name));
        vm.mem_files.insert(name.to_string(), data.to_vec());
        vm.vfs_image_cache
            .borrow_mut()
            .retain(|k, _| strip_vfs_prefix(k, "mem:") != Some(name));
        return true;
    }
    if let Some(name) = strip_vfs_prefix(path, "save:") {
        if name.is_empty() {
            return false;
        }
        let ok = crate::save::write_save_blob(&vm.save_dir, name, data).is_ok();
        if ok {
            vm.vfs_image_cache
                .borrow_mut()
                .retain(|k, _| strip_vfs_prefix(k, "save:") != Some(name));
        }
        return ok;
    }
    let dst_path = if PathBuf::from(path).is_absolute() {
        PathBuf::from(path)
    } else {
        vm.save_dir.join(path.replace('\\', "/"))
    };
    if let Some(parent) = dst_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&dst_path, data) {
        Ok(()) => true,
        Err(e) => {
            log::warn!("CopyFile write {dst_path:?}: {e}");
            false
        }
    }
}

/// CopyFile (calc.html): copia mem/save/archivos de host; sobrescribe destino.
fn copy_file(vm: &mut Vm, src: &str, dst: &str) -> bool {
    if src.is_empty() || dst.is_empty() {
        return false;
    }
    let Some(data) = read_vfs_bytes(vm, src) else {
        log::warn!("CopyFile: source not found {src:?}");
        return false;
    };
    write_vfs_bytes(vm, dst, &data)
}

/// Constantes de `const.html` / LSB. `PT_*` = ParamType; `LT_*` por índice
/// (pista livemaker_player NativeKinds) → **no confirmado**.
fn named_const(name: &str) -> Option<Value> {
    Some(Value::Int(match name {
        // COP_SOURCE: calc.html nombra la constante; el número 65 es pista
        // livemaker_player → **no confirmado**.
        "COP_SOURCE" => 65,
        "PT_INT" => 1,
        "PT_FLOAT" => 2,
        "PT_BOOL" => 3,
        "PT_STR" => 4,
        "LT_NONE" => 0,
        "LT_AUDIO" => 1,
        "LT_BOX" => 2,
        "LT_BUTTON" => 3,
        "LT_CINEMA" => 4,
        "LT_EDIT" => 5,
        "LT_FIRE" => 6,
        "LT_HTTP" => 7,
        "LT_IMAGES" => 8,
        "LT_LABEL" => 9,
        "LT_MAP" => 10,
        "LT_MEMO" => 11,
        "LT_MENU" => 12,
        "LT_MES" => 13,
        "LT_PARTICLE" => 14,
        "LT_TIMER" => 15,
        "LT_VIDEO" => 16,
        "LT_SOUND" => 17,
        "LT_MAPIMG" => 18,
        "LT_WAVE" => 19,
        "LT_TILE" => 20,
        "LT_SLIDER" => 21,
        "LT_SCROLLBAR" => 22,
        "LT_GAUGE" => 23,
        "LT_CGLABEL" => 24,
        "LT_PREVMENU" => 25,
        "LT_PROPMOTION" => 26,
        "LT_CABINET" => 27,
        // object.html nombra MT_*; 0/1/2 es pista del compilador → **no confirmado**.
        "MT_NORMAL" => 0,
        "MT_INC" => 1,
        "MT_DEC" => 2,
        _ => return None,
    }))
}

/// Inverso de `cmd_from_lt`. `LT_*` por índice NativeKinds → **no confirmado**.
fn lt_from_cmd(cmd: u8) -> Option<i64> {
    Some(match CmdType::from(cmd) {
        CmdType::BoxNew => 2,
        CmdType::Button => 3,
        CmdType::Cinema => 4,
        CmdType::EditNew => 5,
        CmdType::FireNew => 6,
        CmdType::ImgNew => 8,
        CmdType::Caption => 9,
        CmdType::MemoNew => 11,
        CmdType::Menu => 12,
        CmdType::MesNew => 13,
        CmdType::ParticleNew => 14,
        CmdType::Timer => 15,
        CmdType::Movie => 16,
        CmdType::Sound => 17,
        CmdType::MapImgNew => 18,
        CmdType::WaveNew => 19,
        CmdType::TileNew => 20,
        CmdType::SliderNew => 21,
        CmdType::ScrollbarNew => 22,
        CmdType::GaugeNew => 23,
        CmdType::CGCaption => 24,
        CmdType::PrevMenuNew => 25,
        CmdType::PropMotion => 26,
        _ => return None,
    })
}

fn cmd_from_lt(lt: i64) -> Option<CmdType> {
    Some(match lt {
        2 => CmdType::BoxNew,
        3 => CmdType::Button,
        4 => CmdType::Cinema,
        5 => CmdType::EditNew,
        6 => CmdType::FireNew,
        8 => CmdType::ImgNew,
        9 => CmdType::Caption,
        11 => CmdType::MemoNew,
        12 => CmdType::Menu,
        13 => CmdType::MesNew,
        14 => CmdType::ParticleNew,
        15 => CmdType::Timer,
        16 => CmdType::Movie,
        17 => CmdType::Sound,
        18 => CmdType::MapImgNew,
        19 => CmdType::WaveNew,
        20 => CmdType::TileNew,
        21 => CmdType::SliderNew,
        22 => CmdType::ScrollbarNew,
        23 => CmdType::GaugeNew,
        24 => CmdType::CGCaption,
        25 => CmdType::PrevMenuNew,
        26 => CmdType::PropMotion,
        _ => return None,
    })
}

fn list_save_captions(save_dir: &std::path::Path) -> (Vec<Value>, Vec<Value>) {
    let path = crate::save::save_file_path(save_dir);
    let Ok(entries) = crate::save::read_all_save_entries(&path) else {
        return (Vec::new(), Vec::new());
    };
    let mut slots: Vec<(i64, String)> = entries
        .into_iter()
        .filter_map(|(name, data)| {
            let slot = name
                .strip_prefix("GAMESAVEDATA")
                .or_else(|| name.strip_prefix("gamesavedata"))?
                .parse()
                .ok()?;
            let caption = crate::save::decode_game_save_slot(&data).ok()?.caption;
            if caption.is_empty() {
                None
            } else {
                Some((slot, caption))
            }
        })
        .collect();
    slots.sort_by_key(|(slot, _)| *slot);
    let captions = slots
        .iter()
        .map(|(_, caption)| Value::Str(caption.clone()))
        .collect();
    let numbers = slots
        .into_iter()
        .map(|(slot, _)| Value::Int(slot))
        .collect();
    (captions, numbers)
}

fn push_var_name(raw: Option<&Param>, evaluated: &Value) -> Option<String> {
    match raw {
        Some(Param::Var(name)) if !name.starts_with("____") => Some(name.clone()),
        Some(Param::Str(name)) if !name.is_empty() => Some(name.clone()),
        _ => {
            let name = evaluated.as_str();
            if name.is_empty() { None } else { Some(name) }
        }
    }
}

/// Abre una URL con el manejador del sistema. **fuente primaria** script.html OPENURL.
pub(crate) fn open_external_url(url: &str) -> bool {
    let url = url.trim();
    if url.is_empty() {
        return false;
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
            .is_ok()
    }
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open").arg(url).spawn().is_ok()
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .is_ok()
    }
}

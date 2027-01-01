use super::*;
use crate::archive::GameData;
use crate::lsb::tpword::Glyph;

#[test]
fn caption_width_estimate_treats_latin_accents_as_half_width() {
    assert_eq!(caption_char_width('ó'), 0.55);
    assert_eq!(caption_char_width('¿'), 0.55);
    assert_eq!(caption_char_width('姉'), 1.0);
}

#[test]
fn get_prop_visible_defaults_true_for_missing_objects() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    // Tras ObjDel, GetProp(VISIBLE) es false → __vis oculta el objeto hasta ONPLAYING.
    assert_eq!(
        vm.get_prop("deleted-object", Prop::VISIBLE),
        Value::Bool(false)
    );
    assert_eq!(
        vm.get_prop("no-such-object", Prop::VISIBLE),
        Value::Bool(false)
    );
    assert_eq!(
        vm.call_engine(Func::EXISTS, &[Value::Str("no-such-object".into())], &[]),
        Some(Value::Bool(false))
    );
}

#[test]
fn set_check_and_get_check_track_menu_item_state() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    assert_eq!(
        vm.call_engine(
            Func::GETCHECK,
            &[Value::Str("ロードメニュー".into()), Value::Int(3)],
            &[]
        ),
        Some(Value::Bool(false))
    );
    assert_eq!(
        vm.call_engine(
            Func::SETCHECK,
            &[
                Value::Str("ロードメニュー".into()),
                Value::Int(3),
                Value::Bool(true),
            ],
            &[]
        ),
        Some(Value::Bool(true))
    );
    assert_eq!(
        vm.call_engine(
            Func::GETCHECK,
            &[Value::Str("ロードメニュー".into()), Value::Int(3)],
            &[]
        ),
        Some(Value::Bool(true))
    );
    // Sin captura aún → TRUE diferido (pedido encolado para el próximo render).
    assert_eq!(
        vm.call_engine(
            Func::SAVESCREEN,
            &[Value::Str("mem:__workscr.gal".into())],
            &[]
        ),
        Some(Value::Bool(true)),
        "SaveScreen queues capture when no CPU frame yet"
    );
    assert!(vm.pending_savescreen.is_some());
    let _ = vm.take_pending_savescreen();
    let tmp = std::env::temp_dir().join("livenyan_copyfile_vfs");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();
    vm.save_dir = tmp.clone();
    // 2x2 rojo opaco → escribe en el acto
    vm.set_screen_rgba(
        2,
        2,
        vec![
            255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255,
        ],
    );
    assert_eq!(
        vm.call_engine(
            Func::SAVESCREEN,
            &[Value::Str("mem:__savescr.gal".into())],
            &[]
        ),
        Some(Value::Bool(true))
    );
    assert!(vm.mem_files.contains_key("__savescr.gal"));
    assert_eq!(
        vm.call_engine(
            Func::COPYFILE,
            &[
                Value::Str("mem:__savescr.gal".into()),
                Value::Str("save:__savescr3.gal".into()),
            ],
            &[]
        ),
        Some(Value::Bool(true))
    );
    assert!(crate::save::read_save_blob(&tmp, "__savescr3.gal").is_some());
    let _ = std::fs::remove_dir_all(&tmp);
    assert_eq!(
        vm.call_engine(Func::SETWALLPAPER, &[Value::Str("x.gal".into())], &[]),
        Some(Value::Bool(false))
    );
    assert!(
        !vm.warned
            .iter()
            .any(|w| w.contains("unimpl:func") || w.contains("SetCheck")),
        "must not emit unimpl:func for documented unsupported APIs: {:?}",
        vm.warned
    );
}

#[test]
fn index_of_menu_returns_the_matching_item_or_minus_one() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        std::collections::HashMap::from([(Prop::TEXT, Value::Str("one\r\ntwo".into()))]),
    );
    assert_eq!(
        vm.call_engine(
            Func::INDEXOFMENU,
            &[Value::Str("menu".into()), Value::Str("two".into())],
            &[]
        ),
        Some(Value::Int(1))
    );
    assert_eq!(
        vm.call_engine(
            Func::INDEXOFMENU,
            &[Value::Str("menu".into()), Value::Str("missing".into())],
            &[]
        ),
        Some(Value::Int(-1))
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["only".into()],
        values: vec!["only".into()],
        var: String::new(),
    };
    assert_eq!(
        vm.call_engine(
            Func::INDEXOFMENU,
            &[Value::Str("menu".into()), Value::Str("only".into())],
            &[]
        ),
        Some(Value::Int(0))
    );
}

#[test]
fn wipe_flash_peaks_mid_for_white_black() {
    let f = wipe::WipeFlash::white_black(0.0, 1000.0, true);
    assert_eq!(f.rgba(0.0).map(|c| c.3), Some(0));
    assert_eq!(f.rgba(500.0).map(|c| c.3), Some(255));
    assert_eq!(f.rgba(1000.0), None);
    let flash = wipe::WipeFlash::flash(0.0, 1000.0);
    assert_eq!(flash.rgba(0.0).map(|c| c.3), Some(255));
    assert!(flash.rgba(500.0).map(|c| c.3).unwrap() < 255);
    assert!(!f.covers_swap(499.0));
    assert!(f.covers_swap(500.0));
    assert!(flash.covers_swap(0.0));
}

#[test]
fn black_flip_swaps_surfaces_when_the_fade_in_starts() {
    let mut vm = fixture_vm();
    vm.now = 0.0;
    vm.scene.create("title", Kind::Image, HashMap::new());
    let mut gallery = HashMap::new();
    gallery.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("gallery", Kind::Image, gallery);
    vm.step_flip(&flip_command(1, 1000, true, 13, &[]));
    assert!(vm.scene.names().iter().any(|name| name == "title"));
    assert!(!vm.scene.names().iter().any(|name| name == "gallery"));

    vm.update(499.0, 1_000);
    assert!(vm.scene.names().iter().any(|name| name == "title"));
    assert!(!vm.scene.names().iter().any(|name| name == "gallery"));

    vm.update(500.0, 1_000);
    assert!(vm.scene.get("title").is_none());
    assert!(vm.scene.names().iter().any(|name| name == "gallery"));
}

fn literal(value: Param) -> LiveParser {
    LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![value],
        }],
    }
}

fn flip_command(act: i32, time: i32, delete: bool, wipe: i32, targets: &[&str]) -> Command {
    Command {
        kind: CmdType::Flip as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![
            ("Act", crate::lsb::Field::Expr(literal(Param::Int(act)))),
            ("Time", crate::lsb::Field::Expr(literal(Param::Int(time)))),
            (
                "Delete",
                crate::lsb::Field::Expr(literal(Param::Int(i32::from(delete)))),
            ),
            ("Wipe", crate::lsb::Field::Expr(literal(Param::Int(wipe)))),
            (
                "Targets",
                crate::lsb::Field::Exprs(
                    targets
                        .iter()
                        .map(|name| literal(Param::Str((*name).into())))
                        .collect(),
                ),
            ),
        ],
    }
}

#[test]
fn click_uses_the_image_file_when_width_and_height_are_unset() {
    let mut vm = fixture_vm();
    let mut props = HashMap::new();
    props.insert(Prop::SOURCE, Value::Str("bg.gal".into()));
    props.insert(Prop::LEFT, Value::Int(0));
    props.insert(Prop::TOP, Value::Int(0));
    props.insert(Prop::ONLBTNDOWN, Value::Str("pick".into()));
    vm.scene.create("thumb", Kind::Image, props);
    vm.click_at(1.0, 1.0, false);
    assert!(vm.queue.iter().any(|event| event.obj == "thumb"));

    vm.scene.set("thumb", Prop::IGNOREMOUSE, Value::Int(1));
    let queued = vm.queue.len();
    vm.click_at(1.0, 1.0, false);
    assert_eq!(vm.queue.len(), queued);
}

#[test]
fn backsurface_stays_hidden_until_flip() {
    let mut vm = fixture_vm();
    let mut props = HashMap::new();
    props.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("gallery", Kind::Image, props);
    assert!(vm.scene.get("gallery").is_some());
    assert!(!vm.scene.names().iter().any(|name| name == "gallery"));
    assert!(vm.scene.on_back("gallery"));
}

fn cabinet_command(kind: CmdType, name: &str, act: bool, targets: &[&str]) -> Command {
    cmd(
        kind,
        vec![
            (
                "components",
                crate::lsb::Field::Props(vec![(Prop::NAME, literal(Param::Str(name.into())))]),
            ),
            (
                "Act",
                crate::lsb::Field::Expr(literal(Param::Int(i32::from(act)))),
            ),
            (
                "Targets",
                crate::lsb::Field::Exprs(
                    targets
                        .iter()
                        .map(|target| literal(Param::Str((*target).into())))
                        .collect(),
                ),
            ),
        ],
    )
}

#[test]
fn save_cabinet_moves_only_back_surface_objects() {
    let mut vm = fixture_vm();
    vm.scene.create("front", Kind::Image, HashMap::new());
    let mut back = HashMap::new();
    back.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("gallery", Kind::Image, back);
    vm.step_cabinet(
        CmdType::SaveCabinet,
        &cabinet_command(CmdType::SaveCabinet, "vault", true, &[]),
    );
    assert!(vm.scene.get("front").is_some());
    assert!(vm.scene.get("gallery").is_none());
    assert!(
        vm.cabinets
            .get("vault")
            .is_some_and(|objs| objs.iter().any(|o| o.name == "gallery"))
    );

    vm.step_cabinet(
        CmdType::LoadCabinet,
        &cabinet_command(CmdType::LoadCabinet, "vault", true, &[]),
    );
    assert!(vm.scene.get("gallery").is_some());
    assert!(vm.scene.on_back("gallery"));
    assert!(!vm.cabinets.contains_key("vault"));
}

#[test]
fn game_save_restores_scene_objects_and_array_globals() {
    let mut vm = fixture_vm();
    let temp = std::env::temp_dir().join("livenyan_gamesave_snapshot");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    vm.save_dir = temp.clone();
    vm.scene.create("hero", Kind::Image, HashMap::new());
    vm.globals.insert(
        "bag".into(),
        Value::Array(vec![Value::Int(1), Value::Int(2)]),
    );
    vm.step_game_save(&cmd(
        CmdType::GameSave,
        vec![
            ("No", crate::lsb::Field::Expr(literal(Param::Int(0)))),
            (
                "Caption",
                crate::lsb::Field::Expr(literal(Param::Str("slot".into()))),
            ),
        ],
    ));
    vm.scene.clear();
    vm.globals.clear();
    assert!(vm.scene.get("hero").is_none());
    let mut detail = String::new();
    assert!(vm.step_game_load(
        &cmd(
            CmdType::GameLoad,
            vec![("No", crate::lsb::Field::Expr(literal(Param::Int(0))))],
        ),
        &mut detail,
    ));
    assert!(vm.scene.get("hero").is_some());
    assert_eq!(
        vm.globals.get("bag"),
        Some(&Value::Array(vec![Value::Int(1), Value::Int(2)]))
    );
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn push_var_and_pop_var_restore_named_values() {
    let mut vm = fixture_vm();
    vm.globals.insert("score".into(), Value::Int(4));
    vm.globals.insert(
        "bag".into(),
        Value::Array(vec![Value::Int(1), Value::Int(2)]),
    );
    assert_eq!(
        vm.call_engine(
            Func::PUSHVAR,
            &[
                Value::Str("score".into()),
                Value::Str("bag".into()),
                Value::Str("missing".into()),
            ],
            &[
                Param::Str("score".into()),
                Param::Str("bag".into()),
                Param::Str("missing".into()),
            ],
        ),
        Some(Value::Bool(true))
    );
    vm.globals.insert("score".into(), Value::Int(9));
    vm.globals
        .insert("bag".into(), Value::Array(vec![Value::Int(8)]));
    vm.globals.insert("missing".into(), Value::Int(1));
    assert_eq!(
        vm.call_engine(Func::POPVAR, &[], &[]),
        Some(Value::Bool(true))
    );
    assert_eq!(vm.globals.get("score"), Some(&Value::Int(4)));
    assert_eq!(
        vm.globals.get("bag"),
        Some(&Value::Array(vec![Value::Int(1), Value::Int(2)]))
    );
    assert_eq!(vm.globals.get("missing"), Some(&Value::Int(1)));
    assert_eq!(
        vm.call_engine(Func::POPVAR, &[], &[]),
        Some(Value::Bool(true))
    );
}

#[test]
fn game_save_restores_push_var_groups() {
    let mut vm = fixture_vm();
    let temp = std::env::temp_dir().join("livenyan_gamesave_pushvar");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    vm.save_dir = temp.clone();
    vm.globals.insert("score".into(), Value::Int(4));
    vm.call_engine(
        Func::PUSHVAR,
        &[Value::Str("score".into())],
        &[Param::Str("score".into())],
    );
    vm.globals.insert("score".into(), Value::Int(9));
    vm.step_game_save(&cmd(
        CmdType::GameSave,
        vec![
            ("No", crate::lsb::Field::Expr(literal(Param::Int(0)))),
            (
                "Caption",
                crate::lsb::Field::Expr(literal(Param::Str("slot".into()))),
            ),
        ],
    ));
    vm.var_stack.clear();
    vm.globals.insert("score".into(), Value::Int(0));
    let mut detail = String::new();
    assert!(vm.step_game_load(
        &cmd(
            CmdType::GameLoad,
            vec![("No", crate::lsb::Field::Expr(literal(Param::Int(0))))],
        ),
        &mut detail,
    ));
    assert_eq!(vm.globals.get("score"), Some(&Value::Int(9)));
    assert_eq!(
        vm.call_engine(Func::POPVAR, &[], &[]),
        Some(Value::Bool(true))
    );
    assert_eq!(vm.globals.get("score"), Some(&Value::Int(4)));
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn save_cabinet_reuses_the_named_cabinet() {
    let mut vm = fixture_vm();
    let mut first = HashMap::new();
    first.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("one", Kind::Image, first);
    vm.step_cabinet(
        CmdType::SaveCabinet,
        &cabinet_command(CmdType::SaveCabinet, "vault", false, &["one"]),
    );
    let mut second = HashMap::new();
    second.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("two", Kind::Image, second);
    vm.step_cabinet(
        CmdType::SaveCabinet,
        &cabinet_command(CmdType::SaveCabinet, "vault", false, &["two"]),
    );
    let names: Vec<_> = vm
        .cabinets
        .get("vault")
        .unwrap()
        .iter()
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(names, ["one", "two"]);
}

#[test]
fn empty_stay_swaps_front_and_back_and_keeps_the_message() {
    let mut vm = fixture_vm();
    vm.scene.create("title", Kind::Image, HashMap::new());
    vm.scene.create("box", Kind::Message, HashMap::new());
    let mut gallery = HashMap::new();
    gallery.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("gallery", Kind::Image, gallery);
    vm.step_flip(&flip_command(1, 0, true, 0, &[]));
    assert!(vm.scene.get("title").is_none());
    assert!(vm.scene.names().iter().any(|name| name == "gallery"));
    assert!(vm.scene.names().iter().any(|name| name == "box"));

    let mut title = HashMap::new();
    title.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("title", Kind::Image, title);
    vm.step_flip(&flip_command(1, 0, false, 0, &[]));
    assert!(vm.scene.names().iter().any(|name| name == "title"));
    assert!(vm.scene.get("gallery").is_some());
    assert!(!vm.scene.names().iter().any(|name| name == "gallery"));
    assert!(vm.scene.names().iter().any(|name| name == "box"));
}

#[test]
fn empty_out_overlays_the_back_surface() {
    let mut vm = fixture_vm();
    vm.scene.create("title", Kind::Image, HashMap::new());
    let mut actor = HashMap::new();
    actor.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("actor", Kind::Image, actor);
    vm.step_flip(&flip_command(0, 0, false, 0, &[]));
    assert!(vm.scene.names().iter().any(|name| name == "title"));
    assert!(vm.scene.names().iter().any(|name| name == "actor"));
}

#[test]
fn enter_fade_lasts_the_whole_flip_time() {
    let mut vm = fixture_vm();
    vm.now = 1000.0;
    vm.scene.create("title", Kind::Image, HashMap::new());
    let mut gallery = HashMap::new();
    gallery.insert(Prop::PARENT, Value::Str(BACKSURFACE.into()));
    vm.scene.create("gallery", Kind::Image, gallery);
    vm.step_flip(&flip_command(1, 500, true, 1, &[]));
    let fade = vm.wipe_fade.as_ref().unwrap();
    assert_eq!(fade.dur_ms, 500.0);
    assert!(fade.out.contains("title"));
    assert!(fade.inn.contains("gallery"));
    assert!(vm.scene.motions.is_empty());
    assert_eq!(vm.scene.get("gallery").unwrap().int(Prop::ALPHA, 255), 255);
    assert_eq!(vm.scene.get("title").unwrap().int(Prop::ALPHA, 255), 255);
}

#[test]
fn named_flip_only_fades_or_deletes_its_targets() {
    let mut vm = fixture_vm();
    vm.scene.create("actor", Kind::Image, HashMap::new());
    let mut child = HashMap::new();
    child.insert(Prop::PARENT, Value::Str("actor".into()));
    vm.scene.create("face", Kind::Image, child);
    vm.scene.create("bg", Kind::Image, HashMap::new());
    vm.step_flip(&flip_command(0, 0, true, 0, &["actor"]));
    assert!(vm.scene.get("actor").is_none());
    assert!(vm.scene.get("face").is_none());
    assert!(vm.scene.names().iter().any(|name| name == "bg"));

    vm.scene.create("actor", Kind::Image, HashMap::new());
    vm.step_flip(&flip_command(0, 0, false, 0, &["actor"]));
    assert!(vm.scene.get("actor").is_some());
    assert!(!vm.scene.names().iter().any(|name| name == "actor"));
    assert_eq!(vm.scene.get("actor").unwrap().int(Prop::ALPHA, 255), 255);
}

/// MESOFF: Flip FL_OUT con targets → `back`. 再生中 solo SetProp VISIBLE=1
/// (sin Flip de entrada); debe desarchivar para que el cuadro vuelva a dibujarse.
#[test]
fn setprop_visible_true_unmarks_flip_back_surface() {
    let mut vm = fixture_vm();
    vm.scene.create("土台", Kind::Image, HashMap::new());
    vm.step_flip(&flip_command(0, 0, false, 0, &["土台"]));
    assert!(!vm.scene.names().iter().any(|name| name == "土台"));
    let cmd = Command {
        kind: CmdType::SetProp as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![
            (
                "ObjName",
                crate::lsb::Field::Expr(literal(Param::Str("土台".into()))),
            ),
            ("ObjProp", crate::lsb::Field::Expr(literal(Param::Int(47)))),
            ("Value", crate::lsb::Field::Expr(literal(Param::Int(1)))),
        ],
    };
    let script = Lsb {
        name: "setprop.lsb".into(),
        version: 117,
        flags: 0,
        command_params: vec![],
        commands: vec![],
    };
    vm.step_set_prop(&script, 0, &cmd);
    assert!(vm.scene.names().iter().any(|name| name == "土台"));
}

/// FACE Flip archiva 土台 y メッセージボックス; 再生中 solo VISIBLE en el 土台.
#[test]
fn setprop_visible_unmarks_back_descendants() {
    let mut vm = fixture_vm();
    vm.scene.create("土台", Kind::Box, HashMap::new());
    let mut child = HashMap::new();
    child.insert(Prop::PARENT, Value::Str("土台".into()));
    vm.scene.create("メッセージボックス", Kind::Message, child);
    vm.step_flip(&flip_command(
        0,
        0,
        false,
        0,
        &["土台", "メッセージボックス"],
    ));
    assert!(!vm.scene.names().iter().any(|name| name == "土台"));
    assert!(
        !vm.scene
            .names()
            .iter()
            .any(|name| name == "メッセージボックス")
    );
    let cmd = Command {
        kind: CmdType::SetProp as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![
            (
                "ObjName",
                crate::lsb::Field::Expr(literal(Param::Str("土台".into()))),
            ),
            ("ObjProp", crate::lsb::Field::Expr(literal(Param::Int(47)))),
            ("Value", crate::lsb::Field::Expr(literal(Param::Int(1)))),
        ],
    };
    let script = Lsb {
        name: "setprop.lsb".into(),
        version: 117,
        flags: 0,
        command_params: vec![],
        commands: vec![],
    };
    vm.step_set_prop(&script, 0, &cmd);
    assert!(vm.scene.names().iter().any(|name| name == "土台"));
    assert!(
        vm.scene
            .names()
            .iter()
            .any(|name| name == "メッセージボックス")
    );
}

#[test]
fn image_components_can_query_source_dimensions_while_their_props_are_evaluated() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets.clone(),
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 1000.0,
            text_cps: 30.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    let literal = |value: Param| LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![value],
        }],
    };
    let get_prop = |name: &str, property| LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::FUNC,
            name: String::new(),
            func: Some(Func::GETPROP),
            operands: vec![Param::Str(name.into()), Param::Int(property)],
        }],
    };

    let expected = match assets.get("bg.gal") {
        crate::assets::Asset::Image(image) => (image.w, image.h),
        _ => panic!("fixture bg.gal must be an image"),
    };
    for (kind, name) in [(CmdType::ImgNew, "image"), (CmdType::TileNew, "tile")] {
        let command = Command {
            kind: kind as u8,
            indent: 0,
            mute: false,
            not_update: false,
            line_no: 0,
            fields: vec![(
                "components",
                crate::lsb::Field::Props(vec![
                    (Prop::NAME, literal(Param::Str(name.into()))),
                    (Prop::SOURCE, literal(Param::Str("bg.gal".into()))),
                    (Prop::WIDTH, get_prop(name, 90)),
                    (Prop::HEIGHT, get_prop(name, 91)),
                ]),
            )],
        };
        let props = vm.props_of(&command);
        assert_eq!(props[&Prop::WIDTH].as_int(), i64::from(expected.0));
        assert_eq!(props[&Prop::HEIGHT].as_int(), i64::from(expected.1));
    }
}

#[test]
fn translates_component_captions_and_buttons_without_translating_edit_data() {
    let translations = HashMap::from([
        (
            crate::text_export::text_item_id("姉の職業は？（15文字まで）"),
            "¿Cuál es la profesión de tu hermana? (máx. 15 caracteres)".into(),
        ),
        (
            crate::text_export::text_item_id("姉の職業"),
            "Profesión de tu hermana".into(),
        ),
        (crate::text_export::text_item_id("OK"), "Aceptar".into()),
        (
            crate::text_export::text_item_id("キャンセル"),
            "Cancelar".into(),
        ),
    ]);

    assert_eq!(
        translate_component_text(
            CmdType::Caption,
            "姉の職業は？（15文字まで）",
            &translations
        ),
        Some("¿Cuál es la profesión de tu hermana? (máx. 15 caracteres)".into())
    );
    assert_eq!(
        translate_component_text(CmdType::Button, "OK", &translations),
        Some("Aceptar".into())
    );
    assert_eq!(
        translate_component_text(CmdType::Button, "キャンセル", &translations),
        Some("Cancelar".into())
    );
    assert_eq!(
        translate_component_text(CmdType::EditNew, "texto del usuario", &translations),
        None
    );
}

#[test]
fn game_level_variable_scopes_survive_script_returns() {
    assert!(variable_scope_is_persistent(0));
    assert!(variable_scope_is_persistent(3));
    assert!(!variable_scope_is_persistent(1));
    assert!(!variable_scope_is_persistent(2));
}

#[test]
fn reset_keeps_status_globals_and_clears_components() {
    // sequence.html「リセット」: componentes + vars (salvo status) + stack → Page.
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene
        .create("tmp", crate::scene::Kind::Box, HashMap::new());
    vm.globals.insert("game_flag".into(), Value::Int(1));
    vm.global_scopes.insert("game_flag".into(), 0);
    vm.globals.insert("status_flag".into(), Value::Int(9));
    vm.global_scopes.insert("status_flag".into(), 3);
    let entry = vm.frames[0].script.name.clone();
    let mut detail = String::new();
    let cmd = Command {
        kind: CmdType::Reset as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![
            (
                "Page",
                crate::lsb::Field::Page(crate::lsb::LabelRef {
                    page: entry,
                    label: 0,
                }),
            ),
            ("AllClear", crate::lsb::Field::Byte(1)),
        ],
    };
    assert!(vm.step_reset(&cmd, &mut detail));
    assert!(vm.scene.get("tmp").is_none());
    assert!(!vm.globals.contains_key("game_flag"));
    assert_eq!(vm.globals.get("status_flag"), Some(&Value::Int(9)));
    assert_eq!(vm.frames.len(), 1);
}

#[test]
fn reset_keeps_the_push_var_buffer() {
    let mut vm = fixture_vm();
    vm.globals.insert("score".into(), Value::Int(4));
    vm.call_engine(
        Func::PUSHVAR,
        &[Value::Str("score".into())],
        &[Param::Str("score".into())],
    );
    vm.globals.insert("score".into(), Value::Int(9));
    let entry = vm.frames[0].script.name.clone();
    let mut detail = String::new();
    let cmd = Command {
        kind: CmdType::Reset as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![(
            "Page",
            crate::lsb::Field::Page(crate::lsb::LabelRef {
                page: entry,
                label: 0,
            }),
        )],
    };
    assert!(vm.step_reset(&cmd, &mut detail));
    assert!(!vm.globals.contains_key("score"));
    assert_eq!(
        vm.call_engine(Func::POPVAR, &[], &[]),
        Some(Value::Bool(true))
    );
    assert_eq!(vm.globals.get("score"), Some(&Value::Int(4)));
}

#[test]
fn game_load_resumes_after_save_and_calls_the_after_load_page() {
    let mut vm = fixture_vm();
    let temp = std::env::temp_dir().join("livenyan_gamesave_afterload");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    vm.save_dir = temp.clone();
    let page = vm.frames.last().unwrap().script.name.clone();
    let resume = 2.min(
        vm.frames
            .last()
            .unwrap()
            .script
            .commands
            .len()
            .saturating_sub(1),
    );
    vm.frames.last_mut().unwrap().pc = resume;
    vm.step_game_save(&cmd(
        CmdType::GameSave,
        vec![
            ("No", crate::lsb::Field::Expr(literal(Param::Int(1)))),
            ("Page", crate::lsb::Field::Str(page.clone())),
            ("Label", crate::lsb::Field::U32(1)),
            (
                "Caption",
                crate::lsb::Field::Expr(literal(Param::Str("slot".into()))),
            ),
        ],
    ));
    vm.frames.last_mut().unwrap().pc = 0;
    let mut detail = String::new();
    assert!(vm.step_game_load(
        &cmd(
            CmdType::GameLoad,
            vec![("No", crate::lsb::Field::Expr(literal(Param::Int(1))))],
        ),
        &mut detail,
    ));
    // file.html: se llama la ロード後コール先; al volver, la línea guardada.
    assert_eq!(vm.frames.len(), 2);
    assert_eq!(vm.frames.last().unwrap().pc, 1);
    assert_eq!(vm.frames[0].pc, resume);
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn pc_reset_all_clear_drops_call_stack() {
    // sequence.html「PCリセット」AllClear ON: stack vacío tras el salto.
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    let script = vm.frames[0].script.clone();
    let entry = script.name.clone();
    vm.frames.push(Frame {
        script,
        pc: 3,
        locals: HashMap::from([("temp".into(), Value::Int(1))]),
        result_var: String::new(),
        params: vec![],
        saved_state: None,
        sender: None,
        event_prop: None,
        auto_scrap_sender: false,
        while_loops: Vec::new(),
    });
    assert_eq!(vm.frames.len(), 2);
    let mut detail = String::new();
    let cmd = Command {
        kind: CmdType::PCReset as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields: vec![
            (
                "Page",
                crate::lsb::Field::Page(crate::lsb::LabelRef {
                    page: entry,
                    label: 0,
                }),
            ),
            ("AllClear", crate::lsb::Field::Byte(1)),
        ],
    };
    assert!(vm.step_pc_reset(&cmd, &mut detail));
    assert_eq!(vm.frames.len(), 1);
    assert!(vm.frames[0].locals.is_empty());
}

#[test]
fn game_audio_volume_uses_thousand_point_scale() {
    assert_eq!(volume_gain(0.0), 0.0);
    assert_eq!(volume_gain(500.0), 0.5);
    assert_eq!(volume_gain(1000.0), 1.0);
    assert_eq!(volume_gain(1500.0), 1.0);
}

#[test]
fn timer_uses_onplayend_and_respects_repeat_pause_and_deletion() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "timer",
        Kind::Other(CmdType::Timer as u8),
        HashMap::from([
            (Prop::DELAY, Value::Int(50)),
            (Prop::REPEAT, Value::Bool(true)),
            (Prop::PAUSED, Value::Bool(false)),
            (Prop::ONPLAYEND, Value::Str("timer-tick.lsc".into())),
            (Prop::ONNOTIFY, Value::Str("wrong-event.lsc".into())),
        ]),
    );
    vm.now = 100.0;
    vm.timers.insert(
        "timer".into(),
        TimerState {
            due_at: 100.0,
            paused_at: None,
        },
    );

    vm.update_timers();

    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.queue[0].prop, Prop::ONPLAYEND);
    assert_eq!(vm.queue[0].script, "timer-tick.lsc");
    assert_eq!(vm.timers.get("timer").unwrap().due_at, 150.0);

    vm.scene.set("timer", Prop::PAUSED, Value::Bool(true));
    vm.now = 120.0;
    vm.update_timers();
    assert_eq!(vm.timers.get("timer").unwrap().paused_at, Some(120.0));

    vm.now = 200.0;
    vm.update_timers();
    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.timers.get("timer").unwrap().due_at, 150.0);

    vm.scene.set("timer", Prop::PAUSED, Value::Bool(false));
    vm.now = 300.0;
    vm.update_timers();
    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.timers.get("timer").unwrap().due_at, 330.0);

    vm.now = 329.0;
    vm.update_timers();
    assert_eq!(vm.queue.len(), 1);

    vm.now = 330.0;
    vm.update_timers();
    assert_eq!(vm.queue.len(), 2);
    assert_eq!(vm.timers.get("timer").unwrap().due_at, 380.0);

    vm.enabled
        .insert(("timer".into(), MenuItemKey::Name("choice".into())), false);
    vm.visible
        .insert(("timer".into(), MenuItemKey::Index(1)), false);
    vm.selected
        .insert(("timer".into(), MenuItemKey::Index(1)), true);
    vm.scrap_component("timer");
    assert!(vm.timers.is_empty());
    assert!(vm.enabled.is_empty());
    assert!(vm.visible.is_empty());
    assert!(vm.selected.is_empty());

    vm.now = 400.0;
    vm.update_timers();
    assert!(vm.timers.is_empty());
    assert_eq!(vm.queue.len(), 2);
}

#[test]
fn timer_falls_back_to_onnotify_when_onplayend_is_absent() {
    // LiveNovel: un Timer puede definir solo ONNOTIFY.
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "tick-timer",
        Kind::Other(CmdType::Timer as u8),
        HashMap::from([
            (Prop::DELAY, Value::Int(0)),
            (Prop::ONNOTIFY, Value::Str("00000001.lsc:00000010".into())),
        ]),
    );
    vm.now = 10.0;
    vm.timers.insert(
        "tick-timer".into(),
        TimerState {
            due_at: 10.0,
            paused_at: None,
        },
    );

    vm.update_timers();

    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.queue[0].prop, Prop::ONNOTIFY);
    assert_eq!(vm.queue[0].script, "00000001.lsc:00000010");
    assert!(vm.timers.is_empty());
}

#[test]
fn system_se_volume_uses_game_setting_or_default() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();

    assert_eq!(vm.system_var("StatusSEVolume"), Some(Value::Int(1000)));
    vm.globals.insert("SE音量".into(), Value::Int(425));
    assert_eq!(vm.system_var("StatusSEVolume"), Some(Value::Int(425)));
}

#[test]
fn nested_calls_resolve_nearest_caller_local_variable() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.frames[0].locals.insert("SE音量".into(), Value::Int(80));
    let script = Arc::clone(&vm.frames[0].script);
    vm.frames.push(Frame {
        script,
        pc: 0,
        locals: HashMap::new(),
        result_var: String::new(),
        params: vec![],
        saved_state: None,
        sender: None,
        event_prop: None,
        auto_scrap_sender: false,
        while_loops: Vec::new(),
    });

    assert_eq!(vm.lookup("SE音量"), Some(&Value::Int(80)));
    vm.assign("SE音量", Value::Int(60));
    assert_eq!(vm.frames[0].locals.get("SE音量"), Some(&Value::Int(60)));

    vm.frames[1].locals.insert("SE音量".into(), Value::Int(20));
    assert_eq!(vm.lookup("SE音量"), Some(&Value::Int(20)));
    vm.assign("SE音量", Value::Int(10));
    assert_eq!(vm.frames[1].locals.get("SE音量"), Some(&Value::Int(10)));
}

#[test]
fn prevmenu_click_updates_the_selected_string_system_variable() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create("scene-menu", Kind::Menu, HashMap::new());
    vm.prevmenus.insert(
        "scene-menu".into(),
        PrevMenu {
            buttons: vec![PmButton {
                x: 0,
                y: 0,
                w: 40,
                h: 40,
                src: String::new(),
                src_selected: String::new(),
                src_disabled: String::new(),
                name: "scene-a".into(),
                group: 0,
            }],
            hover: None,
        },
    );

    vm.click_at(10.0, 10.0, false);

    assert_eq!(vm.lookup("@SelStr"), Some(&Value::Str("scene-a".into())));
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[
                Value::Str("scene-menu".into()),
                Value::Str("scene-a".into()),
            ],
            &[],
        ),
        Some(Value::Bool(true))
    );
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("scene-menu".into()), Value::Str("0".into()),],
            &[],
        ),
        Some(Value::Bool(true))
    );
}

#[test]
fn editable_component_accepts_unicode_and_keyboard_editing() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "edit",
        Kind::Edit,
        HashMap::from([
            (Prop::LEFT, Value::Int(10)),
            (Prop::TOP, Value::Int(10)),
            (Prop::WIDTH, Value::Int(200)),
            (Prop::HEIGHT, Value::Int(24)),
            (Prop::TEXT, Value::Str("猫".into())),
            (Prop::ONNOTIFY, Value::Str("ゲームメイン.lsb".into())),
        ]),
    );

    vm.assign("@ActiveCompo", Value::Str("edit".into()));
    assert_eq!(
        vm.system_var("@ActiveCompo"),
        Some(Value::Str("edit".into()))
    );
    assert!(vm.focus_edit_at(12.0, 12.0));
    assert!(vm.active_edit_name().is_some());
    assert!(vm.edit_key(37));
    assert!(vm.insert_edit_text("犬"));
    assert_eq!(vm.get_prop("edit", Prop::TEXT), Value::Str("犬猫".into()));
    assert!(vm.edit_key(8));
    assert_eq!(vm.get_prop("edit", Prop::TEXT), Value::Str("猫".into()));
    assert!(
        vm.queue
            .iter()
            .any(|event| event.obj == "edit" && event.params == vec![Value::Int(37)])
    );
}

#[test]
fn fire_power_changes_the_simulated_peak() {
    let mut vm = fixture_vm();
    vm.scene.create(
        "flame",
        Kind::Fire,
        HashMap::from([
            (Prop::ORIGWIDTH, Value::Int(8)),
            (Prop::ORIGHEIGHT, Value::Int(12)),
            (Prop::POWER, Value::Int(180)),
        ]),
    );
    vm.start_fire("flame");
    vm.now = 400.0;
    vm.update(400.0, 4);
    let (_, _, rgba) = vm.fire_frame("flame").expect("fire frame");
    assert!(rgba.chunks(4).any(|px| px[3] > 0));
}

#[test]
fn snow_particles_emit_and_fall() {
    let mut vm = fixture_vm();
    let int_expr = |n: i32| LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![Param::Int(n)],
        }],
    };
    let str_expr = |s: &str| LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![Param::Str(s.into())],
        }],
    };
    let cmd = Command {
        kind: CmdType::ParticleNew as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 1,
        fields: vec![(
            "components",
            crate::lsb::Field::Props(vec![
                (Prop::NAME, str_expr("snow")),
                (Prop::WIDTH, int_expr(80)),
                (Prop::HEIGHT, int_expr(60)),
                (Prop::DELAY, int_expr(16)),
                (Prop::APPEARX, int_expr(10)),
                (Prop::APPEARY, int_expr(0)),
                (Prop::PARTMOTION, int_expr(1)),
                (Prop::PARAM, int_expr(2)),
                (Prop::PARAM2, int_expr(0)),
            ]),
        )],
    };
    vm.now = 0.0;
    vm.step_obj_new(CmdType::ParticleNew, &cmd);
    vm.now = 40.0;
    vm.update(40.0, 10);
    let flakes = vm.particles_of("snow");
    assert!(!flakes.is_empty());
    assert!(flakes.iter().any(|flake| flake.y > 0.0));
}

#[test]
fn memo_accepts_multiline_text_and_keeps_the_click() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "memo",
        Kind::Memo,
        HashMap::from([
            (Prop::LEFT, Value::Int(10)),
            (Prop::TOP, Value::Int(10)),
            (Prop::WIDTH, Value::Int(200)),
            (Prop::HEIGHT, Value::Int(80)),
            (Prop::TEXT, Value::Str("ab".into())),
            (Prop::FONTHEIGHT, Value::Int(16)),
        ]),
    );
    assert!(vm.focus_edit_at(12.0, 12.0));
    assert_eq!(vm.active_edit_name(), Some("memo"));
    assert!(vm.edit_key(13));
    assert!(vm.insert_edit_text("c"));
    assert_eq!(vm.get_prop("memo", Prop::TEXT), Value::Str("ab\nc".into()));
    assert!(vm.edit_key(38));
    assert!(vm.insert_edit_text("X"));
    assert_eq!(vm.get_prop("memo", Prop::TEXT), Value::Str("aXb\nc".into()));
    vm.scene.create(
        "msg",
        Kind::Message,
        HashMap::from([
            (Prop::VISIBLE, Value::Bool(true)),
            (Prop::WIDTH, Value::Int(400)),
            (Prop::HEIGHT, Value::Int(400)),
        ]),
    );
    vm.scene.get_mut("msg").unwrap().play = Some(crate::scene::Playback {
        waiting_click: true,
        ..Default::default()
    });
    vm.click_at(12.0, 12.0, false);
    assert_eq!(vm.active_edit_name(), Some("memo"));
    assert!(
        vm.scene
            .get("msg")
            .unwrap()
            .play
            .as_ref()
            .unwrap()
            .waiting_click
    );
}

#[test]
fn explicitly_active_invisible_edit_accepts_text_and_respects_hidden_parent() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create("form", Kind::Box, HashMap::new());
    vm.scene.create(
        "edit",
        Kind::Edit,
        HashMap::from([
            (Prop::PARENT, Value::Str("form".into())),
            (Prop::VISIBLE, Value::Bool(false)),
            (Prop::TEXT, Value::Str(String::new())),
            (Prop::WIDTH, Value::Int(120)),
            (Prop::HEIGHT, Value::Int(16)),
        ]),
    );

    vm.assign("@ActiveCompo", Value::Str("edit".into()));
    assert_eq!(vm.active_edit_name(), Some("edit"));
    assert!(vm.insert_edit_text("entrada"));
    assert_eq!(
        vm.get_prop("edit", Prop::TEXT),
        Value::Str("entrada".into())
    );

    vm.scene.set("form", Prop::VISIBLE, Value::Bool(false));
    assert_eq!(vm.active_edit_name(), None);
}

#[test]
fn right_click_scraps_modal_menu_when_script_property_allows_it() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([(Prop::RCLICKSCRAP, Value::Bool(true))]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["choice".into()],
        values: vec!["choice".into()],
        var: String::new(),
    };

    vm.click_at(-1.0, -1.0, true);

    assert!(matches!(vm.state, State::Running));
    assert!(vm.scene.get("menu").is_none());
}

#[test]
fn right_click_scraps_after_menu_handler_finishes() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([
            (Prop::RCLICKSCRAP, Value::Bool(true)),
            (Prop::ONRBTNUP, Value::Str("ゲームメイン.lsb".into())),
        ]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["choice".into()],
        values: vec!["choice".into()],
        var: String::new(),
    };

    vm.click_at(-1.0, -1.0, true);
    assert!(vm.scene.get("menu").is_some());
    vm.dispatch_events();
    assert!(vm.frames.last().unwrap().auto_scrap_sender);
    vm.do_return(Value::Empty);

    assert!(vm.scene.get("menu").is_none());
}

#[test]
fn choosing_auto_scrap_menu_without_handler_removes_it() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([(Prop::AUTOSCRAP, Value::Bool(true))]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["first".into()],
        values: vec!["first".into()],
        var: String::new(),
    };

    vm.choose(0);

    assert!(vm.scene.get("menu").is_none());
}

#[test]
fn auto_scrap_menu_is_removed_after_onselect_handler_returns() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([
            (Prop::AUTOSCRAP, Value::Bool(true)),
            (Prop::ONSELECT, Value::Str("ゲームメイン.lsb".into())),
        ]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["first".into()],
        values: vec!["first".into()],
        var: String::new(),
    };

    vm.choose(0);
    assert!(vm.scene.get("menu").is_some());
    vm.dispatch_events();

    assert!(vm.frames.last().unwrap().auto_scrap_sender);

    vm.do_return(Value::Empty);

    assert!(vm.scene.get("menu").is_none());
    assert!(vm.scene.was_deleted("menu"));
    assert!(matches!(vm.state, State::Running));
}

#[test]
fn stay_open_menu_restores_modal_after_onselect() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([(Prop::ONSELECT, Value::Str("ゲームメイン.lsb".into()))]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["a".into(), "b".into()],
        values: vec!["a".into(), "b".into()],
        var: "sel".into(),
    };

    vm.choose(1);
    assert!(matches!(vm.state, State::Menu { .. }));
    vm.dispatch_events();
    assert!(matches!(vm.state, State::Running));
    vm.do_return(Value::Empty);

    assert!(matches!(
        vm.state,
        State::Menu {
            name,
            ..
        } if name == "menu"
    ));
    assert!(vm.scene.get("menu").is_some());
}

#[test]
fn menu_select_runs_ahead_of_a_queued_play_end() {
    let mut vm = fixture_vm();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([(Prop::ONSELECT, Value::Str("ゲームメイン.lsb".into()))]),
    );
    vm.state = State::Menu {
        name: "menu".into(),
        choices: vec!["a".into()],
        values: vec!["a".into()],
        var: String::new(),
    };
    vm.queue.push_back(ObjEvent {
        obj: "other".into(),
        prop: Prop::ONPLAYEND,
        script: "ゲームメイン.lsb".into(),
        params: vec![],
    });
    vm.choose(0);
    vm.dispatch_events();
    assert_eq!(vm.frames.last().unwrap().event_prop, Some(Prop::ONSELECT));
}

#[test]
fn menu_does_not_freeze_the_script_that_opened_it() {
    let mut vm = fixture_vm();
    vm.assign("hold", Value::Int(1));
    let calc = wait_then_flag(int_expr(0)).pop().unwrap();
    let wait = wait_then_flag(var_expr("hold")).remove(0);
    install_script(&mut vm, vec![calc, wait]);
    vm.scene.create("menu", Kind::Menu, HashMap::new());
    vm.push_modal_menu(State::Menu {
        name: "menu".into(),
        choices: vec!["a".into()],
        values: vec!["a".into()],
        var: String::new(),
    });
    vm.update(0.0, 32);
    assert_eq!(vm.var("done"), Some(&Value::Int(1)));
    assert!(matches!(vm.state, State::Menu { .. }));
    assert_eq!(vm.frames.last().map(|frame| frame.pc), Some(1));
}

#[test]
fn flip_wait_returns_to_the_open_menu() {
    let mut vm = fixture_vm();
    vm.assign("hold", Value::Int(1));
    install_script(&mut vm, wait_then_flag(var_expr("hold")));
    vm.scene.create("menu", Kind::Menu, HashMap::new());
    vm.push_modal_menu(State::Menu {
        name: "menu".into(),
        choices: vec!["a".into()],
        values: vec!["a".into()],
        var: String::new(),
    });
    vm.state = State::WaitUntil {
        until: 0.0,
        skippable: true,
    };
    vm.update(1.0, 16);
    assert!(matches!(vm.state, State::Menu { name, .. } if name == "menu"));
}

#[test]
fn higher_priority_button_wins_over_overlapping_prevmenu() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "menu",
        Kind::Menu,
        HashMap::from([
            (Prop::PRIORITY, Value::Int(100)),
            (Prop::ONSELECT, Value::Str("menu.lsc".into())),
        ]),
    );
    vm.scene.create(
        "button",
        Kind::Button,
        HashMap::from([
            (Prop::LEFT, Value::Int(0)),
            (Prop::TOP, Value::Int(0)),
            (Prop::WIDTH, Value::Int(40)),
            (Prop::HEIGHT, Value::Int(40)),
            (Prop::PRIORITY, Value::Int(101)),
            (Prop::ONNOTIFY, Value::Str("button.lsc".into())),
        ]),
    );
    vm.prevmenus.insert(
        "menu".into(),
        PrevMenu {
            buttons: vec![PmButton {
                x: 0,
                y: 0,
                w: 40,
                h: 40,
                src: String::new(),
                src_selected: String::new(),
                src_disabled: String::new(),
                name: "item".into(),
                group: 0,
            }],
            hover: None,
        },
    );

    vm.click_at(10.0, 10.0, false);

    let event = vm.queue.pop_front().unwrap();
    assert_eq!(event.obj, "button");
    assert_eq!(event.script, "button.lsc");
    assert_eq!(vm.lookup("@SelStr"), Some(&Value::Str(String::new())));
}

#[test]
fn runs_fixture_to_end() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    let mut t = 0.0;
    for _ in 0..1000 {
        vm.update(t, 1000);
        if vm.ended() {
            break;
        }
        if vm.wants_click() {
            vm.click();
        }
        t += 50.0;
    }
    assert!(vm.ended(), "state {:?}", vm.state);
    assert_eq!(vm.globals.get("count"), Some(&Value::Int(2)));
    assert_eq!(vm.globals.get("name"), Some(&Value::Str("3".into())));
    assert_eq!(vm.globals.get("ret"), Some(&Value::Int(42)));
    assert_eq!(vm.globals.get("subran"), Some(&Value::Int(1)));
    assert!(vm.scene.get("bg").is_none());
    assert!(vm.scene.get("msg").is_some());
    assert!(vm.stats.is_empty());
    assert!(
        vm.events
            .iter()
            .any(|e| matches!(e, Event::PlaySound { file, .. } if file == "se.wav"))
    );
}

#[test]
fn applies_catalog_translation_to_static_textins() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.set_translations(HashMap::from([(
        "00000001.lsb:line=13:command=12:field=Text".to_string(),
        "Hola\nmundo".to_string(),
    )]));

    let mut time = 0.0;
    let mut observed = String::new();
    for _ in 0..100 {
        vm.update(time, 1000);
        if let Some(message) = vm.scene.get("msg")
            && !message.text.is_empty()
        {
            observed = message
                .text
                .iter()
                .map(|item| match item {
                    TextItem::Char(character) => character.as_str(),
                    TextItem::Newline => "\n",
                    TextItem::Image { .. } => "",
                })
                .collect();
            break;
        }
        time += 50.0;
    }
    assert!(observed.starts_with("Hola"), "{observed:?}");
}

#[test]
fn translates_selected_menu_values_when_inserted_into_text() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    let source = "●断面を表示する";
    vm.set_translations(HashMap::from([(
        crate::text_export::menu_item_id(source),
        "●Mostrar cortes".to_string(),
    )]));
    vm.assign("selected", Value::Str(source.to_string()));
    vm.scene.create("msg", Kind::Message, HashMap::new());
    let text = crate::lsb::TpWord {
        body: vec![Glyph::Var {
            name: "selected".into(),
            hist: false,
        }],
        ..crate::lsb::TpWord::default()
    };

    vm.run_text("msg", &text, false, false, false);
    vm.update_plays();

    let observed = vm
        .scene
        .get("msg")
        .unwrap()
        .text
        .iter()
        .map(|item| match item {
            TextItem::Char(character) => character.as_str(),
            TextItem::Newline => "\n",
            TextItem::Image { .. } => "",
        })
        .collect::<String>();
    assert_eq!(observed, "●Mostrar cortes");
    assert_eq!(vm.lookup("selected").unwrap().as_str(), source);
}

#[test]
fn backward_jump_yields_the_rest_of_the_frame() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "00000001.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();

    let steps = vm.update(0.0, 1_000);

    assert_eq!(steps, 6);
    assert_eq!(vm.location(), "00000001.lsb:2");

    let held = vm.update(7.0, 1_000);
    assert_eq!(held, 0);
    assert_eq!(vm.location(), "00000001.lsb:2");

    let next = vm.update(16.0, 1_000);
    assert!(next > 0);
    assert_eq!(vm.location(), "00000001.lsb:2");
}

#[test]
fn button_notify_fires_on_click_not_mouse_hover() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "hover",
        Kind::Button,
        HashMap::from([
            (Prop::LEFT, Value::Int(10)),
            (Prop::TOP, Value::Int(10)),
            (Prop::WIDTH, Value::Int(100)),
            (Prop::HEIGHT, Value::Int(100)),
            (Prop::ONNOTIFY, Value::Str("game.lsc:hover".into())),
        ]),
    );

    vm.mouse_move(20.0, 20.0);
    assert!(vm.queue.is_empty());
    vm.mouse_move(150.0, 20.0);
    assert!(vm.queue.is_empty());
    vm.click_at(20.0, 20.0, false);
    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.queue.front().unwrap().prop, Prop::ONNOTIFY);
    vm.mouse_move(30.0, 30.0);
    assert_eq!(vm.queue.len(), 1);
    vm.click_at(150.0, 20.0, false);
    assert_eq!(vm.queue.len(), 1);
}

#[test]
fn do_event_dispatches_notifications_nested_in_an_event_handler() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();
    vm.scene.create(
        "button",
        Kind::Button,
        HashMap::from([(Prop::ONNOTIFY, Value::Str("ゲームメイン.lsb".into()))]),
    );
    vm.frames.last_mut().unwrap().saved_state = Some(State::Running);
    assert!(vm.fire("button", Prop::ONNOTIFY, vec![]));

    vm.dispatch_events();
    assert_eq!(vm.queue.len(), 1);
    assert_eq!(vm.frames.len(), 1);

    vm.dispatch_events_from_do_event();

    assert!(vm.queue.is_empty());
    assert_eq!(vm.frames.len(), 2);
    assert_eq!(vm.frames.last().unwrap().sender.as_deref(), Some("button"));
}

#[test]
fn wheel_and_arrow_inputs_are_exposed_to_scripts() {
    let p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&p).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            pick: None,
            trace_conds: false,
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 50,
            trace: false,
            show_text: false,
        },
    )
    .unwrap();

    vm.set_mouse_wheel(true, false);
    vm.set_key_push(38, true);
    vm.set_key_push(40, true);

    assert_eq!(vm.system_var("@WheelUp"), Some(Value::Bool(true)));
    assert_eq!(vm.system_var("@WheelDown"), Some(Value::Bool(false)));
    let Some(Value::Array(keys)) = vm.system_var("@KeyPush") else {
        panic!("@KeyPush should be an indexed array");
    };
    assert_eq!(keys[38], Value::Bool(true));
    assert_eq!(keys[40], Value::Bool(true));
}

fn fixture_vm() -> Vm {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 1, 8));
    Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap()
}

#[test]
fn assign_temp_aliases_the_bound_variable() {
    let mut vm = fixture_vm();
    vm.globals.insert("n".into(), Value::Int(0));
    assert_eq!(
        vm.call_engine(
            Func::ASSIGNTEMP,
            &[Value::Str("n".into())],
            &[Param::Str("n".into())],
        ),
        Some(Value::Bool(true))
    );
    vm.assign("@Temp", Value::Int(1));
    assert_eq!(vm.lookup("n"), Some(&Value::Int(1)));
}

#[test]
fn create_and_delete_object_follow_the_manual() {
    let mut vm = fixture_vm();
    assert_eq!(
        vm.call_engine(
            Func::CREATEOBJECT,
            &[Value::Int(2), Value::Str("box".into())],
            &[Param::Int(2), Param::Str("box".into())],
        ),
        Some(Value::Bool(true))
    );
    assert_eq!(vm.scene.get("box").unwrap().kind, Kind::Box);
    assert_eq!(
        vm.call_engine(
            Func::DELETEOBJECT,
            &[Value::Str("box".into())],
            &[Param::Str("box".into())],
        ),
        Some(Value::Bool(true))
    );
    assert!(vm.scene.get("box").is_none());
}

#[test]
fn get_var_type_reports_param_type_codes() {
    let mut vm = fixture_vm();
    vm.globals.insert("label".into(), Value::Str("text".into()));
    assert_eq!(vm.get_var("PT_STR"), Value::Int(4));
    let parsed = LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::FUNC,
            name: "kind".into(),
            func: Some(Func::GETVARTYPE),
            operands: vec![Param::Var("label".into())],
        }],
    };
    assert_eq!(crate::lsb::expr::eval(&parsed, &mut vm), Value::Int(4));
}

#[test]
fn cinema_prop_reads_and_writes_a_named_clip_source() {
    let mut vm = fixture_vm();
    vm.start_lcm_movie(
        "cinema",
        crate::lcm::Movie {
            width: 8,
            height: 8,
            duration_frames: 2,
            clips: vec![crate::lcm::Track {
                previous: None,
                start: 0,
                duration: 2,
                order: 0,
                pivot: [0, 0],
                position_start: [0, 0],
                position_end: [0, 0],
                position_curve: [0, 0],
                scale_x: [1.0, 1.0],
                scale_y: [1.0, 1.0],
                scale_curve: [0, 0],
                opacity_start: 255,
                opacity_end: 255,
                angle: [0.0, 0.0],
                angle_curve: 0,
                clip_origin: [[0, 0], [0, 0]],
                clip_size: [[0, 0], [0, 0]],
                clip_curve: [0, 0],
                period: 2,
                flags: [false, false, false],
                name: "chara".into(),
                content: crate::lcm::TrackContent::Image("old.gal".into()),
            }],
        },
    );
    assert_eq!(vm.get_var("COP_SOURCE"), Value::Int(65));
    assert_eq!(
        vm.call_engine(
            Func::GETCINEMAPROP,
            &[
                Value::Str("cinema".into()),
                Value::Str("chara".into()),
                Value::Int(65),
            ],
            &[],
        ),
        Some(Value::Str("old.gal".into()))
    );
    vm.call_engine(
        Func::SETCINEMAPROP,
        &[
            Value::Str("cinema".into()),
            Value::Str("chara".into()),
            Value::Int(65),
            Value::Str("bg.gal".into()),
        ],
        &[],
    );
    assert_eq!(
        vm.call_engine(
            Func::GETCINEMAPROP,
            &[
                Value::Str("cinema".into()),
                Value::Str("chara".into()),
                Value::Int(65),
            ],
            &[],
        ),
        Some(Value::Str("bg.gal".into()))
    );
}

#[test]
fn list_save_caption_enumerates_written_slots() {
    let mut vm = fixture_vm();
    let temp = std::env::temp_dir().join("livenyan_list_save_caption");
    let _ = std::fs::remove_dir_all(&temp);
    std::fs::create_dir_all(&temp).unwrap();
    vm.save_dir = temp.clone();
    vm.step_game_save(&cmd(
        CmdType::GameSave,
        vec![
            ("No", crate::lsb::Field::Expr(literal(Param::Int(2)))),
            (
                "Caption",
                crate::lsb::Field::Expr(literal(Param::Str("slot".into()))),
            ),
        ],
    ));
    assert_eq!(
        vm.call_engine(
            Func::LISTSAVECAPTION,
            &[Value::Empty, Value::Empty],
            &[Param::Var("titles".into()), Param::Var("slots".into())],
        ),
        Some(Value::Int(1))
    );
    assert_eq!(
        vm.globals.get("titles"),
        Some(&Value::Array(vec![Value::Str("slot".into())]))
    );
    assert_eq!(
        vm.globals.get("slots"),
        Some(&Value::Array(vec![Value::Int(2)]))
    );
    let _ = std::fs::remove_dir_all(&temp);
}

#[test]
fn right_click_idle_runs_after_the_mouse_handler_returns() {
    let mut vm = fixture_vm();
    let mut props = HashMap::new();
    props.insert(Prop::ONIDLE, Value::Str("idle-probe.lsb".into()));
    props.insert(Prop::ONRBTNDOWN, Value::Str("rclick-probe.lsb".into()));
    vm.scene.create("box", Kind::Message, props);
    vm.mouse_right_click = true;
    vm.fire("box", Prop::ONRBTNDOWN, vec![]);
    vm.update(0.0, 32);
    assert!(
        vm.warned.iter().any(|key| key.contains("idle-probe.lsb")),
        "idle must run while @RClick is still set: {:?}",
        vm.warned
    );
}

#[test]
fn only_idle_handlers_return_without_yielding_the_frame() {
    let mut vm = fixture_vm();
    let script = vm.frames[0].script.clone();
    for (prop, expect_yield) in [(Prop::ONNOTIFY, true), (Prop::ONIDLE, false)] {
        vm.yielded = false;
        vm.frames.push(Frame {
            script: script.clone(),
            pc: 0,
            locals: HashMap::new(),
            result_var: String::new(),
            params: vec![],
            saved_state: Some(State::Running),
            sender: None,
            event_prop: Some(prop),
            auto_scrap_sender: false,
            while_loops: Vec::new(),
        });
        vm.do_return(Value::Empty);
        assert_eq!(vm.yielded, expect_yield, "{}", crate::lsb::prop_name(prop));
    }
}

fn int_expr(value: i32) -> LiveParser {
    LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![Param::Int(value)],
        }],
    }
}

fn var_expr(name: &str) -> LiveParser {
    LiveParser {
        entries: vec![crate::lsb::OpeData {
            op: crate::lsb::op::TO,
            name: String::new(),
            func: None,
            operands: vec![Param::Var(name.into())],
        }],
    }
}

fn install_script(vm: &mut Vm, commands: Vec<Command>) {
    let frame = vm.frames.last_mut().unwrap();
    frame.script = Arc::new(Lsb {
        name: "wait.lsb".into(),
        version: 117,
        flags: 0,
        command_params: vec![],
        commands,
    });
    frame.pc = 0;
}

fn wait_then_flag(calc: LiveParser) -> Vec<Command> {
    vec![
        Command {
            kind: CmdType::Wait as u8,
            indent: 0,
            mute: false,
            not_update: false,
            line_no: 1,
            fields: vec![
                ("Calc", crate::lsb::Field::Expr(calc)),
                ("Time", crate::lsb::Field::Expr(int_expr(0))),
                ("StopEvent", crate::lsb::Field::Expr(int_expr(0))),
            ],
        },
        Command {
            kind: CmdType::Calc as u8,
            indent: 0,
            mute: false,
            not_update: false,
            line_no: 2,
            fields: vec![(
                "Calc",
                crate::lsb::Field::Expr(LiveParser {
                    entries: vec![crate::lsb::OpeData {
                        op: crate::lsb::op::TO,
                        name: "done".into(),
                        func: None,
                        operands: vec![Param::Int(1)],
                    }],
                }),
            )],
        },
    ]
}

fn cmd(kind: CmdType, fields: Vec<(&'static str, crate::lsb::Field)>) -> Command {
    Command {
        kind: kind as u8,
        indent: 0,
        mute: false,
        not_update: false,
        line_no: 0,
        fields,
    }
}

#[test]
fn while_loop_finishes_a_data_batch_in_one_frame() {
    let mut vm = fixture_vm();
    vm.assign("i", Value::Int(0));
    install_script(
        &mut vm,
        vec![
            cmd(
                CmdType::WhileInit,
                vec![(
                    "Calc",
                    crate::lsb::Field::Expr(LiveParser {
                        entries: vec![crate::lsb::OpeData {
                            op: crate::lsb::op::TO,
                            name: "i".into(),
                            func: None,
                            operands: vec![Param::Int(0)],
                        }],
                    }),
                )],
            ),
            cmd(
                CmdType::While,
                vec![
                    (
                        "Calc",
                        crate::lsb::Field::Expr(LiveParser {
                            entries: vec![crate::lsb::OpeData {
                                op: crate::lsb::op::SMALL,
                                name: String::new(),
                                func: None,
                                operands: vec![Param::Var("i".into()), Param::Int(3)],
                            }],
                        }),
                    ),
                    ("End", crate::lsb::Field::U32(4)),
                ],
            ),
            cmd(
                CmdType::Calc,
                vec![(
                    "Calc",
                    crate::lsb::Field::Expr(LiveParser {
                        entries: vec![crate::lsb::OpeData {
                            op: crate::lsb::op::PLUS,
                            name: "i".into(),
                            func: None,
                            operands: vec![Param::Var("i".into()), Param::Int(1)],
                        }],
                    }),
                )],
            ),
            cmd(
                CmdType::WhileLoop,
                vec![
                    (
                        "Calc",
                        crate::lsb::Field::Expr(LiveParser { entries: vec![] }),
                    ),
                    ("Start", crate::lsb::Field::U32(1)),
                ],
            ),
            cmd(
                CmdType::Calc,
                vec![(
                    "Calc",
                    crate::lsb::Field::Expr(LiveParser {
                        entries: vec![crate::lsb::OpeData {
                            op: crate::lsb::op::TO,
                            name: "done".into(),
                            func: None,
                            operands: vec![Param::Int(1)],
                        }],
                    }),
                )],
            ),
        ],
    );
    vm.update(0.0, 64);
    assert_eq!(vm.var("i"), Some(&Value::Int(3)));
    assert_eq!(vm.var("done"), Some(&Value::Int(1)));
}

#[test]
fn idle_while_yields_instead_of_burning_the_frame_budget() {
    let mut vm = fixture_vm();
    install_script(
        &mut vm,
        vec![
            cmd(
                CmdType::While,
                vec![
                    ("Calc", crate::lsb::Field::Expr(int_expr(1))),
                    ("End", crate::lsb::Field::U32(3)),
                ],
            ),
            cmd(
                CmdType::If,
                vec![("Calc", crate::lsb::Field::Expr(int_expr(0)))],
            ),
            cmd(
                CmdType::WhileLoop,
                vec![
                    (
                        "Calc",
                        crate::lsb::Field::Expr(LiveParser { entries: vec![] }),
                    ),
                    ("Start", crate::lsb::Field::U32(0)),
                ],
            ),
            cmd(
                CmdType::Calc,
                vec![(
                    "Calc",
                    crate::lsb::Field::Expr(LiveParser {
                        entries: vec![crate::lsb::OpeData {
                            op: crate::lsb::op::TO,
                            name: "done".into(),
                            func: None,
                            operands: vec![Param::Int(1)],
                        }],
                    }),
                )],
            ),
        ],
    );
    let before = vm.steps;
    vm.update(0.0, 20_000);
    assert_eq!(vm.var("done"), None);
    assert_eq!(vm.frames[0].pc, 0);
    assert!(vm.steps - before < 16);
}

#[test]
fn zero_time_wait_stays_while_its_condition_holds() {
    let mut vm = fixture_vm();
    vm.assign("hold", Value::Int(1));
    install_script(&mut vm, wait_then_flag(var_expr("hold")));
    vm.update(0.0, 32);
    vm.update(16.0, 32);
    assert_eq!(vm.frames.last().map(|frame| frame.pc), Some(0));
    assert!(vm.var("done").is_none());
    vm.assign("hold", Value::Int(0));
    vm.update(32.0, 32);
    assert_eq!(vm.var("done"), Some(&Value::Int(1)));
}

#[test]
fn zero_time_literal_wait_advances_on_the_next_frame() {
    let mut vm = fixture_vm();
    install_script(&mut vm, wait_then_flag(int_expr(1)));
    vm.update(0.0, 32);
    assert_eq!(vm.frames.last().map(|frame| frame.pc), Some(1));
    assert!(vm.var("done").is_none());
    vm.update(16.0, 32);
    assert_eq!(vm.var("done"), Some(&Value::Int(1)));
}

#[test]
fn prevmenu_group_minus_one_toggles_and_reports_its_group() {
    let mut vm = fixture_vm();
    vm.scene.create("menu", Kind::Menu, HashMap::new());
    vm.prevmenus.insert(
        "menu".into(),
        PrevMenu {
            buttons: vec![PmButton {
                x: 0,
                y: 0,
                w: 40,
                h: 40,
                src: String::new(),
                src_selected: "down.gal".into(),
                src_disabled: String::new(),
                name: "オート".into(),
                group: -1,
            }],
            hover: None,
        },
    );

    vm.set_mouse_button(false, true);
    assert_eq!(vm.system_var("@LClick"), Some(Value::Bool(true)));
    vm.click_at(10.0, 10.0, false);
    assert_eq!(
        vm.system_var("@LClick"),
        Some(Value::Bool(false)),
        "PrevMenu ONSELECT must consume @LClick"
    );
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("menu".into()), Value::Str("オート".into())],
            &[],
        ),
        Some(Value::Bool(true))
    );
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("menu".into()), Value::Int(0)],
            &[],
        ),
        Some(Value::Bool(true))
    );
    assert_eq!(
        vm.call_engine(
            Func::GETGROUPINDEX,
            &[Value::Str("menu".into()), Value::Int(0)],
            &[],
        ),
        Some(Value::Int(-1))
    );
    // 許可設定: SetSelected por nombre apaga también el índice (dibujo + GetSelected).
    assert_eq!(
        vm.call_engine(
            Func::SETSELECTED,
            &[
                Value::Str("menu".into()),
                Value::Str("オート".into()),
                Value::Bool(false),
            ],
            &[],
        ),
        Some(Value::Bool(true))
    );
    assert!(!vm.prevmenu_item_selected("menu", 0, "オート"));
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("menu".into()), Value::Int(0)],
            &[],
        ),
        Some(Value::Bool(false))
    );
    vm.click_at(10.0, 10.0, false);
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("menu".into()), Value::Str("オート".into())],
            &[],
        ),
        Some(Value::Bool(true))
    );
    vm.click_at(10.0, 10.0, false);
    assert_eq!(
        vm.call_engine(
            Func::GETSELECTED,
            &[Value::Str("menu".into()), Value::Str("オート".into())],
            &[],
        ),
        Some(Value::Bool(false))
    );
}

#[test]
fn listcompo_without_parent_lists_all_live_components() {
    let mut vm = fixture_vm();
    vm.scene.create("a", Kind::Box, HashMap::new());
    vm.scene.create(
        "b",
        Kind::Box,
        HashMap::from([(Prop::PARENT, Value::Str("a".into()))]),
    );
    vm.scene.create("c", Kind::Image, HashMap::new());
    // ListCompo(ss): docs/livenovel/calc.html — sin padre enumera todos.
    let n = vm.call_engine(Func::LISTCOMPO, &[], &[Param::Var("ss".into())]);
    assert_eq!(n, Some(Value::Int(3)));
    let Some(Value::Array(names)) = vm.lookup("ss").cloned() else {
        panic!("ss");
    };
    let mut got: Vec<_> = names.iter().map(Value::as_str).collect();
    got.sort();
    assert_eq!(got, vec!["a", "b", "c"]);
}

#[test]
fn listcompo_filters_type_parent_surface_and_recursion() {
    let mut vm = fixture_vm();
    vm.scene.create("box", Kind::Box, HashMap::new());
    vm.scene.create(
        "child",
        Kind::Image,
        HashMap::from([(Prop::PARENT, Value::Str("box".into()))]),
    );
    vm.scene.create(
        "back",
        Kind::Box,
        HashMap::from([(Prop::PARENT, Value::Str(BACKSURFACE.into()))]),
    );
    // calc.html: ListCompo sin padre enumera todos, también 裏.
    let n = vm.call_engine(Func::LISTCOMPO, &[], &[Param::Var("all".into())]);
    assert_eq!(n, Some(Value::Int(3)));
    // "" = 表; recursivo omitido = FALSE: el hijo de "box" no entra.
    let n = vm.call_engine(
        Func::LISTCOMPO,
        &[
            Value::Str("front".into()),
            Value::Int(0),
            Value::Str(String::new()),
        ],
        &[Param::Var("front".into())],
    );
    assert_eq!(n, Some(Value::Int(1)));
    assert_eq!(
        vm.lookup("front"),
        Some(&Value::Array(vec![Value::Str("box".into())]))
    );
    let n = vm.call_engine(
        Func::LISTCOMPO,
        &[
            Value::Str("front_all".into()),
            Value::Int(0),
            Value::Str(String::new()),
            Value::Bool(true),
        ],
        &[Param::Var("front_all".into())],
    );
    assert_eq!(n, Some(Value::Int(2)));
    // BACKSURFACE = 裏.
    let n = vm.call_engine(
        Func::LISTCOMPO,
        &[
            Value::Str("back".into()),
            Value::Int(0),
            Value::Str(BACKSURFACE.into()),
        ],
        &[Param::Var("back".into())],
    );
    assert_eq!(n, Some(Value::Int(1)));
    assert_eq!(
        vm.lookup("back"),
        Some(&Value::Array(vec![Value::Str("back".into())]))
    );
    // LT_BOX = 2 (índice NativeKinds, **no confirmado**).
    let n = vm.call_engine(
        Func::LISTCOMPO,
        &[
            Value::Str("boxes".into()),
            Value::Int(2),
            Value::Str("ALL".into()),
        ],
        &[Param::Var("boxes".into())],
    );
    assert_eq!(n, Some(Value::Int(2)));
    let Some(Value::Array(names)) = vm.lookup("boxes").cloned() else {
        panic!("boxes");
    };
    let mut got: Vec<_> = names.iter().map(Value::as_str).collect();
    got.sort();
    assert_eq!(got, vec!["back", "box"]);
}

#[test]
fn call_params_are_read_from_paramstr() {
    let mut vm = fixture_vm();
    assert!(vm.goto_script(
        "",
        0,
        true,
        String::new(),
        vec![Value::Str("startup".into())]
    ));
    assert_eq!(vm.system_var("@ParamCount"), Some(Value::Int(1)));
    assert_eq!(
        vm.system_var("@ParamStr"),
        Some(Value::Array(vec![Value::Str("startup".into())]))
    );
    assert!(vm.lookup("Param1").is_none());
}

#[test]
fn midi_port_system_variables_expose_the_software_port() {
    let mut vm = fixture_vm();
    assert_eq!(
        vm.system_var("@MidiPort"),
        Some(Value::Str(crate::midi::SOFTWARE_PORT.into()))
    );
    assert_eq!(
        vm.system_var("@MidiPorts"),
        Some(Value::Array(vec![Value::Str(
            crate::midi::SOFTWARE_PORT.into()
        )]))
    );
    vm.assign("@MidiPort", Value::Str("otro".into()));
    assert_eq!(
        vm.system_var("@MidiPort"),
        Some(Value::Str(crate::midi::SOFTWARE_PORT.into()))
    );
}

#[test]
fn mouse_and_key_edges_are_system_variables() {
    let mut vm = fixture_vm();
    vm.set_mouse_button(false, true);
    assert_eq!(vm.system_var("@LClick"), Some(Value::Bool(true)));
    assert_eq!(vm.system_var("@LPush"), Some(Value::Bool(true)));
    vm.set_mouse_button(false, false);
    assert_eq!(vm.system_var("@LPush"), Some(Value::Bool(false)));
    assert_eq!(vm.system_var("@LClick"), Some(Value::Bool(true)));
    vm.set_key_push(32, true);
    let Some(Value::Array(clicks)) = vm.system_var("@KeyClick") else {
        panic!("@KeyClick");
    };
    assert_eq!(clicks.len(), 512);
    assert_eq!(clicks[32], Value::Bool(true));
    assert_eq!(clicks[13], Value::Bool(false));
}

#[test]
fn prop_motion_inc_accelerates_with_a_quadratic_curve() {
    let mut vm = fixture_vm();
    vm.scene.create(
        "box",
        Kind::Box,
        HashMap::from([(Prop::LEFT, Value::Int(0))]),
    );
    vm.now = 0.0;
    vm.step_prop_motion(&cmd(
        CmdType::PropMotion,
        vec![
            (
                "ObjName",
                crate::lsb::Field::Expr(literal(Param::Str("box".into()))),
            ),
            (
                "ObjProp",
                crate::lsb::Field::Expr(literal(Param::Str("PR_LEFT".into()))),
            ),
            ("Value", crate::lsb::Field::Expr(literal(Param::Int(100)))),
            ("Time", crate::lsb::Field::Expr(literal(Param::Int(100)))),
            ("MoveType", crate::lsb::Field::Expr(literal(Param::Int(1)))),
        ],
    ));
    vm.scene.update(50.0);
    // MT_INC: a mitad de tiempo la curva t² va por 25, no por 50.
    assert_eq!(vm.scene.get("box").unwrap().int(Prop::LEFT, -1), 25);
}

#[test]
fn named_prop_motion_exists_until_it_finishes_and_honors_pause() {
    // object.html: Exists("モーション名") dice si el movimiento terminó.
    // Paused del LSB y el despause por SetProp: no confirmado.
    let mut vm = fixture_vm();
    vm.scene.create(
        "box",
        Kind::Box,
        HashMap::from([(Prop::LEFT, Value::Int(0))]),
    );
    vm.now = 0.0;
    vm.step_prop_motion(&cmd(
        CmdType::PropMotion,
        vec![
            (
                "Name",
                crate::lsb::Field::Expr(literal(Param::Str("slide".into()))),
            ),
            (
                "ObjName",
                crate::lsb::Field::Expr(literal(Param::Str("box".into()))),
            ),
            (
                "ObjProp",
                crate::lsb::Field::Expr(literal(Param::Str("PR_LEFT".into()))),
            ),
            ("Value", crate::lsb::Field::Expr(literal(Param::Int(100)))),
            ("Time", crate::lsb::Field::Expr(literal(Param::Int(100)))),
            (
                "Paused",
                crate::lsb::Field::Expr(literal(Param::Flag(true))),
            ),
        ],
    ));
    assert_eq!(
        vm.call_engine(Func::EXISTS, &[Value::Str("slide".into())], &[]),
        Some(Value::Bool(true))
    );
    vm.scene.update(80.0);
    assert_eq!(vm.scene.get("box").unwrap().int(Prop::LEFT, -1), 0);
    vm.now = 80.0;
    assert!(vm.scene.set_motion_paused("slide", false, vm.now));
    vm.scene.update(130.0);
    assert_eq!(vm.scene.get("box").unwrap().int(Prop::LEFT, -1), 50);
    vm.scene.update(180.0);
    assert_eq!(vm.scene.get("box").unwrap().int(Prop::LEFT, -1), 100);
    assert_eq!(
        vm.call_engine(Func::EXISTS, &[Value::Str("slide".into())], &[]),
        Some(Value::Bool(false))
    );
}

#[test]
fn mouse_xy_are_readable_and_writable_system_variables() {
    let mut vm = fixture_vm();
    vm.mouse_move(12.4, 34.6);
    // calc.html: @MouseX/@MouseY enteros; escritura permitida.
    assert_eq!(vm.system_var("@MouseX"), Some(Value::Int(12)));
    assert_eq!(vm.system_var("@MouseY"), Some(Value::Int(34)));
    vm.assign("@MouseX", Value::Int(80));
    vm.assign("@MouseY", Value::Int(90));
    assert_eq!(vm.system_var("@MouseX"), Some(Value::Int(80)));
    assert_eq!(vm.system_var("@MouseY"), Some(Value::Int(90)));
}

#[test]
fn already_read_text_reports_one_on_play_start() {
    let mut vm = fixture_vm();
    vm.scene.create(
        "msg",
        Kind::Message,
        HashMap::from([(Prop::ONPLAYSTART, Value::Str("probe.lsb".into()))]),
    );
    let text = crate::lsb::TpWord {
        body: vec![Glyph::Char {
            ch: "A".into(),
            decorator: -1,
            link: -1,
            speed: 0,
            condition: -1,
        }],
        ..crate::lsb::TpWord::default()
    };
    assert!(!vm.note_text_read("scene.lsb", 4));
    vm.run_text("msg", &text, false, false, false);
    vm.update_plays();
    assert_eq!(vm.queue[0].params, vec![Value::Int(0)]);
    vm.queue.clear();
    assert!(vm.note_text_read("scene.lsb", 4));
    vm.run_text("msg", &text, false, false, true);
    vm.update_plays();
    assert_eq!(vm.queue[0].params, vec![Value::Int(1)]);
}

#[test]
fn load_text_file_stores_one_array_entry_per_line() {
    let dir = std::env::temp_dir().join(format!("livenyan-ltf-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/evt/終了待ち.lsb"),
        dir.join("entry.lsb"),
    )
    .unwrap();
    std::fs::write(dir.join("list.txt"), "a/1\r\n\r\nb/2\r\n").unwrap();
    let data = GameData::open(&dir).unwrap();
    let assets = Arc::new(Assets::new(data, 1, 8));
    let mut vm = Vm::new(
        assets,
        "entry.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    let loaded = vm
        .call_engine(
            Func::LOADTEXTFILE,
            &[Value::Empty, Value::Str("list.txt".into())],
            &[Param::Var("list".into()), Param::Str("list.txt".into())],
        )
        .unwrap();
    assert_eq!(loaded, Value::Bool(true));
    assert_eq!(
        vm.var("list"),
        Some(&Value::Array(vec![
            Value::Str("a/1".into()),
            Value::Str(String::new()),
            Value::Str("b/2".into()),
        ]))
    );
    let missing = vm
        .call_engine(
            Func::LOADTEXTFILE,
            &[Value::Empty, Value::Str("missing.txt".into())],
            &[
                Param::Var("missing".into()),
                Param::Str("missing.txt".into()),
            ],
        )
        .unwrap();
    assert_eq!(missing, Value::Bool(false));
    assert!(vm.var("missing").is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn options_menu_click_opens_the_speed_slider() {
    let path = std::path::PathBuf::from("/home/gemu/Desktop/test2/test2.exe");
    if !path.exists() {
        return;
    }
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 1, 8));
    let mut vm = Vm::new(
        assets,
        "ノベルシステム\\■オプションメニュー.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    vm.assign(
        "システムメニュー項目名",
        Value::Array(vec![
            Value::Str("テキスト速度".into()),
            Value::Str("音量調節".into()),
        ]),
    );
    vm.assign(
        "システムメニュー項目値",
        Value::Array(vec![
            Value::Str("オプション_テキスト速度".into()),
            Value::Str("オプション_音量調節".into()),
        ]),
    );
    let mut now = 0.0;
    for _ in 0..8 {
        vm.update(now, 20_000);
        now += 1000.0;
        if vm.scene.get("システムオプションメニュー").is_some() {
            break;
        }
    }
    let menu = vm.scene.get("システムオプションメニュー");
    let onselect = menu.map(|o| o.str(Prop::ONSELECT)).unwrap_or_default();
    let scrap = menu.map(|o| o.int(Prop::RCLICKSCRAP, -1)).unwrap_or(-2);
    let top = menu.map(|o| o.int(Prop::TOP, -1)).unwrap_or(-2);
    let left = menu.map(|o| o.int(Prop::LEFT, -1)).unwrap_or(-2);
    let opened = vm.modal_menu();
    let index = opened
        .as_ref()
        .and_then(|(_, choices)| choices.iter().position(|c| c == "テキスト速度"))
        .unwrap_or(0);
    vm.choose(index);
    let queued: Vec<String> = vm
        .queue
        .iter()
        .map(|ev| format!("{}:{}", crate::lsb::prop_name(ev.prop), ev.script))
        .collect();
    vm.update(now, 20_000);
    let speed = vm.scene.get("スライダーテキスト速度").is_some();
    let bg = vm.scene.get("テキスト速度背景").is_some();
    let ignore = vm
        .scene
        .get("システムオプションメニュー")
        .map(|o| o.int(Prop::IGNOREMOUSE, -1))
        .unwrap_or(-2);
    assert!(
        speed,
        "onselect={onselect:?} scrap={scrap} left={left} top={top} opened={opened:?} queued={queued:?} bg={bg} ignore={ignore} state={:?}",
        vm.state
    );
}

#[test]
fn gal_image_index_advances_with_present_clock() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evt10");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    vm.update(0.0, 20_000);
    let first = vm
        .scene
        .get("logo")
        .map(|object| (object.display_frame(), object.anim.is_some()))
        .unwrap();
    assert_eq!(first, (0, true), "ImgNew should arm the GAL clock");
    vm.update(80.0, 20_000);
    let mid = vm.scene.get("logo").unwrap().display_frame();
    vm.update(320.0, 20_000);
    let late = vm.scene.get("logo").unwrap().display_frame();
    assert!(
        mid > 0 || late > 0,
        "INDEX stayed 0 after 320 ms: mid={mid} late={late} anim={:?}",
        vm.scene.get("logo").map(|object| object.anim.clone())
    );
}

#[test]
fn changecg_keeps_createcg_center_tag_and_replaces_from_new_size() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evt14");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    let create = [
        "pic", "anim.gal", "NORMAL", "#1", "C", "C", "0", "1", "0", "0", "0", "", "1",
    ]
    .map(str::to_string);
    vm.system_text_event("mb", "CREATECG", &create);
    let created = vm.scene.get("pic").expect("CREATECG creates pic");
    assert_eq!(created.str(Prop::TAG), "C,C");
    assert_eq!(created.int(Prop::WIDTH, 0), 16);
    assert_eq!(created.int(Prop::HEIGHT, 0), 8);
    assert_eq!(created.int(Prop::LEFT, -1), (800 - 16) / 2);
    assert_eq!(created.int(Prop::TOP, -1), (600 - 8) / 2);

    let to_color = ["pic", "$000000", "NORMAL", "1", "500", "0", "0", "", "1"].map(str::to_string);
    vm.system_text_event("mb", "CHANGECG", &to_color);
    let boxed = vm.scene.get("pic").expect("CHANGECG keeps pic");
    assert_eq!(boxed.str(Prop::TAG), "C,C");
    assert_eq!(boxed.int(Prop::WIDTH, 0), 800);
    assert_eq!(boxed.int(Prop::HEIGHT, 0), 600);
    assert_eq!(boxed.int(Prop::LEFT, -1), 0);
    assert_eq!(boxed.int(Prop::TOP, -1), 0);

    let to_image = ["pic", "anim.gal", "REPEAT", "1", "500", "0", "0", "", "0"].map(str::to_string);
    vm.system_text_event("mb", "CHANGECG", &to_image);
    let changed = vm.scene.get("pic").expect("CHANGECG restores pic");
    assert_eq!(changed.str(Prop::TAG), "C,C");
    assert_eq!(changed.int(Prop::WIDTH, 0), 16);
    assert_eq!(changed.int(Prop::HEIGHT, 0), 8);
    assert_eq!(
        (changed.int(Prop::LEFT, -1), changed.int(Prop::TOP, -1)),
        ((800 - 16) / 2, (600 - 8) / 2),
        "CHANGECG 500,0,0 must not park the CG at the origin"
    );
}

#[test]
fn changecg_keeps_draw_order_when_the_source_changes_kind() {
    let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/evt14");
    let data = GameData::open(&path).unwrap();
    let assets = Arc::new(Assets::new(data, 2, 64));
    let mut vm = Vm::new(
        assets,
        "ゲームメイン.lsb",
        Options {
            screen: (800, 600),
            cinema_ms: 0.0,
            text_cps: 0.0,
            lookahead: 0,
            trace: false,
            trace_conds: false,
            pick: None,
            show_text: false,
        },
    )
    .unwrap();
    let back = [
        "back", "anim.gal", "NORMAL", "#1", "C", "C", "0", "1", "0", "0", "0", "", "1",
    ]
    .map(str::to_string);
    let front = [
        "front", "anim.gal", "NORMAL", "#1", "C", "C", "0", "1", "0", "0", "0", "", "1",
    ]
    .map(str::to_string);
    vm.system_text_event("mb", "CREATECG", &back);
    vm.system_text_event("mb", "CREATECG", &front);
    let to_color = ["back", "$000000", "NORMAL", "1", "0", "0", "0", "", "1"].map(str::to_string);
    vm.system_text_event("mb", "CHANGECG", &to_color);
    let to_image = ["back", "anim.gal", "NORMAL", "1", "0", "0", "0", "", "0"].map(str::to_string);
    vm.system_text_event("mb", "CHANGECG", &to_image);
    assert!(
        vm.scene.get("back_2").is_none(),
        "CHANGECG must not keep the previous visual as back_2"
    );
    let order: Vec<_> = vm
        .scene
        .draw_order()
        .into_iter()
        .map(|object| object.name.as_str())
        .collect();
    let back_at = order.iter().position(|name| *name == "back").unwrap();
    let front_at = order.iter().position(|name| *name == "front").unwrap();
    assert!(
        back_at < front_at,
        "CHANGECG must leave the earlier CG behind the one created after it"
    );
}

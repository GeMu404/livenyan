//! Manejo de partidas guardadas compatibles con el formato original de LiveMaker (`save.dat`).
//!
//! LiveMaker almacena tanto las opciones globales (`STATUSSAVEDATA`) como los slots
//! de juego (`GAMESAVEDATA0` .. `GAMESAVEDATA29`) dentro de un único archivo VF (`save.dat`).

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::archive::{decompress, parse_directory, write_vf_archive};
use crate::lsb::expr::Value;
use crate::scene::{Kind, cmd_from_kind};
use crate::util::{cp932, to_cp932};

const SAVE_MAGIC: &[u8] = b"NySave103\x00";
const SAVE_MAGIC_104: &[u8] = b"NySave104\x00";
const SAVE_MAGIC_105: &[u8] = b"NySave105\x00";

/// Entrada deserializada de un slot de guardado.
#[derive(Debug, Clone)]
pub struct SaveSlot {
    pub caption: String,
    pub page: String,
    pub label: u32,
    pub globals: HashMap<String, Value>,
    pub snapshot: Option<GameSnapshot>,
}

/// Estado de partida: escena, cabinets, pila y globals con arrays.
/// `file.html`: ゲームセーブ guarda 現在の状態.
#[derive(Debug, Clone, Default)]
pub struct GameSnapshot {
    pub globals: HashMap<String, Value>,
    pub global_scopes: HashMap<String, u32>,
    pub objects: Vec<SavedObject>,
    pub cabinets: HashMap<String, Vec<SavedObject>>,
    pub frames: Vec<SavedFrame>,
    /// Grupos `PushVar`. Ausente en snapshots anteriores: queda vacío.
    pub var_stack: Vec<Vec<(String, Value)>>,
}

#[derive(Debug, Clone)]
pub struct SavedObject {
    pub name: String,
    pub kind: u8,
    pub kind_other: u8,
    /// Comando LSB (`CmdType`). Ausente en `NySave104`: se infiere del `Kind`.
    pub cmd: u8,
    pub seq: u64,
    pub props: HashMap<u8, Value>,
    pub text: Vec<SavedText>,
    pub shown: usize,
    pub frame: usize,
    pub archived: bool,
    pub born: u64,
}

#[derive(Debug, Clone)]
pub enum SavedText {
    Char(String),
    Newline,
    Image { source: String, align: u8 },
}

#[derive(Debug, Clone)]
pub struct SavedFrame {
    pub script: String,
    pub pc: u32,
    pub locals: HashMap<String, Value>,
    pub result_var: String,
    pub params: Vec<Value>,
}

/// Ruta canónica a `save.dat` (busca en el directorio del juego o en data_dir).
pub fn save_file_path(game_dir: &Path) -> PathBuf {
    game_dir.join("save.dat")
}

/// Lee todas las entradas de `save.dat` si existe.
///
/// Carga y listado: si falta la cabecera `vf` o una entrada no se puede
/// descomprimir, se omite. La escritura usa la lectura estricta.
pub fn read_all_save_entries(path: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    read_save_entries(path, false)
}

/// Igual que [`read_all_save_entries`], pero un `save.dat` existente sin
/// cabecera `vf`, o una entrada ilegible, es error. Así un guardado no
/// reescribe el archivo solo con lo nuevo y tira el resto.
fn read_all_save_entries_strict(path: &Path) -> io::Result<Vec<(String, Vec<u8>)>> {
    read_save_entries(path, true)
}

fn read_save_entries(path: &Path, strict: bool) -> io::Result<Vec<(String, Vec<u8>)>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let data = fs::read(path)?;
    if data.len() < 2 || &data[..2] != b"vf" {
        if strict {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} exists but is not a VF archive", path.display()),
            ));
        }
        return Ok(Vec::new());
    }
    let (_, entries) = parse_directory(&data)?;
    let mut result = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(end) = entry.offset.checked_add(entry.size) else {
            if strict {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("save entry {} has an overflowing range", entry.name),
                ));
            }
            log::warn!("save: skip entry {} (overflowing range)", entry.name);
            continue;
        };
        let start = entry.offset as usize;
        let end = end as usize;
        if end > data.len() || start > end {
            if strict {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("save entry {} is truncated", entry.name),
                ));
            }
            log::warn!("save: skip truncated entry {}", entry.name);
            continue;
        }
        match decompress(&entry, data[start..end].to_vec()) {
            Ok(decomp) => result.push((entry.name, decomp)),
            Err(e) if strict => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("save entry {} failed to decompress: {e}", entry.name),
                ));
            }
            Err(e) => log::warn!("save: skip entry {}: {e}", entry.name),
        }
    }
    Ok(result)
}

/// Serializa las variables en formato binario compatible con LiveMaker Status103.
pub fn encode_status_variables(vars: &HashMap<String, Value>) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"Status103");
    out.extend_from_slice(&(vars.len() as u32).to_le_bytes());

    for (name, val) in vars {
        let name_bytes = to_cp932(name);
        match val {
            Value::Bool(b) => {
                out.push(3u8); // Type 3 = Bool
                out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&name_bytes);
                out.extend_from_slice(&0u32.to_le_bytes()); // scope
                out.extend_from_slice(&1u32.to_le_bytes()); // arr_len
                out.push(if *b { 1u8 } else { 0u8 });
                // Extra padding flags
                out.extend_from_slice(&[1, 0, 0xff, 0xff, 0xff, 0xff, 0]);
            }
            Value::Int(i) => {
                out.push(1u8); // Type 1 = Int
                out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&name_bytes);
                out.extend_from_slice(&0u32.to_le_bytes()); // scope
                out.extend_from_slice(&1u32.to_le_bytes()); // arr_len
                out.extend_from_slice(&(*i as i32).to_le_bytes());
                out.extend_from_slice(&[1, 0, 0xff, 0xff, 0xff, 0xff, 0]);
            }
            Value::Float(f) => {
                out.push(2u8); // Type 2 = Float
                out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&name_bytes);
                out.extend_from_slice(&0u32.to_le_bytes()); // scope
                out.extend_from_slice(&1u32.to_le_bytes()); // arr_len
                out.extend_from_slice(&f.to_le_bytes());
                out.extend_from_slice(&[1, 0, 0xff, 0xff, 0xff, 0xff, 0]);
            }
            Value::Str(s) => {
                out.push(4u8); // Type 4 = Str
                out.extend_from_slice(&(name_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&name_bytes);
                out.extend_from_slice(&0u32.to_le_bytes()); // scope
                out.extend_from_slice(&1u32.to_le_bytes()); // arr_len
                let s_bytes = to_cp932(s);
                out.extend_from_slice(&(s_bytes.len() as u32).to_le_bytes());
                out.extend_from_slice(&s_bytes);
                out.extend_from_slice(&[1, 0, 0xff, 0xff, 0xff, 0xff, 0]);
            }
            _ => {}
        }
    }
    out
}

/// Decodifica variables en formato binario Status103.
pub fn decode_status_variables(data: &[u8]) -> io::Result<HashMap<String, Value>> {
    let mut vars = HashMap::new();
    if data.len() < 13 || !data.starts_with(b"Status103") {
        return Ok(vars);
    }
    let mut pos = 9;
    let count = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
    pos += 4;

    for _ in 0..count {
        if pos >= data.len() {
            break;
        }
        let vtype = data[pos];
        pos += 1;
        if pos + 4 > data.len() {
            break;
        }
        let namelen = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if pos + namelen > data.len() {
            break;
        }
        let name = cp932(&data[pos..pos + namelen]);
        pos += namelen;

        // Skip scope y arr_len (8 bytes)
        pos += 8;
        if pos > data.len() {
            break;
        }

        let val = match vtype {
            3 => {
                if pos >= data.len() {
                    break;
                }
                let b = data[pos] != 0;
                pos += 1;
                Value::Bool(b)
            }
            1 => {
                if pos + 4 > data.len() {
                    break;
                }
                let i = i32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
                pos += 4;
                Value::Int(i as i64)
            }
            2 => {
                if pos + 8 > data.len() {
                    break;
                }
                let f = f64::from_le_bytes(data[pos..pos + 8].try_into().unwrap());
                pos += 8;
                Value::Float(f)
            }
            4 => {
                // Str (u32 len + bytes)
                if pos + 4 > data.len() {
                    break;
                }
                let slen = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
                pos += 4;
                if pos + slen > data.len() {
                    break;
                }
                let s = cp932(&data[pos..pos + slen]);
                pos += slen;
                Value::Str(s)
            }
            _ => Value::Empty,
        };

        vars.insert(name, val);
        // Saltamos los 7 bytes de extra flags
        pos += 7;
    }

    Ok(vars)
}

/// Codifica el contenido completo de una entrada `GAMESAVEDATA<slot>`.
pub fn encode_game_save_slot(slot: &SaveSlot) -> Vec<u8> {
    let mut out = Vec::new();
    if slot.snapshot.is_some() {
        out.extend_from_slice(SAVE_MAGIC_105);
    } else {
        out.extend_from_slice(SAVE_MAGIC);
    }

    // Caption en UTF-8 para soportar tildes, japonés y caracteres de cualquier idioma
    let cap_bytes = slot.caption.as_bytes();
    out.extend_from_slice(&(cap_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(cap_bytes);

    let page_bytes = slot.page.as_bytes();
    out.extend_from_slice(&(page_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(page_bytes);

    out.extend_from_slice(&slot.label.to_le_bytes());

    let vars_bytes = encode_status_variables(&slot.globals);
    out.extend_from_slice(&(vars_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(&vars_bytes);

    if let Some(snapshot) = &slot.snapshot {
        let snap = encode_snapshot(snapshot);
        out.extend_from_slice(&(snap.len() as u32).to_le_bytes());
        out.extend_from_slice(&snap);
    }

    out
}

/// Decodifica una entrada `GAMESAVEDATA<slot>`.
pub fn decode_game_save_slot(data: &[u8]) -> io::Result<SaveSlot> {
    let magic_105 = data.starts_with(SAVE_MAGIC_105);
    let magic_104 = data.starts_with(SAVE_MAGIC_104);
    if data.starts_with(SAVE_MAGIC) || magic_104 || magic_105 {
        let mut pos = if magic_105 {
            SAVE_MAGIC_105.len()
        } else if magic_104 {
            SAVE_MAGIC_104.len()
        } else {
            SAVE_MAGIC.len()
        };
        let caption = get_str(data, &mut pos)?;
        let page = get_str(data, &mut pos)?;
        let label = get_u32(data, &mut pos)?;
        let vars = get_bytes(data, &mut pos)?;
        let mut globals = decode_status_variables(vars)?;
        let snapshot = if magic_104 || magic_105 {
            let snap = get_bytes(data, &mut pos).map_err(|e| {
                log::warn!("GameLoad: snapshot length missing ({e})");
                e
            })?;
            match decode_snapshot(snap, magic_105) {
                Ok(snapshot) => Some(snapshot),
                Err(e) => {
                    log::warn!("GameLoad: damaged snapshot discarded ({e})");
                    return Err(e);
                }
            }
        } else {
            None
        };
        if let Some(snap) = &snapshot {
            globals = snap.globals.clone();
        }

        Ok(SaveSlot {
            caption,
            page,
            label,
            globals,
            snapshot,
        })
    } else {
        // Compatibilidad con save original de LiveMaker si empieza con Status103 o estructura clásica
        let globals = decode_status_variables(data)?;
        Ok(SaveSlot {
            caption: String::new(),
            page: String::new(),
            label: 0,
            globals,
            snapshot: None,
        })
    }
}

/// Consulta el caption de un slot de guardado sin necesidad de deserializar todo el estado.
pub fn read_save_caption(game_dir: &Path, slot: i64) -> String {
    if slot < 0 {
        return String::new();
    }
    let save_path = save_file_path(game_dir);
    let Ok(entries) = read_all_save_entries(&save_path) else {
        return String::new();
    };

    let target_name = format!("GAMESAVEDATA{slot}");
    for (name, data) in entries {
        if name.eq_ignore_ascii_case(&target_name)
            && let Ok(slot_data) = decode_game_save_slot(&data)
        {
            return slot_data.caption;
        }
    }
    String::new()
}

/// Guarda una partida en el archivo `save.dat` bajo `GAMESAVEDATA{slot}`.
pub fn save_game(
    game_dir: &Path,
    slot: i64,
    page: &str,
    label: u32,
    caption: &str,
    globals: &HashMap<String, Value>,
    snapshot: Option<GameSnapshot>,
) -> io::Result<()> {
    let save_path = save_file_path(game_dir);
    let mut all_entries = read_all_save_entries_strict(&save_path)?;

    let slot_entry = SaveSlot {
        caption: caption.to_string(),
        page: page.to_string(),
        label,
        globals: globals.clone(),
        snapshot,
    };
    let encoded = encode_game_save_slot(&slot_entry);

    let target_name = format!("GAMESAVEDATA{slot}");
    let mut replaced = false;
    for (name, content) in &mut all_entries {
        if name.eq_ignore_ascii_case(&target_name) {
            *content = encoded.clone();
            replaced = true;
            break;
        }
    }
    if !replaced {
        all_entries.push((target_name, encoded));
    }

    // Asegurarse de que STATUSSAVEDATA también se mantenga o cree
    let has_status = all_entries.iter().any(|(n, _)| n == "STATUSSAVEDATA");
    if !has_status {
        let status_bytes = encode_status_variables(globals);
        all_entries.insert(0, ("STATUSSAVEDATA".to_string(), status_bytes));
    }

    let refs: Vec<(&str, &[u8])> = all_entries
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_slice()))
        .collect();

    let vf_bytes = write_vf_archive(&refs)?;

    // Escritura atómica vía archivo temporal
    let tmp_path = game_dir.join("save.dat.$$$");
    fs::write(&tmp_path, &vf_bytes)?;
    fs::rename(&tmp_path, &save_path)?;

    log::info!("Guardada partida en slot {slot} en {}", save_path.display());
    Ok(())
}

/// Lee un blob con nombre propio dentro de `save.dat` (rutas `save:…` de calc.html).
pub fn read_save_blob(game_dir: &Path, name: &str) -> Option<Vec<u8>> {
    let save_path = save_file_path(game_dir);
    let Ok(entries) = read_all_save_entries(&save_path) else {
        return None;
    };
    entries
        .into_iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name))
        .map(|(_, data)| data)
}

/// Escribe/sobrescribe un blob con nombre propio en `save.dat` (`save:…`).
pub fn write_save_blob(game_dir: &Path, name: &str, data: &[u8]) -> io::Result<()> {
    let save_path = save_file_path(game_dir);
    let mut all_entries = read_all_save_entries_strict(&save_path)?;
    let mut replaced = false;
    for (entry_name, content) in &mut all_entries {
        if entry_name.eq_ignore_ascii_case(name) {
            *content = data.to_vec();
            replaced = true;
            break;
        }
    }
    if !replaced {
        all_entries.push((name.to_string(), data.to_vec()));
    }
    let refs: Vec<(&str, &[u8])> = all_entries
        .iter()
        .map(|(n, c)| (n.as_str(), c.as_slice()))
        .collect();
    let vf_bytes = write_vf_archive(&refs)?;
    let tmp_path = game_dir.join("save.dat.$$$");
    fs::write(&tmp_path, &vf_bytes)?;
    fs::rename(&tmp_path, &save_path)?;
    Ok(())
}

fn put_u32(out: &mut Vec<u8>, n: u32) {
    out.extend_from_slice(&n.to_le_bytes());
}

fn put_bytes(out: &mut Vec<u8>, bytes: &[u8]) {
    put_u32(out, bytes.len() as u32);
    out.extend_from_slice(bytes);
}

fn put_str(out: &mut Vec<u8>, s: &str) {
    put_bytes(out, s.as_bytes());
}

fn truncated() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "snapshot truncated")
}

fn need(data: &[u8], pos: usize, n: usize) -> io::Result<usize> {
    pos.checked_add(n)
        .filter(|&end| end <= data.len())
        .ok_or_else(truncated)
}

fn count_fits(n: usize, data: &[u8], pos: usize) -> io::Result<usize> {
    if n > data.len().saturating_sub(pos) {
        return Err(truncated());
    }
    Ok(n)
}

fn get_u32(data: &[u8], pos: &mut usize) -> io::Result<u32> {
    let end = need(data, *pos, 4)?;
    let n = u32::from_le_bytes(data[*pos..end].try_into().unwrap());
    *pos = end;
    Ok(n)
}

fn get_bytes<'a>(data: &'a [u8], pos: &mut usize) -> io::Result<&'a [u8]> {
    let n = get_u32(data, pos)? as usize;
    let end = need(data, *pos, n)?;
    let bytes = &data[*pos..end];
    *pos = end;
    Ok(bytes)
}

fn get_str(data: &[u8], pos: &mut usize) -> io::Result<String> {
    Ok(String::from_utf8_lossy(get_bytes(data, pos)?).into_owned())
}

fn encode_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Empty => out.push(0),
        Value::Int(i) => {
            out.push(1);
            out.extend_from_slice(&i.to_le_bytes());
        }
        Value::Float(f) => {
            out.push(2);
            out.extend_from_slice(&f.to_le_bytes());
        }
        Value::Bool(b) => {
            out.push(3);
            out.push(u8::from(*b));
        }
        Value::Str(s) => {
            out.push(4);
            put_str(out, s);
        }
        Value::Array(items) => {
            out.push(5);
            put_u32(out, items.len() as u32);
            for item in items {
                encode_value(out, item);
            }
        }
    }
}

/// Tope de anidado al leer un valor. Un save hostil no debe desbordar la pila.
const MAX_VALUE_DEPTH: u8 = 64;

fn decode_value(data: &[u8], pos: &mut usize) -> io::Result<Value> {
    decode_value_at(data, pos, 0)
}

fn decode_value_at(data: &[u8], pos: &mut usize, depth: u8) -> io::Result<Value> {
    if *pos >= data.len() {
        return Err(truncated());
    }
    let tag = data[*pos];
    *pos += 1;
    Ok(match tag {
        0 => Value::Empty,
        1 => {
            let end = need(data, *pos, 8)?;
            let v = i64::from_le_bytes(data[*pos..end].try_into().unwrap());
            *pos = end;
            Value::Int(v)
        }
        2 => {
            let end = need(data, *pos, 8)?;
            let v = f64::from_le_bytes(data[*pos..end].try_into().unwrap());
            *pos = end;
            Value::Float(v)
        }
        3 => {
            if *pos >= data.len() {
                return Err(truncated());
            }
            let v = data[*pos] != 0;
            *pos += 1;
            Value::Bool(v)
        }
        4 => Value::Str(get_str(data, pos)?),
        5 => {
            if depth >= MAX_VALUE_DEPTH {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "snapshot value depth",
                ));
            }
            let n = count_fits(get_u32(data, pos)? as usize, data, *pos)?;
            let mut items = Vec::new();
            for _ in 0..n {
                items.push(decode_value_at(data, pos, depth + 1)?);
            }
            Value::Array(items)
        }
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot value tag",
            ));
        }
    })
}

fn encode_map_values(out: &mut Vec<u8>, map: &HashMap<String, Value>) {
    put_u32(out, map.len() as u32);
    for (k, v) in map {
        put_str(out, k);
        encode_value(out, v);
    }
}

fn decode_map_values(data: &[u8], pos: &mut usize) -> io::Result<HashMap<String, Value>> {
    let n = count_fits(get_u32(data, pos)? as usize, data, *pos)?;
    let mut map = HashMap::new();
    for _ in 0..n {
        let k = get_str(data, pos)?;
        map.insert(k, decode_value(data, pos)?);
    }
    Ok(map)
}

fn encode_object(out: &mut Vec<u8>, object: &SavedObject) {
    put_str(out, &object.name);
    out.push(object.kind);
    out.push(object.kind_other);
    out.push(object.cmd);
    out.extend_from_slice(&object.seq.to_le_bytes());
    put_u32(out, object.props.len() as u32);
    for (id, value) in &object.props {
        out.push(*id);
        encode_value(out, value);
    }
    put_u32(out, object.text.len() as u32);
    for item in &object.text {
        match item {
            SavedText::Char(s) => {
                out.push(0);
                put_str(out, s);
            }
            SavedText::Newline => out.push(1),
            SavedText::Image { source, align } => {
                out.push(2);
                put_str(out, source);
                out.push(*align);
            }
        }
    }
    put_u32(out, object.shown as u32);
    put_u32(out, object.frame as u32);
    out.push(u8::from(object.archived));
    out.extend_from_slice(&object.born.to_le_bytes());
}

fn kind_from_saved(kind: u8, other: u8) -> Kind {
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
        _ if other == crate::lsb::CmdType::MemoNew as u8 => Kind::Memo,
        _ if other == crate::lsb::CmdType::ParticleNew as u8 => Kind::Particle,
        _ if other == crate::lsb::CmdType::FireNew as u8 => Kind::Fire,
        _ if other == crate::lsb::CmdType::WaveNew as u8 => Kind::Wave,
        _ => Kind::Other(other),
    }
}

fn decode_object(data: &[u8], pos: &mut usize, with_cmd: bool) -> io::Result<SavedObject> {
    let name = get_str(data, pos)?;
    let header = if with_cmd { 3 } else { 2 };
    if *pos + header > data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot truncated",
        ));
    }
    let kind = data[*pos];
    let kind_other = data[*pos + 1];
    let cmd = if with_cmd {
        data[*pos + 2]
    } else {
        cmd_from_kind(kind_from_saved(kind, kind_other))
    };
    *pos += header;
    if *pos + 8 > data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot truncated",
        ));
    }
    let seq = u64::from_le_bytes(data[*pos..*pos + 8].try_into().unwrap());
    *pos += 8;
    let prop_n = count_fits(get_u32(data, pos)? as usize, data, *pos)?;
    let mut props = HashMap::new();
    for _ in 0..prop_n {
        if *pos >= data.len() {
            return Err(truncated());
        }
        let id = data[*pos];
        *pos += 1;
        props.insert(id, decode_value(data, pos)?);
    }
    let text_n = count_fits(get_u32(data, pos)? as usize, data, *pos)?;
    let mut text = Vec::new();
    for _ in 0..text_n {
        if *pos >= data.len() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "snapshot truncated",
            ));
        }
        let tag = data[*pos];
        *pos += 1;
        text.push(match tag {
            0 => SavedText::Char(get_str(data, pos)?),
            1 => SavedText::Newline,
            2 => {
                let source = get_str(data, pos)?;
                if *pos >= data.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "snapshot truncated",
                    ));
                }
                let align = data[*pos];
                *pos += 1;
                SavedText::Image { source, align }
            }
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "snapshot text tag",
                ));
            }
        });
    }
    let shown = get_u32(data, pos)? as usize;
    let frame = get_u32(data, pos)? as usize;
    if *pos + 9 > data.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "snapshot truncated",
        ));
    }
    let archived = data[*pos] != 0;
    *pos += 1;
    let born = u64::from_le_bytes(data[*pos..*pos + 8].try_into().unwrap());
    *pos += 8;
    Ok(SavedObject {
        name,
        kind,
        kind_other,
        cmd,
        seq,
        props,
        text,
        shown,
        frame,
        archived,
        born,
    })
}

fn encode_snapshot(snapshot: &GameSnapshot) -> Vec<u8> {
    let mut out = Vec::new();
    encode_map_values(&mut out, &snapshot.globals);
    put_u32(&mut out, snapshot.global_scopes.len() as u32);
    for (k, v) in &snapshot.global_scopes {
        put_str(&mut out, k);
        put_u32(&mut out, *v);
    }
    put_u32(&mut out, snapshot.objects.len() as u32);
    for object in &snapshot.objects {
        encode_object(&mut out, object);
    }
    put_u32(&mut out, snapshot.cabinets.len() as u32);
    for (name, objects) in &snapshot.cabinets {
        put_str(&mut out, name);
        put_u32(&mut out, objects.len() as u32);
        for object in objects {
            encode_object(&mut out, object);
        }
    }
    put_u32(&mut out, snapshot.frames.len() as u32);
    for frame in &snapshot.frames {
        put_str(&mut out, &frame.script);
        put_u32(&mut out, frame.pc);
        encode_map_values(&mut out, &frame.locals);
        put_str(&mut out, &frame.result_var);
        put_u32(&mut out, frame.params.len() as u32);
        for param in &frame.params {
            encode_value(&mut out, param);
        }
    }
    put_u32(&mut out, snapshot.var_stack.len() as u32);
    for group in &snapshot.var_stack {
        put_u32(&mut out, group.len() as u32);
        for (name, value) in group {
            put_str(&mut out, name);
            encode_value(&mut out, value);
        }
    }
    out
}

fn decode_snapshot(data: &[u8], with_cmd: bool) -> io::Result<GameSnapshot> {
    let mut pos = 0;
    let globals = decode_map_values(data, &mut pos)?;
    let scope_n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
    let mut global_scopes = HashMap::new();
    for _ in 0..scope_n {
        let k = get_str(data, &mut pos)?;
        global_scopes.insert(k, get_u32(data, &mut pos)?);
    }
    let obj_n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
    let mut objects = Vec::new();
    for _ in 0..obj_n {
        objects.push(decode_object(data, &mut pos, with_cmd)?);
    }
    let cab_n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
    let mut cabinets = HashMap::new();
    for _ in 0..cab_n {
        let name = get_str(data, &mut pos)?;
        let n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
        let mut objects = Vec::new();
        for _ in 0..n {
            objects.push(decode_object(data, &mut pos, with_cmd)?);
        }
        cabinets.insert(name, objects);
    }
    let frame_n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
    let mut frames = Vec::new();
    for _ in 0..frame_n {
        let script = get_str(data, &mut pos)?;
        let pc = get_u32(data, &mut pos)?;
        let locals = decode_map_values(data, &mut pos)?;
        let result_var = get_str(data, &mut pos)?;
        let param_n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
        let mut params = Vec::new();
        for _ in 0..param_n {
            params.push(decode_value(data, &mut pos)?);
        }
        frames.push(SavedFrame {
            script,
            pc,
            locals,
            result_var,
            params,
        });
    }
    let mut var_stack = Vec::new();
    if pos < data.len() {
        let groups = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
        for _ in 0..groups {
            let n = count_fits(get_u32(data, &mut pos)? as usize, data, pos)?;
            let mut group = Vec::new();
            for _ in 0..n {
                let name = get_str(data, &mut pos)?;
                let value = decode_value(data, &mut pos)?;
                group.push((name, value));
            }
            var_stack.push(group);
        }
    }
    Ok(GameSnapshot {
        globals,
        global_scopes,
        objects,
        cabinets,
        frames,
        var_stack,
    })
}

/// Carga una partida desde el archivo `save.dat`.
pub fn load_game(game_dir: &Path, slot: i64) -> io::Result<SaveSlot> {
    let save_path = save_file_path(game_dir);
    let all_entries = read_all_save_entries(&save_path)?;
    let target_name = format!("GAMESAVEDATA{slot}");

    for (name, data) in all_entries {
        if name.eq_ignore_ascii_case(&target_name) {
            return decode_game_save_slot(&data);
        }
    }

    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("Slot {slot} no encontrado en {}", save_path.display()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_save_slot_roundtrip() {
        let mut globals = HashMap::new();
        globals.insert("Score".to_string(), Value::Int(9999));
        globals.insert("PlayerName".to_string(), Value::Str("NyanHero".to_string()));
        globals.insert("FlagClear".to_string(), Value::Bool(true));

        let slot = SaveSlot {
            caption: "Capítulo 1 - Inicio".to_string(),
            page: "ノベルシステム\\セーブ.lsb".to_string(),
            label: 46,
            globals: globals.clone(),
            snapshot: None,
        };

        let encoded = encode_game_save_slot(&slot);
        let decoded = decode_game_save_slot(&encoded).expect("decode save slot ok");

        assert_eq!(decoded.caption, "Capítulo 1 - Inicio");
        assert_eq!(decoded.page, "ノベルシステム\\セーブ.lsb");
        assert_eq!(decoded.label, 46);
        assert_eq!(decoded.globals.get("Score"), Some(&Value::Int(9999)));
        assert_eq!(
            decoded.globals.get("PlayerName"),
            Some(&Value::Str("NyanHero".to_string()))
        );
        assert_eq!(decoded.globals.get("FlagClear"), Some(&Value::Bool(true)));
    }

    #[test]
    fn test_save_dat_file_lifecycle() {
        let temp_dir = std::env::temp_dir().join("livenyan_save_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir ok");

        let mut globals = HashMap::new();
        globals.insert("StatusBGMVolume".to_string(), Value::Int(800));
        globals.insert("SceneIndex".to_string(), Value::Int(42));

        save_game(&temp_dir, 0, "main.lsb", 10, "Partida 001", &globals, None).expect("save 0 ok");

        assert_eq!(read_save_caption(&temp_dir, 0), "Partida 001");
        assert_eq!(read_save_caption(&temp_dir, 1), ""); // slot 1 aun vacio

        globals.insert("SceneIndex".to_string(), Value::Int(99));
        save_game(
            &temp_dir,
            1,
            "next.lsb",
            25,
            "Partida 002 Final",
            &globals,
            None,
        )
        .expect("save 1 ok");

        assert_eq!(read_save_caption(&temp_dir, 0), "Partida 001");
        assert_eq!(read_save_caption(&temp_dir, 1), "Partida 002 Final");

        let loaded0 = load_game(&temp_dir, 0).expect("load 0 ok");
        assert_eq!(loaded0.page, "main.lsb");
        assert_eq!(loaded0.label, 10);
        assert_eq!(loaded0.globals.get("SceneIndex"), Some(&Value::Int(42)));

        let loaded1 = load_game(&temp_dir, 1).expect("load 1 ok");
        assert_eq!(loaded1.page, "next.lsb");
        assert_eq!(loaded1.label, 25);
        assert_eq!(loaded1.globals.get("SceneIndex"), Some(&Value::Int(99)));

        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn save_blob_roundtrip_in_save_dat() {
        let temp_dir = std::env::temp_dir().join("livenyan_save_blob_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir ok");
        write_save_blob(&temp_dir, "__savescr0.gal", b"gal-bytes").expect("write blob");
        assert_eq!(
            read_save_blob(&temp_dir, "__savescr0.gal").as_deref(),
            Some(b"gal-bytes".as_slice())
        );
        // Convive con un slot de partida.
        let mut globals = HashMap::new();
        globals.insert("x".into(), Value::Int(1));
        save_game(&temp_dir, 0, "p.lsb", 1, "c", &globals, None).expect("save game");
        assert_eq!(
            read_save_blob(&temp_dir, "__savescr0.gal").as_deref(),
            Some(b"gal-bytes".as_slice()),
            "GameSave must not drop named save: blobs"
        );
        let _ = fs::remove_dir_all(&temp_dir);
    }

    #[test]
    fn truncated_caption_does_not_panic() {
        let mut data = SAVE_MAGIC.to_vec();
        data.extend_from_slice(&100u32.to_le_bytes());
        data.extend_from_slice(b"short");
        assert!(decode_game_save_slot(&data).is_err());
    }

    #[test]
    fn huge_array_count_is_rejected() {
        let mut data = vec![5];
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        let mut pos = 0;
        assert!(decode_value(&data, &mut pos).is_err());
    }

    #[test]
    fn nested_arrays_stop_at_the_depth_limit() {
        let mut data = Vec::new();
        for _ in 0..(MAX_VALUE_DEPTH as usize + 2) {
            data.push(5);
            data.extend_from_slice(&1u32.to_le_bytes());
        }
        data.push(0);
        let mut pos = 0;
        assert!(decode_value(&data, &mut pos).is_err());
    }

    #[test]
    fn damaged_snapshot_fails_the_slot() {
        let snapshot = GameSnapshot {
            globals: HashMap::new(),
            global_scopes: HashMap::new(),
            objects: vec![],
            cabinets: HashMap::new(),
            frames: vec![],
            var_stack: vec![],
        };
        let slot = SaveSlot {
            caption: "c".into(),
            page: "p.lsb".into(),
            label: 1,
            globals: HashMap::new(),
            snapshot: Some(snapshot),
        };
        let mut encoded = encode_game_save_slot(&slot);
        encoded.truncate(encoded.len() - 4);
        encoded.extend_from_slice(b"xxxx");
        assert!(decode_game_save_slot(&encoded).is_err());
    }

    #[test]
    fn save_refuses_to_overwrite_a_damaged_save_dat() {
        let temp_dir = std::env::temp_dir().join("livenyan_save_damaged_test");
        let _ = fs::remove_dir_all(&temp_dir);
        fs::create_dir_all(&temp_dir).expect("create temp dir ok");
        let mut globals = HashMap::new();
        globals.insert("x".into(), Value::Int(1));
        save_game(&temp_dir, 0, "p.lsb", 1, "slot0", &globals, None).expect("save 0");
        let path = save_file_path(&temp_dir);
        fs::write(&path, b"not-a-vf").expect("corrupt save.dat");
        assert!(save_game(&temp_dir, 1, "p.lsb", 1, "slot1", &globals, None).is_err());
        assert_eq!(fs::read(&path).expect("read damaged"), b"not-a-vf");
        assert!(write_save_blob(&temp_dir, "blob", b"x").is_err());
        assert_eq!(fs::read(&path).expect("read damaged"), b"not-a-vf");
        let _ = fs::remove_dir_all(&temp_dir);
    }
}

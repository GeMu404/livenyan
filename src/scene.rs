//! Modelo de objetos de pantalla (ImgNew/MesNew/BoxNew/TileNew/Button/…).

use crate::lsb::expr::Value;
use crate::lsb::{CmdType, Prop, names::prop_id};
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

/// Nombre de la capa raíz (pantalla) en LiveMaker: el carácter 0x01.
pub const ROOT: &str = "\u{1}";
/// Padre que coloca el componente en la pantalla de atrás (`graphic.html`).
pub const BACKSURFACE: &str = "BACKSURFACE";

pub fn is_backsurface_parent(parent: &str) -> bool {
    parent.eq_ignore_ascii_case(BACKSURFACE)
}

pub fn is_surface_parent(parent: &str) -> bool {
    parent.is_empty() || parent == ROOT || is_backsurface_parent(parent)
}

fn is_visual_kind(kind: Kind) -> bool {
    !matches!(kind, Kind::Other(_))
}

/// Comando por defecto cuando el creador solo informa el `Kind`.
pub fn cmd_from_kind(kind: Kind) -> u8 {
    match kind {
        Kind::Image => CmdType::ImgNew as u8,
        Kind::Movie => CmdType::Movie as u8,
        Kind::Message => CmdType::MesNew as u8,
        Kind::Box => CmdType::BoxNew as u8,
        Kind::Tile => CmdType::TileNew as u8,
        Kind::Button => CmdType::Button as u8,
        Kind::Edit => CmdType::EditNew as u8,
        Kind::Memo => CmdType::MemoNew as u8,
        Kind::Particle => CmdType::ParticleNew as u8,
        Kind::Fire => CmdType::FireNew as u8,
        Kind::Wave => CmdType::WaveNew as u8,
        Kind::Caption => CmdType::Caption as u8,
        Kind::Slider => CmdType::SliderNew as u8,
        Kind::Menu => CmdType::Menu as u8,
        Kind::Other(cmd) => cmd,
    }
}

fn duplicate_suffix(name: &str) -> (&str, u32) {
    if let Some((base, suffix)) = name.rsplit_once('_')
        && let Ok(n) = suffix.parse::<u32>()
        && n >= 2
        && !base.is_empty()
    {
        return (base, n + 1);
    }
    (name, 2)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Message,
    Box,
    Tile,
    Button,
    Slider,
    Edit,
    Memo,
    Particle,
    Fire,
    Wave,
    Caption,
    Menu,
    Movie,
    Other(u8),
}

pub(crate) fn menu_line_height(font_height: f64, line_space: f64) -> i64 {
    (font_height + line_space).round().max(1.0) as i64
}

pub(crate) fn menu_visible_range(
    choice_count: usize,
    row_count: i64,
    top_index: i64,
) -> Range<usize> {
    let visible_count = if row_count > 0 {
        choice_count.min(usize::try_from(row_count).unwrap_or(usize::MAX))
    } else {
        choice_count
    };
    let max_start = choice_count.saturating_sub(visible_count);
    let start = if row_count > 0 {
        usize::try_from(top_index.max(0)).unwrap_or(usize::MAX)
    } else {
        0
    }
    .min(max_start);
    start..start + visible_count
}

pub(crate) fn native_menu_size(
    choice_count: usize,
    screen_width: u32,
    font_height: f64,
    line_space: f64,
    margin_y: i64,
) -> (i64, i64) {
    let width = (screen_width as f64 * 0.6).round() as i64;
    let height =
        choice_count as i64 * menu_line_height(font_height, line_space) + 2 * margin_y.max(0);
    (width, height)
}

impl Kind {
    pub fn from_cmd(c: u8) -> Self {
        match CmdType::from(c) {
            CmdType::ImgNew | CmdType::MapImgNew | CmdType::Cinema => Kind::Image,
            CmdType::Movie => Kind::Movie,
            CmdType::MesNew => Kind::Message,
            CmdType::BoxNew => Kind::Box,
            CmdType::TileNew => Kind::Tile,
            CmdType::Button => Kind::Button,
            CmdType::EditNew => Kind::Edit,
            CmdType::MemoNew => Kind::Memo,
            CmdType::ParticleNew => Kind::Particle,
            CmdType::FireNew => Kind::Fire,
            CmdType::WaveNew => Kind::Wave,
            CmdType::Caption | CmdType::CGCaption => Kind::Caption,
            CmdType::SliderNew | CmdType::ScrollbarNew | CmdType::GaugeNew => Kind::Slider,
            CmdType::Menu | CmdType::PrevMenuNew => Kind::Menu,
            _ => Kind::Other(c),
        }
    }

    pub fn is_text_input(self) -> bool {
        matches!(self, Kind::Edit | Kind::Memo)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TextItem {
    Char(String),
    Newline,
    Image { source: String, align: u8 },
}

/// Elementos pendientes de la reproducción de texto de un objeto de mensaje.
#[derive(Debug, Clone)]
pub enum Pending {
    Clear,
    /// `already_read`: este TextIns ya se mostró (docs/livenovel/text.html, 再生開始).
    Text {
        items: Vec<TextItem>,
        already_read: bool,
    },
    Click,
    /// Evento en línea (TWdOpeEvent) -> ONNOTIFY.
    Notify(String),
}

/// Reproducción de texto del mensaje. Vive en el objeto: al borrarlo, se va con él.
#[derive(Debug, Clone, Default)]
pub struct Playback {
    pub plan: VecDeque<Pending>,
    pub cur: Vec<TextItem>,
    pub pos: usize,
    pub next: f64,
    pub waiting_click: bool,
    /// El TextIns ya se había mostrado (docs/livenovel/text.html, 再生開始).
    pub already_read: bool,
    /// Efecto WAIT: el texto espera a que termine la animación o el fundido.
    pub wait_for: Option<(String, f64)>,
    /// `WAITPLAY … CLICK`: un clic corta la espera.
    pub click_skips_wait: bool,
    /// Última etiqueta procesada (solo depuración).
    pub last_tag: String,
}

/// Animación GAL del objeto.
#[derive(Debug, Clone)]
pub struct Anim {
    pub source: String,
    pub started: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Obj {
    pub name: String,
    pub kind: Kind,
    /// Comando LSB que lo creó. Distingue Cinema/MapImg/Slider… que `Kind` agrupa.
    pub cmd: u8,
    pub seq: u64,
    pub props: HashMap<u8, Value>,
    /// Texto acumulado (objetos de mensaje).
    pub text: Vec<TextItem>,
    /// Cuántos elementos de `text` están visibles (efecto máquina de escribir).
    pub shown: usize,
    /// Se incrementa al cambiar algo visual del texto (invalidación de caché).
    pub text_rev: u64,
    /// Frame actual de una animación GAL (lo avanza el VM).
    pub frame: usize,
    /// Archivado por Flip: el script lo ve; el dibujo y el clic no.
    archived: bool,
    /// Frame en que se creó. Lo usa el cambio de placa.
    born: u64,
    /// Texto en curso. Muere con el objeto.
    pub play: Option<Playback>,
    pub anim: Option<Anim>,
    /// TextIns llegó antes que el MesNew.
    pub placeholder: bool,
    /// El texto terminó y todavía no había ONPLAYEND.
    pub ended_unnotified: bool,
}

impl Obj {
    fn blank(name: String, kind: Kind, seq: u64, props: HashMap<u8, Value>) -> Self {
        Self {
            name,
            kind,
            cmd: cmd_from_kind(kind),
            seq,
            props,
            text: vec![],
            shown: 0,
            text_rev: 0,
            frame: 0,
            archived: false,
            born: 0,
            play: None,
            anim: None,
            placeholder: false,
            ended_unnotified: false,
        }
    }

    pub fn get(&self, p: u8) -> Option<&Value> {
        self.props.get(&p)
    }
    pub fn int(&self, p: u8, def: i64) -> i64 {
        self.props.get(&p).map(|v| v.as_int()).unwrap_or(def)
    }
    pub fn str(&self, p: u8) -> String {
        self.props.get(&p).map(|v| v.as_str()).unwrap_or_default()
    }
    pub fn visible(&self) -> bool {
        self.props
            .get(&Prop::VISIBLE)
            .map(|v| v.truthy())
            .unwrap_or(true)
    }

    pub fn archived_flag(&self) -> bool {
        self.archived
    }

    pub fn set_archived(&mut self, archived: bool) {
        self.archived = archived;
    }

    pub fn born_frame(&self) -> u64 {
        self.born
    }

    pub fn set_born(&mut self, born: u64) {
        self.born = born;
    }

    pub fn restored(
        name: String,
        kind: Kind,
        seq: u64,
        props: HashMap<u8, Value>,
        text: Vec<TextItem>,
        shown: usize,
        frame: usize,
        archived: bool,
        born: u64,
    ) -> Self {
        Self {
            name,
            kind,
            cmd: cmd_from_kind(kind),
            seq,
            props,
            text,
            shown,
            text_rev: 1,
            frame,
            archived,
            born,
            play: None,
            anim: None,
            placeholder: false,
            ended_unnotified: false,
        }
    }

    /// Escala de dibujo. **fuente primaria** (`docs/livenovel/media.html` Movie):
    /// `PR_FLOATZOOM*` 1 = 1×; `PR_ZOOM*` 256 = 1×. Sin prop → 1×.
    pub fn zoom_xy(&self) -> (f64, f64) {
        zoom_xy_from_props(&self.props)
    }

    /// Ángulo de dibujo en grados, alrededor de `PR_OFFSETX/Y`.
    ///
    /// **fuente primaria** `graphic.html`: `PR_FLOATANGLE` usa `2π` = 360°;
    /// `PR_ANGLE` usa 256 = 360°. Si están las dos, manda la real.
    /// El sentido horario es el de SDL: **no confirmado** frente al runtime.
    pub fn angle_deg(&self) -> f64 {
        if let Some(v) = self.props.get(&Prop::FLOATANGLE) {
            let rad = v.as_f64();
            if rad.is_finite() {
                return rad.to_degrees();
            }
        }
        if let Some(v) = self.props.get(&Prop::ANGLE) {
            let a = v.as_f64();
            if a.is_finite() {
                return a * (360.0 / 256.0);
            }
        }
        0.0
    }

    /// `graphic.html`: `PR_FLIPH` invierte izquierda/derecha; `PR_FLIPV`, arriba/abajo.
    pub fn flip_xy(&self) -> (bool, bool) {
        (
            self.props.get(&Prop::FLIPH).is_some_and(Value::truthy),
            self.props.get(&Prop::FLIPV).is_some_and(Value::truthy),
        )
    }

    /// Frame GAL a mostrar. **fuente primaria** `graphic.html`: `PR_INDEX` es
    /// el número de frame (0～). El menú usa `PR_INDEX` para otra cosa.
    pub fn display_frame(&self) -> usize {
        if matches!(self.kind, Kind::Image | Kind::Button | Kind::Tile)
            && let Some(v) = self.props.get(&Prop::INDEX)
        {
            return v.as_int().max(0) as usize;
        }
        self.frame
    }

    /// `docs/livenovel/graphic.html` (マウス透過) nombra IM_NONE / IM_ALL /
    /// IM_CLICK / IM_LCLICK / IM_RCLICK y no da los enteros. El novel system
    /// escribe 0 (recibe), 1 (ignora todo) y 4. En la caja de mensaje, 4 deja
    /// pasar el clic izquierdo y conserva el derecho. En un botón, 4 no se
    /// traga el clic izquierdo: el OK de un diálogo de entrada lo declara así.
    /// 2 = ambos clics y 8 = clic derecho: no confirmado.
    pub fn ignores_mouse(&self, hit: MouseHit) -> bool {
        let flags = self.int(Prop::IGNOREMOUSE, 0);
        if flags & 1 != 0 {
            return true;
        }
        if flags == 4 && self.kind == Kind::Button && hit == MouseHit::Left {
            return false;
        }
        match hit {
            MouseHit::Hover => false,
            MouseHit::Left => flags & 0b0110 != 0,
            MouseHit::Right => flags & 0b1010 != 0,
        }
    }
}

/// Evento de ratón que se está probando contra `PR_IGNOREMOUSE`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseHit {
    Hover,
    Left,
    Right,
}

fn intersect_rect(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
    let x = a.0.max(b.0);
    let y = a.1.max(b.1);
    let r = (a.0 + a.2).min(b.0 + b.2);
    let btm = (a.1 + a.3).min(b.1 + b.3);
    (x, y, (r - x).max(0.0), (btm - y).max(0.0))
}

/// Igual que [`Obj::zoom_xy`], sobre un mapa de props (p. ej. al crear un Movie).
pub fn zoom_xy_from_props(props: &HashMap<u8, Value>) -> (f64, f64) {
    let float = |p| props.get(&p).map(Value::as_f64);
    let fixed = |p| props.get(&p).map(|v| v.as_f64() / 256.0);
    let positive = |z: f64| z.is_finite().then_some(z).filter(|z| *z > 0.0);
    let x = float(Prop::FLOATZOOMX)
        .or_else(|| fixed(Prop::ZOOMX))
        .and_then(positive)
        .unwrap_or(1.0);
    let y = float(Prop::FLOATZOOMY)
        .or_else(|| fixed(Prop::ZOOMY))
        .and_then(positive)
        .unwrap_or(x);
    (x, y)
}

#[cfg(test)]
mod zoom_tests {
    use super::zoom_xy_from_props;
    use crate::lsb::expr::Value;
    use crate::lsb::names::Prop;
    use std::collections::HashMap;

    #[test]
    fn zoom_defaults_to_identity_and_honors_fixed_point_256() {
        assert_eq!(zoom_xy_from_props(&HashMap::new()), (1.0, 1.0));
        let props = HashMap::from([
            (Prop::ZOOMX, Value::Int(128)),
            (Prop::ZOOMY, Value::Int(512)),
        ]);
        let (x, y) = zoom_xy_from_props(&props);
        assert!((x - 0.5).abs() < 1e-9);
        assert!((y - 2.0).abs() < 1e-9);
    }

    #[test]
    fn float_zoom_overrides_fixed_point() {
        let props = HashMap::from([
            (Prop::ZOOMX, Value::Int(256)),
            (Prop::FLOATZOOMX, Value::Float(1.5)),
        ]);
        let (x, y) = zoom_xy_from_props(&props);
        assert!((x - 1.5).abs() < 1e-9);
        assert!((y - 1.5).abs() < 1e-9);
    }
}

#[derive(Debug, Clone)]
pub struct Motion {
    /// Nombre del PropMotion. `object.html`: `Exists("モーション名")`.
    pub name: Option<String>,
    pub obj: String,
    pub prop: u8,
    pub from: f64,
    pub to: f64,
    pub start: f64,
    pub dur: f64,
    pub ease: MotionEase,
    /// LSB `Paused` (≥108). El manual del comando no lo nombra: **no confirmado**.
    pub paused: bool,
    pub paused_at: Option<f64>,
}

/// Curva de una interpolación de propiedad.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionEase {
    /// Lineal (`MT_NORMAL`).
    Linear,
    /// Smoothstep. La lineal de un fundido de entrada sale de negro de golpe.
    Soft,
    /// `MT_INC`: acelera. La curva cuadrática es **interpretación livenyan**;
    /// `object.html` solo dice 加速.
    Accel,
    /// `MT_DEC`: desacelera. Misma etiqueta que `Accel`.
    Decel,
}

impl MotionEase {
    fn apply(self, t: f64) -> f64 {
        match self {
            Self::Linear => t,
            Self::Soft => t * t * (3.0 - 2.0 * t),
            Self::Accel => t * t,
            Self::Decel => 1.0 - (1.0 - t) * (1.0 - t),
        }
    }
}

#[allow(clippy::large_enum_variant)] // Gone es transitorio; boxear Live añadiría una indirección a cada acceso
enum Slot {
    /// El script lo ve. `Obj::archived` es la placa de atrás.
    Live(Obj),
    /// Borrado. GetProp no lo ve; un TextIns posterior hereda las props.
    Gone {
        kind: Kind,
        props: HashMap<u8, Value>,
    },
}

pub struct Scene {
    slots: HashMap<String, Slot>,
    /// Capa `\x01`. No entra en el orden de dibujo.
    root: Obj,
    /// Frame actual. Los objetos creados ahora nacen con este valor.
    cohort: u64,
    seq: u64,
    pub motions: Vec<Motion>,
    /// Reloj de las ondas. Lo escribe `update`.
    now: f64,
    /// Fase congelada de una onda en pausa.
    wave_hold: HashMap<String, f64>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            slots: HashMap::new(),
            root: Obj::blank(ROOT.to_string(), Kind::Other(0), 0, HashMap::new()),
            cohort: 0,
            seq: 0,
            motions: Vec::new(),
            now: 0.0,
            wave_hold: HashMap::new(),
        }
    }
}

/// `docs/livenovel/graphic.html` (画像/タイル, 明るさ): 255 deja el rectángulo
/// blanco y -255 lo deja negro. 0 no cambia el sprite.
///
/// El primer valor es el multiplicador RGB del sprite (0 negro, 255 igual).
/// El segundo es la capa blanca encima, de 0 a 255.
pub fn brightness_draw(brightness: i64) -> (u8, u8) {
    let b = brightness.clamp(-255, 255);
    if b >= 0 {
        ((255 - b) as u8, b as u8)
    } else {
        ((255 + b) as u8, 0)
    }
}

/// Tamaño sin zoom para dibujo y clic. Si la propiedad es 0, vale el archivo.
pub fn pointer_box(prop_w: i64, prop_h: i64, intrinsic: Option<(u32, u32)>) -> (f64, f64) {
    let width = if prop_w > 0 {
        prop_w as f64
    } else {
        intrinsic.map(|(width, _)| f64::from(width)).unwrap_or(0.0)
    };
    let height = if prop_h > 0 {
        prop_h as f64
    } else {
        intrinsic
            .map(|(_, height)| f64::from(height))
            .unwrap_or(0.0)
    };
    (width, height)
}

/// Convierte el valor de ObjProp (id numérico o nombre) en PropertyType.
pub fn prop_of(v: &Value) -> Option<u8> {
    match v {
        // Los índices numéricos de propiedad son base 0 (igual que los bits de command_params:
        // bit j -> PropertyType j+1). **experimento** H24: 1=PARENT, 3=LEFT, 4=TOP.
        Value::Int(i) if (0..=254).contains(i) => Some(*i as u8 + 1),
        Value::Float(f) if (0.0..=254.0).contains(f) => Some(*f as u8 + 1),
        Value::Str(s) => s
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|&i| i < 255)
            .map(|i| i + 1)
            .or_else(|| prop_id(s.trim())),
        _ => None,
    }
}

impl Scene {
    fn live_ref(&self, name: &str) -> Option<&Obj> {
        match self.slots.get(name) {
            Some(Slot::Live(obj)) => Some(obj),
            _ => None,
        }
    }

    fn live_mut(&mut self, name: &str) -> Option<&mut Obj> {
        match self.slots.get_mut(name) {
            Some(Slot::Live(obj)) => Some(obj),
            _ => None,
        }
    }

    /// Objetos que el script ve, archivados incluidos. La raíz no entra.
    pub fn live(&self) -> impl Iterator<Item = &Obj> {
        self.slots.values().filter_map(|slot| match slot {
            Slot::Live(obj) => Some(obj),
            Slot::Gone { .. } => None,
        })
    }

    pub fn contains(&self, name: &str) -> bool {
        self.live_ref(name).is_some()
    }

    pub fn is_empty(&self) -> bool {
        !self
            .slots
            .values()
            .any(|slot| matches!(slot, Slot::Live(_)))
    }

    /// Props del último ObjDel, para el stand-in de TextIns.
    pub fn retained(&self, name: &str) -> Option<(Kind, HashMap<u8, Value>)> {
        match self.slots.get(name) {
            Some(Slot::Gone { kind, props }) => Some((*kind, props.clone())),
            _ => None,
        }
    }

    pub fn was_deleted(&self, name: &str) -> bool {
        matches!(self.slots.get(name), Some(Slot::Gone { .. }))
    }

    /// Guarda kind y props de un objeto ya sacado de la escena.
    pub fn retain_deleted(&mut self, object: Obj) {
        self.slots.insert(
            object.name.clone(),
            Slot::Gone {
                kind: object.kind,
                props: object.props,
            },
        );
    }

    fn next_duplicate_name(&self, name: &str) -> String {
        let (base, mut n) = duplicate_suffix(name);
        loop {
            let candidate = format!("{base}_{n}");
            if !self.contains(&candidate) {
                return candidate;
            }
            n += 1;
        }
    }

    fn preserve_duplicate(&mut self, name: &str) {
        let dup = self.next_duplicate_name(name);
        let Some(Slot::Live(mut old)) = self.slots.remove(name) else {
            return;
        };
        old.name = dup.clone();
        old.props.insert(Prop::NAME, Value::Str(dup.clone()));
        self.slots.insert(dup.clone(), Slot::Live(old));
        let kids: Vec<String> = self
            .live()
            .filter(|object| object.str(Prop::PARENT) == name)
            .map(|object| object.name.clone())
            .collect();
        for kid in kids {
            if let Some(object) = self.live_mut(&kid) {
                object.props.insert(Prop::PARENT, Value::Str(dup.clone()));
            }
        }
        for motion in &mut self.motions {
            if motion.obj == name {
                motion.obj = dup.clone();
            }
        }
    }

    pub fn create(&mut self, name: &str, kind: Kind, props: HashMap<u8, Value>) {
        self.create_as(name, kind, cmd_from_kind(kind), props);
    }

    pub fn create_as(&mut self, name: &str, kind: Kind, cmd: u8, props: HashMap<u8, Value>) {
        // Recrear un visual conserva la instancia anterior como `nombre_2`.
        // Pista: livemaker_player `16DA58`; el manual calla → **no confirmado**.
        // Los no visuales siguen actualizándose en su sitio.
        if self
            .live_ref(name)
            .is_some_and(|old| is_visual_kind(old.kind))
        {
            self.preserve_duplicate(name);
        }
        let (text, shown, text_rev, seq, play, anim, placeholder, ended_unnotified) =
            match self.slots.remove(name) {
                Some(Slot::Live(old)) => (
                    old.text,
                    old.shown,
                    old.text_rev + 1,
                    old.seq,
                    old.play,
                    old.anim,
                    old.placeholder,
                    old.ended_unnotified,
                ),
                _ => {
                    self.seq += 1;
                    (vec![], 0, 0, self.seq, None, None, false, false)
                }
            };
        let mut object = Obj::blank(name.to_string(), kind, seq, props);
        object.cmd = cmd;
        object.text = text;
        object.shown = shown;
        object.text_rev = text_rev;
        object.born = self.cohort;
        object.play = play;
        object.anim = anim;
        object.placeholder = placeholder;
        object.ended_unnotified = ended_unnotified;
        // `graphic.html`: padre vacío = 表; `BACKSURFACE` = 裏, invisible hasta el Flip.
        object.archived = is_backsurface_parent(&object.str(Prop::PARENT));
        self.slots.insert(name.to_string(), Slot::Live(object));
    }

    pub fn get(&self, name: &str) -> Option<&Obj> {
        if name == ROOT {
            return Some(&self.root);
        }
        self.live_ref(name)
    }

    pub fn get_mut(&mut self, name: &str) -> Option<&mut Obj> {
        if name == ROOT {
            return Some(&mut self.root);
        }
        self.live_mut(name)
    }

    /// Cambia el tipo sin recrear: `CHANGECG` conserva el orden de dibujo.
    /// `script.html` CHGIMG cambia el archivo de la imagen que ya está en pantalla.
    pub fn set_kind(&mut self, name: &str, kind: Kind) {
        if let Some(object) = self.get_mut(name) {
            object.kind = kind;
            object.cmd = cmd_from_kind(kind);
            object.anim = None;
            object.frame = 0;
        }
    }

    pub fn set(&mut self, name: &str, prop: u8, v: Value) -> bool {
        match self.get_mut(name) {
            Some(o) => {
                if prop == Prop::TEXT && matches!(o.kind, Kind::Message | Kind::Caption) {
                    if o.kind == Kind::Message {
                        o.text = v
                            .as_str()
                            .chars()
                            .map(|c| {
                                if c == '\n' {
                                    TextItem::Newline
                                } else {
                                    TextItem::Char(c.to_string())
                                }
                            })
                            .collect();
                        o.shown = o.text.len();
                    }
                    o.text_rev += 1;
                }
                o.props.insert(prop, v.clone());
                // graphic.html: escribir el ángulo entero reescribe el real, y al revés.
                if prop == Prop::ANGLE {
                    let a = v.as_f64();
                    if a.is_finite() {
                        o.props.insert(
                            Prop::FLOATANGLE,
                            Value::Float(a * (std::f64::consts::TAU / 256.0)),
                        );
                    }
                } else if prop == Prop::FLOATANGLE {
                    let rad = v.as_f64();
                    if rad.is_finite() {
                        o.props.insert(
                            Prop::ANGLE,
                            Value::Int((rad * 256.0 / std::f64::consts::TAU).round() as i64),
                        );
                    }
                } else if prop == Prop::INDEX
                    && matches!(o.kind, Kind::Image | Kind::Button | Kind::Tile)
                {
                    o.frame = v.as_int().max(0) as usize;
                }
                true
            }
            None => false,
        }
    }

    /// Borra `name` y sus descendientes (por PR_PARENT); devuelve los objetos borrados.
    pub fn delete_names(&mut self, name: &str) -> Vec<Obj> {
        if name.is_empty() {
            return vec![];
        }
        let mut todo = vec![name.to_string()];
        let mut out = vec![];
        while let Some(x) = todo.pop() {
            if let Some(Slot::Live(object)) = self.slots.remove(&x) {
                out.push(object);
            }
            self.motions.retain(|m| m.obj != x);
            let kids: Vec<String> = self
                .live()
                .filter(|object| object.str(Prop::PARENT) == x)
                .map(|object| object.name.clone())
                .collect();
            todo.extend(kids);
        }
        out
    }

    /// Hijos (PR_PARENT == name) en orden de creación; `recursive` incluye descendientes.
    pub fn children(&self, name: &str, recursive: bool) -> Vec<String> {
        let mut out = vec![];
        let mut todo = vec![name.to_string()];
        while let Some(p) = todo.pop() {
            let mut v: Vec<&Obj> = self.live().filter(|o| o.str(Prop::PARENT) == p).collect();
            v.sort_by_key(|o| o.seq);
            for o in v {
                out.push(o.name.clone());
                if recursive {
                    todo.push(o.name.clone());
                }
            }
        }
        out
    }

    /// Saca objetos de la escena (para SaveCabinet). Sale de la placa de atrás.
    pub fn take(&mut self, name: &str) -> Option<Obj> {
        match self.slots.remove(name) {
            Some(Slot::Live(mut object)) => {
                object.archived = false;
                Some(object)
            }
            Some(gone) => {
                self.slots.insert(name.to_string(), gone);
                None
            }
            None => None,
        }
    }

    pub fn put(&mut self, object: Obj) {
        self.slots.insert(object.name.clone(), Slot::Live(object));
    }

    pub fn names(&self) -> Vec<String> {
        self.live()
            .filter(|object| !self.on_back(&object.name))
            .map(|object| object.name.clone())
            .collect()
    }

    /// `calc.html` ListCompo: padre omitido/`ALL` = todos; `""` = 表; `BACKSURFACE` = 裏.
    /// Recursivo FALSE: solo los pegados a ese padre.
    pub fn list_compo(&self, parent: Option<&str>, recursive: bool) -> Vec<String> {
        let mut objects: Vec<&Obj> = match parent {
            None => self.live().collect(),
            Some(p) if p.eq_ignore_ascii_case("ALL") => self.live().collect(),
            Some("") => self.surface_members(false, recursive),
            Some(p) if is_backsurface_parent(p) => self.surface_members(true, recursive),
            Some(p) => {
                let names = self.children(p, recursive);
                names
                    .iter()
                    .filter_map(|name| self.live_ref(name))
                    .collect()
            }
        };
        objects.sort_by_key(|object| object.seq);
        objects
            .into_iter()
            .map(|object| object.name.clone())
            .collect()
    }

    fn surface_members(&self, back: bool, recursive: bool) -> Vec<&Obj> {
        self.live()
            .filter(|object| self.on_back(&object.name) == back)
            .filter(|object| recursive || self.attached_to_surface(object, back))
            .collect()
    }

    fn attached_to_surface(&self, object: &Obj, back: bool) -> bool {
        let parent = object.str(Prop::PARENT);
        if is_surface_parent(&parent) {
            return true;
        }
        match self.live_ref(&parent) {
            None => true,
            Some(parent) => self.on_back(&parent.name) != back,
        }
    }

    pub fn archived(&self, name: &str) -> bool {
        self.live_ref(name).is_some_and(|object| object.archived)
    }

    pub fn on_back(&self, name: &str) -> bool {
        let mut current = name.to_string();
        for _ in 0..64 {
            let Some(object) = self.live_ref(&current) else {
                return false;
            };
            if object.archived {
                return true;
            }
            let parent = object.str(Prop::PARENT);
            if is_surface_parent(&parent) {
                return false;
            }
            current = parent;
        }
        false
    }

    pub fn mark_back(&mut self, name: &str) {
        if self.live_mut(name).is_some() {
            self.motions.retain(|motion| motion.obj != name);
            if let Some(object) = self.live_mut(name) {
                object.archived = true;
            }
        }
    }

    pub fn unmark_back(&mut self, name: &str) {
        if let Some(object) = self.live_mut(name) {
            object.archived = false;
        }
        // Flip con targets puede archivar padre e hijo (FACE: 土台+メッセージボックス).
        // 再生中/MESON solo SetProp VISIBLE en el 土台: hay que desarchivar la
        // descendencia o el Message sigue fuera de `draw_order`.
        let mut stack = vec![name.to_string()];
        while let Some(parent) = stack.pop() {
            let children: Vec<String> = self
                .live()
                .filter(|object| object.str(Prop::PARENT) == parent)
                .map(|object| object.name.clone())
                .collect();
            for child in children {
                if let Some(object) = self.live_mut(&child) {
                    object.archived = false;
                }
                stack.push(child);
            }
        }
    }

    pub fn set_cohort(&mut self, cohort: u64) {
        self.cohort = cohort;
    }

    pub fn cohort(&self) -> u64 {
        self.cohort
    }

    pub fn born(&self, name: &str) -> u64 {
        self.live_ref(name).map(|object| object.born).unwrap_or(0)
    }

    pub fn clear_back(&mut self) {
        for slot in self.slots.values_mut() {
            if let Slot::Live(object) = slot {
                object.archived = false;
            }
        }
    }

    pub fn clear_plays(&mut self) {
        for slot in self.slots.values_mut() {
            if let Slot::Live(object) = slot {
                object.play = None;
            }
        }
    }

    pub fn back_names(&self) -> Vec<String> {
        self.live()
            .filter(|object| self.on_back(&object.name))
            .map(|object| object.name.clone())
            .collect()
    }

    pub fn delete(&mut self, name: &str) -> usize {
        if name.is_empty() {
            return 0;
        }
        let mut todo = vec![name.to_string()];
        let mut n = 0;
        while let Some(x) = todo.pop() {
            if matches!(self.slots.remove(&x), Some(Slot::Live(_))) {
                n += 1;
            }
            self.motions.retain(|m| m.obj != x);
            let kids: Vec<String> = self
                .live()
                .filter(|object| object.str(Prop::PARENT) == x)
                .map(|object| object.name.clone())
                .collect();
            todo.extend(kids);
        }
        n
    }

    pub fn clear(&mut self) {
        self.slots.clear();
        self.motions.clear();
    }

    /// Rectángulo visible.
    ///
    /// `docs/livenovel/graphic.html`: zoom 256 = 1×; el ancla (`PR_OFFSETX/Y`)
    /// queda alineada con X/Y. `PR_POSZOOMED`: X/Y reales = X/Y × zoom.
    /// `width`/`height` son el tamaño sin zoom (la prop, o el intrínseco).
    pub fn placed_rect(&self, o: &Obj, width: f64, height: f64) -> (f64, f64, f64, f64) {
        let (mut x, mut y) = self.abs_pos(o);
        // graphic.html / interface.html / text.html: SOURCE `.lmt` ignora
        // zoom, centro y coordenadas de zoom del host.
        let motion = o.str(Prop::SOURCE).to_ascii_lowercase().ends_with(".lmt");
        let (zx, zy) = if motion { (1.0, 1.0) } else { o.zoom_xy() };
        if !motion && o.get(Prop::POSZOOMED).is_some_and(Value::truthy) {
            x *= zx;
            y *= zy;
        }
        let (w, h) = (width * zx, height * zy);
        let (ox, oy) = if motion {
            (0, 0)
        } else {
            (o.int(Prop::OFFSETX, 0), o.int(Prop::OFFSETY, 0))
        };
        (x - ox as f64 * zx, y - oy as f64 * zy, w, h)
    }

    /// Recorte de pantalla de `o` y de sus padres.
    ///
    /// **fuente primaria** `graphic.html`: el rectángulo CLIP recorta también
    /// a los hijos. Ancho o alto 0: no hay recorte. El origen relativo al
    /// componente (esquina tras OFFSET) es **no confirmado**. CLIP no escala
    /// con el zoom: **no confirmado**.
    pub fn display_clip(&self, o: &Obj) -> Option<(f64, f64, f64, f64)> {
        let mut clip = None;
        let mut current = Some(o);
        for _ in 0..32 {
            let Some(cur) = current else {
                break;
            };
            if let Some(rect) = self.component_clip(cur) {
                clip = Some(match clip {
                    Some(prev) => intersect_rect(prev, rect),
                    None => rect,
                });
            }
            let parent = cur.str(Prop::PARENT);
            current = if parent.is_empty() {
                None
            } else {
                self.get(&parent)
            };
        }
        clip
    }

    fn component_clip(&self, o: &Obj) -> Option<(f64, f64, f64, f64)> {
        let w = o.int(Prop::CLIPWIDTH, 0);
        let h = o.int(Prop::CLIPHEIGHT, 0);
        if w <= 0 || h <= 0 {
            return None;
        }
        let (mut x, mut y) = self.abs_pos(o);
        let motion = o.str(Prop::SOURCE).to_ascii_lowercase().ends_with(".lmt");
        let (zx, zy) = if motion { (1.0, 1.0) } else { o.zoom_xy() };
        if !motion && o.get(Prop::POSZOOMED).is_some_and(Value::truthy) {
            x *= zx;
            y *= zy;
        }
        let (ox, oy) = if motion {
            (0, 0)
        } else {
            (o.int(Prop::OFFSETX, 0), o.int(Prop::OFFSETY, 0))
        };
        Some((
            x - ox as f64 * zx + o.int(Prop::CLIPLEFT, 0) as f64,
            y - oy as f64 * zy + o.int(Prop::CLIPTOP, 0) as f64,
            w as f64,
            h as f64,
        ))
    }

    /// Desplazamiento horizontal de las ondas ancestro.
    /// `graphic.html`: AMP es la altura y WAVELEN la distancia entre ondas.
    /// La senoide y el uso de Y absoluta son **interpretación livenyan**.
    pub fn wave_shift(&self, o: &Obj) -> f64 {
        let (_, y) = self.abs_pos_raw(o);
        let mut shift = 0.0;
        let mut parent = o.str(Prop::PARENT);
        let mut guard = 0;
        while !parent.is_empty() && guard < 32 {
            let Some(ancestor) = self.live_ref(&parent) else {
                break;
            };
            if ancestor.kind == Kind::Wave {
                let amp = ancestor.int(Prop::AMP, 0) as f64;
                let len = ancestor.int(Prop::WAVELEN, 0) as f64;
                let delay = ancestor.int(Prop::DELAY, 0) as f64;
                if amp != 0.0 && len > 0.0 {
                    let clock = self
                        .wave_hold
                        .get(&ancestor.name)
                        .copied()
                        .unwrap_or(self.now);
                    let phase = if delay > 0.0 { clock / delay } else { 0.0 };
                    shift += amp * (std::f64::consts::TAU * (y / len + phase)).sin();
                }
            }
            parent = ancestor.str(Prop::PARENT);
            guard += 1;
        }
        shift
    }

    fn abs_pos_raw(&self, o: &Obj) -> (f64, f64) {
        let mut x = o.int(Prop::LEFT, 0) as f64;
        let mut y = o.int(Prop::TOP, 0) as f64;
        let mut p = o.str(Prop::PARENT);
        let mut guard = 0;
        while !p.is_empty() && guard < 32 {
            match self.live_ref(&p) {
                Some(po) => {
                    x += po.int(Prop::LEFT, 0) as f64;
                    y += po.int(Prop::TOP, 0) as f64;
                    p = po.str(Prop::PARENT);
                }
                None => break,
            }
            guard += 1;
        }
        (x, y)
    }

    /// Posición absoluta sumando las de los padres.
    pub fn abs_pos(&self, o: &Obj) -> (f64, f64) {
        let (mut x, y) = self.abs_pos_raw(o);
        x += self.wave_shift(o);
        (x, y)
    }

    /// Visibilidad efectiva (el objeto y todos sus padres).
    pub fn effective_visible(&self, o: &Obj) -> bool {
        o.visible() && self.parents_visible(o)
    }

    pub fn parents_visible(&self, o: &Obj) -> bool {
        let mut p = o.str(Prop::PARENT);
        let mut guard = 0;
        while !p.is_empty() && guard < 32 {
            match self.live_ref(&p) {
                Some(po) if !po.visible() => return false,
                Some(po) => p = po.str(Prop::PARENT),
                None => break,
            }
            guard += 1;
        }
        true
    }

    /// Objetos en orden de dibujo (prioridad, luego creación).
    /// Orden de dibujo jerárquico: cada objeto se dibuja después de su padre y sus hijos
    /// justo encima de él; entre hermanos manda PRIORITY y luego el orden de creación.
    pub fn draw_order(&self) -> Vec<&Obj> {
        let mut kids: HashMap<&str, Vec<&Obj>> = HashMap::new();
        let mut roots = vec![];
        let live: Vec<&Obj> = self.live().collect();
        for o in &live {
            let p = o
                .props
                .get(&Prop::PARENT)
                .map(|v| v.as_str())
                .unwrap_or_default();
            if !is_surface_parent(&p) && self.contains(&p) && p != o.name {
                kids.entry(self.live_ref(&p).unwrap().name.as_str())
                    .or_default()
                    .push(*o);
            } else {
                roots.push(*o);
            }
        }
        let key = |o: &&Obj| (o.int(Prop::PRIORITY, 0), o.seq);
        roots.sort_by_key(key);
        for v in kids.values_mut() {
            v.sort_by_key(key);
        }
        let mut out = Vec::with_capacity(live.len());
        let mut stack: Vec<&Obj> = roots.into_iter().rev().collect();
        while let Some(o) = stack.pop() {
            if out.len() > live.len() {
                break; // ciclo de padres
            }
            if self.on_back(&o.name) {
                continue;
            }
            out.push(o);
            if let Some(ch) = kids.get(o.name.as_str()) {
                stack.extend(ch.iter().rev());
            }
        }
        out
    }

    pub fn add_motion(&mut self, m: Motion) {
        self.motions
            .retain(|x| !(x.obj == m.obj && x.prop == m.prop));
        self.motions.push(m);
    }

    pub fn motion_named(&self, name: &str) -> bool {
        !name.is_empty()
            && self
                .motions
                .iter()
                .any(|motion| motion.name.as_deref() == Some(name))
    }

    pub fn motion_paused(&self, name: &str) -> Option<bool> {
        self.motions
            .iter()
            .find(|motion| motion.name.as_deref() == Some(name))
            .map(|motion| motion.paused)
    }

    /// Pausa o reanuda un PropMotion con nombre. Reanudar corre el `start`:
    /// **interpretación livenyan**. El manual no describe el despause.
    pub fn set_motion_paused(&mut self, name: &str, paused: bool, now: f64) -> bool {
        let Some(motion) = self
            .motions
            .iter_mut()
            .find(|motion| motion.name.as_deref() == Some(name))
        else {
            return false;
        };
        if paused == motion.paused {
            return true;
        }
        if paused {
            motion.paused = true;
            motion.paused_at = Some(now);
        } else {
            if let Some(at) = motion.paused_at {
                motion.start += now - at;
            }
            motion.paused = false;
            motion.paused_at = None;
        }
        true
    }

    /// Avanza las animaciones de propiedades.
    pub fn update(&mut self, now: f64) {
        self.now = now;
        let waves: Vec<String> = self
            .slots
            .iter()
            .filter_map(|(name, slot)| match slot {
                Slot::Live(object) if object.kind == Kind::Wave => Some(name.clone()),
                _ => None,
            })
            .collect();
        for name in waves {
            let paused = self.live_ref(&name).is_some_and(|object| {
                object.get(Prop::PAUSED).is_some_and(Value::truthy)
                    || object.get(Prop::ANIPAUSED).is_some_and(Value::truthy)
            });
            if paused {
                self.wave_hold.entry(name).or_insert(now);
            } else {
                self.wave_hold.remove(&name);
            }
        }
        let mut done = vec![];
        for (i, m) in self.motions.iter().enumerate() {
            if m.paused && now.is_finite() {
                continue;
            }
            if now < m.start {
                continue;
            }
            let t = if m.dur <= 0.0 {
                1.0
            } else {
                ((now - m.start) / m.dur).clamp(0.0, 1.0)
            };
            let t = m.ease.apply(t);
            let v = m.from + (m.to - m.from) * t;
            if let Some(Slot::Live(o)) = self.slots.get_mut(&m.obj) {
                if matches!(
                    m.prop,
                    Prop::FLOATZOOMX | Prop::FLOATZOOMY | Prop::FLOATANGLE
                ) {
                    o.props.insert(m.prop, Value::Float(v));
                    if m.prop == Prop::FLOATANGLE {
                        o.props.insert(
                            Prop::ANGLE,
                            Value::Int((v * 256.0 / std::f64::consts::TAU).round() as i64),
                        );
                    }
                } else {
                    o.props.insert(m.prop, Value::Int(v.round() as i64));
                    if m.prop == Prop::ANGLE {
                        o.props.insert(
                            Prop::FLOATANGLE,
                            Value::Float(v * (std::f64::consts::TAU / 256.0)),
                        );
                    }
                }
            }
            if t >= 1.0 {
                done.push(i);
            }
        }
        for i in done.into_iter().rev() {
            self.motions.remove(i);
        }
    }

    pub fn finish_motions(&mut self) {
        self.update(f64::INFINITY);
    }

    /// Objeto visible más alto bajo el punto que tenga alguno de los manejadores `props`.
    pub fn hit_handler(&self, x: f64, y: f64, props: &[u8], hit: MouseHit) -> Option<&Obj> {
        self.hit_handler_with(x, y, props, hit, |object| {
            (
                object.int(Prop::WIDTH, 0) as f64,
                object.int(Prop::HEIGHT, 0) as f64,
            )
        })
    }

    pub fn hit_handler_with<F>(
        &self,
        x: f64,
        y: f64,
        props: &[u8],
        hit: MouseHit,
        size: F,
    ) -> Option<&Obj>
    where
        F: Fn(&Obj) -> (f64, f64),
    {
        self.draw_order().into_iter().rev().find(|o| {
            if o.ignores_mouse(hit)
                || !props
                    .iter()
                    .any(|p| o.get(*p).is_some_and(|v| !v.as_str().trim().is_empty()))
                || !self.effective_visible(o)
            {
                return false;
            }
            let (width, height) = size(o);
            let (ox, oy, w, h) = self.placed_rect(o, width, height);
            w > 0.0 && h > 0.0 && x >= ox && y >= oy && x < ox + w && y < oy + h
        })
    }

    /// Objeto clicable (Button) más alto bajo el punto lógico.
    pub fn hit_button(&self, x: f64, y: f64) -> Option<&Obj> {
        self.draw_order().into_iter().rev().find(|o| {
            if o.kind != Kind::Button
                || o.ignores_mouse(MouseHit::Left)
                || !self.effective_visible(o)
            {
                return false;
            }
            let (ox, oy, w, h) = self.placed_rect(
                o,
                o.int(Prop::WIDTH, 0) as f64,
                o.int(Prop::HEIGHT, 0) as f64,
            );
            w > 0.0 && h > 0.0 && x >= ox && y >= oy && x < ox + w && y < oy + h
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_visible_range_respects_row_count_and_top_index() {
        assert_eq!(menu_visible_range(30, 10, 12), 12..22);
        assert_eq!(menu_visible_range(30, 10, 100), 20..30);
        assert_eq!(menu_visible_range(3, 10, 2), 0..3);
        assert_eq!(menu_visible_range(30, 0, 12), 0..30);
    }

    #[test]
    fn wave_shifts_a_child_sideways() {
        let mut scene = Scene::default();
        scene.create(
            "wave",
            Kind::Wave,
            HashMap::from([
                (Prop::AMP, Value::Int(10)),
                (Prop::WAVELEN, Value::Int(40)),
                (Prop::DELAY, Value::Int(1000)),
            ]),
        );
        scene.create(
            "chip",
            Kind::Box,
            HashMap::from([
                (Prop::PARENT, Value::Str("wave".into())),
                (Prop::LEFT, Value::Int(20)),
                (Prop::TOP, Value::Int(10)),
            ]),
        );
        scene.update(0.0);
        let (x0, _) = scene.abs_pos(scene.get("chip").unwrap());
        scene.update(250.0);
        let (x1, _) = scene.abs_pos(scene.get("chip").unwrap());
        assert!((x0 - 20.0).abs() > 0.1 || (x1 - x0).abs() > 0.1);
    }

    #[test]
    fn caption_commands_create_renderable_caption_objects() {
        assert_eq!(Kind::from_cmd(CmdType::Caption as u8), Kind::Caption);
        assert_eq!(Kind::from_cmd(CmdType::CGCaption as u8), Kind::Caption);
    }

    #[test]
    fn deleting_empty_name_does_not_remove_root_objects() {
        let mut scene = Scene::default();
        scene.create("root", Kind::Box, HashMap::new());
        let mut child_props = HashMap::new();
        child_props.insert(Prop::PARENT, Value::Str("root".into()));
        scene.create("child", Kind::Image, child_props);

        assert_eq!(scene.delete(""), 0);
        assert!(scene.delete_names("").is_empty());
        assert!(scene.get("root").is_some());
        assert!(scene.get("child").is_some());
    }

    #[test]
    fn replacing_an_object_preserves_its_draw_order() {
        let mut scene = Scene::default();
        scene.create("background", Kind::Image, HashMap::new());
        scene.create("logo", Kind::Image, HashMap::new());
        scene.create("background", Kind::Box, HashMap::new());

        let order: Vec<_> = scene
            .draw_order()
            .into_iter()
            .map(|obj| obj.name.as_str())
            .collect();
        assert_eq!(order, ["background_2", "logo", "background"]);
        assert_eq!(scene.get("background_2").unwrap().kind, Kind::Image);
        assert_eq!(scene.get("background").unwrap().kind, Kind::Box);
    }

    #[test]
    fn recreating_a_visual_keeps_children_on_the_preserved_instance() {
        let mut scene = Scene::default();
        scene.create("actor", Kind::Image, HashMap::new());
        let mut child = HashMap::new();
        child.insert(Prop::PARENT, Value::Str("actor".into()));
        scene.create("face", Kind::Image, child);
        scene.create("actor", Kind::Image, HashMap::new());
        assert_eq!(scene.get("face").unwrap().str(Prop::PARENT), "actor_2");
        assert!(scene.get("actor").is_some());
        assert!(scene.get("actor_2").is_some());
    }

    fn thumb(zoom: i64) -> Obj {
        let mut props = HashMap::new();
        props.insert(Prop::LEFT, Value::Int(150));
        props.insert(Prop::TOP, Value::Int(80));
        props.insert(Prop::WIDTH, Value::Int(100));
        props.insert(Prop::HEIGHT, Value::Int(60));
        props.insert(Prop::OFFSETX, Value::Int(50));
        props.insert(Prop::OFFSETY, Value::Int(30));
        props.insert(Prop::ZOOMX, Value::Int(zoom));
        props.insert(Prop::ZOOMY, Value::Int(zoom));
        props.insert(Prop::ONLBTNDOWN, Value::Str("click".into()));
        props.insert(Prop::ONRBTNDOWN, Value::Str("right".into()));
        Obj {
            name: "thumb".into(),
            kind: Kind::Image,
            cmd: CmdType::ImgNew as u8,
            seq: 1,
            props,
            text: vec![],
            shown: 0,
            text_rev: 0,
            frame: 0,
            archived: false,
            born: 0,
            play: None,
            anim: None,
            placeholder: false,
            ended_unnotified: false,
        }
    }

    #[test]
    fn placed_rect_anchors_the_offset_and_scales_with_zoom() {
        let scene = Scene::default();
        let full = thumb(256);
        let (x, y, w, h) = scene.placed_rect(&full, 100.0, 60.0);
        assert!((x - 100.0).abs() < 1e-9 && (y - 50.0).abs() < 1e-9);
        assert!((w - 100.0).abs() < 1e-9 && (h - 60.0).abs() < 1e-9);

        let half = thumb(128);
        let (x, y, w, h) = scene.placed_rect(&half, 100.0, 60.0);
        assert!((x - 125.0).abs() < 1e-9 && (y - 65.0).abs() < 1e-9);
        assert!((w - 50.0).abs() < 1e-9 && (h - 30.0).abs() < 1e-9);
    }

    #[test]
    fn motion_source_ignores_host_zoom_and_offset() {
        let scene = Scene::default();
        let mut object = thumb(128);
        object
            .props
            .insert(Prop::SOURCE, Value::Str("accion.lmt".into()));
        // graphic.html: SOURCE de moción ignora zoom y coordenadas de zoom.
        let (x, y, w, h) = scene.placed_rect(&object, 100.0, 60.0);
        assert!((x - 150.0).abs() < 1e-9 && (y - 80.0).abs() < 1e-9);
        assert!((w - 100.0).abs() < 1e-9 && (h - 60.0).abs() < 1e-9);
    }

    #[test]
    fn brightness_runs_from_black_to_white() {
        assert_eq!(brightness_draw(0), (255, 0));
        assert_eq!(brightness_draw(-255), (0, 0));
        assert_eq!(brightness_draw(255), (0, 255));
        assert_eq!(brightness_draw(-128), (127, 0));
        assert_eq!(brightness_draw(128), (127, 128));
    }

    #[test]
    fn pointer_box_uses_the_file_when_width_and_height_are_unset() {
        assert_eq!(pointer_box(0, 0, Some((133, 100))), (133.0, 100.0));
        assert_eq!(pointer_box(40, 0, Some((133, 100))), (40.0, 100.0));
        assert_eq!(pointer_box(0, 0, None), (0.0, 0.0));
    }

    #[test]
    fn left_click_passes_through_ignore_mouse_4_to_the_object_below() {
        let mut scene = Scene::default();
        let mut cover = HashMap::new();
        cover.insert(Prop::LEFT, Value::Int(0));
        cover.insert(Prop::TOP, Value::Int(0));
        cover.insert(Prop::WIDTH, Value::Int(200));
        cover.insert(Prop::HEIGHT, Value::Int(200));
        cover.insert(Prop::PRIORITY, Value::Int(1100));
        cover.insert(Prop::IGNOREMOUSE, Value::Int(4));
        cover.insert(Prop::ONNOTIFY, Value::Str("box".into()));
        cover.insert(Prop::ONRBTNDOWN, Value::Str("box-right".into()));
        scene.create("box", Kind::Message, cover);

        let mut under = HashMap::new();
        under.insert(Prop::LEFT, Value::Int(10));
        under.insert(Prop::TOP, Value::Int(10));
        under.insert(Prop::WIDTH, Value::Int(40));
        under.insert(Prop::HEIGHT, Value::Int(40));
        under.insert(Prop::PRIORITY, Value::Int(100));
        under.insert(Prop::ONLBTNDOWN, Value::Str("thumb".into()));
        under.insert(Prop::ONRBTNDOWN, Value::Str("thumb-right".into()));
        scene.create("thumb", Kind::Image, under);

        assert_eq!(
            scene
                .hit_handler(
                    20.0,
                    20.0,
                    &[Prop::ONLBTNDOWN, Prop::ONNOTIFY],
                    MouseHit::Left
                )
                .map(|o| o.name.as_str()),
            Some("thumb")
        );
        assert_eq!(
            scene
                .hit_handler(20.0, 20.0, &[Prop::ONRBTNDOWN], MouseHit::Right)
                .map(|o| o.name.as_str()),
            Some("box")
        );

        let mut ok = HashMap::new();
        ok.insert(Prop::LEFT, Value::Int(0));
        ok.insert(Prop::TOP, Value::Int(0));
        ok.insert(Prop::WIDTH, Value::Int(40));
        ok.insert(Prop::HEIGHT, Value::Int(20));
        ok.insert(Prop::PRIORITY, Value::Int(2000));
        ok.insert(Prop::IGNOREMOUSE, Value::Int(4));
        ok.insert(Prop::ONNOTIFY, Value::Str("ok".into()));
        scene.create("ok", Kind::Button, ok);
        assert_eq!(
            scene
                .hit_handler(10.0, 10.0, &[Prop::ONNOTIFY], MouseHit::Left)
                .map(|o| o.name.as_str()),
            Some("ok")
        );
    }

    #[test]
    fn angle_and_floatangle_stay_in_sync() {
        // graphic.html: ANGLE 256 = 360°; FLOATANGLE 2π = 360°; cada una reescribe la otra.
        let mut scene = Scene::default();
        scene.create("sprite", Kind::Image, HashMap::new());
        assert!(scene.set("sprite", Prop::ANGLE, Value::Int(64)));
        let sprite = scene.get("sprite").unwrap();
        assert!((sprite.angle_deg() - 90.0).abs() < 1e-6);
        assert!(scene.set(
            "sprite",
            Prop::FLOATANGLE,
            Value::Float(std::f64::consts::PI)
        ));
        assert_eq!(scene.get("sprite").unwrap().int(Prop::ANGLE, -1), 128);
        assert!(scene.set("sprite", Prop::FLIPH, Value::Bool(true)));
        assert_eq!(scene.get("sprite").unwrap().flip_xy(), (true, false));
    }

    #[test]
    fn clip_covers_the_component_and_its_children() {
        // graphic.html: CLIP recorta también a los hijos; ancho o alto 0 = sin recorte.
        let mut scene = Scene::default();
        scene.create(
            "box",
            Kind::Box,
            HashMap::from([
                (Prop::LEFT, Value::Int(10)),
                (Prop::TOP, Value::Int(20)),
                (Prop::CLIPLEFT, Value::Int(4)),
                (Prop::CLIPTOP, Value::Int(6)),
                (Prop::CLIPWIDTH, Value::Int(30)),
                (Prop::CLIPHEIGHT, Value::Int(40)),
            ]),
        );
        scene.create(
            "child",
            Kind::Image,
            HashMap::from([
                (Prop::PARENT, Value::Str("box".into())),
                (Prop::LEFT, Value::Int(2)),
                (Prop::TOP, Value::Int(3)),
            ]),
        );
        assert_eq!(
            scene.display_clip(scene.get("box").unwrap()),
            Some((14.0, 26.0, 30.0, 40.0))
        );
        assert_eq!(
            scene.display_clip(scene.get("child").unwrap()),
            Some((14.0, 26.0, 30.0, 40.0))
        );
        assert!(scene.set("box", Prop::CLIPWIDTH, Value::Int(0)));
        assert_eq!(scene.display_clip(scene.get("box").unwrap()), None);
    }

    #[test]
    fn index_selects_the_gal_frame_on_an_image() {
        // graphic.html: PR_INDEX es el frame a mostrar (0～).
        let mut scene = Scene::default();
        scene.create("cg", Kind::Image, HashMap::new());
        assert_eq!(scene.get("cg").unwrap().display_frame(), 0);
        assert!(scene.set("cg", Prop::INDEX, Value::Int(2)));
        assert_eq!(scene.get("cg").unwrap().display_frame(), 2);
        assert_eq!(scene.get("cg").unwrap().frame, 2);
        scene.create("menu", Kind::Menu, HashMap::new());
        assert!(scene.set("menu", Prop::INDEX, Value::Int(3)));
        assert_eq!(scene.get("menu").unwrap().display_frame(), 0);
    }
}

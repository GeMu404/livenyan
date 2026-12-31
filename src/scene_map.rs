//! Árbol de escenas leído de los LSB antes de jugar.
//!
//! Cada script es un nodo: las imágenes que nombra y los scripts a los que
//! salta o llama. El mapa no decodifica ni dibuja. Al entrar a un script, el
//! VM precarga esas imágenes para que el Flip no espere a que el comando las nombre.
//!
//! **interpretación livenyan.** Una cadena que no resuelve a un archivo del
//! archivo se ignora: el nombre calculado en runtime sigue el prefetch corto.

use crate::archive::{GameData, normalize};
use crate::assets::{Assets, IMAGE_EXTS};
use crate::game::resolve_lsb;
use crate::lsb::Lsb;
use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Default)]
pub struct SceneNode {
    pub images: Vec<String>,
    pub next: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct SceneMap {
    pub nodes: HashMap<String, SceneNode>,
}

impl SceneMap {
    /// Recorre todos los LSB del juego. No pide texturas.
    pub fn build(assets: &Assets) -> Self {
        let data = assets.data();
        let mut nodes = HashMap::new();
        for name in data.names() {
            if !name.to_ascii_lowercase().ends_with(".lsb") {
                continue;
            }
            let Some(script) = assets.script(name) else {
                continue;
            };
            nodes.insert(script.name.clone(), node_of(data, &script));
        }
        Self { nodes }
    }

    pub fn script_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn image_refs(&self) -> usize {
        self.nodes.values().map(|node| node.images.len()).sum()
    }

    /// Imágenes del script y, hasta `depth` saltos, de los scripts que puede abrir.
    pub fn images_within(&self, root: &str, depth: usize) -> Vec<String> {
        let mut seen_scripts = HashSet::new();
        let mut images = HashSet::new();
        let mut frontier = vec![root.to_string()];
        for _ in 0..=depth {
            let mut next = Vec::new();
            for script in frontier {
                if !seen_scripts.insert(script.clone()) {
                    continue;
                }
                let Some(node) = self.nodes.get(&script) else {
                    continue;
                };
                images.extend(node.images.iter().cloned());
                next.extend(node.next.iter().cloned());
            }
            frontier = next;
        }
        let mut images: Vec<String> = images.into_iter().collect();
        images.sort();
        images
    }
}

fn node_of(data: &GameData, script: &Lsb) -> SceneNode {
    let mut images = HashSet::new();
    let mut next = HashSet::new();
    for command in &script.commands {
        if let Some(page) = command.page()
            && let Some(name) = resolve_lsb(data, &page.page)
        {
            next.insert(name);
        }
        for text in command.strings() {
            if let Some(image) = resolve_image(data, text) {
                images.insert(image);
            }
            if looks_like_script(text)
                && let Some(name) = resolve_lsb(data, text)
            {
                next.insert(name);
            }
        }
    }
    let mut images: Vec<String> = images.into_iter().collect();
    let mut next: Vec<String> = next.into_iter().collect();
    images.sort();
    next.sort();
    SceneNode { images, next }
}

fn looks_like_script(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.ends_with(".lsb") || lower.ends_with(".lsc")
}

fn is_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    IMAGE_EXTS.iter().any(|ext| lower.ends_with(ext))
}

fn resolve_image(data: &GameData, raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.len() < 3 || text.len() > 260 {
        return None;
    }
    if let Some(name) = data.resolve(text, IMAGE_EXTS)
        && is_image_name(&name)
    {
        return Some(name);
    }
    unique_image_suffix(data, text)
}

/// El escenario a veces nombra solo el archivo. Si hay un único GAL con ese
/// final, es esa imagen. Si hay varios, no se adivina.
fn unique_image_suffix(data: &GameData, raw: &str) -> Option<String> {
    let needle = normalize(raw);
    if !needle.contains('.') && !needle.contains('\\') {
        return None;
    }
    let tail = format!("\\{needle}");
    let mut found = None;
    for name in data.names() {
        if !is_image_name(name) {
            continue;
        }
        let canon = normalize(name);
        if canon == needle || canon.ends_with(&tail) {
            if found.is_some() {
                return None;
            }
            found = Some(name.clone());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::Assets;
    use crate::config::Config;
    use crate::game::Game;
    use std::path::PathBuf;
    use std::sync::Arc;

    #[test]
    fn fixture_scene_map_finds_the_script_background() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
        let game = Game::open(&path, &Config::default()).unwrap();
        let assets = Assets::new(game.data.clone(), 1, 16);
        let map = SceneMap::build(&assets);
        assert!(map.script_count() >= 1);
        let images = map.images_within(&game.entry, 2);
        assert!(
            images.iter().any(|name| name.ends_with("bg.gal")),
            "entry scene tree should name the fixture background"
        );
    }

    #[test]
    fn unknown_script_has_no_images() {
        let map = SceneMap::default();
        assert!(map.images_within("missing.lsb", 1).is_empty());
    }

    #[test]
    fn bare_word_is_not_treated_as_an_image() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/game.exe");
        let data = Arc::new(crate::archive::GameData::open(&path).unwrap());
        assert!(resolve_image(&data, "bg").is_none());
        assert!(resolve_image(&data, "bg.gal").is_some());
    }
}

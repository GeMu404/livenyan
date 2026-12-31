use super::*;

fn frame_is_opaque(image: &crate::gal::Image, frame: usize) -> bool {
    image
        .with_frame(frame, |pixels| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == u8::MAX)
        })
        .unwrap_or(false)
}

pub(super) fn can_crossfade_frames(
    image: &crate::gal::Image,
    from: usize,
    to: usize,
    object_alpha: u8,
) -> bool {
    object_alpha == u8::MAX && frame_is_opaque(image, from) && frame_is_opaque(image, to)
}

pub(super) fn interpolation_group_key(scene: &Scene, object: &Obj) -> String {
    if let Some(tag) = object.get(Prop::TAG) {
        return format!("tag:{tag:?}");
    }
    let parent = object.str(Prop::PARENT);
    let owner = if !parent.is_empty() && parent != crate::vm::ROOT && scene.get(&parent).is_some() {
        parent
    } else if !scene.children(&object.name, false).is_empty() {
        object.name.clone()
    } else {
        return format!("object:{}", object.name);
    };
    format!("parent:{owner}")
}

pub(super) fn add_rect_to_bounds(
    bounds: &mut Option<(f64, f64, f64, f64)>,
    rect: (f64, f64, f64, f64),
) {
    *bounds = Some(match *bounds {
        Some((left, top, right, bottom)) => (
            left.min(rect.0),
            top.min(rect.1),
            right.max(rect.2),
            bottom.max(rect.3),
        ),
        None => rect,
    });
}

pub(super) fn inferred_mask_group(
    first: (f64, f64, f64, f64),
    first_delays: &[u32],
    second: (f64, f64, f64, f64),
    second_delays: &[u32],
) -> bool {
    if first_delays.len() < 2 || first_delays != second_delays {
        return false;
    }
    let first_area = (first.2 - first.0).max(0.0) * (first.3 - first.1).max(0.0);
    let second_area = (second.2 - second.0).max(0.0) * (second.3 - second.1).max(0.0);
    let smaller_area = first_area.min(second_area);
    if smaller_area <= 0.0 {
        return false;
    }
    let overlap_width = (first.2.min(second.2) - first.0.max(second.0)).max(0.0);
    let overlap_height = (first.3.min(second.3) - first.1.max(second.1)).max(0.0);
    overlap_width * overlap_height >= smaller_area * 0.9
}

fn interpolation_group_areas(
    scene: &Scene,
    objects: &[Obj],
    gfx: &Gfx,
    assets: &Assets,
) -> HashMap<String, f64> {
    let mut members = Vec::new();
    for candidate in objects
        .iter()
        .filter(|candidate| candidate.kind == Kind::Image && scene.effective_visible(candidate))
    {
        let (x, y) = scene.abs_pos(candidate);
        let source = candidate.str(Prop::SOURCE);
        let intrinsic_size = assets
            .data()
            .resolve(&source, IMAGE_EXTS)
            .and_then(|resolved| gfx.images.get(&resolved))
            .map(|(_, width, height)| (f64::from(*width), f64::from(*height)));
        let width = candidate.int(Prop::WIDTH, 0);
        let height = candidate.int(Prop::HEIGHT, 0);
        let Some((intrinsic_width, intrinsic_height)) = intrinsic_size else {
            continue;
        };
        let width = if width > 0 {
            width as f64
        } else {
            intrinsic_width
        };
        let height = if height > 0 {
            height as f64
        } else {
            intrinsic_height
        };
        if width <= 0.0 || height <= 0.0 {
            continue;
        }
        let Some(resolved) = assets.data().resolve(&source, IMAGE_EXTS) else {
            continue;
        };
        let rect = (x, y, x + width, y + height);
        let delays = gfx
            .animation_delays
            .get(&resolved)
            .filter(|delays| delays.len() > 1)
            .cloned();
        members.push((
            candidate.name.clone(),
            interpolation_group_key(scene, candidate),
            rect,
            delays,
        ));
    }

    let mut parents: Vec<usize> = (0..members.len()).collect();
    for first in 0..members.len() {
        if !members[first].1.starts_with("object:") {
            continue;
        }
        let Some(first_delays) = members[first].3.as_deref() else {
            continue;
        };
        for second in first + 1..members.len() {
            if !members[second].1.starts_with("object:") {
                continue;
            }
            let Some(second_delays) = members[second].3.as_deref() else {
                continue;
            };
            if inferred_mask_group(
                members[first].2,
                first_delays,
                members[second].2,
                second_delays,
            ) {
                let first_root = find_group_root(&mut parents, first);
                let second_root = find_group_root(&mut parents, second);
                if first_root != second_root {
                    parents[second_root] = first_root;
                }
            }
        }
    }

    let mut group_bounds = HashMap::new();
    let mut object_groups = Vec::with_capacity(members.len());
    for (index, member) in members.iter().enumerate() {
        let key = if member.1.starts_with("object:") {
            format!("overlap:{}", find_group_root(&mut parents, index))
        } else {
            member.1.clone()
        };
        add_rect_to_bounds(group_bounds.entry(key.clone()).or_insert(None), member.2);
        object_groups.push((member.0.clone(), key));
    }
    let group_areas: HashMap<String, f64> = group_bounds
        .into_iter()
        .map(|(key, bounds)| {
            let area = bounds.map_or(0.0, |(left, top, right, bottom)| {
                (right - left) * (bottom - top)
            });
            (key, area)
        })
        .collect();
    object_groups
        .into_iter()
        .filter_map(|(name, key)| group_areas.get(&key).map(|area| (name, *area)))
        .collect()
}

fn find_group_root(parents: &mut [usize], mut index: usize) -> usize {
    while parents[index] != index {
        let parent = parents[index];
        parents[index] = parents[parent];
        index = parents[index];
    }
    index
}

pub(super) fn should_interpolate_gal(
    mode: InterpolationMode,
    kind: Kind,
    object_area: f64,
    screen_area: f64,
) -> bool {
    mode != InterpolationMode::Off
        && kind == Kind::Image
        && object_area.is_finite()
        && screen_area.is_finite()
        && object_area >= screen_area / 3.0
}

/// Prioridades por encima de la imagen de fondo (y lo pegado a ella) no frenan el present.
/// 32 cubre fondo y clip (p. ej. 95 y 100) y deja fuera overlays y el mapa (500+).
const PICTURE_PRESENT_BAND: i64 = 32;

pub(super) fn picture_present_floor(priorities: impl IntoIterator<Item = i64>) -> Option<i64> {
    priorities.into_iter().min()
}

pub(super) fn waits_for_picture(priority: i64, floor: i64) -> bool {
    priority <= floor.saturating_add(PICTURE_PRESENT_BAND)
}

/// Un SOURCE `.lcm` / `.lmt` resuelve por nombre exacto, pero no es imagen.
/// Esperarlo como GAL deja el present en el cuadro anterior y oculta los botones.
pub(super) fn picture_source_needs_decode(resolved: &str) -> bool {
    matches!(
        resolved
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str(),
        "gal" | "png" | "jpg" | "jpeg" | "bmp"
    )
}

/// `graphic.html` / `interface.html` / `text.html`: SOURCE `.lmt` ignora el ALPHA del host.
pub(super) fn motion_ignores_host_alpha(source: &str) -> bool {
    source.to_ascii_lowercase().ends_with(".lmt")
}

/// `graphic.html`: 255 opaco, 0–254 mezcla, 256–511 aditivo.
/// La intensidad `alpha-256` cierra el rango de 256 valores: **no confirmado**.
pub(super) fn draw_alpha(raw: i64) -> (u8, bool) {
    if raw >= 256 {
        ((raw - 256).clamp(0, 255) as u8, true)
    } else {
        (raw.clamp(0, 255) as u8, false)
    }
}

pub(super) fn gal_animation_frame(delays: &[u32], elapsed_ms: f64) -> Option<usize> {
    if delays.len() < 2 {
        return None;
    }
    let total: f64 = delays.iter().map(|delay| *delay as f64).sum();
    if total <= 0.0 {
        return None;
    }
    let position = elapsed_ms.max(0.0).rem_euclid(total);
    let mut elapsed = 0.0;
    delays.iter().position(|delay| {
        elapsed += *delay as f64;
        position < elapsed
    })
}

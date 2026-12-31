use super::*;

pub(super) fn menu_geometry(
    choices: &[String],
    menu: Option<&Obj>,
    lw: u32,
    lh: u32,
) -> (FRect, Vec<FRect>) {
    menu_geometry_with_width(choices, menu, lw, lh, None)
}

pub(super) fn menu_geometry_with_width(
    choices: &[String],
    menu: Option<&Obj>,
    lw: u32,
    lh: u32,
    measured_width: Option<f32>,
) -> (FRect, Vec<FRect>) {
    let font_height = menu
        .and_then(|o| o.get(Prop::FONTHEIGHT))
        .map(|v| v.as_f64())
        .filter(|v| *v > 0.0)
        .unwrap_or(24.0);
    let line_space = menu
        .and_then(|o| o.get(Prop::LINESPACE))
        .map(|v| v.as_f64())
        .unwrap_or(0.0);
    let margin_y = menu.map(|o| o.int(Prop::MARGINY, 0)).unwrap_or(0).max(0) as f32;
    let (default_w, default_h) =
        native_menu_size(choices.len(), lw, font_height, line_space, margin_y as i64);
    let width = menu
        .and_then(|o| o.get(Prop::WIDTH).map(Value::as_int))
        .filter(|width| *width > 0)
        .map(|width| width as f32)
        .or_else(|| measured_width.map(|width| width.min(lw as f32)))
        .unwrap_or(default_w as f32)
        .max(0.0);
    let height = menu
        .map(|o| o.int(Prop::HEIGHT, default_h))
        .unwrap_or(default_h)
        .max(0) as f32;
    let default_x = (lw as f64 - width as f64) / 2.0;
    let default_y = (lh as f64 - height as f64) / 2.0;
    let x = menu
        .map(|o| o.get(Prop::LEFT).map(|v| v.as_f64()).unwrap_or(default_x))
        .unwrap_or(default_x) as f32;
    let y = menu
        .map(|o| o.get(Prop::TOP).map(|v| v.as_f64()).unwrap_or(default_y))
        .unwrap_or(default_y) as f32;
    let frame = FRect::new(x, y, width, height);
    let row_height = menu_line_height(font_height, line_space) as f32;
    let rows = (0..choices.len())
        .map(|i| FRect::new(x, y + margin_y + i as f32 * row_height, width, row_height))
        .collect();
    (frame, rows)
}

pub(super) fn menu_content_rows(
    mut frame: FRect,
    rows: &[FRect],
    left_inset: f32,
    right_inset: f32,
    top_inset: f32,
    bottom_inset: f32,
    min_row_height: f32,
) -> (FRect, Vec<FRect>) {
    let (Some(first), Some(last)) = (rows.first(), rows.last()) else {
        return (frame, Vec::new());
    };
    let top = first.y.max(frame.y + top_inset.max(0.0));
    let original_bottom = (last.y + last.h).min(frame.y + frame.h - bottom_inset.max(0.0));
    let available_height = original_bottom - top;
    if !available_height.is_finite() {
        return (frame, rows.to_vec());
    }
    let min_content_height = min_row_height.max(1.0) * rows.len() as f32;
    let content_height = if available_height < min_content_height {
        frame.h = (top - frame.y + min_content_height + bottom_inset.max(0.0)).max(frame.h);
        min_content_height
    } else {
        available_height
    };
    let row_height = content_height / rows.len() as f32;
    let content_x = frame.x + left_inset.max(0.0);
    let content_width = (frame.w - left_inset.max(0.0) - right_inset.max(0.0)).max(0.0);
    let content_rows = rows
        .iter()
        .enumerate()
        .map(|(index, _)| {
            FRect::new(
                content_x,
                top + index as f32 * row_height,
                content_width,
                row_height,
            )
        })
        .collect();
    (frame, content_rows)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct MenuScrollbarGeometry {
    pub(super) x: f32,
    pub(super) top: f32,
    pub(super) button_size: f32,
    pub(super) track_height: f32,
    pub(super) thumb_offset: f32,
    pub(super) thumb_height: f32,
}

pub(super) fn menu_scrollbar_geometry(
    frame: FRect,
    track_top: f32,
    track_bottom: f32,
    right_inset: f32,
    source_cell: (u32, u32),
    choice_count: usize,
    row_count: i64,
    top_index: i64,
) -> Option<MenuScrollbarGeometry> {
    let visible = menu_visible_range(choice_count, row_count, top_index);
    if visible.len() >= choice_count || source_cell.0 == 0 || source_cell.1 == 0 {
        return None;
    }
    let button_size = source_cell.1 as f32;
    let track_height = (track_bottom - track_top - button_size * 2.0).max(0.0);
    if button_size > track_bottom - track_top || track_height <= 0.0 {
        return None;
    }
    let max_top = choice_count.saturating_sub(visible.len());
    let thumb_height = (track_height * visible.len() as f32 / choice_count as f32)
        .max(button_size.min(track_height));
    let max_offset = track_height - thumb_height;
    let progress = if max_top == 0 {
        0.0
    } else {
        visible.start as f32 / max_top as f32
    };
    Some(MenuScrollbarGeometry {
        x: frame.x + frame.w - right_inset - source_cell.0 as f32,
        top: track_top,
        button_size,
        track_height,
        thumb_offset: max_offset * progress,
        thumb_height,
    })
}

pub(super) fn menu_hit(
    choices: &[String],
    menu: Option<&Obj>,
    lw: u32,
    lh: u32,
    x: f32,
    y: f32,
) -> Option<usize> {
    let range = menu_visible_range(
        choices.len(),
        menu.map(|object| object.int(Prop::ROWCOUNT, 0))
            .unwrap_or(0),
        menu.map(|object| object.int(Prop::TOPINDEX, 0))
            .unwrap_or(0),
    );
    let rows = menu_geometry(&choices[range.clone()], menu, lw, lh).1;
    menu_hit_rows(&rows, x, y).map(|index| range.start + index)
}

pub(super) fn menu_hit_rows(rows: &[FRect], x: f32, y: f32) -> Option<usize> {
    rows.iter()
        .position(|r| x >= r.x && y >= r.y && x < r.x + r.w && y < r.y + r.h)
}

pub(super) fn keep_menu_selection_visible(
    vm: &mut Vm,
    name: &str,
    choice_count: usize,
    selection: usize,
) {
    let Some(menu) = vm.scene.get(name) else {
        return;
    };
    let row_count = menu.int(Prop::ROWCOUNT, 0);
    if row_count <= 0 || choice_count == 0 {
        return;
    }
    let current_top = menu.int(Prop::TOPINDEX, 0);
    let range = menu_visible_range(choice_count, row_count, current_top);
    let next_top = if selection < range.start {
        selection
    } else if selection >= range.end {
        selection.saturating_add(1).saturating_sub(range.len())
    } else {
        range.start
    };
    if i64::try_from(next_top).unwrap_or(i64::MAX) != current_top {
        vm.scene.set(
            name,
            Prop::TOPINDEX,
            Value::Int(i64::try_from(next_top).unwrap_or(i64::MAX)),
        );
    }
}

pub(super) fn scroll_menu(
    vm: &mut Vm,
    name: &str,
    choice_count: usize,
    amount: i64,
    selection: &mut usize,
) {
    let Some(menu) = vm.scene.get(name) else {
        return;
    };
    let row_count = menu.int(Prop::ROWCOUNT, 0);
    if row_count <= 0 || choice_count == 0 {
        return;
    }
    let current = menu_visible_range(choice_count, row_count, menu.int(Prop::TOPINDEX, 0));
    if current.len() >= choice_count {
        return;
    }
    let max_top = choice_count.saturating_sub(current.len());
    let current_top = i64::try_from(current.start).unwrap_or(i64::MAX);
    let max_top = i64::try_from(max_top).unwrap_or(i64::MAX);
    let next_top = usize::try_from((current_top - amount).clamp(0, max_top)).unwrap_or(usize::MAX);
    if next_top == current.start {
        return;
    }
    if next_top > current.start {
        *selection = selection.saturating_add(next_top - current.start);
    } else {
        *selection = selection.saturating_sub(current.start - next_top);
    }
    vm.scene.set(
        name,
        Prop::TOPINDEX,
        Value::Int(i64::try_from(next_top).unwrap_or(i64::MAX)),
    );
}

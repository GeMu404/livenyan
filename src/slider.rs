#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliderPart {
    pub source_size: (u32, u32),
    pub cell_size: (u32, u32),
    pub frames: u32,
    horizontal: bool,
}

impl SliderPart {
    pub fn new(size: Option<(u32, u32)>, expected_frames: u32, horizontal: bool) -> Option<Self> {
        let (w, h) = size?;
        if w == 0 || h == 0 {
            return None;
        }
        let axis_size = if horizontal { w } else { h };
        let frames = if axis_size >= expected_frames && axis_size % expected_frames == 0 {
            expected_frames
        } else if expected_frames == 6 && axis_size >= 2 && axis_size % 2 == 0 {
            2
        } else {
            1
        };
        let cell_size = if horizontal {
            (w / frames, h)
        } else {
            (w, h / frames)
        };
        Some(Self {
            source_size: (w, h),
            cell_size,
            frames,
            horizontal,
        })
    }

    pub fn source_rect(self, frame: u32) -> (i32, i32, u32, u32) {
        let frame = frame.min(self.frames.saturating_sub(1));
        if self.horizontal {
            (
                (frame * self.cell_size.0) as i32,
                0,
                self.cell_size.0,
                self.cell_size.1,
            )
        } else {
            (
                0,
                (frame * self.cell_size.1) as i32,
                self.cell_size.0,
                self.cell_size.1,
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliderSize {
    pub width: u32,
    pub height: u32,
}

pub fn slider_size(
    width: i64,
    height: i64,
    horizontal: bool,
    bar: Option<SliderPart>,
    thumb: Option<SliderPart>,
    buttons: Option<SliderPart>,
) -> SliderSize {
    let parts = [bar, thumb, buttons];
    let along = |part: SliderPart| {
        if horizontal {
            part.cell_size.0
        } else {
            part.cell_size.1
        }
    };
    let across = |part: SliderPart| {
        if horizontal {
            part.cell_size.1
        } else {
            part.cell_size.0
        }
    };
    let track_length = bar
        .map(along)
        .or_else(|| parts.into_iter().flatten().map(along).max())
        .unwrap_or(0);
    let cross_size = parts.into_iter().flatten().map(across).max().unwrap_or(0);
    let (default_width, default_height) = if horizontal {
        (track_length, cross_size)
    } else {
        (cross_size, track_length)
    };
    SliderSize {
        width: if width > 0 {
            width as u32
        } else {
            default_width
        },
        height: if height > 0 {
            height as u32
        } else {
            default_height
        },
    }
}

/// Largo de una celda del gauge. `BARSIZE` del LSB; el manual de
/// `interface.html` no lo nombra (**no confirmado**). Si falta, la imagen
/// entera es la barra, salvo que mida el doble: `interface.html` pide
/// barra y, detrás, la de disminución.
pub fn gauge_cell_len(image_along: u32, bar_size: i64) -> u32 {
    if bar_size > 0 {
        (bar_size as u32).min(image_along.max(1))
    } else if image_along >= 2 && image_along % 2 == 0 {
        image_along / 2
    } else {
        image_along
    }
}

/// Fracción visible de la barra. `interface.html`: el gauge muestra `PR_VALUE`
/// entre `PR_MIN` y `PR_MAX`.
pub fn gauge_fraction(min: f64, max: f64, value: f64) -> f64 {
    if max == min {
        0.0
    } else {
        ((value - min) / (max - min)).clamp(0.0, 1.0)
    }
}

/// Recorte de la celda de relleno. `reverse` llena desde el extremo final.
pub fn gauge_fill_span(cell: u32, fraction: f64, reverse: bool) -> (u32, u32) {
    let fill = ((cell as f64) * fraction.clamp(0.0, 1.0)).round() as u32;
    let fill = fill.min(cell);
    if reverse {
        (cell.saturating_sub(fill), fill)
    } else {
        (0, fill)
    }
}

/// Origen de un glifo en la hoja. `text.html`: izquierda a derecha, arriba a abajo.
pub fn glyph_cell(index: usize, sheet_w: u32, glyph_w: u32, glyph_h: u32) -> Option<(i32, i32)> {
    if glyph_w == 0 || glyph_h == 0 || sheet_w < glyph_w {
        return None;
    }
    let cols = (sheet_w / glyph_w) as usize;
    if cols == 0 {
        return None;
    }
    let col = index % cols;
    let row = index / cols;
    Some(((col as u32 * glyph_w) as i32, (row as u32 * glyph_h) as i32))
}

/// `HA_LEFT`/`HA_CENTER`/`HA_RIGHT` dentro del ancho del texto si no hay `WIDTH`.
/// Sin ese tope, `HA_RIGHT` empujaba el número al borde de la pantalla.
pub fn caption_align_shift(align: u8, box_w: u32, text_w: u32) -> i32 {
    let free = box_w.saturating_sub(text_w) as i32;
    match align {
        1 => free / 2,
        2 => free,
        _ => 0,
    }
}

/// Glifos de un CGCaption: celda en la hoja y X relativa ya alineada.
/// `text.html`: `PR_MAPTEXT` indexa la hoja; el present recorta esa celda.
pub fn cg_caption_places(
    text: &str,
    map: &str,
    glyph_w: u32,
    glyph_h: u32,
    sheet_w: u32,
    sheet_h: u32,
    box_w: u32,
    align: u8,
) -> Vec<(u32, u32, i32)> {
    if glyph_w == 0 || glyph_h == 0 || map.is_empty() {
        return Vec::new();
    }
    let mut indexes = Vec::new();
    for ch in text.chars() {
        if let Some(index) = map.chars().position(|mapped| mapped == ch) {
            indexes.push(index);
        }
    }
    let text_w = glyph_w.saturating_mul(indexes.len() as u32);
    let box_w = if box_w > 0 { box_w } else { text_w.max(1) };
    let shift = caption_align_shift(align, box_w, text_w);
    let mut places = Vec::with_capacity(indexes.len());
    for (i, index) in indexes.into_iter().enumerate() {
        let Some((gx, gy)) = glyph_cell(index, sheet_w, glyph_w, glyph_h) else {
            continue;
        };
        if gx < 0 || gy < 0 || gx as u32 + glyph_w > sheet_w || gy as u32 + glyph_h > sheet_h {
            continue;
        }
        places.push((gx as u32, gy as u32, shift + (i as u32 * glyph_w) as i32));
    }
    places
}

/// Caja de clic. El dibujo ancla el tiro en el borde y lo deja salir si la
/// barra es más baja (`saturating_sub`); el hit tiene que cubrir ese sobrante.
pub fn slider_hit_size(
    size: SliderSize,
    horizontal: bool,
    parts: impl IntoIterator<Item = SliderPart>,
) -> SliderSize {
    let cross = parts
        .into_iter()
        .map(|part| {
            if horizontal {
                part.cell_size.1
            } else {
                part.cell_size.0
            }
        })
        .max()
        .unwrap_or(0);
    if horizontal {
        SliderSize {
            width: size.width,
            height: size.height.max(cross),
        }
    } else {
        SliderSize {
            width: size.width.max(cross),
            height: size.height,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_standard_horizontal_slider_sheets_into_cells() {
        let bar = SliderPart::new(Some((300, 6)), 2, true).unwrap();
        let thumb = SliderPart::new(Some((39, 16)), 3, true).unwrap();
        let buttons = SliderPart::new(Some((96, 16)), 6, true).unwrap();
        assert_eq!(bar.cell_size, (150, 6));
        assert_eq!(thumb.cell_size, (13, 16));
        assert_eq!(buttons.cell_size, (16, 16));
        assert_eq!(buttons.source_rect(4), (64, 0, 16, 16));
        assert_eq!(
            slider_size(0, 0, true, Some(bar), Some(thumb), Some(buttons)),
            SliderSize {
                width: 150,
                height: 16
            }
        );
    }

    #[test]
    fn gauge_bar_uses_barsize_and_clips_to_the_value() {
        assert_eq!(gauge_cell_len(300, 150), 150);
        assert_eq!(
            gauge_fill_span(150, gauge_fraction(0.0, 644.0, 218.0), false),
            (0, 51)
        );
        assert_eq!(gauge_fill_span(150, 1.0, false), (0, 150));
        assert_eq!(glyph_cell(2, 132, 12, 18), Some((24, 0)));
        assert_eq!(caption_align_shift(2, 36, 36), 0);
        assert_eq!(caption_align_shift(2, 400, 36), 364);
        assert_eq!(
            cg_caption_places("12", "0123456789", 12, 18, 120, 18, 0, 0),
            vec![(12, 0, 0), (24, 0, 12)]
        );
        assert_eq!(
            cg_caption_places("12", "0123456789", 12, 18, 120, 18, 48, 2),
            vec![(12, 0, 24), (24, 0, 36)]
        );
    }

    #[test]
    fn supports_vertical_sprite_sheets_and_explicit_dimensions() {
        let bar = SliderPart::new(Some((6, 300)), 2, false).unwrap();
        let thumb = SliderPart::new(Some((16, 39)), 3, false).unwrap();
        let buttons = SliderPart::new(Some((16, 96)), 6, false).unwrap();
        assert_eq!(bar.cell_size, (6, 150));
        assert_eq!(thumb.cell_size, (16, 13));
        assert_eq!(buttons.cell_size, (16, 16));
        assert_eq!(buttons.source_rect(4), (0, 64, 16, 16));
        assert_eq!(
            slider_size(120, 200, false, Some(bar), Some(thumb), Some(buttons)),
            SliderSize {
                width: 120,
                height: 200
            }
        );
    }

    #[test]
    fn hit_box_covers_a_thumb_taller_than_the_bar() {
        let bar = SliderPart::new(Some((300, 6)), 2, true).unwrap();
        let thumb = SliderPart::new(Some((39, 16)), 3, true).unwrap();
        let buttons = SliderPart::new(Some((96, 16)), 6, true).unwrap();
        let laid_out = slider_size(300, 6, true, Some(bar), Some(thumb), Some(buttons));
        assert_eq!(laid_out.height, 6);
        assert_eq!(
            slider_hit_size(laid_out, true, [bar, thumb, buttons]),
            SliderSize {
                width: 300,
                height: 16
            }
        );
    }
}

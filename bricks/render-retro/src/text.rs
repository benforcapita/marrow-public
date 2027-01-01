//! Lays text out on the screen, one quad for each character.

use eng_assets::{FIRST_CHARACTER, Font, LAST_CHARACTER};

use crate::DrawText;
use crate::flat::Quad;
use crate::requests::Found;

/// By layer, then in the order of arrival.
pub fn lay<'a>(texts: &[(&DrawText, Found<'a, Font>)]) -> Vec<Quad<'a>> {
    let mut texts: Vec<_> = texts.iter().collect();
    texts.sort_by_key(|(ask, _)| ask.layer);
    let mut quads = Vec::new();
    for (ask, Found { item, id, image }) in texts {
        let mut top = ask.y;
        for line in ask.text.lines() {
            let mut left = ask.x;
            for character in line.chars() {
                let known = (FIRST_CHARACTER..=LAST_CHARACTER).contains(&character);
                let cell = if known { character } else { '?' } as u32 - FIRST_CHARACTER as u32;
                quads.push(Quad {
                    image: id,
                    pixels: image,
                    from: (
                        cell % item.columns * item.cell_width,
                        cell / item.columns * item.cell_height,
                    ),
                    size: (item.cell_width, item.cell_height),
                    to: (left, top),
                    flip: false,
                    tint: ask.color as u32,
                });
                left = left.saturating_add(i64::from(item.cell_width));
            }
            top = top.saturating_add(i64::from(item.cell_height));
        }
    }
    quads
}

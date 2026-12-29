//! Yapfast port: everything drawn inside [`with_opacity`] is drawn that
//! much see-through: a popup, a page or a tile coming and going. Each piece
//! is faded by itself, so no copy of the window is made for it.
use std::cell::Cell;

use crate::core::{Background, Color, renderer};

thread_local! {
    static OPACITY: Cell<f32> = const { Cell::new(1.0) };
}

/// Draws with `draw`, everything in it `by` as opaque as it would be; one
/// inside another fades by both.
pub fn with_opacity<R>(by: f32, draw: impl FnOnce() -> R) -> R {
    let outer = OPACITY.get();
    OPACITY.set(outer * by.clamp(0.0, 1.0));
    let drawn = draw();
    OPACITY.set(outer);
    drawn
}

pub(crate) fn opacity() -> f32 {
    OPACITY.get()
}

pub(crate) fn color(color: Color) -> Color {
    color.scale_alpha(opacity())
}

pub(crate) fn quad(
    mut quad: renderer::Quad,
    background: Background,
) -> (renderer::Quad, Background) {
    let by = opacity();
    if by >= 1.0 {
        return (quad, background);
    }
    quad.border.color = quad.border.color.scale_alpha(by);
    quad.shadow.color = quad.shadow.color.scale_alpha(by);
    (quad, background.scale_alpha(by))
}

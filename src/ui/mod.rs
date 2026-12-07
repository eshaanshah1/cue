//! Cue's surfaces, drawn as Studio's Cue page draws them (`apps/studio/src/pages/cue.rs`), from
//! studio-ui's tokens and components only: the menu-bar pill, the popover, the alert and the
//! card. Each takes the state and a palette and returns an `El`; `windows.rs` puts them in
//! windows and `snapshot.rs` on a desk.

pub mod alert;
pub mod bar;
pub mod card;
pub mod popover;

use rune::{Color, El, Icon, LineCap, Shape, canvas, el, text};
use studio_ui::color::Colors;
use studio_ui::icons;
use studio_ui::text as ty;

use crate::meeting::Meeting;

pub fn icon(i: &'static Icon, color: Color) -> El {
    icons::balanced(i, icons::SIZE, color)
}

/// A meeting's calendar colour: one of the six category tokens.
pub fn hue(c: &Colors, m: &Meeting) -> Color {
    c.categories[m.category % c.categories.len()]
}

/// A countdown ring: `done` of the way round, from the top, clockwise, over a faint full circle.
pub fn ring(size: f32, width: f32, done: f32, color: Color) -> El {
    let r = (size - width) / 2.0;
    let arc = |from: f32, to: f32| {
        let n = 64;
        (0..=n)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / n as f32) * std::f32::consts::TAU - std::f32::consts::FRAC_PI_2;
                [size / 2.0 + r * a.cos(), size / 2.0 + r * a.sin()]
            })
            .collect::<Vec<_>>()
    };
    let done = done.clamp(0.0, 1.0);
    let mut shape = Shape::new().stroke_with(arc(0.0, 1.0), true, width, LineCap::Round, color.alpha(0.25));
    if done > 0.0 {
        shape = shape.stroke_with(arc(0.0, done), false, width, LineCap::Round, color);
    }
    canvas(shape).size(size, size)
}

/// "·" between details.
pub fn dot(c: &Colors) -> El {
    text("·").font(ty::small()).color(c.text_faint)
}

/// A thin rule across a panel.
pub fn divider(c: &Colors) -> El {
    el().w_full().h(1.0).fill(c.border)
}

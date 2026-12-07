//! Cue's surfaces, drawn as Studio's Cue page draws them (`apps/studio/src/pages/cue.rs`), from
//! studio-ui's tokens and components only: the menu-bar pill, the popover, the alert and the
//! card. Each takes the state and a palette and returns an `El`; `windows.rs` puts them in
//! windows and `snapshot.rs` on a desk.
//!
//! The popover's other screens (details, edit, New event with Find a time, moving a meeting,
//! the permission ask) have no approved design yet: they're built from the nearest existing
//! pieces, waiting on a design pass.

pub mod alert;
pub mod bar;
pub mod card;
pub mod compose;
pub mod detail;
pub mod edit;
pub mod moving;
pub mod people;
pub mod permission;
pub mod popover;
#[cfg(test)]
mod tests;

use rune::{Color, Cursor, El, Icon, LineCap, Shape, Tx, canvas, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Chip, Kind};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::space;

use crate::app::Cue;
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

/// A pressable value that opens a menu: the date, the time, a guest. studio-ui's chip; the
/// menu is native, since a list of times is longer than the popover.
pub fn chip(c: &Colors, key: &str, i: Option<&'static Icon>, label: &str) -> El {
    let mut b = Chip::new(key.to_owned(), label.to_owned());
    if let Some(i) = i {
        b = b.icon(i);
    }
    b.build(c)
}

/// One row of chips of a kind, pulled left by a chip's inset so its icon lines up with the text
/// above.
pub fn chip_row() -> El {
    row().w_full().flex_wrap().center_y().gap(space::s0_5()).ml(-space::s2())
}

/// "‹ Today" back to the day, and a "…" menu when there is one.
pub fn top_bar(c: &Colors, back: &str, more: Option<fn(&mut Cue, &mut Tx)>) -> El {
    let mut bar = row().w_full().center_y().child(Button::new("cue/back", back.to_owned()).icon(&icons::ARROW_LEFT).kind(Kind::Ghost).build(c).on_press(|s: &mut Cue| {
        s.back();
    }));
    bar = bar.child(el().grow(1.0));
    if let Some(more) = more {
        bar = bar.child(Button::new("cue/more", "More").icon(&icons::MORE).icon_only().kind(Kind::Ghost).build(c).on_press_tx(more));
    }
    bar
}

/// The calendar's colour and name.
pub fn calendar_label(c: &Colors, m: &Meeting) -> El {
    row()
        .gap(space::s1_5())
        .center_y()
        .child(el().size(8.0, 8.0).radius(4.0).fill(hue(c, m)))
        .child(text(m.calendar_name.clone()).font(ty::small()).color(c.text_muted).single_line())
}

/// A row that reads as a link: an icon and words, pressable.
pub fn link_row(c: &Colors, key: &str, i: &'static Icon, label: &str) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .h(28.0)
        .gap(space::s1_5())
        .center_y()
        .cursor(Cursor::Pointer)
        .child(icon(i, c.text_muted))
        .child(text(label.to_owned()).font(ty::small_strong()).color(c.text))
}

/// "Back" to the day says which day the meeting is on.
pub fn back_label(m: &Meeting, now: crate::clock::Time) -> &'static str {
    match crate::compose::relative_day(m.start, now).as_str() {
        "Today" => "Today",
        "Tomorrow" => "Tomorrow",
        _ => "Back",
    }
}

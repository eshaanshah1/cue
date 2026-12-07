//! The alert, a minute before a call: a countdown ring, the title, one line of details, and
//! Join, "In 1 min" and Dismiss. Esc or a click outside shrinks it to the card.
//!
//! Studio draws the panel at half size (640 × 400); on screen it's zoomed to about 80% of the
//! display, up to twice that, over the scrim.

use rune::{Cx, El, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{dot, hue, ring};
use crate::app::Cue;
use crate::clock;
use crate::meeting::Meeting;

/// The panel at the size Studio draws it.
pub const SIZE: (f32, f32) = (640.0, 400.0);

/// How much to zoom the panel on a screen `w` × `h` points: 80% across or 88% down, at most 2×.
pub fn zoom_for(w: f32, h: f32) -> f32 {
    (0.8 * w / SIZE.0).min(0.88 * h / SIZE.1).clamp(1.0, 2.0)
}

/// The full-screen window's view: the scrim (a press on it minimizes) with the panel centred.
pub fn screen(s: &Cue, c: &Colors, cx: &mut Cx<Cue>, screen: (f32, f32)) -> El {
    cx.zoom(zoom_for(screen.0, screen.1));
    let body = match s.alerting() {
        Some(m) => panel(c, m, s.now).on_press(|_: &mut Cue| {}),
        None => el(),
    };
    col().w_full().h_full().center().fill(c.scrim).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.minimize(tx)).child(body)
}

/// The panel itself. Before the start the ring shows the minute that's left.
pub fn panel(c: &Colors, m: &Meeting, now: clock::Time) -> El {
    let left = clock::secs(now, m.start);
    let (count, done) = if left > 0.0 { (clock::countdown(left), (left / 60.0) as f32) } else { ("Now".to_owned(), 1.0) };
    let mut details = row().gap(space::s2()).center_y().child(text(clock::range_short(m.start, m.end)).font(ty::small()).color(c.text_muted));
    if let Some(link) = &m.link {
        details = details.child(dot(c)).child(text(link.service.clone()).font(ty::small()).color(c.text_muted));
        if let Some(code) = link.codes.first() {
            details = details.child(text(code.value.clone()).font(ty::mono()).color(c.text_faint));
        }
    }
    if let Some(room) = &m.room {
        details = details.child(dot(c)).child(text(room.clone()).font(ty::small()).color(c.text_muted).single_line());
    }
    let key = m.key();
    let mut actions = row().gap(space::s2());
    if m.link.is_some() {
        actions = actions.child(Button::new("cue/alert/join", "Join").icon(&icons::VIDEO).kind(Kind::Primary).build(c).on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.join(&key, tx)));
    }
    actions = actions
        .child(Button::new("cue/alert/later", "In 1 min").kind(Kind::Ghost).build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.snooze(tx)))
        .child(Button::new("cue/alert/dismiss", "Dismiss").kind(Kind::Ghost).build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.dismiss(tx)));
    let center = col()
        .w_full()
        .grow(1.0)
        .center()
        .gap(space::s2())
        .child(el().size(112.0, 112.0).center().child(ring(112.0, 2.0, done, c.caret).absolute(0.0, 0.0)).child(text(count).font(ty::title()).color(c.text)))
        .child(el().h(space::s4()))
        .child(text(m.title.clone()).font(ty::title()).color(c.text).max_lines(2))
        .child(details)
        .child(el().h(space::s6()))
        .child(actions);
    let calendar = row().gap(space::s1_5()).center_y().child(el().size(6.0, 6.0).radius(3.0).fill(hue(c, m)));
    let calendar = if m.calendar_name.is_empty() { calendar } else { calendar.child(text(m.calendar_name.clone()).font(ty::small()).color(c.text_faint)) };
    col()
        .key("cue/alert")
        .size(SIZE.0, SIZE.1)
        .padding(space::s5())
        .radius(radius::xl())
        .fill(c.surface)
        .border(1.0, c.border)
        .shadow(8.0, 24.0, c.shadow)
        .child(row().w_full().center_y().child(calendar).child(el().grow(1.0)).child(text("esc").font(ty::small()).color(c.text_faint)))
        .child(center)
}

//! The minimized alert: a card floating in a corner until you join. A ring counts down to the
//! start, then round the meeting; a press on it brings the full alert back, and drag moves it.

use rune::{Cursor, El, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{icon, ring};
use crate::app::Cue;
use crate::clock;
use crate::flow::WRAP_UP_MINUTES;
use crate::meeting::Meeting;

/// The card's width, in points.
pub const WIDTH: f32 = 380.0;

/// The card for `m` at `now`; `next` is the meeting after it today. The ring shows the minute
/// left before the start, then how much of the meeting has gone.
pub fn view(c: &Colors, m: &Meeting, next: Option<&Meeting>, now: clock::Time) -> El {
    let to_start = clock::secs(now, m.start);
    let service = m.link.as_ref().map(|l| format!(" · {}", l.service)).unwrap_or_default();
    let (status, lead, line, done) = if to_start > 0.0 {
        (format!("Starts in {}", clock::countdown(to_start)), icon(&icons::VIDEO, c.caret), format!("{}{service}", clock::range(m.start, m.end)), (to_start / 60.0) as f32)
    } else {
        let left = clock::minutes(clock::secs(now, m.end));
        let elapsed = (clock::secs(m.start, now) / clock::secs(m.start, m.end).max(1.0)) as f32;
        let status = if left <= WRAP_UP_MINUTES { format!("Ends in {left} min") } else { format!("Started · {left} min left") };
        let line = match next {
            Some(n) => format!("Next: {} at {}", n.title, clock::time(n.start)),
            None => format!("{}{service}", clock::range(m.start, m.end)),
        };
        (status, text(format!("{left}m")).font(ty::small_strong()).color(c.text), line, elapsed)
    };
    let key = m.key();
    let about = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::s0_5())
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut Cue, tx: &mut Tx| s.expand(tx))
        .child(text(status).font(ty::small_strong()).color(c.caret))
        .child(text(m.title.clone()).font(ty::body_strong()).color(c.text).single_line().truncate())
        .child(text(line).font(ty::small()).color(c.text_muted).single_line().truncate());
    let mut card = row()
        .key("cue/card")
        .w(WIDTH)
        .padding(space::s3())
        .gap(space::s3())
        .center_y()
        .radius(radius::xl())
        .fill(c.surface)
        .border(1.0, c.border)
        .hover_group_pointer()
        .window_drag()
        .child(el().size(40.0, 40.0).center().child(ring(40.0, 3.0, done, c.caret).absolute(0.0, 0.0)).child(lead))
        .child(about)
        // Dismiss shows on hover: the card stays as quiet as Studio draws it otherwise.
        .child(Button::new("cue/card/dismiss", "Dismiss").icon(&icons::CLOSE).icon_only().kind(Kind::Ghost).build(c).group_opacity(0.0, 1.0).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.dismiss(tx)));
    if m.link.is_some() {
        card = card.child(Button::new("cue/card/join", "Join").kind(Kind::Primary).build(c).on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.join(&key, tx)));
    }
    card
}

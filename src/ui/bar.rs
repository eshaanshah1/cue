//! The menu-bar item: a pill naming the next meeting, counting down as it nears, and taking the
//! accent when it's close (within ten minutes, the call to join, a meeting's last three).

use rune::{Color, El, row, text};
use studio_ui::color::Colors;
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{icon, ring};
use crate::flow::{Bar, SOON_MINUTES, WRAP_UP_MINUTES};

/// The menu bar's height for the pill, in points.
pub const HEIGHT: f32 = 22.0;

/// What leads the pill's label.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lead {
    Calendar,
    Video,
    /// A countdown ring, this far round.
    Ring(f32),
}

/// One state of the item: its label, what leads it, and whether it takes the accent.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub label: String,
    pub lead: Lead,
    pub live: bool,
}

/// The pill for a bar state; `None` when there's nothing more today (just the calendar mark).
pub fn pill_for(bar: &Bar) -> Option<Pill> {
    Some(match bar {
        Bar::Idle => return None,
        Bar::Later(m) => Pill { label: format!("{} at {}", m.short_title(), crate::clock::time(m.start)), lead: Lead::Calendar, live: false },
        Bar::Soon(m, mins) => Pill {
            label: format!("{} in {mins}m", m.short_title()),
            // Closes over the last half hour.
            lead: Lead::Ring((1.0 - *mins as f32 / 30.0).clamp(0.0, 1.0)),
            live: *mins <= SOON_MINUTES,
        },
        Bar::Join(m) => Pill { label: format!("Join {}", m.short_title()), lead: Lead::Video, live: true },
        Bar::During { meeting, left, elapsed, next } => Pill {
            label: match next {
                Some(n) => format!("{left}m left · then {}", n.short_title()),
                None => format!("{} · {left}m left", meeting.short_title()),
            },
            lead: Lead::Ring(*elapsed),
            live: *left <= WRAP_UP_MINUTES,
        },
    })
}

/// The pill as the Studio page draws it: the `selected` fill with text, or the accent.
pub fn pill(c: &Colors, p: &Pill) -> El {
    let (fill, ink) = if p.live { (c.accent, c.on_accent) } else { (c.selected, c.text) };
    drawn(p, fill, ink, if p.lead == Lead::Calendar { c.text_muted } else { ink })
}

/// The pill in `fill` and `ink`: [`pill`]'s colours, or a menu-bar template's (ink in black, the
/// fill as a faint black that macOS tints with the menu bar).
pub fn drawn(p: &Pill, fill: Color, ink: Color, lead_ink: Color) -> El {
    let lead = match p.lead {
        Lead::Calendar => icon(&icons::CALENDAR, lead_ink),
        Lead::Video => icon(&icons::VIDEO, ink),
        Lead::Ring(done) => ring(12.0, 1.5, done, ink),
    };
    row()
        .key("pill")
        .h(HEIGHT)
        .px(space::s2())
        .gap(space::s1_5())
        .center_y()
        .radius(radius::sm())
        .fill(fill)
        .child(lead)
        .child(text(p.label.clone()).font(ty::small_strong()).color(ink).single_line())
}

/// The pill in a strip like the menu bar's, as Studio shows the states side by side.
pub fn strip(c: &Colors, p: Option<&Pill>) -> El {
    let item = match p {
        Some(p) => pill(c, p),
        None => row().h(HEIGHT).px(space::s1()).center_y().child(icon(&icons::CALENDAR, c.text_muted)),
    };
    row().w(300.0).h(28.0).px(space::s2()).justify_end().center_y().fill(c.surface).border(1.0, c.border).radius(radius::sm()).child(item)
}

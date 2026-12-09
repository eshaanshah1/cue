//! The menu-bar item: a pill naming the next meeting, counting down as it nears. It turns hot
//! when one is about to start (within ten minutes, the call to join) and white while one is on.

use rune::{Color, El, oklch, row, text};
use studio_ui::color::Colors;
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{icon, ring};
use crate::flow::{Bar, SOON_MINUTES};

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

/// How loud the pill is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tone {
    /// Later today: solid slate with white ink, readable on any wallpaper but well under the others.
    Quiet,
    /// About to start, or its call to join: the Studio's `hot`.
    Hot,
    /// On now: solid white (the text colour) with dark ink.
    Now,
}

/// One state of the item: its label, what leads it, and how loud it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Pill {
    pub label: String,
    pub lead: Lead,
    pub tone: Tone,
}

/// The pill for a bar state; `None` when there's nothing more today (just the calendar mark).
pub fn pill_for(bar: &Bar) -> Option<Pill> {
    Some(match bar {
        Bar::Idle => return None,
        Bar::Later(m) => Pill { label: format!("{} at {}", m.short_title(), crate::clock::time(m.start)), lead: Lead::Calendar, tone: Tone::Quiet },
        Bar::Soon(m, mins) => Pill {
            label: format!("{} in {mins}m", m.short_title()),
            // Closes over the last half hour.
            lead: Lead::Ring((1.0 - *mins as f32 / 30.0).clamp(0.0, 1.0)),
            tone: if *mins <= SOON_MINUTES { Tone::Hot } else { Tone::Quiet },
        },
        Bar::Join(m) => Pill { label: format!("Join {}", m.short_title()), lead: Lead::Video, tone: Tone::Hot },
        Bar::During { meeting, left, elapsed, next } => Pill {
            label: match next {
                Some(n) => format!("{left}m left · then {}", n.short_title()),
                None => format!("{} · {left}m left", meeting.short_title()),
            },
            lead: Lead::Ring(*elapsed),
            tone: Tone::Now,
        },
    })
}

/// The pill as the Studio page draws it: slate, `hot`, or the text colour as a solid fill.
pub fn pill(c: &Colors, p: &Pill) -> El {
    let (fill, ink) = colors(c, p.tone);
    drawn(p, fill, ink, ink)
}

/// A tone's fill and ink.
pub fn colors(c: &Colors, tone: Tone) -> (Color, Color) {
    match tone {
        Tone::Quiet => (oklch(0.45, 0.015, 262.0), Color::WHITE),
        Tone::Hot => (c.hot, c.background),
        Tone::Now => (c.text, c.background),
    }
}

/// The pill in `fill` and `ink`.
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

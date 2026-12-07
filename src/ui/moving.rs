//! The ribbon (today as one lane, as Studio's Cue page draws it) and dragging a meeting along it
//! to a new time. While one moves, guests' busy time shows under it (a lane each for up to four,
//! else where everyone's free), and the hero says the new time and who can't make it; let go and
//! it asks to Move (yours) or Propose (anyone else's). studio-ui's Timeline has no dragging, so
//! the handles sit over its blocks here. The move screen needs a design pass.

use chrono::Duration;
use rune::{Cursor, Drag, El, Phase, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Block, BlockStyle, Button, Kind, Lane, Timeline};
use studio_ui::text as ty;
use studio_ui::space;

use super::hue;
use super::popover::INNER;
use crate::app::Cue;
use crate::clock::{self, Time};
use crate::flow::Day;
use crate::meeting::Meeting;
use crate::moving::Moving;

/// The Timeline's lane heights and the room it keeps above them for the now line.
const ONE: f32 = 16.0;
const EACH: f32 = 12.0;
const NOW_ROOM: f32 = 18.0;
/// How far the pointer goes before a press becomes a drag.
const SLOP: f32 = 3.0;

/// Today from 8 to 19 (wider when the day is), with now marked; while a meeting moves, its new
/// time and the guests' busy time.
pub fn ribbon(s: &Cue, c: &Colors, day: &Day) -> El {
    let today = day.today();
    let from = today.iter().map(|m| clock::hours(m.start).floor()).fold(8.0_f32, f32::min);
    let to = today.iter().map(|m| if clock::same_day(m.start, m.end) { clock::hours(m.end).ceil() } else { 24.0 }).fold(19.0_f32, f32::max);
    let midnight = clock::start_of_day(day.now);
    let hours = |t: Time| (clock::secs(midnight, t) as f32 / 3600.0).clamp(0.0, 24.0);
    let mv = s.moving.as_ref().filter(|mv| clock::same_day(mv.meeting.start, day.now));
    let mut blocks = Vec::new();
    for m in &today {
        if mv.is_some_and(|mv| mv.meeting.key() == m.key()) {
            continue;
        }
        blocks.push(Block::new(hours(m.start), hours(m.end), hue(c, m)));
    }
    if let Some(mv) = mv {
        blocks.push(Block::new(hours(mv.meeting.start), hours(mv.meeting.end), hue(c, &mv.meeting)).style(BlockStyle::Ghost));
        blocks.push(Block::new(hours(mv.start), hours(mv.end()), hue(c, &mv.meeting)));
    }
    let mut t = Timeline::new("cue/ribbon", from, to, INNER).lane(Lane::new(blocks));
    let mut caption = None;
    if let Some(mv) = mv {
        let busy = |email: &str| s.busy_of(email, mv.day());
        let guests = mv.guests();
        if mv.shows_lanes() {
            for (i, g) in guests.iter().enumerate() {
                let color = super::people::color(c, g, i);
                let lane = mv.blocks(g, &busy).unwrap_or_default().into_iter().map(|(a, b)| Block::new(hours(a), hours(b), color).style(BlockStyle::Busy)).collect();
                t = t.lane(Lane::new(lane));
            }
            caption = Some(format!("Under yours: {}", guests.iter().map(|g| g.short_name()).collect::<Vec<_>>().join(", ")));
        } else if !guests.is_empty() && mv.known(&busy) {
            let free = crate::compose::free_ranges(&mv.others_busy(&busy), mv.day(), from, to, day.now, 0);
            t = t.free(free.into_iter().map(|(a, b)| (hours(a), hours(b))).collect());
            caption = Some("Marked below: when everyone’s free".to_owned());
        }
        t = t.pick(hours(mv.start), hours(mv.end()));
    }
    let now = clock::hours(day.now);
    let shows_now = (from..=to).contains(&now);
    if shows_now {
        t = t.now(now);
    }
    let lanes = if mv.is_some_and(Moving::shows_lanes) { 1 + mv.map_or(0, |m| m.guests().len()) } else { 1 };
    let lane_h = if lanes > 1 { EACH } else { ONE };
    let top = if shows_now { NOW_ROOM } else { 0.0 };
    let x = |h: f32| (h - from) / (to - from) * INNER;
    let mut out = el().w(INNER).child(t.build(c));
    // A handle over each of today's meetings: pressed, its details; dragged, a new time.
    for m in &today {
        let at = match mv.filter(|mv| mv.meeting.key() == m.key()) {
            Some(mv) => mv.start,
            None => m.start,
        };
        let length = m.end - m.start;
        let (a, b) = (x(hours(at)), x(hours(at + length)));
        out = out.child(handle(s, m, at, (from, to)).absolute(a, top).size((b - a).max(6.0), lane_h));
    }
    match caption {
        Some(words) => col().gap(space::s1()).child(out).child(text(words).font(ty::small()).color(c.text_faint).single_line().truncate()),
        None => out,
    }
}

fn handle(s: &Cue, m: &Meeting, at: Time, (from, to): (f32, f32)) -> El {
    let movable = s.can_move(m);
    let key = m.key();
    let meeting = m.clone();
    el().key(format!("cue/ribbon/handle/{key}"))
        .role("button")
        .label(m.title.clone())
        .cursor(if movable { if s.grab.is_some() { Cursor::Grabbing } else { Cursor::Grab } } else { Cursor::Pointer })
        .on_drag(move |s: &mut Cue, d: &mut Drag, _: &mut Tx| match d.phase {
            Phase::Down => s.grab = Some((key.clone(), at)),
            Phase::Move => {
                if !movable || d.dx.abs() <= SLOP {
                    return;
                }
                let Some((_, from_start)) = s.grab.clone() else { return };
                if s.moving.as_ref().is_none_or(|mv| mv.meeting.key() != key) {
                    s.moving = Some(Moving::new(meeting.clone()));
                }
                let now = s.now;
                if let Some(mv) = s.moving.as_mut() {
                    mv.dropped = false;
                    let shift = Duration::seconds((d.dx / INNER * (to - from) * 3600.0) as i64);
                    mv.slide(from_start + shift, from, to, now);
                }
            }
            Phase::Up => {
                s.grab = None;
                if d.dx.abs() <= SLOP {
                    if s.moving.is_none() {
                        s.open_detail(&key);
                    }
                    return;
                }
                if let Some(mv) = s.moving.as_mut().filter(|mv| mv.meeting.key() == key) {
                    if mv.start == mv.meeting.start {
                        s.moving = None;
                    } else {
                        mv.dropped = true;
                    }
                }
            }
        })
}

/// In the hero's place while a meeting moves: the new time, the meeting, who can't make it, and
/// once it's dropped, Cancel and Move (or Propose).
pub fn hero(s: &Cue, c: &Colors, mv: &Moving) -> El {
    let busy = |email: &str| s.busy_of(email, mv.day());
    let mut head = row()
        .w_full()
        .gap(space::s3())
        .center_y()
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(space::s0_5())
                .child(text(mv.title()).font(ty::small_strong()).color(c.caret).single_line())
                .child(text(mv.meeting.title.clone()).font(ty::heading()).color(c.text).single_line().truncate()),
        );
    if mv.dropped {
        let label = match (mv.saving, mv.is_own()) {
            (true, true) => "Moving…",
            (true, false) => "Sending…",
            (false, true) => "Move",
            (false, false) => "Propose",
        };
        head = head
            .child(Button::new("cue/move/cancel", "Cancel").build(c).on_press(|s: &mut Cue| s.moving = None))
            .child(Button::new("cue/move/commit", label).kind(Kind::Primary).build(c).on_press(|s: &mut Cue| s.commit_move()));
    }
    let conflicts = mv.conflicts(&s.meetings, &busy);
    let words = mv.status(&s.meetings, &busy);
    let mut out = col().w_full().gap(space::s1()).child(head).child(text(words).font(ty::small()).color(if mv.error.is_some() { c.text } else { c.text_muted }).wrap());
    let suggestions = if mv.dropped && !conflicts.is_empty() && mv.error.is_none() { mv.suggestions(&s.meetings, &busy, s.now) } else { Vec::new() };
    if !suggestions.is_empty() {
        let mut r = row().gap(space::s1_5()).center_y().child(text("Try").font(ty::small()).color(c.text_muted));
        for t in suggestions {
            r = r.child(Button::new(format!("cue/move/slot/{}", t.timestamp()), clock::time(t)).kind(Kind::Ghost).build(c).on_press(move |s: &mut Cue| {
                if let Some(mv) = s.moving.as_mut() {
                    mv.pick(t);
                }
            }));
        }
        out = out.child(r);
    }
    out
}

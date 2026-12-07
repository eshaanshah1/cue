//! New event: one line of text ("Sync with Priya tomorrow at 3pm"), chips for what it was read
//! as, Find a time (everyone's day side by side, as Studio's Cue page draws it), a hint saying
//! who's free, and Create (⌘↩). Needs a design pass, apart from Find a time's timeline.

use chrono::{Duration, Timelike};
use rune::{Cursor, Drag, El, MagnifyEvent, Phase, PopupItem, PopupMenu, Tx, WheelEvent, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Block, BlockStyle, Button, Kind, Lane, Look, Timeline, input};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::space;

use super::{chip, divider, hue};
use crate::app::Cue;
use crate::clock::{self, Time};
use crate::compose::{Compose, FROM, Plan, TO, relative_day};
use crate::people::{self, Person};

/// The width of Find a time's lane labels (studio-ui's Timeline sets aside this much).
const LABEL: f32 = 48.0;
/// The Timeline's lane heights and the room it keeps above them for the now line.
const ONE: f32 = 16.0;
const EACH: f32 = 12.0;
const NOW_ROOM: f32 = 18.0;
/// The narrowest a zoom goes, in hours.
const MIN_SPAN: f32 = 0.5;

pub fn view(s: &Cue, c: &Colors, draft: &Compose) -> El {
    let plan = s.plan(draft);
    let field = input(c, "cue/compose/text", &draft.text, "Sync with Priya tomorrow at 3pm", Look::Sunk, |f| {
        f.on_edit(|s: &mut Cue| &mut s.compose.as_mut().expect("composing").text).on_submit(|s: &mut Cue, _: &mut Tx| s.create())
    });
    let caption = match plan.people.as_slice() {
        [] => "Your day".to_owned(),
        [p] => format!("Your day and {}’s", p.first_name()),
        _ => "Everyone’s free where it’s marked below".to_owned(),
    };
    col()
        .w_full()
        .gap(space::s3())
        .child(field)
        .child(chips(s, c, draft, &plan))
        .child(
            col()
                .w_full()
                .gap(space::s1_5())
                .child(row().w_full().center_y().child(text(plan.day.format("%A").to_string()).font(ty::small_strong()).color(c.text_muted)).child(el().grow(1.0)).child(text(caption).font(ty::small()).color(c.text_faint)))
                .child(find_a_time(s, c, draft, &plan)),
        )
        .child(hint(c, &plan))
        .child(divider(c))
        .child(footer(c, draft, &plan))
}

fn chips(s: &Cue, c: &Colors, draft: &Compose, plan: &Plan) -> El {
    let time = match (plan.start, plan.end()) {
        (Some(a), Some(b)) => clock::range_short(a, b),
        _ => format!("{} min", plan.minutes),
    };
    let mut r = row()
        .w_full()
        .flex_wrap()
        .gap(space::s1_5())
        .child(chip(c, "cue/compose/day", Some(&icons::CALENDAR), &relative_day(plan.day, s.now)).on_press_tx(day_menu))
        .child(chip(c, "cue/compose/time", Some(&icons::TIME), &time).on_press_tx(time_menu));
    for (i, p) in plan.people.iter().enumerate() {
        let key = format!("cue/compose/person/{i}");
        let anchor = key.clone();
        let person = p.clone();
        r = r.child(chip(c, &key, None, &p.display()).on_press_tx(move |s: &mut Cue, tx: &mut Tx| person_menu(s, tx, &anchor, &person)));
    }
    r = r.child(chip(c, "cue/compose/meet", Some(&icons::VIDEO), if draft.meet { "Google Meet" } else { "No video call" }).on_press(|s: &mut Cue| {
        if let Some(c) = s.compose.as_mut() {
            c.meet = !c.meet;
        }
    }));
    let writable = s.writable_calendars();
    if writable.len() > 1 {
        let id = draft.calendar_id.clone().unwrap_or_else(|| s.primary_calendar_id());
        let name = writable.iter().find(|cal| cal.id == id).map_or("Calendar".to_owned(), |cal| cal.name().to_owned());
        r = r.child(chip(c, "cue/compose/calendar", Some(&icons::CALENDAR), &name).on_press_tx(calendar_menu));
    }
    let have: Vec<String> = plan.people.iter().map(|p| p.email.to_lowercase()).collect();
    if s.contacts().iter().any(|p| !have.contains(&p.email.to_lowercase())) {
        r = r.child(Button::new("cue/compose/add", "Add person").icon(&icons::ADD).kind(Kind::Ghost).build(c).on_press_tx(add_menu));
    }
    r
}

/// Everyone's day side by side: your meetings, guests' busy time hatched, when everyone's free
/// marked under the lanes (with three or more), and the slot outlined. Pinch or ⌘-scroll to zoom,
/// swipe or drag to scroll, click to pick a time.
fn find_a_time(s: &Cue, c: &Colors, draft: &Compose, plan: &Plan) -> El {
    let width = super::popover::INNER;
    let today = clock::same_day(plan.day, s.now);
    let hours = |t: Time| clock::secs(plan.day, t) as f32 / 3600.0;
    let mine: Vec<Block> = if clock::same_day(plan.day, s.now) || clock::same_day(plan.day, clock::add_days(s.now, 1)) {
        s.meetings.iter().filter(|m| clock::same_day(m.start, plan.day)).map(|m| Block::new(hours(m.start), hours(m.end), hue(c, m))).collect()
    } else {
        plan.busy[0].iter().flat_map(|f| f.busy.iter()).map(|(a, b)| Block::new(hours(*a), hours(*b), c.categories[3])).collect()
    };
    let mut t = Timeline::new("cue/find", FROM, TO, width).lane(Lane::new(mine).label("You"));
    for (i, p) in plan.people.iter().enumerate() {
        let color = super::people::color(c, p, i);
        let blocks = plan.busy[i + 1].iter().filter(|f| !f.unavailable).flat_map(|f| f.busy.iter()).map(|(a, b)| Block::new(hours(*a), hours(*b), color).style(BlockStyle::Busy)).collect();
        let shared = plan.busy[i + 1].as_ref().is_none_or(|f| !f.unavailable);
        t = t.lane(Lane::new(blocks).label(if shared { p.first_name() } else { format!("{} ?", p.first_name()) }));
    }
    if plan.lanes.len() > 2 {
        t = t.free(plan.free(FROM, TO, s.now).iter().map(|(a, b)| (hours(*a), hours(*b))).collect());
    }
    if let (Some(a), Some(b)) = (plan.start, plan.end()) {
        t = t.pick(hours(a), hours(b));
    }
    if today {
        t = t.now(clock::hours(s.now));
    }
    let (va, vb) = draft.view.unwrap_or((FROM, TO));
    let timeline = t.view(va, vb).overview(true).build_zoomable(c, |s: &mut Cue, a, b| set_view(s, a, b));
    // Over the lanes: the Timeline's own scrolling and zooming, and a click to pick a time.
    let lanes = plan.lanes.len();
    let lane_h = if lanes > 1 { EACH } else { ONE };
    let area_h = if today { NOW_ROOM } else { 0.0 } + lanes as f32 * (lane_h + space::S1) - space::S1;
    let track = width - LABEL;
    let day = plan.day;
    let picker = el()
        .key("cue/compose/picker")
        .absolute(LABEL, 0.0)
        .size(track, area_h)
        .cursor(Cursor::Pointer)
        .on_drag(move |s: &mut Cue, d: &mut Drag, _| {
            if d.phase == Phase::Down {
                d.data = va;
            }
            let span = vb - va;
            if d.phase == Phase::Up && d.dx.abs() <= 3.0 {
                let h = va + d.start_x / track * span;
                let quarter = (h * 4.0).floor() / 4.0;
                if let Some(c) = s.compose.as_mut() {
                    c.start = Some(day + Duration::minutes((quarter * 60.0).round() as i64));
                }
            } else if d.dx.abs() > 3.0 {
                let a = d.data - d.dx / track * span;
                set_view(s, a, a + span);
            }
        })
        .on_wheel(move |s: &mut Cue, w: WheelEvent, _| {
            let span = vb - va;
            if w.mods.cmd {
                zoom(s, (va, vb), w.x / track, (1.0 + w.dy / 200.0).max(0.2));
                true
            } else if w.dx.abs() > w.dy.abs() {
                let a = va - w.dx / track * span;
                set_view(s, a, a + span);
                true
            } else {
                false
            }
        })
        .on_magnify(move |s: &mut Cue, m: MagnifyEvent, _| {
            zoom(s, (va, vb), m.x / track, 1.0 + m.delta);
            true
        });
    el().w(width).child(timeline).child(picker)
}

fn set_view(s: &mut Cue, a: f32, b: f32) {
    let span = (b - a).clamp(MIN_SPAN, TO - FROM);
    let a = a.clamp(FROM, TO - span);
    if let Some(c) = s.compose.as_mut() {
        c.view = Some((a, a + span));
    }
}

/// Zooms by `factor` around the point `at` of the way across.
fn zoom(s: &mut Cue, (va, vb): (f32, f32), at: f32, factor: f32) {
    let span = vb - va;
    let pivot = va + at * span;
    let next = (span / factor).clamp(MIN_SPAN, TO - FROM);
    let a = pivot - at * next;
    set_view(s, a, a + next);
}

/// Who's free: names nobody matched, a day with no room, a clash and the nearest free times, or
/// that the time works.
fn hint(c: &Colors, plan: &Plan) -> El {
    let line = |t: String| text(t).font(ty::small()).color(c.text_muted);
    let mut r = row().w_full().min_h(24.0).gap(space::s1_5()).center_y().flex_wrap();
    if let Some(name) = plan.parsed.unknown.first() {
        return r.child(line(format!("Couldn’t find {name}. Type their email.")));
    }
    let Some(start) = plan.start else {
        return r.child(line(format!("Nobody’s free for {} min that day. Try another day.", plan.minutes)));
    };
    if !plan.conflicts.is_empty() {
        let others: Vec<String> = plan.conflicts.iter().filter(|n| *n != "You").cloned().collect();
        let who = if others.is_empty() {
            "You’re busy then. Try".to_owned()
        } else if others.len() == 1 {
            format!("{}’s busy then. Try", others[0])
        } else {
            format!("{} are busy then. Try", people::list(&others))
        };
        r = r.child(line(who));
        for t in plan.suggestions.iter().take(2) {
            r = r.child(slot(c, *t, start));
        }
        return r;
    }
    if plan.people.len() >= 2 {
        r = r.child(line("Everyone’s free at".into()));
        for t in plan.suggestions.iter().take(2) {
            r = r.child(slot(c, *t, start));
        }
        return r;
    }
    r.child(line(match plan.people.first() {
        Some(p) => format!("{} is free then", p.first_name()),
        None => "You’re free then".into(),
    }))
}

/// A suggested start: pressed, it's the time.
fn slot(c: &Colors, t: Time, chosen: Time) -> El {
    Button::new(format!("cue/compose/slot/{}", t.timestamp()), clock::time(t)).kind(if t == chosen { Kind::Primary } else { Kind::Ghost }).build(c).on_press(move |s: &mut Cue| {
        if let Some(c) = s.compose.as_mut() {
            c.start = Some(t);
        }
    })
}

fn footer(c: &Colors, draft: &Compose, plan: &Plan) -> El {
    let note = match (&draft.error, plan.people.as_slice()) {
        (Some(e), _) => e.clone(),
        (None, []) => "Only on your calendar".into(),
        (None, people) => format!("Invites {} by email", crate::people::names(people)),
    };
    let ok = plan.can_create(draft.saving);
    let mut create = Button::new("cue/compose/create", if draft.saving { "Creating…" } else { "Create ⌘↩" }).kind(Kind::Primary).build(c);
    create = if ok { create.on_press(|s: &mut Cue| s.create()) } else { create.opacity(0.5) };
    row()
        .w_full()
        .gap(space::s2())
        .center_y()
        .child(text(note).font(ty::small()).color(if draft.error.is_some() { c.text } else { c.text_faint }).grow(1.0).min_w(0.0).wrap().max_lines(2))
        .child(Button::new("cue/compose/cancel", "Cancel").build(c).on_press(|s: &mut Cue| s.cancel_compose()))
        .child(create)
}

/// Today and the next six days.
fn day_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(draft) = &s.compose else { return };
    let plan = s.plan(draft);
    let today = clock::start_of_day(s.now);
    let mut menu = PopupMenu::new();
    for i in 0..7 {
        let d = clock::add_days(today, i);
        menu = menu.item(PopupItem::new(i.to_string(), relative_day(d, s.now)).checked(clock::same_day(d, plan.day)));
    }
    let start = plan.start;
    super::people::menu(s, tx, "cue/compose/day", menu, move |s, id, _| {
        let (Ok(i), Some(c)) = (id.parse::<i64>(), s.compose.as_mut()) else { return };
        let d = clock::add_days(today, i);
        match start {
            Some(t) => c.start = Some(d + Duration::minutes((t.hour() * 60 + t.minute()) as i64)),
            None => c.day = Some(d),
        }
        c.view = None;
    });
}

/// Lengths, then the suggested starts.
fn time_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(draft) = &s.compose else { return };
    let plan = s.plan(draft);
    let mut menu = PopupMenu::new();
    for m in [20, 30, 45, 60, 90] {
        let label = match m {
            60 => "1 hour".to_owned(),
            90 => "1.5 hours".to_owned(),
            m => format!("{m} min"),
        };
        menu = menu.item(PopupItem::new(format!("m{m}"), label).checked(plan.minutes == m));
    }
    if !plan.suggestions.is_empty() {
        menu = menu.separator();
    }
    for t in &plan.suggestions {
        menu = menu.item(PopupItem::new(format!("t{}", t.timestamp()), format!("Start at {}", clock::time(*t))));
    }
    let suggestions = plan.suggestions.clone();
    super::people::menu(s, tx, "cue/compose/time", menu, move |s, id, _| {
        let Some(c) = s.compose.as_mut() else { return };
        if let Some(m) = id.strip_prefix('m').and_then(|m| m.parse().ok()) {
            c.minutes = Some(m);
        } else if let Some(t) = id.strip_prefix('t').and_then(|t| t.parse::<i64>().ok()).and_then(|t| suggestions.iter().find(|s| s.timestamp() == t)) {
            c.start = Some(*t);
        }
    });
}

fn person_menu(s: &mut Cue, tx: &mut Tx, anchor: &str, p: &Person) {
    let menu = PopupMenu::new().item(PopupItem::new("email", p.email.clone()).enabled(false)).item(PopupItem::new("remove", format!("Remove {}", p.first_name())));
    let email = p.email.to_lowercase();
    super::people::menu(s, tx, anchor, menu, move |s, id, _| {
        if id == "remove"
            && let Some(c) = s.compose.as_mut()
        {
            c.removed.insert(email);
        }
    });
}

fn calendar_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(draft) = &s.compose else { return };
    let current = draft.calendar_id.clone().unwrap_or_else(|| s.primary_calendar_id());
    let calendars: Vec<(String, String)> = s.writable_calendars().iter().map(|c| (c.id.clone(), c.name().to_owned())).collect();
    let mut menu = PopupMenu::new();
    for (i, (id, name)) in calendars.iter().enumerate() {
        menu = menu.item(PopupItem::new(i.to_string(), name.clone()).checked(*id == current));
    }
    super::people::menu(s, tx, "cue/compose/calendar", menu, move |s, id, _| {
        if let (Some((cal, _)), Some(c)) = (id.parse::<usize>().ok().and_then(|i| calendars.get(i)), s.compose.as_mut()) {
            c.calendar_id = Some(cal.clone());
        }
    });
}

/// Up to twelve contacts not on the invite yet.
fn add_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(draft) = &s.compose else { return };
    let plan = s.plan(draft);
    let have: Vec<String> = plan.people.iter().map(|p| p.email.to_lowercase()).collect();
    let options: Vec<Person> = s.contacts().into_iter().filter(|p| !have.contains(&p.email.to_lowercase())).take(12).collect();
    let mut menu = PopupMenu::new();
    for (i, p) in options.iter().enumerate() {
        menu = menu.item(PopupItem::new(i.to_string(), p.name.as_ref().map_or(p.email.clone(), |n| format!("{n}  ({})", p.email))));
    }
    super::people::menu(s, tx, "cue/compose/add", menu, move |s, id, _| {
        let (Some(p), Some(c)) = (id.parse::<usize>().ok().and_then(|i| options.get(i)), s.compose.as_mut()) else { return };
        c.removed.remove(&p.email.to_lowercase());
        c.extra.push(p.clone());
    });
}

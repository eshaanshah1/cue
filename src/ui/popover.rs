//! The popover under the menu-bar item: the next meeting and its Join, the day as a ribbon,
//! what's later today and tomorrow, and a footer to make an event, open the calendar and reach
//! the settings. Before there's anything to show: the Google sign-in, or macOS Calendar access.

use rune::{Cursor, El, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind, Lane, Timeline, Block};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{divider, hue, icon};
use crate::app::{Cue, Gate};
use crate::clock;
use crate::flow::{self, Day};
use crate::meeting::Meeting;
use crate::settings::Source;

/// The popover's width, in points.
pub const WIDTH: f32 = 340.0;
const INNER: f32 = WIDTH - 2.0 * studio_ui::space::S4;

/// The popover's panel; the window draws its corners and shadow.
pub fn view(s: &Cue, c: &Colors) -> El {
    let mut panel = col().key("cue/popover").w(WIDTH).padding(space::s4()).gap(space::s3()).radius(radius::xl()).fill(c.surface).border(1.0, c.border);
    panel = match &s.gate {
        Gate::Open => day(s, c, panel),
        gate => panel.child(gated(s, c, gate)),
    };
    panel.child(divider(c)).child(footer(s, c))
}

fn day(s: &Cue, c: &Colors, mut panel: El) -> El {
    let day = s.day();
    if let Some(live) = day.live_behind_hero() {
        panel = panel.child(group(c, "Now", &[live]));
    }
    panel = match day.hero() {
        Some(m) => panel.child(hero(c, m, s.now)),
        None => panel.child(
            col()
                .gap(space::s0_5())
                .child(text(if s.meetings.is_empty() && !s.loaded { "Loading your calendar" } else { "No more meetings today" }).font(ty::heading()).color(c.text))
                .child(text(if s.offline { "Offline. Trying again in a minute." } else { "Enjoy the quiet." }).font(ty::small()).color(c.text_muted)),
        ),
    };
    panel = panel.child(ribbon(c, &day));
    let later = day.later_today();
    if !later.is_empty() {
        panel = panel.child(group(c, "Later today", &later));
    }
    let tomorrow = day.tomorrow();
    if !tomorrow.is_empty() {
        panel = panel.child(group(c, "Tomorrow", &tomorrow));
    }
    panel
}

fn hero(c: &Colors, m: &Meeting, now: clock::Time) -> El {
    let key = m.key();
    let mut when = row().gap(space::s3()).child(meta(c, &icons::TIME, &clock::range(m.start, m.end)));
    if let Some(link) = &m.link {
        when = when.child(meta(c, &icons::VIDEO, &link.service));
    }
    let mut about = col()
        .grow(1.0)
        .min_w(0.0)
        .gap(space::s0_5())
        .child(text(flow::relative(m, now)).font(ty::small_strong()).color(c.caret))
        .child(text(m.title.clone()).font(ty::heading()).color(c.text).max_lines(2).cursor(Cursor::Pointer).on_press_tx({
            let key = key.clone();
            move |s: &mut Cue, tx: &mut Tx| s.open_meeting(&key, tx)
        }))
        .child(when);
    if let Some(room) = &m.room {
        about = about.child(meta(c, &icons::LOCATION, room));
    }
    let mut head = row().w_full().gap(space::s3()).items_start().child(about);
    if m.link.is_some() {
        head = head.child(Button::new("cue/join", "Join").icon(&icons::VIDEO).kind(Kind::Primary).build(c).on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.join(&key, tx)));
    }
    head
}

fn meta(c: &Colors, i: &'static rune::Icon, label: &str) -> El {
    row().gap(space::s1()).center_y().child(icons::balanced(i, 12.0, c.text_muted)).child(text(label.to_owned()).font(ty::small()).color(c.text_muted).single_line())
}

/// Today from 8 to 19 (wider when the day is), as one lane, with now marked.
fn ribbon(c: &Colors, day: &Day) -> El {
    let today = day.today();
    let from = today.iter().map(|m| clock::hours(m.start).floor()).fold(8.0_f32, f32::min);
    let to = today.iter().map(|m| if clock::same_day(m.start, m.end) { clock::hours(m.end).ceil() } else { 24.0 }).fold(19.0_f32, f32::max);
    let blocks = today
        .iter()
        .map(|m| {
            let end = if clock::same_day(m.start, m.end) { clock::hours(m.end) } else { 24.0 };
            Block::new(clock::hours(m.start), end, hue(c, m))
        })
        .collect();
    let mut t = Timeline::new("cue/ribbon", from, to, INNER).lane(Lane::new(blocks));
    let now = clock::hours(day.now);
    if (from..=to).contains(&now) {
        t = t.now(now);
    }
    t.build(c)
}

fn group(c: &Colors, name: &str, meetings: &[&Meeting]) -> El {
    let mut g = col().w_full().gap(space::s0_5()).child(text(name.to_owned()).font(ty::small_strong()).color(c.text_muted));
    for m in meetings {
        let key = m.key();
        let open = key.clone();
        let call = if m.link.is_some() {
            el().key(format!("cue/row/{key}/join"))
                .role("button")
                .label("Join")
                .cursor(Cursor::Pointer)
                .child(icon(&icons::VIDEO, c.text_faint))
                .on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.join(&key, tx))
        } else {
            el()
        };
        g = g.child(
            row()
                .key(format!("cue/row/{open}"))
                .w_full()
                .h(26.0)
                .gap(space::s3())
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.open_meeting(&open, tx))
                .child(el().size(3.0, 14.0).radius(1.5).fill(hue(c, m)))
                .child(text(clock::time(m.start)).font(ty::small()).color(c.text_muted).w(64.0))
                .child(text(m.title.clone()).font(ty::body()).color(c.text).grow(1.0).min_w(0.0).single_line().truncate())
                .child(call),
        );
    }
    g
}

fn footer(s: &Cue, c: &Colors) -> El {
    let mut f = row().w_full().center_y();
    if s.gate == Gate::Open {
        f = f.child(
            row()
                .key("cue/new")
                .role("button")
                .label("New event")
                .gap(space::s1_5())
                .center_y()
                .cursor(Cursor::Pointer)
                .on_press_tx(|s: &mut Cue, tx: &mut Tx| s.new_event(tx))
                .child(icon(&icons::ADD, c.text))
                .child(text("New event").font(ty::small_strong()).color(c.text))
                .child(text("⌘N").font(ty::small()).color(c.text_faint)),
        );
    }
    f.child(el().grow(1.0)).child(
        row()
            .gap(space::s3())
            .child(tool(c, "cue/calendar", if s.source == Source::Google { "Open Google Calendar" } else { "Open Calendar" }, &icons::CALENDAR).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.open_calendar(tx)))
            .child(tool(c, "cue/gear", "Settings", &icons::SETTINGS).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.gear(tx))),
    )
}

fn tool(c: &Colors, key: &str, label: &str, i: &'static rune::Icon) -> El {
    el().key(key).role("button").label(label.to_owned()).cursor(Cursor::Pointer).child(icon(i, c.text_muted))
}

/// The sign-in or calendar-access screen in place of the day.
fn gated(s: &Cue, c: &Colors, gate: &Gate) -> El {
    let (title, note): (&str, String) = match gate {
        Gate::Open => unreachable!("the day shows when open"),
        Gate::SigningIn => ("Finish signing in in your browser", "Cue asks Google for access to your calendar.".into()),
        Gate::Google => ("Connect Google Calendar", "Cue reads your calendar. Events stay on this Mac.".into()),
        Gate::Expired => ("Sign in to Google again", "Your Google sign-in expired. Your meetings come back as soon as you sign in.".into()),
        Gate::Failed(why) => ("Connect Google Calendar", why.clone()),
        Gate::NoClient => ("Google sign-in isn't set up", "This build has no google-oauth.json. Use macOS Calendar, or rebuild with it beside Cargo.toml.".into()),
        Gate::MacosWaiting => ("Waiting for calendar access", "Allow Cue under Privacy & Security, Calendars.".into()),
        Gate::MacosDenied => ("Cue can't see your calendars", "Allow Cue under Privacy & Security, Calendars. Google and Outlook calendars show up once they're added in Internet Accounts.".into()),
    };
    let failed = matches!(gate, Gate::Failed(_));
    let mut actions = row().gap(space::s2());
    match gate {
        Gate::SigningIn => actions = actions.child(Button::new("cue/cancel", "Cancel").build(c).on_press(|s: &mut Cue| s.cancel_sign_in())),
        Gate::Google | Gate::Expired | Gate::Failed(_) => {
            actions = actions
                .child(Button::new("cue/sign-in", "Sign in with Google").kind(Kind::Primary).build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.sign_in(tx)))
                .child(Button::new("cue/use-macos", "Use macOS Calendar").build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.set_source(Source::Macos, tx)));
        }
        Gate::NoClient => actions = actions.child(Button::new("cue/use-macos", "Use macOS Calendar").build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.set_source(Source::Macos, tx))),
        Gate::MacosDenied => actions = actions.child(Button::new("cue/privacy", "Open Privacy Settings").build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| s.open_privacy(tx))),
        Gate::MacosWaiting | Gate::Open => {}
    }
    let _ = s;
    col()
        .w_full()
        .gap(space::s0_5())
        .child(text(title).font(ty::heading()).color(c.text))
        // No status colours: a failure reads in the text colour rather than red.
        .child(text(note).font(ty::small()).color(if failed { c.text } else { c.text_muted }).w(INNER).wrap())
        .child(el().h(space::s2()))
        .child(actions)
}

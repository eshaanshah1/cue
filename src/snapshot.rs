//! `Cue --snapshot <dir>`: every surface as PNGs, dark and light, on the demo meetings, to check
//! against Studio's Cue page without a screen recording. Each is a headless Rune render of one
//! scene (`Cue --snap out.png --scene popover --theme dark`), drawn on a desk; the menu-bar
//! item's own images (what macOS is handed) are written straight from this process.

use std::path::Path;

use rune::{Cx, El, TextEdit, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::text as ty;
use studio_ui::space;

use crate::app::{Cue, Gate, Route};
use crate::clock;
use crate::compose::Compose;
use crate::demo;
use crate::flow::{Day, Flow};
use crate::google::auth::Scopes;
use crate::meeting::Meeting;
use crate::moving::Moving;
use crate::ui::{self, bar};

/// What the primary window draws in a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Desk {
    Popover,
    /// The menu-bar item's states, each in a strip like the menu bar.
    MenuBar,
    /// The alert on a 1440 × 900 screen.
    Alert,
    /// The card: before the start, during, and near the end.
    Card,
}

/// Times the menu-bar desk shows, as the Swift app's snapshots did.
const BAR_TIMES: [&str; 9] = ["07:00", "09:50", "10:24", "10:29:30", "10:37", "10:43", "16:56", "16:59:30", "21:00"];
/// Times the card desk shows.
const CARD_TIMES: [&str; 3] = ["10:29:18", "10:37", "10:43"];
/// The alert desk's screen, in points.
const SCREEN: (f32, f32) = (1440.0, 900.0);

type Scene = fn(&mut Cue);

/// The scenes `--scene` takes.
pub const SCENES: &[(&str, Scene)] = &[
    ("popover", |s| at(s, "10:18", Desk::Popover)),
    ("popover-backtoback", |s| at(s, "16:52", Desk::Popover)),
    ("popover-signin", |s| {
        at(s, "10:18", Desk::Popover);
        s.gate = Gate::Google;
    }),
    ("popover-macos", |s| {
        at(s, "10:18", Desk::Popover);
        s.source = crate::settings::Source::Macos;
        s.gate = Gate::MacosDenied;
    }),
    ("menubar", |s| at(s, "10:18", Desk::MenuBar)),
    ("alert", |s| alert(s, "10:29:18")),
    ("alert-zoom", |s| alert(s, "10:59:18")),
    ("card", |s| at(s, "10:29:18", Desk::Card)),
    ("compose-conflict", |s| compose(s, "Design sync with Priya tomorrow at 3pm")),
    ("compose-ok", |s| compose(s, "Design sync with Priya tomorrow at 4pm")),
    ("compose-unknown", |s| compose(s, "Sync with Sanket today at 6.30")),
    ("findtime", |s| compose(s, "Sync with Priya and Rahul tomorrow 45m")),
    ("detail", |s| {
        at(s, "10:18", Desk::Popover);
        s.route = Route::Detail(one_on_one(s).key());
    }),
    ("detail-invite", |s| {
        at(s, "10:18", Desk::Popover);
        let key = s.meetings.iter().find(|m| m.title == "Private Cloud design review").map(Meeting::key).unwrap_or_default();
        if let Some(m) = s.meetings.iter_mut().find(|m| m.key() == key) {
            m.self_status = Some("tentative".into());
            for p in m.people.iter_mut().filter(|p| p.is_self) {
                p.status = Some("tentative".into());
            }
            if let Some(p) = m.people.iter_mut().find(|p| p.email.starts_with("sara")) {
                p.email = "mobile-platform@browserstack.com".into();
                p.name = None;
                p.is_group = true;
            }
        }
        s.route = Route::Detail(key);
    }),
    ("edit", |s| {
        at(s, "10:18", Desk::Popover);
        let key = one_on_one(s).key();
        if let Some(m) = s.meetings.iter_mut().find(|m| m.key() == key) {
            m.is_organizer = true;
        }
        s.edit(&key);
    }),
    ("move-strip", |s| moving(s, "AI Harness sync", "12:15", false, None)),
    ("move-strip-drop", |s| moving(s, "AI Harness sync", "13:30", true, None)),
    ("move-lanes", |s| moving(s, "AI Harness sync", "11:45", false, Some(&["rahul", "priya", "aman", "neha"]))),
    ("move-propose", |s| {
        at(s, "10:18", Desk::Popover);
        if let Some(m) = s.meetings.iter_mut().find(|m| m.title == "Private Cloud design review") {
            m.can_modify = false;
            m.is_organizer = false;
        }
        moving_at(s, "Private Cloud design review", "12:00", true);
    }),
    ("permission", |s| {
        at(s, "10:18", Desk::Popover);
        s.store.scopes = Scopes("https://www.googleapis.com/auth/calendar.events https://www.googleapis.com/auth/calendar.readonly email".into());
        s.route = Route::Permission;
    }),
];

/// Each scene's window size, in points.
const SIZES: &[(&str, (u32, u32))] = &[
    ("popover", (420, 600)),
    ("popover-backtoback", (420, 600)),
    ("popover-signin", (420, 320)),
    ("popover-macos", (420, 320)),
    ("menubar", (420, 520)),
    ("alert", (1440, 900)),
    ("alert-zoom", (1440, 900)),
    ("card", (460, 330)),
    ("compose-conflict", (420, 560)),
    ("compose-ok", (420, 560)),
    ("compose-unknown", (420, 560)),
    ("findtime", (420, 560)),
    ("detail", (420, 600)),
    ("detail-invite", (420, 720)),
    ("edit", (420, 560)),
    ("move-strip", (420, 600)),
    ("move-strip-drop", (420, 600)),
    ("move-lanes", (420, 640)),
    ("move-propose", (420, 600)),
    ("permission", (420, 400)),
];

fn at(s: &mut Cue, time: &str, desk: Desk) {
    clock::set_demo(time);
    s.demo = true;
    s.now = clock::now();
    s.meetings = demo::meetings(s.now);
    s.loaded = true;
    s.gate = Gate::Open;
    s.flow = Flow::default();
    s.desk = Some(desk);
}

/// New event with `text` typed.
fn compose(s: &mut Cue, text: &str) {
    at(s, "10:18", Desk::Popover);
    s.compose = Some(Compose { text: TextEdit::new(text), ..Compose::default() });
    s.route = Route::Compose;
}

fn one_on_one(s: &Cue) -> Meeting {
    s.meetings.iter().find(|m| m.title == "1:1 with Rahul").cloned().expect("the demo's 1:1")
}

/// A meeting dragged to `to` (dropped or still held), with only the guests named in `keep`.
fn moving(s: &mut Cue, title: &str, to: &str, dropped: bool, keep: Option<&[&str]>) {
    at(s, "10:18", Desk::Popover);
    if let Some(keep) = keep
        && let Some(m) = s.meetings.iter_mut().find(|m| m.title == title)
    {
        m.people.retain(|p| p.is_self || keep.iter().any(|k| p.email.starts_with(k)));
    }
    moving_at(s, title, to, dropped);
}

fn moving_at(s: &mut Cue, title: &str, to: &str, dropped: bool) {
    let Some(m) = s.meetings.iter().find(|m| m.title == title).cloned() else { return };
    let mut mv = Moving::new(m);
    mv.pick(demo::today_at(s.now, to));
    mv.dropped = dropped;
    s.moving = Some(mv);
}

/// The alert for the call starting next.
fn alert(s: &mut Cue, time: &str) {
    at(s, time, Desk::Alert);
    let next = s.meetings.iter().find(|m| m.start > s.now && m.link.is_some()).cloned();
    if let Some(m) = next {
        s.flow.present(&m);
    }
}

/// The desk a scene draws.
pub fn desk(s: &Cue, c: &Colors, cx: &mut Cx<Cue>, desk: Desk) -> El {
    let content = match desk {
        Desk::Popover => ui::popover::view(s, c).shadow(8.0, 24.0, c.shadow),
        Desk::MenuBar => menu_bar(s, c),
        Desk::Alert => return el().w_full().h_full().fill(c.background).child(ui::alert::screen(s, c, cx, SCREEN)),
        Desk::Card => cards(s, c),
    };
    col().w_full().h_full().fill(c.background).padding(space::s10()).items_center().child(content)
}

fn menu_bar(s: &Cue, c: &Colors) -> El {
    let mut strips = col().gap(space::s2());
    for t in BAR_TIMES {
        let now = demo::today_at(s.now, t);
        let flow = Flow::default();
        let day = Day { meetings: &s.meetings, now, flow: &flow };
        strips = strips.child(
            row()
                .gap(space::s3())
                .center_y()
                .child(text(t.to_owned()).font(ty::small()).color(c.text_faint).w(56.0))
                .child(bar::strip(c, bar::pill_for(&day.bar()).as_ref())),
        );
    }
    strips
}

fn cards(s: &Cue, c: &Colors) -> El {
    let mut list = col().gap(space::s4());
    let flow = Flow::default();
    for t in CARD_TIMES {
        let now = demo::today_at(s.now, t);
        let day = Day { meetings: &s.meetings, now, flow: &flow };
        // The 10:30 standup, as the Studio page shows it.
        if let Some(m) = s.meetings.iter().find(|m| m.title == "Mobile platform standup") {
            list = list.child(el().key(format!("card/{t}")).child(ui::card::view(c, m, day.after(m), now).shadow(8.0, 24.0, c.shadow)));
        }
    }
    list
}

/// Renders every scene in both appearances into `dir`, and the menu-bar item's images. Returns
/// the process exit code.
pub fn run(dir: Option<&str>) -> i32 {
    let Some(dir) = dir else {
        eprintln!("usage: Cue --snapshot <dir>");
        return 2;
    };
    if !cfg!(any(debug_assertions, feature = "snapshot")) {
        eprintln!("--snapshot renders through Rune's headless tooling: use a debug build, or build with --features snapshot");
        return 2;
    }
    let out = Path::new(dir);
    if std::fs::create_dir_all(out).is_err() {
        eprintln!("can't write to {}", out.display());
        return 1;
    }
    let Ok(exe) = std::env::current_exe() else { return 1 };
    let mut failed = 0;
    for theme in ["dark", "light"] {
        for (scene, (w, h)) in SIZES {
            let png = out.join(format!("{scene}-{theme}.png"));
            let status = std::process::Command::new(&exe)
                .arg("--snap")
                .arg(&png)
                .args(["--scene", scene, "--theme", theme, "--size", &format!("{w}x{h}"), "--scale", "2", "--settle"])
                .status();
            match status {
                Ok(s) if s.success() => println!("{}", png.display()),
                other => {
                    failed += 1;
                    eprintln!("{scene} ({theme}) failed: {other:?}");
                }
            }
        }
    }
    failed += item_images(out);
    i32::from(failed > 0)
}

/// The menu-bar item's images for each of the menu-bar desk's times, as macOS gets them.
fn item_images(out: &Path) -> i32 {
    let mut failed = 0;
    let today = clock::now();
    let meetings = demo::meetings(today);
    let flow = Flow::default();
    for t in BAR_TIMES {
        let day = Day { meetings: &meetings, now: demo::today_at(today, t), flow: &flow };
        let Some(pill) = bar::pill_for(&day.bar()) else { continue };
        let png = out.join(format!("item-{}.png", t.replace(':', "")));
        match crate::tray::render(&pill).map(|(w, h, rgba)| rune::render::write_png(&png, w, h, &rgba)) {
            Some(Ok(())) => println!("{}", png.display()),
            other => {
                failed += 1;
                eprintln!("menu-bar item at {t} failed: {:?}", other.map(|r| r.err()));
            }
        }
    }
    failed
}

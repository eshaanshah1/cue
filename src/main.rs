//! Cue: a menu-bar calendar for macOS. The item names your next meeting and counts down to it;
//! its popover shows the day; a minute before a call a reminder fills the screen, and Join opens
//! the call. Reads Google Calendar (a browser sign-in) or macOS Calendar.
//!
//! - `Cue --demo [hh:mm[:ss]] [--show popover|alert|card]`: the demo day at a pretend time
//!   (10:18 by default); links print instead of opening.
//! - `Cue --snapshot <dir>`: every surface as PNGs, dark and light, on the demo day.

mod app;
mod clock;
mod compose;
mod demo;
mod eventkit;
mod flow;
mod google;
mod meeting;
mod moving;
mod people;
mod settings;
mod snapshot;
mod store;
mod sync;
mod tray;
mod ui;
mod windows;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rune::{App, AppHandle, AppSpec, PowerEvent};

use app::Cue;

/// What `--show` opens on launch in demo mode.
#[derive(Clone, Copy, PartialEq)]
enum Show {
    Nothing,
    Popover,
    Alert,
    Card,
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let after = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).filter(|v| !v.starts_with("--")).cloned();
    if args.iter().any(|a| a == "--snapshot") {
        std::process::exit(snapshot::run(after("--snapshot").as_deref()));
    }
    // A snapshot's own render (`--snap`, from Rune's tooling) runs on the demo day too.
    let snap = args.iter().any(|a| a == "--snap");
    let demo = snap || args.iter().any(|a| a == "--demo");
    if demo && !snap {
        let time = after("--demo").unwrap_or_else(|| "10:18".into());
        if !clock::set_demo(&time) {
            eprintln!("Cue: --demo takes a time like 10:18 or 10:29:30");
            std::process::exit(2);
        }
    }
    let show = match after("--show").as_deref() {
        Some("popover") => Show::Popover,
        Some("alert" | "overlay") => Show::Alert,
        Some("card") => Show::Card,
        Some(other) => {
            eprintln!("Cue: --show takes popover, alert or card, not {other}");
            std::process::exit(2);
        }
        None => Show::Nothing,
    };

    let spec = AppSpec::<Cue> {
        scenes: snapshot::SCENES,
        fonts: studio_ui::text::FONTS,
        families: studio_ui::text::FAMILIES,
        on_key: Some(windows::popover_key),
        ..AppSpec::new("Cue", (ui::popover::WIDTH, 480.0), || unreachable!("App::init makes Cue"), windows::primary)
    };
    let mut app = App::new(spec)
        .accessory()
        .keep_running()
        .configured_options(windows::popover_options())
        .on_focus(windows::popover_focus)
        .on_power(|s, event, _| {
            if let PowerEvent::DidWake { .. } = event {
                s.refresh_if_stale(true);
            }
        });
    if !snap {
        app = app.fit_content_height();
    }
    let handle = app.handle();
    let launch = handle.clone();
    let ready = handle.clone();
    let app = app.init(move || Cue::new(demo, Some(launch))).on_ready(move |window| {
        windows::set_popover(window);
        ready.update(move |s, tx| {
            s.start();
            s.read_login();
            s.settle(tx);
            match show {
                Show::Popover => s.show_popover(),
                Show::Alert | Show::Card => {
                    let next = s.meetings.iter().find(|m| m.end > s.now && m.link.is_some()).cloned();
                    if let Some(m) = next {
                        s.flow.present(&m);
                        if show == Show::Card {
                            s.flow.minimize();
                        }
                        s.sync_windows(tx);
                    }
                }
                Show::Nothing => {}
            }
        })
    });
    if !rune::is_headless() {
        tray::install(handle.clone());
        ticker(handle);
    }
    app.run();
}

/// Ticks Cue on every second of the wall clock, for the countdowns and the alert flow.
fn ticker(app: AppHandle<Cue>) {
    std::thread::spawn(move || {
        loop {
            let ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.subsec_millis());
            std::thread::sleep(Duration::from_millis(u64::from(1000 - ms) + 5));
            app.update_if(|s, tx| s.tick(tx));
        }
    });
}

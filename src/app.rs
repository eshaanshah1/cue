//! Cue's state and what the user can do: join, open, snooze, dismiss, minimize; the settings
//! menu; and the tick that keeps the clock, the alert flow, the windows and the menu bar current.
//! Loading meetings is `sync.rs`; windows are `windows.rs`.

use std::time::Instant;

use rune::{AppHandle, PopupItem, PopupMenu, Tx};

use crate::clock::{self, Time};
use crate::flow::{Day, Flow, Showing};
use crate::meeting::{self, CallKind, Meeting};
use crate::settings::{self, Settings, Source};
use crate::snapshot::Desk;
use crate::sync::Sync;

/// What the popover shows in place of the day, while there's nothing to read yet.
#[derive(Clone, Debug, PartialEq)]
pub enum Gate {
    /// The day (or "Loading" until the first read lands).
    Open,
    /// Waiting on the browser sign-in.
    SigningIn,
    /// Not signed in to Google.
    Google,
    /// The Google sign-in expired.
    Expired,
    /// Sign-in or reading failed before anything loaded.
    Failed(String),
    /// No `google-oauth.json` in this build.
    NoClient,
    /// macOS is asking for calendar access.
    MacosWaiting,
    /// macOS calendar access was refused.
    MacosDenied,
}

/// The popover's window state.
#[derive(Default)]
pub struct Popover {
    pub open: bool,
    /// The settings menu is up (focus leaving for it doesn't close the popover).
    pub menu: bool,
    /// When it last opened or closed: a click on the item that closes it by taking focus
    /// shouldn't open it again straight away.
    pub toggled: Option<Instant>,
}

pub struct Cue {
    /// Demo meetings at a pretend time; links print instead of opening.
    pub demo: bool,
    pub now: Time,
    pub meetings: Vec<Meeting>,
    /// The first read has landed.
    pub loaded: bool,
    /// The last read failed for want of a network.
    pub offline: bool,
    pub flow: Flow,
    pub settings: Settings,
    pub source: Source,
    pub alerts: bool,
    pub login: bool,
    pub gate: Gate,
    pub account: Option<String>,
    pub sync: Sync,
    pub popover: Popover,
    /// The alert has had keyboard focus since it opened.
    pub alert_focused: bool,
    /// A snapshot scene: the primary window draws this desk instead of the popover.
    pub desk: Option<Desk>,
    pub app: Option<AppHandle<Cue>>,
}

impl Cue {
    pub fn new(demo: bool, app: Option<AppHandle<Cue>>) -> Cue {
        let settings = if demo { Settings::scratch() } else { Settings::open() };
        let now = clock::now();
        Cue {
            demo,
            now,
            meetings: if demo { crate::demo::meetings(now) } else { Vec::new() },
            loaded: demo,
            offline: false,
            flow: Flow::default(),
            source: settings.source(),
            alerts: settings.alerts(),
            settings,
            login: false,
            gate: Gate::Open,
            account: None,
            sync: Sync::default(),
            popover: Popover::default(),
            alert_focused: false,
            desk: None,
            app,
        }
    }

    pub fn day(&self) -> Day<'_> {
        Day { meetings: &self.meetings, now: self.now, flow: &self.flow }
    }

    pub fn find(&self, key: &str) -> Option<&Meeting> {
        self.meetings.iter().find(|m| m.key() == key)
    }

    /// The meeting the alert or the card is for.
    pub fn alerting(&self) -> Option<&Meeting> {
        self.flow.showing.key().and_then(|k| self.find(k))
    }

    /// Once a second: the clock, polling, the alert flow, the windows, the menu bar. Returns
    /// whether anything on screen may have changed.
    pub fn tick(&mut self, tx: &mut Tx) -> bool {
        let before = self.now;
        self.now = clock::now();
        if !self.demo {
            self.poll(before);
        }
        self.settle(tx);
        self.popover.open || self.flow.showing != Showing::Nothing || self.desk.is_some()
    }

    /// After anything changes: bring the alert up or down, and the windows and item with it.
    pub fn settle(&mut self, tx: &mut Tx) {
        self.flow.evaluate(&self.meetings, self.now, self.alerts);
        self.sync_windows(tx);
        crate::tray::sync(self);
    }

    pub fn join(&mut self, key: &str, tx: &mut Tx) {
        let Some(m) = self.find(key).cloned() else { return };
        self.flow.joined(&m);
        if let Some(link) = &m.link {
            self.open_call(link.kind(), &link.url, tx);
        }
        self.hide_popover();
        self.settle(tx);
    }

    /// Zoom links open in the Zoom app when it's there, the browser otherwise.
    fn open_call(&self, kind: CallKind, url: &str, tx: &mut Tx) {
        if self.demo {
            println!("Cue demo: would join {url}");
            return;
        }
        if kind == CallKind::Zoom
            && let Some(native) = meeting::zoom_native(url)
        {
            let web = url.to_owned();
            if tx.open_app_url_then(&native, move |_: &mut Cue, opened, tx| {
                if opened.is_err() {
                    let _ = tx.open_url(&web);
                }
            }).is_ok()
            {
                return;
            }
        }
        if let Err(e) = tx.open_url(url) {
            eprintln!("Cue: can't open the call link: {e}");
        }
    }

    /// The meeting in its calendar: Google's event page, or Calendar.app.
    pub fn open_meeting(&mut self, key: &str, tx: &mut Tx) {
        let Some(m) = self.find(key) else { return };
        let url = match &m.web_url {
            Some(u) => u.clone(),
            None if self.source == Source::Macos => format!("ical://ekevent/{}?method=show&options=more", enc(&m.id)),
            None => return,
        };
        self.open_link(&url, tx);
        self.hide_popover();
    }

    /// Phase 1 makes events in the calendar itself: Google's editor, or Calendar.app.
    pub fn new_event(&mut self, tx: &mut Tx) {
        match self.source {
            Source::Google => self.open_link("https://calendar.google.com/calendar/r/eventedit", tx),
            Source::Macos => self.open_calendar_app(tx),
        }
        self.hide_popover();
    }

    pub fn open_calendar(&mut self, tx: &mut Tx) {
        match self.source {
            Source::Google => self.open_link("https://calendar.google.com/calendar/r/day", tx),
            Source::Macos => self.open_calendar_app(tx),
        }
        self.hide_popover();
    }

    fn open_calendar_app(&self, tx: &mut Tx) {
        if self.demo {
            println!("Cue demo: would open Calendar.app");
        } else if let Err(e) = tx.open_path("/System/Applications/Calendar.app") {
            eprintln!("Cue: can't open Calendar: {e}");
        }
    }

    pub fn open_privacy(&mut self, tx: &mut Tx) {
        self.open_link("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars", tx);
    }

    fn open_link(&self, url: &str, tx: &mut Tx) {
        if self.demo {
            println!("Cue demo: would open {url}");
            return;
        }
        let opened = if url.starts_with("https:") { tx.open_url(url) } else { tx.open_app_url(url) };
        if let Err(e) = opened {
            eprintln!("Cue: can't open {url}: {e}");
        }
    }

    pub fn minimize(&mut self, tx: &mut Tx) {
        self.flow.minimize();
        self.settle(tx);
    }

    pub fn expand(&mut self, tx: &mut Tx) {
        self.flow.expand();
        self.settle(tx);
    }

    pub fn dismiss(&mut self, tx: &mut Tx) {
        self.flow.dismiss();
        self.settle(tx);
    }

    pub fn snooze(&mut self, tx: &mut Tx) {
        self.flow.snooze(self.now);
        self.settle(tx);
    }

    /// The settings menu under the gear: where calendars come from, the Google account,
    /// alerts, open at login, quit.
    pub fn gear(&mut self, tx: &mut Tx) {
        let mut menu = PopupMenu::new()
            .item(PopupItem::new("from", "Calendars from").enabled(false))
            .item(PopupItem::new("google", "Google Calendar").checked(self.source == Source::Google))
            .item(PopupItem::new("macos", "macOS Calendar").checked(self.source == Source::Macos));
        if self.source == Source::Google {
            menu = menu.separator();
            menu = match &self.account {
                Some(email) => menu.item(PopupItem::new("email", email.clone()).enabled(false)).item(PopupItem::new("sign-out", "Sign out of Google")),
                None => menu.item(PopupItem::new("sign-in", "Sign in with Google…")),
            };
        }
        menu = menu
            .separator()
            .item(PopupItem::new("alerts", "Show meeting alerts").checked(self.alerts))
            .item(PopupItem::new("login", "Open at login").checked(self.login))
            .separator()
            .item(PopupItem::new("quit", "Quit Cue"));
        self.popover.menu = true;
        tx.popup_menu(menu, "cue/gear", |s: &mut Cue, picked, tx| {
            s.popover.menu = false;
            if let Some(id) = picked {
                s.pick(id, tx);
            }
        });
    }

    fn pick(&mut self, id: &str, tx: &mut Tx) {
        match id {
            "google" => self.set_source(Source::Google, tx),
            "macos" => self.set_source(Source::Macos, tx),
            "sign-in" => self.sign_in(tx),
            "sign-out" => self.sign_out(tx),
            "alerts" => {
                self.alerts = !self.alerts;
                self.settings.set_alerts(self.alerts);
                if !self.alerts {
                    self.flow.dismiss();
                }
                self.settle(tx);
            }
            "login" => self.toggle_login(),
            "quit" => tx.quit(),
            _ => {}
        }
    }

    fn toggle_login(&mut self) {
        let (Some(app), false) = (self.app.clone(), self.demo) else { return };
        let on = !self.login;
        std::thread::spawn(move || {
            let now = settings::set_launch_at_login(on);
            app.update(move |s, _| s.login = now);
        });
    }

    /// Reads whether Cue opens at login, off the UI thread.
    pub fn read_login(&self) {
        let (Some(app), false) = (self.app.clone(), self.demo) else { return };
        std::thread::spawn(move || {
            let on = settings::launch_at_login();
            app.update(move |s, _| s.login = on);
        });
    }
}

/// An id for a URL path: anything but letters, digits and `-._~` percent-encoded.
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

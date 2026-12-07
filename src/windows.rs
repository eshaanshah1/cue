//! Cue's windows. The popover is the app's (hidden) primary window, shown under the menu-bar
//! item; the alert and the card are shared windows opened and closed to match the alert flow.
//!
//! - Popover: a non-activating panel above the menu bar's level. Esc or focus going elsewhere
//!   closes it (except while its settings menu is up).
//! - Alert: covers the display under the pointer, just below the menu bar, on every Space and
//!   beside full-screen apps. Esc, a click on the scrim or focus going elsewhere minimizes it;
//!   Return joins.
//! - Card: floats at the top right of the work area, on every Space, without taking focus.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use rune::{ConfiguredWindowOptions, Cx, DisplayTarget, El, Key, KeyEvent, MacWindowOptions, OverlayPlacement, SharedWindowSpec, Tx, WindowHandle, WindowOptions};
use studio_ui::color::Colors;

use crate::app::{Cue, Route};
use crate::flow::{Day, Showing};
use crate::ui;

/// AppKit's `NSWindow.CollectionBehavior`: on every Space, beside full-screen apps, out of
/// Cmd-` and Mission Control.
const CAN_JOIN_ALL_SPACES: usize = 1 << 0;
const STATIONARY: usize = 1 << 4;
const IGNORES_CYCLE: usize = 1 << 6;
const FULL_SCREEN_AUXILIARY: usize = 1 << 8;
/// `NSWindow.Level`: the popover as a pop-up menu, the alert just under the menu bar (as the
/// Swift app's, `statusBar - 1`), the card as a floating panel.
const POP_UP_MENU_LEVEL: isize = 101;
const ALERT_LEVEL: isize = 24;
const FLOATING_LEVEL: isize = 3;
/// A click on the item that closes the popover by taking its focus mustn't reopen it.
const TOGGLE_DEBOUNCE: Duration = Duration::from_millis(250);

thread_local! {
    static POPOVER: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    static ALERT: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
    static CARD: RefCell<Option<WindowHandle>> = const { RefCell::new(None) };
}

fn panel(level: isize, behavior: usize) -> ConfiguredWindowOptions {
    WindowOptions { transparent: true, borderless: true, visible: false, resizable: false, min_size: Some((0.0, 0.0)), ..Default::default() }.macos(
        MacWindowOptions::default().nonactivating_panel(true).level(level).collection_behavior(behavior).corner_radius(studio_ui::radius::XL).shadow(true),
    )
}

/// The primary window's options: the popover.
pub fn popover_options() -> ConfiguredWindowOptions {
    panel(POP_UP_MENU_LEVEL, CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY | IGNORES_CYCLE)
}

pub fn set_popover(window: &WindowHandle) {
    POPOVER.with(|p| *p.borrow_mut() = Some(window.clone()));
}

/// The primary window's view: the popover, or a snapshot's desk.
pub fn primary(s: &Cue, cx: &mut Cx<Cue>) -> El {
    let c = Colors::new(cx.system_dark());
    match &s.desk {
        Some(desk) => crate::snapshot::desk(s, &c, cx, *desk),
        None => ui::popover::view(s, &c),
    }
}

/// The popover's keys: Esc steps back a screen, then closes it; ⌘N makes an event; ⌘S saves an
/// edit; ⌘Return creates the event; Return moves a dropped meeting.
pub fn popover_key(s: &mut Cue, key: &KeyEvent, tx: &mut Tx) -> bool {
    if key.key == Key::Escape {
        if !s.back() {
            s.hide_popover();
        }
        true
    } else if key.is_command('n') {
        s.new_event(tx);
        true
    } else if key.is_command('s') && matches!(s.route, Route::Edit(_)) {
        s.save_edit();
        true
    } else if key.key == Key::Enter && key.mods.cmd && s.route == Route::Compose {
        s.create();
        true
    } else if key.key == Key::Enter && s.route == Route::Main && s.moving.as_ref().is_some_and(|m| m.dropped) {
        s.commit_move();
        true
    } else {
        false
    }
}

pub fn popover_focus(s: &mut Cue, focused: bool, _: &mut Tx) {
    if !focused && s.popover.open && !s.popover.menu {
        s.hide_popover();
    }
}

impl Cue {
    pub fn toggle_popover(&mut self) {
        if self.popover.toggled.is_some_and(|t| t.elapsed() < TOGGLE_DEBOUNCE) {
            return;
        }
        if self.popover.open { self.hide_popover() } else { self.show_popover() }
    }

    pub fn show_popover(&mut self) {
        self.popover.open = true;
        self.popover.toggled = Some(Instant::now());
        self.refresh_if_stale(false);
        // A sign-in from before Cue asked for everything gets asked once.
        if self.missing_access() && self.route == Route::Main && !self.settings.asked_for_access() {
            self.settings.set_asked_for_access();
            self.route = Route::Permission;
        }
        POPOVER.with(|p| {
            if let Some(window) = p.borrow().as_ref() {
                if let Some(at) = under(crate::tray::rect(), ui::popover::WIDTH) {
                    window.set_position(at);
                }
                window.show();
                window.focus();
            }
        });
        crate::tray::highlight(true);
    }

    pub fn hide_popover(&mut self) {
        if !self.popover.open {
            return;
        }
        self.popover.open = false;
        self.popover.toggled = Some(Instant::now());
        self.moving = None;
        self.grab = None;
        POPOVER.with(|p| {
            if let Some(window) = p.borrow().as_ref() {
                window.hide();
            }
        });
        crate::tray::highlight(false);
    }

    /// Opens and closes the alert and the card to match the flow.
    pub fn sync_windows(&mut self, tx: &mut Tx) {
        if self.desk.is_some() {
            return;
        }
        let (alert, card) = match self.flow.showing {
            Showing::Nothing => (false, false),
            Showing::Alert(_) => (true, false),
            Showing::Card(_) => (false, true),
        };
        if alert {
            self.hide_popover();
        }
        ensure(&ALERT, alert, tx, alert_spec);
        if alert && !self.alert_focused {
            ALERT.with(|a| a.borrow().as_ref().map(WindowHandle::focus));
        }
        ensure(&CARD, card, tx, card_spec);
    }
}

fn ensure(slot: &'static std::thread::LocalKey<RefCell<Option<WindowHandle>>>, open: bool, tx: &mut Tx, spec: fn() -> SharedWindowSpec<Cue>) {
    slot.with(|w| {
        let mut w = w.borrow_mut();
        match (open, w.is_some()) {
            (true, false) => *w = Some(tx.open_shared_window(spec())),
            (false, true) => {
                if let Some(window) = w.take() {
                    window.close();
                }
            }
            _ => {}
        }
    });
}

fn alert_spec() -> SharedWindowSpec<Cue> {
    SharedWindowSpec::new("alert", "Cue", (1280.0, 800.0), alert_view)
        .configured_options(panel(ALERT_LEVEL, CAN_JOIN_ALL_SPACES | FULL_SCREEN_AUXILIARY | IGNORES_CYCLE))
        .on_key(alert_key)
        .on_focus(|s, focused, tx| {
            // Only a focus the alert had and lost minimizes it: it can open without taking it.
            if focused {
                s.alert_focused = true;
            } else if std::mem::take(&mut s.alert_focused) && matches!(s.flow.showing, Showing::Alert(_)) {
                s.minimize(tx);
            }
        })
        .on_created(|window| {
            window.place(DisplayTarget::UnderPointer, OverlayPlacement::FullScreen);
            window.show();
        })
        // Keys once it's on screen: Esc minimizes, Return joins.
        .on_ready(WindowHandle::focus)
}

fn alert_view(s: &Cue, cx: &mut Cx<Cue>) -> El {
    let c = Colors::new(cx.system_dark());
    // The display's size in points, which the zoom doesn't change (the window's does).
    let screen = ALERT
        .with(|a| a.borrow().as_ref().and_then(WindowHandle::display))
        .map(|d| (d.size.0 as f32 / d.scale as f32, d.size.1 as f32 / d.scale as f32))
        .unwrap_or((1440.0, 900.0));
    ui::alert::screen(s, &c, cx, screen)
}

fn alert_key(s: &mut Cue, key: &KeyEvent, tx: &mut Tx) -> bool {
    match key.key {
        Key::Escape => s.minimize(tx),
        Key::Enter => match s.alerting().filter(|m| m.link.is_some()).map(|m| m.key()) {
            Some(k) => s.join(&k, tx),
            None => return false,
        },
        _ => return false,
    }
    true
}

fn card_spec() -> SharedWindowSpec<Cue> {
    SharedWindowSpec::new("card", "Cue", (ui::card::WIDTH, 66.0), card_view)
        .configured_options(panel(FLOATING_LEVEL, CAN_JOIN_ALL_SPACES | STATIONARY | FULL_SCREEN_AUXILIARY | IGNORES_CYCLE))
        .fit_content_height()
        .open_inactive()
        .on_created(|window| {
            if let Some(at) = corner(ui::card::WIDTH) {
                window.set_position(at);
            }
            window.show();
        })
}

fn card_view(s: &Cue, cx: &mut Cx<Cue>) -> El {
    let c = Colors::new(cx.system_dark());
    match s.alerting() {
        Some(m) => {
            let day = Day { meetings: &s.meetings, now: s.now, flow: &s.flow };
            ui::card::view(&c, m, day.after(m), s.now)
        }
        None => rune::el(),
    }
}

/// Where a window `width` points wide goes, in physical desktop pixels: centred under the
/// menu-bar item and kept on its display; or, when the item isn't on any display (hidden in the
/// menu bar's overflow, or not laid out yet), at the top right of the main display.
fn under(item: Option<[i32; 4]>, width: f32) -> Option<(i32, i32)> {
    let displays = rune::displays();
    let on = |d: &&rune::Display, x: i32, y: i32| x >= d.position.0 && x < d.position.0 + d.size.0 as i32 && y >= d.position.1 && y < d.position.1 + d.size.1 as i32;
    if let Some([x, y, w, h]) = item
        && let Some(d) = displays.iter().find(|d| on(d, x, y))
    {
        let px = |pt: f32| (pt as f64 * d.scale).round() as i32;
        let left = (x + w / 2 - px(width) / 2).clamp(d.position.0 + px(studio_ui::space::S2), d.position.0 + d.size.0 as i32 - px(width + studio_ui::space::S2));
        return Some((left, y + h + px(studio_ui::space::S1)));
    }
    corner(width)
}

/// The card's spot: the top right of the main display's work area, in physical pixels.
fn corner(width: f32) -> Option<(i32, i32)> {
    let displays = rune::displays();
    let d = displays.iter().find(|d| d.primary).or(displays.first())?;
    let ((x, y), (w, _)) = d.work_area();
    let px = |pt: f32| (pt as f64 * d.scale).round() as i32;
    Some((x + w as i32 - px(width + studio_ui::space::S2), y + px(studio_ui::space::S2)))
}

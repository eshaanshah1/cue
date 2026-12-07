//! The menu-bar item. Its pill is drawn with Rune (the same `El` the Studio page shows) into an
//! image once per change: a template image macOS tints for the menu bar, or, when it takes the
//! accent, in the accent's own colours. With nothing more today it's just the calendar mark.
//!
//! A click opens the popover; while a call is due a click joins it, and a right-click (or
//! Ctrl-click) still opens the popover.

use std::cell::RefCell;

use rune::{AppHandle, Color, Env, Runtime, Tray, TrayEvent, TrayIcon, TraySpec, Tx, row};
use studio_ui::color::Colors;

use crate::app::Cue;
use crate::flow::Bar;
use crate::ui::bar::{self, Pill};

/// The pixel density the pill is drawn at; macOS scales it down on 1× displays.
const SCALE: f32 = 2.0;

thread_local! {
    /// The item, on the main thread that made it. `None` in headless runs.
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
    /// What it shows now, so an unchanged state isn't drawn again.
    static SHOWN: RefCell<Option<Option<Pill>>> = const { RefCell::new(None) };
}

/// Puts the item in the menu bar. Call on the main thread, before the app runs.
pub fn install(app: AppHandle<Cue>) {
    let spec = TraySpec::new("com.eshaanshah.cue", "Cue", calendar()).tooltip("Cue");
    let tray = Tray::new(spec, move |event| match event {
        TrayEvent::Activate { .. } => app.update(|s, tx| s.clicked(tx)),
        TrayEvent::MenuOpened => app.update(|s, _| s.toggle_popover()),
        _ => {}
    });
    match tray {
        Ok(tray) => {
            tray.set_accessibility_label("Cue");
            TRAY.with(|t| *t.borrow_mut() = Some(tray));
        }
        Err(e) => eprintln!("Cue: no menu-bar item: {e}"),
    }
}

impl Cue {
    /// A click on the item: join the call that's due, else open or close the popover.
    fn clicked(&mut self, tx: &mut Tx) {
        if let Bar::Join(m) = self.day().bar()
            && !self.popover.open
        {
            self.join(&m.key(), tx);
        } else {
            self.toggle_popover();
        }
    }
}

/// Brings the item up to date with the bar state.
pub fn sync(s: &Cue) {
    if s.desk.is_some() {
        return;
    }
    let pill = bar::pill_for(&s.day().bar());
    if SHOWN.with(|shown| shown.borrow().as_ref() == Some(&pill)) {
        return;
    }
    TRAY.with(|t| {
        let t = t.borrow();
        let Some(tray) = t.as_ref() else { return };
        let icon = pill.as_ref().and_then(image).unwrap_or_else(calendar);
        if let Err(e) = tray.set_icon(icon) {
            eprintln!("Cue: menu-bar item: {e}");
        }
        tray.set_accessibility_label(pill.as_ref().map_or("Cue".to_owned(), |p| p.label.clone()));
    });
    SHOWN.with(|shown| *shown.borrow_mut() = Some(pill));
}

pub fn highlight(on: bool) {
    TRAY.with(|t| {
        if let Some(tray) = t.borrow().as_ref() {
            tray.set_highlighted(on);
        }
    });
}

/// The item's bounds in physical desktop pixels.
pub fn rect() -> Option<[i32; 4]> {
    TRAY.with(|t| t.borrow().as_ref().and_then(Tray::rect))
}

/// The pill as menu-bar pixels.
fn image(p: &Pill) -> Option<TrayIcon> {
    let (w, h, rgba) = render(p)?;
    Some(TrayIcon::rgba(w, h, rgba).point_size(w as f32 / SCALE, h as f32 / SCALE).template(!p.live))
}

/// What the pill is drawn in: the live pill in the accent's colours, the others as a template
/// (black ink; the `selected` fill and `text_muted` lead as faint and muted black, since a
/// template carries only alpha).
type Ink = (Pill, Color, Color, Color);

/// Draws the pill with a one-off headless runtime and reads its pixels back.
pub fn render(p: &Pill) -> Option<(u32, u32, Vec<u8>)> {
    let ink: Ink = if p.live {
        let c = Colors::new(true);
        (p.clone(), c.accent, c.on_accent, c.on_accent)
    } else {
        (p.clone(), Color::BLACK.alpha(0.12), Color::BLACK, Color::BLACK.alpha(0.6))
    };
    let mut rt = Runtime::new(ink, |s: &Ink, _| row().child(bar::drawn(&s.0, s.1, s.2, s.3)), (600.0, bar::HEIGHT), Env::new(true, SCALE));
    for font in studio_ui::text::FONTS {
        rt.add_font(*font);
    }
    rt.set_font_families(studio_ui::text::FAMILIES.0, studio_ui::text::FAMILIES.1);
    rt.frame(0.0);
    match rt.capture_subtree_pixels("pill") {
        Ok(pixels) => pixels.to_rgba(),
        Err(e) => {
            eprintln!("Cue: drawing the menu-bar item: {e}");
            None
        }
    }
}

/// studio-ui's calendar icon as a template image.
fn calendar() -> TrayIcon {
    const PT: f32 = 16.0;
    match rune::image::svg_rgba(studio_ui::icons::CALENDAR.body.as_bytes(), (PT * SCALE) as u32) {
        Ok((w, h, rgba)) => TrayIcon::rgba(w, h, rgba).template(true).point_size(PT, PT),
        Err(e) => {
            eprintln!("Cue: menu-bar icon: {e:?}");
            TrayIcon::rgba(1, 1, vec![0, 0, 0, 0]).template(true)
        }
    }
}

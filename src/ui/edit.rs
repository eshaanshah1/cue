//! Editing a meeting: the title, the day, start and end, who's invited, the notes; Delete (for
//! everyone, after asking) when it's yours; Cancel and Save (⌘S). Needs a design pass.

use chrono::Duration;
use rune::{El, PopupItem, PopupMenu, Tx, col, el, row, text, text_input};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind, Look, input};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use super::{calendar_label, chip, divider, top_bar};
use crate::app::{Cue, EditForm};
use crate::clock::{self, Time};
use crate::meeting::Meeting;
use crate::people::{self, Person};

pub fn view(s: &Cue, c: &Colors, m: &Meeting, f: &EditForm) -> El {
    let title = input(c, "cue/edit/title", &f.title, "Title", Look::Sunk, |field| {
        field.on_edit(|s: &mut Cue| &mut s.edit.as_mut().expect("editing").title).on_submit(|s: &mut Cue, _: &mut Tx| s.save_edit())
    });
    let when = row()
        .gap(space::s1_5())
        .center_y()
        .child(chip(c, "cue/edit/day", Some(&icons::CALENDAR), &f.start.format("%a %-d %b").to_string()).on_press_tx(day_menu))
        .child(chip(c, "cue/edit/start", Some(&icons::TIME), &clock::time(f.start)).on_press_tx(start_menu))
        .child(text("–").font(ty::small()).color(c.text_muted))
        .child(chip(c, "cue/edit/end", None, &clock::time(f.end)).on_press_tx(end_menu));
    let guests: Vec<Person> = f.people.iter().filter(|p| !p.resource).cloned().collect();
    let mut page = col()
        .w_full()
        .gap(space::s3())
        .child(top_bar(c, super::back_label(m, s.now), None))
        .child(col().w_full().gap(space::s2()).child(calendar_label(c, m)).child(title).child(when));
    if !guests.is_empty() {
        page = page.child(super::people::list(c, "cue/edit/people", &guests, Some(|s: &mut Cue, email: &str| {
            if let Some(f) = s.edit.as_mut() {
                f.people.retain(|p| p.email != email);
            }
        })));
    }
    page = page.child(match &f.adding {
        Some(edit) => input(c, "cue/edit/add", edit, "Name or email", Look::Sunk, |field| {
            field.on_edit(|s: &mut Cue| s.edit.as_mut().and_then(|f| f.adding.as_mut()).expect("adding")).on_submit(|s: &mut Cue, _: &mut Tx| s.add_typed())
        }),
        None => row().child(Button::new("cue/edit/add-person", "Add person").icon(&icons::ADD).kind(Kind::Ghost).build(c).on_press_tx(add_menu)),
    });
    // studio-ui's field is one line; the notes are a plain multi-line field with its hairline.
    page = page.child(
        el().key("cue/edit/notes").w_full().h(72.0).padding(space::s2()).radius(radius::sm()).border(1.0, c.border).child(
            text_input(&f.notes, ty::small())
                .key("cue/edit/notes/field")
                .label("Notes")
                .w_full()
                .color(c.text)
                .placeholder("Notes", c.text_faint)
                .caret(c.caret, c.accent.alpha(0.4))
                .on_edit(|s: &mut Cue| &mut s.edit.as_mut().expect("editing").notes)
                .on_submit(|s: &mut Cue, _: &mut Tx| {
                    if let Some(f) = s.edit.as_mut() {
                        f.notes.insert("\n");
                    }
                }),
        ),
    );
    if let Some(e) = &f.error {
        page = page.child(text(e.clone()).font(ty::small()).color(c.text).wrap());
    }
    page.child(divider(c)).child(footer(c, m, f))
}

fn footer(c: &Colors, m: &Meeting, f: &EditForm) -> El {
    if f.confirm_delete {
        return row()
            .w_full()
            .gap(space::s2())
            .center_y()
            .child(text("Delete for everyone?").font(ty::body()).color(c.text_muted))
            .child(el().grow(1.0))
            .child(Button::new("cue/edit/keep", "Keep").build(c).on_press(|s: &mut Cue| {
                if let Some(f) = s.edit.as_mut() {
                    f.confirm_delete = false;
                }
            }))
            // No destructive colour in studio-ui: the one main action, in words.
            .child(Button::new("cue/edit/delete-now", "Delete").kind(Kind::Primary).build(c).on_press(|s: &mut Cue| s.delete_edited()));
    }
    let mut r = row().w_full().gap(space::s2()).center_y();
    if m.is_organizer {
        r = r.child(Button::new("cue/edit/delete", "Delete").icon(&icons::TRASH).kind(Kind::Ghost).build(c).on_press(|s: &mut Cue| {
            if let Some(f) = s.edit.as_mut() {
                f.confirm_delete = true;
            }
        }));
    }
    r.child(el().grow(1.0))
        .child(Button::new("cue/edit/cancel", "Cancel").build(c).on_press(|s: &mut Cue| {
            s.back();
        }))
        .child(Button::new("cue/edit/save", if f.saving { "Saving…" } else { "Save ⌘S" }).kind(Kind::Primary).build(c).on_press(|s: &mut Cue| s.save_edit()))
}

/// The next two weeks.
fn day_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(f) = &s.edit else { return };
    let today = clock::start_of_day(s.now);
    let mut menu = PopupMenu::new();
    for i in 0..14 {
        let d = clock::add_days(today, i);
        menu = menu.item(PopupItem::new(i.to_string(), d.format("%A %-d %b").to_string()).checked(clock::same_day(d, f.start)));
    }
    super::people::menu(s, tx, "cue/edit/day", menu, move |s, id, _| {
        let (Ok(i), Some(f)) = (id.parse::<i64>(), s.edit.as_mut()) else { return };
        let d = clock::add_days(today, i);
        let length = f.end - f.start;
        f.start = d + (f.start - clock::start_of_day(f.start));
        f.end = f.start + length;
    });
}

/// Every half hour from 7 to 21:30, keeping the length.
fn start_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(f) = &s.edit else { return };
    let day = clock::start_of_day(f.start);
    let mut menu = PopupMenu::new();
    for half in 14..=43 {
        let t = day + Duration::minutes(half * 30);
        menu = menu.item(PopupItem::new(half.to_string(), clock::time(t)).checked(t == f.start));
    }
    super::people::menu(s, tx, "cue/edit/start", menu, move |s, id, _| {
        let (Ok(half), Some(f)) = (id.parse::<i64>(), s.edit.as_mut()) else { return };
        let length = f.end - f.start;
        f.start = day + Duration::minutes(half * 30);
        f.end = f.start + length;
    });
}

/// Lengths from 15 minutes to 2 hours.
fn end_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(f) = &s.edit else { return };
    let start = f.start;
    let mut menu = PopupMenu::new();
    for m in [15, 30, 45, 60, 90, 120] {
        let t: Time = start + Duration::minutes(m);
        let label = match m {
            60 => "1 hr".to_owned(),
            90 => "1.5 hr".to_owned(),
            120 => "2 hr".to_owned(),
            m => format!("{m} min"),
        };
        menu = menu.item(PopupItem::new(m.to_string(), format!("{}   ({label})", clock::time(t))).checked(t == f.end));
    }
    super::people::menu(s, tx, "cue/edit/end", menu, move |s, id, _| {
        if let (Ok(m), Some(f)) = (id.parse::<i64>(), s.edit.as_mut()) {
            f.end = f.start + Duration::minutes(m);
        }
    });
}

/// Up to twelve contacts not on the invite, then typing a name or email.
fn add_menu(s: &mut Cue, tx: &mut Tx) {
    let Some(f) = &s.edit else { return };
    let have: Vec<String> = f.people.iter().map(|p| p.email.to_lowercase()).collect();
    let options: Vec<Person> = s.contacts().into_iter().filter(|p| !have.contains(&p.email.to_lowercase())).take(12).collect();
    let mut menu = PopupMenu::new();
    for (i, p) in options.iter().enumerate() {
        menu = menu.item(PopupItem::new(i.to_string(), p.name.as_ref().map_or(p.email.clone(), |n| format!("{n}  ({})", p.email))));
    }
    if !options.is_empty() {
        menu = menu.separator();
    }
    menu = menu.item(PopupItem::new("type", "Type a name or email…"));
    super::people::menu(s, tx, "cue/edit/add-person", menu, move |s, id, _| {
        let Some(f) = s.edit.as_mut() else { return };
        if id == "type" {
            let mut field = rune::TextEdit::new("");
            field.focused = true;
            f.adding = Some(field);
        } else if let Some(p) = id.parse::<usize>().ok().and_then(|i| options.get(i)) {
            f.people.push(Person { status: Some("needsAction".into()), ..Person::new(p.email.clone(), p.name.as_deref()) });
        }
    });
}

impl Cue {
    /// Adds whoever the "Name or email" field names.
    pub fn add_typed(&mut self) {
        let contacts = self.contacts();
        let Some(f) = self.edit.as_mut() else { return };
        let typed = f.adding.take().map(|e| e.text.trim().to_owned()).unwrap_or_default();
        if typed.is_empty() {
            return;
        }
        let q = typed.to_lowercase();
        let found = if typed.contains('@') {
            Some(Person::new(typed.clone(), None))
        } else {
            contacts.iter().find(|p| p.name.as_deref().unwrap_or("").to_lowercase().starts_with(&q) || p.email.to_lowercase().starts_with(&q)).cloned().or_else(|| people::find(&q, &contacts).cloned())
        };
        match found {
            Some(p) => {
                if !f.people.iter().any(|x| x.same(&p)) {
                    f.people.push(Person { status: Some("needsAction".into()), ..Person::new(p.email, p.name.as_deref()) });
                }
            }
            None => f.error = Some(format!("Couldn’t find {typed}. Type their email.")),
        }
    }
}

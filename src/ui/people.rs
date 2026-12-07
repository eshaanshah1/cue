//! Who's invited: an avatar (initials, or the people glyph for a group) and their reply. No
//! reply colours: the role says it in words.

use rune::{Color, El, Tx, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::space;

use crate::app::Cue;
use crate::people::{self, Person};

/// How many guests show before "and N more".
const SHOWN: usize = 8;

/// The colour a guest's avatar and lane take: the category colours in turn, you in Teal.
pub fn color(c: &Colors, p: &Person, i: usize) -> Color {
    if p.is_self { c.categories[3] } else { c.categories[i % c.categories.len()] }
}

/// Initials in a circle, or the people glyph for a group.
pub fn avatar(c: &Colors, p: &Person, color: Color, size: f32) -> El {
    let inner = if p.is_group {
        icons::balanced(&icons::USERS, size * 0.6, c.on_accent)
    } else {
        let mut t = p.initials();
        if p.is_self {
            t.truncate(1);
        }
        // No text style is this small: Small, at the circle's size.
        text(t).font(rune::TextStyle { size: (size * 0.42).round(), line_height: size, ..ty::small_strong() }).color(c.on_accent)
    };
    el().size(size, size).radius(size / 2.0).fill(color).center().child(inner)
}

/// The guest list, organiser first and you last, up to eight then "and N more". With `remove`,
/// each guest but you has a button that takes them off.
pub fn list(c: &Colors, key: &str, people: &[Person], remove: Option<fn(&mut Cue, &str)>) -> El {
    let sorted = people::sorted(people);
    let mut out = rune::col().w_full();
    for (i, p) in sorted.iter().take(SHOWN).enumerate() {
        let mut r = row()
            .key(format!("{key}/{}", p.email))
            .w_full()
            .h(30.0)
            .gap(space::s2())
            .center_y()
            .child(avatar(c, p, color(c, p, i), 22.0))
            .child(text(if p.is_self { "You".to_owned() } else { p.display() }).font(ty::body()).color(c.text).grow(1.0).min_w(0.0).single_line().truncate());
        r = match remove.filter(|_| !p.is_self) {
            Some(remove) => {
                let email = p.email.clone();
                r.child(Button::new(format!("{key}/{}/remove", p.email), format!("Remove {}", p.first_name())).icon(&icons::CLOSE).icon_only().kind(Kind::Ghost).build(c).on_press(move |s: &mut Cue| remove(s, &email)))
            }
            None => r.child(text(p.role()).font(ty::small()).color(c.text_faint)),
        };
        out = out.child(r);
    }
    if sorted.len() > SHOWN {
        out = out.child(row().h(24.0).center_y().child(text(format!("and {} more", sorted.len() - SHOWN)).font(ty::small()).color(c.text_faint)));
    }
    out
}

/// Opens `menu` under `anchor`, keeping the popover open while it's up, and hands the pick on.
pub fn menu(s: &mut Cue, tx: &mut Tx, anchor: &str, menu: rune::PopupMenu, pick: impl FnOnce(&mut Cue, &str, &mut Tx) + 'static) {
    s.popover.menu = true;
    tx.popup_menu(menu, anchor.to_owned(), move |s: &mut Cue, picked, tx| {
        s.popover.menu = false;
        if let Some(id) = picked {
            pick(s, id, tx);
        }
    });
}

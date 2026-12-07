//! Asking for more access: shown once for a sign-in from before Cue asked for everything, and
//! whenever an action needs write access. One sign-in grants it all. Needs a design pass.

use rune::{El, Icon, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::{radius, space};

use crate::app::{Cue, Route};

pub fn view(s: &Cue, c: &Colors) -> El {
    let scopes = &s.store.scopes;
    col()
        .w_full()
        .gap(space::s3())
        .child(
            col()
                .gap(space::s1())
                .child(text("Give Cue a little more access").font(ty::heading()).color(c.text))
                .child(text("Google asks once for everything Cue does. Your current sign-in is missing one of these.").font(ty::small()).color(c.text_muted).wrap()),
        )
        .child(item(c, scopes.can_write(), &icons::CALENDAR, "Read and change your calendar", "Add, edit and move events, and reply to invites."))
        .child(item(c, scopes.can_see_coworkers() && scopes.can_see_groups(), &icons::USERS, "See your coworkers and groups", "Find anyone at your company by name, and show mailing lists on an invite as groups."))
        .child(
            row()
                .gap(space::s2())
                .pt(space::s1())
                .child(Button::new("cue/permission/continue", "Continue with Google").kind(Kind::Primary).build(c).on_press_tx(|s: &mut Cue, tx: &mut Tx| {
                    s.route = Route::Main;
                    s.sign_in(tx);
                }))
                .child(Button::new("cue/permission/later", "Not now").build(c).on_press(|s: &mut Cue| s.route = Route::Main)),
        )
}

/// One thing Cue asks for. What's already granted shows a check, without a colour.
fn item(c: &Colors, granted: bool, i: &'static Icon, title: &str, detail: &str) -> El {
    row()
        .w_full()
        .gap(space::s2())
        .items_start()
        .child(el().size(26.0, 26.0).radius(radius::sm()).fill(c.hover).center().child(super::icon(if granted { &icons::CHECKMARK } else { i }, if granted { c.text_muted } else { c.text })))
        .child(col().grow(1.0).min_w(0.0).gap(space::s0_5()).child(text(title.to_owned()).font(ty::small_strong()).color(c.text)).child(text(detail.to_owned()).font(ty::small()).color(c.text_muted).wrap()))
}

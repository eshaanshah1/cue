//! A meeting's details: its calendar, title, time and room, Join, your reply, who's invited and
//! the notes; Open in Google Calendar and Edit at the foot. Needs a design pass.

use rune::{El, PopupItem, PopupMenu, Tx, col, el, row, text};
use studio_ui::color::Colors;
use studio_ui::components::{Button, Kind, SegmentedLook, segmented};
use studio_ui::icons;
use studio_ui::text as ty;
use studio_ui::space;

use super::{calendar_label, divider, link_row, top_bar};
use crate::app::Cue;
use crate::clock;
use crate::meeting::Meeting;
use crate::settings::Source;

/// Yes, Maybe, No, as Google says them.
const REPLIES: [(&str, &str); 3] = [("Yes", "accepted"), ("Maybe", "tentative"), ("No", "declined")];

pub fn view(s: &Cue, c: &Colors, m: &Meeting) -> El {
    let key = m.key();
    let mut body = col()
        .w_full()
        .gap(space::s1())
        .child(calendar_label(c, m))
        .child(text(m.title.clone()).font(ty::heading()).color(c.text).wrap())
        .child(text(long_range(m)).font(ty::small()).color(c.text_muted));
    if let Some(room) = &m.room {
        body = body.child(super::popover::meta(c, &icons::LOCATION, room));
    }
    let mut page = col().w_full().gap(space::s3()).child(top_bar(c, super::back_label(m, s.now), Some(more))).child(body);
    if let Some(link) = &m.link {
        let join = key.clone();
        page = page.child(row().child(Button::new("cue/detail/join", format!("Join {}", link.service)).icon(&icons::VIDEO).kind(Kind::Primary).build(c).on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.join(&join, tx))));
    }
    if m.invited() && !m.is_organizer {
        let chosen = REPLIES.iter().position(|(_, v)| m.self_status.as_deref() == Some(*v)).unwrap_or(REPLIES.len());
        let k = key.clone();
        page = page.child(
            row()
                .w_full()
                .center_y()
                .child(text("Going?").font(ty::body()).color(c.text_muted))
                .child(el().grow(1.0))
                .child(segmented(c, "cue/detail/rsvp", "Going?", &REPLIES.map(|(l, _)| l), chosen, SegmentedLook::Ink, move |s: &mut Cue, i| {
                    s.rsvp(&k, REPLIES[i].1);
                })),
        );
    }
    let guests: Vec<_> = m.people.iter().filter(|p| !p.resource).cloned().collect();
    if !guests.is_empty() {
        page = page.child(super::people::list(c, "cue/detail/people", &guests, None));
    }
    if let Some(notes) = &m.notes {
        page = page.child(text(notes.clone()).font(ty::small()).color(c.text_muted).wrap().max_lines(6).selectable(true));
    }
    if let Some(e) = &s.detail_error {
        // No status colours: a failure reads in the text colour.
        page = page.child(text(e.clone()).font(ty::small()).color(c.text).wrap());
    }
    let open = key.clone();
    let mut foot = row()
        .w_full()
        .center_y()
        .child(link_row(c, "cue/detail/open", &icons::LAUNCH, if m.web_url.is_some() || s.source == Source::Google { "Open in Google Calendar" } else { "Open in Calendar" }).on_press_tx(move |s: &mut Cue, tx: &mut Tx| s.open_meeting(&open, tx)))
        .child(el().grow(1.0));
    if m.can_modify {
        let edit = key.clone();
        foot = foot.child(Button::new("cue/detail/edit", "Edit").kind(Kind::Ghost).build(c).on_press(move |s: &mut Cue| s.edit(&edit)));
    }
    page.child(divider(c)).child(foot)
}

/// "Wednesday, 4 March, 10:30 – 10:45 AM".
fn long_range(m: &Meeting) -> String {
    format!("{}, {}", m.start.format("%A, %-d %B"), clock::range_short(m.start, m.end))
}

/// The "…" menu: open in Google Calendar, copy the call link, edit.
fn more(s: &mut Cue, tx: &mut Tx) {
    let Some(m) = s.detail_meeting().cloned() else { return };
    let mut menu = PopupMenu::new().item(PopupItem::new("open", if s.source == Source::Google { "Open in Google Calendar" } else { "Open in Calendar" }));
    if let Some(link) = &m.link {
        menu = menu.item(PopupItem::new("copy", format!("Copy {} link", link.service)));
    }
    if m.can_modify {
        menu = menu.item(PopupItem::new("edit", "Edit"));
    }
    let key = m.key();
    super::people::menu(s, tx, "cue/more", menu, move |s, id, tx| match id {
        "open" => s.open_meeting(&key, tx),
        "copy" => s.copy_link(&key, tx),
        "edit" => s.edit(&key),
        _ => {}
    });
}

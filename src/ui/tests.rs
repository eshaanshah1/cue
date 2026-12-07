//! The popover's screens driven headless, as a person would: pressing rows and buttons, and
//! dragging a meeting along the ribbon. Demo mode, so nothing reaches Google.

use rune::{Env, Runtime};

use crate::app::{Cue, Route};
use crate::compose::Compose;
use crate::demo;
use crate::windows;

fn popover() -> Runtime<Cue> {
    let mut s = Cue::new(true, None);
    s.now = demo::today_at(s.now, "10:18");
    s.meetings = demo::meetings(s.now);
    let mut rt = Runtime::new(s, windows::primary, (420.0, 900.0), Env::new(true, 1.0));
    for font in studio_ui::text::FONTS {
        rt.add_font(*font);
    }
    rt.set_font_families(studio_ui::text::FAMILIES.0, studio_ui::text::FAMILIES.1);
    rt.frame(0.0);
    rt
}

fn key_of(rt: &Runtime<Cue>, title: &str) -> String {
    rt.state.meetings.iter().find(|m| m.title == title).expect("a demo meeting").key()
}

#[test]
fn a_row_opens_its_details_and_a_reply_sticks() {
    let mut rt = popover();
    let key = key_of(&rt, "Private Cloud design review");
    rt.click(&format!("cue/row/{key}"));
    assert_eq!(rt.state.route, Route::Detail(key.clone()));
    rt.click("cue/detail/rsvp/Maybe");
    let m = rt.state.find(&key).unwrap();
    assert_eq!(m.self_status.as_deref(), Some("tentative"));
    assert_eq!(m.people.iter().find(|p| p.is_self).unwrap().status.as_deref(), Some("tentative"));
    assert!(rt.state.back());
    assert_eq!(rt.state.route, Route::Main);
}

#[test]
fn editing_saves_and_deletes() {
    let mut rt = popover();
    let key = key_of(&rt, "1:1 with Rahul");
    rt.click(&format!("cue/row/{key}"));
    rt.click("cue/detail/edit");
    assert_eq!(rt.state.route, Route::Edit(key.clone()));
    // Nothing changed: Save steps back.
    rt.click("cue/edit/save");
    assert_eq!(rt.state.route, Route::Detail(key.clone()));
    rt.click("cue/detail/edit");
    rt.state.edit.as_mut().unwrap().people.retain(|p| p.is_self);
    rt.click("cue/edit/save");
    assert_eq!(rt.state.route, Route::Main);
    // Rahul organises it in the demo; make it yours to delete.
    rt.state.meetings.iter_mut().find(|m| m.key() == key).unwrap().is_organizer = true;
    rt.update(|s, _| s.edit(&key));
    rt.click("cue/edit/delete");
    rt.click("cue/edit/delete-now");
    assert!(rt.state.find(&key).is_none());
    assert_eq!(rt.state.route, Route::Main);
}

#[test]
fn dragging_a_meeting_moves_it_after_asking() {
    let mut rt = popover();
    let key = key_of(&rt, "1:1 with Rahul");
    let (x, y) = rt.find(&format!("cue/ribbon/handle/{key}")).expect("the 1:1's handle");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    // An hour is 308 / 11 points on the 8-to-19 ribbon: back an hour and a half.
    for step in 1..=6 {
        rt.pointer_move(x - step as f32 * 7.0, y);
        rt.frame(1.0 / 60.0);
    }
    rt.pointer_up(x - 42.0, y);
    rt.frame(1.0 / 60.0);
    let mv = rt.state.moving.as_ref().expect("moving");
    assert!(mv.dropped);
    assert_eq!(mv.start, demo::today_at(rt.state.now, "13:00"));
    rt.click("cue/move/commit");
    assert!(rt.state.moving.is_none());
    assert!(rt.state.meetings.iter().any(|m| m.title == "1:1 with Rahul" && m.start == demo::today_at(rt.state.now, "13:00")));
}

#[test]
fn a_press_on_the_ribbon_opens_details() {
    let mut rt = popover();
    let key = key_of(&rt, "Lunch");
    rt.click(&format!("cue/ribbon/handle/{key}"));
    assert_eq!(rt.state.route, Route::Detail(key));
    assert!(rt.state.moving.is_none());
}

#[test]
fn composing_picks_a_time_and_creates() {
    let mut rt = popover();
    rt.update(|s, tx| {
        s.new_event(tx);
        s.compose.as_mut().unwrap().text = rune::TextEdit::new("Design sync with Priya tomorrow at 3pm");
    });
    assert_eq!(rt.state.route, Route::Compose);
    let plan = rt.state.plan(rt.state.compose.as_ref().unwrap());
    // Priya's busy at three tomorrow, and so are you (the Pulse demo).
    assert_eq!(plan.conflicts, ["You", "Priya"]);
    // The first suggestion fixes the clash.
    let first = plan.suggestions[0];
    rt.click(&format!("cue/compose/slot/{}", first.timestamp()));
    let plan = rt.state.plan(rt.state.compose.as_ref().unwrap());
    assert_eq!(plan.start, Some(first));
    assert!(plan.conflicts.is_empty());
    rt.click("cue/compose/meet");
    assert!(!rt.state.compose.as_ref().unwrap().meet);
    rt.click("cue/compose/create");
    assert!(rt.state.compose.is_none());
    assert_eq!(rt.state.route, Route::Main);
}

#[test]
fn a_click_on_find_a_time_picks_that_quarter_hour() {
    let mut rt = popover();
    rt.update(|s, _| {
        s.compose = Some(Compose { text: rune::TextEdit::new("Sync with Priya and Rahul tomorrow 45m"), ..Compose::default() });
        s.route = Route::Compose;
    });
    rt.frame(1.0 / 60.0);
    let (x, y) = rt.find("cue/compose/picker").expect("the picker");
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(1.0 / 60.0);
    // The middle of 8 to 20 is 2 PM.
    let start = rt.state.compose.as_ref().unwrap().start.expect("picked");
    assert_eq!(start, crate::clock::add_days(demo::today_at(rt.state.now, "14:00"), 1));
}

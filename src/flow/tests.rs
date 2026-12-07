use super::*;
use crate::demo::{meetings, today_at};

fn day() -> (Vec<Meeting>, Time) {
    let base = clock::now();
    (meetings(base), base)
}

fn bar_at(hms: &str) -> Bar {
    let (ms, base) = day();
    let flow = Flow::default();
    Day { meetings: &ms, now: today_at(base, hms), flow: &flow }.bar()
}

#[test]
fn the_menu_bar_counts_down_then_offers_join() {
    assert_eq!(bar_at("07:00"), match bar_at("07:00") { b @ Bar::Later(_) => b, other => panic!("{other:?}") });
    match bar_at("10:18") {
        Bar::Soon(m, 12) => assert_eq!(m.title, "Mobile platform standup"),
        other => panic!("{other:?}"),
    }
    match bar_at("10:29:30") {
        Bar::Join(m) => assert_eq!(m.title, "Mobile platform standup"),
        other => panic!("{other:?}"),
    }
    match bar_at("10:37") {
        Bar::During { meeting, left: 8, next: None, .. } => assert_eq!(meeting.title, "Mobile platform standup"),
        other => panic!("{other:?}"),
    }
    // Back to back: the design review's last minutes name the debrief, which has no call.
    match bar_at("16:56") {
        Bar::During { left: 4, next: Some(n), .. } => assert_eq!(n.title, "Hiring debrief"),
        other => panic!("{other:?}"),
    }
    match bar_at("16:59:30") {
        Bar::Soon(n, 1) => assert_eq!(n.title, "Hiring debrief"),
        other => panic!("{other:?}"),
    }
    assert_eq!(bar_at("21:00"), Bar::Idle);
}

#[test]
fn the_popover_picks_a_hero_and_lists_the_rest() {
    let (ms, base) = day();
    let flow = Flow::default();
    let d = Day { meetings: &ms, now: today_at(base, "10:18"), flow: &flow };
    assert_eq!(d.hero().unwrap().title, "Mobile platform standup");
    let later: Vec<_> = d.later_today().iter().map(|m| m.title.as_str()).collect();
    assert_eq!(later, ["AI Harness sync", "Lunch", "1:1 with Rahul", "Private Cloud design review", "Hiring debrief"]);
    assert_eq!(d.tomorrow().len(), 2);
    assert_eq!(relative(d.hero().unwrap(), d.now), "In 12 minutes");
    // In the design review with the debrief 8 minutes off: the debrief leads, the review stays.
    let d = Day { meetings: &ms, now: today_at(base, "16:52"), flow: &flow };
    assert_eq!(d.hero().unwrap().title, "Hiring debrief");
    assert_eq!(d.live_behind_hero().unwrap().title, "Private Cloud design review");
}

#[test]
fn the_alert_comes_a_minute_before_and_minimizes_to_the_card() {
    let (ms, base) = day();
    let mut flow = Flow::default();
    flow.evaluate(&ms, today_at(base, "10:28:30"), true);
    assert_eq!(flow.showing, Showing::Nothing);
    flow.evaluate(&ms, today_at(base, "10:29:05"), true);
    let standup = ms.iter().find(|m| m.title == "Mobile platform standup").unwrap();
    assert_eq!(flow.showing, Showing::Alert(standup.key()));
    flow.minimize();
    assert_eq!(flow.showing, Showing::Card(standup.key()));
    // Ticking on doesn't bring the full alert back.
    flow.evaluate(&ms, today_at(base, "10:31"), true);
    assert_eq!(flow.showing, Showing::Card(standup.key()));
    flow.expand();
    assert_eq!(flow.showing, Showing::Alert(standup.key()));
    flow.joined(standup);
    assert_eq!(flow.showing, Showing::Nothing);
    flow.evaluate(&ms, today_at(base, "10:32"), true);
    assert_eq!(flow.showing, Showing::Nothing);
}

#[test]
fn snoozing_brings_it_back_a_minute_later_and_the_end_closes_it() {
    let (ms, base) = day();
    let mut flow = Flow::default();
    let now = today_at(base, "10:29:10");
    flow.evaluate(&ms, now, true);
    flow.snooze(now);
    assert_eq!(flow.showing, Showing::Nothing);
    flow.evaluate(&ms, today_at(base, "10:30:00"), true);
    assert_eq!(flow.showing, Showing::Nothing, "not yet: snoozed until 10:30:10");
    flow.evaluate(&ms, today_at(base, "10:30:10"), true);
    assert!(matches!(flow.showing, Showing::Alert(_)));
    flow.minimize();
    flow.evaluate(&ms, today_at(base, "10:45"), true);
    assert_eq!(flow.showing, Showing::Nothing, "the card goes when the meeting ends");
}

#[test]
fn dismissed_stays_dismissed_and_alerts_can_be_off() {
    let (ms, base) = day();
    let mut flow = Flow::default();
    flow.evaluate(&ms, today_at(base, "10:59:30"), false);
    assert_eq!(flow.showing, Showing::Nothing);
    flow.evaluate(&ms, today_at(base, "10:59:30"), true);
    assert!(matches!(flow.showing, Showing::Alert(_)));
    flow.dismiss();
    flow.evaluate(&ms, today_at(base, "11:01"), true);
    assert_eq!(flow.showing, Showing::Nothing);
}

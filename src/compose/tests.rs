use super::*;
use crate::demo;

fn now() -> Time {
    // A Wednesday, 10:18.
    let d = chrono::NaiveDate::from_ymd_opt(2026, 3, 4).unwrap().and_hms_opt(10, 18, 0).unwrap();
    chrono::TimeZone::from_local_datetime(&chrono::Local, &d).earliest().unwrap()
}

fn at(days: i64, h: i64, m: i64) -> Time {
    clock::add_days(clock::start_of_day(now()), days) + Duration::minutes(h * 60 + m)
}

fn read(text: &str) -> Parsed {
    parse(text, &demo::contacts(), now())
}

#[test]
fn a_person_a_day_and_a_time() {
    let p = read("Design sync with Priya tomorrow at 3pm");
    assert_eq!(p.title, "Design sync");
    assert_eq!(p.people.len(), 1);
    assert_eq!(p.people[0].email, "priya.shah@browserstack.com");
    assert_eq!(p.date, Some(at(1, 15, 0)));
    assert!(p.has_time);
    assert_eq!(p.minutes, None);
}

#[test]
fn durations_and_several_people() {
    let p = read("Sync with Priya and Rahul tomorrow 45m");
    assert_eq!(p.title, "Sync");
    assert_eq!(p.people.iter().map(|p| p.first_name()).collect::<Vec<_>>(), ["Priya", "Rahul"]);
    assert_eq!(p.minutes, Some(45));
    assert_eq!(p.date, Some(at(1, 0, 0)));
    assert!(!p.has_time);
    assert_eq!(read("Retro for 1.5 hours").minutes, Some(90));
    assert_eq!(read("Coffee for half an hour").minutes, Some(30));
}

#[test]
fn unknown_names_are_kept_to_ask_about() {
    let p = read("Sync with Sanket today at 6.30");
    assert_eq!(p.unknown, ["Sanket"]);
    assert_eq!(p.title, "Sync with Sanket");
    assert_eq!(p.date, Some(at(0, 18, 30)));
    assert!(read("Chat with Sanket about Q4").unknown == ["Sanket"]);
}

#[test]
fn emails_invite_whoever_they_name() {
    let p = read("Chat with sam@acme.com friday");
    assert_eq!(p.people[0].email, "sam@acme.com");
    assert_eq!(p.title, "Chat");
    assert_eq!(p.date, Some(at(2, 0, 0)));
}

#[test]
fn times_people_type() {
    let p = read("Lunch at noon for 1 hour");
    assert_eq!((p.title.as_str(), p.date, p.minutes), ("Lunch", Some(at(0, 12, 0)), Some(60)));
    let p = read("Planning 3-4pm next wednesday");
    assert_eq!((p.title.as_str(), p.date, p.minutes), ("Planning", Some(at(7, 15, 0)), Some(60)));
    let p = read("Standup at 9:30 on monday");
    assert_eq!((p.title.as_str(), p.date), ("Standup", Some(at(5, 9, 30))));
    let p = read("Review the Q4 roadmap v2");
    assert_eq!((p.title.as_str(), p.date), ("Review the Q4 roadmap v2", None));
    assert_eq!(read("Drinks tonight").date, Some(at(0, 20, 0)));
}

#[test]
fn tokens_cover_what_was_understood() {
    let text = "Design sync with Priya tomorrow at 3pm 45m";
    let p = parse(text, &demo::contacts(), now());
    let mut got: Vec<&str> = p.tokens.iter().map(|r| &text[r.clone()]).collect();
    got.sort();
    assert_eq!(got, ["3pm", "45m", "Priya", "tomorrow"]);
}

fn plan(text: &str) -> Plan {
    let c = Compose { text: TextEdit::new(text), ..Compose::default() };
    c.plan(&demo::contacts(), now(), "you@browserstack.com", |id, day| (id != "you@browserstack.com").then(|| demo::busy(id, day)))
}

#[test]
fn a_clash_suggests_the_nearest_free_times() {
    let p = plan("Design sync with Priya tomorrow at 3pm");
    assert_eq!(p.start, Some(at(1, 15, 0)));
    assert_eq!(p.conflicts, ["Priya"]);
    // Priya's free 14:00–15:00 and 16:00–17:00 near three.
    assert_eq!(p.suggestions[..2], [at(1, 14, 30), at(1, 16, 0)]);
    let ok = plan("Design sync with Priya tomorrow at 4pm");
    assert!(ok.conflicts.is_empty());
}

#[test]
fn no_time_takes_the_first_free_slot() {
    let p = plan("Sync with Priya and Rahul tomorrow 45m");
    assert_eq!(p.minutes, 45);
    // Priya is busy until 10:45, Rahul from 11; the first 45 free minutes start at 12.
    assert_eq!(p.start, Some(at(1, 12, 0)));
    assert!(p.conflicts.is_empty());
    assert_eq!(p.title, "Sync");
    assert_eq!(plan("with Priya").title, "Meeting with Priya");
}

#[test]
fn a_time_already_gone_means_tomorrow() {
    let p = plan("Catch up at 9am");
    assert_eq!(p.start, Some(at(1, 9, 0)));
    let today = plan("Catch up today at 9am");
    assert_eq!(today.start, Some(at(0, 9, 0)));
}

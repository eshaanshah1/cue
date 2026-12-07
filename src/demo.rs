//! The mockups' meetings, for `--demo`, `--snapshot` and the tests: the Swift app's demo day.

use crate::clock::{self, Time};
use crate::google::FreeBusy;
use crate::meeting::{Known, Meeting, MeetingLink};
use crate::people::Person;

/// You, in the demo.
pub const YOU: &str = "you@browserstack.com";

/// Category indices (`Colors::categories`): the Swift demo's calendar colours, mapped as
/// `meeting::category_for` maps them (green → Moss, teal and blue → Teal, purple → Plum,
/// orange → Clay).
const MOSS: usize = 2;
const TEAL: usize = 3;
const PLUM: usize = 4;
const CLAY: usize = 0;

/// Today's and tomorrow's demo meetings, around `now`'s day.
pub fn meetings(now: Time) -> Vec<Meeting> {
    let day = clock::start_of_day(now);
    let at = |d: i64, h: i64, m: i64| clock::add_days(day, d) + chrono::Duration::minutes(h * 60 + m);
    let meet = MeetingLink::new("https://meet.google.com/kxq-wmbt-zpa", "Google Meet").reading(&[], Known::default());
    let zoom = MeetingLink::new("https://zoom.us/j/84329156720?pwd=dGVzdA", "Zoom").reading(&[Some("Passcode: 482913")], Known::default());
    let team = ["Rahul Kumar", "Priya Shah", "Aman Mehta", "Neha Joshi", "Vikram Tiwari", "Sara Lee"];
    let m = |title: &str, d: i64, (sh, sm): (i64, i64), (eh, em): (i64, i64), category: usize, calendar: &str, link: Option<&MeetingLink>, people: &[&str]| {
        let mut x = Meeting::new(title, title, at(d, sh, sm), at(d, eh, em), category, calendar);
        x.link = link.cloned();
        x.calendar_id = Some("demo".into());
        x.people = people
            .iter()
            .enumerate()
            .map(|(i, n)| Person { status: Some("accepted".into()), organizer: i == 0, ..Person::demo(n) })
            .chain([Person { status: Some("accepted".into()), is_self: true, ..Person::new(YOU, None) }])
            .collect();
        x.self_status = Some("accepted".into());
        x.can_modify = true;
        x
    };
    let room = |mut x: Meeting, r: &str| {
        x.room = Some(r.to_owned());
        x
    };
    let mut one_on_one = m("1:1 with Rahul", 0, (14, 30), (15, 0), TEAL, "Work", Some(&meet), &["Rahul Kumar"]);
    one_on_one.notes = Some("Agenda: Q4 goals, Private Cloud on-call rotation, and the MOBPC triage backlog.".into());
    vec![
        m("Inbox and PR reviews", 0, (9, 0), (9, 30), MOSS, "Focus", None, &[]),
        m("MOBPC ticket grooming", 0, (9, 45), (10, 15), TEAL, "Ops", Some(&meet), &team),
        room(m("Mobile platform standup", 0, (10, 30), (10, 45), TEAL, "Work", Some(&meet), &team), "BLR 3F Everest"),
        m("AI Harness sync", 0, (11, 0), (11, 45), PLUM, "AI Harness", Some(&zoom), &team),
        m("Lunch", 0, (13, 0), (14, 0), CLAY, "Personal", None, &[]),
        one_on_one,
        m("Private Cloud design review", 0, (16, 0), (17, 0), TEAL, "Work", Some(&meet), &team),
        room(m("Hiring debrief", 0, (17, 0), (17, 30), TEAL, "Work", None, &team), "Room 2A"),
        m("Mobile platform standup", 1, (10, 30), (10, 45), TEAL, "Work", Some(&meet), &team),
        m("Pulse dashboard demo", 1, (15, 0), (16, 0), PLUM, "AI Harness", Some(&meet), &team),
    ]
}

/// A time on `now`'s day, `hh:mm[:ss]`, for tests and snapshots.
pub fn today_at(now: Time, hms: &str) -> Time {
    let p: Vec<i64> = hms.split(':').map(|x| x.parse().unwrap()).collect();
    clock::start_of_day(now) + chrono::Duration::seconds(p[0] * 3600 + p[1] * 60 + p.get(2).copied().unwrap_or(0))
}

/// People you've met with lately, as the demo's contacts.
pub fn contacts() -> Vec<Person> {
    ["Priya Shah", "Rahul Kumar", "Aman Mehta", "Neha Joshi", "Vikram Tiwari"].into_iter().map(Person::demo).collect()
}

/// A guest's busy time on `day`, as the Swift demo had it.
pub fn busy(email: &str, day: Time) -> FreeBusy {
    let midnight = clock::start_of_day(day);
    let iv = |(ah, am): (i64, i64), (bh, bm): (i64, i64)| (midnight + chrono::Duration::minutes(ah * 60 + am), midnight + chrono::Duration::minutes(bh * 60 + bm));
    let busy = if email.starts_with("priya") {
        vec![iv((9, 30), (10, 45)), iv((15, 0), (16, 0)), iv((17, 0), (18, 0))]
    } else if email.starts_with("rahul") {
        vec![iv((10, 30), (10, 45)), iv((11, 0), (12, 0)), iv((13, 30), (14, 0)), iv((16, 30), (17, 30))]
    } else if email.starts_with("aman") {
        vec![iv((10, 30), (10, 45)), iv((11, 0), (11, 45)), iv((14, 0), (15, 0))]
    } else if email.starts_with("neha") {
        vec![iv((10, 30), (10, 45)), iv((11, 0), (11, 45)), iv((17, 0), (18, 0))]
    } else {
        vec![iv((10, 30), (10, 45)), iv((15, 0), (16, 0))]
    };
    FreeBusy { busy, unavailable: false }
}

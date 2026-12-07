//! The mockups' meetings, for `--demo`, `--snapshot` and the tests: the Swift app's demo day.

use crate::clock::{self, Time};
use crate::meeting::{Known, Meeting, MeetingLink};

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
    let m = |title: &str, d: i64, (sh, sm): (i64, i64), (eh, em): (i64, i64), category: usize, calendar: &str, link: Option<&MeetingLink>| Meeting {
        id: title.to_owned(),
        title: title.to_owned(),
        start: at(d, sh, sm),
        end: at(d, eh, em),
        category,
        calendar_name: calendar.to_owned(),
        link: link.cloned(),
        web_url: None,
        room: None,
    };
    let room = |mut x: Meeting, r: &str| {
        x.room = Some(r.to_owned());
        x
    };
    vec![
        m("Inbox and PR reviews", 0, (9, 0), (9, 30), MOSS, "Focus", None),
        m("MOBPC ticket grooming", 0, (9, 45), (10, 15), TEAL, "Ops", Some(&meet)),
        room(m("Mobile platform standup", 0, (10, 30), (10, 45), TEAL, "Work", Some(&meet)), "BLR 3F Everest"),
        m("AI Harness sync", 0, (11, 0), (11, 45), PLUM, "AI Harness", Some(&zoom)),
        m("Lunch", 0, (13, 0), (14, 0), CLAY, "Personal", None),
        m("1:1 with Rahul", 0, (14, 30), (15, 0), TEAL, "Work", Some(&meet)),
        m("Private Cloud design review", 0, (16, 0), (17, 0), TEAL, "Work", Some(&meet)),
        room(m("Hiring debrief", 0, (17, 0), (17, 30), TEAL, "Work", None), "Room 2A"),
        m("Mobile platform standup", 1, (10, 30), (10, 45), TEAL, "Work", Some(&meet)),
        m("Pulse dashboard demo", 1, (15, 0), (16, 0), PLUM, "AI Harness", Some(&meet)),
    ]
}

/// A time on `now`'s day, `hh:mm[:ss]`, for tests and snapshots.
pub fn today_at(now: Time, hms: &str) -> Time {
    let p: Vec<i64> = hms.split(':').map(|x| x.parse().unwrap()).collect();
    clock::start_of_day(now) + chrono::Duration::seconds(p[0] * 3600 + p[1] * 60 + p.get(2).copied().unwrap_or(0))
}

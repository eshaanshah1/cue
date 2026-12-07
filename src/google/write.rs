//! Writing to Google Calendar: create, change and delete events. Google emails the guests about
//! each (`sendUpdates=all`), as Calendar's own "Send" does.

use serde_json::{Map, Value, json};

use super::{BASE, GoogleError, enc, send};
use crate::clock::Time;
use crate::people::Person;

/// A new event, as compose makes it.
#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub title: String,
    pub start: Time,
    pub end: Time,
    pub attendees: Vec<Person>,
    /// Add a Google Meet call.
    pub meet: bool,
    pub notes: Option<String>,
}

/// The body that creates `d`.
pub fn insert_body(d: &Draft, request_id: &str) -> Value {
    let mut body = json!({
        "summary": d.title,
        "start": time(d.start),
        "end": time(d.end),
        "attendees": d.attendees.iter().map(|p| json!({ "email": p.email })).collect::<Vec<_>>(),
    });
    if let Some(notes) = d.notes.as_deref().filter(|n| !n.is_empty()) {
        body["description"] = json!(notes);
    }
    if d.meet {
        body["conferenceData"] = json!({ "createRequest": { "requestId": request_id, "conferenceSolutionKey": { "type": "hangoutsMeet" } } });
    }
    body
}

pub fn insert(d: &Draft, calendar_id: &str, token: &str) -> Result<(), GoogleError> {
    let url = format!("{BASE}/calendars/{}/events?conferenceDataVersion=1&sendUpdates=all&fields=id", enc(calendar_id));
    send("POST", &url, Some(&insert_body(d, &request_id())), token).map(drop)
}

/// Changes only the keys in `changes`.
pub fn patch(calendar_id: &str, event_id: &str, changes: &Map<String, Value>, token: &str) -> Result<(), GoogleError> {
    let url = format!("{BASE}/calendars/{}/events/{}?sendUpdates=all&fields=id", enc(calendar_id), enc(event_id));
    send("PATCH", &url, Some(&Value::Object(changes.clone())), token).map(drop)
}

pub fn delete(calendar_id: &str, event_id: &str, token: &str) -> Result<(), GoogleError> {
    let url = format!("{BASE}/calendars/{}/events/{}?sendUpdates=all", enc(calendar_id), enc(event_id));
    send("DELETE", &url, None, token).map(drop)
}

/// A start or end: the moment, and the zone it was made in (for recurring events and DST).
pub fn time(t: Time) -> Value {
    let mut v = json!({ "dateTime": t.to_rfc3339() });
    if let Ok(zone) = iana_time_zone::get_timezone() {
        v["timeZone"] = json!(zone);
    }
    v
}

/// The guest list as Google takes it back: everyone's reply, note and name kept.
pub fn attendees_body(people: &[Person]) -> Value {
    Value::Array(
        people
            .iter()
            .map(|p| {
                let mut a = json!({ "email": p.email });
                if let Some(s) = &p.status {
                    a["responseStatus"] = json!(s);
                }
                if p.optional {
                    a["optional"] = json!(true);
                }
                if let Some(n) = &p.name {
                    a["displayName"] = json!(n);
                }
                if let Some(c) = &p.comment {
                    a["comment"] = json!(c);
                }
                a
            })
            .collect(),
    )
}

/// A fresh id for a Meet request, so a retry doesn't make a second call.
fn request_id() -> String {
    let mut b = [0u8; 16];
    getrandom::fill(&mut b).expect("the system's random source");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drafts_ask_for_meet_and_invite_by_email() {
        let now = crate::clock::now();
        let d = Draft { title: "Design sync".into(), start: now, end: now, attendees: vec![Person::demo("Priya Shah")], meet: true, notes: None };
        let b = insert_body(&d, "r1");
        assert_eq!(b["summary"], "Design sync");
        assert_eq!(b["attendees"][0]["email"], "priya.shah@browserstack.com");
        assert_eq!(b["conferenceData"]["createRequest"]["conferenceSolutionKey"]["type"], "hangoutsMeet");
        assert!(b.get("description").is_none());
        let plain = insert_body(&Draft { meet: false, ..d }, "r2");
        assert!(plain.get("conferenceData").is_none());
    }

    #[test]
    fn attendees_keep_replies_and_notes() {
        let mut you = Person::new("me@x.com", None);
        you.status = Some("tentative".into());
        you.comment = Some("Could we move this?".into());
        let b = attendees_body(&[you, Person::demo("Priya Shah")]);
        assert_eq!(b[0]["responseStatus"], "tentative");
        assert_eq!(b[0]["comment"], "Could we move this?");
        assert!(b[0].get("displayName").is_none());
        assert_eq!(b[1]["displayName"], "Priya Shah");
    }
}

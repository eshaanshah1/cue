//! Google Calendar, read-only for now: sign-in (`auth`), the calendar list and today's and
//! tomorrow's events, trimmed with `fields` so each poll is a few KB. No disk cache, no cookies:
//! Cue keeps nothing from the network on disk.

pub mod auth;

use std::time::Duration;

use serde::Deserialize;

use crate::clock::{self, Time};
use crate::meeting::{self, Known, Meeting, MeetingLink};

#[derive(Clone, Debug, PartialEq)]
pub enum GoogleError {
    Cancelled,
    TimedOut,
    StateMismatch,
    Denied(String),
    NoRefreshToken,
    NoCalendarAccess,
    Expired,
    Keychain(String),
    Http(u16),
    Network(String),
}

impl std::fmt::Display for GoogleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            GoogleError::Cancelled => "Sign-in was cancelled.",
            GoogleError::TimedOut => "Sign-in timed out. Try again.",
            GoogleError::StateMismatch => "Sign-in response didn’t match. Try again.",
            GoogleError::Denied(e) if e == "access_denied" => "Google access wasn’t allowed.",
            GoogleError::Denied(e) => return write!(f, "Google said: {e}"),
            GoogleError::NoRefreshToken => "Google didn’t return a sign-in token. Try again.",
            GoogleError::NoCalendarAccess => "Cue didn’t get calendar access. Sign in again and tick the calendar box.",
            GoogleError::Expired => "Your Google sign-in expired.",
            GoogleError::Keychain(e) => return write!(f, "Couldn’t save the sign-in to the Keychain: {e}"),
            GoogleError::Http(code) => return write!(f, "Google returned an error ({code})."),
            GoogleError::Network(_) => "Couldn’t reach Google. Check your connection.",
        })
    }
}

const BASE: &str = "https://www.googleapis.com/calendar/v3";
const EVENT_FIELDS: &str = "id,iCalUID,summary,status,eventType,start(dateTime),end(dateTime),hangoutLink,location,description,htmlLink,conferenceData(conferenceId,entryPoints(entryPointType,uri,meetingCode,passcode,password),conferenceSolution(name)),attendees(email,self,responseStatus,resource,displayName)";

/// One HTTP client: 20-second timeouts, statuses as values rather than errors.
fn agent() -> ureq::Agent {
    ureq::Agent::config_builder().http_status_as_error(false).timeout_global(Some(Duration::from_secs(20))).build().new_agent()
}

/// Percent-encodes everything but RFC 3986's unreserved characters.
fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn form(params: &[(&str, &str)]) -> String {
    params.iter().map(|(k, v)| format!("{k}={}", enc(v))).collect::<Vec<_>>().join("&")
}

fn get<T: for<'de> Deserialize<'de>>(url: &str, token: &str) -> Result<T, GoogleError> {
    let mut res = agent().get(url).header("Authorization", &format!("Bearer {token}")).call().map_err(|e| GoogleError::Network(e.to_string()))?;
    let status = res.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(if status == 401 { GoogleError::Expired } else { GoogleError::Http(status) });
    }
    let body = res.body_mut().read_to_string().map_err(|e| GoogleError::Network(e.to_string()))?;
    serde_json::from_str(&body).map_err(|e| GoogleError::Network(e.to_string()))
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Calendar {
    pub id: String,
    summary: Option<String>,
    summary_override: Option<String>,
    background_color: Option<String>,
    selected: Option<bool>,
    pub primary: Option<bool>,
    hidden: Option<bool>,
}

impl Calendar {
    pub fn name(&self) -> &str {
        self.summary_override.as_deref().or(self.summary.as_deref()).unwrap_or(&self.id)
    }

    /// Calendars ticked in Google Calendar's own sidebar show.
    pub fn shown(&self) -> bool {
        self.selected == Some(true) && self.hidden != Some(true)
    }

    pub fn category(&self) -> usize {
        meeting::category_for(self.background_color.as_deref().and_then(meeting::hex_rgb), &self.id)
    }
}

pub fn calendars(token: &str) -> Result<Vec<Calendar>, GoogleError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        items: Option<Vec<Calendar>>,
        next_page_token: Option<String>,
    }
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let mut url = format!("{BASE}/users/me/calendarList?maxResults=250&fields={}", enc("items(id,summary,summaryOverride,backgroundColor,selected,primary,hidden),nextPageToken"));
        if let Some(t) = &page_token {
            url.push_str(&format!("&pageToken={}", enc(t)));
        }
        let page: Page = get(&url, token)?;
        out.extend(page.items.unwrap_or_default());
        page_token = page.next_page_token;
        if page_token.is_none() {
            return Ok(out);
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    id: String,
    #[serde(rename = "iCalUID")]
    ical_uid: Option<String>,
    summary: Option<String>,
    status: Option<String>,
    event_type: Option<String>,
    start: Option<When>,
    end: Option<When>,
    hangout_link: Option<String>,
    location: Option<String>,
    description: Option<String>,
    html_link: Option<String>,
    conference_data: Option<Conference>,
    attendees: Option<Vec<Attendee>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct When {
    date_time: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Conference {
    conference_id: Option<String>,
    entry_points: Option<Vec<Entry>>,
    conference_solution: Option<Solution>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    entry_point_type: Option<String>,
    uri: Option<String>,
    meeting_code: Option<String>,
    passcode: Option<String>,
    password: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
struct Solution {
    name: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Attendee {
    #[serde(rename = "self")]
    is_self: Option<bool>,
    response_status: Option<String>,
    resource: Option<bool>,
    display_name: Option<String>,
    email: Option<String>,
}

impl Event {
    /// The key that tells the same event on two calendars apart from two events.
    pub fn dedupe_key(&self, start: Time) -> String {
        format!("{}|{}", self.ical_uid.as_deref().unwrap_or(&self.id), start.timestamp())
    }
}

/// The calendar's timed events from `from` to `to`, one occurrence per recurring event.
pub fn events(calendar_id: &str, from: Time, to: Time, token: &str) -> Result<Vec<Event>, GoogleError> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Page {
        items: Option<Vec<Event>>,
        next_page_token: Option<String>,
    }
    let mut out = Vec::new();
    let mut page_token: Option<String> = None;
    loop {
        let mut url = format!(
            "{BASE}/calendars/{}/events?timeMin={}&timeMax={}&singleEvents=true&orderBy=startTime&maxResults=250&fields={}",
            enc(calendar_id),
            enc(&from.to_rfc3339()),
            enc(&to.to_rfc3339()),
            enc(&format!("items({EVENT_FIELDS}),nextPageToken")),
        );
        if let Some(t) = &page_token {
            url.push_str(&format!("&pageToken={}", enc(t)));
        }
        let page: Page = get(&url, token)?;
        out.extend(page.items.unwrap_or_default());
        page_token = page.next_page_token;
        if page_token.is_none() {
            return Ok(out);
        }
    }
}

fn date(s: Option<&str>) -> Option<Time> {
    chrono::DateTime::parse_from_rfc3339(s?).ok().map(|d| d.with_timezone(&chrono::Local))
}

/// The event as a meeting, or `None` for anything that shouldn't show: all-day (or a whole day's
/// worth), cancelled, declined, a working location, out of office.
pub fn meeting(e: &Event, calendar: &Calendar) -> Option<Meeting> {
    if e.status.as_deref() == Some("cancelled") || matches!(e.event_type.as_deref(), Some("workingLocation" | "outOfOffice")) {
        return None;
    }
    let start = date(e.start.as_ref()?.date_time.as_deref())?;
    let end = date(e.end.as_ref()?.date_time.as_deref())?;
    let attendees = e.attendees.as_deref().unwrap_or_default();
    if meeting::covers_day(start, end) || attendees.iter().any(|a| a.is_self == Some(true) && a.response_status.as_deref() == Some("declined")) {
        return None;
    }
    let notes = meeting::plain_text(e.description.as_deref());
    let conf = e.conference_data.as_ref();
    let video = conf.and_then(|c| c.entry_points.as_ref()).and_then(|eps| eps.iter().find(|p| p.entry_point_type.as_deref() == Some("video")));
    let (link, known) = if let Some(uri) = video.and_then(|v| v.uri.clone()) {
        let name = conf.and_then(|c| c.conference_solution.as_ref()).and_then(|s| s.name.clone()).unwrap_or_else(|| "Video call".into());
        let link = MeetingLink::new(uri, if name.starts_with("Zoom") { "Zoom".to_owned() } else { name });
        // conferenceId is the Meet code or Zoom ID; for other add-ons it can be an opaque thread ID.
        let id = matches!(link.kind(), meeting::CallKind::Meet | meeting::CallKind::Zoom).then(|| conf.and_then(|c| c.conference_id.clone())).flatten();
        let v = video.expect("found above");
        (Some(link), Known { meeting_code: v.meeting_code.clone().or(id), passcode: v.passcode.clone().or(v.password.clone()) })
    } else if let Some(meet) = &e.hangout_link {
        (Some(MeetingLink::new(meet.clone(), "Google Meet")), Known::default())
    } else {
        (meeting::detect(&[e.location.as_deref(), e.description.as_deref()]), Known::default())
    };
    let link = link.map(|l| l.reading(&[e.location.as_deref(), notes.as_deref()], known));
    let rooms: Vec<&str> = attendees
        .iter()
        .filter(|a| a.resource == Some(true) && a.response_status.as_deref() != Some("declined"))
        .filter_map(|a| a.display_name.as_deref().or(a.email.as_deref()))
        .collect();
    Some(Meeting {
        id: e.id.clone(),
        title: e.summary.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into()),
        start,
        end,
        category: calendar.category(),
        calendar_name: calendar.name().to_owned(),
        link,
        web_url: e.html_link.clone(),
        room: if rooms.is_empty() { meeting::place(e.location.as_deref()) } else { Some(rooms.join(", ")) },
    })
}

/// The window Cue reads: from today's midnight to tomorrow's end.
pub fn window(now: Time) -> (Time, Time) {
    let today = clock::start_of_day(now);
    (today, clock::add_days(today, 2))
}

/// Every shown calendar's meetings in the window, primary first (so an event on several
/// calendars keeps your own calendar's colour), deduplicated and in order.
pub fn fetch(token: &str, now: Time) -> Result<Vec<Meeting>, GoogleError> {
    let mut chosen: Vec<Calendar> = calendars(token)?.into_iter().filter(Calendar::shown).collect();
    chosen.sort_by_key(|c| if c.primary == Some(true) { 0 } else { 1 });
    let (from, to) = window(now);
    let results: Vec<Result<Vec<Event>, GoogleError>> = std::thread::scope(|scope| {
        let handles: Vec<_> = chosen.iter().map(|c| scope.spawn(move || events(&c.id, from, to, token))).collect();
        handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(GoogleError::Network("worker panicked".into())))).collect()
    });
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for (calendar, events) in chosen.iter().zip(results) {
        for e in events? {
            if let Some(m) = meeting(&e, calendar)
                && seen.insert(e.dedupe_key(m.start))
            {
                out.push(m);
            }
        }
    }
    out.sort_by(|a, b| (a.start, a.end).cmp(&(b.start, b.end)));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn calendar() -> Calendar {
        serde_json::from_str(r##"{"id":"me@example.com","summary":"Work","backgroundColor":"#4285f4","selected":true,"primary":true}"##).unwrap()
    }

    #[test]
    fn events_become_meetings() {
        let e: Event = serde_json::from_str(
            r#"{"id":"e1","summary":"Standup","start":{"dateTime":"2026-03-04T10:30:00+05:30"},"end":{"dateTime":"2026-03-04T10:45:00+05:30"},
                "conferenceData":{"conferenceId":"kxq-wmbt-zpa","entryPoints":[{"entryPointType":"video","uri":"https://meet.google.com/kxq-wmbt-zpa"}],"conferenceSolution":{"name":"Google Meet"}},
                "attendees":[{"email":"me@example.com","self":true,"responseStatus":"accepted"},{"email":"room@resource.calendar.google.com","resource":true,"displayName":"BLR 3F Everest","responseStatus":"accepted"}],
                "htmlLink":"https://www.google.com/calendar/event?eid=x"}"#,
        )
        .unwrap();
        let m = meeting(&e, &calendar()).unwrap();
        assert_eq!(m.title, "Standup");
        assert_eq!(m.category, 3);
        assert_eq!(m.calendar_name, "Work");
        assert_eq!(m.room.as_deref(), Some("BLR 3F Everest"));
        let link = m.link.unwrap();
        assert_eq!(link.service, "Google Meet");
        assert_eq!(link.codes[0].value, "kxq-wmbt-zpa");
    }

    #[test]
    fn declined_cancelled_and_all_day_events_drop_out() {
        let declined: Event = serde_json::from_str(r#"{"id":"d","start":{"dateTime":"2026-03-04T10:00:00Z"},"end":{"dateTime":"2026-03-04T11:00:00Z"},"attendees":[{"self":true,"responseStatus":"declined"}]}"#).unwrap();
        assert!(meeting(&declined, &calendar()).is_none());
        let cancelled: Event = serde_json::from_str(r#"{"id":"c","status":"cancelled","start":{"dateTime":"2026-03-04T10:00:00Z"},"end":{"dateTime":"2026-03-04T11:00:00Z"}}"#).unwrap();
        assert!(meeting(&cancelled, &calendar()).is_none());
        let all_day: Event = serde_json::from_str(r#"{"id":"a","start":{"date":"2026-03-04"},"end":{"date":"2026-03-05"}}"#).unwrap();
        assert!(meeting(&all_day, &calendar()).is_none());
        let ooo: Event = serde_json::from_str(r#"{"id":"o","eventType":"outOfOffice","start":{"dateTime":"2026-03-04T10:00:00Z"},"end":{"dateTime":"2026-03-04T11:00:00Z"}}"#).unwrap();
        assert!(meeting(&ooo, &calendar()).is_none());
    }

    #[test]
    fn links_in_descriptions_count_when_google_has_none() {
        let e: Event = serde_json::from_str(r#"{"id":"z","summary":"Sync","start":{"dateTime":"2026-03-04T10:00:00Z"},"end":{"dateTime":"2026-03-04T11:00:00Z"},"description":"Join <a href=\"https://zoom.us/j/123456789\">here</a><br>Passcode: 99"}"#).unwrap();
        let link = meeting(&e, &calendar()).unwrap().link.unwrap();
        assert_eq!(link.service, "Zoom");
        assert_eq!(link.codes.len(), 2);
    }
}

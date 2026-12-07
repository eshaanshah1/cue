//! Google: sign-in (`auth`); the calendar list and today's and tomorrow's events, trimmed with
//! `fields` so each poll is a few KB; writing back (create, edit, move, reply, delete); free/busy;
//! and the People and Cloud Identity APIs for coworkers and groups (`people`). No disk cache, no
//! cookies: Cue keeps nothing from the network on disk.

pub mod auth;
pub mod people;
pub mod write;

use std::time::Duration;

use serde::Deserialize;

use crate::clock::{self, Time};
use crate::meeting::{self, Known, Meeting, MeetingLink};
use crate::people::Person;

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
    /// The sign-in can read the calendar but not change it (one from before Cue asked).
    NeedsWriteAccess,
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
            GoogleError::NeedsWriteAccess => "Cue needs permission to change your calendar.",
        })
    }
}

const BASE: &str = "https://www.googleapis.com/calendar/v3";
const EVENT_FIELDS: &str = "id,iCalUID,summary,status,eventType,start(dateTime),end(dateTime),hangoutLink,location,description,htmlLink,conferenceData(conferenceId,entryPoints(entryPointType,uri,meetingCode,passcode,password),conferenceSolution(name)),attendees(email,displayName,self,responseStatus,resource,optional,organizer,comment),organizer(self),guestsCanModify";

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
    let body = send("GET", url, None, token)?;
    serde_json::from_str(&body).map_err(|e| GoogleError::Network(e.to_string()))
}

/// One request; the body as text when Google says yes. A 403 for want of a scope is
/// [`GoogleError::NeedsWriteAccess`], which sends the user to the permission screen.
fn send(method: &str, url: &str, body: Option<&serde_json::Value>, token: &str) -> Result<String, GoogleError> {
    let (status, text) = request(method, url, body, token)?;
    if !(200..300).contains(&status) {
        return Err(status_error(status, &text));
    }
    Ok(text)
}

/// The status and body, whatever the status.
fn request(method: &str, url: &str, body: Option<&serde_json::Value>, token: &str) -> Result<(u16, String), GoogleError> {
    let agent = agent();
    let auth = format!("Bearer {token}");
    let net = |e: ureq::Error| GoogleError::Network(e.to_string());
    let mut res = match (method, body) {
        ("GET", _) => agent.get(url).header("Authorization", &auth).call().map_err(net)?,
        ("DELETE", _) => agent.delete(url).header("Authorization", &auth).call().map_err(net)?,
        ("POST", b) => agent.post(url).header("Authorization", &auth).header("Content-Type", "application/json").send(b.map(|b| b.to_string()).unwrap_or_default()).map_err(net)?,
        (_, b) => agent.patch(url).header("Authorization", &auth).header("Content-Type", "application/json").send(b.map(|b| b.to_string()).unwrap_or_default()).map_err(net)?,
    };
    let status = res.status().as_u16();
    let text = res.body_mut().read_to_string().unwrap_or_default();
    Ok((status, text))
}

fn status_error(status: u16, body: &str) -> GoogleError {
    match status {
        401 => GoogleError::Expired,
        403 if body.contains("insufficient") || body.contains("ACCESS_TOKEN_SCOPE_INSUFFICIENT") => GoogleError::NeedsWriteAccess,
        _ => GoogleError::Http(status),
    }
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
    access_role: Option<String>,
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

    /// Events can be added to it and changed on it.
    pub fn writable(&self) -> bool {
        matches!(self.access_role.as_deref(), Some("owner" | "writer"))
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
        let mut url = format!("{BASE}/users/me/calendarList?maxResults=250&fields={}", enc("items(id,summary,summaryOverride,backgroundColor,selected,primary,hidden,accessRole),nextPageToken"));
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
    organizer: Option<Organizer>,
    guests_can_modify: Option<bool>,
}

#[derive(Clone, Debug, Deserialize)]
struct Organizer {
    #[serde(rename = "self")]
    is_self: Option<bool>,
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
    optional: Option<bool>,
    organizer: Option<bool>,
    comment: Option<String>,
}

impl Attendee {
    fn person(&self) -> Option<Person> {
        Some(Person {
            email: self.email.clone()?,
            name: self.display_name.clone(),
            status: self.response_status.clone(),
            is_self: self.is_self == Some(true),
            organizer: self.organizer == Some(true),
            optional: self.optional == Some(true),
            resource: self.resource == Some(true),
            comment: self.comment.clone(),
            is_group: false,
        })
    }
}

impl Event {
    /// The key that tells the same event on two calendars apart from two events.
    pub fn dedupe_key(&self, start: Time) -> String {
        format!("{}|{}", self.ical_uid.as_deref().unwrap_or(&self.id), start.timestamp())
    }
}

/// The calendar's timed events from `from` to `to`, one occurrence per recurring event.
pub fn events(calendar_id: &str, from: Time, to: Time, token: &str) -> Result<Vec<Event>, GoogleError> {
    events_with(calendar_id, from, to, token, EVENT_FIELDS)
}

fn events_with(calendar_id: &str, from: Time, to: Time, token: &str, fields: &str) -> Result<Vec<Event>, GoogleError> {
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
            enc(&format!("items({fields}),nextPageToken")),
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
    // Rooms stay in the list, so writing the guest list back never drops the booking.
    let people: Vec<Person> = attendees.iter().filter_map(Attendee::person).collect();
    let rooms: Vec<String> = people.iter().filter(|p| p.resource && p.status.as_deref() != Some("declined")).map(Person::display).collect();
    let organizer = e.organizer.as_ref().and_then(|o| o.is_self) == Some(true) || e.attendees.is_none();
    let mut m = Meeting::new(e.id.clone(), e.summary.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| "Untitled".into()), start, end, calendar.category(), calendar.name());
    m.link = link;
    m.web_url = e.html_link.clone();
    m.room = if rooms.is_empty() { meeting::place(e.location.as_deref()) } else { Some(rooms.join(", ")) };
    m.calendar_id = Some(calendar.id.clone());
    m.self_status = people.iter().find(|p| p.is_self).and_then(|p| p.status.clone());
    m.people = people;
    m.notes = notes;
    m.is_organizer = organizer;
    m.can_modify = calendar.writable() && (organizer || e.guests_can_modify == Some(true));
    Some(m)
}

/// The window Cue reads: from today's midnight to tomorrow's end.
pub fn window(now: Time) -> (Time, Time) {
    let today = clock::start_of_day(now);
    (today, clock::add_days(today, 2))
}

/// What a read brings back: the meetings, and every calendar (for where new events can go).
pub struct Read {
    pub meetings: Vec<Meeting>,
    pub calendars: Vec<Calendar>,
}

/// Every shown calendar's meetings in the window, primary first (so an event on several
/// calendars keeps your own calendar's colour), deduplicated and in order.
pub fn fetch(token: &str, now: Time) -> Result<Read, GoogleError> {
    let all = calendars(token)?;
    let mut chosen: Vec<Calendar> = all.iter().filter(|c| c.shown()).cloned().collect();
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
    Ok(Read { meetings: out, calendars: all })
}

/// Busy time on someone's calendar, or that Google won't say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FreeBusy {
    pub busy: Vec<(Time, Time)>,
    /// Their calendar isn't shared with you, or isn't on Google.
    pub unavailable: bool,
}

/// When each of `ids` (emails or calendar IDs) is busy from `from` to `to`, keyed by lowercase id.
pub fn free_busy(ids: &[String], from: Time, to: Time, token: &str) -> Result<std::collections::HashMap<String, FreeBusy>, GoogleError> {
    #[derive(Deserialize)]
    struct Span {
        start: String,
        end: String,
    }
    #[derive(Deserialize)]
    struct Cal {
        busy: Option<Vec<Span>>,
        errors: Option<Vec<serde_json::Value>>,
    }
    #[derive(Deserialize)]
    struct Answer {
        calendars: Option<std::collections::HashMap<String, Cal>>,
    }
    let body = serde_json::json!({
        "timeMin": from.to_rfc3339(),
        "timeMax": to.to_rfc3339(),
        "items": ids.iter().map(|id| serde_json::json!({ "id": id })).collect::<Vec<_>>(),
    });
    let text = send("POST", &format!("{BASE}/freeBusy"), Some(&body), token)?;
    let answer: Answer = serde_json::from_str(&text).map_err(|e| GoogleError::Network(e.to_string()))?;
    Ok(answer
        .calendars
        .unwrap_or_default()
        .into_iter()
        .map(|(id, cal)| {
            let busy = cal.busy.unwrap_or_default().iter().filter_map(|s| Some((date(Some(&s.start))?, date(Some(&s.end))?))).collect();
            (id.to_lowercase(), FreeBusy { busy, unavailable: !cal.errors.unwrap_or_default().is_empty() })
        })
        .collect())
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

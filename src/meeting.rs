//! A meeting, its call link, and what can be read out of an invite: which call app, the code you'd
//! type to join by hand, a room worth showing.

use std::sync::OnceLock;

use regex_lite::Regex;

use crate::clock::{self, Time};
use crate::people::Person;

/// A call link and the service it's on ("Google Meet", "Zoom").
#[derive(Clone, Debug, PartialEq)]
pub struct MeetingLink {
    pub url: String,
    pub service: String,
    /// What you'd type to join by hand: the Meet code, or the meeting ID and passcode.
    pub codes: Vec<CallCode>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CallCode {
    pub label: &'static str,
    pub value: String,
}

/// The call apps Cue knows by sight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallKind {
    Zoom,
    Meet,
    Teams,
    Webex,
    Slack,
    Other,
}

impl CallKind {
    pub fn of(service: &str) -> CallKind {
        let s = service.to_lowercase();
        if s.contains("zoom") {
            CallKind::Zoom
        } else if (s.contains("meet") && s.contains("google")) || s == "google meet" {
            CallKind::Meet
        } else if s.contains("teams") {
            CallKind::Teams
        } else if s.contains("webex") {
            CallKind::Webex
        } else if s.contains("slack") {
            CallKind::Slack
        } else {
            CallKind::Other
        }
    }
}

impl MeetingLink {
    pub fn new(url: impl Into<String>, service: impl Into<String>) -> MeetingLink {
        MeetingLink { url: url.into(), service: service.into(), codes: Vec::new() }
    }

    pub fn kind(&self) -> CallKind {
        CallKind::of(&self.service)
    }

    /// This link with its codes filled in from the invite's text (and any Google already split out).
    pub fn reading(mut self, texts: &[Option<&str>], known: Known) -> MeetingLink {
        self.codes = codes(&self, texts, known);
        self
    }
}

/// A meeting from either calendar, as Cue shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Meeting {
    pub id: String,
    pub title: String,
    pub start: Time,
    pub end: Time,
    /// Which of the six category colours its calendar gets (`Colors::categories`).
    pub category: usize,
    pub calendar_name: String,
    pub link: Option<MeetingLink>,
    /// The calendar's own page for it (Google's `htmlLink`), to open when there's no call.
    pub web_url: Option<String>,
    /// A booked room or a place, shown beside the call.
    pub room: Option<String>,
    /// Google only: the calendar that holds it, for writing back.
    pub calendar_id: Option<String>,
    /// Who's invited, as the calendar lists them. From Google this includes you and any rooms,
    /// so writing it back keeps both; from macOS Calendar it's everyone else.
    pub people: Vec<Person>,
    pub notes: Option<String>,
    /// Your reply: accepted, tentative, declined or needsAction.
    pub self_status: Option<String>,
    pub is_organizer: bool,
    /// Yours to change: on a calendar you can write to, and yours or open to guests' edits.
    pub can_modify: bool,
}

impl Meeting {
    /// Recurring events share an id, so the start is part of the key.
    pub fn key(&self) -> String {
        format!("{}|{}", self.id, self.start.timestamp())
    }

    pub fn is_live(&self, now: Time) -> bool {
        self.start <= now && now < self.end
    }

    /// Fits the menu bar: whole words up to about 18 characters, then an ellipsis.
    pub fn short_title(&self) -> String {
        short_title(&self.title)
    }

    /// A meeting with only these basics; the rest is filled in by whoever reads it.
    pub fn new(id: impl Into<String>, title: impl Into<String>, start: Time, end: Time, category: usize, calendar_name: impl Into<String>) -> Meeting {
        Meeting {
            id: id.into(),
            title: title.into(),
            start,
            end,
            category,
            calendar_name: calendar_name.into(),
            link: None,
            web_url: None,
            room: None,
            calendar_id: None,
            people: Vec::new(),
            notes: None,
            self_status: None,
            is_organizer: false,
            can_modify: false,
        }
    }

    /// You're on the guest list (so you can reply).
    pub fn invited(&self) -> bool {
        self.people.iter().any(|p| p.is_self)
    }

    pub fn organizer(&self) -> Option<&Person> {
        self.people.iter().find(|p| p.organizer && !p.is_self)
    }
}

pub fn short_title(title: &str) -> String {
    if title.chars().count() <= 18 {
        return title.to_owned();
    }
    let mut out = String::new();
    for word in title.split(' ') {
        let next = if out.is_empty() { word.to_owned() } else { format!("{out} {word}") };
        if next.chars().count() > 17 {
            break;
        }
        out = next;
    }
    if out.is_empty() {
        out = title.chars().take(17).collect();
    }
    out + "…"
}

/// Timed events that cover a whole day (midnight-to-midnight "Time Off", multi-day blocks) are
/// all-day events in disguise: dropped like them, so they never outrank the calls inside them.
pub fn covers_day(start: Time, end: Time) -> bool {
    if clock::secs(start, end) >= 24.0 * 3600.0 {
        return true;
    }
    let midnight = clock::start_of_day(start);
    start == midnight && end >= clock::add_days(midnight, 1)
}

/// Google descriptions are HTML; this is them as plain text.
pub fn plain_text(html: Option<&str>) -> Option<String> {
    static BREAKS: OnceLock<Regex> = OnceLock::new();
    static TAGS: OnceLock<Regex> = OnceLock::new();
    static GAPS: OnceLock<Regex> = OnceLock::new();
    let s = html.filter(|s| !s.is_empty())?;
    let s = BREAKS.get_or_init(|| Regex::new(r"(?i)<br\s*/?>|</p>|</div>|</li>").unwrap()).replace_all(s, "\n");
    let s = TAGS.get_or_init(|| Regex::new(r"<[^>]+>").unwrap()).replace_all(&s, "");
    let mut s = s.into_owned();
    for (k, v) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
        s = s.replace(k, v);
    }
    let s = GAPS.get_or_init(|| Regex::new(r"\n{3,}").unwrap()).replace_all(&s, "\n\n");
    let t = s.trim();
    (!t.is_empty()).then(|| t.to_owned())
}

/// A location worth showing: not empty, not a link, not a "join on Teams" placeholder.
pub fn place(s: Option<&str>) -> Option<String> {
    let t = s?.trim();
    let lower = t.to_lowercase();
    if t.is_empty() || t.contains("://") || lower.contains("zoom.us") || lower == "microsoft teams meeting" || lower == "google meet" {
        return None;
    }
    Some(t.to_owned())
}

fn rules() -> &'static [(&'static str, Regex)] {
    static RULES: OnceLock<Vec<(&'static str, Regex)>> = OnceLock::new();
    RULES.get_or_init(|| {
        [
            ("Google Meet", r#"https?://meet\.google\.com/[a-z]{3,}-[a-z]{3,}-[a-z]{3,}[^\s<>"']*"#),
            ("Zoom", r#"https?://(?:[\w-]+\.)?zoom\.us/(?:j|my|w|s)/[^\s<>"']+"#),
            ("Zoom", r#"zoommtg://[^\s<>"']+"#),
            ("Microsoft Teams", r#"https?://teams\.microsoft\.com/l/meetup-join/[^\s<>"']+"#),
            ("Microsoft Teams", r#"https?://teams\.live\.com/meet/[^\s<>"']+"#),
            ("Webex", r#"https?://(?:[\w-]+\.)?webex\.com/(?:meet|join|[\w-]+/j\.php)[^\s<>"']*"#),
            ("Amazon Chime", r#"https?://chime\.aws/\d+"#),
            ("Whereby", r#"https?://whereby\.com/[^\s<>"']+"#),
            ("Jitsi", r#"https?://meet\.jit\.si/[^\s<>"']+"#),
            ("Slack huddle", r#"https?://app\.slack\.com/huddle/[^\s<>"']+"#),
        ]
        .into_iter()
        .map(|(service, pattern)| (service, Regex::new(&format!("(?i){pattern}")).unwrap()))
        .collect()
    })
}

/// The first call link in `texts`, checked in order (the event's URL, its location, its notes).
pub fn detect(texts: &[Option<&str>]) -> Option<MeetingLink> {
    for text in texts.iter().flatten().filter(|t| !t.is_empty()) {
        for (service, re) in rules() {
            if let Some(m) = re.find(text) {
                let url = m.as_str().trim_end_matches([')', '.', ',', ';', ']']);
                return Some(MeetingLink::new(url, *service));
            }
        }
    }
    None
}

/// Codes Google already split out of the invite (`conferenceData.entryPoints`).
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub meeting_code: Option<String>,
    pub passcode: Option<String>,
}

fn codes(link: &MeetingLink, texts: &[Option<&str>], known: Known) -> Vec<CallCode> {
    static MEET: OnceLock<Regex> = OnceLock::new();
    static ID: OnceLock<Regex> = OnceLock::new();
    static PASS: OnceLock<Regex> = OnceLock::new();
    let text = texts.iter().flatten().copied().collect::<Vec<_>>().join("\n");
    let kind = link.kind();
    match kind {
        CallKind::Meet => {
            let meet = MEET.get_or_init(|| Regex::new(r"^[a-z]{3,}-[a-z]{3,}-[a-z]{3,}$").unwrap());
            let from_url = path_parts(&link.url).into_iter().rev().find(|p| meet.is_match(p));
            known.meeting_code.or(from_url).map(|c| vec![CallCode { label: "Code", value: c }]).unwrap_or_default()
        }
        CallKind::Zoom | CallKind::Teams | CallKind::Webex => {
            let id_re = ID.get_or_init(|| Regex::new(r"(?i)(?:meeting id|meeting number|access code)\s*[:：]?\s*(\d[\d ]{6,}\d)").unwrap());
            let pass_re = PASS.get_or_init(|| Regex::new(r"(?i)(?:pass ?code|meeting password|password)\s*[:：]\s*([^\s<>()]+)").unwrap());
            let id = known.meeting_code.or_else(|| if kind == CallKind::Zoom { zoom_id(&link.url) } else { None }).or_else(|| capture(id_re, &text));
            let id = id.map(|i| if kind == CallKind::Zoom { spaced(&i) } else { i.split_whitespace().collect::<Vec<_>>().join(" ") });
            let pass = known.passcode.or_else(|| capture(pass_re, &text));
            let mut out = Vec::new();
            if let Some(id) = id {
                out.push(CallCode { label: if kind == CallKind::Webex { "Meeting number" } else { "Meeting ID" }, value: id });
            }
            if let Some(pass) = pass {
                out.push(CallCode { label: if kind == CallKind::Webex { "Password" } else { "Passcode" }, value: pass });
            }
            out
        }
        CallKind::Slack | CallKind::Other => Vec::new(),
    }
}

fn capture(re: &Regex, text: &str) -> Option<String> {
    let v = re.captures(text)?.get(1)?.as_str().trim_matches([' ', '.', ',', ';']);
    (!v.is_empty()).then(|| v.to_owned())
}

/// The path segments of a URL, without its query or fragment.
fn path_parts(url: &str) -> Vec<String> {
    let after = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after.split(['?', '#']).next().unwrap_or("");
    path.split('/').skip(1).filter(|p| !p.is_empty()).map(str::to_owned).collect()
}

fn query(url: &str, name: &str) -> Option<String> {
    let q = url.split_once('?')?.1.split('#').next()?;
    q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_owned()))
}

/// zoom.us/j/84329156720 and zoommtg://…?confno=84329156720 both carry the ID.
fn zoom_id(url: &str) -> Option<String> {
    if let Some(n) = query(url, "confno") {
        return Some(n);
    }
    let parts = path_parts(url);
    (parts.len() >= 2 && ["j", "w", "s"].contains(&parts[0].as_str()) && parts[1].chars().all(|c| c.is_ascii_digit())).then(|| parts[1].clone())
}

/// Zoom writes IDs as 123 456 7890 or 123 4567 8901.
fn spaced(id: &str) -> String {
    let d: String = id.chars().filter(char::is_ascii_digit).collect();
    let groups: &[usize] = match d.len() {
        9 => &[3, 3, 3],
        10 => &[3, 3, 4],
        11 => &[3, 4, 4],
        _ => return id.to_owned(),
    };
    let mut out = Vec::new();
    let mut i = 0;
    for g in groups {
        out.push(&d[i..i + g]);
        i += g;
    }
    out.join(" ")
}

/// zoom.us/j/123?pwd=x → zoommtg://zoom.us/join?action=join&confno=123&pwd=x, which skips the
/// browser hop when Zoom is installed.
pub fn zoom_native(url: &str) -> Option<String> {
    if !url.starts_with("http") {
        return None;
    }
    let host = url.split_once("://")?.1.split(['/', '?', '#']).next().filter(|h| !h.is_empty()).unwrap_or("zoom.us");
    let parts = path_parts(url);
    if parts.len() < 2 || !(parts[0] == "j" || parts[0] == "w") {
        return None;
    }
    let mut out = format!("zoommtg://{host}/join?action=join&confno={}", parts[1]);
    if let Some(pwd) = query(url, "pwd") {
        out.push_str(&format!("&pwd={pwd}"));
    }
    Some(out)
}

/// The category (index into `Colors::categories`) whose hue is nearest a calendar's own colour,
/// given as sRGB. Greys have no hue worth matching, so they hash their name instead.
pub fn category_for(rgb: Option<[f32; 3]>, name: &str) -> usize {
    /// Clay, Ochre, Moss, Teal, Plum, Rose: the category tokens' hues (`studio_ui::color`).
    const HUES: [f32; 6] = [48.0, 90.0, 145.0, 200.0, 318.0, 2.0];
    if let Some([r, g, b]) = rgb {
        let [_, a, bb, _] = rune::Color { r, g, b, a: 1.0 }.to_oklab();
        if (a * a + bb * bb).sqrt() > 0.03 {
            let hue = bb.atan2(a).to_degrees().rem_euclid(360.0);
            let dist = |h: f32| {
                let d = (hue - h).abs();
                d.min(360.0 - d)
            };
            return (0..HUES.len()).min_by(|&i, &j| dist(HUES[i]).total_cmp(&dist(HUES[j]))).unwrap_or(3);
        }
    }
    name.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b.into())) as usize % HUES.len()
}

/// `#4285f4` as sRGB in 0..1.
pub fn hex_rgb(hex: &str) -> Option<[f32; 3]> {
    let s = hex.trim().trim_start_matches('#');
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some([((v >> 16) & 0xFF) as f32 / 255.0, ((v >> 8) & 0xFF) as f32 / 255.0, (v & 0xFF) as f32 / 255.0])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_titles_break_on_words() {
        assert_eq!(short_title("Mobile platform standup"), "Mobile platform…");
        assert_eq!(short_title("Lunch"), "Lunch");
        assert_eq!(short_title("Supercalifragilisticexpialidocious"), "Supercalifragilis…");
    }

    #[test]
    fn links_are_found_in_order_and_trimmed() {
        let l = detect(&[None, Some("Room 2A"), Some("Join: https://zoom.us/j/84329156720?pwd=abc). Passcode: 1234")]).unwrap();
        assert_eq!(l.service, "Zoom");
        assert_eq!(l.url, "https://zoom.us/j/84329156720?pwd=abc");
        let l = l.reading(&[Some("Passcode: 482913")], Known::default());
        assert_eq!(l.codes, vec![CallCode { label: "Meeting ID", value: "843 2915 6720".into() }, CallCode { label: "Passcode", value: "482913".into() }]);
        let meet = detect(&[Some("https://meet.google.com/kxq-wmbt-zpa")]).unwrap().reading(&[], Known::default());
        assert_eq!(meet.codes[0].value, "kxq-wmbt-zpa");
        assert!(detect(&[Some("no link here")]).is_none());
    }

    #[test]
    fn zoom_links_go_native() {
        assert_eq!(zoom_native("https://acme.zoom.us/j/123456789?pwd=xyz").as_deref(), Some("zoommtg://acme.zoom.us/join?action=join&confno=123456789&pwd=xyz"));
        assert_eq!(zoom_native("https://zoom.us/my/someone"), None);
    }

    #[test]
    fn descriptions_and_places() {
        assert_eq!(plain_text(Some("<p>Agenda<br>one &amp; two</p><p>x</p>")).as_deref(), Some("Agenda\none & two\nx"));
        assert_eq!(place(Some("https://zoom.us/j/1")), None);
        assert_eq!(place(Some(" BLR 3F Everest ")).as_deref(), Some("BLR 3F Everest"));
        assert_eq!(place(Some("Microsoft Teams Meeting")), None);
    }

    #[test]
    fn calendar_colours_pick_the_nearest_category() {
        // Google's defaults: blue → teal, purple → plum, green → moss, orange and red → clay,
        // pink → rose.
        assert_eq!(category_for(hex_rgb("#4285f4"), "Work"), 3);
        assert_eq!(category_for(hex_rgb("#8e24aa"), "AI"), 4);
        assert_eq!(category_for(hex_rgb("#33b679"), "Focus"), 2);
        assert_eq!(category_for(hex_rgb("#f4511e"), "Personal"), 0);
        assert_eq!(category_for(hex_rgb("#d50000"), "Alerts"), 0);
        assert_eq!(category_for(hex_rgb("#e91e63"), "Pink"), 5);
        // Greys hash their name, the same every time.
        assert_eq!(category_for(hex_rgb("#808080"), "Grey"), category_for(hex_rgb("#808080"), "Grey"));
    }
}

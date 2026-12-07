//! A new event from a line of text, "Design sync with Priya tomorrow at 3pm 45m": what it says
//! (`parse`), and the draft built around it (`Compose`): who's invited, the day, the time Cue
//! suggests when nobody asked for one or the one asked for clashes, and who's busy then. The Swift
//! app's `NLParser` and `ComposeModel`; its date reading was `NSDataDetector`, which this replaces
//! with the phrases people type into a calendar: today, tonight, tomorrow, weekdays, 3pm, 15:30,
//! 6.30, noon, ranges like 3-4pm.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::OnceLock;

use chrono::{Datelike, Duration, Timelike};
use regex_lite::Regex;
use rune::TextEdit;

use crate::clock::{self, Time};
use crate::google::FreeBusy;
use crate::people::{self, Person};

/// What Cue read out of the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Parsed {
    pub title: String,
    /// Byte ranges of the text Cue understood.
    pub tokens: Vec<Range<usize>>,
    /// The day (at midnight) or the moment asked for.
    pub date: Option<Time>,
    pub has_time: bool,
    pub minutes: Option<i64>,
    pub people: Vec<Person>,
    /// Words after "with" that look like names but aren't anyone Cue knows.
    pub unknown: Vec<String>,
}

const CONNECTORS: [&str; 8] = ["with", "and", "at", "on", "for", "&", ",", "from"];

fn duration_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)\b(?:for\s+)?(\d+(?:\.\d+)?)\s*(hours|hour|hrs|hr|h|minutes|minute|mins|min|m)\b|\b(?:for\s+)?(half an hour|an hour)\b").unwrap())
}

fn email_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}").unwrap())
}

fn day_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)(?:\b(?:on|for)\s+)?\b(today|tonight|tomorrow|tmrw|(next\s+)?(mon|tue|tues|wed|thu|thur|thurs|fri|sat|sun)(?:day|nesday|rsday|urday)?)\b").unwrap())
}

fn time_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)(?:\b(at|from)\s+)?\b(\d{1,2})(?:[:.](\d{2}))?\s*(am|pm|a\.m\.|p\.m\.)?(?:\s*(?:-|–|to)\s*(\d{1,2})(?:[:.](\d{2}))?\s*(am|pm|a\.m\.|p\.m\.)?)?(?:\b|$)").unwrap()
    })
}

fn part_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)(?:\b(?:at|in the|this)\s+)?\b(noon|midnight|morning|afternoon|evening)\b").unwrap())
}

/// Reads `text` against your contacts, at `now`.
pub fn parse(text: &str, contacts: &[Person], now: Time) -> Parsed {
    let mut out = Parsed::default();
    let mut drop: Vec<Range<usize>> = Vec::new();

    for c in duration_re().captures_iter(text) {
        let whole = c.get(0).expect("match").range();
        if let (Some(n), Some(unit)) = (c.get(1), c.get(2)) {
            let v: f64 = n.as_str().parse().unwrap_or(0.0);
            out.minutes = Some(if unit.as_str().to_lowercase().starts_with('h') { (v * 60.0) as i64 } else { v as i64 });
            out.tokens.push(n.start()..unit.end());
        } else if let Some(p) = c.get(3) {
            out.minutes = Some(if p.as_str().to_lowercase().starts_with("half") { 30 } else { 60 });
            out.tokens.push(p.range());
        }
        drop.push(whole);
    }

    for m in email_re().find_iter(text) {
        let e = m.as_str();
        let p = contacts.iter().find(|c| c.email.eq_ignore_ascii_case(e)).cloned().unwrap_or_else(|| Person::new(e, None));
        add(p, &mut out.people);
        out.tokens.push(m.range());
        drop.push(m.range());
    }

    // Dates are read with durations and emails blanked out, so "45m" isn't read as a time.
    let masked_text = masked(text, &drop);
    let (date, has_time, span_minutes, ranges) = when(&masked_text, now);
    out.date = date;
    out.has_time = has_time;
    if out.minutes.is_none() {
        out.minutes = span_minutes;
    }
    for (whole, token) in ranges {
        out.tokens.push(token);
        drop.push(whole);
    }

    names(text, contacts, &mut out, &mut drop);
    out.title = clean_title(&masked(text, &drop));
    out
}

/// The day and time in `text`: the date, whether it has a time, the minutes a range covers, and
/// each phrase's range (with its "at" or "on") and the part of it worth tinting.
#[allow(clippy::type_complexity)]
fn when(text: &str, now: Time) -> (Option<Time>, bool, Option<i64>, Vec<(Range<usize>, Range<usize>)>) {
    let mut ranges = Vec::new();
    let today = clock::start_of_day(now);
    let mut day: Option<Time> = None;
    let mut tonight = false;
    if let Some(c) = day_re().captures(text) {
        let word = c.get(1).expect("day word");
        let w = word.as_str().to_lowercase();
        day = Some(match w.as_str() {
            "today" => today,
            "tonight" => {
                tonight = true;
                today
            }
            "tomorrow" | "tmrw" => clock::add_days(today, 1),
            _ => {
                let target = weekday(&c.get(3).map(|m| m.as_str().to_lowercase()).unwrap_or_default());
                let ahead = (target + 7 - now.weekday().num_days_from_monday() as i64) % 7;
                let ahead = if c.get(2).is_some() && ahead == 0 { 7 } else { ahead };
                clock::add_days(today, ahead)
            }
        });
        ranges.push((c.get(0).expect("match").range(), word.range()));
    }

    let mut at: Option<(u32, u32)> = None;
    let mut minutes = None;
    for c in time_re().captures_iter(text) {
        let whole = c.get(0).expect("match");
        // Inside a word ("Q4", "v2") or a phrase already read: not a time.
        if ranges.iter().any(|(r, _)| r.start < whole.end() && whole.start() < r.end) {
            continue;
        }
        let h: u32 = c[2].parse().unwrap_or(99);
        let m: u32 = c.get(3).map_or(0, |m| m.as_str().parse().unwrap_or(99));
        let mer = c.get(4).map(|m| m.as_str().to_lowercase());
        let end = c.get(5).map(|e| (e.as_str().parse::<u32>().unwrap_or(99), c.get(6).map_or(0, |m| m.as_str().parse().unwrap_or(99)), c.get(7).map(|m| m.as_str().to_lowercase())));
        let said_at = c.get(1).is_some();
        // A bare number is a time only after "at", with a colon, with am/pm or as a range.
        if !(said_at || c.get(3).is_some() || mer.is_some() || end.is_some()) || h > 23 || m > 59 {
            continue;
        }
        let end_mer = end.as_ref().and_then(|e| e.2.clone());
        let start = hour24(h, mer.as_deref().or(end_mer.as_deref()), mer.is_none() && end_mer.is_none());
        at = Some((start, m));
        if let Some((eh, em, _)) = end {
            let eh = hour24(eh, end_mer.as_deref().or(mer.as_deref()), end_mer.is_none() && mer.is_none());
            let mut span = (eh * 60 + em) as i64 - (start * 60 + m) as i64;
            if span <= 0 {
                span += 12 * 60;
            }
            if (1..=12 * 60).contains(&span) {
                minutes = Some(span);
            }
        }
        let token_start = c.get(2).expect("hour").start();
        ranges.push((whole.range(), token_start..whole.end()));
        break;
    }
    if at.is_none()
        && let Some(c) = part_re().captures(text)
    {
        let word = c.get(1).expect("part");
        at = Some(match word.as_str().to_lowercase().as_str() {
            "noon" => (12, 0),
            "midnight" => (0, 0),
            "morning" => (9, 0),
            "afternoon" => (14, 0),
            _ => (18, 0),
        });
        ranges.push((c.get(0).expect("match").range(), word.range()));
    }
    if at.is_none() && tonight {
        at = Some((20, 0));
    }
    let date = match (day, at) {
        (d, Some((h, m))) => Some(d.unwrap_or(today) + Duration::minutes((h * 60 + m) as i64)),
        (Some(d), None) => Some(d),
        (None, None) => None,
    };
    (date, at.is_some(), minutes, ranges)
}

/// 0 is Monday.
fn weekday(w: &str) -> i64 {
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"].iter().position(|d| w.starts_with(d)).unwrap_or(0) as i64
}

/// A clock hour as 0–23: "3pm" is 15, and with no am or pm said, 1 to 7 are afternoon (a meeting
/// at "6.30" is in the evening, not before breakfast).
fn hour24(h: u32, meridiem: Option<&str>, guess: bool) -> u32 {
    match meridiem.map(|m| m.starts_with('p')) {
        Some(true) if h < 12 => h + 12,
        Some(false) if h == 12 => 0,
        _ if guess && (1..=7).contains(&h) => h + 12,
        _ => h,
    }
}

/// People named after "with": two-word then one-word contact matches; the first word of each
/// slot that matches nobody is kept as unknown, so "with Sanket about Q4" asks about Sanket.
fn names(text: &str, contacts: &[Person], out: &mut Parsed, drop: &mut Vec<Range<usize>>) {
    static WITH: OnceLock<Regex> = OnceLock::new();
    let Some(w) = WITH.get_or_init(|| Regex::new(r"(?i)\bwith\s+").unwrap()).find(text) else { return };
    let words = words(text, w.end());
    let lower = |r: &Range<usize>| text[r.clone()].to_lowercase();
    let mut found: Vec<Range<usize>> = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let r = words[i].clone();
        let lw = lower(&r);
        if lw == "and" || lw == "&" || lw == "," {
            i += 1;
            continue;
        }
        if drop.iter().any(|d| d.start < r.end && r.start < d.end) {
            if lw.contains('@') {
                i += 1;
                continue;
            }
            break;
        }
        if let Some(p) = words.get(i + 1).and_then(|next| people::find(&format!("{lw} {}", lower(next)), contacts)) {
            add(p.clone(), &mut out.people);
            found.push(r.start..words[i + 1].end);
            i += 2;
        } else if let Some(p) = people::find(&lw, contacts) {
            add(p.clone(), &mut out.people);
            found.push(r);
            i += 1;
        } else {
            let prev = if i == 0 { "with".to_owned() } else { lower(&words[i - 1]) };
            if ["with", "and", "&", ","].contains(&prev.as_str()) && lw.chars().count() >= 2 && !CONNECTORS.contains(&lw.as_str()) {
                out.unknown.push(text[r].to_owned());
                i += 1;
                continue;
            }
            break;
        }
    }
    if !found.is_empty() {
        out.tokens.extend(found.iter().cloned());
        drop.push(w.range());
        drop.extend(found);
    }
}

/// Words from `from` on: runs of letters, digits and `@._'-`, and "," and "&" on their own.
fn words(text: &str, from: usize) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, ch) in text[from..].char_indices().map(|(i, c)| (i + from, c)) {
        let in_word = ch.is_alphanumeric() || "@._'-".contains(ch);
        if in_word {
            start.get_or_insert(i);
            continue;
        }
        if let Some(s) = start.take() {
            out.push(s..i);
        }
        if ch == ',' || ch == '&' {
            out.push(i..i + 1);
        }
    }
    if let Some(s) = start {
        out.push(s..text.len());
    }
    out
}

fn add(p: Person, list: &mut Vec<Person>) {
    if !list.iter().any(|q| q.same(&p)) {
        list.push(p);
    }
}

/// `text` with each range blanked out, byte for byte, so other ranges still line up.
fn masked(text: &str, ranges: &[Range<usize>]) -> String {
    let mut bytes = text.as_bytes().to_vec();
    let len = bytes.len();
    for r in ranges.iter().filter(|r| r.end <= len) {
        bytes[r.clone()].fill(b' ');
    }
    // Ranges fall on character boundaries, so the bytes are still UTF-8.
    String::from_utf8(bytes).unwrap_or_default()
}

/// The words left, without connectors hanging off either end.
fn clean_title(s: &str) -> String {
    let mut words: Vec<&str> = s.split_whitespace().collect();
    while words.last().is_some_and(|w| CONNECTORS.contains(&w.to_lowercase().as_str())) {
        words.pop();
    }
    while words.len() > 1 && CONNECTORS.contains(&words[0].to_lowercase().as_str()) {
        words.remove(0);
    }
    words.join(" ")
}

/// The draft behind New event: the text and whatever was picked by hand since.
#[derive(Clone, Debug)]
pub struct Compose {
    pub text: TextEdit,
    pub day: Option<Time>,
    pub start: Option<Time>,
    pub minutes: Option<i64>,
    /// Add a Google Meet call (on unless turned off).
    pub meet: bool,
    pub calendar_id: Option<String>,
    pub extra: Vec<Person>,
    /// Emails taken off the invite, lowercase.
    pub removed: HashSet<String>,
    pub saving: bool,
    pub error: Option<String>,
    /// The hours Find a time shows, while zoomed.
    pub view: Option<(f32, f32)>,
}

impl Default for Compose {
    fn default() -> Compose {
        Compose { text: TextEdit::new(""), day: None, start: None, minutes: None, meet: true, calendar_id: None, extra: Vec::new(), removed: HashSet::new(), saving: false, error: None, view: None }
    }
}

/// Everything the compose screen shows, worked out from the draft.
#[derive(Clone, Debug)]
pub struct Plan {
    pub parsed: Parsed,
    pub people: Vec<Person>,
    pub title: String,
    pub minutes: i64,
    pub day: Time,
    pub requested: Option<Time>,
    pub start: Option<Time>,
    /// Your calendar's id, then each guest's email, lowercase: whose busy time to look up.
    pub lanes: Vec<String>,
    /// Each lane's busy time, when known.
    pub busy: Vec<Option<FreeBusy>>,
    pub suggestions: Vec<Time>,
    /// Who's busy at `start`: "You" first, then first names.
    pub conflicts: Vec<String>,
}

/// Find a time's hours.
pub const FROM: f32 = 8.0;
pub const TO: f32 = 20.0;

impl Plan {
    pub fn end(&self) -> Option<Time> {
        self.start.map(|s| s + Duration::minutes(self.minutes))
    }

    pub fn can_create(&self, saving: bool) -> bool {
        !self.title.is_empty() && self.start.is_some() && !saving
    }

    /// Stretches from `lo` to `hi` (hours) when everyone is free, long enough for the meeting,
    /// none before now.
    pub fn free(&self, lo: f32, hi: f32, now: Time) -> Vec<(Time, Time)> {
        free_ranges(&self.all_busy(), self.day, lo, hi, now, self.minutes)
    }

    fn all_busy(&self) -> Vec<(Time, Time)> {
        let mut all: Vec<(Time, Time)> = self.busy.iter().flatten().filter(|f| !f.unavailable).flat_map(|f| f.busy.iter().copied()).collect();
        all.sort();
        all
    }
}

impl Compose {
    /// Works the draft out. `busy` gives a lane's busy time on a day (`primary` for yours), when
    /// known.
    pub fn plan(&self, contacts: &[Person], now: Time, primary: &str, busy: impl Fn(&str, Time) -> Option<FreeBusy>) -> Plan {
        let parsed = parse(&self.text.text, contacts, now);
        let mut seen = HashSet::new();
        let people: Vec<Person> = parsed.people.iter().chain(&self.extra).filter(|p| !self.removed.contains(&p.email.to_lowercase()) && seen.insert(p.email.to_lowercase())).cloned().collect();
        let title = if !parsed.title.is_empty() {
            parsed.title.clone()
        } else if people.is_empty() {
            String::new()
        } else {
            format!("Meeting with {}", people::names(&people))
        };
        let minutes = self.minutes.or(parsed.minutes).unwrap_or(30).max(5);
        // The typed time, moved to tomorrow if it's already passed and no day was given.
        let parsed_start = parsed.date.filter(|_| parsed.has_time).map(|d| if d < now && !self.text.text.to_lowercase().contains("today") { clock::add_days(d, 1) } else { d });
        let day = clock::start_of_day(match (self.start, self.day, parsed_start, parsed.date) {
            (Some(s), ..) | (None, Some(s), ..) | (None, None, Some(s), _) | (None, None, None, Some(s)) => s,
            (None, None, None, None) => {
                if now.hour() >= 17 {
                    clock::add_days(now, 1)
                } else {
                    now
                }
            }
        });
        let requested = self.start.or_else(|| {
            let s = parsed_start?;
            if self.day.is_none() {
                return Some(s);
            }
            Some(day + Duration::minutes((s.hour() * 60 + s.minute()) as i64))
        });
        let lanes: Vec<String> = std::iter::once(primary.to_lowercase()).chain(people.iter().map(|p| p.email.to_lowercase())).collect();
        let lane_busy: Vec<Option<FreeBusy>> = lanes.iter().map(|id| busy(id, day)).collect();
        let mut plan = Plan { parsed, people, title, minutes, day, requested, start: None, lanes, busy: lane_busy, suggestions: Vec::new(), conflicts: Vec::new() };
        plan.suggestions = suggestions(&plan, now);
        plan.start = plan.requested.or(plan.suggestions.first().copied());
        plan.conflicts = conflicts(&plan);
        plan
    }
}

/// Up to three free starts from 9 to 19, nearest the asked-for time when it clashes.
fn suggestions(p: &Plan, now: Time) -> Vec<Time> {
    let len = Duration::minutes(p.minutes);
    let mut out: Vec<Time> = Vec::new();
    for (a, b) in p.free(9.0, 19.0, now) {
        let first = ceil_quarter(a);
        if first + len <= b {
            out.push(first);
        }
        // When the asked-for time clashes, the latest start before it is often the closest fit.
        let last = floor_quarter(b - len);
        if p.requested.is_some() && last > first && last >= a {
            out.push(last);
        }
    }
    if let Some(want) = p.requested {
        out.sort_by_key(|t| (*t - want).num_seconds().abs());
    }
    let mut seen = HashSet::new();
    out.into_iter().filter(|t| seen.insert(*t)).take(3).collect()
}

fn conflicts(p: &Plan) -> Vec<String> {
    let (Some(s), Some(e)) = (p.start, p.end()) else { return Vec::new() };
    p.busy
        .iter()
        .enumerate()
        .filter(|(_, fb)| fb.as_ref().is_some_and(|fb| fb.busy.iter().any(|(a, b)| *a < e && *b > s)))
        .map(|(i, _)| if i == 0 { "You".to_owned() } else { p.people[i - 1].first_name() })
        .collect()
}

/// Stretches between `busy` (sorted) from `lo` to `hi` hours on `day`, none before now's next
/// quarter hour, at least `minutes` long.
pub fn free_ranges(busy: &[(Time, Time)], day: Time, lo: f32, hi: f32, now: Time, minutes: i64) -> Vec<(Time, Time)> {
    let hour = |h: f32| day + Duration::minutes((h * 60.0) as i64);
    let mut cursor = hour(lo).max(ceil_quarter(now));
    let limit = hour(hi);
    let mut out = Vec::new();
    for &(a, b) in busy {
        if b <= cursor {
            continue;
        }
        if a >= limit {
            break;
        }
        if a > cursor {
            out.push((cursor, a.min(limit)));
        }
        cursor = cursor.max(b);
    }
    if cursor < limit {
        out.push((cursor, limit));
    }
    out.retain(|(a, b)| (*b - *a).num_minutes() >= minutes);
    out
}

pub fn ceil_quarter(t: Time) -> Time {
    let s = t.timestamp() + i64::from(t.timestamp_subsec_nanos() > 0);
    at_second((s + 899).div_euclid(900) * 900, t)
}

pub fn floor_quarter(t: Time) -> Time {
    at_second(t.timestamp().div_euclid(900) * 900, t)
}

fn at_second(s: i64, fallback: Time) -> Time {
    chrono::DateTime::from_timestamp(s, 0).map_or(fallback, |d| d.with_timezone(&chrono::Local))
}

/// Today, Tomorrow, or the weekday.
pub fn relative_day(d: Time, now: Time) -> String {
    let today = clock::start_of_day(now);
    let day = clock::start_of_day(d);
    if day == today {
        "Today".into()
    } else if day == clock::add_days(today, 1) {
        "Tomorrow".into()
    } else {
        d.format("%A").to_string()
    }
}

#[cfg(test)]
mod tests;

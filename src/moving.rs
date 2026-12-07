//! A meeting dragged along the ribbon to a new time, then moved (yours) or proposed to its
//! organiser (anyone else's). The Swift app's `MoveModel`: guests' busy time comes from Google's
//! free/busy lookup with this meeting's own slot taken out; the time snaps to quarter hours and
//! stays inside the ribbon, after now.

use chrono::Duration;

use crate::clock::{self, Time};
use crate::compose::ceil_quarter;
use crate::google::FreeBusy;
use crate::meeting::Meeting;
use crate::people::Person;

#[derive(Clone, Debug)]
pub struct Moving {
    pub meeting: Meeting,
    pub start: Time,
    /// Let go of: the top of the popover asks to confirm.
    pub dropped: bool,
    pub saving: bool,
    pub error: Option<String>,
}

/// The guests' busy time while moving: per guest (lowercase email), `None` until it's known.
pub type Busy<'a> = &'a dyn Fn(&str) -> Option<FreeBusy>;

impl Moving {
    pub fn new(meeting: Meeting) -> Moving {
        Moving { start: meeting.start, meeting, dropped: false, saving: false, error: None }
    }

    pub fn duration(&self) -> Duration {
        self.meeting.end - self.meeting.start
    }

    pub fn end(&self) -> Time {
        self.start + self.duration()
    }

    pub fn day(&self) -> Time {
        clock::start_of_day(self.meeting.start)
    }

    /// Yours to change; otherwise Cue can only ask the organiser.
    pub fn is_own(&self) -> bool {
        self.meeting.can_modify
    }

    pub fn guests(&self) -> Vec<&Person> {
        self.meeting.people.iter().filter(|p| !p.is_self && !p.resource).collect()
    }

    /// A few guests get a lane each; more than that share one strip.
    pub fn shows_lanes(&self) -> bool {
        (1..=4).contains(&self.guests().len())
    }

    /// Snaps to the quarter hour and stays between `lo` and `hi` hours, after now.
    pub fn slide(&mut self, to: Time, lo: f32, hi: f32, now: Time) {
        let s = to.timestamp();
        let snapped = chrono::DateTime::from_timestamp((s as f64 / 900.0).round() as i64 * 900, 0).map_or(to, |d| d.with_timezone(&chrono::Local));
        let earliest = (self.day() + hours(lo)).max(ceil_quarter(now));
        let latest = (self.day() + hours(hi) - self.duration()).max(earliest);
        let next = snapped.clamp(earliest, latest);
        if next != self.start {
            self.start = next;
            self.error = None;
        }
    }

    pub fn pick(&mut self, start: Time) {
        self.start = start;
        self.error = None;
    }

    /// A guest's busy time, without the meeting being moved. `None` when Google won't say or
    /// hasn't yet.
    pub fn blocks(&self, p: &Person, busy: Busy) -> Option<Vec<(Time, Time)>> {
        let fb = busy(&p.email.to_lowercase()).filter(|f| !f.unavailable)?;
        let (os, oe) = (self.meeting.start, self.meeting.end);
        Some(
            fb.busy
                .iter()
                .flat_map(|&(a, b)| {
                    if !(a < oe && b > os) {
                        return vec![(a, b)];
                    }
                    let mut out = Vec::new();
                    if a < os {
                        out.push((a, os));
                    }
                    if b > oe {
                        out.push((oe, b));
                    }
                    out
                })
                .collect(),
        )
    }

    /// Whether everyone's busy time has come back.
    pub fn known(&self, busy: Busy) -> bool {
        self.guests().iter().all(|p| busy(&p.email.to_lowercase()).is_some())
    }

    /// When anyone else on the invite is busy, merged.
    pub fn others_busy(&self, busy: Busy) -> Vec<(Time, Time)> {
        let mut all: Vec<(Time, Time)> = self.guests().iter().filter_map(|g| self.blocks(g, busy)).flatten().collect();
        all.sort();
        let mut out: Vec<(Time, Time)> = Vec::new();
        for (a, b) in all {
            match out.last_mut() {
                Some(last) if a <= last.1 => last.1 = last.1.max(b),
                _ => out.push((a, b)),
            }
        }
        out
    }

    /// Who can't make it at `s`: "You" (another of your meetings) first, then guests.
    pub fn conflicts_at(&self, s: Time, mine: &[Meeting], busy: Busy) -> Vec<String> {
        let e = s + self.duration();
        let clashes = |a: Time, b: Time| a < e && b > s;
        let mut out = Vec::new();
        if mine.iter().any(|m| m.id != self.meeting.id && clashes(m.start, m.end)) {
            out.push("You".to_owned());
        }
        for g in self.guests() {
            if self.blocks(g, busy).is_some_and(|bs| bs.iter().any(|&(a, b)| clashes(a, b))) {
                out.push(g.short_name());
            }
        }
        out
    }

    pub fn conflicts(&self, mine: &[Meeting], busy: Busy) -> Vec<String> {
        self.conflicts_at(self.start, mine, busy)
    }

    /// The two nearest starts from 8 to 20 that suit everyone, earliest first.
    pub fn suggestions(&self, mine: &[Meeting], busy: Busy, now: Time) -> Vec<Time> {
        let earliest = (self.day() + hours(8.0)).max(ceil_quarter(now));
        let latest = self.day() + hours(20.0) - self.duration();
        let mut starts = Vec::new();
        let mut t = earliest;
        while t <= latest {
            if t != self.start && self.conflicts_at(t, mine, busy).is_empty() {
                starts.push(t);
            }
            t += Duration::minutes(15);
        }
        starts.sort_by_key(|t| (*t - self.start).num_seconds().abs());
        starts.truncate(2);
        starts.sort();
        starts
    }

    /// "Move to 12:15 – 1:00 PM", "Move to …?" once dropped, or "Propose …" for someone else's.
    pub fn title(&self) -> String {
        let range = clock::range_short(self.start, self.end());
        if !self.is_own() {
            format!("Propose {range}")
        } else if self.dropped {
            format!("Move to {range}?")
        } else {
            format!("Move to {range}")
        }
    }

    /// The line under the title: who's busy or free, and once dropped, who hears about it.
    pub fn status(&self, mine: &[Meeting], busy: Busy) -> String {
        if let Some(e) = &self.error {
            return e.clone();
        }
        if !self.known(busy) {
            return "Checking who’s free…".into();
        }
        let conflicts = self.conflicts(mine, busy);
        if !conflicts.is_empty() {
            return busy_text(&conflicts);
        }
        let guests = self.guests();
        let base = match guests.as_slice() {
            [] => "You’re free then".to_owned(),
            [g] => format!("{}’s free then", g.short_name()),
            _ => "Everyone’s free".to_owned(),
        };
        if !self.dropped {
            return base;
        }
        if !self.is_own() {
            return format!("{base} · asks {}", self.meeting.organizer().map_or("the organiser".to_owned(), Person::first_name));
        }
        match guests.as_slice() {
            [] => base,
            [g] => format!("{base} · emails {}", g.short_name()),
            all => format!("{base} · emails {} guests", all.len()),
        }
    }

    /// The note proposing the new time, as Google shows it to the organiser.
    pub fn proposal(&self) -> String {
        let day = if clock::same_day(self.start, self.meeting.start) { String::new() } else { self.start.format("%A ").to_string() };
        format!("Could we move this to {day}{}? Proposed from Cue.", clock::range(self.start, self.end()))
    }
}

/// "Priya’s busy then", "Priya and Rahul are busy then", "Priya and 2 others are busy".
pub fn busy_text(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] if only == "You" => "You’re busy then".into(),
        [one] => format!("{one}’s busy then"),
        [a, b] => format!("{a} and {b} are busy then"),
        [a, rest @ ..] => format!("{a} and {} others are busy", rest.len()),
    }
}

fn hours(h: f32) -> Duration {
    Duration::minutes((h * 60.0).round() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::demo;

    fn now() -> Time {
        demo::today_at(clock::now(), "10:18")
    }

    fn at(h: &str) -> Time {
        demo::today_at(now(), h)
    }

    fn busy(id: &str) -> Option<FreeBusy> {
        Some(demo::busy(id, now()))
    }

    fn harness() -> Meeting {
        demo::meetings(now()).into_iter().find(|m| m.title == "AI Harness sync").unwrap()
    }

    #[test]
    fn slides_snap_to_quarters_and_stay_after_now() {
        let mut m = Moving::new(harness());
        m.slide(at("12:20"), 8.0, 19.0, now());
        assert_eq!(m.start, at("12:15"));
        m.slide(at("09:00"), 8.0, 19.0, now());
        assert_eq!(m.start, at("10:30"));
        m.slide(at("23:00"), 8.0, 19.0, now());
        assert_eq!(m.start, at("18:15"));
    }

    #[test]
    fn the_meeting_itself_isnt_a_clash() {
        let mut m = Moving::new(harness());
        let mine = demo::meetings(now());
        // Everyone is busy 11:00–11:45 in the demo: that's this meeting, so it doesn't count.
        m.pick(at("11:00"));
        assert!(m.conflicts(&mine, &busy).iter().all(|n| n != "Aman" && n != "Neha"));
        m.pick(at("13:30"));
        // Lunch (yours), and Rahul's 13:30.
        assert_eq!(m.conflicts(&mine, &busy)[..2], ["You".to_owned(), "Rahul".to_owned()]);
        assert_eq!(m.status(&mine, &busy), "You and 2 others are busy");
    }

    #[test]
    fn suggestions_are_the_nearest_free_starts() {
        let mut m = Moving::new(harness());
        let mine = demo::meetings(now());
        m.pick(at("13:30"));
        let s = m.suggestions(&mine, &busy, now());
        assert_eq!(s.len(), 2);
        for t in &s {
            assert!(m.conflicts_at(*t, &mine, &busy).is_empty());
        }
    }

    #[test]
    fn titles_and_proposals() {
        let mut m = Moving::new(harness());
        m.pick(at("12:15"));
        assert_eq!(m.title(), "Move to 12:15 – 1:00 PM");
        m.dropped = true;
        assert_eq!(m.title(), "Move to 12:15 – 1:00 PM?");
        m.meeting.can_modify = false;
        assert_eq!(m.title(), "Propose 12:15 – 1:00 PM");
        assert_eq!(m.proposal(), "Could we move this to 12:15 PM – 1:00 PM? Proposed from Cue.");
        assert_eq!(busy_text(&["Priya".into()]), "Priya’s busy then");
        assert_eq!(busy_text(&["Priya".into(), "Rahul".into()]), "Priya and Rahul are busy then");
    }
}

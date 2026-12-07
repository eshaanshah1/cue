//! The alert flow: a minute before a call, the alert fills the screen; Esc or a click outside
//! minimizes it to the card; Join opens the call and closes it; "In 1 min" snoozes; Dismiss
//! closes it for good. And what the menu bar and the popover show at a given moment.
//!
//! All of it is pure: it reads meetings and a time and returns what to show, so it runs the same
//! in tests, in demo mode and against a real calendar. `windows.rs` puts the result on screen.

use std::collections::HashMap;

use crate::clock::{self, Time};
use crate::meeting::Meeting;

/// How far ahead of a call the alert comes up, and how long after its start it still may.
const LEAD: f64 = 60.0;
const LATE: f64 = 5.0 * 60.0;
/// How close the next meeting must start to this one's end to count as back to back.
const BACK_TO_BACK: f64 = 5.0 * 60.0;
/// In a meeting's last few minutes, the menu bar names the one that follows.
const HEADS_UP_MINUTES: i64 = 5;
/// Within this many minutes of a start the menu-bar item takes the accent; and in a meeting's
/// last few minutes too.
pub const SOON_MINUTES: i64 = 10;
pub const WRAP_UP_MINUTES: i64 = 3;

/// Where one meeting is in the alert flow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Phase {
    Shown,
    Minimized,
    Joined,
    Dismissed,
    Snoozed(Time),
}

/// What's on screen for the alert.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum Showing {
    #[default]
    Nothing,
    /// The full-screen alert, for the meeting with this key.
    Alert(String),
    /// The floating card.
    Card(String),
}

impl Showing {
    pub fn key(&self) -> Option<&str> {
        match self {
            Showing::Nothing => None,
            Showing::Alert(k) | Showing::Card(k) => Some(k),
        }
    }
}

/// The alert flow's state: each meeting's phase and what's showing.
#[derive(Clone, Debug, Default)]
pub struct Flow {
    pub phases: HashMap<String, Phase>,
    pub showing: Showing,
}

impl Flow {
    pub fn phase(&self, m: &Meeting) -> Option<Phase> {
        self.phases.get(&m.key()).copied()
    }

    /// Brings the alert up for a call that's due, and closes one whose meeting ended. Run on
    /// every tick and whenever the meetings change.
    pub fn evaluate(&mut self, meetings: &[Meeting], now: Time, alerts: bool) {
        if let Some(key) = self.showing.key() {
            match meetings.iter().find(|m| m.key() == key) {
                Some(m) if now < m.end => {}
                _ => {
                    self.showing = Showing::Nothing;
                    return;
                }
            }
        }
        if !alerts {
            return;
        }
        let active = self.showing.key().map(str::to_owned);
        for m in meetings.iter().filter(|m| m.link.is_some() && Some(m.key()) != active) {
            let due = match self.phase(m) {
                None => now >= at(m.start, -LEAD) && now < at(m.start, LATE),
                Some(Phase::Snoozed(until)) => now >= until && now < m.end,
                _ => false,
            };
            if due {
                self.present(m);
                return;
            }
        }
    }

    /// The full alert for `m`; anything showing for another meeting is dismissed.
    pub fn present(&mut self, m: &Meeting) {
        if let Some(other) = self.showing.key().filter(|k| *k != m.key()) {
            self.phases.insert(other.to_owned(), Phase::Dismissed);
        }
        self.phases.insert(m.key(), Phase::Shown);
        self.showing = Showing::Alert(m.key());
    }

    /// The alert shrinks to the card (Esc, a click outside, focus going elsewhere).
    pub fn minimize(&mut self) {
        if let Showing::Alert(key) = &self.showing {
            self.phases.insert(key.clone(), Phase::Minimized);
            self.showing = Showing::Card(key.clone());
        }
    }

    /// The card opens the full alert again.
    pub fn expand(&mut self) {
        if let Showing::Card(key) = &self.showing {
            self.phases.insert(key.clone(), Phase::Shown);
            self.showing = Showing::Alert(key.clone());
        }
    }

    pub fn dismiss(&mut self) {
        if let Some(key) = self.showing.key() {
            self.phases.insert(key.to_owned(), Phase::Dismissed);
        }
        self.showing = Showing::Nothing;
    }

    /// "In 1 min": everything goes, and the alert comes back a minute from now.
    pub fn snooze(&mut self, now: Time) {
        if let Some(key) = self.showing.key() {
            self.phases.insert(key.to_owned(), Phase::Snoozed(at(now, 60.0)));
        }
        self.showing = Showing::Nothing;
    }

    /// Joining closes whatever is up: nothing follows you into the call.
    pub fn joined(&mut self, m: &Meeting) {
        if let Some(other) = self.showing.key().filter(|k| *k != m.key()) {
            self.phases.insert(other.to_owned(), Phase::Dismissed);
        }
        self.phases.insert(m.key(), Phase::Joined);
        self.showing = Showing::Nothing;
    }
}

fn at(t: Time, secs: f64) -> Time {
    t + chrono::Duration::milliseconds((secs * 1000.0) as i64)
}

/// What the menu-bar item says.
#[derive(Clone, Debug, PartialEq)]
pub enum Bar {
    /// Nothing more today: just the calendar mark.
    Idle,
    /// "Inbox and PRs at 9:00 AM".
    Later(Meeting),
    /// "Mobile platform… in 12m", with a ring closing as it nears.
    Soon(Meeting, i64),
    /// "Join Mobile platform…": a click joins.
    Join(Meeting),
    /// "Mobile platform… · 8m left", or with what follows in the last few minutes.
    During { meeting: Meeting, left: i64, elapsed: f32, next: Option<Meeting> },
}

/// Today's and tomorrow's meetings at one moment, for the menu bar and the popover.
pub struct Day<'a> {
    pub meetings: &'a [Meeting],
    pub now: Time,
    pub flow: &'a Flow,
}

impl Day<'_> {
    pub fn bar(&self) -> Bar {
        let now = self.now;
        if let Some(m) = self.meetings.iter().find(|m| {
            m.link.is_some() && now >= at(m.start, -LEAD) && now < at(m.start, LATE) && !matches!(self.flow.phase(m), Some(Phase::Joined | Phase::Dismissed))
        }) {
            return Bar::Join(m.clone());
        }
        if let Some(m) = self.live() {
            let total = clock::secs(m.start, m.end).max(1.0);
            let elapsed = (clock::secs(m.start, now) / total) as f32;
            let left = clock::minutes(clock::secs(now, m.end));
            let next = if left <= HEADS_UP_MINUTES { self.following(m) } else { None };
            // A follow-on with a call becomes Join above; one without gets its own countdown.
            if let Some(n) = &next
                && n.link.is_none()
                && clock::secs(now, n.start) <= 60.0
            {
                return Bar::Soon((*n).clone(), clock::minutes(clock::secs(now, n.start)));
            }
            return Bar::During { meeting: m.clone(), left, elapsed: (elapsed * 50.0).round() / 50.0, next: next.cloned() };
        }
        if let Some(n) = self.meetings.iter().find(|m| m.start > now)
            && clock::same_day(n.start, now)
        {
            let mins = clock::minutes(clock::secs(now, n.start));
            return if mins <= 60 { Bar::Soon(n.clone(), mins) } else { Bar::Later(n.clone()) };
        }
        Bar::Idle
    }

    /// The meeting in progress; with overlaps, the one that started last.
    pub fn live(&self) -> Option<&Meeting> {
        self.meetings.iter().filter(|m| m.is_live(self.now)).max_by_key(|m| m.start)
    }

    /// The meeting that starts as `m` ends (or overlaps its end), if any.
    pub fn following(&self, m: &Meeting) -> Option<&Meeting> {
        self.meetings.iter().find(|n| n.key() != m.key() && n.start > self.now && n.start > m.start && n.start <= at(m.end, BACK_TO_BACK))
    }

    /// The first meeting starting once `m` ends, the same day.
    pub fn after(&self, m: &Meeting) -> Option<&Meeting> {
        self.meetings.iter().find(|n| n.start >= m.end && clock::same_day(n.start, m.start))
    }

    /// What the top of the popover is about: a meeting starting soon wins over one in progress.
    pub fn hero(&self) -> Option<&Meeting> {
        let upcoming = self.meetings.iter().find(|m| m.start > self.now);
        match (upcoming, self.live()) {
            (Some(u), None) => Some(u),
            (Some(u), Some(_)) if clock::secs(self.now, u.start) <= 15.0 * 60.0 => Some(u),
            (_, live) => live,
        }
    }

    /// The meeting in progress when the hero has moved on to the next one, so it stays in view.
    pub fn live_behind_hero(&self) -> Option<&Meeting> {
        let hero = self.hero().map(Meeting::key);
        self.live().filter(|l| Some(l.key()) != hero)
    }

    pub fn today(&self) -> Vec<&Meeting> {
        self.meetings.iter().filter(|m| clock::same_day(m.start, self.now)).collect()
    }

    pub fn later_today(&self) -> Vec<&Meeting> {
        let hero = self.hero().map(Meeting::key);
        self.meetings.iter().filter(|m| m.start > self.now && clock::same_day(m.start, self.now) && Some(m.key()) != hero).collect()
    }

    pub fn tomorrow(&self) -> Vec<&Meeting> {
        let hero = self.hero().map(Meeting::key);
        self.meetings.iter().filter(|m| !clock::same_day(m.start, self.now) && m.start > self.now && Some(m.key()) != hero).collect()
    }
}

/// The hero's kicker: "In 12 minutes", "Now, 8 min left", "Tomorrow at 10:30 AM".
pub fn relative(m: &Meeting, now: Time) -> String {
    let d = clock::secs(now, m.start);
    if d <= 0.0 {
        return format!("Now, {} min left", clock::minutes(clock::secs(now, m.end)));
    }
    if !clock::same_day(m.start, now) {
        return format!("Tomorrow at {}", clock::time(m.start));
    }
    let mins = clock::minutes(d);
    if mins < 60 {
        return if mins == 1 { "In 1 minute".into() } else { format!("In {mins} minutes") };
    }
    let (h, r) = (mins / 60, mins % 60);
    if r == 0 { format!("In {h} hr") } else { format!("In {h} hr {r} min") }
}

#[cfg(test)]
mod tests;

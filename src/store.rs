//! What Cue writes back and looks up beyond the day's meetings, as the Swift app's
//! `CalendarStore` did: replies, moves, proposals, edits, deletes and new events (each shown at
//! once, then read back from Google); free/busy for finding a time (cached five minutes); your
//! contacts (recent people and the Workspace directory, every twelve hours); and which guests are
//! mailing lists (Cloud Identity, once a session per address).
//!
//! Network work runs on a thread and lands with `AppHandle::update`. Demo mode answers at once
//! from the demo data and writes nothing.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use crate::app::{Cue, Route};
use crate::clock::{self, Time};
use crate::demo;
use crate::google::auth::Scopes;
use crate::google::{self, Calendar, FreeBusy, GoogleError, write};
use crate::meeting::Meeting;
use crate::people::Person;
use crate::settings::Source;

/// How long a free/busy answer is good for.
const BUSY_FRESH: Duration = Duration::from_secs(300);
/// How often contacts are read again.
const CONTACTS_EVERY: Duration = Duration::from_secs(12 * 3600);
/// How soon to try again when the directory or the groups lookup didn't answer (usually an API
/// that isn't on yet).
const RETRY_LOOKUPS: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Store {
    /// Every Google calendar, for the primary's id and where new events can go.
    pub calendars: Vec<Calendar>,
    pub scopes: Scopes,
    /// People you've had meetings with lately, most frequent first, then the directory.
    pub contacts: Vec<Person>,
    recent: Vec<Person>,
    coworkers: Vec<Person>,
    contacts_at: Option<Instant>,
    directory_pending: bool,
    /// Guests at your company already asked about: true for a mailing list.
    groups: HashMap<String, bool>,
    asking: HashSet<String>,
    unanswered_at: Option<Instant>,
    busy: HashMap<String, (Instant, FreeBusy)>,
    busy_pending: HashSet<String>,
}

impl Store {
    pub fn new(scopes: Scopes) -> Store {
        Store { scopes, ..Store::default() }
    }
}

fn busy_key(id: &str, day: Time) -> String {
    format!("{}|{}", id.to_lowercase(), clock::start_of_day(day).timestamp())
}

impl Cue {
    /// Events can be changed: Google, with a sign-in that allows it.
    pub fn can_write(&self) -> bool {
        self.demo || (self.source == Source::Google && self.store.scopes.can_write())
    }

    /// New events can be made (in Cue, rather than in the calendar's own editor).
    pub fn can_create(&self) -> bool {
        self.demo || (self.source == Source::Google && self.account.is_some())
    }

    /// A sign-in from before Cue asked for everything up front.
    pub fn missing_access(&self) -> bool {
        !self.demo && self.source == Source::Google && self.account.is_some() && !self.store.scopes.0.is_empty() && !self.store.scopes.complete()
    }

    pub fn primary_calendar_id(&self) -> String {
        if self.demo {
            return demo::YOU.into();
        }
        self.store.calendars.iter().find(|c| c.primary == Some(true)).map(|c| c.id.clone()).or_else(|| self.account.clone()).unwrap_or_else(|| "primary".into())
    }

    pub fn writable_calendars(&self) -> Vec<&Calendar> {
        self.store.calendars.iter().filter(|c| c.writable()).collect()
    }

    pub fn contacts(&self) -> Vec<Person> {
        if self.demo { demo::contacts() } else { self.store.contacts.clone() }
    }

    /// Records the scopes Google granted (after sign-in or a token refresh).
    pub fn granted(&mut self, scope: &str) {
        if scope != self.store.scopes.0 {
            self.store.scopes = Scopes(scope.to_owned());
            self.settings.set_scopes(scope);
            // What the new access allows (the directory, groups) is worth asking for now.
            self.store.contacts_at = None;
            self.store.unanswered_at = None;
        }
    }

    /// After a Google read: the calendars, groups marked, contacts and group lookups if due.
    pub(crate) fn read_more(&mut self, calendars: Vec<Calendar>) {
        self.store.calendars = calendars;
        self.mark_groups();
        if self.store.contacts_at.is_none_or(|t| t.elapsed() >= CONTACTS_EVERY) {
            self.fetch_contacts();
        }
        if !self.store.directory_pending {
            self.resolve_groups();
        }
    }

    // Writing back

    /// Runs `op` with a valid token on a thread, then `done` with how it went, and reads the
    /// calendar again. Demo mode skips straight to `done`.
    fn write(&mut self, op: impl FnOnce(&str) -> Result<(), GoogleError> + Send + 'static, done: impl FnOnce(&mut Cue, Result<(), GoogleError>) + Send + 'static) {
        if !self.can_write() {
            done(self, Err(GoogleError::NeedsWriteAccess));
            return;
        }
        if self.demo {
            println!("Cue demo: would write to Google");
            done(self, Ok(()));
            return;
        }
        let Some(app) = self.app.clone() else { return };
        let session = self.sync.session.clone();
        std::thread::spawn(move || {
            let result = crate::sync::with_token(&session, op);
            app.update(move |s, tx| {
                if result.is_ok() {
                    s.sync.fetched_at = None;
                    s.fetch();
                }
                done(s, result);
                s.settle(tx);
            });
        });
    }

    fn meeting_mut(&mut self, key: &str) -> Option<&mut Meeting> {
        self.meetings.iter_mut().find(|m| m.key() == key)
    }

    /// Changes only your own reply; everyone else's stays as it was.
    pub fn rsvp(&mut self, key: &str, status: &str) {
        if !self.can_write() {
            self.route = Route::Permission;
            return;
        }
        let Some(m) = self.find(key).cloned() else { return };
        let Some(cal) = m.calendar_id.clone().filter(|_| m.invited() && m.self_status.as_deref() != Some(status)) else { return };
        let people: Vec<Person> = m.people.iter().map(|p| if p.is_self { Person { status: Some(status.to_owned()), ..p.clone() } } else { p.clone() }).collect();
        if let Some(x) = self.meeting_mut(key) {
            x.people = people.clone();
            x.self_status = Some(status.to_owned());
        }
        self.detail_error = None;
        let mut changes = Map::new();
        changes.insert("attendees".into(), write::attendees_body(&people));
        let id = m.id.clone();
        self.write(move |token| write::patch(&cal, &id, &changes, token), |s, r| s.wrote(r, |s, e| s.detail_error = Some(e)));
    }

    /// Lands a write: the permission screen when Google wants more access, else `failed` with
    /// the error to show.
    fn wrote(&mut self, result: Result<(), GoogleError>, failed: impl FnOnce(&mut Cue, String)) {
        match result {
            Ok(()) => {}
            Err(GoogleError::NeedsWriteAccess) => self.route = Route::Permission,
            Err(e) => failed(self, e.to_string()),
        }
    }

    /// Your own meeting: moves it at once and Google emails the guests. Someone else's: replies
    /// Maybe with the new time as the note, and Google emails the organiser (the API has no
    /// "propose a new time").
    pub fn commit_move(&mut self) {
        let Some(mv) = self.moving.as_mut() else { return };
        if mv.start == mv.meeting.start || mv.saving {
            return;
        }
        if !self.can_write() {
            self.route = Route::Permission;
            return;
        }
        let mv = self.moving.as_mut().expect("checked");
        mv.saving = true;
        mv.error = None;
        let (m, start, end, own, note) = (mv.meeting.clone(), mv.start, mv.end(), mv.is_own(), mv.proposal());
        let Some(cal) = m.calendar_id.clone() else { return };
        let key = m.key();
        let mut changes = Map::new();
        if own {
            changes.insert("start".into(), write::time(start));
            changes.insert("end".into(), write::time(end));
            if let Some(x) = self.meeting_mut(&key) {
                x.start = start;
                x.end = end;
            }
            self.meetings.sort_by_key(|m| (m.start, m.end));
        } else {
            let people: Vec<Person> = m.people.iter().map(|p| if p.is_self { Person { status: Some("tentative".into()), comment: Some(note.clone()), ..p.clone() } } else { p.clone() }).collect();
            if let Some(x) = self.meeting_mut(&key) {
                x.people = people.clone();
                x.self_status = Some("tentative".into());
            }
            changes.insert("attendees".into(), write::attendees_body(&people));
        }
        let id = m.id.clone();
        self.write(
            move |token| write::patch(&cal, &id, &changes, token),
            move |s, r| match r {
                Ok(()) => s.moving = None,
                Err(e) => {
                    // Put it back where it was.
                    if own && let Some(x) = s.meetings.iter_mut().find(|x| x.id == m.id && x.start == start) {
                        x.start = m.start;
                        x.end = m.end;
                    }
                    s.meetings.sort_by_key(|m| (m.start, m.end));
                    if let Some(mv) = s.moving.as_mut() {
                        mv.saving = false;
                    }
                    s.wrote(Err(e), |s, e| {
                        if let Some(mv) = s.moving.as_mut() {
                            mv.error = Some(e);
                        }
                    });
                }
            },
        );
    }

    /// Saves the edit form: only what changed.
    pub fn save_edit(&mut self) {
        let Some(form) = self.edit.as_ref() else { return };
        let Some(m) = self.find(&form.key).cloned() else { return };
        let Some(cal) = m.calendar_id.clone() else { return };
        let mut changes = Map::new();
        let title = form.title.text.trim().to_owned();
        if title.is_empty() || form.saving {
            return;
        }
        if title != m.title {
            changes.insert("summary".into(), Value::String(title));
        }
        if form.start != m.start || form.end != m.end {
            changes.insert("start".into(), write::time(form.start));
            changes.insert("end".into(), write::time(form.end));
        }
        if form.notes.text != m.notes.clone().unwrap_or_default() {
            changes.insert("description".into(), Value::String(form.notes.text.clone()));
        }
        if form.people != m.people {
            changes.insert("attendees".into(), write::attendees_body(&form.people));
        }
        if changes.is_empty() {
            self.back();
            return;
        }
        if let Some(f) = self.edit.as_mut() {
            f.saving = true;
            f.error = None;
        }
        let id = m.id.clone();
        self.write(
            move |token| write::patch(&cal, &id, &changes, token),
            |s, r| {
                if let Some(f) = s.edit.as_mut() {
                    f.saving = false;
                }
                match r {
                    Ok(()) => {
                        s.edit = None;
                        s.route = Route::Main;
                    }
                    Err(e) => s.wrote(Err(e), |s, e| {
                        if let Some(f) = s.edit.as_mut() {
                            f.error = Some(e);
                        }
                    }),
                }
            },
        );
    }

    /// Deletes the meeting being edited, for everyone.
    pub fn delete_edited(&mut self) {
        let Some(form) = self.edit.as_ref() else { return };
        let Some(m) = self.find(&form.key).cloned() else { return };
        let Some(cal) = m.calendar_id.clone() else { return };
        let key = m.key();
        self.meetings.retain(|x| x.key() != key);
        let id = m.id.clone();
        self.write(
            move |token| write::delete(&cal, &id, token),
            move |s, r| match r {
                Ok(()) => {
                    s.edit = None;
                    s.route = Route::Main;
                }
                Err(e) => {
                    s.meetings.push(m);
                    s.meetings.sort_by_key(|m| (m.start, m.end));
                    s.wrote(Err(e), |s, e| {
                        if let Some(f) = s.edit.as_mut() {
                            f.error = Some(e);
                            f.confirm_delete = false;
                        }
                    });
                }
            },
        );
    }

    /// Makes the composed event.
    pub fn create(&mut self) {
        let Some(c) = self.compose.as_ref() else { return };
        let plan = self.plan(c);
        if !plan.can_create(c.saving) {
            return;
        }
        let (Some(start), Some(end)) = (plan.start, plan.end()) else { return };
        let draft = write::Draft { title: plan.title.clone(), start, end, attendees: plan.people.clone(), meet: c.meet, notes: None };
        let calendar = c.calendar_id.clone().unwrap_or_else(|| self.primary_calendar_id());
        if let Some(c) = self.compose.as_mut() {
            c.saving = true;
            c.error = None;
        }
        self.write(
            move |token| write::insert(&draft, &calendar, token),
            |s, r| match r {
                Ok(()) => {
                    s.compose = None;
                    s.route = Route::Main;
                }
                Err(e) => {
                    if let Some(c) = s.compose.as_mut() {
                        c.saving = false;
                    }
                    s.wrote(Err(e), |s, e| {
                        if let Some(c) = s.compose.as_mut() {
                            c.error = Some(e);
                        }
                    });
                }
            },
        );
    }

    // Free/busy

    /// A calendar's busy time on `day`, when known (or the demo's).
    pub fn busy_of(&self, id: &str, day: Time) -> Option<FreeBusy> {
        if self.demo {
            return Some(demo::busy(id, day));
        }
        self.store.busy.get(&busy_key(id, day)).map(|(_, fb)| fb.clone())
    }

    /// Your own busy time on `day`: your meetings when Cue has that day, else free/busy.
    pub fn my_busy(&self, day: Time) -> Option<FreeBusy> {
        let (from, to) = google::window(self.now);
        if day >= from && day < to && self.loaded {
            let busy = self.meetings.iter().filter(|m| clock::same_day(m.start, day)).map(|m| (m.start, m.end)).collect();
            return Some(FreeBusy { busy, unavailable: false });
        }
        self.busy_of(&self.primary_calendar_id(), day)
    }

    /// Looks up whatever of `ids` on `day` isn't known or is stale.
    pub fn want_busy(&mut self, ids: &[String], day: Time) {
        if self.demo || self.source != Source::Google || self.account.is_none() {
            return;
        }
        let missing: Vec<String> = ids
            .iter()
            .map(|id| id.to_lowercase())
            .filter(|id| {
                let k = busy_key(id, day);
                !self.store.busy_pending.contains(&k) && self.store.busy.get(&k).is_none_or(|(at, _)| at.elapsed() >= BUSY_FRESH)
            })
            .collect();
        if missing.is_empty() {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        for id in &missing {
            self.store.busy_pending.insert(busy_key(id, day));
        }
        let session = self.sync.session.clone();
        let from = clock::start_of_day(day);
        let to = clock::add_days(from, 1);
        std::thread::spawn(move || {
            let result = crate::sync::with_token_value(&session, |token| google::free_busy(&missing, from, to, token));
            app.update(move |s, _| {
                for id in &missing {
                    s.store.busy_pending.remove(&busy_key(id, from));
                }
                match result {
                    Ok(all) => {
                        for (id, fb) in all {
                            s.store.busy.insert(busy_key(&id, from), (Instant::now(), fb));
                        }
                    }
                    Err(e) => eprintln!("Cue: free/busy: {e}"),
                }
            });
        });
    }

    /// Once a second: look up the busy time whatever's on screen needs.
    pub(crate) fn request_busy(&mut self) {
        if let Some(c) = &self.compose
            && self.route == Route::Compose
        {
            let plan = self.plan(c);
            let (lanes, day) = (plan.lanes[1..].to_vec(), plan.day);
            let (from, to) = google::window(self.now);
            let mut ids = lanes;
            if !(day >= from && day < to) {
                ids.push(self.primary_calendar_id());
            }
            self.want_busy(&ids, day);
        }
        if let Some(mv) = &self.moving {
            let ids: Vec<String> = mv.guests().iter().map(|p| p.email.clone()).collect();
            let day = mv.day();
            self.want_busy(&ids, day);
        }
    }

    // Contacts and groups

    fn fetch_contacts(&mut self) {
        if self.demo || self.source != Source::Google {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        self.store.contacts_at = Some(Instant::now());
        let session = self.sync.session.clone();
        let primary = self.primary_calendar_id();
        let now = self.now;
        let directory = self.store.scopes.can_see_coworkers();
        self.store.directory_pending = directory;
        std::thread::spawn(move || {
            let recent = crate::sync::with_token_value(&session, |token| google::people::recent(&primary, now, token));
            let coworkers = directory.then(|| crate::sync::with_token_value(&session, google::people::directory));
            app.update(move |s, _| {
                if let Ok(recent) = recent {
                    s.store.recent = recent;
                }
                match coworkers {
                    Some(Ok(all)) => s.store.coworkers = all,
                    // Usually the People API being off: try again in ten minutes, not twelve hours.
                    Some(Err(_)) => s.store.contacts_at = Some(Instant::now() - CONTACTS_EVERY + RETRY_LOOKUPS),
                    None => {}
                }
                s.store.directory_pending = false;
                s.merge_contacts();
                s.resolve_groups();
            });
        });
    }

    fn merge_contacts(&mut self) {
        let mut seen: HashSet<String> = self.store.recent.iter().map(|p| p.email.to_lowercase()).collect();
        let more: Vec<Person> = self.store.coworkers.iter().filter(|p| seen.insert(p.email.to_lowercase())).cloned().collect();
        self.store.contacts = self.store.recent.iter().cloned().chain(more).collect();
    }

    /// Google lists a mailing list on an invite like any other guest. Anyone in the directory is
    /// a person; anyone else at your company is looked up in Cloud Identity, once a session.
    fn resolve_groups(&mut self) {
        if self.demo || self.source != Source::Google {
            return;
        }
        let Some(domain) = self.account.as_deref().and_then(|e| e.rfind('@').map(|i| e[i..].to_lowercase())) else { return };
        let directory: HashSet<String> = self.store.coworkers.iter().map(|p| p.email.to_lowercase()).collect();
        let unknown: HashSet<String> = self
            .meetings
            .iter()
            .flat_map(|m| &m.people)
            .filter(|p| !p.is_self && !p.resource)
            .map(|p| p.email.to_lowercase())
            .filter(|e| !self.store.groups.contains_key(e) && !self.store.asking.contains(e) && e.ends_with(&domain) && !directory.contains(e))
            .collect();
        let can_ask = self.store.scopes.can_see_groups();
        if unknown.is_empty() || !(can_ask || !directory.is_empty()) || self.store.unanswered_at.is_some_and(|t| t.elapsed() < RETRY_LOOKUPS) {
            return;
        }
        let Some(app) = self.app.clone() else { return };
        self.store.asking.extend(unknown.iter().cloned());
        let session = self.sync.session.clone();
        let have_directory = !directory.is_empty();
        std::thread::spawn(move || {
            let token = if can_ask { crate::sync::with_token_value(&session, |t| Ok(t.to_owned())).ok() } else { None };
            let answers: Vec<(String, Option<bool>)> = std::thread::scope(|scope| {
                let handles: Vec<_> = unknown.iter().map(|email| scope.spawn(|| (email.clone(), token.as_deref().and_then(|t| google::people::is_group(email, t))))).collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            });
            app.update(move |s, _| {
                for (email, answer) in answers {
                    // When Google won't say (the API is off), someone at your company who isn't in
                    // the directory is a list far more often than not. With no directory either,
                    // ask again later.
                    match answer.or(have_directory.then_some(true)) {
                        Some(known) => {
                            s.store.groups.insert(email.clone(), known);
                        }
                        None => s.store.unanswered_at = Some(Instant::now()),
                    }
                    s.store.asking.remove(&email);
                }
                s.mark_groups();
            });
        });
    }

    fn mark_groups(&mut self) {
        let groups = &self.store.groups;
        for p in self.meetings.iter_mut().flat_map(|m| m.people.iter_mut()) {
            if groups.get(&p.email.to_lowercase()) == Some(&true) {
                p.is_group = true;
            }
        }
    }

    /// Forgets everything that came with the Google sign-in.
    pub(crate) fn forget_store(&mut self) {
        self.store = Store::default();
        self.settings.set_scopes("");
    }
}

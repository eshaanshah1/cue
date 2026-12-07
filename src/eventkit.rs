//! macOS Calendar (EventKit): whatever is synced under System Settings → Internet Accounts, the
//! alternative to reading Google directly. Cue-specific glue, kept to this one file: asking for
//! access, today's and tomorrow's events as meetings, and hearing when the store changes.
//!
//! Call everything on the UI thread (the store is made once, there).

#![allow(unsafe_code)]

use std::cell::OnceCell;
use std::ptr::NonNull;

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{Bool, ProtocolObject};
use objc2_core_graphics::CGColor;
use objc2_event_kit::{EKAuthorizationStatus, EKEntityType, EKEvent, EKEventStatus, EKEventStore, EKEventStoreChangedNotification, EKParticipantRole, EKParticipantStatus, EKParticipantType};
use objc2_foundation::{NSDate, NSError, NSNotification, NSNotificationCenter, NSObjectProtocol};

use crate::clock::Time;
use crate::meeting::{self, Known, Meeting};
use crate::people::Person;

/// Whether Cue may read the calendars.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    NotAsked,
    Granted,
    Denied,
}

thread_local! {
    static STORE: OnceCell<Retained<EKEventStore>> = const { OnceCell::new() };
    /// The change observer, kept for the process.
    static WATCH: OnceCell<Retained<ProtocolObject<dyn NSObjectProtocol>>> = const { OnceCell::new() };
}

fn with_store<R>(f: impl FnOnce(&EKEventStore) -> R) -> R {
    STORE.with(|s| f(s.get_or_init(|| unsafe { EKEventStore::new() })))
}

pub fn access() -> Access {
    match unsafe { EKEventStore::authorizationStatusForEntityType(EKEntityType::Event) } {
        EKAuthorizationStatus::FullAccess => Access::Granted,
        EKAuthorizationStatus::NotDetermined => Access::NotAsked,
        _ => Access::Denied,
    }
}

/// Asks for full access (macOS shows its prompt the first time); `done` gets the answer, on
/// another thread.
pub fn request(done: impl Fn(bool) + Send + Sync + 'static) {
    let block = RcBlock::new(move |granted: Bool, _: *mut NSError| done(granted.as_bool()));
    with_store(|store| unsafe { store.requestFullAccessToEventsWithCompletion(RcBlock::as_ptr(&block)) });
}

/// Calls `changed` (on the main queue) whenever the calendar store changes.
pub fn watch(changed: impl Fn() + 'static) {
    WATCH.with(|w| {
        if w.get().is_some() {
            return;
        }
        let block = RcBlock::new(move |_: NonNull<NSNotification>| changed());
        let observer = with_store(|store| unsafe {
            NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(Some(EKEventStoreChangedNotification), Some(store), None, &block)
        });
        let _ = w.set(observer);
    });
}

fn date(t: Time) -> Retained<NSDate> {
    NSDate::dateWithTimeIntervalSince1970(t.timestamp_millis() as f64 / 1000.0)
}

fn time(d: &NSDate) -> Option<Time> {
    let ms = (d.timeIntervalSince1970() * 1000.0) as i64;
    chrono::DateTime::from_timestamp_millis(ms).map(|t| t.with_timezone(&chrono::Local))
}

/// Timed meetings from `from` to `to`: no all-day events, cancelled ones or ones you declined.
pub fn meetings(from: Time, to: Time) -> Vec<Meeting> {
    if access() != Access::Granted {
        return Vec::new();
    }
    let events = with_store(|store| unsafe {
        let predicate = store.predicateForEventsWithStartDate_endDate_calendars(&date(from), &date(to), None);
        store.eventsMatchingPredicate(&predicate)
    });
    let mut out: Vec<Meeting> = events.iter().filter_map(|e| meeting(&e)).collect();
    out.sort_by(|a, b| (a.start, a.end).cmp(&(b.start, b.end)));
    out
}

fn meeting(e: &EKEvent) -> Option<Meeting> {
    unsafe {
        if e.isAllDay() || e.status() == EKEventStatus::Canceled {
            return None;
        }
        let (start, end) = (time(&e.startDate())?, time(&e.endDate())?);
        if meeting::covers_day(start, end) {
            return None;
        }
        let declined = e.attendees().is_some_and(|all| all.iter().any(|a| a.isCurrentUser() && a.participantStatus() == EKParticipantStatus::Declined));
        if declined {
            return None;
        }
        let url = e.URL().and_then(|u| u.absoluteString()).map(|s| s.to_string());
        let location = e.location().map(|s| s.to_string());
        let notes = e.notes().map(|s| s.to_string());
        let calendar = e.calendar();
        let calendar_name = calendar.as_ref().map(|c| c.title().to_string()).unwrap_or_default();
        let rgb = calendar.as_ref().and_then(|c| c.CGColor()).and_then(|c| rgb(&c));
        let link = meeting::detect(&[url.as_deref(), location.as_deref(), notes.as_deref()]).map(|l| l.reading(&[location.as_deref(), notes.as_deref()], Known::default()));
        let title = e.title().to_string();
        let mut m = Meeting::new(e.calendarItemIdentifier().to_string(), if title.is_empty() { "Untitled".to_owned() } else { title }, start, end, meeting::category_for(rgb, &calendar_name), calendar_name);
        m.link = link;
        m.room = meeting::place(location.as_deref());
        m.people = people(e);
        m.notes = notes.filter(|n| !n.trim().is_empty());
        Some(m)
    }
}

/// Everyone else invited, people and groups (not rooms), as macOS Calendar lists them.
unsafe fn people(e: &EKEvent) -> Vec<Person> {
    unsafe {
        let organizer = e.organizer().and_then(|o| o.URL().absoluteString()).map(|s| s.to_string());
        let Some(all) = e.attendees() else { return Vec::new() };
        all.iter()
            .filter(|a| !a.isCurrentUser() && matches!(a.participantType(), EKParticipantType::Person | EKParticipantType::Group))
            .map(|a| {
                let url = a.URL().absoluteString().map(|s| s.to_string()).unwrap_or_default();
                let status = match a.participantStatus() {
                    EKParticipantStatus::Accepted => "accepted",
                    EKParticipantStatus::Tentative => "tentative",
                    EKParticipantStatus::Declined => "declined",
                    _ => "needsAction",
                };
                Person {
                    email: url.trim_start_matches("mailto:").to_owned(),
                    name: a.name().map(|n| n.to_string()),
                    status: Some(status.to_owned()),
                    organizer: organizer.as_deref() == Some(url.as_str()),
                    optional: a.participantRole() == EKParticipantRole::Optional,
                    is_group: a.participantType() == EKParticipantType::Group,
                    ..Person::default()
                }
            })
            .collect()
    }
}

/// A calendar colour's red, green and blue (a grey's one value thrice).
fn rgb(c: &CGColor) -> Option<[f32; 3]> {
    let n = CGColor::number_of_components(Some(c));
    let p = CGColor::components(Some(c));
    if p.is_null() {
        return None;
    }
    // SAFETY: CoreGraphics returns `n` components (the colour space's plus alpha).
    let v = unsafe { std::slice::from_raw_parts(p, n) };
    match n {
        4.. => Some([v[0] as f32, v[1] as f32, v[2] as f32]),
        2 | 3 => Some([v[0] as f32; 3]),
        _ => None,
    }
}

//! Loading meetings, as the Swift app's `CalendarStore` did: Google Calendar with a browser
//! sign-in (the token in the Keychain), polled every three minutes, on wake and when the popover
//! opens; or macOS Calendar, read again whenever its store changes. Network and Keychain work runs
//! on a thread and lands with `AppHandle::update`; a read for a source since switched away from
//! is dropped.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::Tx;

use crate::app::{Cue, Gate};
use crate::clock::{self, Time};
use crate::eventkit;
use crate::google::auth::{self, Account, Client, Tokens};
use crate::google::{self, GoogleError};
use crate::meeting::Meeting;
use crate::settings::Source;

/// How often Google is read.
const POLL: Duration = Duration::from_secs(180);
/// How soon to try again after a failed read.
const RETRY: Duration = Duration::from_secs(60);
/// Opening the popover reads again when the last read is older than this.
const POPOVER_STALE: Duration = Duration::from_secs(60);

/// The Google sign-in, shared with the reading threads.
#[derive(Default)]
pub(crate) struct Session {
    client: Option<Client>,
    account: Option<Account>,
    /// The access token and when it stops working.
    token: Option<(String, Instant)>,
    /// The scopes Google last said the sign-in has, for the UI thread to pick up.
    scope: Option<String>,
}

#[derive(Default)]
pub struct Sync {
    pub(crate) session: Arc<Mutex<Session>>,
    fetching: bool,
    pub(crate) fetched_at: Option<Instant>,
    retry_at: Option<Instant>,
    /// The day last read, to read again after midnight.
    day: Option<chrono::NaiveDate>,
    /// Bumped when the source changes or Google signs out, so older reads are dropped.
    generation: u64,
    cancel: Option<Arc<AtomicBool>>,
}

/// A read's meetings, and from Google every calendar too.
type Read = Result<(Vec<Meeting>, Option<Vec<google::Calendar>>), GoogleError>;

impl Cue {
    /// Starts reading the chosen source.
    pub fn start(&mut self) {
        if self.demo {
            return;
        }
        self.sync.generation += 1;
        match self.source {
            Source::Google => self.start_google(),
            Source::Macos => self.start_macos(),
        }
    }

    fn start_google(&mut self) {
        let Some(client) = Client::load() else {
            self.gate = Gate::NoClient;
            return;
        };
        lock(&self.sync.session).client = Some(client);
        self.gate = Gate::Open;
        let Some(app) = self.app.clone() else { return };
        // The Keychain may ask the user (an item the Swift app made): never on the UI thread.
        std::thread::spawn(move || {
            let account = auth::saved_account();
            app.update(move |s, _| {
                s.account = account.as_ref().map(|a| a.email.clone());
                let signed_in = account.is_some();
                lock(&s.sync.session).account = account;
                if signed_in {
                    s.fetch();
                } else {
                    s.gate = Gate::Google;
                }
            });
        });
    }

    fn start_macos(&mut self) {
        match eventkit::access() {
            eventkit::Access::Granted => {
                self.gate = Gate::Open;
                self.watch_macos();
                self.fetch();
            }
            eventkit::Access::Denied => self.gate = Gate::MacosDenied,
            eventkit::Access::NotAsked => {
                self.gate = Gate::MacosWaiting;
                let Some(app) = self.app.clone() else { return };
                eventkit::request(move |granted| {
                    app.update(move |s, tx| {
                        if s.source != Source::Macos {
                            return;
                        }
                        if granted {
                            s.gate = Gate::Open;
                            s.watch_macos();
                            s.fetch();
                        } else {
                            s.gate = Gate::MacosDenied;
                        }
                        s.settle(tx);
                    });
                });
            }
        }
    }

    fn watch_macos(&self) {
        let Some(app) = self.app.clone() else { return };
        eventkit::watch(move || {
            app.update(|s, _| {
                if s.source == Source::Macos {
                    s.fetch();
                }
            })
        });
    }

    /// Once a second: read again when it's time (every three minutes, a minute after a failure,
    /// and after midnight).
    pub(crate) fn poll(&mut self, before: Time) {
        let due = |at: Option<Instant>, every: Duration| at.is_none_or(|t| t.elapsed() >= every);
        let new_day = self.sync.day.is_some_and(|d| d != self.now.date_naive()) || !clock::same_day(before, self.now);
        let retry = self.sync.retry_at.is_some_and(|t| Instant::now() >= t);
        if self.gate == Gate::Open && (retry || (self.loaded && (due(self.sync.fetched_at, POLL) || new_day))) {
            self.fetch();
        }
    }

    /// Reads again if the last read is older than the popover allows (or `force`, after a wake).
    pub fn refresh_if_stale(&mut self, force: bool) {
        if self.demo || self.gate != Gate::Open {
            return;
        }
        if force || self.sync.fetched_at.is_none_or(|t| t.elapsed() >= POPOVER_STALE) {
            self.fetch();
        }
    }

    /// Reads today's and tomorrow's meetings from the chosen source.
    pub fn fetch(&mut self) {
        if self.demo || self.sync.fetching {
            return;
        }
        let generation = self.sync.generation;
        match self.source {
            Source::Macos => {
                let (from, to) = google::window(clock::now());
                let read = Ok((eventkit::meetings(from, to), None));
                self.landed(generation, read);
            }
            Source::Google => {
                let Some(app) = self.app.clone() else { return };
                self.sync.fetching = true;
                let session = self.sync.session.clone();
                std::thread::spawn(move || {
                    let read = read_google(&session);
                    app.update(move |s, tx| {
                        s.sync.fetching = false;
                        s.landed(generation, read);
                        s.settle(tx);
                    });
                });
            }
        }
    }

    fn landed(&mut self, generation: u64, read: Read) {
        if generation != self.sync.generation {
            return;
        }
        self.sync.fetched_at = Some(Instant::now());
        self.sync.retry_at = None;
        let scope = lock(&self.sync.session).scope.take();
        if let Some(scope) = scope {
            self.granted(&scope);
        }
        match read {
            Ok((meetings, calendars)) => {
                self.meetings = meetings;
                self.loaded = true;
                self.offline = false;
                self.sync.day = Some(clock::now().date_naive());
                self.gate = Gate::Open;
                if let Some(calendars) = calendars {
                    self.read_more(calendars);
                }
            }
            Err(GoogleError::Expired) => {
                self.account = None;
                self.meetings.clear();
                self.gate = Gate::Expired;
            }
            Err(e) => {
                eprintln!("Cue: reading the calendar: {e}");
                self.offline = matches!(e, GoogleError::Network(_));
                self.sync.retry_at = Some(Instant::now() + RETRY);
                if !self.loaded {
                    self.gate = if self.offline { Gate::Open } else { Gate::Failed(e.to_string()) };
                }
            }
        }
    }

    /// The browser sign-in: opens Google's consent page and waits for it on a thread.
    pub fn sign_in(&mut self, tx: &mut Tx) {
        let _ = tx;
        let Some(app) = self.app.clone() else { return };
        let Some(client) = lock(&self.sync.session).client.clone() else {
            self.gate = Gate::NoClient;
            return;
        };
        if let Some(old) = self.sync.cancel.take() {
            old.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.sync.cancel = Some(cancel.clone());
        self.gate = Gate::SigningIn;
        let opener = app.clone();
        std::thread::spawn(move || {
            let result = auth::sign_in(&client, cancel, move |url| {
                opener.update(move |_, tx| {
                    if let Err(e) = tx.open_url(&url) {
                        eprintln!("Cue: can't open the browser for sign-in: {e}");
                    }
                })
            });
            app.update(move |s, tx| {
                s.signed_in(result);
                s.settle(tx);
            });
        });
    }

    fn signed_in(&mut self, result: Result<(Account, Tokens), GoogleError>) {
        self.sync.cancel = None;
        match result {
            Ok((account, tokens)) => {
                self.account = Some(account.email.clone());
                let mut session = lock(&self.sync.session);
                session.account = Some(account);
                session.token = Some((tokens.access, Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(60))));
                drop(session);
                if let Some(scope) = &tokens.scope {
                    self.granted(scope);
                }
                self.gate = Gate::Open;
                self.sync.generation += 1;
                self.fetch();
            }
            Err(GoogleError::Cancelled) => {
                if self.gate == Gate::SigningIn {
                    self.gate = Gate::Google;
                }
            }
            Err(e) => self.gate = Gate::Failed(e.to_string()),
        }
    }

    pub fn cancel_sign_in(&mut self) {
        if let Some(cancel) = self.sync.cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.gate = Gate::Google;
    }

    pub fn sign_out(&mut self, tx: &mut Tx) {
        let account = {
            let mut session = lock(&self.sync.session);
            session.token = None;
            session.account.take()
        };
        if let Some(account) = account {
            std::thread::spawn(move || auth::sign_out(&account));
        }
        self.sync.generation += 1;
        self.account = None;
        self.meetings.clear();
        self.loaded = false;
        self.gate = Gate::Google;
        self.forget_store();
        self.route = crate::app::Route::Main;
        self.settle(tx);
    }

    pub fn set_source(&mut self, source: Source, tx: &mut Tx) {
        if source != self.source {
            self.cancel_sign_in();
            self.source = source;
            self.settings.set_source(source);
            self.meetings.clear();
            self.loaded = false;
            self.sync.fetched_at = None;
            self.start();
        }
        self.settle(tx);
    }
}

/// A valid access token (refreshed when it's near its end), then every shown calendar's
/// meetings. A token Google turns down mid-read is refreshed once and the read tried again.
fn read_google(session: &Mutex<Session>) -> Read {
    let read = with_token_value(session, |token| google::fetch(token, clock::now()))?;
    Ok((read.meetings, Some(read.calendars)))
}

/// Runs `op` with a valid access token; a token Google turns down is refreshed once and `op`
/// tried again.
pub(crate) fn with_token_value<T>(session: &Mutex<Session>, op: impl Fn(&str) -> Result<T, GoogleError>) -> Result<T, GoogleError> {
    match op(&token(session, false)?) {
        Err(GoogleError::Expired) => op(&token(session, true)?),
        other => other,
    }
}

/// Runs a write once with a valid access token. Unlike a read it isn't retried, so a write that
/// reached Google can't land twice.
pub(crate) fn with_token(session: &Mutex<Session>, op: impl FnOnce(&str) -> Result<(), GoogleError>) -> Result<(), GoogleError> {
    let token = token(session, false)?;
    op(&token)
}

fn token(session: &Mutex<Session>, fresh: bool) -> Result<String, GoogleError> {
    let (client, account) = {
        let s = lock(session);
        if !fresh
            && let Some((token, until)) = &s.token
            && Instant::now() < *until
        {
            return Ok(token.clone());
        }
        (s.client.clone().ok_or(GoogleError::Expired)?, s.account.clone().ok_or(GoogleError::Expired)?)
    };
    let tokens = auth::refresh(&client, &account)?;
    let mut s = lock(session);
    s.token = Some((tokens.access.clone(), Instant::now() + Duration::from_secs(tokens.expires_in.saturating_sub(60))));
    if tokens.scope.is_some() {
        s.scope = tokens.scope;
    }
    Ok(tokens.access)
}

fn lock(session: &Mutex<Session>) -> std::sync::MutexGuard<'_, Session> {
    session.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

//! What Cue remembers between launches: where calendars come from and whether alerts are on,
//! in Rune's prefs file (the Swift app's `UserDefaults` keys, under `com.eshaanshah.cue`).

use rune::prefs::Prefs;
use serde::{Deserialize, Serialize};

/// Where the meetings come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Google Calendar, read directly with a Google sign-in.
    Google,
    /// macOS Calendar (EventKit): whatever System Settings → Internet Accounts syncs.
    Macos,
}

pub struct Settings {
    prefs: Prefs,
}

impl Settings {
    pub fn open() -> Settings {
        Settings { prefs: Prefs::open("com.eshaanshah.cue") }
    }

    /// Kept in memory only: demo runs and snapshots never touch the real settings.
    pub fn scratch() -> Settings {
        Settings { prefs: Prefs::memory() }
    }

    pub fn source(&self) -> Source {
        self.prefs.get("calendarSource").unwrap_or(Source::Google)
    }

    pub fn set_source(&mut self, source: Source) {
        let _ = self.prefs.set("calendarSource", &source);
    }

    /// Whether a call's alert comes up a minute before it starts.
    pub fn alerts(&self) -> bool {
        self.prefs.get("alertsEnabled").unwrap_or(true)
    }

    pub fn set_alerts(&mut self, on: bool) {
        let _ = self.prefs.set("alertsEnabled", &on);
    }

    /// The scopes the Google sign-in was granted, as Google last said.
    pub fn scopes(&self) -> String {
        self.prefs.get("googleScopes").unwrap_or_default()
    }

    pub fn set_scopes(&mut self, scopes: &str) {
        let _ = if scopes.is_empty() { self.prefs.remove("googleScopes") } else { self.prefs.set("googleScopes", &scopes) };
    }

    /// Whether Cue has asked an older sign-in for everything once already.
    pub fn asked_for_access(&self) -> bool {
        self.prefs.get("askedForAccess.groups").unwrap_or(false)
    }

    pub fn set_asked_for_access(&mut self) {
        let _ = self.prefs.set("askedForAccess.groups", &true);
    }
}

/// Whether Cue opens at login. Only a bundled `.app` can register (`scripts/bundle.sh`); a bare
/// binary reads as off. Blocking: call it off the UI thread.
pub fn launch_at_login() -> bool {
    rune::login_item_status().is_enabled()
}

/// Turns launch at login on or off; returns whether it's on now. Blocking, like
/// [`launch_at_login`].
pub fn set_launch_at_login(on: bool) -> bool {
    match rune::set_login_item(on) {
        Ok(status) => status.is_enabled(),
        Err(e) => {
            eprintln!("Cue: open at login: {e}");
            launch_at_login()
        }
    }
}

# Cue

A menu bar calendar for macOS. Shows your next meeting, gets you into the call in one click, and puts a reminder on screen a minute before a meeting starts.

Cue is written in Rust on [Rune](https://github.com/eshaanshah1/studio/tree/main/rune), with Studio's UI library (`studio-ui`) for its tokens and components. The design it follows is Studio's Cue page (`apps/studio/src/pages/cue.rs`).

## Build and run

Rune and `studio-ui` come from github.com/eshaanshah1/studio at a pinned revision (see `Cargo.toml`). To build against a local Studio checkout instead, point them (and the `[patch.crates-io]` entries) at it by path.

```sh
scripts/bundle.sh             # → build/Cue.app (release, ad-hoc signed, LSUIElement)
scripts/bundle.sh --install   # also copy it to /Applications and open it
env -u RUSTUP_TOOLCHAIN cargo run   # a bare debug binary (no Open at Login, no calendar prompt)
```

`.cargo/config.toml` builds through sccache. `env -u RUSTUP_TOOLCHAIN` lets `rust-toolchain.toml` pick the toolchain.

Cue reads Google Calendar directly. Click the menu bar item and choose **Sign in with Google**. The OAuth client lives in `google-oauth.json`, which is git-ignored and copied into the app by `scripts/bundle.sh`. The sign-in token is kept in the Keychain (the same item the Swift Cue used), and Cue reads Google every three minutes, plus on wake and when you open the popover (if the last read is over a minute old).

Sign-in asks for the Swift app's scopes: `calendar.events`, `calendar.readonly`, `directory.readonly` and `cloud-identity.groups.readonly`. A sign-in from before Cue asked for all of them is asked once to sign in again, and again whenever something needs write access. Finding coworkers by name needs the People API enabled on the OAuth client's project, and showing mailing lists as groups needs the Cloud Identity API; without them Cue still knows the people you've met with lately.

To use macOS Calendar instead, pick it from the gear menu. Cue then reads whatever is synced under System Settings → Internet Accounts, and reads again whenever the calendar store changes.

Because the build is ad-hoc signed, macOS may ask again for Keychain or calendar access after a rebuild. Choose Always Allow. While the Google Cloud app is in Testing, Google signs you out every 7 days.

## Using it

- The menu bar item names the next meeting (`Standup at 10:30 AM`), counts down within the hour (`Standup in 12m`), and takes the accent within ten minutes of a start and in a meeting's last three. A minute before a call it reads `Join Standup`, and a click joins. Right-click or Ctrl-click opens the popover then.
- The popover shows the next meeting with Join, today as a ribbon, what's later today and tomorrow, and a footer: New event (⌘N), the calendar, and the gear menu (source, sign in/out, meeting alerts, Open at login, Quit). Esc steps back a screen, then closes it.
- Click a meeting (a row, the hero's title or its block on the ribbon) for its details: Join, your reply (Yes, Maybe, No), who's invited, the notes, Open in Google Calendar, and Edit for meetings you can change (title, day, time, guests, notes; Delete for your own; ⌘S saves).
- Drag a meeting along the ribbon to a new time. Guests' busy time shows under it, and the top of the popover says who can't make it. Let go and it asks to Move (yours: Google emails the guests) or Propose (someone else's: Cue replies Maybe with the new time as a note, which Google sends the organiser). Return confirms, Esc cancels.
- New event reads one line, like `Design sync with Priya tomorrow at 3pm 45m`: the title, the people (from your recent meetings and your Workspace directory, or typed emails), the day, the time and the length. Chips change any of it; Find a time shows everyone's day side by side (pinch or ⌘-scroll to zoom, drag to scroll, click to pick a time) and suggests free times when the one asked for clashes. Create (⌘Return) adds a Google Meet call unless you turn it off, and Google emails the invites.
- With macOS Calendar, Cue reads only: New event opens Calendar.app, and details have no reply or Edit.
- A minute before a call, the alert fills the screen. Esc, a click outside it, or switching away shrinks it to a card in the top-right corner. Join (or Return) opens the call and closes everything; **In 1 min** brings it back a minute later; **Dismiss** closes it for good. Zoom links open in the Zoom app when it's installed.

## Demo mode

Runs on the demo day at a pretend time and never opens real links (it prints what it would open).

```sh
target/debug/Cue --demo 10:18 --show popover   # the popover
target/debug/Cue --demo 10:29:10               # the alert comes up at 10:29
target/debug/Cue --demo 10:37 --show card      # the minimized card
target/debug/Cue --snapshot snaps              # every surface to PNGs, dark and light
```

`--show` takes `popover`, `alert` or `card`. `--snapshot` needs a debug build (or `--features snapshot`): it renders each scene headlessly (`popover`, `popover-backtoback`, `popover-signin`, `popover-macos`, `menubar`, `alert`, `alert-zoom`, `card`, `compose-conflict`, `compose-ok`, `compose-unknown`, `findtime`, `detail`, `detail-invite`, `edit`, `move-strip`, `move-strip-drop`, `move-lanes`, `move-propose`, `permission`) and writes the menu bar item's own images (`item-*.png`). In demo mode writes change the demo day in memory and print instead of reaching Google.

## Layout

- `src/main.rs`: arguments, the app and its windows, the menu bar item, the one-second ticker.
- `src/app.rs`: Cue's state and actions (join, open, snooze, dismiss, minimize, the gear menu, the popover's screens).
- `src/flow.rs`: the alert flow and what the menu bar and popover show at a moment. Pure, with tests.
- `src/sync.rs`: reading Google (`src/google/`) or macOS Calendar (`src/eventkit.rs`), polling, sign-in.
- `src/store.rs`: writing back (reply, move, propose, edit, delete, create), free/busy, contacts and groups.
- `src/compose.rs`, `src/moving.rs`, `src/people.rs`: reading a new event's text, moving a meeting, how names read. Pure, with tests.
- `src/meeting.rs`: meetings, call links and codes, calendar colours mapped onto Studio's six categories.
- `src/windows.rs`: the popover (the primary window), the full-screen alert and the floating card.
- `src/tray.rs`: the menu bar item, drawn with Rune into a template image.
- `src/ui/`: the surfaces, built from `studio-ui` only, with headless tests that click and drag through the popover (`src/ui/tests.rs`).
- `src/snapshot.rs`, `src/demo.rs`: snapshot scenes and the demo day.
- `mockups/` and `docs/` are from the Swift app.

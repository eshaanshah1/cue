# Cue

A menu bar calendar for macOS. Shows your next meeting, gets you into the call in one click, and puts a reminder on screen a minute before a meeting starts.

Cue is written in Rust on [Rune](https://github.com/eshaanshah1/studio/tree/main/rune), with Studio's UI library (`studio-ui`) for its tokens and components. The design it follows is Studio's Cue page (`apps/studio/src/pages/cue.rs`).

## Build and run

Cue builds against a Studio checkout beside it (`../ui`, for `rune` and `studio-ui`) until those deps move to a pinned git revision of github.com/eshaanshah1/studio (see `Cargo.toml`).

```sh
scripts/bundle.sh             # → build/Cue.app (release, ad-hoc signed, LSUIElement)
scripts/bundle.sh --install   # also copy it to /Applications and open it
env -u RUSTUP_TOOLCHAIN cargo run   # a bare debug binary (no Open at Login, no calendar prompt)
```

`.cargo/config.toml` builds through sccache. `env -u RUSTUP_TOOLCHAIN` lets `rust-toolchain.toml` pick the toolchain.

Cue reads Google Calendar directly. Click the menu bar item and choose **Sign in with Google**. The OAuth client lives in `google-oauth.json`, which is git-ignored and copied into the app by `scripts/bundle.sh`. The sign-in token is kept in the Keychain (the same item the Swift Cue used), and Cue reads Google every three minutes, plus on wake and when you open the popover (if the last read is over a minute old).

Sign-in asks for the Swift app's scopes: `calendar.events`, `calendar.readonly`, `directory.readonly` and `cloud-identity.groups.readonly`. This version only reads; editing, moving, creating and replying come back in the next phase.

To use macOS Calendar instead, pick it from the gear menu. Cue then reads whatever is synced under System Settings → Internet Accounts, and reads again whenever the calendar store changes.

Because the build is ad-hoc signed, macOS may ask again for Keychain or calendar access after a rebuild. Choose Always Allow. While the Google Cloud app is in Testing, Google signs you out every 7 days.

## Using it

- The menu bar item names the next meeting (`Standup at 10:30 AM`), counts down within the hour (`Standup in 12m`), and takes the accent within ten minutes of a start and in a meeting's last three. A minute before a call it reads `Join Standup`, and a click joins. Right-click or Ctrl-click opens the popover then.
- The popover shows the next meeting with Join, today as a ribbon, what's later today and tomorrow, and a footer: New event (Google Calendar's editor, or Calendar.app), the calendar, and the gear menu (source, sign in/out, meeting alerts, Open at login, Quit).
- A minute before a call, the alert fills the screen. Esc, a click outside it, or switching away shrinks it to a card in the top-right corner. Join (or Return) opens the call and closes everything; **In 1 min** brings it back a minute later; **Dismiss** closes it for good. Zoom links open in the Zoom app when it's installed.

## Demo mode

Runs on the demo day at a pretend time and never opens real links (it prints what it would open).

```sh
target/debug/Cue --demo 10:18 --show popover   # the popover
target/debug/Cue --demo 10:29:10               # the alert comes up at 10:29
target/debug/Cue --demo 10:37 --show card      # the minimized card
target/debug/Cue --snapshot snaps              # every surface to PNGs, dark and light
```

`--show` takes `popover`, `alert` or `card`. `--snapshot` needs a debug build (or `--features snapshot`): it renders each scene headlessly (`popover`, `popover-backtoback`, `popover-signin`, `popover-macos`, `menubar`, `alert`, `alert-zoom`, `card`) and writes the menu bar item's own images (`item-*.png`).

## Layout

- `src/main.rs`: arguments, the app and its windows, the menu bar item, the one-second ticker.
- `src/app.rs`: Cue's state and actions (join, open, snooze, dismiss, minimize, the gear menu).
- `src/flow.rs`: the alert flow and what the menu bar and popover show at a moment. Pure, with tests.
- `src/sync.rs`: reading Google (`src/google/`) or macOS Calendar (`src/eventkit.rs`), polling, sign-in.
- `src/meeting.rs`: meetings, call links and codes, calendar colours mapped onto Studio's six categories.
- `src/windows.rs`: the popover (the primary window), the full-screen alert and the floating card.
- `src/tray.rs`: the menu bar item, drawn with Rune into a template image.
- `src/ui/`: the surfaces, built from `studio-ui` only.
- `src/snapshot.rs`, `src/demo.rs`: snapshot scenes and the demo day.
- `mockups/` and `docs/` are from the Swift app.

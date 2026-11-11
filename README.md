# Things for Windows

A personal Things 3 client for Windows, written in Rust with
[GPUI](https://www.gpui.rs/) and [GPUI Kit](https://gpui-kit.com). It syncs
with your Things Cloud account, so tasks entered on a Mac, iPhone or iPad show
up on Windows.

Not affiliated with Cultured Code. Things Cloud has no public API: this app
uses the protocol reverse-engineered by
[things3-cloud](https://github.com/evanpurkhiser/things3-cloud) and presents
itself as Things for Mac. It may stop working if Cultured Code changes the
service.

## What works

- Inbox, Today (with This Evening), Upcoming, Anytime, Someday, Logbook, Trash
- Areas, projects with headings and progress, tags, search
- Inline task details: notes with clickable links, checklist, tags, dates,
  reminder time
- Offline first: a local copy loads instantly, then syncs every minute while
  the window is open and every 5 minutes from the tray
- Tray icon, close to tray, start with Windows, single instance
- Reminder notifications for tasks that have a reminder set

## Editing

Two edits are supported: **completing/reopening a to-do** (click its
checkbox) and **adding a to-do** (Ctrl+N or the + button; it goes into the
list you're looking at). Editing is off until you turn on **Allow editing** in
the ⚙ menu.

Safeguards:

- Every edit syncs first, so it's planned against the latest data and only
  the changed fields are sent.
- Repeating to-dos whose repeat format isn't understood, headings, projects
  and very old items are never changed.
- Nothing is ever permanently deleted; undoing an add moves it to Trash.
- Ctrl+Z (or Undo in the toast) reverts the last edit.
- Every commit is recorded in `%LOCALAPPDATA%\ThingsWin\writes.log` with the
  exact changes sent and the server's answer.

In `--demo` mode edits apply to the sample data only.

## Build

Needs Rust stable (MSVC) and Visual Studio Build Tools with the Windows SDK.

```bash
cargo build --release -p things-win
```

The app is `target\release\things-win.exe`. Run it with `--demo` to try the
UI on sample data without an account.

## Install and update

```bash
powershell -ExecutionPolicy Bypass -File scripts\install.ps1
```

This builds the release exe and installs it for your user (no admin
rights), in `%LOCALAPPDATA%\Programs\ThingsWin`, with a Start menu shortcut,
a desktop shortcut (`-NoDesktopShortcut` skips it) and an entry in
**Settings > Apps**. Run the same command again after changing the code: it
closes the running app (`things-win --quit`), replaces the exe and restarts it
in the tray. `-NoBuild` installs the existing build.

Uninstall from **Settings > Apps**, or:

```bash
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 -Uninstall
```

Uninstalling keeps your data and sign-in. Sign out in the app first to
remove them.

## Keyboard

| Keys | Action |
|---|---|
| Ctrl+1 … Ctrl+7 | Inbox, Today, Upcoming, Anytime, Someday, Logbook, Trash |
| ↑ / ↓ | Move selection |
| Enter / Space | Open task details, or open a project |
| Esc | Close details, clear search |
| Ctrl+F | Search |
| F5 / Ctrl+R | Sync now |
| Ctrl+N | New to-do in the current list |
| Ctrl+Z | Undo the last edit |

## Developer CLI

`things-dev` syncs into a separate local database and prints the lists, which
is the quickest way to compare what this app computes with what Things shows
on your devices.

```bash
cargo run -p things-dev -- login you@example.com
```

```bash
cargo run -p things-dev -- sync
```

```bash
cargo run -p things-dev -- stats
```

```bash
cargo run -p things-dev -- view today
```

`login` asks for your password and stores it, with the history key, in
Windows Credential Manager (entry `ThingsWin`). The app uses the same entry,
so logging in once covers both.

## Files

| What | Where |
|---|---|
| Credentials | Windows Credential Manager, `ThingsWin` |
| Local copy of your account | `%LOCALAPPDATA%\ThingsWin\replica.db` |
| Logs | `%LOCALAPPDATA%\ThingsWin\logs\` |
| Settings | `%APPDATA%\ThingsWin\settings.json` |

Signing out deletes the credentials and the local copy.

## Layout

| Crate | Purpose |
|---|---|
| `crates/things-cloud` | Protocol: wire format, ID canonicalization, notes, async HTTP client |
| `crates/things-core` | SQLite replica, fold, typed model, list rules, sync engine, reminders |
| `crates/things-dev` | Developer CLI |
| `crates/things-win` | The GPUI app |

See `THIRD_PARTY_LICENSES.md` for the code this builds on.

# Things for Windows

A personal Things 3 client for Windows, written in Rust with
[GPUI](https://www.gpui.rs/) and [GPUI Kit](https://gpui-kit.com). It syncs
with your Things Cloud account, so tasks entered on a Mac, iPhone or iPad show
up on Windows.

> **Disclaimer:** This app was built **strictly for personal use** and is shared
> as-is. I have **no connection or affiliation with Cultured Code or the Things 3
> team**. "Things" and "Things 3" are trademarks of Cultured Code GmbH & Co. KG.
>
> Things Cloud has no official public API: this app uses the protocol
> reverse-engineered by
> [things3-cloud](https://github.com/evanpurkhiser/things3-cloud) and presents
> itself as Things for Mac. It may stop working at any time if Cultured Code
> changes the service. You need an existing Things Cloud account (set up in an
> official Things 3 app) to sync.

## What works

- Inbox, Today (with This Evening), Upcoming, Anytime, Someday, Deadlines,
  Logbook, Trash
- Areas, projects with headings and progress, tags, search
- Inline task details: selectable notes with clickable links, checklist, tags,
  dates, reminder time
- Offline first: a local copy loads instantly, then syncs every minute while
  the window is open and every 5 minutes from the tray
- Windows integration: Mica window backdrop, automatic light/dark system theme,
  tray icon, close to tray, start with Windows, single instance
- Reminder notifications for tasks that have a reminder set

## Editing

Two edits are supported: **completing/reopening a to-do** (click its
checkbox) and **adding a to-do** (Ctrl+N or the + button; it goes into the
list you're looking at, except in Deadlines, Logbook, Trash and Search).
Editing is off by default until you turn on **Allow editing** in the ⚙ menu.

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

## Requirements and build

Windows (`x86_64-pc-windows-msvc`) with Rust 1.92+ stable (MSVC; see
`rust-toolchain.toml`) and Visual Studio Build Tools with the Windows SDK.

```bash
cargo build --release -p things-win
```

The app is `target\release\things-win.exe`.

Command-line flags:

- `--demo` — run on sample data without signing in or touching saved data
- `--minimized` — start hidden in the system tray
- `--quit` — ask a running instance to exit cleanly

Unit and sync tests for the core crates can be run with:

```bash
cargo test -p things-cloud -p things-core
```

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
| Ctrl+1 … Ctrl+8 | Inbox, Today, Upcoming, Anytime, Someday, Logbook, Trash, Deadlines |
| ↑ / ↓ | Move selection |
| Enter / Space | Open task details, or open a project |
| Esc | Close details, clear search |
| Ctrl+F | Search |
| F5 / Ctrl+R | Sync now |
| Ctrl+N | New to-do in the current list |
| Ctrl+Z | Undo the last edit |

## Developer CLI

`things-dev` is a read-only CLI that syncs into a separate local database and
prints lists, which is the quickest way to compare what this app computes with
what Things shows on your devices.

```bash
cargo run -p things-dev -- login you@example.com
cargo run -p things-dev -- sync
cargo run -p things-dev -- stats
cargo run -p things-dev -- view today
```

Run `cargo run -p things-dev -- --help` for all commands (`view` supports
`inbox`, `today`, `upcoming`, `anytime`, `someday`, `deadlines`, `logbook`,
`trash`; plus `projects`, `project`, `refold`, `logout` and `export-log`).

`login` asks for your password and stores it, with the history key, in
Windows Credential Manager (entry `ThingsWin`). The app uses the same entry,
so logging in once covers both.

## Privacy and local files

The app communicates only with Cultured Code's Things Cloud servers
(`cloud.culturedcode.com`). There is no telemetry, analytics or third-party
backend. Credentials are stored only in Windows Credential Manager and are
never written to disk or logs.

| What | Where |
|---|---|
| Credentials | Windows Credential Manager, `ThingsWin` |
| Local copy of your account | `%LOCALAPPDATA%\ThingsWin\replica.db` |
| Write audit log | `%LOCALAPPDATA%\ThingsWin\writes.log` |
| App logs | `%LOCALAPPDATA%\ThingsWin\logs\` |
| Instance ID & fired reminders | `%LOCALAPPDATA%\ThingsWin\instance-id`, `fired-reminders.json` |
| Settings | `%APPDATA%\ThingsWin\settings.json` |

Signing out deletes the credentials and the local copy.

`settings.json` stores sync polling intervals (`poll_foreground_secs`, minimum
60; `poll_background_secs`, minimum 120), `reminders`, `editing`,
`start_with_windows`, and `close_to_tray`.

## Layout

| Crate | Purpose |
|---|---|
| `crates/things-cloud` | Protocol: wire format, ID canonicalization, notes, async HTTP client |
| `crates/things-core` | SQLite replica, fold, typed model, list rules, sync engine, reminders |
| `crates/things-dev` | Read-only developer CLI |
| `crates/things-win` | The Windows GPUI app |

## License

Licensed under the [MIT License](LICENSE). See
[THIRD_PARTY_LICENSES.md](THIRD_PARTY_LICENSES.md) for the third-party code
and libraries this builds on.

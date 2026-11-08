//! App-wide state: the current snapshot, sync status and account.

use std::sync::Arc;

use chrono::NaiveDate;
use gpui_kit::{Context, Entity, Task};
use things_cloud::Client;
use things_core::{
    Replica, Snapshot, dates, paths, secrets,
    mutations::Mutation,
    sync::{self, Cadence, Command, Credentials, Phase, SyncConfig, SyncEvent, SyncHandle, SyncStatus, WriteDone},
};

use crate::{runtime, settings::Settings};

pub struct AppState {
    pub snapshot: Arc<Snapshot>,
    pub status: SyncStatus,
    pub account: Option<String>,
    pub today: NaiveDate,
    pub settings: Settings,
    pub login_busy: bool,
    pub login_error: Option<String>,
    /// A task to reveal in the main window (from a notification click).
    pub focus_request: Option<things_core::Id>,
    /// Short message for the toast at the bottom of the window.
    pub notice: Option<Notice>,
    /// How to undo the last edit, if it can be undone.
    pub undo: Option<Mutation>,
    /// Edits sent but not yet confirmed.
    pub writes_in_flight: usize,
    /// Main window HWND, for hiding to and restoring from the tray.
    pub hwnd: Option<isize>,
    /// Sample data; never touches saved credentials, settings or the network.
    demo: bool,
    /// Demo data as folded state, so demo edits can be applied locally.
    demo_state: Option<things_core::fold::State>,
    client: Option<Client>,
    credentials: Option<Credentials>,
    sync: Option<SyncHandle>,
    _event_loop: Option<Task<()>>,
    _clock: Task<()>,
}

impl AppState {
    /// Normal startup: signs in with saved credentials if there are any.
    pub fn new(settings: Settings, cx: &mut Context<Self>) -> Self {
        let mut state = AppState::new_empty(settings, cx);
        match secrets::load() {
            Ok(Some(creds)) => state.start_sync(creds, cx),
            Ok(None) => {}
            Err(e) => state.login_error = Some(format!("{e:#}")),
        }
        state
    }

    fn new_empty(settings: Settings, cx: &mut Context<Self>) -> Self {
        let client = paths::instance_id().and_then(|id| Client::new(id).map_err(anyhow::Error::from));
        let (client, startup_error) = match client {
            Ok(c) => (Some(c), None),
            Err(e) => (None, Some(format!("Couldn't start the network client: {e:#}"))),
        };

        // Re-render when the date changes so Today/Upcoming move along.
        let clock = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(std::time::Duration::from_secs(30)).await;
                let ok = this.update(cx, |this, cx| {
                    let today = dates::local_today();
                    if today != this.today {
                        this.today = today;
                        cx.notify();
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        });

        AppState {
            snapshot: Arc::new(Snapshot::default()),
            status: SyncStatus { phase: Phase::Idle, last_success: None, last_error: startup_error },
            account: None,
            today: dates::local_today(),
            settings,
            login_busy: false,
            login_error: None,
            focus_request: None,
            notice: None,
            undo: None,
            writes_in_flight: 0,
            hwnd: None,
            demo: false,
            demo_state: None,
            client,
            credentials: None,
            sync: None,
            _event_loop: None,
            _clock: clock,
        }
    }

    /// Demo mode: sample data, no account, no network.
    pub fn new_demo(settings: Settings, cx: &mut Context<Self>) -> Self {
        let mut state = AppState::new_empty(settings, cx);
        let demo_state = crate::demo::state(state.today);
        state.snapshot = Arc::new(Snapshot::from_state(&demo_state));
        state.demo_state = Some(demo_state);
        state.account = Some("Demo data".into());
        state.demo = true;
        state.status.last_success = Some(chrono::Utc::now());
        state
    }

    pub fn is_signed_in(&self) -> bool {
        self.account.is_some()
    }

    fn start_sync(&mut self, creds: Credentials, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let replica = match paths::replica_path().and_then(|p| Replica::open(&p)) {
            Ok(mut r) => {
                if let Err(e) = r.set_account(&creds.email) {
                    tracing::error!("binding replica: {e:#}");
                }
                r
            }
            Err(e) => {
                self.status.last_error = Some(format!("Couldn't open the local database: {e:#}"));
                cx.notify();
                return;
            }
        };
        let config = SyncConfig {
            foreground_interval: self.settings.foreground_interval(),
            background_interval: self.settings.background_interval(),
            ..SyncConfig::default()
        };
        let (handle, events) = sync::spawn(&runtime::handle(cx), replica, client, creds.clone(), config);
        self.account = Some(creds.email.clone());
        self.credentials = Some(creds);
        self.sync = Some(handle);
        self._event_loop = Some(cx.spawn(async move |this, cx| {
            while let Ok(event) = events.recv().await {
                if this.update(cx, |this, cx| this.handle_event(event, cx)).is_err() {
                    break;
                }
            }
        }));
        cx.notify();
    }

    fn handle_event(&mut self, event: SyncEvent, cx: &mut Context<Self>) {
        match event {
            SyncEvent::Snapshot(s) => self.snapshot = s,
            SyncEvent::Status(s) => self.status = s,
            SyncEvent::HistoryKey(key) => {
                if let Some(creds) = &mut self.credentials {
                    creds.history_key = Some(key);
                    if let Err(e) = secrets::save(creds) {
                        tracing::error!("saving refreshed history key: {e:#}");
                    }
                }
            }
        }
        cx.notify();
    }

    pub fn login(&mut self, email: String, password: String, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else { return };
        let email = email.trim().to_owned();
        if email.is_empty() || password.is_empty() {
            self.login_error = Some("Enter your Things Cloud email and password.".into());
            cx.notify();
            return;
        }
        self.login_busy = true;
        self.login_error = None;
        cx.notify();
        let request = {
            let (email, password) = (email.clone(), password.clone());
            runtime::spawn(cx, async move { client.login(&email, &password).await })
        };
        cx.spawn(async move |this, cx| {
            let result = request.await;
            let _ = this.update(cx, |this, cx| {
                this.login_busy = false;
                match result {
                    Some(Ok(key)) => {
                        let creds = Credentials { email, password: Some(password), history_key: Some(key) };
                        if let Err(e) = secrets::save(&creds) {
                            this.login_error = Some(format!("{e:#}"));
                        }
                        this.start_sync(creds, cx);
                    }
                    Some(Err(e)) if e.is_auth() => {
                        this.login_error = Some("Things Cloud didn't accept that email and password.".into())
                    }
                    Some(Err(e)) => this.login_error = Some(e.to_string()),
                    None => this.login_error = Some("Login was interrupted.".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn sign_out(&mut self, cx: &mut Context<Self>) {
        if let Some(sync) = self.sync.take() {
            sync.send(Command::SignOut);
        }
        if self.demo {
            // Leave the real account alone.
        } else if let Err(e) = secrets::delete() {
            tracing::error!("removing credentials: {e:#}");
        }
        self._event_loop = None;
        self.credentials = None;
        self.account = None;
        self.snapshot = Arc::new(Snapshot::default());
        self.status = SyncStatus { phase: Phase::Idle, last_success: None, last_error: None };
        cx.notify();
    }

    /// Sends an edit to Things Cloud. Results arrive as a notice.
    pub fn write(&mut self, mutation: Mutation, cx: &mut Context<Self>) {
        if !self.settings.editing {
            self.notify_user("Turn on \"Allow editing\" in the ⚙ menu to change to-dos.", true, cx);
            return;
        }
        if self.demo {
            self.write_demo(mutation, cx);
            return;
        }
        let Some(sync) = &self.sync else { return };
        let (tx, rx) = async_channel::bounded::<Result<WriteDone, String>>(1);
        sync.send(Command::Write { mutation, reply: tx });
        self.writes_in_flight += 1;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = rx.recv().await.unwrap_or_else(|_| Err("The sync service stopped.".into()));
            let _ = this.update(cx, |this, cx| {
                this.writes_in_flight = this.writes_in_flight.saturating_sub(1);
                match result {
                    Ok(done) => {
                        let can_undo = done.undo.is_some();
                        this.undo = done.undo;
                        if can_undo {
                            this.notice = Some(Notice { text: done.summary, error: false, undo: true });
                            cx.notify();
                        }
                    }
                    Err(e) => this.notify_user(&e, true, cx),
                }
            });
        })
        .detach();
    }

    /// Demo edits: same planner as real writes, applied to the sample data in
    /// memory. Nothing leaves the machine.
    fn write_demo(&mut self, mutation: Mutation, cx: &mut Context<Self>) {
        let Some(state) = self.demo_state.as_mut() else { return };
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000.0;
        let summary = mutation.describe(&self.snapshot);
        match things_core::mutations::plan(&self.snapshot, &mutation, self.today, now) {
            Ok(plan) => {
                let item: serde_json::Map<String, serde_json::Value> =
                    plan.changes.iter().map(|(id, obj)| (id.clone(), obj.to_value())).collect();
                things_core::fold::fold_item(state, &serde_json::Value::Object(item));
                self.snapshot = Arc::new(Snapshot::from_state(state));
                self.undo = plan.undo;
                if self.undo.is_some() {
                    self.notice = Some(Notice { text: format!("{summary} (demo)"), error: false, undo: true });
                }
                cx.notify();
            }
            Err(e) => self.notify_user(&e, true, cx),
        }
    }

    /// Reverts the last edit (reopen after complete, Trash after add).
    pub fn undo(&mut self, cx: &mut Context<Self>) {
        match self.undo.take() {
            Some(m) => {
                self.notice = None;
                self.write(m, cx);
            }
            None => self.notify_user("Nothing to undo.", false, cx),
        }
    }

    pub fn notify_user(&mut self, text: &str, error: bool, cx: &mut Context<Self>) {
        self.notice = Some(Notice { text: text.into(), error, undo: false });
        cx.notify();
    }

    pub fn set_editing(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.editing = on;
        if self.demo {
            // Demo mode never changes the real settings file.
        } else if let Err(e) = self.settings.save() {
            tracing::warn!("saving settings: {e:#}");
        }
        self.notify_user(
            if on { "Editing on: you can complete and add to-dos." } else { "Editing off: read-only." },
            false,
            cx,
        );
    }

    pub fn sync_now(&self) {
        if let Some(sync) = &self.sync {
            sync.send(Command::SyncNow);
        }
    }

    pub fn set_cadence(&self, cadence: Cadence) {
        if let Some(sync) = &self.sync {
            sync.send(Command::SetCadence(cadence));
        }
    }

    pub fn shutdown(&self) {
        if let Some(sync) = &self.sync {
            sync.send(Command::Shutdown);
        }
    }
}

/// Global access to the app state entity.
pub struct GlobalAppState(pub Entity<AppState>);

impl gpui_kit::Global for GlobalAppState {}

/// A message for the toast at the bottom of the main window.
#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub text: String,
    pub error: bool,
    /// Offer an Undo button.
    pub undo: bool,
}

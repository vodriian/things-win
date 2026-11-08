//! Pulling history from Things Cloud into the replica.
//!
//! There is no push channel, so the app polls. A single actor owns the
//! replica and the client, which means syncs can never race each other.

use std::{sync::Arc, time::Duration};

use chrono::{DateTime, Utc};
use things_cloud::{Client, Error as CloudError, HistoryKey};
use tokio::time::Instant;

use crate::{
    audit,
    dates::local_today,
    fold::FoldReport,
    model::Snapshot,
    mutations::{self, Mutation},
    replica::Replica,
};

/// Per-run safety caps (in the spirit of the omarchy-things fork's limits).
/// Hitting one isn't an error: the next run resumes from the cursor.
pub const MAX_PAGES_PER_RUN: usize = 5_000;
pub const MAX_RUN_TIME: Duration = Duration::from_secs(600);

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error("local database error: {0:#}")]
    Store(#[from] anyhow::Error),
}

impl SyncError {
    pub fn is_auth(&self) -> bool {
        matches!(self, SyncError::Cloud(e) if e.is_auth())
    }
}

#[derive(Debug, Default)]
pub struct PullOutcome {
    pub items: usize,
    pub pages: usize,
    pub report: FoldReport,
    /// True if a cap stopped the run before the server's head.
    pub truncated: bool,
}

/// Fetches every page from the replica's cursor to the server's head.
/// `on_progress` gets the number of items fetched so far in this run.
pub async fn pull(
    client: &Client,
    key: &HistoryKey,
    replica: &mut Replica,
    mut on_progress: impl FnMut(usize),
) -> Result<PullOutcome, SyncError> {
    let started = Instant::now();
    let mut outcome = PullOutcome::default();
    loop {
        let start = replica.cursor().next_start_index;
        let page = client.fetch_page(key, start).await?;
        let count = page.items.len();
        let report = replica.apply_page(start, &page)?;
        outcome.items += count;
        outcome.pages += 1;
        outcome.report.merge(report);
        on_progress(outcome.items);
        if page.is_last() {
            break;
        }
        if outcome.pages >= MAX_PAGES_PER_RUN || started.elapsed() >= MAX_RUN_TIME {
            outcome.truncated = true;
            break;
        }
    }
    Ok(outcome)
}

#[derive(Clone)]
pub struct Credentials {
    pub email: String,
    pub password: Option<String>,
    pub history_key: Option<HistoryKey>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field("email", &self.email)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("history_key", &self.history_key)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    /// Window visible: poll often.
    Foreground,
    /// In the tray: poll rarely.
    Background,
}

#[derive(Debug, Clone)]
pub struct SyncConfig {
    pub foreground_interval: Duration,
    pub background_interval: Duration,
    pub max_backoff: Duration,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            foreground_interval: Duration::from_secs(60),
            background_interval: Duration::from_secs(300),
            max_backoff: Duration::from_secs(15 * 60),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Phase {
    Idle,
    /// `fetched` items so far; `initial` when downloading the whole history.
    Syncing { fetched: usize, initial: bool },
    /// Network or server trouble; will retry.
    Offline,
    /// Credentials rejected; waiting for new ones.
    AuthFailed,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SyncStatus {
    pub phase: Phase,
    pub last_success: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SyncEvent {
    Status(SyncStatus),
    Snapshot(Arc<Snapshot>),
    /// A fresh history key from logging in again; the app should store it.
    HistoryKey(HistoryKey),
}

#[derive(Debug)]
pub enum Command {
    SyncNow,
    SetCadence(Cadence),
    UpdateCredentials(Credentials),
    /// Deletes all local data, then stops.
    SignOut,
    /// Applies an edit: sync, plan, show locally, commit, sync again.
    Write { mutation: Mutation, reply: async_channel::Sender<Result<WriteDone, String>> },
    Shutdown,
}

#[derive(Debug, Clone)]
pub struct WriteDone {
    /// Human-readable summary, e.g. `Completed "Buy milk"`.
    pub summary: String,
    pub undo: Option<Mutation>,
    pub created: Option<crate::model::Id>,
}

#[derive(Clone)]
pub struct SyncHandle {
    tx: async_channel::Sender<Command>,
}

impl SyncHandle {
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.try_send(cmd);
    }
}

/// Starts the sync actor on `rt`. Sends the initial snapshot right away.
pub fn spawn(
    rt: &tokio::runtime::Handle,
    replica: Replica,
    client: Client,
    credentials: Credentials,
    config: SyncConfig,
) -> (SyncHandle, async_channel::Receiver<SyncEvent>) {
    let (cmd_tx, cmd_rx) = async_channel::unbounded();
    let (event_tx, event_rx) = async_channel::unbounded();
    let actor = Actor {
        replica,
        client,
        credentials,
        config,
        cadence: Cadence::Foreground,
        events: event_tx,
        status: SyncStatus { phase: Phase::Idle, last_success: None, last_error: None },
        backoff: None,
    };
    rt.spawn(actor.run(cmd_rx));
    (SyncHandle { tx: cmd_tx }, event_rx)
}

struct Actor {
    replica: Replica,
    client: Client,
    credentials: Credentials,
    config: SyncConfig,
    cadence: Cadence,
    events: async_channel::Sender<SyncEvent>,
    status: SyncStatus,
    backoff: Option<Duration>,
}

impl Actor {
    async fn run(mut self, commands: async_channel::Receiver<Command>) {
        self.emit_snapshot();
        let mut next_sync = Instant::now();
        loop {
            let wait = tokio::time::sleep_until(next_sync);
            tokio::select! {
                cmd = commands.recv() => match cmd {
                    Ok(Command::SyncNow) => next_sync = Instant::now(),
                    Ok(Command::SetCadence(c)) => {
                        let was = self.cadence;
                        self.cadence = c;
                        if was == Cadence::Background && c == Cadence::Foreground {
                            next_sync = Instant::now();
                        }
                    }
                    Ok(Command::UpdateCredentials(creds)) => {
                        if let Err(e) = self.replica.set_account(&creds.email) {
                            tracing::error!("binding replica to account: {e:#}");
                        }
                        self.credentials = creds;
                        self.emit_snapshot();
                        self.backoff = None;
                        next_sync = Instant::now();
                    }
                    Ok(Command::SignOut) => {
                        if let Err(e) = self.replica.reset() {
                            tracing::error!("clearing local data: {e:#}");
                        }
                        self.emit_snapshot();
                        break;
                    }
                    Ok(Command::Write { mutation, reply }) => {
                        let result = self.write(mutation).await;
                        let _ = reply.try_send(result);
                        next_sync = Instant::now() + self.interval();
                    }
                    Ok(Command::Shutdown) | Err(_) => break,
                },
                _ = wait => {
                    if self.status.phase == Phase::AuthFailed {
                        next_sync = Instant::now() + Duration::from_secs(24 * 3600);
                        continue;
                    }
                    let delay = self.sync_once().await;
                    next_sync = Instant::now() + delay;
                }
            }
        }
    }

    /// One edit, end to end. Syncing first means the plan is made against the
    /// latest state and the commit's ancestor index is current.
    async fn write(&mut self, mutation: Mutation) -> Result<WriteDone, String> {
        self.sync_once().await;
        if matches!(self.status.phase, Phase::Offline | Phase::AuthFailed) {
            return Err(self.status.last_error.clone().unwrap_or_else(|| "Things Cloud is unreachable.".into()));
        }
        let key = self.credentials.history_key.clone().ok_or("Not signed in.")?;

        let snap = Snapshot::from_state(self.replica.state());
        let now = Utc::now().timestamp_millis() as f64 / 1000.0;
        let plan = mutations::plan(&snap, &mutation, local_today(), now)?;
        let summary = mutation.describe(&snap);
        if plan.changes.is_empty() {
            return Ok(WriteDone { summary, undo: None, created: None });
        }

        // Show it right away; the server's copy replaces it after the commit.
        let item: serde_json::Map<String, serde_json::Value> =
            plan.changes.iter().map(|(id, obj)| (id.clone(), obj.to_value())).collect();
        self.replica.apply_local(&serde_json::Value::Object(item));
        self.emit_snapshot();

        let ancestor = self.replica.cursor().head_index.unwrap_or(0);
        match self.client.commit(&key, ancestor, &plan.changes).await {
            Ok(head) => {
                audit::record(&summary, ancestor, &plan.changes, Ok(head));
                tracing::info!(ancestor, head, "{summary}");
                self.sync_once().await;
                Ok(WriteDone { summary, undo: plan.undo, created: plan.created })
            }
            Err(e) => {
                let message = e.to_string();
                audit::record(&summary, ancestor, &plan.changes, Err(&message));
                tracing::warn!("write failed: {message}");
                if let Err(e) = self.replica.discard_local() {
                    tracing::error!("rolling back local change: {e:#}");
                }
                self.emit_snapshot();
                Err(format!("Couldn't save to Things Cloud: {message}"))
            }
        }
    }

    fn interval(&self) -> Duration {
        match self.cadence {
            Cadence::Foreground => self.config.foreground_interval,
            Cadence::Background => self.config.background_interval,
        }
    }

    /// Runs one sync; returns how long to wait before the next one.
    async fn sync_once(&mut self) -> Duration {
        let initial = self.replica.cursor().next_start_index == 0;
        self.set_phase(Phase::Syncing { fetched: 0, initial });
        match self.sync_with_relogin(initial).await {
            Ok(outcome) => {
                self.backoff = None;
                self.status.last_success = Some(Utc::now());
                self.status.last_error = None;
                if outcome.items > 0 {
                    tracing::info!(
                        items = outcome.items,
                        pages = outcome.pages,
                        item_errors = outcome.report.item_errors.len(),
                        note_errors = outcome.report.note_errors,
                        "synced"
                    );
                    self.emit_snapshot();
                }
                self.set_phase(Phase::Idle);
                if outcome.truncated { Duration::from_secs(1) } else { self.interval() }
            }
            Err(err) => {
                tracing::warn!("sync failed: {err}");
                self.status.last_error = Some(err.to_string());
                if err.is_auth() {
                    self.set_phase(Phase::AuthFailed);
                    return Duration::from_secs(24 * 3600);
                }
                // Something may have been applied before the failure.
                self.emit_snapshot();
                self.set_phase(Phase::Offline);
                let next = self
                    .backoff
                    .map(|b| (b * 2).min(self.config.max_backoff))
                    .unwrap_or(Duration::from_secs(30));
                self.backoff = Some(next);
                next
            }
        }
    }

    async fn sync_with_relogin(&mut self, initial: bool) -> Result<PullOutcome, SyncError> {
        let key = match self.credentials.history_key.clone() {
            Some(key) => key,
            None => self.login().await?,
        };
        match self.pull(&key, initial).await {
            Err(e) if e.is_auth() && self.credentials.password.is_some() => {
                let key = self.login().await?;
                self.pull(&key, initial).await
            }
            other => other,
        }
    }

    async fn login(&mut self) -> Result<HistoryKey, SyncError> {
        let password = self
            .credentials
            .password
            .clone()
            .ok_or(SyncError::Cloud(CloudError::Auth { status: 0 }))?;
        let key = self.client.login(&self.credentials.email, &password).await?;
        self.credentials.history_key = Some(key.clone());
        let _ = self.events.try_send(SyncEvent::HistoryKey(key.clone()));
        Ok(key)
    }

    async fn pull(&mut self, key: &HistoryKey, initial: bool) -> Result<PullOutcome, SyncError> {
        let events = self.events.clone();
        let mut status = self.status.clone();
        let mut last_emit = Instant::now();
        pull(&self.client, key, &mut self.replica, |fetched| {
            if last_emit.elapsed() >= Duration::from_millis(250) {
                last_emit = Instant::now();
                status.phase = Phase::Syncing { fetched, initial };
                let _ = events.try_send(SyncEvent::Status(status.clone()));
            }
        })
        .await
    }

    fn set_phase(&mut self, phase: Phase) {
        self.status.phase = phase;
        let _ = self.events.try_send(SyncEvent::Status(self.status.clone()));
    }

    fn emit_snapshot(&self) {
        let snapshot = Arc::new(Snapshot::from_state(self.replica.state()));
        let _ = self.events.try_send(SyncEvent::Snapshot(snapshot));
    }
}

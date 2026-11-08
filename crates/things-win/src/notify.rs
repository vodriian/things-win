//! Reminder toasts.
//!
//! Every 30 seconds, finds reminders that came due since the last check and
//! posts a Windows notification for each. Reminders missed while the app
//! wasn't running are not replayed. Fired reminders are remembered on disk
//! so a restart never shows one twice.

use std::{collections::HashMap, path::PathBuf, time::Duration};

use chrono::{Local, Utc};
use gpui_kit::{App, Entity, SystemNotification};
use things_core::{paths, reminders};

use crate::app_state::AppState;

const TAG_PREFIX: &str = "reminder:";

fn fired_path() -> Option<PathBuf> {
    paths::data_dir().ok().map(|d| d.join("fired-reminders.json"))
}

fn load_fired() -> HashMap<String, i64> {
    fired_path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_fired(fired: &HashMap<String, i64>) {
    if let Some(path) = fired_path() {
        let _ = std::fs::write(path, serde_json::to_string(fired).unwrap_or_default());
    }
}

/// The task ID a notification tag refers to.
pub fn task_for_tag(tag: &str) -> Option<String> {
    tag.strip_prefix(TAG_PREFIX).and_then(|rest| rest.split('@').next()).map(str::to_owned)
}

pub fn start(state: Entity<AppState>, cx: &mut App) {
    cx.spawn(async move |cx| {
        let mut fired = load_fired();
        let mut last = Local::now();
        loop {
            cx.background_executor().timer(Duration::from_secs(30)).await;
            let now = Local::now();
            let due = state.read_with(cx, |s, _| {
                if s.settings.reminders && s.is_signed_in() {
                    reminders::due_between(&s.snapshot, last, now)
                } else {
                    Vec::new()
                }
            });
            last = now;
            let mut changed = false;
            for reminder in due {
                let key = reminder.key();
                if fired.contains_key(&key) {
                    continue;
                }
                fired.insert(key.clone(), Utc::now().timestamp());
                changed = true;
                let notification = SystemNotification {
                    tag: format!("{TAG_PREFIX}{key}").into(),
                    title: if reminder.title.is_empty() { "Reminder".into() } else { reminder.title.clone().into() },
                    body: format!("Reminder at {}", reminder.at.format("%H:%M")).into(),
                    actions: Vec::new(),
                };
                cx.update(|cx| cx.show_system_notification(notification));
            }
            if changed {
                let cutoff = Utc::now().timestamp() - 3 * 86_400;
                fired.retain(|_, t| *t > cutoff);
                save_fired(&fired);
            }
        }
    })
    .detach();
}

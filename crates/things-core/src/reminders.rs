//! Reminder times for local notifications.
//!
//! A task's reminder fires at its scheduled day (`sr`) plus `ato` seconds,
//! in local time. That reading of `ato` comes from things3-cloud's field
//! notes and still needs confirming against a real reminder.

use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};

use crate::model::{Id, Snapshot, Task, TaskKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub task: Id,
    pub title: String,
    pub at: DateTime<Local>,
}

impl Reminder {
    /// Stable key for de-duplicating notifications.
    pub fn key(&self) -> String {
        format!("{}@{}", self.task, self.at.timestamp())
    }
}

pub fn reminder_time(task: &Task) -> Option<DateTime<Local>> {
    let day: NaiveDate = task.scheduled?;
    let offset = task.reminder_offset?;
    if !(0..=2 * 86_400).contains(&offset) {
        return None;
    }
    let midnight = day.and_hms_opt(0, 0, 0)?;
    let local_midnight = Local.from_local_datetime(&midnight).earliest()?;
    Some(local_midnight + Duration::seconds(offset))
}

/// Reminders for open tasks firing in `(from, to]`, earliest first.
pub fn due_between(snap: &Snapshot, from: DateTime<Local>, to: DateTime<Local>) -> Vec<Reminder> {
    let mut out: Vec<Reminder> = snap
        .tasks
        .values()
        .filter(|t| t.is_open() && !t.trashed && t.kind != TaskKind::Heading && !t.is_template())
        .filter(|t| snap.container_is_active(t))
        .filter_map(|t| {
            let at = reminder_time(t)?;
            (at > from && at <= to).then(|| Reminder { task: t.id.clone(), title: t.title.clone(), at })
        })
        .collect();
    out.sort_by_key(|r| r.at);
    out
}

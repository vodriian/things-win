//! Local record of every write sent to Things Cloud.
//!
//! One JSON line per commit in `%LOCALAPPDATA%\ThingsWin\writes.log`, with
//! the exact changes, the ancestor index and the outcome. If an edit ever
//! goes wrong, this says precisely what was sent.

use std::io::Write;

use serde_json::{Value, json};
use things_cloud::WireObject;

use crate::paths;

pub fn record(action: &str, ancestor: i64, changes: &[(String, WireObject)], outcome: Result<i64, &str>) {
    let changes: serde_json::Map<String, Value> =
        changes.iter().map(|(id, obj)| (id.clone(), obj.to_value())).collect();
    let line = json!({
        "at": chrono::Utc::now().to_rfc3339(),
        "action": action,
        "ancestor_index": ancestor,
        "changes": changes,
        "result": match outcome {
            Ok(head) => json!({"ok": true, "head_index": head}),
            Err(e) => json!({"ok": false, "error": e}),
        },
    });
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(dir) = paths::data_dir() else { return };
    let _ = std::fs::create_dir_all(&dir);
    let _guard = LOCK.lock();
    let file = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("writes.log"));
    // One write call per entry, so entries can't interleave.
    let result = file.and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
    if let Err(e) = result {
        tracing::warn!("couldn't write audit log: {e}");
    }
}

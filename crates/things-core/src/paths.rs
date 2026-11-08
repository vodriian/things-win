//! Where local files live.
//!
//! - `%LOCALAPPDATA%\ThingsWin\` — replica database, logs, instance ID.
//! - `%APPDATA%\ThingsWin\` — settings.

use std::path::PathBuf;

use anyhow::{Context, Result};

pub const APP_DIR: &str = "ThingsWin";

pub fn data_dir() -> Result<PathBuf> {
    // Tests point this elsewhere so they never touch real app data.
    if let Some(dir) = std::env::var_os("THINGS_WIN_DATA_DIR") {
        return Ok(PathBuf::from(dir));
    }
    let base = dirs::data_local_dir().context("no local app data folder")?;
    Ok(base.join(APP_DIR))
}

pub fn config_dir() -> Result<PathBuf> {
    let base = dirs::config_dir().context("no roaming app data folder")?;
    Ok(base.join(APP_DIR))
}

pub fn replica_path() -> Result<PathBuf> {
    Ok(data_dir()?.join("replica.db"))
}

pub fn logs_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("logs"))
}

/// A random ID for this installation, sent as `App-Instance-Id`.
/// Created on first use and kept in the data folder.
pub fn instance_id() -> Result<String> {
    let dir = data_dir()?;
    let path = dir.join("instance-id");
    if let Ok(existing) = std::fs::read_to_string(&path) {
        let existing = existing.trim();
        if !existing.is_empty() {
            return Ok(existing.to_owned());
        }
    }
    std::fs::create_dir_all(&dir)?;
    let id = format!("things-win-{}", uuid::Uuid::new_v4().simple());
    std::fs::write(&path, &id)?;
    Ok(id)
}

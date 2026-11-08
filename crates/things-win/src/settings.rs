//! User settings in `%APPDATA%\ThingsWin\settings.json`.

use std::path::PathBuf;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use things_core::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Seconds between syncs while the window is visible.
    pub poll_foreground_secs: u64,
    /// Seconds between syncs while hidden in the tray.
    pub poll_background_secs: u64,
    pub reminders: bool,
    /// Completing and adding to-dos. Off until turned on in the gear menu.
    pub editing: bool,
    pub start_with_windows: bool,
    /// Closing the window keeps the app in the tray instead of quitting.
    pub close_to_tray: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            poll_foreground_secs: 60,
            poll_background_secs: 300,
            reminders: true,
            editing: false,
            start_with_windows: false,
            close_to_tray: true,
        }
    }
}

fn path() -> Result<PathBuf> {
    Ok(paths::config_dir()?.join("settings.json"))
}

impl Settings {
    pub fn load() -> Settings {
        let Ok(path) = path() else { return Settings::default() };
        match std::fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                tracing::warn!("ignoring unreadable settings at {}: {e}", path.display());
                Settings::default()
            }),
            Err(_) => Settings::default(),
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = path()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Clamped so a typo can't hammer Things Cloud.
    pub fn foreground_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.poll_foreground_secs.max(60))
    }

    pub fn background_interval(&self) -> std::time::Duration {
        std::time::Duration::from_secs(self.poll_background_secs.max(120))
    }
}

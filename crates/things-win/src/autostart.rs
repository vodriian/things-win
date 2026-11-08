//! "Start with Windows" via the per-user Run registry key.

use anyhow::{Context, Result};
use auto_launch::{AutoLaunch, AutoLaunchBuilder};

fn launcher() -> Result<AutoLaunch> {
    let exe = std::env::current_exe().context("finding the app's path")?;
    AutoLaunchBuilder::new()
        .set_app_name("ThingsWin")
        .set_app_path(&exe.to_string_lossy())
        .set_args(&["--minimized"])
        .build()
        .context("setting up autostart")
}

pub fn set_enabled(enabled: bool) -> Result<()> {
    let launcher = launcher()?;
    let current = launcher.is_enabled().unwrap_or(false);
    match (enabled, current) {
        (true, _) => launcher.enable().context("enabling autostart")?,
        (false, true) => launcher.disable().context("disabling autostart")?,
        (false, false) => {}
    }
    Ok(())
}

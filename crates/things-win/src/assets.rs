//! Asset source: our own icons (drawn for this app) on top of the bundled
//! Lucide set from gpui-kit.

use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString, assets::AllAssets};

/// The Deadlines list icon.
pub const DEADLINE_FLAG: &str = "things-win/deadline-flag.svg";

const OWN: &[(&str, &[u8])] = &[(DEADLINE_FLAG, include_bytes!("../assets/icons/deadline-flag.svg"))];

pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, bytes)) = OWN.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        AllAssets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out = AllAssets.list(path)?;
        out.extend(OWN.iter().filter(|(p, _)| p.starts_with(path)).map(|(p, _)| SharedString::from(*p)));
        Ok(out)
    }
}

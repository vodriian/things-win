//! Account secrets in Windows Credential Manager.
//!
//! One generic credential (`ThingsWin` / `account`) holds a small JSON blob
//! with the email, the password (so the history key can be re-derived if
//! it changes) and the history key itself. Nothing secret goes to disk.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use things_cloud::HistoryKey;

use crate::sync::Credentials;

const SERVICE: &str = "ThingsWin";
const USER: &str = "account";

#[derive(Serialize, Deserialize)]
struct Stored {
    email: String,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    history_key: Option<String>,
}

fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(SERVICE, USER).context("opening Windows Credential Manager")
}

pub fn load() -> Result<Option<Credentials>> {
    let raw = match entry()?.get_password() {
        Ok(raw) => raw,
        Err(keyring::Error::NoEntry) => return Ok(None),
        Err(e) => return Err(e).context("reading saved Things credentials"),
    };
    let stored: Stored = serde_json::from_str(&raw).context("saved credentials are corrupt")?;
    Ok(Some(Credentials {
        email: stored.email,
        password: stored.password,
        history_key: stored.history_key.map(HistoryKey::new),
    }))
}

pub fn save(creds: &Credentials) -> Result<()> {
    let stored = Stored {
        email: creds.email.clone(),
        password: creds.password.clone(),
        history_key: creds.history_key.as_ref().map(|k| k.expose().to_owned()),
    };
    entry()?
        .set_password(&serde_json::to_string(&stored)?)
        .context("saving Things credentials")
}

pub fn delete() -> Result<()> {
    match entry()?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(e) => Err(e).context("deleting Things credentials"),
    }
}

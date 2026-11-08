//! Things Cloud protocol support.
//!
//! The Things Cloud API is undocumented. Everything here follows the
//! reverse-engineered protocol in evanpurkhiser/things3-cloud (MIT, see
//! THIRD_PARTY_LICENSES.md), with fixes for legacy IDs and note deltas.
//!
//! History items have the shape `{ "<id>": { "t": op, "e": entity, "p": props } }`.
//! Replaying them in order yields the current state of the account.

pub mod client;
pub mod error;
pub mod ids;
pub mod identity;
pub mod notes;
pub mod wire;

pub use client::{Client, HistoryKey, Page};
pub use error::Error;
pub use wire::{EntityKind, Op, WireItem, WireObject};

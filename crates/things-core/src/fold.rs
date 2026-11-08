//! Replaying history items into object state.
//!
//! State is kept as raw JSON properties per object rather than typed structs,
//! so fields this client doesn't understand yet are never lost. The typed
//! model is built from it separately (see `model.rs`).
//!
//! Rules (from things3-cloud `src/store/state.rs`, MIT):
//! - create (`t=0`) replaces the object's properties;
//! - update (`t=1`) merges the patch; an update for an unknown object inserts it;
//! - delete (`t=2`) removes the object.
//!
//! Notes (`nt`) are special: a delta only makes sense relative to the current
//! text, so notes are stored resolved as full text. A delta that doesn't
//! apply cleanly (bad range or checksum) leaves the previous text in place.

use std::collections::HashMap;

use serde_json::{Map, Value};
use things_cloud::{
    Op,
    ids::canonical_id,
    notes,
    wire::{self, ItemError},
};

#[derive(Debug, Clone, PartialEq)]
pub struct StoredObject {
    /// Entity name as last sent (`Task7`, `Area3`, ...).
    pub entity: String,
    pub props: Map<String, Value>,
}

/// Folded state, keyed by canonical object ID.
pub type State = HashMap<String, StoredObject>;

/// What a fold step changed.
#[derive(Debug, Default)]
pub struct FoldReport {
    /// Canonical IDs whose object was created or changed.
    pub upserted: Vec<String>,
    /// Canonical IDs whose object was removed.
    pub deleted: Vec<String>,
    pub item_errors: Vec<ItemError>,
    pub note_errors: usize,
}

impl FoldReport {
    pub fn merge(&mut self, other: FoldReport) {
        self.upserted.extend(other.upserted);
        self.deleted.extend(other.deleted);
        self.item_errors.extend(other.item_errors);
        self.note_errors += other.note_errors;
    }
}

/// Applies one raw history item to `state`.
pub fn fold_item(state: &mut State, item: &Value) -> FoldReport {
    let (objects, item_errors) = wire::parse_item(item);
    let mut report = FoldReport { item_errors, ..Default::default() };
    for (raw_id, obj) in objects {
        let id = canonical_id(&raw_id).into_owned();
        match obj.op {
            Op::Create => {
                let mut props = Map::new();
                merge_props(&mut props, obj.props, &mut report);
                state.insert(
                    id.clone(),
                    StoredObject { entity: obj.entity.unwrap_or_default(), props },
                );
                report.upserted.push(id);
            }
            Op::Update => {
                let existing = state.entry(id.clone()).or_insert_with(|| StoredObject {
                    entity: String::new(),
                    props: Map::new(),
                });
                if let Some(entity) = obj.entity {
                    existing.entity = entity;
                }
                merge_props(&mut existing.props, obj.props, &mut report);
                report.upserted.push(id);
            }
            Op::Delete => {
                if state.remove(&id).is_some() {
                    report.deleted.push(id);
                }
            }
            Op::Unknown(_) => {}
        }
    }
    report
}

fn merge_props(target: &mut Map<String, Value>, patch: Map<String, Value>, report: &mut FoldReport) {
    for (key, value) in patch {
        if key == "nt" {
            let current = target.get("nt").and_then(notes::plain_text);
            match notes::apply(current.as_deref(), &value) {
                Ok(Some(text)) => {
                    target.insert(key, notes::full_text_value(&text));
                }
                Ok(None) => {
                    target.remove(&key);
                }
                Err(_) => report.note_errors += 1,
            }
            continue;
        }
        target.insert(key, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ID: &str = "A7h5eCi24RvAWKC3Hv3muf";

    fn fold_all(items: &[Value]) -> (State, FoldReport) {
        let mut state = State::new();
        let mut report = FoldReport::default();
        for item in items {
            report.merge(fold_item(&mut state, item));
        }
        (state, report)
    }

    #[test]
    fn create_update_delete() {
        let (state, _) = fold_all(&[
            json!({ID: {"t":0,"e":"Task6","p":{"tt":"Buy milk","ss":0,"st":1}}}),
            json!({ID: {"t":1,"e":"Task7","p":{"ss":3,"sp":10.0}}}),
        ]);
        let obj = &state[ID];
        assert_eq!(obj.entity, "Task7");
        assert_eq!(obj.props["tt"], "Buy milk");
        assert_eq!(obj.props["ss"], 3);

        let (state, report) = fold_all(&[
            json!({ID: {"t":0,"e":"Task6","p":{"tt":"x"}}}),
            json!({ID: {"t":2,"e":"Task6","p":{}}}),
        ]);
        assert!(state.is_empty());
        assert_eq!(report.deleted, vec![ID.to_string()]);
    }

    #[test]
    fn create_replaces_previous_properties() {
        let (state, _) = fold_all(&[
            json!({ID: {"t":0,"e":"Task6","p":{"tt":"old","tg":["x"]}}}),
            json!({ID: {"t":0,"e":"Task6","p":{"tt":"new"}}}),
        ]);
        assert_eq!(state[ID].props.get("tg"), None);
        assert_eq!(state[ID].props["tt"], "new");
    }

    #[test]
    fn update_without_create_inserts() {
        let (state, _) = fold_all(&[json!({ID: {"t":1,"e":"Task7","p":{"tt":"orphan"}}})]);
        assert_eq!(state[ID].props["tt"], "orphan");
    }

    #[test]
    fn explicit_null_clears_a_field_value() {
        let (state, _) = fold_all(&[
            json!({ID: {"t":0,"e":"Task6","p":{"sr":1000}}}),
            json!({ID: {"t":1,"p":{"sr":null}}}),
        ]);
        assert_eq!(state[ID].props["sr"], Value::Null);
        assert_eq!(state[ID].entity, "Task6", "updates without `e` keep the entity");
    }

    #[test]
    fn legacy_ids_fold_onto_their_compact_form() {
        // things3-cloud issue #6: a lowercase legacy key, later updated by its hash.
        let (state, _) = fold_all(&[
            json!({"1d24677e-a7ae-495a-98bd-a1d7c1d35553": {"t":0,"e":"Task6","p":{"tt":"t","tr":false}}}),
            json!({"Kaz7HNZURkT6J4Ws58kUjM": {"t":1,"e":"Task6","p":{"tr":true}}}),
        ]);
        assert_eq!(state.len(), 1);
        assert_eq!(state["Kaz7HNZURkT6J4Ws58kUjM"].props["tr"], true);
    }

    #[test]
    fn note_deltas_apply_and_bad_deltas_keep_text() {
        let ch = crc32fast::hash("café! todo".as_bytes());
        let (state, report) = fold_all(&[
            json!({ID: {"t":0,"e":"Task6","p":{"nt":{"_t":"tx","t":1,"ch":0,"v":"café todo"}}}}),
            json!({ID: {"t":1,"e":"Task7","p":{"nt":{"_t":"tx","t":2,"ps":[{"p":5,"l":0,"r":"!","ch":ch}]}}}}),
            json!({ID: {"t":1,"e":"Task7","p":{"nt":{"_t":"tx","t":2,"ps":[{"p":0,"l":1,"r":"X","ch":1}]}}}}),
        ]);
        assert_eq!(notes::plain_text(&state[ID].props["nt"]).as_deref(), Some("café! todo"));
        assert_eq!(report.note_errors, 1);
    }

    #[test]
    fn bad_objects_do_not_stop_the_rest() {
        let (state, report) = fold_all(&[json!({ID: {"t":0,"e":"Task6","p":{"tt":"ok"}}, "broken": 5})]);
        assert_eq!(state.len(), 1);
        assert_eq!(report.item_errors.len(), 1);
    }
}

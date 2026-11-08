//! History item wire format.
//!
//! Parsing is deliberately lenient: an item that can't be understood is
//! reported per object instead of aborting the whole sync (one bad line
//! breaking everything is a known things3-cloud failure, issues #4 and #10).

use serde_json::{Map, Value};

/// Operation field `t`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    /// Full snapshot: replaces the object's properties.
    Create,
    /// Sparse patch: merges into the object's properties.
    Update,
    /// Removes the object.
    Delete,
    Unknown(i64),
}

impl Op {
    pub fn from_wire(t: i64) -> Self {
        match t {
            0 => Op::Create,
            1 => Op::Update,
            2 => Op::Delete,
            other => Op::Unknown(other),
        }
    }

    pub fn to_wire(self) -> i64 {
        match self {
            Op::Create => 0,
            Op::Update => 1,
            Op::Delete => 2,
            Op::Unknown(t) => t,
        }
    }
}

/// Entity family named by field `e` (`Task6`, `Task7`, `Area3`, ...).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntityKind {
    Task,
    ChecklistItem,
    Tag,
    Area,
    Settings,
    Tombstone,
    Command,
    Other,
}

impl EntityKind {
    pub fn of(name: &str) -> Self {
        let family = name.trim_end_matches(|c: char| c.is_ascii_digit());
        match family {
            "Task" => EntityKind::Task,
            "ChecklistItem" => EntityKind::ChecklistItem,
            "Tag" => EntityKind::Tag,
            "Area" => EntityKind::Area,
            "Settings" => EntityKind::Settings,
            "Tombstone" => EntityKind::Tombstone,
            "Command" => EntityKind::Command,
            _ => EntityKind::Other,
        }
    }
}

/// One object entry inside a history item.
#[derive(Debug, Clone, PartialEq)]
pub struct WireObject {
    pub op: Op,
    /// Entity name as sent, e.g. `Task7`. Updates may omit it.
    pub entity: Option<String>,
    pub props: Map<String, Value>,
}

impl WireObject {
    pub fn kind(&self) -> Option<EntityKind> {
        self.entity.as_deref().map(EntityKind::of)
    }

    pub fn to_value(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("t".into(), Value::from(self.op.to_wire()));
        obj.insert(
            "e".into(),
            self.entity.clone().map(Value::String).unwrap_or(Value::Null),
        );
        obj.insert("p".into(), Value::Object(self.props.clone()));
        Value::Object(obj)
    }
}

/// A history item: object ID (as sent, not canonicalized) to object.
pub type WireItem = Vec<(String, WireObject)>;

#[derive(Debug, Clone, PartialEq)]
pub struct ItemError {
    pub id: Option<String>,
    pub reason: String,
}

/// Parses one history item. Objects that can't be parsed are returned as
/// errors alongside the ones that could.
pub fn parse_item(value: &Value) -> (WireItem, Vec<ItemError>) {
    let mut objects = Vec::new();
    let mut errors = Vec::new();
    let Some(map) = value.as_object() else {
        errors.push(ItemError { id: None, reason: "history item is not an object".into() });
        return (objects, errors);
    };
    for (id, raw) in map {
        match parse_object(raw) {
            Ok(obj) => objects.push((id.clone(), obj)),
            Err(reason) => errors.push(ItemError { id: Some(id.clone()), reason }),
        }
    }
    (objects, errors)
}

fn parse_object(raw: &Value) -> Result<WireObject, String> {
    let map = raw.as_object().ok_or("object entry is not an object")?;
    let t = map
        .get("t")
        .and_then(Value::as_i64)
        .ok_or("missing or non-integer `t`")?;
    let entity = match map.get("e") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(other) => return Err(format!("unexpected `e` value {other}")),
    };
    let props = match map.get("p") {
        None | Some(Value::Null) => Map::new(),
        Some(Value::Object(p)) => p.clone(),
        Some(other) => return Err(format!("unexpected `p` value {other}")),
    };
    Ok(WireObject { op: Op::from_wire(t), entity, props })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_objects_and_reports_bad_ones() {
        let item = json!({
            "A7h5eCi24RvAWKC3Hv3muf": {"t": 0, "e": "Task7", "p": {"tt": "Hi"}},
            "bad": {"e": "Task7"}
        });
        let (objects, errors) = parse_item(&item);
        assert_eq!(objects.len(), 1);
        assert_eq!(objects[0].1.op, Op::Create);
        assert_eq!(objects[0].1.kind(), Some(EntityKind::Task));
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].id.as_deref(), Some("bad"));
    }

    #[test]
    fn entity_families() {
        assert_eq!(EntityKind::of("Task6"), EntityKind::Task);
        assert_eq!(EntityKind::of("Task8"), EntityKind::Task);
        assert_eq!(EntityKind::of("ChecklistItem"), EntityKind::ChecklistItem);
        assert_eq!(EntityKind::of("ChecklistItem3"), EntityKind::ChecklistItem);
        assert_eq!(EntityKind::of("Tombstone2"), EntityKind::Tombstone);
        assert_eq!(EntityKind::of("Settings5"), EntityKind::Settings);
        assert_eq!(EntityKind::of("Widget"), EntityKind::Other);
    }

    #[test]
    fn missing_props_and_entity_are_fine() {
        let (objects, errors) = parse_item(&json!({"x": {"t": 2}}));
        assert!(errors.is_empty());
        assert_eq!(objects[0].1.op, Op::Delete);
        assert!(objects[0].1.entity.is_none());
    }
}

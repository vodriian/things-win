//! Task notes (`nt`).
//!
//! Three wire forms exist:
//! - a plain string (legacy);
//! - full text: `{"_t":"tx","t":1,"ch":crc32,"v":"text"}`;
//! - a delta: `{"_t":"tx","t":2,"ps":[{"p":offset,"l":len,"r":"text","ch":crc32}]}`
//!   where offsets are UTF-8 byte offsets into the current text and `ch` is
//!   the CRC32 of the text after applying that patch.
//!
//! Ported from things3-cloud `src/wire/notes.rs` (MIT).

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotesError {
    UnknownFormat,
    InvalidRange { position: usize, length: usize, text_length: usize },
    InvalidUtf8,
    ChecksumMismatch { expected: u32, actual: u32 },
}

/// True if this `nt` value only makes sense relative to the previous notes.
pub fn is_delta(value: &Value) -> bool {
    value.get("t").and_then(Value::as_i64) == Some(2)
}

/// Applies a wire `nt` value to the current notes text.
/// `Ok(None)` means the notes are empty.
pub fn apply(current: Option<&str>, value: &Value) -> Result<Option<String>, NotesError> {
    match value {
        Value::Null => Ok(None),
        Value::String(s) => Ok(non_empty(s.clone())),
        Value::Object(map) => match map.get("t").and_then(Value::as_i64) {
            Some(1) => Ok(map
                .get("v")
                .and_then(Value::as_str)
                .map(str::to_owned)
                .and_then(non_empty)),
            Some(2) => {
                let patches = map
                    .get("ps")
                    .and_then(Value::as_array)
                    .ok_or(NotesError::UnknownFormat)?;
                apply_patches(current.unwrap_or_default(), patches)
            }
            _ => Err(NotesError::UnknownFormat),
        },
        _ => Err(NotesError::UnknownFormat),
    }
}

/// Plain text of a full (non-delta) `nt` value.
pub fn plain_text(value: &Value) -> Option<String> {
    apply(None, value).ok().flatten()
}

/// Wire form for writing full notes text.
pub fn full_text_value(text: &str) -> Value {
    serde_json::json!({ "_t": "tx", "t": 1, "ch": crc32fast::hash(text.as_bytes()), "v": text })
}

fn apply_patches(current: &str, patches: &[Value]) -> Result<Option<String>, NotesError> {
    let mut text = current.as_bytes().to_vec();
    for patch in patches {
        let position = patch.get("p").and_then(Value::as_u64).ok_or(NotesError::UnknownFormat)? as usize;
        let length = patch.get("l").and_then(Value::as_u64).unwrap_or(0) as usize;
        let replacement = patch.get("r").and_then(Value::as_str).unwrap_or_default();
        let end = position
            .checked_add(length)
            .filter(|&end| end <= text.len())
            .ok_or(NotesError::InvalidRange { position, length, text_length: text.len() })?;
        text.splice(position..end, replacement.bytes());
        if std::str::from_utf8(&text).is_err() {
            return Err(NotesError::InvalidUtf8);
        }
        if let Some(expected) = patch.get("ch").and_then(Value::as_u64) {
            let actual = crc32fast::hash(&text);
            if actual as u64 != expected {
                return Err(NotesError::ChecksumMismatch { expected: expected as u32, actual });
            }
        }
    }
    let text = String::from_utf8(text).map_err(|_| NotesError::InvalidUtf8)?;
    Ok(non_empty(text))
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() { None } else { Some(value) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn delta(p: usize, l: usize, r: &str, result: &str) -> Value {
        json!({"_t":"tx","t":2,"ps":[{"p":p,"l":l,"r":r,"ch":crc32fast::hash(result.as_bytes())}]})
    }

    #[test]
    fn full_and_plain_forms() {
        assert_eq!(plain_text(&json!("hello")), Some("hello".into()));
        assert_eq!(plain_text(&json!({"_t":"tx","t":1,"ch":0,"v":"hi"})), Some("hi".into()));
        assert_eq!(plain_text(&json!({"_t":"tx","t":1,"ch":0,"v":""})), None);
        assert_eq!(plain_text(&Value::Null), None);
    }

    #[test]
    fn delta_offsets_are_utf8_bytes() {
        let v = delta(5, 0, "!", "café! todo");
        assert_eq!(apply(Some("café todo"), &v), Ok(Some("café! todo".into())));
    }

    #[test]
    fn delta_with_bad_checksum_is_rejected() {
        let v = json!({"_t":"tx","t":2,"ps":[{"p":0,"l":4,"r":"done","ch":1}]});
        assert!(matches!(apply(Some("todo"), &v), Err(NotesError::ChecksumMismatch { .. })));
    }

    #[test]
    fn delta_splitting_a_character_is_rejected() {
        let v = delta(4, 1, "x", "unused");
        assert_eq!(apply(Some("café"), &v), Err(NotesError::InvalidUtf8));
    }

    #[test]
    fn delta_out_of_range_is_rejected() {
        let v = delta(10, 1, "x", "unused");
        assert!(matches!(apply(Some("short"), &v), Err(NotesError::InvalidRange { .. })));
    }

    #[test]
    fn full_text_round_trips() {
        assert_eq!(plain_text(&full_text_value("a note")), Some("a note".into()));
    }
}

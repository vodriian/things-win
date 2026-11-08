//! Date encodings used by Things Cloud.
//!
//! Day fields (`sr` scheduled, `tir` today reference, `dd` deadline) are Unix
//! seconds at 00:00 UTC of the calendar day: the date is "floating" and means
//! the same calendar day in every time zone. Timestamps (`cd`, `md`, `sp`)
//! are fractional Unix seconds.
//!
//! Older data occasionally has day values that are not UTC midnight (a
//! local-midnight instant). Those are read as a local instant, the same way
//! the omarchy-things UIs handle them.

use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use serde_json::Value;

const DAY: i64 = 86_400;

/// Today's calendar date in the user's time zone.
pub fn local_today() -> NaiveDate {
    Local::now().date_naive()
}

/// Reads a day field (`sr`, `tir`, `dd`).
pub fn day_from_wire(value: &Value) -> Option<NaiveDate> {
    day_from_wire_in(value, &Local)
}

pub fn day_from_wire_in<Tz: TimeZone>(value: &Value, tz: &Tz) -> Option<NaiveDate> {
    let secs = number_as_f64(value)?;
    if !secs.is_finite() {
        return None;
    }
    let secs = secs.round() as i64;
    if secs.rem_euclid(DAY) == 0 {
        return DateTime::from_timestamp(secs, 0).map(|dt| dt.date_naive());
    }
    DateTime::from_timestamp(secs, 0).map(|dt| dt.with_timezone(tz).date_naive())
}

/// Encodes a calendar day for the wire (00:00 UTC of that day).
pub fn day_to_wire(day: NaiveDate) -> i64 {
    day.and_hms_opt(0, 0, 0)
        .expect("midnight is valid")
        .and_utc()
        .timestamp()
}

/// Reads a timestamp field (`cd`, `md`, `sp`).
pub fn instant_from_wire(value: &Value) -> Option<DateTime<Utc>> {
    let secs = number_as_f64(value)?;
    if !secs.is_finite() {
        return None;
    }
    let whole = secs.floor();
    let nanos = ((secs - whole) * 1e9).round().clamp(0.0, 999_999_999.0) as u32;
    DateTime::from_timestamp(whole as i64, nanos)
}

fn number_as_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use serde_json::json;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn utc_midnight_is_the_same_day_everywhere() {
        let wire = json!(day_to_wire(d(2026, 11, 8)));
        for hours in [-10, -5, 0, 3, 9, 14] {
            let tz = FixedOffset::east_opt(hours * 3600).unwrap();
            assert_eq!(day_from_wire_in(&wire, &tz), Some(d(2026, 11, 8)), "offset {hours}h");
        }
    }

    #[test]
    fn float_day_values_are_accepted() {
        let wire = json!(day_to_wire(d(2026, 1, 31)) as f64);
        assert_eq!(day_from_wire_in(&wire, &Utc), Some(d(2026, 1, 31)));
    }

    #[test]
    fn local_midnight_instants_map_to_the_local_day() {
        // 2026-11-08 00:00 at UTC+3 is 2026-11-07 21:00 UTC.
        let tz = FixedOffset::east_opt(3 * 3600).unwrap();
        let instant = tz.with_ymd_and_hms(2026, 11, 8, 0, 0, 0).unwrap().timestamp();
        assert_eq!(day_from_wire_in(&json!(instant), &tz), Some(d(2026, 11, 8)));
        // West of UTC: 2026-11-08 00:00 at UTC-8 is 08:00 UTC the same day.
        let tz = FixedOffset::west_opt(8 * 3600).unwrap();
        let instant = tz.with_ymd_and_hms(2026, 11, 8, 0, 0, 0).unwrap().timestamp();
        assert_eq!(day_from_wire_in(&json!(instant), &tz), Some(d(2026, 11, 8)));
    }

    #[test]
    fn non_numbers_are_none() {
        assert_eq!(day_from_wire(&json!(null)), None);
        assert_eq!(day_from_wire(&json!("2026-11-08")), None);
        assert_eq!(instant_from_wire(&json!(null)), None);
    }

    #[test]
    fn instants_keep_fractions() {
        let t = instant_from_wire(&json!(1_700_000_000.5)).unwrap();
        assert_eq!(t.timestamp(), 1_700_000_000);
        assert_eq!(t.timestamp_subsec_millis(), 500);
    }
}

//! Write payloads and safety rules.

use chrono::{Duration, NaiveDate};
use serde_json::{Value, json};
use things_cloud::{Op, ids::canonical_id};
use things_core::{
    Snapshot,
    dates::day_to_wire,
    fold::{State, fold_item},
    mutations::{Mutation, NewTodo, Placement, plan},
};

const NOW: f64 = 1_800_000_000.5;

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 8).unwrap()
}

fn day(offset: i64) -> i64 {
    day_to_wire(today() + Duration::days(offset))
}

fn cid(raw: &str) -> String {
    canonical_id(raw).into_owned()
}

fn task(id: &str, entity: &str, extra: Value) -> Value {
    let mut p = json!({"tt": id, "tp": 0, "ss": 0, "st": 1, "cd": 1.0, "md": 1.0, "ix": 0});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({ id: {"t": 0, "e": entity, "p": p} })
}

fn fixture() -> Snapshot {
    let items = [
        task("todo", "Task6", json!({})),
        task("done", "Task7", json!({"ss": 3, "sp": 5.0})),
        task("heading", "Task7", json!({"tp": 2})),
        task("project", "Task7", json!({"tp": 1})),
        task("trashed", "Task7", json!({"tr": true})),
        task("old", "Task4", json!({})),
        task("repeater", "Task7", json!({"rp": {"x": 1}})),
        task("template-fixed", "Task6", json!({"rr": {"tp": 0, "fu": 16, "fa": 1}})),
        task("template-after", "Task6", json!({"rr": {"tp": 1, "fu": 16, "fa": 1}})),
        task("occurrence-fixed", "Task6", json!({"rt": ["template-fixed"], "sr": day(0)})),
        task("occurrence-after", "Task6", json!({"rt": ["template-after"], "sr": day(0)})),
        task("inbox-a", "Task7", json!({"st": 0, "ix": -5})),
        task("inbox-b", "Task7", json!({"st": 0, "ix": 10})),
        task("today-a", "Task7", json!({"sr": day(0), "tir": day(0), "ti": 3})),
        task("today-old", "Task7", json!({"sr": day(-1), "tir": day(-1), "ti": -50})),
        task("evening-a", "Task7", json!({"sr": day(0), "tir": day(0), "ti": 7, "sb": 1})),
        task("p-task", "Task7", json!({"pr": ["project"], "ix": 4})),
        json!({"area": {"t": 0, "e": "Area3", "p": {"tt": "Home"}}}),
    ];
    let mut state = State::new();
    for item in &items {
        fold_item(&mut state, item);
    }
    Snapshot::from_state(&state)
}

fn single(mutation: Mutation) -> (String, things_cloud::WireObject, Option<Mutation>) {
    let p = plan(&fixture(), &mutation, today(), NOW).expect("plan");
    assert_eq!(p.changes.len(), 1);
    let (id, obj) = p.changes.into_iter().next().unwrap();
    (id, obj, p.undo)
}

#[test]
fn complete_sends_status_stop_and_modified_as_task7_update() {
    let (id, obj, undo) = single(Mutation::Complete(cid("todo").into()));
    assert_eq!(id, cid("todo"));
    assert_eq!(obj.op, Op::Update);
    assert_eq!(obj.entity.as_deref(), Some("Task7"));
    assert_eq!(Value::Object(obj.props), json!({"ss": 3, "sp": NOW, "md": NOW}));
    assert_eq!(undo, Some(Mutation::Reopen(cid("todo").into())));
}

#[test]
fn reopen_clears_the_stop_date() {
    let (_, obj, undo) = single(Mutation::Reopen(cid("done").into()));
    assert_eq!(Value::Object(obj.props), json!({"ss": 0, "sp": null, "md": NOW}));
    assert_eq!(undo, Some(Mutation::Complete(cid("done").into())));
}

#[test]
fn completing_an_already_completed_task_sends_nothing() {
    let p = plan(&fixture(), &Mutation::Complete(cid("done").into()), today(), NOW).unwrap();
    assert!(p.changes.is_empty());
}

#[test]
fn unsafe_targets_are_refused() {
    for raw in ["heading", "project", "trashed", "old", "repeater", "template-fixed", "occurrence-after", "missing"] {
        let result = plan(&fixture(), &Mutation::Complete(cid(raw).into()), today(), NOW);
        assert!(result.is_err(), "{raw} should be refused");
    }
}

#[test]
fn fixed_schedule_occurrences_can_be_completed() {
    let (_, obj, _) = single(Mutation::Complete(cid("occurrence-fixed").into()));
    assert_eq!(obj.props["ss"], 3);
}

fn create(placement: Placement) -> serde_json::Map<String, Value> {
    let new = NewTodo { title: "  Ship it  ".into(), notes: None, placement };
    let p = plan(&fixture(), &Mutation::Create(new), today(), NOW).unwrap();
    let created = p.created.clone().unwrap();
    assert_eq!(p.undo, Some(Mutation::Trash(created.clone())));
    let (id, obj) = p.changes.into_iter().next().unwrap();
    assert_eq!(id, created.to_string());
    assert!(things_cloud::ids::is_compact(&id));
    assert_eq!(obj.op, Op::Create);
    assert_eq!(obj.entity.as_deref(), Some("Task7"));
    obj.props
}

#[test]
fn create_in_inbox_matches_the_upstream_snapshot() {
    let p = create(Placement::Inbox);
    let mut keys: Vec<&str> = p.keys().map(String::as_str).collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "acrd", "agr", "ar", "ato", "cd", "dd", "dds", "dl", "do", "icc", "icp", "icsd", "ix", "lai", "lt", "md",
            "nt", "pr", "rmd", "rp", "rr", "rt", "sb", "sp", "sr", "ss", "st", "tg", "ti", "tir", "tp", "tr", "tt",
            "xx"
        ]
    );
    assert_eq!(p["tt"], "Ship it", "title is trimmed");
    assert_eq!(p["st"], 0);
    assert_eq!(p["ss"], 0);
    assert_eq!(p["cd"], NOW);
    assert_eq!(p["ix"], -6, "above the top inbox item");
    assert_eq!(p["sr"], Value::Null);
    assert_eq!(p["xx"], json!({"_t": "oo", "sn": {}}));
}

#[test]
fn create_in_today_goes_first_in_today() {
    let p = create(Placement::Today);
    assert_eq!(p["st"], 1);
    assert_eq!(p["sr"], day(0));
    assert_eq!(p["sb"], 0);
    // First by Today order: newest reference day, then smallest index.
    assert_eq!(p["tir"], day(0));
    assert_eq!(p["ti"], 2);
}

#[test]
fn create_in_this_evening() {
    let p = create(Placement::Evening);
    assert_eq!(p["sb"], 1);
    assert_eq!(p["sr"], day(0));
    assert_eq!(p["ti"], 6);
}

#[test]
fn create_in_project_and_area() {
    let p = create(Placement::Project(cid("project").into()));
    assert_eq!(p["pr"], json!([cid("project")]));
    assert_eq!(p["st"], 1);
    assert_eq!(p["ix"], 3);

    let p = create(Placement::Area(cid("area").into()));
    assert_eq!(p["ar"], json!([cid("area")]));
    assert_eq!(p["st"], 1);
}

#[test]
fn create_with_notes_and_validation() {
    let new = NewTodo { title: "With notes".into(), notes: Some("hello".into()), placement: Placement::Someday };
    let p = plan(&fixture(), &Mutation::Create(new), today(), NOW).unwrap();
    let props = &p.changes[0].1.props;
    assert_eq!(things_cloud::notes::plain_text(&props["nt"]).as_deref(), Some("hello"));
    assert_eq!(props["st"], 2);

    let empty = NewTodo { title: "   ".into(), notes: None, placement: Placement::Inbox };
    assert!(plan(&fixture(), &Mutation::Create(empty), today(), NOW).is_err());
}

#[test]
fn trash_is_a_flag_not_a_delete() {
    let (_, obj, undo) = single(Mutation::Trash(cid("todo").into()));
    assert_eq!(obj.op, Op::Update);
    assert_eq!(Value::Object(obj.props), json!({"tr": true, "md": NOW}));
    assert_eq!(undo, None);
}

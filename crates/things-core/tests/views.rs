//! View rules, pinned against a synthetic history.

use chrono::{Duration, NaiveDate, TimeZone, Utc};
use serde_json::{Value, json};
use things_core::{
    Snapshot, ViewId,
    dates::day_to_wire,
    fold::{State, fold_item},
    reminders,
    views::{self, SectionKind},
};

fn today() -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, 8).unwrap()
}

fn day(offset: i64) -> i64 {
    day_to_wire(today() + Duration::days(offset))
}

const CD: f64 = 1_700_000_000.0;

/// A task create item with sensible defaults; `extra` overrides fields.
fn task(id: &str, title: &str, extra: Value) -> Value {
    let mut p = json!({"tt": title, "tp": 0, "ss": 0, "st": 1, "cd": CD, "md": CD, "ix": 0});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    json!({ id: {"t": 0, "e": "Task7", "p": p} })
}

fn build(items: &[Value]) -> Snapshot {
    let mut state = State::new();
    for item in items {
        fold_item(&mut state, item);
    }
    Snapshot::from_state(&state)
}

fn titles(snap: &Snapshot, view: &ViewId) -> Vec<String> {
    views::view(snap, view, today())
        .sections
        .iter()
        .flat_map(|s| s.rows.iter())
        .map(|id| snap.task(id).unwrap().title.clone())
        .collect()
}

fn fixture() -> Snapshot {
    build(&[
        json!({"AREA1": {"t":0,"e":"Area3","p":{"tt":"Home","ix":1}}}),
        json!({"TAG1": {"t":0,"e":"Tag4","p":{"tt":"Errand","ix":0}}}),
        json!({"TAG2": {"t":0,"e":"Tag4","p":{"tt":"Shop","ix":1,"pn":["TAG1"]}}}),
        // Inbox
        task("in1", "Inbox B", json!({"st":0,"ix":2})),
        task("in2", "Inbox A", json!({"st":0,"ix":1})),
        task("in3", "Inbox but in area", json!({"st":0,"ar":["AREA1"]})),
        // Today
        task("t1", "Today scheduled", json!({"sr":day(0),"tir":day(0),"ti":1})),
        task("t2", "Overdue from yesterday", json!({"sr":day(-1),"tir":day(-1),"ti":0})),
        task("t3", "Evening", json!({"sr":day(0),"tir":day(0),"sb":1})),
        task("t4", "Arrived from someday", json!({"st":2,"sr":day(0)})),
        task("t5", "Today but trashed", json!({"sr":day(0),"tr":true})),
        task("t6", "Today but done", json!({"sr":day(0),"ss":3,"sp":CD})),
        task("t7", "Today in closed project", json!({"sr":day(0),"pr":["PDONE"]})),
        // Projects and headings
        task("P1", "Kitchen", json!({"tp":1,"ar":["AREA1"],"ix":1})),
        task("PDONE", "Old project", json!({"tp":1,"ss":3,"sp":CD})),
        task("PSOME", "Dream project", json!({"tp":1,"st":2})),
        task("H1", "Shopping", json!({"tp":2,"pr":["P1"],"ix":5})),
        task("p1a", "Measure", json!({"pr":["P1"],"ix":1})),
        task("p1b", "Buy paint", json!({"agr":["H1"],"ix":1,"tg":["TAG2"]})),
        task("p1c", "Paint done", json!({"pr":["P1"],"ss":3,"sp":CD + 10.0})),
        task("ps1", "In someday project", json!({"pr":["PSOME"]})),
        task("sd1", "Someday in area", json!({"st":2,"ar":["AREA1"]})),
        task("SDP", "Someday project in area", json!({"tp":1,"st":2,"ar":["AREA1"]})),
        task("sd2", "Maybe later", json!({"st":2,"pr":["P1"],"tg":["TAG2"]})),
        // Upcoming
        task("u1", "Tomorrow", json!({"st":2,"sr":day(1)})),
        task("u2", "Next month", json!({"st":2,"sr":day(40)})),
        // Someday / Anytime
        task("s1", "Someday loose", json!({"st":2})),
        task("a1", "Anytime loose", json!({})),
        task("a2", "Anytime in area", json!({"ar":["AREA1"]})),
        // Repeating template (hidden) and instance (shown)
        task("r1", "Repeat template", json!({"rr":{"tp":0,"fu":16,"fa":1},"sr":day(0)})),
        task("r2", "Repeat instance", json!({"rt":["r1"],"sr":day(0)})),
        // Trash: task, and a trashed project with a child that should not double-list
        task("dl1", "Overdue deadline", json!({"dd":day(-2)})),
        task("dl2", "Due today", json!({"dd":day(0),"ix":1})),
        task("dl3", "Due next month", json!({"dd":day(40)})),
        task("dl4", "Done with deadline", json!({"dd":day(1),"ss":3,"sp":CD})),
        task("PDL", "Project with deadline", json!({"tp":1,"dd":day(3)})),
        task("x1", "Trashed task", json!({"tr":true,"md":CD + 5.0})),
        task("XP", "Trashed project", json!({"tp":1,"tr":true,"md":CD + 1.0})),
        task("x2", "Child of trashed project", json!({"pr":["XP"],"tr":true})),
        json!({"CL1": {"t":0,"e":"ChecklistItem3","p":{"tt":"step 1","ss":3,"ts":["t1"],"ix":1}}}),
        json!({"CL2": {"t":0,"e":"ChecklistItem3","p":{"tt":"step 2","ss":0,"ts":"t1","ix":2}}}),
    ])
}

#[test]
fn inbox() {
    assert_eq!(titles(&fixture(), &ViewId::Inbox), ["Inbox A", "Inbox B"]);
}

#[test]
fn today_has_main_and_evening_sections() {
    let snap = fixture();
    let vm = views::view(&snap, &ViewId::Today, today());
    let all = titles(&snap, &ViewId::Today);
    for expected in ["Today scheduled", "Overdue from yesterday", "Arrived from someday", "Repeat instance"] {
        assert!(all.contains(&expected.to_string()), "missing {expected}: {all:?}");
    }
    for excluded in ["Today but trashed", "Today but done", "Today in closed project", "Repeat template"] {
        assert!(!all.contains(&excluded.to_string()), "should exclude {excluded}");
    }
    let evening = vm.sections.iter().find(|s| s.kind == SectionKind::Evening).unwrap();
    assert_eq!(evening.rows.len(), 1);
    assert_eq!(snap.task(&evening.rows[0]).unwrap().title, "Evening");
    // Newer Today reference first.
    let main: Vec<_> = vm.sections[0].rows.iter().map(|id| snap.task(id).unwrap().title.as_str()).collect();
    let pos = |t: &str| main.iter().position(|x| *x == t).unwrap();
    assert!(pos("Today scheduled") < pos("Overdue from yesterday"));
}

#[test]
fn counts_match_views() {
    let snap = fixture();
    let c = views::counts(&snap, today());
    assert_eq!(c.inbox, 2);
    assert_eq!(c.today, views::view(&snap, &ViewId::Today, today()).row_count());
}

#[test]
fn upcoming_groups_by_day_then_month() {
    let snap = fixture();
    let vm = views::view(&snap, &ViewId::Upcoming, today());
    assert_eq!(vm.sections.len(), 2);
    assert_eq!(vm.sections[0].title.as_deref(), Some("Tomorrow"));
    assert!(matches!(vm.sections[1].kind, SectionKind::Month { .. }));
}

#[test]
fn anytime_excludes_someday_and_future_and_groups() {
    let snap = fixture();
    let all = titles(&snap, &ViewId::Anytime);
    assert!(all.contains(&"Anytime loose".into()));
    assert!(all.contains(&"Measure".into()));
    assert!(all.contains(&"Today scheduled".into()), "Anytime includes today's items");
    assert!(!all.contains(&"In someday project".into()));
    assert!(!all.contains(&"Someday loose".into()));
    assert!(!all.contains(&"Tomorrow".into()));
    let vm = views::view(&snap, &ViewId::Anytime, today());
    assert!(vm.sections.iter().any(|s| s.kind == SectionKind::Area(cid("AREA1").into())));
    assert!(vm.sections.iter().any(|s| s.kind == SectionKind::Project(cid("P1").into())));
}

#[test]
fn someday() {
    let snap = fixture();
    let all = titles(&snap, &ViewId::Someday);
    assert!(all.contains(&"Someday loose".into()));
    assert!(all.contains(&"Dream project".into()));
    assert!(!all.contains(&"In someday project".into()), "shown via its project");
    assert!(!all.contains(&"Tomorrow".into()), "scheduled items are Upcoming");
}

#[test]
fn project_page_groups_by_heading() {
    let snap = fixture();
    let vm = views::view(&snap, &ViewId::Project(cid("P1").into()), today());
    assert_eq!(vm.title, "Kitchen");
    assert_eq!(vm.sections.len(), 3, "loose, Shopping heading, Someday");
    assert_eq!(snap.task(&vm.sections[0].rows[0]).unwrap().title, "Measure");
    assert_eq!(vm.sections[1].title.as_deref(), Some("Shopping"));
    assert_eq!(snap.task(&vm.sections[1].rows[0]).unwrap().title, "Buy paint");
    let progress = snap.project_progress[cid("P1").as_str()];
    assert_eq!((progress.done, progress.total), (1, 4));
}

#[test]
fn area_page_lists_projects_and_loose_tasks() {
    let snap = fixture();
    let all = titles(&snap, &ViewId::Area(cid("AREA1").into()));
    assert!(all.contains(&"Kitchen".into()));
    assert!(all.contains(&"Anytime in area".into()));
    assert!(!all.contains(&"Measure".into()), "project tasks stay in the project");
}

#[test]
fn logbook_newest_first() {
    let snap = fixture();
    let all = titles(&snap, &ViewId::Logbook);
    assert_eq!(all.first().map(String::as_str), Some("Paint done"));
    assert!(all.contains(&"Old project".into()));
}

#[test]
fn trash_includes_task7_and_hides_children_of_trashed_projects() {
    let snap = fixture();
    let all = titles(&snap, &ViewId::Trash);
    assert_eq!(all[0], "Trashed task");
    assert!(all.contains(&"Trashed project".into()));
    assert!(all.contains(&"Today but trashed".into()));
    assert!(!all.contains(&"Child of trashed project".into()));
}

#[test]
fn tag_view_includes_child_tags() {
    let snap = fixture();
    assert_eq!(section_titles(&snap, &ViewId::Tag(cid("TAG1").into()), SectionKind::Plain), ["Buy paint"]);
}

#[test]
fn search_matches_title_notes_and_checklist() {
    let snap = fixture();
    assert_eq!(titles(&snap, &ViewId::Search("paint".into())), ["Buy paint", "Paint done"]);
    assert_eq!(titles(&snap, &ViewId::Search("step 2".into())), ["Today scheduled"]);
}

#[test]
fn checklist_attaches_in_order() {
    let snap = fixture();
    let t = snap.task(&cid("t1")).unwrap();
    assert_eq!(t.checklist.iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["step 1", "step 2"]);
    assert_eq!(t.checklist_progress(), Some((1, 2)));
}

#[test]
fn reminders_fire_at_scheduled_day_plus_offset() {
    let snap = build(&[task("rm", "Call", json!({"sr": day(0), "ato": 9 * 3600}))]);
    let t = snap.task(&cid("rm")).unwrap();
    let at = reminders::reminder_time(t).unwrap();
    assert_eq!(at.date_naive(), today());
    assert_eq!(at.format("%H:%M").to_string(), "09:00");
    let from = at - Duration::minutes(1);
    let due = reminders::due_between(&snap, from, at);
    assert_eq!(due.len(), 1);
    assert!(reminders::due_between(&snap, at, at + Duration::hours(1)).is_empty());
}

#[test]
fn utc_midnight_day_is_independent_of_clock() {
    // Sanity: the fixture's day encoding is UTC midnight.
    assert_eq!(Utc.timestamp_opt(day(0), 0).unwrap().date_naive(), today());
}

fn cid(raw: &str) -> String {
    things_cloud::ids::canonical_id(raw).into_owned()
}

fn section_titles(snap: &Snapshot, view: &ViewId, kind: SectionKind) -> Vec<String> {
    views::view(snap, view, today())
        .sections
        .iter()
        .filter(|s| s.kind == kind)
        .flat_map(|s| s.rows.iter())
        .map(|id| snap.task(id).unwrap().title.clone())
        .collect()
}

#[test]
fn someday_items_are_set_aside_on_area_project_and_tag_pages() {
    let snap = fixture();
    let area = ViewId::Area(cid("AREA1").into());
    assert_eq!(section_titles(&snap, &area, SectionKind::Someday), ["Someday project in area", "Someday in area"]);
    assert!(!section_titles(&snap, &area, SectionKind::Projects).contains(&"Someday project in area".into()));

    let project = ViewId::Project(cid("P1").into());
    assert_eq!(section_titles(&snap, &project, SectionKind::Someday), ["Maybe later"]);
    let vm = views::view(&snap, &project, today());
    assert_eq!(vm.sections.last().unwrap().kind, SectionKind::Someday, "Someday goes last");

    let tag = ViewId::Tag(cid("TAG1").into());
    assert_eq!(section_titles(&snap, &tag, SectionKind::Plain), ["Buy paint"]);
    assert_eq!(section_titles(&snap, &tag, SectionKind::Someday), ["Maybe later"]);

    // Inside a Someday project nothing is set aside.
    let dream = ViewId::Project(cid("PSOME").into());
    assert!(section_titles(&snap, &dream, SectionKind::Someday).is_empty());
    assert_eq!(section_titles(&snap, &dream, SectionKind::Plain), ["In someday project"]);
}

#[test]
fn deadlines_list_is_chronological_with_overdue_first() {
    let snap = fixture();
    let vm = views::view(&snap, &ViewId::Deadlines, today());
    let sections: Vec<(String, Vec<String>)> = vm
        .sections
        .iter()
        .map(|s| {
            (s.title.clone().unwrap(), s.rows.iter().map(|id| snap.task(id).unwrap().title.clone()).collect())
        })
        .collect();
    assert_eq!(sections[0], ("Overdue".to_string(), vec!["Overdue deadline".to_string()]));
    assert_eq!(sections[1], ("Today".to_string(), vec!["Due today".to_string()]));
    assert_eq!(sections[2].1, ["Project with deadline"], "projects with deadlines are listed");
    assert!(matches!(vm.sections.last().unwrap().kind, SectionKind::Month { .. }));
    let all = titles(&snap, &ViewId::Deadlines);
    assert!(!all.contains(&"Done with deadline".to_string()), "completed items are left out");

    let c = views::counts(&snap, today());
    assert_eq!(c.deadlines_due, 2, "overdue + due today");
    assert_eq!(ViewId::parse("Deadlines"), Some(ViewId::Deadlines));
}

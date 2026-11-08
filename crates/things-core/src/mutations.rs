//! Turning user actions into Things Cloud changes.
//!
//! Only the edits this app supports: complete, reopen, create a to-do, and
//! move to Trash (used to undo a create). Payloads and safety rules follow
//! things3-cloud (`src/commands/new.rs`, `src/commands/mark.rs`, MIT), whose
//! live test suite exercises them against a real account:
//!
//! - status changes send `{ss, sp, md}` as a `Task7` update;
//! - a create sends a full `Task7` object, every field present;
//! - headings, trashed items, Task7 repeaters, repeat templates and
//!   "repeat after completion" occurrences are never changed, because the
//!   repeat bookkeeping isn't understood;
//! - nothing is ever hard-deleted.

use chrono::NaiveDate;
use serde_json::{Map, Value, json};
use things_cloud::{Op, WireObject, ids, notes};

use crate::{
    dates::day_to_wire,
    model::{Id, Snapshot, StartList, Status, Task, TaskKind},
};

/// Where a new to-do goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Placement {
    Inbox,
    Today,
    Evening,
    Anytime,
    Someday,
    Project(Id),
    Area(Id),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTodo {
    pub title: String,
    pub notes: Option<String>,
    pub placement: Placement,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mutation {
    Complete(Id),
    Reopen(Id),
    Create(NewTodo),
    /// Moves to Trash (`tr: true`); never a hard delete.
    Trash(Id),
}

impl Mutation {
    pub fn describe(&self, snap: &Snapshot) -> String {
        let title = |id: &Id| snap.task(id).map(|t| t.title.clone()).unwrap_or_default();
        match self {
            Mutation::Complete(id) => format!("Completed \"{}\"", title(id)),
            Mutation::Reopen(id) => format!("Reopened \"{}\"", title(id)),
            Mutation::Create(n) => format!("Added \"{}\"", n.title),
            Mutation::Trash(id) => format!("Moved \"{}\" to Trash", title(id)),
        }
    }
}

/// The changes to commit, plus how to undo them.
#[derive(Debug, Clone)]
pub struct Plan {
    pub changes: Vec<(String, WireObject)>,
    pub undo: Option<Mutation>,
    /// ID of a newly created object.
    pub created: Option<Id>,
}

/// Why a task can't be completed or reopened, if it can't.
pub fn status_change_blocked(snap: &Snapshot, task: &Task) -> Option<&'static str> {
    if task.kind == TaskKind::Heading {
        return Some("Headings can't be completed.");
    }
    if task.kind == TaskKind::Project {
        return Some("Projects can only be completed in Things on your Mac or iPhone for now.");
    }
    if task.trashed {
        return Some("This to-do is in the Trash.");
    }
    if !matches!(task.entity.as_str(), "Task6" | "Task7") {
        return Some("This to-do was made by a very old Things version and can't be changed here.");
    }
    if task.has_repeater {
        return Some("Repeating to-dos can only be completed in Things on your Mac or iPhone for now.");
    }
    if task.is_template() {
        return Some("This is a repeat rule, not a to-do.");
    }
    if !task.repeat_templates.is_empty() {
        // An occurrence: only safe when its template repeats on a fixed schedule.
        let fixed = task.repeat_templates.len() == 1
            && snap
                .task(&task.repeat_templates[0])
                .is_some_and(|t| !t.has_repeater && t.repeat_rule_type == Some(0));
        if !fixed {
            return Some("Repeating to-dos can only be completed in Things on your Mac or iPhone for now.");
        }
    }
    None
}

pub fn plan(snap: &Snapshot, mutation: &Mutation, today: NaiveDate, now: f64) -> Result<Plan, String> {
    match mutation {
        Mutation::Complete(id) | Mutation::Reopen(id) => {
            let task = snap.task(id).ok_or("That to-do no longer exists.")?;
            if let Some(reason) = status_change_blocked(snap, task) {
                return Err(reason.into());
            }
            let complete = matches!(mutation, Mutation::Complete(_));
            if complete && task.status == Status::Completed || !complete && task.status == Status::Open {
                return Ok(Plan { changes: Vec::new(), undo: None, created: None });
            }
            let mut p = Map::new();
            p.insert("ss".into(), json!(if complete { 3 } else { 0 }));
            p.insert("sp".into(), if complete { json!(now) } else { Value::Null });
            p.insert("md".into(), json!(now));
            Ok(Plan {
                changes: vec![(id.to_string(), update(p))],
                undo: Some(if complete { Mutation::Reopen(id.clone()) } else { Mutation::Complete(id.clone()) }),
                created: None,
            })
        }
        Mutation::Trash(id) => {
            let task = snap.task(id).ok_or("That to-do no longer exists.")?;
            if task.kind != TaskKind::Todo || !matches!(task.entity.as_str(), "Task6" | "Task7") {
                return Err("Only to-dos can be moved to the Trash here.".into());
            }
            let mut p = Map::new();
            p.insert("tr".into(), json!(true));
            p.insert("md".into(), json!(now));
            Ok(Plan { changes: vec![(id.to_string(), update(p))], undo: None, created: None })
        }
        Mutation::Create(new) => plan_create(snap, new, today, now),
    }
}

fn update(props: Map<String, Value>) -> WireObject {
    WireObject { op: Op::Update, entity: Some("Task7".into()), props }
}

fn plan_create(snap: &Snapshot, new: &NewTodo, today: NaiveDate, now: f64) -> Result<Plan, String> {
    let title = new.title.trim();
    if title.is_empty() {
        return Err("A to-do needs a title.".into());
    }
    let today_wire = day_to_wire(today);

    // Every field present, as in things3-cloud's create snapshot.
    let mut p: Map<String, Value> = json!({
        "acrd": null, "agr": [], "ar": [], "ato": null, "cd": now, "dd": null, "dds": null,
        "dl": [], "do": 0, "icc": 0, "icp": false, "icsd": null, "ix": 0, "lai": null,
        "lt": false, "md": now, "nt": null, "pr": [], "rmd": null, "rp": null, "rr": null,
        "rt": [], "sb": 0, "sp": null, "sr": null, "ss": 0, "st": 0, "tg": [], "ti": 0,
        "tir": null, "tp": 0, "tr": false, "tt": title,
        "xx": {"_t": "oo", "sn": {}}
    })
    .as_object()
    .cloned()
    .expect("object literal");

    if let Some(text) = new.notes.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        p.insert("nt".into(), notes::full_text_value(text));
    }

    let (start, project, area) = match &new.placement {
        Placement::Inbox => (StartList::Inbox, None, None),
        Placement::Today | Placement::Evening | Placement::Anytime => (StartList::Anytime, None, None),
        Placement::Someday => (StartList::Someday, None, None),
        Placement::Project(id) => {
            let project = snap.task(id).filter(|t| t.kind == TaskKind::Project).ok_or("That project no longer exists.")?;
            (StartList::Anytime, Some(project.id.clone()), None)
        }
        Placement::Area(id) => {
            snap.areas.get(id).ok_or("That area no longer exists.")?;
            (StartList::Anytime, None, Some(id.clone()))
        }
    };
    p.insert("st".into(), json!(start_wire(start)));
    if let Some(project) = &project {
        p.insert("pr".into(), json!([project.as_ref()]));
    }
    if let Some(area) = &area {
        p.insert("ar".into(), json!([area.as_ref()]));
    }

    // Top of its list: one below the smallest sort index among its siblings.
    let siblings = snap.tasks.values().filter(|t| {
        t.is_open()
            && !t.trashed
            && t.kind == TaskKind::Todo
            && matches!(t.entity.as_str(), "Task6" | "Task7")
            && same_bucket(snap, t, start, project.as_ref(), area.as_ref())
    });
    let top = siblings.map(|t| t.index).min();
    p.insert("ix".into(), json!(top.map_or(0, |ix| ix - 1)));

    if matches!(new.placement, Placement::Today | Placement::Evening) {
        let evening = new.placement == Placement::Evening;
        p.insert("sr".into(), json!(today_wire));
        p.insert("sb".into(), json!(evening as i64));
        // First in its Today section: newest reference day, smallest Today index.
        let section = snap
            .tasks
            .values()
            .filter(|t| t.is_open() && !t.trashed && t.is_due_today(today) && t.evening == evening);
        let first = section.min_by_key(|t| (std::cmp::Reverse(t.today_ref), t.today_index));
        match first {
            Some(t) => {
                let tir = t.today_ref.map(day_to_wire).unwrap_or(today_wire);
                p.insert("tir".into(), json!(tir));
                p.insert("ti".into(), json!(t.today_index - 1));
            }
            None => {
                p.insert("tir".into(), json!(today_wire));
            }
        }
    }

    let id: Id = ids::new_id().into();
    Ok(Plan {
        changes: vec![(id.to_string(), WireObject { op: Op::Create, entity: Some("Task7".into()), props: p })],
        undo: Some(Mutation::Trash(id.clone())),
        created: Some(id),
    })
}

fn start_wire(start: StartList) -> i64 {
    match start {
        StartList::Inbox => 0,
        StartList::Anytime => 1,
        StartList::Someday => 2,
    }
}

/// Same sort-index list as things3-cloud: project, else area + list, else root + list.
fn same_bucket(snap: &Snapshot, t: &Task, start: StartList, project: Option<&Id>, area: Option<&Id>) -> bool {
    if let Some(project) = project {
        return snap.effective_project(t).as_ref() == Some(project) && t.heading.is_none();
    }
    if snap.effective_project(t).is_some() {
        return false;
    }
    match area {
        Some(area) => snap.effective_area(t).as_ref() == Some(area) && t.start == start,
        None => snap.effective_area(t).is_none() && t.start == start,
    }
}

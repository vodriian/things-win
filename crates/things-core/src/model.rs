//! Typed domain model built from folded state.
//!
//! Field meanings are from things3-cloud `src/wire/task.rs` (MIT). Every
//! field is parsed leniently: a value of the wrong type becomes the default
//! instead of hiding the whole object.

use std::{collections::HashMap, sync::Arc};

use chrono::{DateTime, NaiveDate, Utc};
use serde_json::{Map, Value};
use things_cloud::{EntityKind, ids::canonical_id, notes};

use crate::{
    dates::{day_from_wire, instant_from_wire},
    fold::State,
};

pub type Id = Arc<str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskKind {
    Todo,
    Project,
    Heading,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Open,
    Canceled,
    Completed,
}

impl Status {
    pub fn is_closed(self) -> bool {
        self != Status::Open
    }
}

/// Field `st`: which list an item lives in when it has no date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartList {
    Inbox,
    Anytime,
    Someday,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Repeat {
    None,
    /// The hidden rule-holder that spawns occurrences.
    Template,
    /// An occurrence spawned from a template.
    Instance,
}

#[derive(Debug, Clone)]
pub struct ChecklistItem {
    pub id: Id,
    pub title: String,
    pub status: Status,
    pub index: i64,
}

#[derive(Debug, Clone)]
pub struct Task {
    pub id: Id,
    pub entity: String,
    pub kind: TaskKind,
    pub title: String,
    pub notes: Option<String>,
    pub status: Status,
    pub start: StartList,
    /// `sr`: the day it's scheduled for (shows in Today from then on).
    pub scheduled: Option<NaiveDate>,
    /// `tir`: the day it was placed in Today's ordering.
    pub today_ref: Option<NaiveDate>,
    pub deadline: Option<NaiveDate>,
    /// `sb`: in This Evening.
    pub evening: bool,
    pub trashed: bool,
    pub project: Option<Id>,
    pub area: Option<Id>,
    pub heading: Option<Id>,
    pub tags: Vec<Id>,
    pub index: i64,
    pub today_index: i64,
    /// `ato`: reminder time as seconds from the start of the scheduled day.
    pub reminder_offset: Option<i64>,
    pub repeat: Repeat,
    /// `rp`: Task7 repeater (format not understood; such tasks are never edited).
    pub has_repeater: bool,
    /// `rr.tp` on a template: 0 fixed schedule, 1 after completion.
    pub repeat_rule_type: Option<i64>,
    /// `rt`: the template(s) an occurrence was spawned from.
    pub repeat_templates: Vec<Id>,
    pub created: Option<DateTime<Utc>>,
    pub modified: Option<DateTime<Utc>>,
    /// `sp`: when it was completed or canceled.
    pub stopped: Option<DateTime<Utc>>,
    pub checklist: Vec<ChecklistItem>,
}

impl Task {
    pub fn is_open(&self) -> bool {
        self.status == Status::Open
    }

    pub fn is_blank(&self) -> bool {
        self.title.trim().is_empty() && self.notes.as_deref().unwrap_or("").trim().is_empty()
    }

    /// In Someday: parked with no date (a dated one is Upcoming instead).
    pub fn in_someday(&self) -> bool {
        self.start == StartList::Someday && self.scheduled.is_none()
    }

    pub fn is_template(&self) -> bool {
        self.repeat == Repeat::Template
    }

    /// True once its scheduled day has arrived (Today, or overdue in Today).
    pub fn is_due_today(&self, today: NaiveDate) -> bool {
        matches!(self.start, StartList::Anytime | StartList::Someday)
            && self.scheduled.is_some_and(|d| d <= today)
    }

    pub fn checklist_progress(&self) -> Option<(usize, usize)> {
        if self.checklist.is_empty() {
            return None;
        }
        let done = self.checklist.iter().filter(|c| c.status.is_closed()).count();
        Some((done, self.checklist.len()))
    }
}

#[derive(Debug, Clone)]
pub struct Area {
    pub id: Id,
    pub title: String,
    pub tags: Vec<Id>,
    pub index: i64,
}

#[derive(Debug, Clone)]
pub struct Tag {
    pub id: Id,
    pub title: String,
    pub parent: Option<Id>,
    pub shortcut: Option<String>,
    pub index: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// Immutable, typed view of the account. Cheap to share via `Arc`.
#[derive(Debug, Default)]
pub struct Snapshot {
    pub tasks: HashMap<Id, Task>,
    pub areas: HashMap<Id, Area>,
    pub tags: HashMap<Id, Tag>,
    /// Areas in sidebar order.
    pub area_order: Vec<Id>,
    /// Tags in sidebar order.
    pub tag_order: Vec<Id>,
    /// Open, untrashed projects per area (`None` = no area), in order.
    pub projects_by_area: HashMap<Option<Id>, Vec<Id>>,
    pub project_progress: HashMap<Id, Progress>,
    /// References to objects that don't exist (diagnostics for old data).
    pub dangling_refs: usize,
}

impl Snapshot {
    pub fn from_state(state: &State) -> Self {
        let mut snap = Snapshot::default();
        let mut checklist: Vec<(Id, ChecklistItem)> = Vec::new();

        for (id, obj) in state {
            let id: Id = Arc::from(id.as_str());
            let p = &obj.props;
            match EntityKind::of(&obj.entity) {
                EntityKind::Task => {
                    snap.tasks.insert(id.clone(), parse_task(id, &obj.entity, p));
                }
                EntityKind::Area => {
                    snap.areas.insert(
                        id.clone(),
                        Area { id, title: str_of(p, "tt"), tags: ids_of(p, "tg"), index: int_of(p, "ix") },
                    );
                }
                EntityKind::Tag => {
                    snap.tags.insert(
                        id.clone(),
                        Tag {
                            id,
                            title: str_of(p, "tt"),
                            parent: ids_of(p, "pn").into_iter().next(),
                            shortcut: p.get("sh").and_then(Value::as_str).map(str::to_owned),
                            index: int_of(p, "ix"),
                        },
                    );
                }
                EntityKind::ChecklistItem => {
                    if let Some(task) = ids_of(p, "ts").into_iter().next() {
                        checklist.push((
                            task,
                            ChecklistItem {
                                id,
                                title: str_of(p, "tt"),
                                status: status_of(p),
                                index: int_of(p, "ix"),
                            },
                        ));
                    }
                }
                _ => {}
            }
        }

        for (task_id, item) in checklist {
            if let Some(task) = snap.tasks.get_mut(&task_id) {
                task.checklist.push(item);
            }
        }
        for task in snap.tasks.values_mut() {
            task.checklist.sort_by_key(|c| c.index);
        }

        snap.area_order = snap.areas.keys().cloned().collect();
        snap.area_order.sort_by(|a, b| {
            let (a, b) = (&snap.areas[a], &snap.areas[b]);
            (a.index, &a.title).cmp(&(b.index, &b.title))
        });
        snap.tag_order = snap
            .tags
            .values()
            .filter(|t| !t.title.trim().is_empty())
            .map(|t| t.id.clone())
            .collect();
        snap.tag_order.sort_by(|a, b| {
            let (a, b) = (&snap.tags[a], &snap.tags[b]);
            (a.index, &a.title).cmp(&(b.index, &b.title))
        });

        snap.build_indexes();
        snap
    }

    fn build_indexes(&mut self) {
        let mut projects: Vec<&Task> = self
            .tasks
            .values()
            .filter(|t| t.kind == TaskKind::Project && t.is_open() && !t.trashed)
            .collect();
        projects.sort_by_key(|t| (t.index, t.title.clone()));
        let mut by_area: HashMap<Option<Id>, Vec<Id>> = HashMap::new();
        for p in projects {
            let area = p.area.clone().filter(|a| self.areas.contains_key(a));
            by_area.entry(area).or_default().push(p.id.clone());
        }
        self.projects_by_area = by_area;

        let mut progress: HashMap<Id, Progress> = HashMap::new();
        for task in self.tasks.values() {
            if task.trashed || task.kind != TaskKind::Todo || task.is_template() {
                continue;
            }
            if let Some(project) = self.effective_project(task) {
                let entry = progress.entry(project).or_default();
                entry.total += 1;
                if task.status.is_closed() {
                    entry.done += 1;
                }
            }
        }
        self.project_progress = progress;

        let mut dangling = 0;
        for task in self.tasks.values() {
            for r in [&task.project, &task.heading].into_iter().flatten() {
                if !self.tasks.contains_key(r) {
                    dangling += 1;
                }
            }
            if let Some(a) = &task.area
                && !self.areas.contains_key(a)
            {
                dangling += 1;
            }
        }
        self.dangling_refs = dangling;
    }

    pub fn task(&self, id: &str) -> Option<&Task> {
        self.tasks.get(id)
    }

    /// The project a task belongs to, directly or through its heading.
    pub fn effective_project(&self, task: &Task) -> Option<Id> {
        if let Some(p) = &task.project {
            return Some(p.clone());
        }
        task.heading
            .as_ref()
            .and_then(|h| self.tasks.get(h))
            .and_then(|h| h.project.clone())
    }

    /// The area a task belongs to, directly, through its project or through its heading.
    pub fn effective_area(&self, task: &Task) -> Option<Id> {
        if let Some(a) = &task.area {
            return Some(a.clone());
        }
        if let Some(project) = self.effective_project(task).and_then(|p| self.tasks.get(&p))
            && let Some(a) = &project.area
        {
            return Some(a.clone());
        }
        task.heading
            .as_ref()
            .and_then(|h| self.tasks.get(h))
            .and_then(|h| h.area.clone())
    }

    /// False when the task sits inside a project or heading that is trashed or closed.
    pub fn container_is_active(&self, task: &Task) -> bool {
        let active = |id: &Id| {
            self.tasks
                .get(id)
                .is_none_or(|c| !c.trashed && c.is_open())
        };
        task.heading.as_ref().is_none_or(active)
            && self.effective_project(task).as_ref().is_none_or(active)
    }

    /// Display name of the task's project or area, for row subtitles.
    pub fn container_title(&self, task: &Task) -> Option<String> {
        if let Some(p) = self.effective_project(task).and_then(|p| self.tasks.get(&p)) {
            return Some(p.title.clone());
        }
        self.effective_area(task)
            .and_then(|a| self.areas.get(&a))
            .map(|a| a.title.clone())
    }

    pub fn tag_titles(&self, ids: &[Id]) -> Vec<String> {
        ids.iter()
            .filter_map(|id| self.tags.get(id))
            .map(|t| t.title.clone())
            .collect()
    }
}

fn parse_task(id: Id, entity: &str, p: &Map<String, Value>) -> Task {
    let rule = p.get("rr").is_some_and(|v| !v.is_null()) || p.get("rp").is_some_and(|v| !v.is_null());
    let has_template = !ids_of(p, "rt").is_empty();
    let repeat = match (rule, has_template) {
        (_, true) => Repeat::Instance,
        (true, false) => Repeat::Template,
        _ => Repeat::None,
    };
    Task {
        id,
        entity: entity.to_owned(),
        kind: match int_of(p, "tp") {
            1 => TaskKind::Project,
            2 => TaskKind::Heading,
            _ => TaskKind::Todo,
        },
        title: str_of(p, "tt"),
        notes: p.get("nt").and_then(notes::plain_text),
        status: status_of(p),
        start: match int_of(p, "st") {
            1 => StartList::Anytime,
            2 => StartList::Someday,
            _ => StartList::Inbox,
        },
        scheduled: p.get("sr").and_then(day_from_wire),
        today_ref: p.get("tir").and_then(day_from_wire),
        deadline: p.get("dd").and_then(day_from_wire),
        evening: int_of(p, "sb") == 1,
        trashed: bool_of(p, "tr"),
        project: ids_of(p, "pr").into_iter().next(),
        area: ids_of(p, "ar").into_iter().next(),
        heading: ids_of(p, "agr").into_iter().next(),
        tags: ids_of(p, "tg"),
        index: int_of(p, "ix"),
        today_index: int_of(p, "ti"),
        reminder_offset: p.get("ato").and_then(number_i64),
        repeat,
        has_repeater: p.get("rp").is_some_and(|v| !v.is_null()),
        repeat_rule_type: p.get("rr").and_then(|rr| rr.get("tp")).and_then(number_i64),
        repeat_templates: ids_of(p, "rt"),
        created: p.get("cd").and_then(instant_from_wire),
        modified: p.get("md").and_then(instant_from_wire),
        stopped: p.get("sp").and_then(instant_from_wire),
        checklist: Vec::new(),
    }
}

fn status_of(p: &Map<String, Value>) -> Status {
    match int_of(p, "ss") {
        2 => Status::Canceled,
        3 => Status::Completed,
        _ => Status::Open,
    }
}

fn number_i64(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f.round() as i64))
}

fn int_of(p: &Map<String, Value>, key: &str) -> i64 {
    p.get(key).and_then(number_i64).unwrap_or(0)
}

fn bool_of(p: &Map<String, Value>, key: &str) -> bool {
    match p.get(key) {
        Some(Value::Bool(b)) => *b,
        Some(v) => number_i64(v).is_some_and(|n| n != 0),
        None => false,
    }
}

fn str_of(p: &Map<String, Value>, key: &str) -> String {
    p.get(key).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// Reads an ID list that may be sent as one string or an array, canonicalized.
fn ids_of(p: &Map<String, Value>, key: &str) -> Vec<Id> {
    let one = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(|s| Arc::from(canonical_id(s).as_ref()));
    match p.get(key) {
        Some(Value::Array(items)) => items.iter().filter_map(one).collect(),
        Some(v @ Value::String(_)) => one(v).into_iter().collect(),
        _ => Vec::new(),
    }
}

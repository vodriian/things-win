//! The Things lists, computed from a snapshot.
//!
//! The rules are reconstructed from things3-cloud (`src/store/mod.rs`,
//! `src/commands/today.rs`, `src/commands/upcoming.rs`, MIT) plus fixes for
//! bugs reported against omarchy-things (Today over-counting items in closed
//! or trashed projects, Trash ignoring Task7). Cultured Code doesn't
//! document them, so they're pinned by tests and checked against a device.

use std::cmp::Reverse;

use chrono::{Datelike, Duration, Local, NaiveDate};

use crate::model::{Id, Snapshot, StartList, Status, Task, TaskKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ViewId {
    Inbox,
    Today,
    Upcoming,
    Anytime,
    Someday,
    Deadlines,
    Logbook,
    Trash,
    Project(Id),
    Area(Id),
    Tag(Id),
    Search(String),
}

impl ViewId {
    pub fn fixed() -> [ViewId; 8] {
        [
            ViewId::Inbox,
            ViewId::Today,
            ViewId::Upcoming,
            ViewId::Anytime,
            ViewId::Someday,
            ViewId::Deadlines,
            ViewId::Logbook,
            ViewId::Trash,
        ]
    }

    pub fn parse(name: &str) -> Option<ViewId> {
        Some(match name.to_ascii_lowercase().as_str() {
            "inbox" => ViewId::Inbox,
            "today" => ViewId::Today,
            "upcoming" => ViewId::Upcoming,
            "anytime" => ViewId::Anytime,
            "someday" => ViewId::Someday,
            "deadlines" => ViewId::Deadlines,
            "logbook" => ViewId::Logbook,
            "trash" => ViewId::Trash,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionKind {
    Plain,
    Evening,
    Day(NaiveDate),
    Month { year: i32, month: u32 },
    Project(Id),
    Area(Id),
    Heading(Id),
    Projects,
    /// Someday items on an area, project or tag page; collapsed by default.
    Someday,
    /// Deadlines that have passed.
    Overdue,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub kind: SectionKind,
    pub title: Option<String>,
    pub rows: Vec<Id>,
}

#[derive(Debug, Clone)]
pub struct ViewModel {
    pub id: ViewId,
    pub title: String,
    pub sections: Vec<Section>,
}

impl ViewModel {
    pub fn row_count(&self) -> usize {
        self.sections.iter().map(|s| s.rows.len()).sum()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub inbox: usize,
    pub today: usize,
    /// Today items whose deadline has passed or is today.
    pub today_due: usize,
    /// Open items whose deadline has passed or is today.
    pub deadlines_due: usize,
}

pub fn counts(snap: &Snapshot, today: NaiveDate) -> Counts {
    let today_items: Vec<&Task> = today_candidates(snap, today).collect();
    Counts {
        inbox: inbox_items(snap).count(),
        today: today_items.len(),
        today_due: today_items
            .iter()
            .filter(|t| t.deadline.is_some_and(|d| d <= today))
            .count(),
        deadlines_due: deadline_items(snap).filter(|t| t.deadline.is_some_and(|d| d <= today)).count(),
    }
}

pub fn view(snap: &Snapshot, id: &ViewId, today: NaiveDate) -> ViewModel {
    let (title, sections) = match id {
        ViewId::Inbox => ("Inbox".to_owned(), plain(sorted(inbox_items(snap), |t| t.index))),
        ViewId::Today => ("Today".to_owned(), today_view(snap, today)),
        ViewId::Upcoming => ("Upcoming".to_owned(), upcoming_view(snap, today)),
        ViewId::Anytime => ("Anytime".to_owned(), anytime_view(snap, today)),
        ViewId::Someday => ("Someday".to_owned(), someday_view(snap)),
        ViewId::Deadlines => ("Deadlines".to_owned(), deadlines_view(snap, today)),
        ViewId::Logbook => ("Logbook".to_owned(), logbook_view(snap, today)),
        ViewId::Trash => ("Trash".to_owned(), trash_view(snap)),
        ViewId::Project(p) => (
            snap.task(p).map(|t| t.title.clone()).unwrap_or_default(),
            project_view(snap, p),
        ),
        ViewId::Area(a) => (
            snap.areas.get(a).map(|a| a.title.clone()).unwrap_or_default(),
            area_view(snap, a),
        ),
        ViewId::Tag(t) => (
            snap.tags.get(t).map(|t| t.title.clone()).unwrap_or_default(),
            tag_view(snap, t),
        ),
        ViewId::Search(q) => (format!("Search: {q}"), search_view(snap, q)),
    };
    let sections = sections.into_iter().filter(|s| !s.rows.is_empty()).collect();
    ViewModel { id: id.clone(), title, sections }
}

/// Open, untrashed, real items (not headings, templates or blank rows).
fn listable(task: &Task) -> bool {
    task.is_open() && !task.trashed && task.kind != TaskKind::Heading && !task.is_template() && !task.is_blank()
}

fn inbox_items(snap: &Snapshot) -> impl Iterator<Item = &Task> {
    snap.tasks.values().filter(move |t| {
        listable(t)
            && t.kind == TaskKind::Todo
            && t.start == StartList::Inbox
            && t.created.is_some()
            && snap.effective_project(t).is_none()
            && snap.effective_area(t).is_none()
    })
}

fn today_candidates(snap: &Snapshot, today: NaiveDate) -> impl Iterator<Item = &Task> {
    snap.tasks
        .values()
        .filter(move |t| listable(t) && t.is_due_today(today) && snap.container_is_active(t))
}

fn today_view(snap: &Snapshot, today: NaiveDate) -> Vec<Section> {
    let mut items: Vec<&Task> = today_candidates(snap, today).collect();
    items.sort_by_key(|t| (Reverse(t.today_ref), t.today_index, Reverse(t.index)));
    let (evening, main): (Vec<&Task>, Vec<&Task>) = items.into_iter().partition(|t| t.evening);
    vec![
        section(SectionKind::Plain, None, main),
        section(SectionKind::Evening, Some("This Evening".into()), evening),
    ]
}

fn upcoming_view(snap: &Snapshot, today: NaiveDate) -> Vec<Section> {
    let mut items: Vec<&Task> = snap
        .tasks
        .values()
        .filter(|t| listable(t) && t.scheduled.is_some_and(|d| d > today) && snap.container_is_active(t))
        .collect();
    items.sort_by_key(|t| (t.scheduled, t.index));

    let week_end = today + Duration::days(7);
    let mut sections: Vec<Section> = Vec::new();
    for task in items {
        let day = task.scheduled.expect("filtered on scheduled");
        let kind = if day <= week_end {
            SectionKind::Day(day)
        } else {
            SectionKind::Month { year: day.year(), month: day.month() }
        };
        match sections.last_mut() {
            Some(last) if last.kind == kind => last.rows.push(task.id.clone()),
            _ => sections.push(Section {
                title: Some(section_title(&kind, today)),
                kind,
                rows: vec![task.id.clone()],
            }),
        }
    }
    sections
}

/// Open to-dos and projects that have a deadline.
fn deadline_items(snap: &Snapshot) -> impl Iterator<Item = &Task> {
    snap.tasks
        .values()
        .filter(move |t| listable(t) && t.deadline.is_some() && snap.container_is_active(t))
}

/// Everything with a deadline, earliest first: Overdue, then by day for the
/// coming week, then by month.
fn deadlines_view(snap: &Snapshot, today: NaiveDate) -> Vec<Section> {
    let mut items: Vec<&Task> = deadline_items(snap).collect();
    items.sort_by_key(|t| (t.deadline, t.index, t.title.clone()));

    let week_end = today + Duration::days(7);
    let mut sections: Vec<Section> = Vec::new();
    for task in items {
        let day = task.deadline.expect("filtered on deadline");
        let (kind, title) = if day < today {
            (SectionKind::Overdue, "Overdue".to_string())
        } else if day <= week_end {
            let kind = SectionKind::Day(day);
            let title = section_title(&kind, today);
            (kind, title)
        } else {
            let kind = SectionKind::Month { year: day.year(), month: day.month() };
            let title = section_title(&kind, today);
            (kind, title)
        };
        match sections.last_mut() {
            Some(last) if last.kind == kind => last.rows.push(task.id.clone()),
            _ => sections.push(Section { kind, title: Some(title), rows: vec![task.id.clone()] }),
        }
    }
    sections
}

/// Groups items like the Anytime and Someday lists: loose items first, then
/// one section per area and per project, in sidebar order.
fn grouped(snap: &Snapshot, items: Vec<&Task>) -> Vec<Section> {
    let mut loose = Vec::new();
    let mut by_area: std::collections::HashMap<Id, Vec<&Task>> = Default::default();
    let mut by_project: std::collections::HashMap<Id, Vec<&Task>> = Default::default();
    for task in items {
        if task.kind == TaskKind::Todo
            && let Some(p) = snap.effective_project(task)
            && snap.tasks.contains_key(&p)
        {
            by_project.entry(p).or_default().push(task);
        } else if let Some(a) = task.area.clone().filter(|a| snap.areas.contains_key(a)) {
            by_area.entry(a).or_default().push(task);
        } else {
            loose.push(task);
        }
    }
    let by_index = |v: &mut Vec<&Task>| v.sort_by_key(|t| (t.index, t.title.clone()));

    let mut sections = Vec::new();
    by_index(&mut loose);
    sections.push(section(SectionKind::Plain, None, loose));

    let project_section = |p: &Id, by_project: &mut std::collections::HashMap<Id, Vec<&Task>>| {
        by_project.remove(p).map(|mut tasks| {
            tasks.sort_by_key(|t| (t.index, t.title.clone()));
            section(SectionKind::Project(p.clone()), snap.task(p).map(|t| t.title.clone()), tasks)
        })
    };

    for project in snap.projects_by_area.get(&None).into_iter().flatten() {
        sections.extend(project_section(project, &mut by_project));
    }
    for area in &snap.area_order {
        if let Some(mut tasks) = by_area.remove(area) {
            by_index(&mut tasks);
            sections.push(section(SectionKind::Area(area.clone()), Some(snap.areas[area].title.clone()), tasks));
        }
        for project in snap.projects_by_area.get(&Some(area.clone())).into_iter().flatten() {
            sections.extend(project_section(project, &mut by_project));
        }
    }
    // Projects that aren't in the sidebar index (closed or trashed parents).
    let mut rest: Vec<Id> = by_project.keys().cloned().collect();
    rest.sort();
    for p in rest {
        sections.extend(project_section(&p, &mut by_project));
    }
    sections
}

fn anytime_view(snap: &Snapshot, today: NaiveDate) -> Vec<Section> {
    let items = snap
        .tasks
        .values()
        .filter(|t| {
            listable(t)
                && t.start == StartList::Anytime
                && t.scheduled.is_none_or(|d| d <= today)
                && project_is_live(snap, t, today)
        })
        .collect();
    grouped(snap, items)
}

/// A task's project is open, untrashed, not in Someday and not scheduled later.
fn project_is_live(snap: &Snapshot, task: &Task, today: NaiveDate) -> bool {
    if !snap.container_is_active(task) {
        return false;
    }
    let Some(project) = snap.effective_project(task).and_then(|p| snap.tasks.get(&p)) else {
        return true;
    };
    project.start != StartList::Someday && project.scheduled.is_none_or(|d| d <= today)
}

fn someday_view(snap: &Snapshot) -> Vec<Section> {
    let items = snap
        .tasks
        .values()
        .filter(|t| {
            listable(t)
                && t.start == StartList::Someday
                && t.scheduled.is_none()
                && snap.container_is_active(t)
                // A task inside a Someday project is shown via its project.
                && snap
                    .effective_project(t)
                    .and_then(|p| snap.tasks.get(&p))
                    .is_none_or(|p| p.start != StartList::Someday)
        })
        .collect();
    grouped(snap, items)
}

fn logbook_view(snap: &Snapshot, today: NaiveDate) -> Vec<Section> {
    let mut items: Vec<&Task> = snap
        .tasks
        .values()
        .filter(|t| {
            t.status.is_closed() && !t.trashed && t.kind != TaskKind::Heading && t.stopped.is_some() && !t.is_blank()
        })
        .collect();
    items.sort_by_key(|t| (Reverse(t.stopped), Reverse(t.index)));

    let week_start = today - Duration::days(6);
    let mut sections: Vec<Section> = Vec::new();
    for task in items {
        let day = task.stopped.expect("filtered").with_timezone(&Local).date_naive();
        let kind = if day >= week_start {
            SectionKind::Day(day)
        } else {
            SectionKind::Month { year: day.year(), month: day.month() }
        };
        match sections.last_mut() {
            Some(last) if last.kind == kind => last.rows.push(task.id.clone()),
            _ => sections.push(Section {
                title: Some(section_title(&kind, today)),
                kind,
                rows: vec![task.id.clone()],
            }),
        }
    }
    sections
}

fn trash_view(snap: &Snapshot) -> Vec<Section> {
    let mut items: Vec<&Task> = snap
        .tasks
        .values()
        .filter(|t| {
            t.trashed
                && t.kind != TaskKind::Heading
                && !t.is_template()
                && !t.is_blank()
                // Items inside a trashed project are shown as part of the project.
                && snap
                    .effective_project(t)
                    .and_then(|p| snap.tasks.get(&p))
                    .is_none_or(|p| !p.trashed)
        })
        .collect();
    items.sort_by_key(|t| (Reverse(t.modified), t.index));
    plain(items)
}

fn project_view(snap: &Snapshot, project: &Id) -> Vec<Section> {
    let in_project = |t: &&Task| {
        t.kind == TaskKind::Todo
            && t.is_open()
            && !t.trashed
            && !t.is_template()
            && !t.is_blank()
            && snap.effective_project(t).as_ref() == Some(project)
    };
    // Inside a Someday project everything is someday, so nothing is set aside.
    let project_is_someday = snap.task(project).is_some_and(Task::in_someday);
    let (someday, tasks): (Vec<&Task>, Vec<&Task>) = snap
        .tasks
        .values()
        .filter(in_project)
        .partition(|t| !project_is_someday && t.in_someday());

    let mut headings: Vec<&Task> = snap
        .tasks
        .values()
        .filter(|t| t.kind == TaskKind::Heading && !t.trashed && t.project.as_ref() == Some(project))
        .collect();
    headings.sort_by_key(|h| (h.index, h.title.clone()));

    let mut loose = Vec::new();
    let mut by_heading: std::collections::HashMap<Id, Vec<&Task>> = Default::default();
    for task in tasks {
        match &task.heading {
            Some(h) if headings.iter().any(|x| &x.id == h) => by_heading.entry(h.clone()).or_default().push(task),
            _ => loose.push(task),
        }
    }
    loose.sort_by_key(|t| (t.index, t.title.clone()));
    let mut sections = vec![section(SectionKind::Plain, None, loose)];
    for heading in headings {
        let mut tasks = by_heading.remove(&heading.id).unwrap_or_default();
        tasks.sort_by_key(|t| (t.index, t.title.clone()));
        sections.push(section(SectionKind::Heading(heading.id.clone()), Some(heading.title.clone()), tasks));
    }
    sections.push(someday_section(someday));
    sections
}

fn someday_section(mut items: Vec<&Task>) -> Section {
    // Projects first, then to-dos, each in their own order.
    items.sort_by_key(|t| (t.kind != TaskKind::Project, t.index, t.title.clone()));
    section(SectionKind::Someday, Some("Someday".into()), items)
}

fn area_view(snap: &Snapshot, area: &Id) -> Vec<Section> {
    let (someday_projects, projects): (Vec<&Task>, Vec<&Task>) = snap
        .projects_by_area
        .get(&Some(area.clone()))
        .into_iter()
        .flatten()
        .filter_map(|p| snap.tasks.get(p))
        .partition(|p| p.in_someday());
    let (someday_tasks, mut tasks): (Vec<&Task>, Vec<&Task>) = snap
        .tasks
        .values()
        .filter(|t| {
            listable(t)
                && t.kind == TaskKind::Todo
                && t.area.as_ref() == Some(area)
                && snap.effective_project(t).is_none()
        })
        .partition(|t| t.in_someday());
    tasks.sort_by_key(|t| (t.index, t.title.clone()));
    let someday = someday_projects.into_iter().chain(someday_tasks).collect();
    vec![
        section(SectionKind::Projects, None, projects),
        section(SectionKind::Plain, None, tasks),
        someday_section(someday),
    ]
}

/// True when a task is someday itself or sits in a Someday project.
fn parked(snap: &Snapshot, task: &Task) -> bool {
    task.in_someday()
        || snap
            .effective_project(task)
            .and_then(|p| snap.tasks.get(&p))
            .is_some_and(Task::in_someday)
}

fn tag_view(snap: &Snapshot, tag: &Id) -> Vec<Section> {
    // A tag also matches its child tags.
    let matches = |id: &Id| {
        let mut cur = snap.tags.get(id);
        let mut depth = 0;
        while let Some(t) = cur {
            if &t.id == tag {
                return true;
            }
            depth += 1;
            if depth > 16 {
                break;
            }
            cur = t.parent.as_ref().and_then(|p| snap.tags.get(p));
        }
        false
    };
    let (someday, active): (Vec<&Task>, Vec<&Task>) = snap
        .tasks
        .values()
        .filter(|t| listable(t) && snap.container_is_active(t) && t.tags.iter().any(matches))
        .partition(|t| parked(snap, t));
    let mut sections = plain(sorted(active, |t| t.index));
    sections.push(someday_section(someday));
    sections
}

fn search_view(snap: &Snapshot, query: &str) -> Vec<Section> {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let hit = |t: &&Task| {
        !t.trashed
            && t.kind != TaskKind::Heading
            && !t.is_template()
            && (t.title.to_lowercase().contains(&needle)
                || t.notes.as_deref().is_some_and(|n| n.to_lowercase().contains(&needle))
                || t.checklist.iter().any(|c| c.title.to_lowercase().contains(&needle)))
    };
    let (open, closed): (Vec<&Task>, Vec<&Task>) =
        snap.tasks.values().filter(hit).partition(|t| t.status == Status::Open);
    let mut open = open;
    open.sort_by_key(|t| (t.kind != TaskKind::Project, t.title.to_lowercase()));
    let mut closed = closed;
    closed.sort_by_key(|t| Reverse(t.stopped));
    vec![
        section(SectionKind::Plain, None, open),
        section(SectionKind::Plain, Some("Completed".into()), closed),
    ]
}

fn sorted<'a, K: Ord>(items: impl IntoIterator<Item = &'a Task>, key: impl Fn(&Task) -> K) -> Vec<&'a Task> {
    let mut v: Vec<&Task> = items.into_iter().collect();
    v.sort_by_key(|t| key(t));
    v
}

fn plain(items: Vec<&Task>) -> Vec<Section> {
    vec![section(SectionKind::Plain, None, items)]
}

fn section(kind: SectionKind, title: Option<String>, items: Vec<&Task>) -> Section {
    Section { kind, title, rows: items.into_iter().map(|t| t.id.clone()).collect() }
}

pub fn section_title(kind: &SectionKind, today: NaiveDate) -> String {
    match kind {
        SectionKind::Day(d) => {
            let delta = (*d - today).num_days();
            match delta {
                0 => "Today".into(),
                1 => "Tomorrow".into(),
                -1 => "Yesterday".into(),
                _ => d.format("%A, %B %-d").to_string(),
            }
        }
        SectionKind::Month { year, month } => {
            let first = NaiveDate::from_ymd_opt(*year, *month, 1).expect("valid month");
            if *year == today.year() { first.format("%B").to_string() } else { first.format("%B %Y").to_string() }
        }
        SectionKind::Evening => "This Evening".into(),
        SectionKind::Overdue => "Overdue".into(),
        _ => String::new(),
    }
}

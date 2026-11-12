//! Main window: sidebar, list pane with inline task detail, search, login.
//!
//! Editing (complete, reopen, add) is off until turned on in the gear menu.

use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    sync::Arc,
};

use chrono::{Datelike, Local, NaiveDate};
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _, TitleBar,
        button::{Button, ButtonVariants as _},
        menu::DropdownMenu as _,
        text::TextView,
        h_flex,
        input::{Input, InputEvent, InputState},
        v_flex,
    },
    prelude::FluentBuilder as _,
    *,
};
use things_core::{
    Id, Snapshot, Task, ViewId, ViewModel,
    model::{Repeat, Status, TaskKind},
    mutations::{Mutation, NewTodo, Placement},
    reminders,
    sync::Phase,
    views::{self, Counts, SectionKind},
};

use gpui_kit::base::SelectableText;

use crate::app_state::AppState;

actions!(
    things,
    [
        SelectNext,
        SelectPrev,
        ToggleExpand,
        Collapse,
        FocusSearch,
        SyncNow,
        SignOut,
        AddTodo,
        Undo,
        ToggleEditing,
        ShowInbox,
        ShowToday,
        ShowUpcoming,
        ShowAnytime,
        ShowSomeday,
        ShowLogbook,
        ShowTrash,
        ShowDeadlines,
    ]
);

const CONTEXT: &str = "ThingsMain";

/// Horizontal room inside each list row, so an expanded card's shadow isn't clipped.
const ROW_GUTTER: Pixels = px(10.);
/// Horizontal padding inside a task row and card.
const CARD_PAD: Pixels = px(12.);
/// Space between the checkbox and the title.
const CARD_GAP: Pixels = px(12.);
/// Where the title text starts, so card content can line up with it.
const TITLE_INSET: Pixels = px(12. + 16. + 12.);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("down", SelectNext, Some(CONTEXT)),
        KeyBinding::new("up", SelectPrev, Some(CONTEXT)),
        KeyBinding::new("enter", ToggleExpand, Some(CONTEXT)),
        KeyBinding::new("space", ToggleExpand, Some(CONTEXT)),
        KeyBinding::new("escape", Collapse, Some(CONTEXT)),
        KeyBinding::new("ctrl-f", FocusSearch, Some(CONTEXT)),
        KeyBinding::new("f5", SyncNow, Some(CONTEXT)),
        KeyBinding::new("ctrl-r", SyncNow, Some(CONTEXT)),
        KeyBinding::new("ctrl-n", AddTodo, Some(CONTEXT)),
        KeyBinding::new("ctrl-z", Undo, Some(CONTEXT)),
        KeyBinding::new("ctrl-1", ShowInbox, Some(CONTEXT)),
        KeyBinding::new("ctrl-2", ShowToday, Some(CONTEXT)),
        KeyBinding::new("ctrl-3", ShowUpcoming, Some(CONTEXT)),
        KeyBinding::new("ctrl-4", ShowAnytime, Some(CONTEXT)),
        KeyBinding::new("ctrl-5", ShowSomeday, Some(CONTEXT)),
        KeyBinding::new("ctrl-6", ShowLogbook, Some(CONTEXT)),
        KeyBinding::new("ctrl-7", ShowTrash, Some(CONTEXT)),
        KeyBinding::new("ctrl-8", ShowDeadlines, Some(CONTEXT)),
    ]);
}

// Accent colors for the built-in lists (our own palette).
fn accent(view: &ViewId) -> Hsla {
    match view {
        ViewId::Inbox => rgb(0x2F80ED).into(),
        ViewId::Today => rgb(0xF2B705).into(),
        ViewId::Upcoming => rgb(0xE5484D).into(),
        ViewId::Anytime => rgb(0x1FA391).into(),
        ViewId::Someday => rgb(0xC2A26B).into(),
        ViewId::Deadlines => rgb(0xE5484D).into(),
        ViewId::Logbook => rgb(0x30A46C).into(),
        ViewId::Trash => rgb(0x8B8D98).into(),
        ViewId::Project(_) => rgb(0x2F80ED).into(),
        ViewId::Area(_) => rgb(0x1FA391).into(),
        ViewId::Tag(_) => rgb(0x8B8D98).into(),
        ViewId::Search(_) => rgb(0x8B8D98).into(),
    }
}

fn deadline_color() -> Hsla {
    rgb(0xE5484D).into()
}

fn evening_color() -> Hsla {
    rgb(0x5B6CD8).into()
}

/// The icon element for a list; Deadlines uses our own flag drawing.
fn view_icon_el(view: &ViewId) -> Icon {
    match view {
        ViewId::Deadlines => Icon::empty().path(crate::assets::DEADLINE_FLAG),
        other => Icon::new(view_icon(other)),
    }
}

fn view_icon(view: &ViewId) -> IconName {
    match view {
        ViewId::Inbox => IconName::Inbox,
        ViewId::Today => IconName::Star,
        ViewId::Upcoming => IconName::CalendarDays,
        ViewId::Anytime => IconName::Layers,
        ViewId::Someday => IconName::Archive,
        ViewId::Deadlines => IconName::Flag,
        ViewId::Logbook => IconName::BookCheck,
        ViewId::Trash => IconName::Trash,
        ViewId::Project(_) => IconName::CircleDashed,
        ViewId::Area(_) => IconName::Box,
        ViewId::Tag(_) => IconName::Tag,
        ViewId::Search(_) => IconName::Search,
    }
}

#[derive(Clone)]
enum Row {
    /// A section title: day groups, project/area groups, headings.
    Header { title: SharedString, kind: SectionKind },
    /// "Show N Someday items": Someday items are hidden until clicked.
    SomedayToggle { count: usize },
    Task(Id),
}

pub struct MainView {
    state: Entity<AppState>,
    route: ViewId,
    /// Route to return to when search is cleared.
    route_before_search: ViewId,
    view_model: Option<ViewModel>,
    rows: Vec<Row>,
    list: ListState,
    selected: Option<Id>,
    expanded: Option<Id>,
    counts: Counts,
    collapsed_areas: HashSet<Id>,
    /// Someday items shown on the current page; resets when the page changes.
    show_someday: bool,
    built_from: Option<(usize, NaiveDate)>,
    focus: FocusHandle,
    search: Entity<InputState>,
    email: Entity<InputState>,
    password: Entity<InputState>,
    /// To-dos shown as completed while their completion is pending.
    completing: HashSet<Id>,
    /// Short delay before a completion is sent, so a second click can cancel it.
    complete_timers: HashMap<Id, gpui_kit::Task<()>>,
    /// The inline "New To-Do" field, while open.
    new_todo: Option<(Entity<InputState>, Subscription)>,
    /// Clears the toast a few seconds after it appears.
    notice_timer: Option<(crate::app_state::Notice, gpui_kit::Task<()>)>,
    _subscriptions: Vec<Subscription>,
}

impl MainView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let email = cx.new(|cx| InputState::new(window, cx).placeholder("Email"));
        let password = cx.new(|cx| InputState::new(window, cx).placeholder("Password").masked(true));

        let subscriptions = vec![
            cx.observe(&state, |this, state, cx| {
                this.rebuild(false, cx);
                this.settle_completing(cx);
                this.schedule_notice_dismiss(cx);
                if let Some(task) = state.update(cx, |s, _| s.focus_request.take()) {
                    this.focus_task(task, cx);
                }
                cx.notify();
            }),
            cx.subscribe_in(&search, window, |this, input, event: &InputEvent, window, cx| match event {
                InputEvent::Change => {
                    let query = input.read(cx).value().trim().to_string();
                    this.set_search(query, cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.focus.focus(window, cx);
                    if this.selected.is_none() {
                        this.select_first(cx);
                    }
                }
                _ => {}
            }),
            cx.subscribe_in(&password, window, |this, _, event: &InputEvent, _, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.submit_login(cx);
                }
            }),
            cx.subscribe_in(&email, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.password.focus_handle(cx).focus(window, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.state.read(cx).set_cadence(things_core::sync::Cadence::Foreground);
                }
            }),
        ];

        let mut view = MainView {
            state,
            route: ViewId::Today,
            route_before_search: ViewId::Today,
            view_model: None,
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            selected: None,
            expanded: None,
            counts: Counts::default(),
            collapsed_areas: HashSet::new(),
            show_someday: false,
            built_from: None,
            focus: cx.focus_handle(),
            search,
            email,
            password,
            completing: HashSet::new(),
            complete_timers: HashMap::new(),
            new_todo: None,
            notice_timer: None,
            _subscriptions: subscriptions,
        };
        view.rebuild(true, cx);
        view.focus.focus(window, cx);
        view
    }

    fn snapshot(&self, cx: &App) -> Arc<Snapshot> {
        self.state.read(cx).snapshot.clone()
    }

    // --- Editing -----------------------------------------------------------

    /// Checkbox click. Completing waits briefly (a second click cancels, as
    /// in Things); reopening a completed to-do is immediate.
    fn toggle_check(&mut self, id: Id, cx: &mut Context<Self>) {
        let snap = self.snapshot(cx);
        let Some(task) = snap.task(&id) else { return };
        if !self.state.read(cx).settings.editing {
            self.state.update(cx, |s, cx| {
                s.notify_user("Turn on \"Allow editing\" in the ⚙ menu to complete to-dos.", true, cx)
            });
            return;
        }
        if let Some(reason) = things_core::mutations::status_change_blocked(&snap, task) {
            self.state.update(cx, |s, cx| s.notify_user(reason, true, cx));
            return;
        }
        if self.complete_timers.remove(&id).is_some() {
            self.completing.remove(&id);
            cx.notify();
            return;
        }
        if task.status.is_closed() {
            self.state.update(cx, |s, cx| s.write(Mutation::Reopen(id), cx));
            return;
        }
        self.completing.insert(id.clone());
        let timer_id = id.clone();
        let timer = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(900)).await;
            let _ = this.update(cx, |this, cx| {
                if this.complete_timers.remove(&timer_id).is_some() {
                    this.state.update(cx, |s, cx| s.write(Mutation::Complete(timer_id.clone()), cx));
                }
            });
        });
        self.complete_timers.insert(id, timer);
        cx.notify();
    }

    /// Forgets "completing" marks once the edit has finished one way or the other.
    fn settle_completing(&mut self, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let in_flight = state.writes_in_flight > 0;
        let snap = state.snapshot.clone();
        let timers = &self.complete_timers;
        self.completing
            .retain(|id| timers.contains_key(id) || (in_flight && snap.task(id).is_some_and(|t| t.is_open())));
    }

    fn schedule_notice_dismiss(&mut self, cx: &mut Context<Self>) {
        let Some(notice) = self.state.read(cx).notice.clone() else {
            self.notice_timer = None;
            return;
        };
        if self.notice_timer.as_ref().is_some_and(|(n, _)| *n == notice) {
            return;
        }
        let key = notice.clone();
        let secs = if notice.undo || notice.error { 6 } else { 3 };
        let task = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(secs)).await;
            let _ = this.update(cx, |this, cx| {
                this.state.update(cx, |s, cx| {
                    if s.notice.as_ref() == Some(&key) {
                        s.notice = None;
                        cx.notify();
                    }
                })
            });
        });
        self.notice_timer = Some((notice, task));
    }

    /// Where a to-do added from the current page goes.
    fn placement(&self) -> Placement {
        match &self.route {
            ViewId::Today => Placement::Today,
            ViewId::Anytime => Placement::Anytime,
            ViewId::Someday => Placement::Someday,
            ViewId::Project(id) => Placement::Project(id.clone()),
            ViewId::Area(id) => Placement::Area(id.clone()),
            _ => Placement::Inbox,
        }
    }

    fn start_new_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.state.read(cx).settings.editing {
            self.state.update(cx, |s, cx| {
                s.notify_user("Turn on \"Allow editing\" in the ⚙ menu to add to-dos.", true, cx)
            });
            return;
        }
        if let Some((input, _)) = &self.new_todo {
            input.focus_handle(cx).focus(window, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("New To-Do"));
        let sub = cx.subscribe_in(&input, window, |this, input, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter { .. } => {
                let title = input.read(cx).value().trim().to_string();
                if !title.is_empty() {
                    let placement = this.placement();
                    this.state.update(cx, |s, cx| {
                        s.write(Mutation::Create(NewTodo { title, notes: None, placement }), cx)
                    });
                }
                this.close_new_todo(window, cx);
            }
            InputEvent::Blur if input.read(cx).value().trim().is_empty() => {
                this.close_new_todo(window, cx);
            }
            _ => {}
        });
        input.focus_handle(cx).focus(window, cx);
        self.new_todo = Some((input, sub));
        self.set_expanded(None);
        self.list.scroll_to(ListOffset::default());
        cx.notify();
    }

    fn close_new_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.new_todo.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// Recomputes the current list. `route_changed` resets the scroll position.
    fn rebuild(&mut self, route_changed: bool, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let snap = state.snapshot.clone();
        let today = state.today;
        let key = (Arc::as_ptr(&snap) as usize, today);
        if !route_changed && self.built_from == Some(key) {
            return;
        }
        self.built_from = Some(key);

        // A project/area/tag that disappeared sends you back to Today.
        let gone = match &self.route {
            ViewId::Project(id) => snap.task(id).is_none_or(|t| t.trashed && !snap.tasks.is_empty()),
            ViewId::Area(id) => !snap.areas.contains_key(id) && !snap.tasks.is_empty(),
            ViewId::Tag(id) => !snap.tags.contains_key(id) && !snap.tasks.is_empty(),
            _ => false,
        };
        let route_changed = if gone {
            self.route = ViewId::Today;
            true
        } else {
            route_changed
        };

        let vm = views::view(&snap, &self.route, today);
        let mut rows = Vec::with_capacity(vm.row_count() + vm.sections.len());
        if route_changed {
            self.show_someday = false;
        }
        for section in &vm.sections {
            if section.kind == SectionKind::Someday {
                rows.push(Row::SomedayToggle { count: section.rows.len() });
                if self.show_someday {
                    rows.extend(section.rows.iter().cloned().map(Row::Task));
                }
                continue;
            }
            if let Some(title) = section.title.clone().filter(|t| !t.is_empty()) {
                rows.push(Row::Header { title: title.into(), kind: section.kind.clone() });
            }
            rows.extend(section.rows.iter().cloned().map(Row::Task));
        }
        self.counts = views::counts(&snap, today);

        let old_len = self.rows.len();
        self.rows = rows;
        self.view_model = Some(vm);
        if route_changed {
            self.list.reset(self.rows.len());
            self.selected = None;
            self.expanded = None;
        } else {
            self.list.splice(0..old_len, self.rows.len());
            let present = |id: &Option<Id>| {
                id.as_ref().is_some_and(|id| self.rows.iter().any(|r| matches!(r, Row::Task(t) if t == id)))
            };
            if !present(&self.selected) {
                self.selected = None;
            }
            if !present(&self.expanded) {
                self.expanded = None;
            }
        }
    }

    fn navigate(&mut self, route: ViewId, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(route, ViewId::Search(_)) && !self.search.read(cx).value().is_empty() {
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.route = route;
        self.rebuild(true, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn set_search(&mut self, query: String, cx: &mut Context<Self>) {
        if query.is_empty() {
            if matches!(self.route, ViewId::Search(_)) {
                self.route = self.route_before_search.clone();
                self.rebuild(true, cx);
            }
        } else {
            if !matches!(self.route, ViewId::Search(_)) {
                self.route_before_search = self.route.clone();
            }
            self.route = ViewId::Search(query);
            self.rebuild(true, cx);
        }
        cx.notify();
    }

    fn task_rows(&self) -> impl Iterator<Item = (usize, &Id)> {
        self.rows.iter().enumerate().filter_map(|(i, r)| match r {
            Row::Task(id) => Some((i, id)),
            Row::Header { .. } | Row::SomedayToggle { .. } => None,
        })
    }

    fn row_index(&self, id: &Id) -> Option<usize> {
        self.task_rows().find(|(_, t)| *t == id).map(|(i, _)| i)
    }

    fn select_first(&mut self, cx: &mut Context<Self>) {
        let first = self.task_rows().next().map(|(ix, id)| (ix, id.clone()));
        if let Some((ix, id)) = first {
            self.selected = Some(id);
            self.list.scroll_to_reveal_item(ix);
        }
        cx.notify();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let ids: Vec<(usize, Id)> = self.task_rows().map(|(i, id)| (i, id.clone())).collect();
        if ids.is_empty() {
            return;
        }
        let current = self.selected.as_ref().and_then(|s| ids.iter().position(|(_, id)| id == s));
        let next = match current {
            None => {
                if delta >= 0 {
                    0
                } else {
                    ids.len() - 1
                }
            }
            Some(i) => (i as isize + delta).clamp(0, ids.len() as isize - 1) as usize,
        };
        let (row, id) = ids[next].clone();
        if self.expanded.is_some() && self.expanded.as_ref() != Some(&id) {
            self.set_expanded(None);
        }
        self.selected = Some(id);
        self.list.scroll_to_reveal_item(row);
        cx.notify();
    }

    fn set_expanded(&mut self, id: Option<Id>) {
        let mut touched: Vec<usize> = Vec::new();
        if let Some(old) = self.expanded.as_ref().and_then(|e| self.row_index(e)) {
            touched.push(old);
        }
        self.expanded = id;
        if let Some(new) = self.expanded.as_ref().and_then(|e| self.row_index(e)) {
            touched.push(new);
        }
        for ix in touched {
            self.list.remeasure_items(ix..ix + 1);
        }
    }

    /// True while one of the text fields has focus.
    fn typing(&self, window: &Window, cx: &App) -> bool {
        [&self.search, &self.email, &self.password]
            .into_iter()
            .chain(self.new_todo.as_ref().map(|(input, _)| input))
            .any(|input| input.focus_handle(cx).is_focused(window))
    }

    fn toggle_expand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Space is bound to this for the list; in a text field it must type a
        // space. Propagating leaves the key unhandled, so the field gets it.
        if self.typing(window, cx) {
            cx.propagate();
            return;
        }
        let Some(selected) = self.selected.clone() else {
            self.select_first(cx);
            return;
        };
        // Enter on a project opens it (and leaves search).
        let snap = self.snapshot(cx);
        if let Some(task) = snap.task(&selected)
            && task.kind == TaskKind::Project
            && self.route != ViewId::Project(selected.clone())
        {
            self.navigate(ViewId::Project(selected), window, cx);
            return;
        }
        if self.expanded.as_ref() == Some(&selected) {
            self.set_expanded(None);
        } else {
            self.set_expanded(Some(selected.clone()));
            if let Some(ix) = self.row_index(&selected) {
                self.list.scroll_to_reveal_item(ix);
            }
        }
        cx.notify();
    }

    /// Opens the list that best shows `id`, then selects and expands it.
    fn focus_task(&mut self, id: Id, cx: &mut Context<Self>) {
        let snap = self.snapshot(cx);
        let today = self.state.read(cx).today;
        let Some(task) = snap.task(&id) else { return };
        self.route = if task.is_due_today(today) {
            ViewId::Today
        } else if let Some(project) = snap.effective_project(task) {
            ViewId::Project(project)
        } else if task.scheduled.is_some_and(|d| d > today) {
            ViewId::Upcoming
        } else {
            ViewId::Anytime
        };
        self.rebuild(true, cx);
        if let Some(ix) = self.row_index(&id) {
            self.selected = Some(id.clone());
            self.set_expanded(Some(id));
            self.list.scroll_to_reveal_item(ix);
        }
    }

    fn submit_login(&mut self, cx: &mut Context<Self>) {
        let email = self.email.read(cx).value().to_string();
        let password = self.password.read(cx).value().to_string();
        self.state.update(cx, |s, cx| s.login(email, password, cx));
    }

    fn on_row_click(&mut self, id: Id, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let snap = self.snapshot(cx);
        let is_project = snap.task(&id).is_some_and(|t| t.kind == TaskKind::Project);
        if is_project && self.route != ViewId::Project(id.clone()) {
            self.navigate(ViewId::Project(id), window, cx);
            return;
        }
        // Clicks inside an open card (notes, checklist) keep it open.
        if self.expanded.as_ref() == Some(&id) {
            return;
        }
        let was_selected = self.selected.as_ref() == Some(&id);
        self.selected = Some(id.clone());
        if event.click_count() >= 2 || was_selected {
            if self.expanded.as_ref() == Some(&id) {
                self.set_expanded(None);
            } else {
                self.set_expanded(Some(id));
            }
        } else if self.expanded.is_some() && self.expanded.as_ref() != Some(&id) {
            self.set_expanded(None);
        }
        cx.notify();
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let signed_in = self.state.read(cx).is_signed_in();

        let body = if signed_in {
            h_flex()
                .flex_1()
                .min_h_0()
                .child(self.render_sidebar(window, cx))
                .child(self.render_main(window, cx))
                .into_any_element()
        } else {
            self.render_login(cx).into_any_element()
        };

        v_flex()
            .size_full()
            .text_color(theme.foreground)
            .font_family(".SystemUIFont")
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrev, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &ToggleExpand, window, cx| this.toggle_expand(window, cx)))
            .on_action(cx.listener(|this, _: &AddTodo, window, cx| this.start_new_todo(window, cx)))
            .on_action(cx.listener(|this, _: &Undo, _, cx| this.state.update(cx, |s, cx| s.undo(cx))))
            .on_action(cx.listener(|this, _: &ToggleEditing, _, cx| {
                this.state.update(cx, |s, cx| {
                    let on = !s.settings.editing;
                    s.set_editing(on, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &Collapse, window, cx| {
                if this.new_todo.is_some() {
                    this.close_new_todo(window, cx);
                } else if this.expanded.is_some() {
                    this.set_expanded(None);
                } else if matches!(this.route, ViewId::Search(_)) {
                    this.search.update(cx, |s, cx| s.set_value("", window, cx));
                    this.set_search(String::new(), cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FocusSearch, window, cx| {
                this.search.focus_handle(cx).focus(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SyncNow, _, cx| this.state.read(cx).sync_now()))
            .on_action(cx.listener(|this, _: &SignOut, _, cx| this.state.update(cx, |s, cx| s.sign_out(cx))))
            .on_action(cx.listener(|this, _: &ShowInbox, w, cx| this.navigate(ViewId::Inbox, w, cx)))
            .on_action(cx.listener(|this, _: &ShowToday, w, cx| this.navigate(ViewId::Today, w, cx)))
            .on_action(cx.listener(|this, _: &ShowUpcoming, w, cx| this.navigate(ViewId::Upcoming, w, cx)))
            .on_action(cx.listener(|this, _: &ShowAnytime, w, cx| this.navigate(ViewId::Anytime, w, cx)))
            .on_action(cx.listener(|this, _: &ShowSomeday, w, cx| this.navigate(ViewId::Someday, w, cx)))
            .on_action(cx.listener(|this, _: &ShowLogbook, w, cx| this.navigate(ViewId::Logbook, w, cx)))
            .on_action(cx.listener(|this, _: &ShowTrash, w, cx| this.navigate(ViewId::Trash, w, cx)))
            .on_action(cx.listener(|this, _: &ShowDeadlines, w, cx| this.navigate(ViewId::Deadlines, w, cx)))
            .child(
                TitleBar::new().child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(Icon::new(IconName::CircleCheck).size(px(14.)).text_color(accent(&ViewId::Inbox)))
                        .child(div().text_sm().child("Things")),
                ),
            )
            .child(body)
    }
}

// ---------------------------------------------------------------------------
// Sidebar

impl MainView {
    fn render_sidebar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let snap = self.snapshot(cx);
        let counts = self.counts;

        let mut items: Vec<AnyElement> = Vec::new();
        items.push(div().px_1().pb_2().child(Input::new(&self.search).small().cleanable(true)).into_any_element());

        let fixed_count = |v: &ViewId| -> Option<(usize, bool)> {
            match v {
                ViewId::Inbox if counts.inbox > 0 => Some((counts.inbox, false)),
                ViewId::Today if counts.today > 0 => Some((counts.today, counts.today_due > 0)),
                ViewId::Deadlines if counts.deadlines_due > 0 => Some((counts.deadlines_due, true)),
                _ => None,
            }
        };
        for (i, v) in ViewId::fixed().into_iter().enumerate() {
            if i == 1 || i == 6 {
                items.push(div().h(px(10.)).into_any_element());
            }
            let count = fixed_count(&v);
            let title: SharedString = match &v {
                ViewId::Inbox => "Inbox".into(),
                ViewId::Today => "Today".into(),
                ViewId::Upcoming => "Upcoming".into(),
                ViewId::Anytime => "Anytime".into(),
                ViewId::Someday => "Someday".into(),
                ViewId::Deadlines => "Deadlines".into(),
                ViewId::Logbook => "Logbook".into(),
                _ => "Trash".into(),
            };
            items.push(
                self.sidebar_item(("fixed", i), view_icon_el(&v).text_color(accent(&v)), title, v, count, cx)
                    .into_any_element(),
            );
        }

        // Projects without an area, then areas with their projects.
        items.push(div().h(px(14.)).into_any_element());
        for p in snap.projects_by_area.get(&None).into_iter().flatten().filter(|p| !snap.tasks[*p].in_someday()) {
            items.push(self.project_item(&snap, p, false, cx).into_any_element());
        }
        for area_id in &snap.area_order {
            let area = &snap.areas[area_id];
            let collapsed = self.collapsed_areas.contains(area_id);
            let toggle_id = area_id.clone();
            let chevron = div()
                .id(SharedString::from(format!("toggle-{area_id}")))
                .p(px(2.))
                .rounded_sm()
                .hover(|s| s.bg(theme.sidebar_accent))
                .child(
                    Icon::new(if collapsed { IconName::ChevronRight } else { IconName::ChevronDown })
                        .size(px(12.))
                        .text_color(theme.muted_foreground),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.collapsed_areas.remove(&toggle_id) {
                        this.collapsed_areas.insert(toggle_id.clone());
                    }
                    cx.notify();
                }));
            items.push(div().h(px(8.)).into_any_element());
            let route = ViewId::Area(area_id.clone());
            let selected = self.route == route;
            items.push(
                h_flex()
                    .id(SharedString::from(format!("area-{area_id}")))
                    .gap_2()
                    .px_2()
                    .py(px(5.))
                    .rounded_md()
                    .when(selected, |s| s.bg(theme.sidebar_accent))
                    .hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
                    .child(Icon::new(IconName::Box).size(px(16.)).text_color(theme.muted_foreground))
                    .child(div().flex_1().truncate().text_sm().font_weight(FontWeight::SEMIBOLD).child(area.title.clone()))
                    .child(chevron)
                    .on_click(cx.listener(move |this, _, window, cx| this.navigate(route.clone(), window, cx)))
                    .into_any_element(),
            );
            if !collapsed {
                for p in snap.projects_by_area.get(&Some(area_id.clone())).into_iter().flatten().filter(|p| !snap.tasks[*p].in_someday()) {
                    items.push(self.project_item(&snap, p, true, cx).into_any_element());
                }
            }
        }

        if !snap.tag_order.is_empty() {
            items.push(
                div()
                    .pt_4()
                    .pb_1()
                    .px_2()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child("TAGS")
                    .into_any_element(),
            );
            let mut wrap = h_flex().flex_wrap().gap_1().px_2();
            for tag_id in &snap.tag_order {
                let tag = &snap.tags[tag_id];
                let route = ViewId::Tag(tag_id.clone());
                let selected = self.route == route;
                wrap = wrap.child(
                    div()
                        .id(SharedString::from(format!("tag-{tag_id}")))
                        .px_2()
                        .py(px(1.))
                        .rounded_full()
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .when(selected, |s| s.bg(theme.sidebar_accent))
                        .hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
                        .child(tag.title.clone())
                        .on_click(cx.listener(move |this, _, window, cx| this.navigate(route.clone(), window, cx))),
                );
            }
            items.push(wrap.into_any_element());
        }

        v_flex()
            .w(px(250.))
            .h_full()
            .flex_shrink_0()
            .border_r_1()
            .border_color(theme.sidebar_border)
            .bg(theme.sidebar.opacity(0.55))
            .child(
                div()
                    .id("sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_2()
                    .pt_2()
                    .pb_4()
                    .children(items),
            )
            .child(self.render_status(cx))
    }

    fn sidebar_item(
        &self,
        id: impl Into<ElementId>,
        icon: Icon,
        title: SharedString,
        route: ViewId,
        count: Option<(usize, bool)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let selected = self.route == route;
        h_flex()
            .id(id)
            .gap_2()
            .px_2()
            .py(px(5.))
            .rounded_md()
            .when(selected, |s| s.bg(theme.sidebar_accent))
            .hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
            .child(icon.size(px(16.)))
            .child(div().flex_1().truncate().text_sm().child(title))
            .when_some(count, |s, (n, due)| {
                s.child(if due {
                    div()
                        .px(px(6.))
                        .rounded_full()
                        .bg(deadline_color())
                        .text_color(white())
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(n.to_string())
                } else {
                    div().text_xs().text_color(theme.muted_foreground).child(n.to_string())
                })
            })
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(route.clone(), window, cx)))
    }

    fn project_item(&self, snap: &Snapshot, id: &Id, indent: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let task = &snap.tasks[id];
        let progress = snap.project_progress.get(id).copied().unwrap_or_default();
        let route = ViewId::Project(id.clone());
        let selected = self.route == route;
        h_flex()
            .id(SharedString::from(format!("project-{id}")))
            .gap_2()
            .pr_2()
            .pl(if indent { px(14.) } else { px(8.) })
            .py(px(4.))
            .rounded_md()
            .when(selected, |s| s.bg(theme.sidebar_accent))
            .hover(|s| s.bg(theme.sidebar_accent.opacity(0.6)))
            .child(progress_ring(progress.done, progress.total, px(14.), accent(&route), theme.muted_foreground))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_sm()
                    .child(if task.title.is_empty() { "New Project".to_string() } else { task.title.clone() }),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.navigate(route.clone(), window, cx)))
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let (icon, text, color): (IconName, String, Hsla) = match &state.status.phase {
            Phase::Syncing { fetched, initial: true } => {
                (IconName::RefreshCw, format!("Downloading history… {fetched}"), theme.muted_foreground)
            }
            Phase::Syncing { .. } => (IconName::RefreshCw, "Syncing…".into(), theme.muted_foreground),
            Phase::Offline => (IconName::CloudOff, "Offline, will retry".into(), theme.warning),
            Phase::AuthFailed => (IconName::CloudOff, "Sign in again".into(), theme.danger),
            Phase::Idle => match state.status.last_success {
                Some(t) => (
                    IconName::Check,
                    format!("Synced {}", t.with_timezone(&Local).format("%H:%M")),
                    theme.muted_foreground,
                ),
                None => (IconName::Cloud, "Not synced yet".into(), theme.muted_foreground),
            },
        };
        // Only surface sync state in the sidebar when it needs attention.
        let attention = matches!(
            state.status.phase,
            Phase::Syncing { initial: true, .. } | Phase::Offline | Phase::AuthFailed
        );
        let error: Option<SharedString> = state.status.last_error.clone().map(|e| {
            let e: String = e.chars().take(80).collect();
            e.into()
        });
        let account: SharedString = state.account.clone().unwrap_or_default().into();
        let status: SharedString = text.clone().into();
        let focus = self.focus.clone();
        let editing = state.settings.editing;

        h_flex()
            .px_2()
            .py_1()
            .gap_2()
            .border_t_1()
            .border_color(theme.sidebar_border)
            .child(
                Button::new("settings-menu")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .tooltip("Sync and account")
                    .dropdown_menu_with_anchor(Anchor::BottomLeft, move |menu, _, _| {
                        let mut menu = menu
                            .action_context(focus.clone())
                            .label(status.clone())
                            .label(account.clone());
                        if let Some(e) = &error {
                            menu = menu.label(e.clone());
                        }
                        menu.separator()
                            .menu_with_check("Allow editing", editing, Box::new(ToggleEditing))
                            .menu_with_icon("Sync now", IconName::RefreshCw, Box::new(SyncNow))
                            .menu_with_icon("Sign out", IconName::LogOut, Box::new(SignOut))
                    }),
            )
            .when(attention, |s| {
                s.child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .text_xs()
                        .text_color(color)
                        .child(Icon::new(icon).size(px(12.)))
                        .child(div().truncate().child(text)),
                )
            })
    }
}

// ---------------------------------------------------------------------------
// Main pane

impl MainView {
    fn render_main(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let snap = self.snapshot(cx);
        let today = self.state.read(cx).today;
        let route = self.route.clone();
        let title = self.view_model.as_ref().map(|v| v.title.clone()).unwrap_or_default();

        let header_icon: AnyElement = match &route {
            ViewId::Project(id) => {
                let p = snap.project_progress.get(id).copied().unwrap_or_default();
                progress_ring(p.done, p.total, px(22.), accent(&route), theme.muted_foreground).into_any_element()
            }
            other => view_icon_el(other).size(px(22.)).text_color(accent(other)).into_any_element(),
        };

        let subtitle: Option<String> = match &route {
            ViewId::Project(id) => snap.task(id).and_then(|p| {
                let mut parts = Vec::new();
                if let Some(area) = p.area.as_ref().and_then(|a| snap.areas.get(a)) {
                    parts.push(area.title.clone());
                }
                if let Some(d) = p.deadline {
                    parts.push(format!("Deadline {}", fmt_day(d, today)));
                }
                (!parts.is_empty()).then(|| parts.join("  ·  "))
            }),
            ViewId::Today => Some(Local::now().format("%A, %B %-d").to_string()),
            _ => None,
        };
        let notes = match &route {
            ViewId::Project(id) => snap.task(id).and_then(|p| p.notes.clone()),
            _ => None,
        };

        let empty = self.rows.is_empty();
        let loading = snap.tasks.is_empty();
        let list = list(
            self.list.clone(),
            cx.processor(|this, ix: usize, window, cx| this.render_row(ix, window, cx)),
        )
        .size_full();

        let editing = self.state.read(cx).settings.editing;
        let can_add = editing && !matches!(route, ViewId::Logbook | ViewId::Trash | ViewId::Deadlines | ViewId::Search(_));
        let add_button = Button::new("add-todo")
            .ghost()
            .icon(IconName::Plus)
            .tooltip("New To-Do (Ctrl+N)")
            .on_click(cx.listener(|this, _, window, cx| this.start_new_todo(window, cx)));

        let new_todo_row = self.new_todo.as_ref().map(|(input, _)| {
            div().w_full().px(px(28.)).pb_2().child(
                h_flex()
                    .w_full()
                    .gap(CARD_GAP)
                    .px(CARD_PAD)
                    .py(px(6.))
                    .rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border.opacity(if theme.is_dark() { 0.9 } else { 0.35 }))
                    .shadow_md()
                    .child(checkbox(Status::Open, theme.muted_foreground, theme.background))
                    .child(div().flex_1().child(Input::new(input).appearance(false)))
                    .child(div().text_xs().text_color(theme.muted_foreground).child("Enter to add · Esc to cancel")),
            )
        });

        let toast = self.state.read(cx).notice.clone().map(|n| {
            div().absolute().bottom_5().left_0().right_0().flex().justify_center().child(
                h_flex()
                    .gap_3()
                    .px_4()
                    .py_2()
                    .rounded_lg()
                    .bg(theme.popover)
                    .text_color(theme.popover_foreground)
                    .border_1()
                    .border_color(theme.border)
                    .shadow_lg()
                    .text_sm()
                    .when(n.error, |s| {
                        s.child(Icon::new(IconName::CircleAlert).size(px(15.)).text_color(theme.danger))
                    })
                    .when(!n.error, |s| {
                        s.child(Icon::new(IconName::CircleCheck).size(px(15.)).text_color(accent(&ViewId::Logbook)))
                    })
                    .child(n.text.clone())
                    .when(n.undo, |s| {
                        s.child(
                            Button::new("toast-undo")
                                .ghost()
                                .small()
                                .label("Undo (Ctrl+Z)")
                                .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.undo(cx)))),
                        )
                    }),
            )
        });

        v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(theme.background)
            // A click on empty space closes the open card and clears the
            // selection, as in Things. Task rows stop this from bubbling up.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    if this.expanded.is_some() || this.selected.is_some() {
                        this.set_expanded(None);
                        this.selected = None;
                        cx.notify();
                    }
                }),
            )
            .child(
                v_flex()
                    .px(px(40.))
                    .pt(px(28.))
                    .pb_3()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_3()
                            .child(header_icon)
                            .child(div().flex_1().min_w_0().text_2xl().font_weight(FontWeight::BOLD).truncate().child(title))
                            .when(can_add, |s| s.child(add_button)),
                    )
                    .when_some(subtitle, |s, sub| {
                        s.child(div().pl(px(34.)).text_sm().text_color(theme.muted_foreground).child(sub))
                    })
                    .when_some(notes, |s, n| {
                        s.child(
                            div()
                                .pl(px(34.))
                                .pt_1()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(notes_view("project-notes", &n)),
                        )
                    }),
            )
            .children(new_todo_row)
            .child(
                div().flex_1().min_h_0().px(px(28.) - ROW_GUTTER).pb_4().child(if empty {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_color(theme.muted_foreground)
                        .child(if loading { "Loading…" } else { empty_message(&route) })
                        .into_any_element()
                } else {
                    list.into_any_element()
                }),
            )
            .children(toast)
    }

    fn render_row(&mut self, ix: usize, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(ix).cloned() else {
            return div().into_any_element();
        };
        let theme = cx.theme().clone();
        match row {
            Row::Header { title, kind } => {
                let is_day = matches!(kind, SectionKind::Day(_) | SectionKind::Month { .. });
                let color = match kind {
                    SectionKind::Evening => evening_color(),
                    _ => theme.foreground,
                };
                let first = ix == 0;
                v_flex()
                    .w_full()
                    .pt(if first { px(4.) } else { px(22.) })
                    .pb_1()
                    .px(ROW_GUTTER + px(12.))
                    .child(
                        h_flex()
                            .gap_2()
                            .when(kind == SectionKind::Evening, |s| {
                                s.child(Icon::new(IconName::Moon).size(px(14.)).text_color(evening_color()))
                            })
                            .child(
                                div()
                                    .text_color(color)
                                    .font_weight(FontWeight::BOLD)
                                    .when(is_day, |s| s.text_base())
                                    .when(!is_day, |s| s.text_sm())
                                    .child(title),
                            ),
                    )
                    .child(div().mt_1().w_full().h(px(1.)).bg(theme.border))
                    .into_any_element()
            }
            Row::SomedayToggle { count } => {
                let shown = self.show_someday;
                let label = match (shown, count) {
                    (true, _) => "Hide Someday items".to_string(),
                    (false, 1) => "Show 1 Someday item".to_string(),
                    (false, n) => format!("Show {n} Someday items"),
                };
                div()
                    .w_full()
                    .px(ROW_GUTTER)
                    .pt(px(18.))
                    .pb_1()
                    .child(
                        h_flex()
                            .id("someday-toggle")
                            .gap_2()
                            .px_3()
                            .py(px(5.))
                            .rounded_md()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .hover(|s| s.bg(theme.list_hover).text_color(theme.foreground))
                            .child(Icon::new(IconName::Archive).size(px(14.)).text_color(accent(&ViewId::Someday)))
                            .child(label)
                            .child(
                                Icon::new(if shown { IconName::ChevronDown } else { IconName::ChevronRight })
                                    .size(px(12.)),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_someday = !this.show_someday;
                                this.built_from = None;
                                this.rebuild(false, cx);
                                cx.notify();
                            })),
                    )
                    .into_any_element()
            }
            Row::Task(id) => self.render_task_row(ix, id, cx),
        }
    }

    fn render_task_row(&mut self, _ix: usize, id: Id, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let snap = self.snapshot(cx);
        let today = self.state.read(cx).today;
        let Some(task) = snap.task(&id) else { return div().into_any_element() };
        let selected = self.selected.as_ref() == Some(&id);
        let expanded = self.expanded.as_ref() == Some(&id);
        // A completion waiting to be sent shows as done already.
        let shown_status = if self.completing.contains(&id) { Status::Completed } else { task.status };
        let in_project_view = matches!(&self.route, ViewId::Project(p) if snap.effective_project(task).as_ref() == Some(p));

        let marker: AnyElement = if task.kind == TaskKind::Project {
            let p = snap.project_progress.get(&id).copied().unwrap_or_default();
            progress_ring(p.done, p.total, px(16.), accent(&ViewId::Project(id.clone())), theme.muted_foreground)
                .into_any_element()
        } else {
            let check_id = id.clone();
            let editing = self.state.read(cx).settings.editing;
            div()
                .id(SharedString::from(format!("check-{id}")))
                .when(editing, |s| s.cursor_pointer())
                // A slightly larger hit area than the box itself.
                .m(px(-4.))
                .p(px(4.))
                .child(checkbox(shown_status, theme.muted_foreground, theme.background))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    cx.stop_propagation();
                    this.toggle_check(check_id.clone(), cx);
                }))
                .into_any_element()
        };

        let mut meta: Vec<AnyElement> = Vec::new();
        let show_today_star = task.is_due_today(today) && !matches!(self.route, ViewId::Today);
        if show_today_star && task.is_open() && !task.trashed {
            meta.push(Icon::new(if task.evening { IconName::Moon } else { IconName::Star })
                .size(px(12.))
                .text_color(if task.evening { evening_color() } else { accent(&ViewId::Today) })
                .into_any_element());
        }
        if let Some(d) = task.scheduled
            && task.is_open()
            && d > today
            && !matches!(self.route, ViewId::Upcoming)
        {
            meta.push(pill(fmt_day(d, today), theme.muted_foreground, theme.muted).into_any_element());
        }
        for tag in snap.tag_titles(&task.tags) {
            meta.push(pill(tag, theme.muted_foreground, theme.muted).into_any_element());
        }

        let mut trailing: Vec<AnyElement> = Vec::new();
        if task.notes.is_some() {
            trailing.push(Icon::new(IconName::StickyNote).size(px(13.)).text_color(theme.muted_foreground).into_any_element());
        }
        if let Some((done, total)) = task.checklist_progress() {
            trailing.push(
                h_flex()
                    .gap(px(3.))
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(IconName::ListChecks).size(px(13.)))
                    .child(format!("{done}/{total}"))
                    .into_any_element(),
            );
        }
        if task.repeat != Repeat::None {
            trailing.push(Icon::new(IconName::Repeat).size(px(13.)).text_color(theme.muted_foreground).into_any_element());
        }
        if reminders::reminder_time(task).is_some() && task.is_open() {
            trailing.push(Icon::new(IconName::Bell).size(px(13.)).text_color(theme.muted_foreground).into_any_element());
        }
        if let Some(d) = task.deadline
            && task.is_open()
        {
            let overdue = d <= today;
            trailing.push(
                h_flex()
                    .gap(px(3.))
                    .text_xs()
                    .text_color(if overdue { deadline_color() } else { theme.muted_foreground })
                    .child(Icon::new(IconName::Flag).size(px(12.)))
                    .child(deadline_text(d, today))
                    .into_any_element(),
            );
        }
        if task.status.is_closed()
            && let Some(sp) = task.stopped
            && !matches!(self.route, ViewId::Logbook)
        {
            trailing.push(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(fmt_day(sp.with_timezone(&Local).date_naive(), today))
                    .into_any_element(),
            );
        }

        let subtitle = if in_project_view || matches!(self.route, ViewId::Area(_)) && task.kind == TaskKind::Project {
            None
        } else {
            snap.container_title(task)
        };
        let title_text = if task.title.trim().is_empty() {
            if task.kind == TaskKind::Project { "New Project".to_string() } else { "New To-Do".to_string() }
        } else {
            task.title.clone()
        };
        let closed = shown_status.is_closed();

        let row = h_flex()
            .w_full()
            .gap(CARD_GAP)
            .px(CARD_PAD)
            .pt(if expanded { px(12.) } else { px(7.) })
            .pb(px(7.))
            .items_start()
            .child(div().pt(px(2.)).child(marker))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(2.))
                    .child(
                        h_flex()
                            .gap_2()
                            .min_w_0()
                            .when(!expanded, |s| s.children(meta))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .when(task.kind == TaskKind::Project, |s| s.font_weight(FontWeight::SEMIBOLD))
                                    .when(closed, |s| s.text_color(theme.muted_foreground).line_through())
                                    .when(!expanded, |s| s.child(title_text.clone()))
                                    .when(expanded, |s| {
                                        s.child(SelectableText::new(SharedString::from(format!("title-{id}")), title_text.clone()))
                                    }),
                            ),
                    )
                    .when_some(subtitle.filter(|_| !expanded), |s, sub| {
                        s.child(div().text_xs().text_color(theme.muted_foreground).truncate().child(sub))
                    }),
            )
            .when(!expanded, |s| s.child(h_flex().gap_2().pt(px(2.)).flex_shrink_0().children(trailing)));

        let row_id = id.clone();
        let container = v_flex()
            .w_full()
            .id(SharedString::from(format!("row-{id}")))
            .rounded_lg()
            .when(selected && !expanded, |s| s.bg(theme.list_active))
            .when(!selected && !expanded, |s| s.hover(|s| s.bg(theme.list_hover)))
            .when(expanded, |s| {
                s.rounded_xl()
                    .bg(theme.background)
                    .border_1()
                    .border_color(theme.border.opacity(if theme.is_dark() { 0.9 } else { 0.35 }))
                    .shadow_md()
            })
            .child(row)
            .when(expanded, |s| s.child(self.render_detail(task, &snap, today, cx)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                this.on_row_click(row_id.clone(), event, window, cx)
            }));
        // The list clips each row to its bounds, so the card's shadow needs
        // room inside the row: padding, not margin.
        div()
            .w_full()
            .px(ROW_GUTTER)
            .when(expanded, |s| s.pt_2().pb(px(14.)))
            .child(container)
            .into_any_element()
    }

    /// The body of an expanded task card, laid out like Things: notes,
    /// checklist and tags under the title, then a bottom bar with When and
    /// Deadline on the left and the remaining attribute icons on the right.
    fn render_detail(&self, task: &Task, snap: &Snapshot, today: NaiveDate, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;

        let mut body = v_flex().w_full().pl(TITLE_INSET).pr(CARD_PAD).pt(px(2.)).gap_3();
        body = body.child(match &task.notes {
            Some(notes) => div()
                .text_sm()
                .text_color(theme.foreground.opacity(0.85))
                .child(notes_view(SharedString::from(format!("notes-{}", task.id)), notes))
                .into_any_element(),
            None => div().min_h(px(40.)).text_sm().text_color(muted.opacity(0.6)).child("Notes").into_any_element(),
        });

        if !task.checklist.is_empty() {
            let mut list = v_flex();
            for item in &task.checklist {
                let closed = item.status.is_closed();
                list = list.child(
                    h_flex()
                        .gap_2()
                        .py(px(5.))
                        .border_b_1()
                        .border_color(theme.border.opacity(0.5))
                        .child(checkbox(item.status, muted, theme.background).size(px(12.)).rounded_full())
                        .child(
                            div()
                                .text_sm()
                                .when(closed, |s| s.text_color(muted).line_through())
                                .child(item.title.clone()),
                        ),
                );
            }
            body = body.child(list);
        }

        let tags = snap.tag_titles(&task.tags);
        if !tags.is_empty() {
            body = body.child(
                h_flex().flex_wrap().gap_1().children(tags.into_iter().map(|t| {
                    div()
                        .px_2()
                        .py(px(1.))
                        .rounded_full()
                        .bg(theme.muted)
                        .text_xs()
                        .text_color(theme.foreground.opacity(0.8))
                        .child(t)
                })),
            );
        }

        // Bottom bar, left side: When (with reminder and repeat) and Deadline.
        let mut left = h_flex().gap_4().items_center();
        let when: Option<(AnyElement, String, Hsla)> = if task.status.is_closed() {
            task.stopped.map(|s| {
                let verb = if task.status == Status::Canceled { "Canceled" } else { "Completed" };
                (
                    Icon::new(IconName::CircleCheck).size(px(15.)).text_color(accent(&ViewId::Logbook)).into_any_element(),
                    format!("{verb} {}", fmt_day(s.with_timezone(&Local).date_naive(), today)),
                    theme.foreground,
                )
            })
        } else if task.is_due_today(today) && task.evening {
            Some((emoji("🌙"), "This Evening".into(), theme.foreground))
        } else if task.is_due_today(today) {
            Some((emoji("⭐"), "Today".into(), theme.foreground))
        } else if let Some(d) = task.scheduled {
            Some((
                Icon::new(IconName::CalendarDays).size(px(15.)).text_color(accent(&ViewId::Upcoming)).into_any_element(),
                fmt_day(d, today),
                theme.foreground,
            ))
        } else if task.start == things_core::model::StartList::Someday {
            Some((
                Icon::new(IconName::Archive).size(px(15.)).text_color(accent(&ViewId::Someday)).into_any_element(),
                "Someday".into(),
                theme.foreground,
            ))
        } else {
            None
        };
        if let Some((icon, label, color)) = when {
            let mut chip = h_flex()
                .gap_2()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color)
                .child(icon)
                .child(label);
            if let Some(at) = reminders::reminder_time(task).filter(|_| task.is_open()) {
                chip = chip.child(
                    h_flex()
                        .gap_1()
                        .font_weight(FontWeight::NORMAL)
                        .text_color(muted)
                        .child(Icon::new(IconName::Bell).size(px(13.)))
                        .child(at.format("%H:%M").to_string()),
                );
            }
            if task.repeat != Repeat::None {
                chip = chip.child(Icon::new(IconName::Repeat).size(px(13.)).text_color(muted));
            }
            left = left.child(chip);
        }
        if let Some(d) = task.deadline {
            let color = if d <= today && task.is_open() { deadline_color() } else { theme.foreground };
            left = left.child(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(color)
                    .child(Icon::new(IconName::Flag).size(px(15.)).text_color(deadline_color()))
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(format!("Deadline: {}", fmt_day(d, today))))
                    .when(task.is_open() && matches!((d - today).num_days(), 2..=14 | i64::MIN..=-2), |s| {
                        s.child(div().text_color(muted).child(deadline_text(d, today)))
                    }),
            );
        }

        // Right side: the attributes this task doesn't have yet, as in Things.
        // They're placeholders here; editing comes with write support.
        let mut right = h_flex().gap_5().text_color(muted.opacity(0.8));
        if task.tags.is_empty() {
            right = right.child(Icon::new(IconName::Tag).size(px(18.)));
        }
        if task.checklist.is_empty() {
            right = right.child(Icon::new(IconName::ListTodo).size(px(18.)));
        }
        if task.deadline.is_none() {
            right = right.child(Icon::new(IconName::Flag).size(px(18.)));
        }

        v_flex().w_full().child(body).child(
            h_flex()
                .w_full()
                .pl(TITLE_INSET)
                .pr(px(20.))
                .pt_4()
                .pb_3()
                .justify_between()
                .items_center()
                .child(left)
                .child(right),
        )
    }

    fn render_login(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let state = self.state.read(cx);
        let busy = state.login_busy;
        let error = state.login_error.clone().or_else(|| state.status.last_error.clone());
        div()
            .flex_1()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background)
            .child(
                v_flex()
                    .w(px(360.))
                    .gap_3()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(Icon::new(IconName::CircleCheck).size(px(28.)).text_color(accent(&ViewId::Inbox)))
                            .child(div().text_2xl().font_weight(FontWeight::BOLD).child("Things for Windows")),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child("Sign in with your Things Cloud account. Editing stays off until you turn it on."),
                    )
                    .child(Input::new(&self.email))
                    .child(Input::new(&self.password))
                    .when_some(error, |s, e| s.child(div().text_sm().text_color(theme.danger).child(e)))
                    .child(
                        Button::new("login")
                            .primary()
                            .label(if busy { "Signing in…" } else { "Sign in" })
                            .loading(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.submit_login(cx))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Your password is stored in Windows Credential Manager, never on disk."),
                    ),
            )
    }
}

// ---------------------------------------------------------------------------
// Small pieces

fn empty_message(route: &ViewId) -> &'static str {
    match route {
        ViewId::Inbox => "Inbox is empty",
        ViewId::Today => "Nothing for today",
        ViewId::Upcoming => "Nothing scheduled",
        ViewId::Logbook => "Logbook is empty",
        ViewId::Deadlines => "No deadlines",
        ViewId::Trash => "Trash is empty",
        ViewId::Search(_) => "No matches",
        _ => "No to-dos",
    }
}

/// Round checkbox reflecting a status.
fn checkbox(status: Status, border: Hsla, bg: Hsla) -> Div {
    let base = div()
        .size(px(16.))
        .flex_shrink_0()
        .rounded(px(4.))
        .border_1()
        .border_color(border.opacity(0.8))
        .flex()
        .items_center()
        .justify_center();
    match status {
        Status::Open => base.bg(bg),
        Status::Completed => base
            .bg(rgb(0x2F80ED))
            .border_color(rgb(0x2F80ED))
            .child(Icon::new(IconName::Check).size(px(11.)).text_color(white())),
        Status::Canceled => base.bg(border.opacity(0.4)).child(Icon::new(IconName::X).size(px(11.)).text_color(white())),
    }
}

/// A project progress ring drawn as a circle that fills as items complete.
fn progress_ring(done: usize, total: usize, size: Pixels, color: Hsla, track: Hsla) -> Div {
    let fraction = if total == 0 { 0.0 } else { done as f32 / total as f32 };
    // Layout snaps to whole pixels, so a fractional dot size leaves an uneven
    // gap and the dot sits off-center. Size the dot through a whole-pixel
    // padding instead: the gap is then the same on every side.
    let inside = f32::from(size) - 4.0; // inside the 2px border
    let dot = inside * 0.72 * fraction.sqrt().max(0.25);
    let gap = ((inside - dot) / 2.0).round().max(1.0);
    div()
        .size(size)
        .flex_shrink_0()
        .rounded_full()
        .border_2()
        .border_color(if total == 0 { track.opacity(0.6) } else { color })
        .p(px(gap))
        .when(done > 0, |s| s.child(div().size_full().rounded_full().bg(color)))
}

/// A color emoji glyph (Things uses ⭐ and 🌙 for Today and This Evening).
fn emoji(glyph: &'static str) -> AnyElement {
    div().font_family("Segoe UI Emoji").text_sm().child(glyph).into_any_element()
}

fn pill(text: impl Into<SharedString>, fg: Hsla, bg: Hsla) -> Div {
    div()
        .flex_shrink_0()
        .px(px(6.))
        .rounded_md()
        .bg(bg)
        .text_xs()
        .text_color(fg)
        .child(text.into())
}

fn fmt_day(d: NaiveDate, today: NaiveDate) -> String {
    let delta = (d - today).num_days();
    match delta {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        2..=6 => d.format("%A").to_string(),
        _ if d.year() == today.year() => d.format("%b %-d").to_string(),
        _ => d.format("%b %-d, %Y").to_string(),
    }
}

fn deadline_text(d: NaiveDate, today: NaiveDate) -> String {
    let delta = (d - today).num_days();
    match delta {
        i64::MIN..=-1 => format!("{} days ago", -delta),
        0 => "today".into(),
        1 => "tomorrow".into(),
        2..=14 => format!("{delta} days left"),
        _ => fmt_day(d, today),
    }
}

/// URL ranges in `text` (http/https/mailto/things links).
fn link_ranges(text: &str) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    let mut i = 0;
    let bytes = text.as_bytes();
    while i < text.len() {
        let rest = &text[i..];
        let found = ["https://", "http://", "mailto:", "things:///"]
            .iter()
            .filter_map(|p| rest.find(p))
            .min();
        let Some(start) = found.map(|s| i + s) else { break };
        let mut end = start;
        while end < text.len() && !bytes[end].is_ascii_whitespace() {
            end += 1;
        }
        while end > start && matches!(bytes[end - 1], b'.' | b',' | b')' | b']' | b';' | b':' | b'!' | b'?' | b'"' | b'\'') {
            end -= 1;
        }
        // Keep the end on a char boundary.
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        if end > start {
            out.push(start..end);
        }
        i = end.max(start + 1);
        while i < text.len() && !text.is_char_boundary(i) {
            i += 1;
        }
    }
    out
}

/// Notes as selectable, copyable text with clickable links. Things formats
/// notes as Markdown, so they're rendered that way.
fn notes_view(id: impl Into<ElementId>, text: &str) -> TextView {
    TextView::markdown(id, notes_markdown(text)).selectable(true)
}

/// Prepares plain notes for the Markdown renderer: every line break is kept
/// (Markdown would otherwise join lines) and bare URLs become links.
fn notes_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut last = 0;
    for r in link_ranges(text) {
        let before = &text[last..r.start];
        out.push_str(before);
        // Already a Markdown link target or autolink: leave it alone.
        let wrapped = before.ends_with('(') || before.ends_with('<');
        if wrapped {
            out.push_str(&text[r.clone()]);
        } else {
            out.push('<');
            out.push_str(&text[r.clone()]);
            out.push('>');
        }
        last = r.end;
    }
    out.push_str(&text[last..]);

    // Keep single line breaks: a trailing backslash is a Markdown hard break.
    // Only between two ordinary text lines; before a blank line, list item,
    // heading or quote it would show up as a literal backslash.
    let starts_block = |line: &str| {
        let t = line.trim_start();
        t.is_empty()
            || t.starts_with("- ")
            || t.starts_with("* ")
            || t.starts_with("+ ")
            || t.starts_with('#')
            || t.starts_with('>')
            || t.split_once(['.', ')']).is_some_and(|(n, rest)| {
                !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()) && rest.starts_with(' ')
            })
    };
    let normalized = out.replace("\r\n", "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut result = String::with_capacity(normalized.len() + lines.len());
    for (i, line) in lines.iter().enumerate() {
        result.push_str(line);
        if let Some(next) = lines.get(i + 1) {
            let heading = line.trim_start().starts_with('#');
            if !line.trim().is_empty() && !heading && !starts_block(next) {
                result.push('\\');
            }
            result.push('\n');
        }
    }
    result
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: the GPUI glob import would shadow `#[test]`.
    use super::{fmt_day, link_ranges};
    use chrono::NaiveDate;

    #[test]
    fn finds_links_and_trims_punctuation() {
        let text = "See https://example.com/a?b=1, and (http://x.y). Mail: mailto:me@ex.com";
        let found: Vec<&str> = link_ranges(text).into_iter().map(|r| &text[r]).collect();
        assert_eq!(found, ["https://example.com/a?b=1", "http://x.y", "mailto:me@ex.com"]);
        assert!(link_ranges("no links here — ünïcode").is_empty());
    }

    #[test]
    fn day_formatting() {
        let today = NaiveDate::from_ymd_opt(2026, 11, 8).unwrap();
        assert_eq!(fmt_day(today, today), "Today");
        assert_eq!(fmt_day(today + chrono::Duration::days(1), today), "Tomorrow");
        assert_eq!(fmt_day(NaiveDate::from_ymd_opt(2026, 12, 25).unwrap(), today), "Dec 25");
        assert_eq!(fmt_day(NaiveDate::from_ymd_opt(2027, 1, 2).unwrap(), today), "Jan 2, 2027");
    }
}

#[cfg(test)]
mod notes_tests {
    use super::notes_markdown;

    #[test]
    fn line_breaks_are_kept_between_text_lines() {
        assert_eq!(notes_markdown("one\ntwo\r\nthree"), "one\\\ntwo\\\nthree");
    }

    #[test]
    fn no_stray_backslashes_around_blocks() {
        assert_eq!(notes_markdown("intro\n\npara"), "intro\n\npara");
        assert_eq!(notes_markdown("list:\n- a\n- b"), "list:\n- a\n- b");
        assert_eq!(notes_markdown("# Title\ntext"), "# Title\ntext");
        assert_eq!(notes_markdown("steps\n1. one\n2) two"), "steps\n1. one\n2) two");
    }

    #[test]
    fn bare_urls_become_links_but_markdown_links_are_left_alone() {
        assert_eq!(notes_markdown("Draft: https://example.com/notes."), "Draft: <https://example.com/notes>.");
        assert_eq!(notes_markdown("[doc](https://x.y/z)"), "[doc](https://x.y/z)");
        assert_eq!(notes_markdown("<https://x.y>"), "<https://x.y>");
    }
}

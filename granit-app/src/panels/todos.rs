//! The todos panel: the open tasks of every note, grouped by note, with the
//! done ones folded away under a "Completed" row (as in the Tauri app).
//!
//! A click on a note row opens the note, on a todo opens it at the todo's
//! line, and on a checkbox asks the workspace to toggle it
//! ([`PanelEvent::ToggleTodo`]). The list is the core's
//! [`granit_core::cave::Cave::list_todos`], rerun after every cave change
//! while the panel is shown.

use gpui::{
    div, prelude::FluentBuilder as _, App, AppContext as _, Context, Entity, EventEmitter,
    InteractiveElement as _, IntoElement, ParentElement, Render, SharedString,
    StatefulInteractiveElement as _, Styled, Subscription, Task, WeakEntity, Window,
};
use gpui_kit::component::{
    checkbox::Checkbox,
    h_flex,
    list::{List, ListDelegate, ListEvent, ListItem, ListState},
    ActiveTheme, Icon, IconName, IndexPath, Sizable,
};
use granit_core::cave::CaveError;
use granit_types::{TodoItem, TodoList};
use log::warn;

use super::{empty_message, error_line, Freshness, PanelEvent};
use crate::events::{CaveEvent, CaveEvents};
use crate::host::Host;
use crate::note_view::Reveal;
use crate::ui;

/// One row of the todos list.
#[derive(Clone, Debug)]
enum TodoRow {
    /// The note the todos below it are in.
    Note(String),
    /// A todo; `checked` for a done one.
    Todo { item: TodoItem, checked: bool },
    /// The fold above the done todos.
    Completed { count: usize, shown: bool },
}

/// The list delegate: the rows, and the panel a checkbox reports to.
struct TodoRows {
    rows: Vec<TodoRow>,
    panel: WeakEntity<TodosPanel>,
}

impl TodoRows {
    /// List `todos`: open todos grouped by note, then the fold and, when
    /// `show_completed`, the done ones grouped the same way.
    fn rebuild(&mut self, todos: &TodoList, show_completed: bool) {
        self.rows.clear();
        self.push_grouped(&todos.incomplete, false);
        if !todos.completed.is_empty() {
            self.rows.push(TodoRow::Completed {
                count: todos.completed.len(),
                shown: show_completed,
            });
            if show_completed {
                self.push_grouped(&todos.completed, true);
            }
        }
    }

    /// Add `items`, each note's under a row naming it.
    fn push_grouped(&mut self, items: &[TodoItem], checked: bool) {
        let mut note: Option<&str> = None;
        for item in items {
            if note != Some(item.slug.as_str()) {
                note = Some(item.slug.as_str());
                self.rows.push(TodoRow::Note(item.slug.clone()));
            }
            self.rows.push(TodoRow::Todo {
                item: item.clone(),
                checked,
            });
        }
    }
}

impl ListDelegate for TodoRows {
    type Item = ListItem;

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let row = self.rows.get(ix.row)?;
        let item = ui::kit_row(ix.row);
        Some(match row {
            TodoRow::Note(slug) => item.child(
                h_flex()
                    .gap_1p5()
                    .text_size(ui::TEXT_META)
                    .text_color(muted)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(
                        Icon::new(IconName::FileText)
                            .with_size(ui::row_icon_size())
                            .text_color(ui::note_icon_color(theme, false)),
                    )
                    .child(div().min_w_0().truncate().child(slug.clone())),
            ),
            TodoRow::Todo {
                item: todo,
                checked,
            } => {
                let panel = self.panel.clone();
                let toggled = todo.clone();
                let checked = *checked;
                item.child(
                    h_flex()
                        .gap_2()
                        .child(
                            // The Kit's small checkbox is only as big as
                            // its 14 px box, so the 20 px square around it
                            // takes the click: a press just beside the box
                            // ticks the todo instead of opening the note.
                            div()
                                .id(("todo-hit", ix.row))
                                .debug_selector({
                                    let row = ix.row;
                                    move || format!("todo-hit-{row}")
                                })
                                .flex_none()
                                .size(gpui::px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .on_click(move |_, _, cx| {
                                    // The row itself would open the note.
                                    cx.stop_propagation();
                                    let item = toggled.clone();
                                    panel
                                        .update(cx, |_, cx| {
                                            cx.emit(PanelEvent::ToggleTodo { item, checked })
                                        })
                                        .ok();
                                })
                                // The box only shows the state; its click
                                // bubbles to the square.
                                .child(
                                    Checkbox::new(("todo-check", ix.row))
                                        .small()
                                        .checked(checked)
                                        .tab_stop(false),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .when(checked, |text| text.line_through().text_color(muted))
                                .child(todo.text.clone()),
                        ),
                )
            }
            TodoRow::Completed { count, shown } => item.child(
                h_flex()
                    .gap_1()
                    .text_size(ui::TEXT_META)
                    .text_color(muted)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(
                        Icon::new(if *shown {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .xsmall(),
                    )
                    .child(format!("Completed ({count})")),
            ),
        })
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        empty_message(
            "No todos. A \"- [ ] task\" line in any note is listed here.",
            cx,
        )
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

pub struct TodosPanel {
    list: Entity<ListState<TodoRows>>,
    todos: TodoList,
    show_completed: bool,
    /// Whether the panel is shown, and whether it must rerun the query once
    /// shown.
    freshness: Freshness,
    error: Option<SharedString>,
    _refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for TodosPanel {}

impl TodosPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = TodoRows {
            rows: Vec::new(),
            panel: cx.entity().downgrade(),
        };
        let list = cx.new(|cx| ListState::new(rows, window, cx));
        let subscriptions = vec![
            cx.subscribe(&list, |this, _, event: &ListEvent, cx| {
                if let ListEvent::Confirm(ix) = event {
                    this.activate(ix.row, cx);
                }
            }),
            cx.subscribe(&CaveEvents::entity(cx), |this, _, event, cx| {
                if *event == CaveEvent::Opened {
                    this.show_completed = false;
                    this.error = None;
                }
                if this.freshness.changed() {
                    this.refresh(cx);
                }
            }),
        ];
        Self {
            list,
            todos: TodoList::default(),
            show_completed: false,
            freshness: Freshness::unread(),
            error: None,
            _refresh: None,
            _subscriptions: subscriptions,
        }
    }

    /// The panel was shown or hidden; a stale panel refreshes when shown.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.freshness.show(visible) {
            self.refresh(cx);
        }
    }

    /// Show why toggling a todo failed (the workspace does the toggling).
    pub fn show_error(&mut self, error: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.error = Some(error.into());
        cx.notify();
    }

    /// Rerun the todo query on the background executor.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let core = Host::core(cx);
        let query = cx.background_spawn(async move { core.with_cave(|cave| cave.list_todos()) });
        self._refresh = Some(cx.spawn(async move |this, cx| {
            let result = query.await;
            this.update(cx, |this, cx| {
                match result {
                    Ok(todos) => {
                        this.todos = todos;
                        this.error = None;
                    }
                    Err(CaveError::NoCaveOpen) => this.todos = TodoList::default(),
                    Err(err) => {
                        warn!("Could not list the todos: {err}");
                        this.error = Some(format!("Could not list the todos: {err}").into());
                    }
                }
                this.rebuild_rows(cx);
            })
            .ok();
        }));
    }

    fn rebuild_rows(&mut self, cx: &mut Context<Self>) {
        let (todos, show_completed) = (&self.todos, self.show_completed);
        self.list.update(cx, |list, cx| {
            list.delegate_mut().rebuild(todos, show_completed);
            cx.notify();
        });
        cx.notify();
    }

    /// A row was clicked (or Enter pressed on it).
    fn activate(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(row) = self.list.read(cx).delegate().rows.get(row).cloned() else {
            return;
        };
        match row {
            TodoRow::Note(slug) => cx.emit(PanelEvent::OpenNote { slug, reveal: None }),
            TodoRow::Todo { item, .. } => {
                let line =
                    Host::core(cx).with_cave(|cave| cave.todo_body_line(&item.slug, item.line));
                cx.emit(PanelEvent::OpenNote {
                    slug: item.slug,
                    // A note that cannot be read still opens (and shows why).
                    reveal: line.ok().map(Reveal::Line),
                });
            }
            TodoRow::Completed { .. } => {
                self.show_completed = !self.show_completed;
                self.rebuild_rows(cx);
            }
        }
    }

    /// Click row `row`, for tests.
    #[cfg(test)]
    pub fn click_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.activate(row, cx);
    }

    /// Click the checkbox of row `row`, for tests.
    #[cfg(test)]
    pub fn click_checkbox(&mut self, row: usize, cx: &mut Context<Self>) {
        if let Some(TodoRow::Todo { item, checked }) =
            self.list.read(cx).delegate().rows.get(row).cloned()
        {
            cx.emit(PanelEvent::ToggleTodo { item, checked });
        }
    }

    /// The rows as text, for tests: `note`, `[ ] todo` / `[x] todo`, and
    /// `Completed (n)`.
    #[cfg(test)]
    pub fn visible_rows(&self, cx: &App) -> Vec<String> {
        self.list
            .read(cx)
            .delegate()
            .rows
            .iter()
            .map(|row| match row {
                TodoRow::Note(slug) => slug.clone(),
                TodoRow::Todo { item, checked } => {
                    format!("[{}] {}", if *checked { "x" } else { " " }, item.text)
                }
                TodoRow::Completed { count, .. } => format!("Completed ({count})"),
            })
            .collect()
    }

    #[cfg(test)]
    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }
}

impl Render for TodosPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(ui::panel_header("Todos", cx))
            .child(div().flex_1().min_h_0().px_2().child(List::new(&self.list)))
            .children(error_line(self.error.clone(), cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(slug: &str, line: usize, text: &str) -> TodoItem {
        TodoItem {
            slug: slug.into(),
            relative_path: format!("{slug}.md"),
            line,
            text: text.into(),
        }
    }

    #[test]
    fn rows_group_todos_by_note_and_fold_the_done_ones() {
        let todos = TodoList {
            incomplete: vec![
                item("a", 1, "one"),
                item("a", 2, "two"),
                item("b", 1, "three"),
            ],
            completed: vec![item("b", 2, "done")],
        };
        let labels = |todos: &TodoList, show_completed: bool| -> Vec<String> {
            let mut rows = TodoRows {
                rows: Vec::new(),
                panel: WeakEntity::new_invalid(),
            };
            rows.rebuild(todos, show_completed);
            rows.rows
                .into_iter()
                .map(|row| match row {
                    TodoRow::Note(slug) => slug,
                    TodoRow::Todo { item, .. } => item.text,
                    TodoRow::Completed { count, shown } => format!("completed {count} {shown}"),
                })
                .collect()
        };
        assert_eq!(
            labels(&todos, false),
            ["a", "one", "two", "b", "three", "completed 1 false"]
        );
        assert_eq!(
            labels(&todos, true),
            [
                "a",
                "one",
                "two",
                "b",
                "three",
                "completed 1 true",
                "b",
                "done"
            ]
        );
        assert!(labels(&TodoList::default(), true).is_empty());
    }
}

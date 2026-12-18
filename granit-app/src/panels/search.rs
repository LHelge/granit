//! The search panel: full-text search over note bodies as the user types.
//!
//! The query box is GPUI Kit's searchable list input; each change reruns
//! [`granit_core::cave::Cave::search_lines`] (case-insensitive substring,
//! after a short [`SEARCH_DELAY`] so a burst of keystrokes searches once) on
//! the background executor. Results list each matching note with its
//! matching lines under it; a click on a line opens the note at that line,
//! on a note at its first match. A cave change reruns the query while the
//! panel is shown.

use std::collections::HashSet;
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::InteractiveElement as _;
use gpui::{
    div, App, AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window,
};
use gpui_kit::component::{
    h_flex,
    list::{List, ListDelegate, ListEvent, ListItem, ListState},
    ActiveTheme, Icon, IconName, IndexPath, Sizable,
};
use granit_core::cave::{CaveError, NoteMatches};
use log::warn;

use super::{empty_message, Freshness, PanelEvent};
use crate::events::CaveEvents;
use crate::host::Host;
use crate::note_view::Reveal;
use crate::ui;

/// How long typing must pause before the query runs.
pub const SEARCH_DELAY: Duration = Duration::from_millis(150);

/// At most this many notes are listed.
const MAX_NOTES: usize = 100;

/// One row of the results.
#[derive(Clone, Debug, PartialEq, Eq)]
enum SearchRow {
    /// A matching note, with its first matching body line.
    Note {
        slug: String,
        matches: usize,
        first_line: usize,
    },
    /// A matching body line (0-based) of the note above.
    Line {
        slug: String,
        line: usize,
        text: String,
    },
}

/// The list delegate: the query and its results.
struct SearchRows {
    query: String,
    rows: Vec<SearchRow>,
    /// The notes whose agent changes wait for review, by slug.
    pending: HashSet<String>,
    error: Option<SharedString>,
}

impl SearchRows {
    /// List `results`: each note, then its matching lines under it.
    fn set_results(&mut self, results: Vec<NoteMatches>) {
        self.rows.clear();
        for note in results {
            self.rows.push(SearchRow::Note {
                slug: note.slug.clone(),
                matches: note.lines.len(),
                first_line: note.lines.first().map_or(0, |line| line.line),
            });
            self.rows
                .extend(note.lines.into_iter().map(|line| SearchRow::Line {
                    slug: note.slug.clone(),
                    line: line.line,
                    text: line.text.trim().to_string(),
                }));
        }
    }

    /// Mark the notes `pending` (agent changes wait for review) with the
    /// review dot.
    fn set_pending(&mut self, pending: HashSet<String>) {
        self.pending = pending;
    }

    /// Run `self.query` after [`SEARCH_DELAY`] and show the results. The
    /// returned task is the search: dropping it (a newer query) cancels it.
    /// Two searches can be in flight (one typed, one rerun after a cave
    /// change, owned by different tasks), so a result for a query that is
    /// no longer the box's is dropped.
    fn search(&mut self, cx: &mut Context<ListState<Self>>) -> Task<()> {
        let query = self.query.clone();
        if query.is_empty() {
            self.rows.clear();
            self.error = None;
            cx.notify();
            return Task::ready(());
        }
        let core = Host::core(cx);
        cx.spawn(async move |list, cx| {
            cx.background_executor().timer(SEARCH_DELAY).await;
            let searched = query.clone();
            let result = cx
                .background_spawn(async move {
                    core.with_cave(|cave| cave.search_lines(&searched, Some(MAX_NOTES)))
                })
                .await;
            list.update(cx, |list, cx| {
                let rows = list.delegate_mut();
                if rows.query != query {
                    return;
                }
                match result {
                    Ok(results) => {
                        rows.set_results(results);
                        rows.error = None;
                    }
                    Err(CaveError::NoCaveOpen) => rows.rows.clear(),
                    Err(err) => {
                        warn!("Search failed: {err}");
                        rows.rows.clear();
                        rows.error = Some(format!("Search failed: {err}").into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
    }
}

impl ListDelegate for SearchRows {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_string();
        self.search(cx)
    }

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
        let item = ui::kit_row(ix.row);
        Some(match self.rows.get(ix.row)? {
            SearchRow::Note { slug, matches, .. } => item.child(
                h_flex()
                    .gap_1p5()
                    .child(
                        Icon::new(IconName::FileText)
                            .with_size(ui::row_icon_size())
                            .text_color(ui::note_icon_color(theme, false)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(slug.clone()),
                    )
                    .when(self.pending.contains(slug), |row| {
                        let selector = format!("search-review-{slug}");
                        row.child(
                            ui::review_dot(("search-review", ix.row), cx)
                                .debug_selector(move || selector),
                        )
                    })
                    .child(ui::count(*matches, cx)),
            ),
            SearchRow::Line { text, .. } => item.child(
                div()
                    .pl(gpui::px(22.))
                    .text_size(ui::TEXT_META)
                    .text_color(muted)
                    .truncate()
                    .child(text.clone()),
            ),
        })
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        let text = match (&self.error, self.query.is_empty()) {
            (Some(error), _) => error.clone(),
            (None, true) => "Type to search the text of every note.".into(),
            (None, false) => "No note contains this text.".into(),
        };
        empty_message(text, cx)
    }

    fn set_selected_index(
        &mut self,
        _: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
    }
}

pub struct SearchPanel {
    list: Entity<ListState<SearchRows>>,
    /// Whether the panel is shown, and whether it must rerun the query once
    /// shown.
    freshness: Freshness,
    _refresh: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<PanelEvent> for SearchPanel {}

impl SearchPanel {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let rows = SearchRows {
            query: String::new(),
            rows: Vec::new(),
            pending: Default::default(),
            error: None,
        };
        let list = cx.new(|cx| ListState::new(rows, window, cx).searchable(true));
        let subscriptions = vec![
            cx.subscribe(&list, |this, _, event: &ListEvent, cx| {
                if let ListEvent::Confirm(ix) = event {
                    this.activate(ix.row, cx);
                }
            }),
            cx.subscribe(&CaveEvents::entity(cx), |this, _, _, cx| {
                // The review dots of the rows already listed.
                let pending = crate::review_ops::pending_slugs(cx);
                this.list.update(cx, |list, cx| {
                    list.delegate_mut().set_pending(pending);
                    cx.notify();
                });
                if this.freshness.changed() {
                    this.refresh(cx);
                }
            }),
        ];
        Self {
            list,
            // An empty query box has nothing to rerun when first shown.
            freshness: Freshness::default(),
            _refresh: None,
            _subscriptions: subscriptions,
        }
    }

    /// The panel was shown or hidden; a stale panel searches again when
    /// shown.
    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.freshness.show(visible) {
            self.refresh(cx);
        }
    }

    /// Put the keyboard focus in the query box.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| list.focus(window, cx));
    }

    /// Run the current query again (the cave changed).
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let task = self
            .list
            .update(cx, |list, cx| list.delegate_mut().search(cx));
        self._refresh = Some(task);
    }

    /// A row was clicked (or Enter pressed on it).
    fn activate(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(row) = self.list.read(cx).delegate().rows.get(row).cloned() else {
            return;
        };
        let (slug, line) = match row {
            SearchRow::Note {
                slug, first_line, ..
            } => (slug, first_line),
            SearchRow::Line { slug, line, .. } => (slug, line),
        };
        cx.emit(PanelEvent::OpenNote {
            slug,
            reveal: Some(Reveal::Line(line)),
        });
    }

    /// Type `query` into the query box, for tests.
    #[cfg(test)]
    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.list
            .update(cx, |list, cx| list.set_query(query, window, cx));
    }

    /// Click row `row`, for tests.
    #[cfg(test)]
    pub fn click_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.activate(row, cx);
    }

    /// The rows as text, for tests: `note (n)` and, indented, the lines.
    #[cfg(test)]
    pub fn visible_rows(&self, cx: &App) -> Vec<String> {
        self.list
            .read(cx)
            .delegate()
            .rows
            .iter()
            .map(|row| match row {
                SearchRow::Note { slug, matches, .. } => format!("{slug} ({matches})"),
                SearchRow::Line { text, .. } => format!("  {text}"),
            })
            .collect()
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .px_2()
            .child(List::new(&self.list).search_placeholder("Search notes…"))
    }
}

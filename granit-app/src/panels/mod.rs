//! The sidebar panels that browse the cave beside the explorer: full-text
//! search, the todos of every note, the tags, the favorite notes, the note
//! templates, the agent's skills and tasks, and the calendar of daily notes.
//!
//! The sidebar shows the calendar below the panel selected in the icon rail
//! ([`SidebarTab`]): the explorer and the [`SearchPanel`], [`TodosPanel`],
//! [`TagsPanel`], [`FavoritesPanel`], [`TemplatesPanel`] and
//! [`AgentFilesPanel`]. Each panel
//! asks the workspace to open a note with [`PanelEvent::OpenNote`] (with the
//! spot to reveal for a search or todo match), a template with
//! [`PanelEvent::OpenTemplate`], or a skill or task with
//! [`PanelEvent::OpenAgentDoc`]; the todos panel asks it to toggle a todo with
//! [`PanelEvent::ToggleTodo`], so the open note's pending edits are written
//! first, and the agent files panel to run a task in the chat with
//! [`PanelEvent::RunTask`]. The queries are the core's; the list panels run them on the
//! background executor, and only while shown: a cave change marks a hidden
//! panel stale and it reruns its query once shown again ([`Freshness`]).
//!
//! Beside the panels this module holds what several sidebar views share:
//! the inline rename of a row ([`InlineRename`], used by the explorer and
//! the templates and agent files panels), the error line those views fill
//! from an operation's result ([`report`]), and the shown/stale bookkeeping
//! of the panels that only read while shown ([`Freshness`]).

pub mod agent_files;
pub mod calendar;
pub mod favorites;
pub mod search;
pub mod tags;
pub mod templates;
pub mod todos;

#[cfg(test)]
mod tests;

use gpui::{
    div, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Subscription, Window,
};
use gpui_kit::component::{
    input::{InputEvent, InputState},
    ActiveTheme as _, Icon, IconName,
};
use granit_core::cave::CaveError;
use granit_types::TodoItem;
use log::warn;

use crate::assets::AppIcon;
use crate::events::AgentDocKind;
use crate::note_view::Reveal;
use crate::ui;

pub use agent_files::AgentFilesPanel;
pub use calendar::CalendarPanel;
pub use favorites::FavoritesPanel;
pub use search::SearchPanel;
pub use tags::TagsPanel;
pub use templates::TemplatesPanel;
pub use todos::TodosPanel;

/// What a panel asks of the workspace.
#[derive(Clone, Debug)]
pub enum PanelEvent {
    /// Open `slug`, then reveal `reveal` in it.
    OpenNote {
        slug: String,
        reveal: Option<Reveal>,
    },
    /// Toggle this todo in its note; `checked` is its state as listed.
    ToggleTodo { item: TodoItem, checked: bool },
    /// Open the note template `slug` in the editor.
    OpenTemplate(String),
    /// Open the agent skill or task `name` in the editor.
    OpenAgentDoc { kind: AgentDocKind, name: String },
    /// Run the task `name` in the chat, as `/name` sent with no input.
    RunTask { name: String },
}

/// The sidebar's panels, in the icon rail's order.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SidebarTab {
    /// The note tree.
    #[default]
    Notes,
    Search,
    Todos,
    Tags,
    Favorites,
    Templates,
    /// The agent's skills and tasks.
    Agent,
}

impl SidebarTab {
    pub const ALL: [SidebarTab; 7] = [
        SidebarTab::Notes,
        SidebarTab::Search,
        SidebarTab::Todos,
        SidebarTab::Tags,
        SidebarTab::Favorites,
        SidebarTab::Templates,
        SidebarTab::Agent,
    ];

    /// The element id of the tab's button in the icon rail.
    pub fn rail_id(self) -> &'static str {
        match self {
            SidebarTab::Notes => "tab-notes",
            SidebarTab::Search => "tab-search",
            SidebarTab::Todos => "tab-todos",
            SidebarTab::Tags => "tab-tags",
            SidebarTab::Favorites => "tab-favorites",
            SidebarTab::Templates => "tab-templates",
            SidebarTab::Agent => "tab-agent",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SidebarTab::Notes => "Notes",
            SidebarTab::Search => "Search",
            SidebarTab::Todos => "Todos",
            SidebarTab::Tags => "Tags",
            SidebarTab::Favorites => "Favorites",
            SidebarTab::Templates => "Templates",
            SidebarTab::Agent => "Agent files",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            SidebarTab::Notes => Icon::new(AppIcon::FolderTree),
            SidebarTab::Search => Icon::new(IconName::Search),
            SidebarTab::Todos => Icon::new(AppIcon::ListTodo),
            SidebarTab::Tags => Icon::new(AppIcon::Tag),
            SidebarTab::Favorites => Icon::new(IconName::Star),
            SidebarTab::Templates => Icon::new(AppIcon::NotepadTextDashed),
            SidebarTab::Agent => Icon::new(AppIcon::Bot),
        }
    }
}

/// The debug selector of a panel's empty line, for tests.
pub(crate) const EMPTY_SELECTOR: &str = "panel-empty";

/// What an empty list shows instead of rows.
pub(crate) fn empty_message(text: impl Into<SharedString>, cx: &App) -> impl IntoElement {
    div()
        .debug_selector(|| EMPTY_SELECTOR.into())
        .px_3()
        .py_2()
        .text_size(ui::TEXT_META)
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Show the result of an operation in a view's error line: clear `error`
/// on success, set it (and log it) on failure. The value of a success is
/// handed back.
pub(crate) fn report<T>(
    error: &mut Option<SharedString>,
    action: &str,
    result: Result<T, CaveError>,
) -> Option<T> {
    match result {
        Ok(value) => {
            *error = None;
            Some(value)
        }
        Err(err) => {
            warn!("{action} failed: {err}");
            *error = Some(format!("{action} failed: {err}").into());
            None
        }
    }
}

/// A row being renamed inline: which one (`key`), its name before the
/// rename, and the text input that replaces the row's label.
///
/// The view that starts it holds it, and with it the subscription to the
/// input: Enter or the input losing focus call the view's commit, and
/// dropping the rename (a commit, a cancel) ends the subscription. Escape
/// is the view's to handle, on the row it draws the input in.
pub(crate) struct InlineRename<K> {
    key: K,
    name: String,
    input: Entity<InputState>,
    _events: Subscription,
}

impl<K> InlineRename<K> {
    /// Start renaming `key`, whose current name is `name`: an input holding
    /// it, focused with its text selected. Enter or leaving the input runs
    /// `on_commit` on the view.
    pub(crate) fn start<V: 'static>(
        key: K,
        name: String,
        on_commit: impl Fn(&mut V, &mut Context<V>) + 'static,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name.clone()));
        let events = cx.subscribe_in(&input, window, move |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur) {
                on_commit(this, cx);
            }
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        Self {
            key,
            name,
            input,
            _events: events,
        }
    }

    /// What is being renamed.
    pub(crate) fn key(&self) -> &K {
        &self.key
    }

    /// The text input the row shows instead of its label.
    pub(crate) fn input(&self) -> &Entity<InputState> {
        &self.input
    }

    /// The typed name, trimmed; `None` when it is empty or the name the
    /// rename started from, which changes nothing.
    pub(crate) fn take_new_name(&self, cx: &App) -> Option<String> {
        let new_name = self.input.read(cx).value().trim().to_string();
        (!new_name.is_empty() && new_name != self.name).then_some(new_name)
    }
}

/// Whether a panel that reads only while shown must read now.
///
/// A cave change while the panel is shown reads at once; while it is
/// hidden, the panel is marked stale and reads when it is shown again.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Freshness {
    visible: bool,
    stale: bool,
}

impl Freshness {
    /// A panel that has read nothing yet: it reads when first shown.
    pub(crate) fn unread() -> Self {
        Self {
            visible: false,
            stale: true,
        }
    }

    /// The panel was shown or hidden. True when it must read now: it is
    /// shown and stale (then it is no longer stale).
    pub(crate) fn show(&mut self, visible: bool) -> bool {
        self.visible = visible;
        visible && std::mem::take(&mut self.stale)
    }

    /// The cave changed. True when the panel must read now, because it is
    /// shown; a hidden panel is marked stale instead.
    pub(crate) fn changed(&mut self) -> bool {
        if !self.visible {
            self.stale = true;
        }
        self.visible
    }
}

/// The error line under a panel, when its last operation failed.
pub(crate) fn error_line(error: Option<SharedString>, cx: &App) -> Option<impl IntoElement> {
    error.map(|error| {
        div()
            .flex_none()
            .px_3()
            .py_2()
            .text_size(ui::TEXT_META)
            .text_color(cx.theme().danger)
            .child(error)
    })
}

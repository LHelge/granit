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
//! panel stale and it reruns its query once shown again.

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
    div, App, InteractiveElement as _, IntoElement, ParentElement as _, SharedString, Styled as _,
};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use granit_types::TodoItem;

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

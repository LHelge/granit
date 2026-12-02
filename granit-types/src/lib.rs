//! Types shared by the core and the app: the cave config (`config`,
//! `agent`, `backup`), notes and their frontmatter (`document`), the note
//! icon catalog (`icons`), the app's build metadata (`metadata`) and the
//! [`Secret`] that holds keys. Data and the rules about its values only;
//! file I/O and behaviour that needs a cave live in `granit-core`.

mod agent;
mod backup;
mod config;
mod document;
mod icons;
mod metadata;
mod secret;

pub use agent::{
    AgentConfig, AgentDocInfo, AgentMode, AttachedNote, ConfigError, ModelInfo, ProviderConfig,
    ProviderEntry, RagConfig, ReasoningEffort, ToolCallInfo, ToolInfo, ToolsConfig, WebFetchConfig,
    WebSearchConfig, DEFAULT_SYSTEM_PROMPT_TEMPLATE, EMBEDDING_MODELS,
};
pub use backup::{BackupConfig, BackupStage, RestoreStage, RestoreTarget};
pub use config::{
    folder_setting, Accent, AppConfig, DarkFlavour, FontConfig, PanelConfig, SidebarConfig,
    SizeRange, ThemeChoice, ICON_SIZE, RAIL_ICON_SIZE, SIDEBAR_ITEM_SIZE,
};
pub use document::{ContentMatch, Document, DocumentMeta, Frontmatter, TagMap, TodoItem, TodoList};
pub use icons::{resolve_note_icon, search_note_icons, NoteIconEntry, NOTE_ICONS};
pub use metadata::AppMetadata;
pub use secret::Secret;

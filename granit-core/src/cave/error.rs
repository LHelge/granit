#[derive(Debug, thiserror::Error)]
pub enum CaveError {
    #[error("No cave is currently open")]
    NoCaveOpen,

    #[error("Note not found: {0}")]
    NotFound(String),

    #[error("Folder not found: {0}")]
    FolderNotFound(String),

    /// A call (from the agent's tools) that asks for nothing or for
    /// something contradictory; the message says what to pass instead.
    #[error("Invalid arguments: {0}")]
    InvalidArguments(String),

    #[error("Template not found: {0}")]
    TemplateNotFound(String),

    #[error("Note already exists: {0}")]
    AlreadyExists(String),

    #[error("Template already exists: {0}")]
    TemplateAlreadyExists(String),

    #[error(
        "Two notes share the name \"{slug}\" (note names ignore case); rename one of: {}",
        .paths.join(", ")
    )]
    DuplicateSlug { slug: String, paths: Vec<String> },

    #[error("Duplicate template slug \"{slug}\" found at {paths:?}")]
    DuplicateTemplateSlug { slug: String, paths: Vec<String> },

    #[error("Duplicate link target \"{slug}\": heading anchor in \"{anchor_note}\" collides with {conflict}")]
    DuplicateAnchor {
        slug: String,
        anchor_note: String,
        conflict: String,
    },

    #[error("Presentation template not found: {0}")]
    PresentationNotFound(String),

    #[error("Presentation template already exists: {0}")]
    PresentationAlreadyExists(String),

    #[error("Note {0} has no presentation template set")]
    NoPresentation(String),

    #[error("Window error: {0}")]
    Window(String),

    #[error("Task not found: {0}")]
    TaskNotFound(String),

    #[error("Task already exists: {0}")]
    TaskAlreadyExists(String),

    #[error("Skill not found: {0}")]
    SkillNotFound(String),

    #[error("Skill already exists: {0}")]
    SkillAlreadyExists(String),

    #[error("Invalid skill name: {0}")]
    InvalidSkillName(String),

    #[error("Invalid note name: {0}")]
    InvalidName(String),

    #[error("Exhausted slug range for base name: {0}")]
    SlugExhausted(String),

    #[error("Text to replace not found in note")]
    EditNotFound,

    #[error("Line {0} is not a todo checkbox")]
    InvalidTodoLine(usize),

    /// The agent's `toggle_todo` on a note whose body has staged edits.
    #[error("Note {0} has unreviewed changes, so toggle_todo cannot change it; change the checkbox with edit_note instead, which is staged with the rest")]
    TodoInStagedNote(String),

    #[error("IO error: {0}")]
    Io(String),

    #[error("YAML parse error: {0}")]
    Yaml(String),

    #[error("Template render error: {0}")]
    TemplateRender(String),

    #[error("Clipboard error: {0}")]
    Clipboard(String),

    /// A review operation on the agent's staged edits failed.
    #[error(transparent)]
    Pending(#[from] super::pending::PendingError),
}

impl From<std::io::Error> for CaveError {
    fn from(e: std::io::Error) -> Self {
        CaveError::Io(e.to_string())
    }
}

impl From<serde_yml::Error> for CaveError {
    fn from(e: serde_yml::Error) -> Self {
        CaveError::Yaml(e.to_string())
    }
}

impl From<tera::Error> for CaveError {
    fn from(e: tera::Error) -> Self {
        CaveError::TemplateRender(e.to_string())
    }
}

impl serde::Serialize for CaveError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

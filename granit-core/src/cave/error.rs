//! [`CaveError`], the one error of every cave operation.
//!
//! Each variant's message is written for the user (and the agent, whose
//! tools hand it to the model as is): it names the note, folder or template
//! by the name the user knows and holds nothing secret. Lower-level errors
//! (I/O, YAML, Tera, the staged edits' [`PendingError`](super::PendingError))
//! join through `#[from]`, so `?` converts them.

/// Why a cave operation failed.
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
    Io(#[from] std::io::Error),

    #[error("YAML parse error: {0}")]
    Yaml(#[from] serde_yml::Error),

    #[error("Template render error: {0}")]
    TemplateRender(#[from] tera::Error),

    /// A rename moved files, the write after it failed, and moving them
    /// back failed too: `what` (say, `skill "x"`) may be left half-renamed.
    #[error(
        "Renaming {what} failed and could not be undone, so it may be left half-renamed: {write}; undoing the rename failed: {rollback}"
    )]
    RollbackFailed {
        what: String,
        write: Box<CaveError>,
        rollback: std::io::Error,
    },

    /// Cave work moved off the async runtime (`spawn_blocking`) panicked or
    /// was cancelled before it returned.
    #[error("The cave operation stopped before it finished: {0}")]
    Task(#[from] tokio::task::JoinError),

    /// A review operation on the agent's staged edits failed.
    #[error(transparent)]
    Pending(#[from] super::pending::PendingError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_rollback_names_both_failures_and_the_half_renamed_state() {
        let err = CaveError::RollbackFailed {
            what: "skill \"a\" to \"b\"".into(),
            write: Box::new(std::io::Error::other("disk full").into()),
            rollback: std::io::Error::other("busy"),
        };
        let text = err.to_string();
        assert!(text.contains("skill \"a\" to \"b\""), "{text}");
        assert!(text.contains("half-renamed"), "{text}");
        assert!(text.contains("disk full"), "{text}");
        assert!(text.contains("busy"), "{text}");
    }

    #[test]
    fn io_errors_keep_their_typed_source() {
        let err: CaveError = std::io::Error::from(std::io::ErrorKind::NotFound).into();
        assert!(
            matches!(&err, CaveError::Io(io) if io.kind() == std::io::ErrorKind::NotFound),
            "{err:?}"
        );
        assert!(std::error::Error::source(&err).is_some());
    }
}

//! Host-agnostic core of Granit.
//!
//! Everything that does not depend on the UI host lives here: the cave model
//! and its indexes (`cave`), markdown rendering (`markdown`), the month grids
//! of the daily-note calendar (`calendar`), the AI agent with
//! its tools and RAG index (`agent`), encrypted backups (`backup`), and the
//! shared state the host keeps for the open cave (`state`), config changes
//! from a settings UI (`config`), the open-cave flow and the RAG index build
//! (`open`), the presentation server that shows a note's slides in the
//! browser (`present`), the `granit://` URLs rendered HTML
//! links to (`urls`), and the packaged app's self-update (`updater`). The
//! GPUI app in `granit-app/` calls it directly; this crate must never depend
//! on a UI host.

pub mod agent;
pub mod backup;
pub mod calendar;
pub mod cave;
pub mod config;
pub mod markdown;
pub mod open;
pub mod present;
pub mod state;
pub mod updater;
pub mod urls;

pub use state::{with_shared_cave, CoreState, SharedCave};

#[cfg(test)]
mod module_docs_tests;

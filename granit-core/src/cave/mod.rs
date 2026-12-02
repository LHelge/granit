//! The cave: a directory of markdown notes plus its `.granit/` directory,
//! and every read and write of it.
//!
//! [`Cave`] holds the root path and in-memory indexes built by one scan
//! ([`Cave::ensure_scanned`], lazily, or [`Cave::open`]): notes (slug →
//! path), backlinks, broken links, heading anchors, templates, skills, agent
//! tasks and presentation templates. Its methods are split by subject over
//! the child modules (`notes`, `folders`, `templates`, `images`, …); this
//! file holds the scan, the config file and the path rules they share.
//!
//! Invariants every method keeps:
//!
//! - **Slug identity.** A note's filename stem is its slug, identity and
//!   title; frontmatter never overrides it. Slugs are unique across the
//!   whole cave and matched case-insensitively (`lookup_slug`, never the
//!   case-sensitive `notes` map), so a scan that finds two stems differing
//!   only by case refuses to open the cave. Heading anchors share that
//!   namespace.
//! - **Indexes in sync.** A mutation updates every index it affects before
//!   it returns: the notes map on create, rename, move and delete; the
//!   backlinks, broken links and anchors (`rebuild_link_indexes`) whenever a
//!   body or a slug changes; the template, skill, task and presentation maps
//!   on their own operations; and the shared [`PendingEdits`], whose entries
//!   follow a rename and are dropped with a deleted note. The RAG index is
//!   the app's to update, from what the method returns.
//! - **Containment.** No path leaves the cave: names and folder paths are
//!   validated, and a path that may lead through a symlink is checked
//!   against the canonical root (`check_containment`). Hidden directories
//!   and `.granit/` are not scanned for notes.
//!
//! Decisions and their reasons are in `architecture/core.md`.

mod agent_docs;
pub mod conversation;
mod error;
mod folders;
mod header;
mod helpers;
mod images;
mod listing;
mod notes;
pub mod pending;
mod presentations;
mod resolved_link;
mod search;
mod tags;
mod templates;
mod todos;

pub use conversation::{HeldWith, SavedConversation};
pub use error::CaveError;
pub use folders::{
    ancestor_folders, entry_name, parent_folder, path_below_folder, path_in_folder, same_folder,
    FolderContents,
};
use granit_types::AppConfig;
pub use header::{normalize_tag, normalize_tags, DocumentHeader, HeaderEdit};
pub use helpers::write_atomic;
use helpers::{ensure_md_extension, numbered_name, validate_folder_path, validate_name};
pub use helpers::{Document, DocumentMeta};
pub use images::{ImageCopy, NewImage, SavedImage};
pub use listing::{NoteFilter, NoteListEntry, NoteListing, NoteSort};
pub use notes::{append_to_body, BrokenLink};
pub use pending::{
    Change, PendingEdits, PendingError, PendingSummary, ReviewPolicy, SharedPendingEdits,
    WordRanges,
};
pub use presentations::{PresentationChoice, BUILTIN_CSS, PRESENTATIONS_DIR, STARTER_CSS};
pub use resolved_link::ResolvedLink;
pub use search::{ContentSearch, LineMatch, NoteMatches};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub use granit_types::ContentMatch;

/// A cave — an open directory of markdown notes.
#[derive(Debug)]
pub struct Cave {
    path: PathBuf,
    /// In-memory index: slug → absolute path. Populated at open and kept in
    /// sync by create / delete / rename / update operations.
    /// Slug uniqueness is enforced globally across all subdirectories.
    notes: HashMap<String, PathBuf>,
    /// In-memory reverse wiki-link index: target slug → source slugs.
    backlinks: HashMap<String, Vec<String>>,
    /// Wiki-link targets used somewhere in the cave that resolve to neither a
    /// note nor an anchor (broken links). Deduplicated case-insensitively,
    /// keeping the first-seen spelling; sorted; each with its source notes.
    /// Rebuilt with `backlinks`.
    broken_links: Vec<BrokenLink>,
    /// In-memory index: heading anchor id → owning note slug. Populated from
    /// `# Heading {#id}` attributes. Shares the global slug namespace with notes.
    anchors: HashMap<String, String>,
    /// In-memory index: template slug → absolute path inside `.granit/templates`.
    templates: HashMap<String, PathBuf>,
    /// In-memory index: skill name → absolute path of its `SKILL.md` inside
    /// `.granit/agent/skills/<name>/`.
    skills: HashMap<String, PathBuf>,
    /// In-memory index: task slug → absolute path inside `.granit/agent/tasks`.
    tasks: HashMap<String, PathBuf>,
    /// In-memory index: presentation template slug → absolute path of its
    /// `.css` file inside `.granit/presentations`.
    presentations: HashMap<String, PathBuf>,
    /// Slug of the note currently open in the editor, if any.
    active_slug: Option<String>,
    /// Whether the notes/backlinks/templates indexes have been populated.
    scanned: bool,
    /// The agent's staged edits, shared with the `CoreState` that installs
    /// this cave (`attach_pending_edits`); renames and deletes keep them in
    /// step.
    pending: SharedPendingEdits,
}

impl Cave {
    /// Create a cave handle for the given directory without scanning its
    /// contents. Only the path is stored; the notes, backlinks, and templates
    /// indexes remain empty until [`Self::ensure_scanned`] (or
    /// [`Self::open`]) is called.
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            notes: HashMap::new(),
            backlinks: HashMap::new(),
            broken_links: Vec::new(),
            anchors: HashMap::new(),
            templates: HashMap::new(),
            skills: HashMap::new(),
            tasks: HashMap::new(),
            presentations: HashMap::new(),
            active_slug: None,
            scanned: false,
            pending: SharedPendingEdits::default(),
        }
    }

    /// The agent's staged edits of this cave's notes.
    pub fn pending_edits(&self) -> &SharedPendingEdits {
        &self.pending
    }

    /// Share `pending` as this cave's staging area (the `CoreState`'s, when
    /// it installs the cave).
    pub fn attach_pending_edits(&mut self, pending: SharedPendingEdits) {
        self.pending = pending;
    }

    /// The body the agent's next edit of `slug` builds on: its staged
    /// proposal when it has one, else the body on disk.
    pub fn staged_or_disk_body(&self, slug: &str) -> Result<String, CaveError> {
        if let Some(body) = self.pending.lock().staged_body(slug) {
            return Ok(body);
        }
        Ok(self.read_note(slug)?.content)
    }

    /// Stage `proposed` as the new body of `slug` for the user's review
    /// instead of writing it (the agent's edits with `agent.review_edits`
    /// on). The note must exist.
    pub fn stage_note_body(&self, slug: &str, proposed: &str) -> Result<(), CaveError> {
        let disk = self.read_note(slug)?.content;
        self.pending.lock().stage(slug, &disk, proposed);
        Ok(())
    }

    /// Whether the agent's body edit of the note `slug` is staged for review under `policy` rather than written: never
    /// with the review off; always for a note that already has a staged
    /// edit, wherever it is now, so the new edit merges into it; otherwise
    /// unless the note lies in the brain folder ([`path_in_folder`] of its
    /// cave-relative path). Lock order: takes the pending edits' lock, so
    /// call it with the cave lock held or none, never with that one.
    pub fn stages_agent_edit(&self, slug: &str, policy: &ReviewPolicy) -> Result<bool, CaveError> {
        if !policy.reviews() {
            return Ok(false);
        }
        if self.pending.lock().contains(slug) {
            return Ok(true);
        }
        let Some(brain) = policy.brain_folder() else {
            return Ok(true);
        };
        let abs = self
            .lookup_slug(slug)
            .and_then(|slug| self.notes.get(slug))
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))?;
        Ok(!path_in_folder(&self.slash_path(abs), brain))
    }

    /// Populate the in-memory indexes (notes, backlinks, templates) by
    /// recursively scanning the cave directory. This is a no-op if the cave
    /// has already been scanned.
    pub fn ensure_scanned(&mut self) -> Result<(), CaveError> {
        if self.scanned {
            return Ok(());
        }
        self.notes = Self::scan_recursive(&self.path, &self.path)?;
        // Strict: a duplicate anchor (vs a note or another anchor) refuses to open.
        let (anchors, collision) = Self::collect_anchors(&self.notes);
        if let Some(err) = collision {
            return Err(err);
        }
        self.anchors = anchors;
        (self.backlinks, self.broken_links) = Self::build_link_graph(&self.notes, &self.anchors);
        self.templates = Self::scan_templates(&self.templates_dir())?;
        self.skills = Self::scan_skills(&self.agent_skills_dir())?;
        // Tasks are a flat markdown directory, same shape as templates.
        self.tasks = Self::scan_templates(&self.agent_tasks_dir())?;
        self.presentations = Self::scan_presentations(&self.presentations_dir())?;
        self.scanned = true;
        Ok(())
    }

    /// Open a cave at the given directory path. Eagerly scans recursively for
    /// `.md` files to populate the in-memory notes index.
    ///
    /// Returns an error if two files share the same slug (filename without `.md`).
    pub fn open(path: PathBuf) -> Result<Self, CaveError> {
        let mut cave = Self::new(path);
        cave.ensure_scanned()?;
        Ok(cave)
    }

    pub fn config_path(&self) -> PathBuf {
        self.path.join(".granit").join("config.yml")
    }

    pub fn templates_dir(&self) -> PathBuf {
        self.path.join(".granit").join("templates")
    }

    pub fn agent_dir(&self) -> PathBuf {
        self.path.join(".granit").join("agent")
    }

    pub fn system_prompt_path(&self) -> PathBuf {
        self.agent_dir().join("system.md")
    }

    pub fn agent_skills_dir(&self) -> PathBuf {
        self.agent_dir().join("skills")
    }

    pub fn agent_tasks_dir(&self) -> PathBuf {
        self.agent_dir().join("tasks")
    }

    /// Create `.granit/` and, when the cave has no config yet, write the
    /// default one; an existing config is left as it is.
    pub fn ensure_config(&self) -> Result<(), CaveError> {
        std::fs::create_dir_all(self.path.join(".granit"))?;

        let path = self.config_path();
        if !path.exists() {
            self.save_config(&AppConfig::default())?;
        }

        Ok(())
    }

    /// The cave's config, with its one-time migrations
    /// ([`AgentConfig::migrate_reasoning`](granit_types::AgentConfig::migrate_reasoning))
    /// applied (in memory; [`Self::load_and_migrate_config`] also writes
    /// them).
    pub fn load_config(&self) -> Result<AppConfig, CaveError> {
        self.read_config().map(|(config, _)| config)
    }

    /// [`Self::load_config`], saving the config when a migration changed it,
    /// so it runs once per cave. For the open-cave flow; a cave that cannot
    /// be written still opens (the migration is then applied again on the
    /// next load, to the same effect).
    pub fn load_and_migrate_config(&self) -> Result<AppConfig, CaveError> {
        let (config, migrated) = self.read_config()?;
        if migrated {
            if let Err(err) = self.save_config(&config) {
                log::warn!("Failed to save the migrated config: {err}");
            }
        }
        Ok(config)
    }

    /// The config and whether a migration changed it.
    fn read_config(&self) -> Result<(AppConfig, bool), CaveError> {
        let path = self.config_path();
        match std::fs::read_to_string(&path) {
            Ok(contents) => {
                // serde_yml 0.0.13 rejects fully empty documents; an empty
                // config.yml must keep meaning "all defaults".
                if contents.trim().is_empty() {
                    return Ok((AppConfig::default(), false));
                }
                let mut config: AppConfig = serde_yml::from_str(&contents)?;
                config.active_cave = None;
                let migrated = config.agent.migrate_reasoning();
                Ok((config, migrated))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok((AppConfig::default(), false)),
            Err(e) => Err(e.into()),
        }
    }

    /// Write `config` atomically to the cave's `.granit/config.yml`, without
    /// its `active_cave` (which is never stored in a cave).
    pub fn save_config(&self, config: &AppConfig) -> Result<(), CaveError> {
        let mut stored = config.clone();
        stored.active_cave = None;
        let yaml = serde_yml::to_string(&stored)?;
        helpers::write_atomic(&self.config_path(), yaml)?;
        Ok(())
    }

    fn ensure_templates_dir(&self) -> Result<PathBuf, CaveError> {
        let path = self.templates_dir();
        std::fs::create_dir_all(&path)?;
        Ok(path)
    }

    /// Recursively scan `dir` for `.md` files and return a slug → absolute-path map.
    ///
    /// Subdirectories starting with `.` (hidden) are skipped, as is `.granit/`.
    /// Returns an error if two files share the same slug, ignoring case
    /// (`Volvo.md` and `volvo.md` collide), naming both files.
    fn scan_recursive(cave_root: &Path, dir: &Path) -> Result<HashMap<String, PathBuf>, CaveError> {
        let mut found: HashMap<String, (String, PathBuf)> = HashMap::new();
        Self::scan_notes_into(cave_root, dir, &mut found)?;
        Ok(found.into_values().collect())
    }

    /// Add the notes under `dir` to `found`, keyed by lowercased stem with
    /// the stem as written and the absolute path as value.
    fn scan_notes_into(
        cave_root: &Path,
        dir: &Path,
        found: &mut HashMap<String, (String, PathBuf)>,
    ) -> Result<(), CaveError> {
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let p = entry.path();
            let name = entry.file_name();

            if p.is_dir() {
                // Skip hidden dirs, which include the cave config dir.
                if name.to_string_lossy().starts_with('.') {
                    continue;
                }
                Self::scan_notes_into(cave_root, &p, found)?;
            } else if p.is_file() && p.extension().is_some_and(|ext| ext == "md") {
                let slug = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                match found.entry(slug.to_lowercase()) {
                    std::collections::hash_map::Entry::Occupied(e) => {
                        let relative = |abs: &Path| {
                            abs.strip_prefix(cave_root)
                                .unwrap_or(abs)
                                .to_string_lossy()
                                .into_owned()
                        };
                        let (existing_slug, existing_path) = e.get();
                        return Err(CaveError::DuplicateSlug {
                            slug: existing_slug.clone(),
                            paths: vec![relative(existing_path), relative(&p)],
                        });
                    }
                    std::collections::hash_map::Entry::Vacant(v) => {
                        v.insert((slug, p));
                    }
                }
            }
        }
        Ok(())
    }

    /// Scan the flat `.granit/templates` directory for markdown template files.
    fn scan_templates(dir: &Path) -> Result<HashMap<String, PathBuf>, CaveError> {
        Self::scan_flat_dir(dir, "md")
    }

    /// Scan a flat directory for files with the given extension and return a
    /// slug (file stem) → absolute-path map. A missing directory is empty.
    fn scan_flat_dir(dir: &Path, extension: &str) -> Result<HashMap<String, PathBuf>, CaveError> {
        if !dir.is_dir() {
            return Ok(HashMap::new());
        }

        let mut templates: HashMap<String, PathBuf> = HashMap::new();
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() || path.extension().is_none_or(|ext| ext != extension) {
                continue;
            }

            let slug = path
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            match templates.entry(slug) {
                std::collections::hash_map::Entry::Occupied(e) => {
                    let existing_rel = e.get().to_string_lossy().into_owned();
                    let new_rel = path.to_string_lossy().into_owned();
                    return Err(CaveError::DuplicateTemplateSlug {
                        slug: e.key().clone(),
                        paths: vec![existing_rel, new_rel],
                    });
                }
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(path);
                }
            }
        }

        Ok(templates)
    }

    /// Return the relative path from `self.path` to `abs_path` as a `PathBuf`.
    pub fn relative_path(&self, abs_path: &Path) -> PathBuf {
        abs_path
            .strip_prefix(&self.path)
            .unwrap_or(abs_path)
            .to_path_buf()
    }

    /// The directory `abs_dir` as a cave-relative path with forward slashes
    /// (`""` for the cave root). Used as the base for resolving relative
    /// image sources when rendering a file that lives in that directory.
    pub fn relative_dir(&self, abs_dir: &Path) -> String {
        self.slash_path(abs_dir)
    }

    /// The file or folder `abs` as a cave-relative path joined with forward
    /// slashes on every platform (`""` for the cave root), as
    /// [`DocumentMeta::relative_path`] holds it.
    fn slash_path(&self, abs: &Path) -> String {
        self.relative_path(abs)
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/")
    }

    /// Cave-relative directory containing the note `slug`, for image
    /// resolution. See [`Cave::relative_dir`].
    pub fn note_dir(&self, slug: &str) -> Result<String, CaveError> {
        let abs = self.note_path(slug)?;
        Ok(self.relative_dir(abs.parent().unwrap_or(&self.path)))
    }

    /// Look up a note slug by name (case-insensitive).
    ///
    /// Returns the stored slug if found, `None` otherwise. Designed to be passed
    /// as a closure to `markdown::resolve_wiki_links`.
    pub fn lookup_slug(&self, name: &str) -> Option<&str> {
        Self::lookup_slug_in_notes(&self.notes, name)
    }

    /// Whether a note named `name` exists, ignoring case: a slug is unique
    /// across the cave case-insensitively, so `Volvo` is taken by `volvo`.
    fn slug_taken(&self, name: &str) -> bool {
        self.lookup_slug(name).is_some()
    }

    fn lookup_slug_in_notes<'a>(
        notes: &'a HashMap<String, PathBuf>,
        name: &str,
    ) -> Option<&'a str> {
        let lower = name.to_lowercase();
        notes
            .keys()
            .find(|slug| slug.to_lowercase() == lower)
            .map(String::as_str)
    }

    /// Resolve a wiki-link target name (case-insensitive) to the note it
    /// opens: a note name to its canonical slug, a heading anchor id to the
    /// note declaring it and the anchor. Notes take precedence over anchors.
    /// Returns `None` for unresolved (broken) links.
    pub fn resolve_link(&self, name: &str) -> Option<ResolvedLink> {
        Self::resolve_link_in(&self.notes, &self.anchors, name)
    }

    fn resolve_link_in(
        notes: &HashMap<String, PathBuf>,
        anchors: &HashMap<String, String>,
        name: &str,
    ) -> Option<ResolvedLink> {
        if let Some(slug) = Self::lookup_slug_in_notes(notes, name) {
            return Some(ResolvedLink::note(slug));
        }
        let lower = name.to_lowercase();
        anchors
            .iter()
            .find(|(anchor_id, _)| anchor_id.to_lowercase() == lower)
            .map(|(anchor_id, note_slug)| ResolvedLink::anchor(note_slug, anchor_id))
    }

    /// Every heading anchor id with the slug of the note declaring it, in no
    /// particular order. Reads the index directly, unlike a
    /// [`Cave::resolve_link`] per anchor, which scans every note and anchor.
    pub fn anchor_notes(&self) -> impl Iterator<Item = (&str, &str)> {
        self.anchors
            .iter()
            .map(|(id, note)| (id.as_str(), note.as_str()))
    }

    /// All broken wiki-link targets used across the cave, for link completion.
    pub fn list_broken_links(&self) -> Vec<String> {
        self.broken_links
            .iter()
            .map(|link| link.target.clone())
            .collect()
    }

    /// The broken wiki-link targets with the notes that use each, sorted by
    /// target like [`Cave::list_broken_links`]. Built from the notes on disk.
    pub fn broken_links(&self) -> &[BrokenLink] {
        &self.broken_links
    }

    /// Resolve a slug case-insensitively, returning the canonical stored slug.
    ///
    /// Returns `CaveError::NotFound` if no note matches.
    pub fn resolve_slug(&self, slug: &str) -> Result<String, CaveError> {
        self.lookup_slug(slug)
            .map(String::from)
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))
    }

    /// The root directory of this cave.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Slug → absolute path map for all notes in the cave.
    pub fn note_paths(&self) -> &HashMap<String, PathBuf> {
        &self.notes
    }

    /// Set the slug of the note currently open in the editor.
    pub fn set_active_slug(&mut self, slug: Option<String>) {
        self.active_slug = slug;
    }

    /// Get the slug of the note currently open in the editor.
    pub fn active_slug(&self) -> Option<&str> {
        self.active_slug.as_deref()
    }

    /// The canonical slug of the note `slug` names ([`Cave::resolve_slug`]),
    /// or, without one, of the note open in the editor: what the agent's
    /// tools with an optional `slug` act on. No note open is
    /// [`CaveError::NotFound`].
    pub fn resolve_slug_or_active(&self, slug: Option<&str>) -> Result<String, CaveError> {
        match slug {
            Some(slug) => self.resolve_slug(slug),
            None => self.active_slug().map(str::to_string).ok_or_else(|| {
                CaveError::NotFound("no note is currently open in the editor".to_string())
            }),
        }
    }

    /// Resolve the slug for a new note, handling `"untitled"` auto-numbering.
    fn resolve_new_slug(&self, name: &str) -> Result<String, CaveError> {
        if name == "untitled" {
            numbered_name(name, |candidate| self.slug_taken(candidate))
        } else if self.slug_taken(name) {
            Err(CaveError::AlreadyExists(ensure_md_extension(name)))
        } else {
            Ok(name.to_string())
        }
    }

    /// Resolve the target directory for a new note.
    ///
    /// Priority: explicit `folder` > daily note default folder > cave root.
    fn resolve_target_dir(
        &self,
        folder: Option<&Path>,
        daily_config: Option<&AppConfig>,
    ) -> Result<PathBuf, CaveError> {
        if let Some(f) = folder {
            self.existing_folder(f)
        } else if let Some(config) = daily_config {
            self.daily_folder(&config.daily_note_folder)
        } else {
            Ok(self.path.clone())
        }
    }

    /// The absolute path of the existing folder `rel` (relative to the cave
    /// root): [`CaveError::InvalidName`] for a path that is not a plain
    /// relative folder path (see [`validate_folder_path`]) or that leads out
    /// of the cave, [`CaveError::FolderNotFound`] when no directory is there.
    fn existing_folder(&self, rel: &Path) -> Result<PathBuf, CaveError> {
        validate_folder_path(rel)?;
        let abs = self.path.join(rel);
        if !abs.is_dir() {
            return Err(CaveError::FolderNotFound(
                rel.to_string_lossy().into_owned(),
            ));
        }
        self.check_containment(&abs)?;
        Ok(abs)
    }

    /// The path of the note `slug`, as indexed (the exact slug, not matched
    /// case-insensitively): [`CaveError::InvalidName`] for a name that is no
    /// note name, [`CaveError::NotFound`] when there is no such note.
    fn note_path(&self, slug: &str) -> Result<&PathBuf, CaveError> {
        validate_name(slug)?;
        self.notes
            .get(slug)
            .ok_or_else(|| CaveError::NotFound(slug.to_string()))
    }

    /// The metadata of the note at `abs`: its slug and cave-relative path,
    /// without reading the file.
    fn note_meta(&self, abs: &Path) -> DocumentMeta {
        let slug = abs
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        DocumentMeta::new(slug, self.slash_path(abs))
    }

    /// [`Cave::note_meta`] with the icon and favorite flag read from the
    /// note's frontmatter; a file that cannot be read leaves them `None`.
    fn note_meta_with_frontmatter(&self, abs: &Path) -> DocumentMeta {
        let mut meta = self.note_meta(abs);
        if let Ok(raw) = std::fs::read_to_string(abs) {
            let md = crate::markdown::Markdown::new(&raw);
            meta.icon = md.icon();
            meta.favorite = md.favorite();
        }
        meta
    }

    /// Verify that `abs_path` is contained within the cave root by comparing
    /// canonical paths. Walks up to the nearest existing ancestor so this works
    /// for paths that are about to be created as well as paths that already exist.
    /// Returns `CaveError::InvalidName` if the path escapes the cave root.
    fn check_containment(&self, abs_path: &Path) -> Result<(), CaveError> {
        let canonical_root = std::fs::canonicalize(&self.path)?;
        let mut candidate = abs_path;
        let canonical_candidate = loop {
            if candidate.exists() {
                break std::fs::canonicalize(candidate)?;
            }
            candidate = candidate
                .parent()
                .ok_or_else(|| CaveError::InvalidName("path escapes the cave root".to_string()))?;
        };
        if !canonical_candidate.starts_with(&canonical_root) {
            return Err(CaveError::InvalidName(
                "path escapes the cave root".to_string(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use granit_types::ReasoningEffort;

    /// A cave whose config holds what Granit 0.13 wrote, the user never
    /// having picked a reasoning effort.
    fn cave_with_unmigrated_auto_effort() -> (tempfile::TempDir, Cave) {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        std::fs::create_dir_all(dir.path().join(".granit")).unwrap();
        std::fs::write(
            cave.config_path(),
            "agent:\n  max_turns: 9\n  reasoning: auto\n",
        )
        .unwrap();
        (dir, cave)
    }

    #[test]
    fn an_unmigrated_stored_auto_effort_loads_as_medium() {
        let (_dir, cave) = cave_with_unmigrated_auto_effort();

        assert_eq!(
            cave.load_config().unwrap().agent.reasoning,
            ReasoningEffort::Medium
        );
    }

    #[test]
    fn migrating_a_stored_auto_effort_writes_medium_and_the_marker() {
        let (_dir, cave) = cave_with_unmigrated_auto_effort();

        let config = cave.load_and_migrate_config().unwrap();
        assert_eq!(config.agent.reasoning, ReasoningEffort::Medium);
        assert_eq!(config.agent.max_turns, 9, "nothing else changes");
        let yaml = std::fs::read_to_string(cave.config_path()).unwrap();
        assert!(yaml.contains("reasoning: medium"), "{yaml}");
        assert!(yaml.contains("reasoning_migrated: true"), "{yaml}");
    }

    #[test]
    fn auto_picked_after_the_migration_survives_reopening() {
        let (_dir, cave) = cave_with_unmigrated_auto_effort();
        let mut config = cave.load_and_migrate_config().unwrap();

        config.agent.reasoning = ReasoningEffort::Auto;
        cave.save_config(&config).unwrap();
        let reopened = cave.load_and_migrate_config().unwrap();
        assert_eq!(reopened.agent.reasoning, ReasoningEffort::Auto);
        assert!(std::fs::read_to_string(cave.config_path())
            .unwrap()
            .contains("reasoning: auto"));
    }

    #[test]
    fn a_stored_effort_other_than_auto_loads_unchanged() {
        let (_dir, cave) = cave_with_unmigrated_auto_effort();

        std::fs::write(cave.config_path(), "agent:\n  reasoning: high\n").unwrap();
        assert_eq!(
            cave.load_config().unwrap().agent.reasoning,
            ReasoningEffort::High
        );
    }

    #[test]
    fn a_new_caves_config_is_already_marked_migrated() {
        assert!(AppConfig::default().agent.reasoning_migrated);
    }

    #[test]
    fn ensuring_the_config_writes_a_default_yaml() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.ensure_config().unwrap();

        let config_path = dir.path().join(".granit/config.yml");
        assert!(config_path.exists());

        let config = cave.load_config().unwrap();
        assert_eq!(config.theme, "system");
        assert_eq!(config.daily_note_folder, "Daily");
    }

    #[test]
    fn an_empty_config_file_loads_the_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        std::fs::create_dir_all(dir.path().join(".granit")).unwrap();
        std::fs::write(cave.config_path(), "").unwrap();

        let config = cave.load_config().unwrap();
        assert_eq!(config.theme, "system");
        assert_eq!(config.daily_note_folder, "Daily");
    }

    #[test]
    fn saving_the_config_leaves_out_the_active_cave() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();

        let config = AppConfig {
            theme: "latte".to_string(),
            active_cave: Some("/tmp/cave".to_string()),
            ..AppConfig::default()
        };

        cave.save_config(&config).unwrap();

        let stored = std::fs::read_to_string(cave.config_path()).unwrap();
        assert!(!stored.contains("active_cave"));
        assert!(!stored.contains("/tmp/cave"));

        let loaded = cave.load_config().unwrap();
        assert_eq!(loaded.theme, "latte");
        assert!(loaded.active_cave.is_none());
    }

    #[test]
    fn each_cave_keeps_its_own_config() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();

        let cave_a = Cave::open(dir_a.path().to_path_buf()).unwrap();
        let cave_b = Cave::open(dir_b.path().to_path_buf()).unwrap();
        cave_a.ensure_config().unwrap();
        cave_b.ensure_config().unwrap();

        cave_a
            .save_config(&AppConfig {
                theme: "latte".to_string(),
                daily_note_folder: "Journal".to_string(),
                ..AppConfig::default()
            })
            .unwrap();
        cave_b
            .save_config(&AppConfig {
                theme: "forest".to_string(),
                daily_note_folder: "Daily Notes".to_string(),
                ..AppConfig::default()
            })
            .unwrap();

        let loaded_a = cave_a.load_config().unwrap();
        let loaded_b = cave_b.load_config().unwrap();

        assert_eq!(loaded_a.theme, "latte");
        assert_eq!(loaded_a.daily_note_folder, "Journal");
        assert_eq!(loaded_b.theme, "forest");
        assert_eq!(loaded_b.daily_note_folder, "Daily Notes");
    }

    #[test]
    fn open_refuses_two_notes_with_the_same_name_in_different_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("dup.md"), "root").unwrap();
        std::fs::write(dir.path().join("sub/dup.md"), "sub").unwrap();

        let err = Cave::open(dir.path().to_path_buf()).unwrap_err();
        assert!(
            matches!(err, CaveError::DuplicateSlug { ref slug, .. } if slug == "dup"),
            "expected DuplicateSlug error, got: {err:?}"
        );
    }

    #[test]
    fn open_refuses_two_notes_whose_names_differ_only_by_case() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("Volvo.md"), "root").unwrap();
        std::fs::write(dir.path().join("sub/volvo.md"), "sub").unwrap();

        let err = Cave::open(dir.path().to_path_buf()).unwrap_err();
        let CaveError::DuplicateSlug { slug, mut paths } = err else {
            panic!("expected DuplicateSlug error, got: {err:?}");
        };
        assert_eq!(slug.to_lowercase(), "volvo");
        paths.sort();
        let sub_path = Path::new("sub").join("volvo.md");
        assert_eq!(
            paths,
            vec![
                "Volvo.md".to_string(),
                sub_path.to_string_lossy().into_owned()
            ]
        );
    }

    #[test]
    fn duplicate_slug_message_names_both_files() {
        let err = CaveError::DuplicateSlug {
            slug: "volvo".into(),
            paths: vec!["Volvo.md".into(), "sub/volvo.md".into()],
        };
        let message = err.to_string();
        assert!(message.contains("Volvo.md"), "{message}");
        assert!(message.contains("sub/volvo.md"), "{message}");
    }

    #[test]
    fn note_and_relative_dirs_are_slash_paths_from_the_cave_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("a/b")).unwrap();
        std::fs::write(dir.path().join("root.md"), "").unwrap();
        std::fs::write(dir.path().join("a/b/nested.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(cave.note_dir("root").unwrap(), "");
        assert_eq!(cave.note_dir("nested").unwrap(), "a/b");
        assert_eq!(
            cave.relative_dir(&cave.templates_dir()),
            ".granit/templates"
        );
        assert_eq!(cave.relative_dir(dir.path()), "");
        assert!(matches!(
            cave.note_dir("missing"),
            Err(CaveError::NotFound(_))
        ));
    }

    #[test]
    fn note_meta_has_the_stem_and_a_slash_joined_relative_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("folder/sub")).unwrap();
        std::fs::write(
            dir.path().join("folder/sub/bar.md"),
            "---\nicon: Star\nfavorite: true\n---\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        let abs = dir.path().join("folder").join("sub").join("bar.md");

        let meta = cave.note_meta(&abs);
        assert_eq!(meta.slug, "bar");
        assert_eq!(meta.relative_path, "folder/sub/bar.md");
        assert!(meta.icon.is_none() && meta.favorite.is_none());

        let meta = cave.note_meta_with_frontmatter(&abs);
        assert_eq!(meta.icon.as_deref(), Some("Star"));
        assert_eq!(meta.favorite, Some(true));
        // A file that cannot be read leaves the frontmatter fields unset.
        let missing = cave.note_meta_with_frontmatter(&dir.path().join("gone.md"));
        assert_eq!(missing.relative_path, "gone.md");
        assert!(missing.icon.is_none());
    }

    #[test]
    fn existing_folder_refuses_a_file_a_missing_folder_and_an_escape() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("file.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.existing_folder(Path::new("sub")).unwrap(),
            dir.path().join("sub")
        );
        for missing in ["file.md", "nope"] {
            assert!(matches!(
                cave.existing_folder(Path::new(missing)),
                Err(CaveError::FolderNotFound(_))
            ));
        }
        for invalid in ["..", "../x", ".hidden", ""] {
            assert!(matches!(
                cave.existing_folder(Path::new(invalid)),
                Err(CaveError::InvalidName(_))
            ));
        }
    }

    // ── resolve_slug / lookup_slug ─────────────────────────────────────────

    #[test]
    fn resolving_an_exact_slug_returns_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("my-note.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(cave.resolve_slug("my-note").unwrap(), "my-note");
    }

    #[test]
    fn resolving_a_slug_in_any_case_returns_the_stored_spelling() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("my-note.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        // Regardless of casing, the canonical stored slug is returned.
        assert_eq!(cave.resolve_slug("MY-NOTE").unwrap(), "my-note");
        assert_eq!(cave.resolve_slug("My-Note").unwrap(), "my-note");
        assert_eq!(cave.resolve_slug("my-NOTE").unwrap(), "my-note");
    }

    #[test]
    fn resolving_a_missing_slug_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        let err = cave.resolve_slug("missing").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn resolve_slug_or_active_takes_the_slug_given_else_the_open_note() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Given.md"), "").unwrap();
        std::fs::write(dir.path().join("open.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.set_active_slug(Some("open".to_string()));
        assert_eq!(cave.resolve_slug_or_active(Some("given")).unwrap(), "Given");
        assert_eq!(cave.resolve_slug_or_active(None).unwrap(), "open");
        let err = cave.resolve_slug_or_active(Some("missing")).unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)), "{err:?}");
    }

    #[test]
    fn resolve_slug_or_active_without_an_open_note_says_so() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        let err = cave.resolve_slug_or_active(None).unwrap_err();
        assert_eq!(
            err.to_string(),
            "Note not found: no note is currently open in the editor"
        );
    }

    #[test]
    fn looking_up_a_slug_ignores_case_and_returns_the_stored_spelling() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Project-Alpha.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        // lookup_slug used during wiki-link resolution
        assert_eq!(cave.lookup_slug("project-alpha"), Some("Project-Alpha"));
        assert_eq!(cave.lookup_slug("PROJECT-ALPHA"), Some("Project-Alpha"));
        assert!(cave.lookup_slug("project-beta").is_none());
    }

    // ── Heading anchors ────────────────────────────────────────────────────

    #[test]
    fn a_heading_anchor_resolves_to_its_note_and_fragment() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Car brands.md"),
            "# Volvo {#volvo}\n\nbla\n\n# SAAB {#saab}\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // Notes still take precedence and resolve to the note alone.
        assert_eq!(
            cave.resolve_link("Car brands"),
            Some(ResolvedLink::note("Car brands"))
        );
        // Anchors resolve to their note and anchor, case-insensitively.
        assert_eq!(
            cave.resolve_link("Volvo"),
            Some(ResolvedLink::anchor("Car brands", "volvo"))
        );
        assert_eq!(
            cave.resolve_link("saab"),
            Some(ResolvedLink::anchor("Car brands", "saab"))
        );
        assert!(cave.resolve_link("Ford").is_none());

        let mut owned: Vec<(&str, &str)> = cave.anchor_notes().collect();
        owned.sort();
        assert_eq!(
            owned,
            [("saab", "Car brands"), ("volvo", "Car brands")],
            "each anchor with the note declaring it"
        );
    }

    #[test]
    fn a_note_name_holding_a_hash_resolves_to_that_note_and_its_anchors() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("C# notes.md"),
            "# Heading {#Heading}\n\n# Deep {#a#b}\n",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.resolve_link("c# NOTES"),
            Some(ResolvedLink::note("C# notes"))
        );
        assert_eq!(
            cave.resolve_link("heading"),
            Some(ResolvedLink::anchor("C# notes", "Heading"))
        );
        // An anchor id that holds `#` itself stays whole.
        assert_eq!(
            cave.resolve_link("a#b"),
            Some(ResolvedLink::anchor("C# notes", "a#b"))
        );
        assert!(cave.resolve_link("C").is_none());
    }

    // ── Broken links ───────────────────────────────────────────────────────

    #[test]
    fn opening_lists_unresolved_link_targets_once_each_sorted() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Home.md"),
            "# Anchor {#anchor}\n\n[[Existing]] [[Missing note|label]] [[anchor]]\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("Existing.md"), "[[missing NOTE]] [[Other]]").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // Resolved notes and anchors are excluded; broken targets are
        // deduplicated case-insensitively (first-seen spelling, by note
        // order) and sorted.
        assert_eq!(
            cave.list_broken_links(),
            vec!["missing NOTE".to_string(), "Other".to_string()]
        );
    }

    #[test]
    fn broken_links_carry_the_notes_that_use_them() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("b.md"), "[[Gone]] and [[gone|again]]\n").unwrap();
        std::fs::write(dir.path().join("A.md"), "[[GONE]] `[[in code]]`\n").unwrap();
        std::fs::write(dir.path().join("c.md"), "[[b]] [[Nowhere]]\n").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(
            cave.broken_links(),
            [
                BrokenLink {
                    target: "GONE".to_string(),
                    sources: vec!["A".to_string(), "b".to_string()],
                },
                BrokenLink {
                    target: "Nowhere".to_string(),
                    sources: vec!["c".to_string()],
                },
            ]
        );
    }

    #[test]
    fn creating_the_missing_note_mends_its_broken_link() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Home.md"), "[[Missing]]").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(cave.list_broken_links(), vec!["Missing".to_string()]);

        cave.create_note("Missing", None, None).unwrap();
        assert!(cave.list_broken_links().is_empty());
    }

    #[test]
    fn open_refuses_an_anchor_named_like_a_note() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Volvo.md"), "the car").unwrap();
        std::fs::write(dir.path().join("Brands.md"), "# Volvo {#volvo}\n").unwrap();

        let err = Cave::open(dir.path().to_path_buf()).unwrap_err();
        assert!(
            matches!(err, CaveError::DuplicateAnchor { ref slug, .. } if slug == "volvo"),
            "expected DuplicateAnchor, got: {err:?}"
        );
    }

    #[test]
    fn open_refuses_one_anchor_declared_in_two_notes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "# X {#dup}\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "# Y {#dup}\n").unwrap();

        let err = Cave::open(dir.path().to_path_buf()).unwrap_err();
        assert!(
            matches!(err, CaveError::DuplicateAnchor { ref slug, .. } if slug == "dup"),
            "expected DuplicateAnchor, got: {err:?}"
        );
    }
}

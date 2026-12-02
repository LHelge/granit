//! Notes: create, read, save, edit, move, rename and delete, and the
//! wiki-link indexes built from their bodies.
//!
//! Every write that changes an existing note goes through one
//! read-modify-rebuild-write cycle (`rewrite_note`): the body is replaced
//! and only the frontmatter keys the change owns are spliced in
//! (`Markdown::rebuild`), so the rest of the file keeps its bytes. A new
//! note is written by `create_note_in`, with `create_new`, so an existing
//! file is never overwritten.
//!
//! The link indexes (backlinks, broken links, heading anchors) are rebuilt
//! from disk after any change that can affect them (`rebuild_link_indexes`).
//! On a full scan a duplicate anchor refuses to open the cave; after a
//! mutation it is dropped instead, so an edit in progress is never refused.
//! Renaming a note rewrites the wiki-links to it in the other notes.

use super::helpers::{
    ensure_md_extension, normalize_note_name, validate_name, write_atomic, write_new,
};
use super::{Cave, CaveError};
use granit_types::{Document, DocumentMeta};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// A wiki-link target used in the cave that resolves to neither a note nor
/// an anchor ([`Cave::broken_links`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BrokenLink {
    /// The target as first written (targets are grouped case-insensitively,
    /// keeping the spelling of the first note by slug).
    pub target: String,
    /// The slugs of the notes linking to it, sorted case-insensitively.
    pub sources: Vec<String>,
}

/// `body` with `text` added at its end (the agent's `append_note`): after
/// exactly one blank line, or as the whole body when `body` holds nothing
/// but whitespace. Blank lines at the end of `body` are replaced by that one;
/// `text` ends with one line break. Its line breaks follow the body's: CRLF
/// when the body has a `\r\n`, else LF.
pub fn append_to_body(body: &str, text: &str) -> String {
    let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
    let text = text.replace("\r\n", "\n");
    let text = text.trim_end_matches('\n');
    let text = if eol == "\n" {
        text.to_string()
    } else {
        text.replace('\n', eol)
    };
    if body.trim().is_empty() {
        return format!("{text}{eol}");
    }
    // Trailing blank lines, but not the trailing spaces of the last line.
    let mut kept = body.trim_end_matches(['\r', '\n']);
    while let Some((head, last)) = kept.rsplit_once('\n') {
        if !last.trim().is_empty() {
            break;
        }
        kept = head.trim_end_matches('\r');
    }
    format!("{kept}{eol}{eol}{text}{eol}")
}

/// The outcome of a note-rewrite closure: the new body plus optional
/// frontmatter changes, as accepted by [`crate::markdown::Markdown::rebuild`].
#[derive(Default)]
struct NoteRewrite {
    body: String,
    tags: Option<Vec<String>>,
    icon: Option<String>,
    favorite: Option<bool>,
    presentation: Option<String>,
}

impl Cave {
    /// Shared read→modify→rebuild→write cycle for note mutations.
    ///
    /// Validates and resolves `slug`, reads the raw file, lets `f` derive the
    /// new body (and optional frontmatter changes) from it, rebuilds the file
    /// splicing only the changed frontmatter keys (see
    /// [`crate::markdown::Markdown::rebuild`]), writes it atomically unless
    /// nothing changed, and returns
    /// metadata for the rewritten note. Callers whose change can affect
    /// wiki-links must call `rebuild_link_indexes()` afterwards.
    fn rewrite_note(
        &self,
        slug: &str,
        f: impl FnOnce(&str) -> Result<NoteRewrite, CaveError>,
    ) -> Result<DocumentMeta, CaveError> {
        let abs_path = self.note_path(slug)?;

        let raw = std::fs::read_to_string(abs_path)?;
        let rewrite = f(&raw)?;
        let updated = crate::markdown::Markdown::new(&raw).rebuild(
            &rewrite.body,
            rewrite.tags,
            rewrite.icon,
            rewrite.favorite,
            rewrite.presentation,
        );
        // An unchanged note is not written at all.
        if updated != raw {
            write_atomic(abs_path, updated.as_str())?;
        }

        let mut meta = self.note_meta(abs_path);
        let updated_md = crate::markdown::Markdown::new(&updated);
        meta.icon = updated_md.icon();
        meta.favorite = updated_md.favorite();
        Ok(meta)
    }

    /// Create a new note in this cave, optionally inside `folder` (relative path
    /// from cave root) and optionally seeded from a template slug. Returns the
    /// metadata of the created note.
    ///
    /// If `name` is `"untitled"` and the slug already exists anywhere in the cave,
    /// a numeric suffix is appended (`untitled-2`, `untitled-3`, …).
    /// Any other duplicate slug returns `CaveError::AlreadyExists`.
    pub fn create_note(
        &mut self,
        name: &str,
        folder: Option<&Path>,
        template_slug: Option<&str>,
    ) -> Result<DocumentMeta, CaveError> {
        // The slug is the filename stem: "foo.md" must mean the note "foo",
        // not a note indexed under the slug "foo.md".
        let name = normalize_note_name(name);
        validate_name(name)?;

        let slug = self.resolve_new_slug(name)?;

        let daily_config = crate::calendar::slug_date(&slug)
            .map(|_| self.load_config())
            .transpose()?;

        let target_dir = self.resolve_target_dir(folder, daily_config.as_ref())?;

        let effective_template_slug = template_slug.map(str::to_string).or_else(|| {
            daily_config
                .as_ref()
                .and_then(|config| config.daily_note_template_slug.clone())
        });

        // A note created as a daily note gets the daily note's icon.
        let fallback_icon = daily_config
            .is_some()
            .then_some(super::templates::DAILY_NOTE_ICON);
        let final_path = self.create_note_in(
            &target_dir,
            &slug,
            effective_template_slug.as_deref(),
            fallback_icon,
        )?;
        Ok(self.note_meta(&final_path))
    }

    /// Create the note `slug` (free, and checked by the caller) in the
    /// existing folder `dir`, checked by the caller to lie inside the cave,
    /// seeded from the template `template_slug`: its rendered body, tags,
    /// icon (`fallback_icon` when it has none) and presentation, under
    /// fresh frontmatter. A missing template or one that fails to render
    /// is an error, and nothing is written. Returns the note's path.
    ///
    /// [`Cave::create_note`] and the daily note
    /// ([`Cave::open_daily_note_for_date`]) both create notes through it.
    pub(super) fn create_note_in(
        &mut self,
        dir: &Path,
        slug: &str,
        template_slug: Option<&str>,
        fallback_icon: Option<&str>,
    ) -> Result<PathBuf, CaveError> {
        let fallback_icon = fallback_icon.map(str::to_string);
        let initial_content = match template_slug {
            Some(template_slug) => {
                let raw = self.read_template_raw(template_slug)?;
                let template = crate::markdown::Markdown::new(&raw);
                let body = super::templates::render_template_body(template.body(), slug)?;
                crate::markdown::Markdown::new_note_with_body(
                    &body,
                    template.tags(),
                    template.icon().or(fallback_icon),
                    template.presentation(),
                )
            }
            None => {
                crate::markdown::Markdown::new_note_with_body("", Vec::new(), fallback_icon, None)
            }
        };
        let final_path = dir.join(ensure_md_extension(slug));
        write_new(&final_path, &initial_content)?;
        self.notes.insert(slug.to_string(), final_path.clone());
        self.rebuild_link_indexes();
        Ok(final_path)
    }

    /// List all `.md` notes in this cave (recursively), sorted by slug.
    ///
    /// Each note's frontmatter is read to populate fields like `icon` and `favorite`.
    pub fn list_notes(&self) -> Result<Vec<DocumentMeta>, CaveError> {
        let mut notes: Vec<DocumentMeta> = self
            .notes
            .values()
            .map(|abs| self.note_meta_with_frontmatter(abs))
            .collect();
        notes.sort_by_key(|n| n.slug.to_lowercase());
        Ok(notes)
    }

    /// The notes marked `favorite` in their frontmatter, sorted as
    /// [`Cave::list_notes`] sorts them. Every note's frontmatter is read.
    pub fn list_favorites(&self) -> Result<Vec<DocumentMeta>, CaveError> {
        let mut notes = self.list_notes()?;
        notes.retain(|meta| meta.favorite.unwrap_or(false));
        Ok(notes)
    }

    /// How many notes the cave has, answered from the in-memory index
    /// without touching the disk.
    pub fn note_count(&self) -> usize {
        self.notes.len()
    }

    /// Read a note by slug. `content` is the body: the file minus its
    /// frontmatter block, byte for byte.
    pub fn read_note(&self, slug: &str) -> Result<Document, CaveError> {
        let abs_path = self.note_path(slug)?;

        let raw = std::fs::read_to_string(abs_path)?;
        let md = crate::markdown::Markdown::new(&raw);
        let body = md.body().to_string();
        let mut meta = self.note_meta(abs_path);
        meta.icon = md.icon();
        meta.favorite = md.favorite();
        Ok(Document {
            meta,
            content: body,
        })
    }

    /// Read the raw file content of a note (including frontmatter).
    pub fn read_note_raw(&self, slug: &str) -> Result<String, CaveError> {
        Ok(std::fs::read_to_string(self.note_path(slug)?)?)
    }

    /// Save a new body to an existing note (looked up by slug).
    ///
    /// `content` is the body as [`Cave::read_note`] returned it, without
    /// frontmatter; the note's existing frontmatter is re-attached. A body
    /// equal to the one on disk writes nothing; otherwise only `modified_at`
    /// changes in the frontmatter.
    pub fn save_note(&mut self, slug: &str, content: &str) -> Result<DocumentMeta, CaveError> {
        let meta = self.rewrite_note(slug, |_raw| {
            Ok(NoteRewrite {
                body: content.to_string(),
                ..Default::default()
            })
        })?;
        self.rebuild_link_indexes();
        Ok(meta)
    }

    /// Set (or, with `Some("")`, clear) a note's presentation template,
    /// leaving the body and the other frontmatter untouched.
    pub fn set_note_presentation(
        &self,
        slug: &str,
        presentation: Option<String>,
    ) -> Result<DocumentMeta, CaveError> {
        self.rewrite_note(slug, |raw| {
            let md = crate::markdown::Markdown::new(raw);
            Ok(NoteRewrite {
                body: md.body().to_string(),
                presentation,
                ..Default::default()
            })
        })
    }

    /// Apply one header edit (a tag, the icon or the favorite flag) to the
    /// note `slug`, keeping its body as it is on disk. Only the edited key
    /// (and `modified_at`) is rewritten; an edit that changes nothing writes
    /// nothing.
    pub fn edit_note_header(
        &self,
        slug: &str,
        edit: super::HeaderEdit,
    ) -> Result<DocumentMeta, CaveError> {
        self.rewrite_note(slug, |raw| {
            let md = crate::markdown::Markdown::new(raw);
            let changes = edit.changes(&md).unwrap_or_default();
            Ok(NoteRewrite {
                body: md.body().to_string(),
                tags: changes.tags,
                icon: changes.icon,
                favorite: changes.favorite,
                presentation: None,
            })
        })
    }

    /// Replace `old_text` with `new_text` in an existing note (looked up by slug).
    /// Fails if `old_text` is not found in the note's content.
    pub fn edit_note(
        &mut self,
        slug: &str,
        old_text: &str,
        new_text: &str,
    ) -> Result<DocumentMeta, CaveError> {
        let meta = self.rewrite_note(slug, |raw| {
            let md = crate::markdown::Markdown::new(raw);
            let body = md.body();
            if !body.contains(old_text) {
                return Err(CaveError::EditNotFound);
            }
            Ok(NoteRewrite {
                body: body.replacen(old_text, new_text, 1),
                ..Default::default()
            })
        })?;
        self.rebuild_link_indexes();
        Ok(meta)
    }

    /// Add `text` at the end of the note `slug`'s body on disk, as
    /// [`append_to_body`] does, keeping its frontmatter.
    pub fn append_note(&mut self, slug: &str, text: &str) -> Result<DocumentMeta, CaveError> {
        let meta = self.rewrite_note(slug, |raw| {
            let md = crate::markdown::Markdown::new(raw);
            Ok(NoteRewrite {
                body: append_to_body(md.body(), text),
                ..Default::default()
            })
        })?;
        self.rebuild_link_indexes();
        Ok(meta)
    }

    /// Delete a note by slug.
    pub fn delete_note(&mut self, slug: &str) -> Result<(), CaveError> {
        std::fs::remove_file(self.note_path(slug)?)?;
        self.notes.remove(slug);
        self.pending.lock().reject_all(slug);
        self.rebuild_link_indexes();
        Ok(())
    }

    /// Move a note to a different folder within the cave.
    ///
    /// `destination` is a relative path from the cave root (e.g. `Path::new("projects")`).
    /// Passing `None` moves the note to the cave root.
    pub fn move_note(
        &mut self,
        slug: &str,
        destination: Option<&Path>,
    ) -> Result<DocumentMeta, CaveError> {
        let old_abs = self.note_path(slug)?.clone();

        let dest_dir = self.note_destination(destination)?;

        let filename = old_abs
            .file_name()
            .ok_or_else(|| CaveError::InvalidName("note has no filename".into()))?;
        let new_abs = dest_dir.join(filename);

        // No-op if already in the target dir.
        if old_abs == new_abs {
            return Ok(self.note_meta_with_frontmatter(&old_abs));
        }

        // Prevent overwriting an existing file at the destination.
        if new_abs.exists() {
            return Err(CaveError::AlreadyExists(
                new_abs.to_string_lossy().into_owned(),
            ));
        }

        std::fs::rename(&old_abs, &new_abs)?;
        self.notes.insert(slug.to_string(), new_abs.clone());

        Ok(self.note_meta_with_frontmatter(&new_abs))
    }

    /// The absolute folder a note moved to `destination` (a relative path
    /// from the cave root, `None` for the root) goes into, once it is known
    /// to be a folder inside the cave.
    fn note_destination(&self, destination: Option<&Path>) -> Result<PathBuf, CaveError> {
        match destination {
            Some(d) => self.existing_folder(d),
            None => Ok(self.path.clone()),
        }
    }

    /// Rename a note, move it to another folder, or both, in one step:
    /// `new_name` is its new name (`None` keeps it), `folder` the folder it
    /// goes to (`None` keeps its folder, an empty path is the cave root).
    ///
    /// Everything that can be checked is checked before anything changes
    /// (the note, the new name and that no note has it, the folder, a file
    /// in the way), so a refused call changes nothing. A rename rewrites the
    /// wiki-links to the note and its staged edits follow it, as
    /// [`Cave::rename_note`] does. Neither given is
    /// [`CaveError::InvalidArguments`].
    pub fn relocate_note(
        &mut self,
        slug: &str,
        new_name: Option<&str>,
        folder: Option<&Path>,
    ) -> Result<DocumentMeta, CaveError> {
        let old_abs = self.note_path(slug)?.clone();
        if new_name.is_none() && folder.is_none() {
            return Err(CaveError::InvalidArguments(
                "nothing to change: give a new name, a folder or both".to_string(),
            ));
        }

        let new_name = new_name.map(normalize_note_name);
        if let Some(name) = new_name {
            validate_name(name)?;
        }
        let renamed = new_name.filter(|name| *name != slug);
        if let Some(name) = renamed {
            // A name differing only in case is this note's own (case-only rename).
            if self.slug_taken(name) && name.to_lowercase() != slug.to_lowercase() {
                return Err(CaveError::AlreadyExists(ensure_md_extension(name)));
            }
        }

        let old_dir = old_abs.parent().unwrap_or(&self.path).to_path_buf();
        let dest_dir = match folder {
            Some(f) if f.as_os_str().is_empty() => self.path.clone(),
            Some(f) => self.note_destination(Some(f))?,
            None => old_dir.clone(),
        };
        let final_abs = match renamed {
            Some(name) => dest_dir.join(ensure_md_extension(name)),
            None => dest_dir.join(old_abs.file_name().unwrap_or_default()),
        };
        // A name that differs only in case is the note itself on a
        // case-insensitive file system, not a file in the way.
        if final_abs != old_abs
            && final_abs.exists()
            && !super::helpers::is_same_file(&final_abs, &old_abs)
        {
            return Err(CaveError::AlreadyExists(
                final_abs.to_string_lossy().into_owned(),
            ));
        }

        let slug = match renamed {
            Some(name) => self.rename_note(slug, name)?.slug,
            None => slug.to_string(),
        };
        if dest_dir == old_dir {
            return self.read_note(&slug).map(|n| n.meta);
        }
        let destination = (dest_dir != self.path).then(|| self.relative_path(&dest_dir));
        match self.move_note(&slug, destination.as_deref()) {
            Ok(meta) => Ok(meta),
            Err(error) => {
                // Put the name back, so a failed call changes nothing.
                if renamed.is_some() {
                    let original = old_abs
                        .file_stem()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    if let Err(undo) = self.rename_note(&slug, &original) {
                        log::warn!("could not undo the rename of {slug} to {original}: {undo}");
                    }
                }
                Err(error)
            }
        }
    }

    /// Rename an existing note in-place (same directory, new filename).
    /// The new slug must not already exist anywhere in the cave.
    pub fn rename_note(
        &mut self,
        old_slug: &str,
        new_name: &str,
    ) -> Result<DocumentMeta, CaveError> {
        let new_name = normalize_note_name(new_name);
        validate_name(old_slug)?;
        validate_name(new_name)?;

        // No-op if nothing changed.
        if old_slug == new_name {
            return self.read_note(old_slug).map(|n| n.meta);
        }

        let old_abs = self.note_path(old_slug)?.clone();

        let new_filename = ensure_md_extension(new_name);
        let new_abs = old_abs
            .parent()
            .unwrap_or(Path::new(""))
            .join(&new_filename);

        // Global uniqueness check, ignoring case; a name differing only in
        // case is this note's own (case-only rename).
        if self.slug_taken(new_name) && new_name.to_lowercase() != old_slug.to_lowercase() {
            return Err(CaveError::AlreadyExists(new_filename));
        }

        std::fs::rename(&old_abs, &new_abs)?;
        self.notes.remove(old_slug);
        self.notes.insert(new_name.to_string(), new_abs.clone());
        self.rewrite_wiki_links_for_rename(old_slug, new_name);
        self.pending.lock().rename_note(old_slug, new_name);
        self.rebuild_link_indexes();

        Ok(self.note_meta_with_frontmatter(&new_abs))
    }

    /// Rewrite wiki-links pointing to `old_slug` across the whole cave so they
    /// point to `new_slug`. Must be called after `self.notes` reflects the
    /// rename, so the renamed note's own self-links are updated too.
    ///
    /// Splices raw bytes (via [`Markdown::rename_wiki_links`]) rather than going
    /// through `Markdown::rebuild`, so each touched note keeps its existing
    /// frontmatter and `modified_at` untouched. Notes with no matching link are
    /// left byte-for-byte unchanged.
    fn rewrite_wiki_links_for_rename(&self, old_slug: &str, new_slug: &str) {
        for abs_path in self.notes.values() {
            let raw = match std::fs::read_to_string(abs_path) {
                Ok(raw) => raw,
                Err(e) => {
                    log::warn!("skipping wiki-link rewrite for {}: {e}", abs_path.display());
                    continue;
                }
            };
            // The whole file read as a body, as before: frontmatter holds
            // no wiki-links, and its bytes are kept either way.
            if let Some(updated) =
                crate::markdown::Markdown::body_only(&raw).rename_wiki_links(old_slug, new_slug)
            {
                if let Err(e) = write_atomic(abs_path, &updated) {
                    log::warn!(
                        "failed to rewrite wiki-links in {}: {e}",
                        abs_path.display()
                    );
                }
            }
        }
    }

    // ── Backlinks and broken links ─────────────────────────────────

    /// Scan every note body once and build both wiki-link indexes: the
    /// backlink graph (resolved targets) and the broken-link list
    /// (unresolved targets, deduplicated case-insensitively keeping the
    /// first-seen spelling, sorted, each with the notes that use it).
    pub(super) fn build_link_graph(
        notes: &HashMap<String, std::path::PathBuf>,
        anchors: &HashMap<String, String>,
    ) -> (HashMap<String, Vec<String>>, Vec<BrokenLink>) {
        let mut backlinks: HashMap<String, HashSet<String>> = HashMap::new();
        // Lowercased target → the first-seen raw spelling and its sources.
        let mut broken: HashMap<String, BrokenLink> = HashMap::new();

        // Deterministic order so "first-seen spelling wins" is stable across runs.
        let mut sources: Vec<(&String, &std::path::PathBuf)> = notes.iter().collect();
        sources.sort_by_key(|(slug, _)| slug.to_lowercase());

        for (source_slug, abs_path) in sources {
            let Ok(raw) = std::fs::read_to_string(abs_path) else {
                continue;
            };

            for target in crate::markdown::Markdown::new(&raw).wiki_link_targets() {
                match Self::resolve_link_in(notes, anchors, &target) {
                    Some(link) => {
                        // Backlinks are note-level: an anchor counts for its note.
                        let target_slug = link.slug;
                        if target_slug == *source_slug {
                            continue;
                        }
                        backlinks
                            .entry(target_slug)
                            .or_default()
                            .insert(source_slug.clone());
                    }
                    None => {
                        if !target.trim().is_empty() {
                            let link =
                                broken
                                    .entry(target.to_lowercase())
                                    .or_insert_with(|| BrokenLink {
                                        target,
                                        sources: Vec::new(),
                                    });
                            // Sources come in sorted order, so a repeat is
                            // the last one.
                            if link.sources.last() != Some(source_slug) {
                                link.sources.push(source_slug.clone());
                            }
                        }
                    }
                }
            }
        }

        let backlinks = backlinks
            .into_iter()
            .map(|(target_slug, source_slugs)| {
                let mut source_slugs: Vec<String> = source_slugs.into_iter().collect();
                source_slugs.sort_by_key(|slug| slug.to_lowercase());
                (target_slug, source_slugs)
            })
            .collect();

        let mut broken: Vec<BrokenLink> = broken.into_values().collect();
        broken.sort_by_key(|link| link.target.to_lowercase());

        (backlinks, broken)
    }

    /// Build the heading-anchor index (anchor id → owning note slug) by scanning
    /// every note body for `{#id}` attributes.
    ///
    /// Anchor ids share the global slug namespace with note slugs, so a
    /// collision (case-insensitive) with a note slug or another anchor is
    /// returned as the second tuple element. The map keeps the first occurrence
    /// in a deterministic (sorted-by-note) order, so callers that ignore the
    /// error still get a consistent index.
    pub(super) fn collect_anchors(
        notes: &HashMap<String, std::path::PathBuf>,
    ) -> (HashMap<String, String>, Option<CaveError>) {
        let mut anchors: HashMap<String, String> = HashMap::new();
        // Lowercased anchor id → first note that declared it.
        let mut seen_lower: HashMap<String, String> = HashMap::new();
        // Lowercased note slug → canonical note slug, for anchor-vs-note clashes.
        let note_lower: HashMap<String, String> = notes
            .keys()
            .map(|slug| (slug.to_lowercase(), slug.clone()))
            .collect();
        let mut collision: Option<CaveError> = None;

        // Deterministic order so "first wins" is stable across runs.
        let mut sources: Vec<(&String, &std::path::PathBuf)> = notes.iter().collect();
        sources.sort_by_key(|a| a.0.to_lowercase());

        for (note_slug, abs_path) in sources {
            let Ok(raw) = std::fs::read_to_string(abs_path) else {
                continue;
            };
            for anchor_id in crate::markdown::Markdown::new(&raw).anchor_ids() {
                let lower = anchor_id.to_lowercase();
                if let Some(note) = note_lower.get(&lower) {
                    collision.get_or_insert_with(|| CaveError::DuplicateAnchor {
                        slug: anchor_id.clone(),
                        anchor_note: note_slug.clone(),
                        conflict: format!("note \"{note}\""),
                    });
                    continue;
                }
                if let Some(first_note) = seen_lower.get(&lower) {
                    collision.get_or_insert_with(|| CaveError::DuplicateAnchor {
                        slug: anchor_id.clone(),
                        anchor_note: note_slug.clone(),
                        conflict: format!("anchor in \"{first_note}\""),
                    });
                    continue;
                }
                seen_lower.insert(lower, note_slug.clone());
                anchors.insert(anchor_id, note_slug.clone());
            }
        }

        (anchors, collision)
    }

    /// Rebuild the anchor and backlink indexes after a note mutation.
    ///
    /// Anchors are rebuilt leniently (collisions are dropped, first wins) so a
    /// duplicate introduced during live editing never blocks the mutation; the
    /// strict check that refuses to open the cave runs only on a full scan.
    pub(super) fn rebuild_link_indexes(&mut self) {
        let (anchors, _collision) = Self::collect_anchors(&self.notes);
        self.anchors = anchors;
        (self.backlinks, self.broken_links) = Self::build_link_graph(&self.notes, &self.anchors);
    }

    /// The slugs of the notes that link to the note `slug` (matched
    /// case-insensitively), by name or by one of its heading anchors,
    /// sorted case-insensitively; a note's links to itself are left out.
    /// [`CaveError::NotFound`] when there is no such note.
    pub fn backlink_slugs(&self, slug: &str) -> Result<Vec<String>, CaveError> {
        let slug = self.resolve_slug(slug)?;
        Ok(self.backlinks.get(&slug).cloned().unwrap_or_default())
    }

    /// [`Cave::backlink_slugs`] as note metadata (icon and favorite read from
    /// each note's frontmatter), sorted by slug case-insensitively.
    pub fn backlink_note_metas(&self, slug: &str) -> Result<Vec<DocumentMeta>, CaveError> {
        let backlink_slugs = self.backlink_slugs(slug)?;
        let mut backlinks: Vec<DocumentMeta> = backlink_slugs
            .into_iter()
            .filter_map(|source_slug| {
                self.notes
                    .get(&source_slug)
                    .map(|abs_path| self.note_meta_with_frontmatter(abs_path))
            })
            .collect();
        backlinks.sort_by_key(|meta| meta.slug.to_lowercase());
        Ok(backlinks)
    }
}

#[cfg(test)]
mod tests {
    use crate::cave::{Cave, CaveError};
    use granit_types::AppConfig;
    use std::path::Path;

    #[test]
    fn list_favorites_keeps_only_the_notes_marked_favorite() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("b.md"), "---\nfavorite: true\n---\nx").unwrap();
        std::fs::write(dir.path().join("sub/A.md"), "---\nfavorite: true\n---\n").unwrap();
        std::fs::write(dir.path().join("c.md"), "---\nfavorite: false\n---\n").unwrap();
        std::fs::write(dir.path().join("d.md"), "plain").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_scanned().unwrap();

        let slugs: Vec<String> = cave
            .list_favorites()
            .unwrap()
            .into_iter()
            .map(|meta| meta.slug)
            .collect();
        assert_eq!(slugs, ["A", "b"]);
    }

    #[test]
    fn appending_leaves_exactly_one_blank_line_in_the_note_line_ending() {
        use super::append_to_body;
        // An empty note gets the text alone.
        assert_eq!(append_to_body("", "- one"), "- one\n");
        assert_eq!(append_to_body("\n \n", "- one\n"), "- one\n");
        // LF: trailing blank lines collapse into one, the text ends with one break.
        assert_eq!(append_to_body("# A", "b"), "# A\n\nb\n");
        assert_eq!(append_to_body("# A\n", "b\nc\n\n"), "# A\n\nb\nc\n");
        assert_eq!(append_to_body("# A  \n\n \n\n", "b"), "# A  \n\nb\n");
        // CRLF: the text's breaks follow the note's.
        assert_eq!(
            append_to_body("# A\r\n\r\n", "b\nc\r\nd"),
            "# A\r\n\r\nb\r\nc\r\nd\r\n"
        );
        // Twice in a row.
        let once = append_to_body("# A\n", "b");
        assert_eq!(append_to_body(&once, "c"), "# A\n\nb\n\nc\n");
    }

    #[test]
    fn append_note_keeps_the_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "---\n# mine\ntags: [a]\ncustom: x\n---\nBody\n";
        std::fs::write(dir.path().join("n.md"), raw).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_scanned().unwrap();
        cave.append_note("n", "More [[b]]").unwrap();
        let written = std::fs::read_to_string(dir.path().join("n.md")).unwrap();
        assert!(
            written.starts_with("---\n# mine\ntags: [a]\ncustom: x\n"),
            "{written}"
        );
        assert!(written.ends_with("---\nBody\n\nMore [[b]]\n"), "{written}");
        assert!(matches!(
            cave.append_note("missing", "x"),
            Err(CaveError::NotFound(_))
        ));
    }

    #[test]
    fn a_note_survives_create_read_save_rename_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_note("hello", None, None).unwrap();
        assert_eq!(meta.slug, "hello");

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);

        let note = cave.read_note("hello").unwrap();
        assert!(note.content.is_empty() || !note.content.contains("---"));

        cave.save_note("hello", "# Updated\nBody").unwrap();
        let note = cave.read_note("hello").unwrap();
        assert!(note.content.contains("# Updated"));
        assert_eq!(note.meta.slug, "hello");

        cave.rename_note("hello", "world").unwrap();
        assert!(cave.read_note("hello").is_err());
        assert!(cave.read_note("world").is_ok());

        cave.delete_note("world").unwrap();
        assert!(cave.read_note("world").is_err());
    }

    #[test]
    fn creating_a_name_ending_in_md_drops_the_suffix() {
        // "foo.md" must create the note "foo" — indexing it under the slug
        // "foo.md" would desync from the file stem on the next rescan.
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_note("foo.md", None, None).unwrap();
        assert_eq!(meta.slug, "foo");
        assert_eq!(meta.relative_path, "foo.md");
        // The note is immediately reachable under its real slug.
        assert!(cave.read_note("foo").is_ok());
        assert!(cave.read_note("foo.md").is_err());
        // Doubled suffixes collapse too.
        let meta = cave.create_note("bar.md.md", None, None).unwrap();
        assert_eq!(meta.slug, "bar");
    }

    #[test]
    fn renaming_to_a_name_ending_in_md_points_links_at_the_bare_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "body").unwrap();
        std::fs::write(dir.path().join("linker.md"), "See [[target]].").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.rename_note("target", "renamed.md").unwrap();

        assert_eq!(meta.slug, "renamed");
        assert!(cave.read_note("renamed").is_ok());
        // Inbound links must point at the real slug, not "renamed.md".
        let linker = std::fs::read_to_string(dir.path().join("linker.md")).unwrap();
        assert_eq!(linker, "See [[renamed]].");
    }

    #[test]
    fn creating_a_note_writes_a_file_with_created_at() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_note("my-note", None, None).unwrap();
        assert_eq!(meta.slug, "my-note");
        assert_eq!(meta.relative_path, "my-note.md");

        let content = std::fs::read_to_string(dir.path().join("my-note.md")).unwrap();
        assert!(content.contains("created_at"));
    }

    #[test]
    fn creating_a_note_in_a_folder_puts_the_file_there() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        std::fs::create_dir(dir.path().join("notes")).unwrap();

        let meta = cave
            .create_note("nested", Some(Path::new("notes")), None)
            .unwrap();
        assert_eq!(meta.slug, "nested");
        assert_eq!(meta.relative_path, "notes/nested.md");
        assert!(dir.path().join("notes/nested.md").exists());
    }

    #[test]
    fn creating_a_note_in_a_missing_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .create_note("note", Some(Path::new("nonexistent")), None)
            .unwrap_err();
        assert!(matches!(err, CaveError::FolderNotFound(_)));
    }

    #[test]
    fn creating_a_note_whose_name_exists_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.create_note("test", None, None).unwrap();
        let err = cave.create_note("test", None, None).unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    #[test]
    fn creating_a_note_whose_name_exists_in_another_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();

        cave.create_note("foo", None, None).unwrap();
        let err = cave
            .create_note("foo", Some(Path::new("sub")), None)
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    #[test]
    fn create_note_differing_only_by_case_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();

        cave.create_note("volvo", None, None).unwrap();
        let err = cave
            .create_note("Volvo", Some(Path::new("sub")), None)
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)), "{err:?}");
        assert!(!dir.path().join("sub/Volvo.md").exists());
    }

    #[test]
    fn untitled_numbering_skips_a_name_taken_in_another_case() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Untitled.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_note("untitled", None, None).unwrap();
        assert_eq!(meta.slug, "untitled-2");
    }

    #[test]
    fn repeated_untitled_notes_are_numbered_from_two() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let m1 = cave.create_note("untitled", None, None).unwrap();
        assert_eq!(m1.slug, "untitled");

        let m2 = cave.create_note("untitled", None, None).unwrap();
        assert_eq!(m2.slug, "untitled-2");

        let m3 = cave.create_note("untitled", None, None).unwrap();
        assert_eq!(m3.slug, "untitled-3");
    }

    #[test]
    fn a_note_from_a_template_takes_its_body_tags_and_icon() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/starter.md"),
            "---\ntags: [template]\nicon: Star\n---\n# {{ slug }}\nBody\n",
        )
        .unwrap();
        cave.templates = Cave::scan_templates(&dir.path().join(".granit/templates")).unwrap();

        let meta = cave
            .create_note("project-kickoff", None, Some("starter"))
            .unwrap();
        let raw = cave.read_note_raw(&meta.slug).unwrap();
        let note = cave.read_note(&meta.slug).unwrap();

        assert_eq!(note.content, "# project-kickoff\nBody\n");
        assert_eq!(note.meta.icon.as_deref(), Some("Star"));
        assert_eq!(
            crate::markdown::Markdown::new(&raw).tags(),
            vec!["template".to_string()]
        );
        assert!(raw.contains("icon: Star"));
        assert!(raw.contains("created_at"));
    }

    #[test]
    fn a_note_from_a_template_inherits_its_presentation() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/slides.md"),
            "---\npresentation: default-dark\n---\n# {{ slug }}\n",
        )
        .unwrap();
        cave.templates = Cave::scan_templates(&dir.path().join(".granit/templates")).unwrap();

        let meta = cave.create_note("talk", None, Some("slides")).unwrap();
        let raw = cave.read_note_raw(&meta.slug).unwrap();
        assert!(
            raw.contains("presentation: default-dark"),
            "should inherit presentation: {raw}"
        );

        // Without a template the field is absent.
        let plain = cave.create_note("plain", None, None).unwrap();
        let raw = cave.read_note_raw(&plain.slug).unwrap();
        assert!(!raw.contains("presentation"), "got: {raw}");
    }

    #[test]
    fn a_daily_note_uses_the_configured_daily_template() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();

        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/daily-template.md"),
            "# {{ date }}\nNext: {{ tomorrow }}\nYesterday: {{ yesterday }}\n{{ weekday }} / {{ weekday_short }}\n",
        )
        .unwrap();
        cave.templates = Cave::scan_templates(&dir.path().join(".granit/templates")).unwrap();
        cave.save_config(&AppConfig {
            daily_note_template_slug: Some("daily-template".to_string()),
            ..AppConfig::default()
        })
        .unwrap();

        let meta = cave.create_note("2024-02-29", None, None).unwrap();
        let note = cave.read_note(&meta.slug).unwrap();

        assert_eq!(meta.relative_path, "Daily/2024-02-29.md");
        assert_eq!(
            note.content,
            "# 2024-02-29\nNext: 2024-03-01\nYesterday: 2024-02-28\nThursday / Thu\n"
        );
    }

    #[test]
    fn a_chosen_template_wins_over_the_daily_template() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();

        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/daily-template.md"),
            "daily {{ date }}\n",
        )
        .unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/manual-template.md"),
            "manual {{ slug }}\n",
        )
        .unwrap();
        cave.templates = Cave::scan_templates(&dir.path().join(".granit/templates")).unwrap();
        cave.save_config(&AppConfig {
            daily_note_template_slug: Some("daily-template".to_string()),
            ..AppConfig::default()
        })
        .unwrap();

        let meta = cave
            .create_note("2024-02-29", None, Some("manual-template"))
            .unwrap();
        let note = cave.read_note(&meta.slug).unwrap();

        assert_eq!(meta.relative_path, "Daily/2024-02-29.md");
        assert_eq!(note.content, "manual 2024-02-29\n");
    }

    #[test]
    fn listing_finds_notes_in_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("alpha.md"), "# Alpha\n").unwrap();
        std::fs::write(dir.path().join("sub/beta.md"), "# Beta\n").unwrap();
        std::fs::write(dir.path().join("not-a-note.txt"), "ignore").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 2);
        let slugs: Vec<_> = notes.iter().map(|n| n.slug.as_str()).collect();
        assert!(slugs.contains(&"alpha"));
        assert!(slugs.contains(&"beta"));

        let beta = notes.iter().find(|n| n.slug == "beta").unwrap();
        assert_eq!(beta.relative_path, "sub/beta.md");
    }

    #[test]
    fn note_count_follows_creates_and_deletes_and_ignores_non_notes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("alpha.md"), "# Alpha\n").unwrap();
        std::fs::write(dir.path().join("sub/beta.md"), "# Beta\n").unwrap();
        std::fs::write(dir.path().join(".hidden/secret.md"), "").unwrap();
        std::fs::write(dir.path().join("not-a-note.txt"), "ignore").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert_eq!(cave.note_count(), 2);

        cave.create_note("gamma", None, None).unwrap();
        assert_eq!(cave.note_count(), 3);
        cave.delete_note("alpha").unwrap();
        assert_eq!(cave.note_count(), 2);
        assert_eq!(cave.note_count(), cave.list_notes().unwrap().len());
    }

    #[test]
    fn listing_skips_hidden_folders() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(".hidden")).unwrap();
        std::fs::write(dir.path().join("visible.md"), "").unwrap();
        std::fs::write(dir.path().join(".hidden/secret.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].slug, "visible");
    }

    #[test]
    fn listing_skips_files_that_are_not_markdown() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "").unwrap();
        std::fs::write(dir.path().join("image.png"), "").unwrap();
        std::fs::write(dir.path().join("readme.txt"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].slug, "note");
    }

    #[test]
    fn listing_carries_the_favorite_and_icon_of_the_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("favorite.md"),
            "---\nfavorite: true\nicon: Star\n---\nBody",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].favorite, Some(true));
        assert_eq!(notes[0].icon.as_deref(), Some("Star"));
    }

    /// A note whose _content_ cannot be read still appears in list_notes.
    #[test]
    #[cfg(unix)]
    fn listing_includes_a_note_that_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let unreadable = dir.path().join("locked.md");
        std::fs::write(&unreadable, "secret").unwrap();
        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o000)).unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].slug, "locked");

        std::fs::set_permissions(&unreadable, std::fs::Permissions::from_mode(0o644)).unwrap();
    }

    #[test]
    fn reading_a_note_returns_its_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.md"), "# Test Note\nBody").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let note = cave.read_note("test").unwrap();
        assert_eq!(note.meta.slug, "test");
        assert!(note.content.contains("Body"));
    }

    #[test]
    fn reading_a_nested_note_gives_its_relative_path() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/deep.md"), "# Deep\nContent").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let note = cave.read_note("deep").unwrap();
        assert_eq!(note.meta.slug, "deep");
        assert_eq!(note.meta.relative_path, "sub/deep.md");
    }

    #[test]
    fn reading_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.read_note("nonexistent").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn reading_a_name_that_leaves_the_cave_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.read_note("../etc/passwd").unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
    }

    #[test]
    fn reading_a_note_gives_its_favorite_and_a_body_without_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("favorite.md"),
            "---\nfavorite: false\n---\nBody",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let note = cave.read_note("favorite").unwrap();
        assert_eq!(note.meta.favorite, Some(false));
        assert_eq!(note.content, "Body");
    }

    #[test]
    fn saving_a_note_writes_its_body() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.md"), "# Old\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.save_note("test", "# New Title\nNew body").unwrap();
        assert_eq!(meta.slug, "test");

        let content = std::fs::read_to_string(dir.path().join("test.md")).unwrap();
        assert!(content.contains("New body"));
    }

    #[test]
    fn saving_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.save_note("missing", "content").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn saving_a_name_that_leaves_the_cave_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.save_note("../escape", "content").unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
    }

    #[test]
    fn editing_a_note_replaces_the_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.md"), "# Hello\nold text here").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.edit_note("test", "old text", "new text").unwrap();
        assert_eq!(meta.slug, "test");

        let content = std::fs::read_to_string(dir.path().join("test.md")).unwrap();
        assert!(content.contains("new text here"));
        assert!(!content.contains("old text"));
    }

    #[test]
    fn editing_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.edit_note("missing", "old", "new").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn editing_text_the_note_lacks_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.md"), "# Hello\nsome content").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .edit_note("test", "nonexistent text", "replacement")
            .unwrap_err();
        assert!(matches!(err, CaveError::EditNotFound));
    }

    #[test]
    fn editing_replaces_only_the_first_occurrence() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("test.md"), "AAA BBB AAA").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.edit_note("test", "AAA", "CCC").unwrap();
        let content = std::fs::read_to_string(dir.path().join("test.md")).unwrap();
        assert_eq!(content, "CCC BBB AAA");
    }

    #[test]
    fn deleting_a_note_removes_its_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("doomed.md"), "# Bye\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert!(dir.path().join("doomed.md").exists());

        cave.delete_note("doomed").unwrap();
        assert!(!dir.path().join("doomed.md").exists());
    }

    #[test]
    fn deleting_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.delete_note("ghost").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn deleting_a_name_that_leaves_the_cave_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.delete_note("../escape").unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)));
    }

    // ── move_note ──────────────────────────────────────────────────

    #[test]
    fn moving_a_note_into_a_subfolder_moves_its_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "# Note").unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.move_note("note", Some(Path::new("sub"))).unwrap();
        assert_eq!(meta.slug, "note");
        assert_eq!(meta.relative_path, "sub/note.md");
        assert!(!dir.path().join("note.md").exists());
        assert!(dir.path().join("sub/note.md").exists());
    }

    #[test]
    fn moving_a_note_without_a_folder_puts_it_at_the_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/note.md"), "# Note").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.move_note("note", None).unwrap();
        assert_eq!(meta.relative_path, "note.md");
        assert!(dir.path().join("note.md").exists());
        assert!(!dir.path().join("sub/note.md").exists());
    }

    #[test]
    fn moving_a_note_to_its_own_folder_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/note.md"), "# Note").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.move_note("note", Some(Path::new("sub"))).unwrap();
        assert_eq!(meta.relative_path, "sub/note.md");
    }

    #[test]
    fn moving_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.move_note("ghost", Some(Path::new("sub"))).unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn moving_a_note_into_a_missing_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .move_note("note", Some(Path::new("nonexistent")))
            .unwrap_err();
        assert!(matches!(err, CaveError::FolderNotFound(_)));
    }

    #[test]
    fn moving_onto_a_file_already_in_the_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.create_note("note", None, None).unwrap();
        std::fs::write(dir.path().join("sub/note.md"), "conflict").unwrap();

        let err = cave.move_note("note", Some(Path::new("sub"))).unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    // ── relocate_note ──────────────────────────────────────────────

    #[test]
    fn relocating_with_a_new_name_renames_in_place_and_rewrites_links() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("sub/old.md"), "# Old\n").unwrap();
        std::fs::write(dir.path().join("links.md"), "See [[old]].\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.relocate_note("old", Some("new"), None).unwrap();
        assert_eq!(meta.slug, "new");
        assert_eq!(meta.relative_path, "sub/new.md");
        assert!(dir.path().join("sub/new.md").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("links.md")).unwrap(),
            "See [[new]].\n"
        );
    }

    #[test]
    fn relocating_moves_to_a_folder_and_an_empty_folder_is_the_root() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("a")).unwrap();
        std::fs::create_dir(dir.path().join("b")).unwrap();
        std::fs::write(dir.path().join("a/note.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave
            .relocate_note("note", None, Some(Path::new("b")))
            .unwrap();
        assert_eq!(meta.relative_path, "b/note.md");
        let meta = cave
            .relocate_note("note", None, Some(Path::new("")))
            .unwrap();
        assert_eq!(meta.relative_path, "note.md");
        assert!(dir.path().join("note.md").exists());
    }

    #[test]
    fn relocating_renames_and_moves_at_once_keeping_staged_edits() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::write(dir.path().join("old.md"), "Body\n").unwrap();
        std::fs::write(dir.path().join("links.md"), "[[old]]\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.stage_note_body("old", "Body\nMore\n").unwrap();

        let meta = cave
            .relocate_note("old", Some("new.md"), Some(Path::new("dest")))
            .unwrap();
        assert_eq!(meta.slug, "new");
        assert_eq!(meta.relative_path, "dest/new.md");
        assert!(!dir.path().join("old.md").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("links.md")).unwrap(),
            "[[new]]\n"
        );
        assert_eq!(cave.staged_or_disk_body("new").unwrap(), "Body\nMore\n");
    }

    #[test]
    fn relocating_to_a_new_case_of_the_name_leaves_one_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("volvo.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.relocate_note("volvo", Some("Volvo"), None).unwrap();
        assert_eq!(meta.slug, "Volvo");
        assert_eq!(meta.relative_path, "Volvo.md");
        let names: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".md"))
            .collect();
        assert_eq!(names, ["Volvo.md"]);
    }

    #[test]
    fn relocate_onto_a_name_differing_only_by_case_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::write(dir.path().join("volvo.md"), "x").unwrap();
        std::fs::write(dir.path().join("note.md"), "y").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .relocate_note("note", Some("Volvo"), Some(Path::new("dest")))
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)), "{err:?}");
        assert!(dir.path().join("note.md").exists());
        assert!(!dir.path().join("dest/Volvo.md").exists());
    }

    #[test]
    fn relocating_without_a_name_or_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("note.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.relocate_note("note", None, None).unwrap_err();
        assert!(matches!(err, CaveError::InvalidArguments(_)));
    }

    #[test]
    fn a_refused_relocation_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("dest")).unwrap();
        std::fs::write(dir.path().join("note.md"), "x").unwrap();
        std::fs::write(dir.path().join("taken.md"), "y").unwrap();
        std::fs::write(dir.path().join("dest/fresh.md"), "z").unwrap();
        std::fs::write(dir.path().join("links.md"), "[[note]]\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // The new name is taken.
        let err = cave.relocate_note("note", Some("taken"), None).unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
        // The folder does not exist: the rename is not done either.
        let err = cave
            .relocate_note("note", Some("other"), Some(Path::new("missing")))
            .unwrap_err();
        assert!(matches!(err, CaveError::FolderNotFound(_)));
        // A note of that name is already in the folder.
        let err = cave
            .relocate_note("note", Some("fresh"), Some(Path::new("dest")))
            .unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));

        assert!(dir.path().join("note.md").exists());
        assert!(!dir.path().join("other.md").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("links.md")).unwrap(),
            "[[note]]\n"
        );
    }

    // ── rename_note ────────────────────────────────────────────────

    #[test]
    fn renaming_a_note_renames_its_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("old.md"), "# Old Note\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.rename_note("old", "new-name").unwrap();
        assert_eq!(meta.slug, "new-name");
        assert_eq!(meta.relative_path, "new-name.md");
        assert!(!dir.path().join("old.md").exists());
        assert!(dir.path().join("new-name.md").exists());
    }

    #[test]
    fn renaming_a_note_to_its_own_name_changes_nothing() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("same.md"), "# Same\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.rename_note("same", "same").unwrap();
        assert_eq!(meta.slug, "same");
        assert!(dir.path().join("same.md").exists());
    }

    #[test]
    fn renaming_onto_an_existing_name_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "# A\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "# B\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.rename_note("a", "b").unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    #[test]
    fn renaming_onto_a_name_in_another_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A\n").unwrap();
        std::fs::write(dir.path().join("sub/b.md"), "# B\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.rename_note("a", "b").unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)));
    }

    #[test]
    fn rename_onto_a_name_differing_only_by_case_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("a.md"), "# A\n").unwrap();
        std::fs::write(dir.path().join("sub/volvo.md"), "# V\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.rename_note("a", "Volvo").unwrap_err();
        assert!(matches!(err, CaveError::AlreadyExists(_)), "{err:?}");
        assert!(dir.path().join("a.md").exists());
        assert!(!dir.path().join("Volvo.md").exists());
    }

    #[test]
    fn rename_changing_only_the_case_of_the_name_works() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("volvo.md"), "x").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.rename_note("volvo", "Volvo").unwrap();
        assert_eq!(meta.slug, "Volvo");
        assert_eq!(meta.relative_path, "Volvo.md");
        assert_eq!(cave.lookup_slug("volvo"), Some("Volvo"));
        assert!(dir.path().join("Volvo.md").exists());
    }

    #[test]
    fn renaming_a_missing_note_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave.rename_note("missing", "new").unwrap_err();
        assert!(matches!(err, CaveError::NotFound(_)));
    }

    #[test]
    fn renaming_rewrites_links_to_the_note_and_its_backlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(
            dir.path().join("source.md"),
            "See [[target]] and [[target|the target]].\n",
        )
        .unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.rename_note("target", "destination").unwrap();

        let source = std::fs::read_to_string(dir.path().join("source.md")).unwrap();
        assert_eq!(
            source,
            "See [[destination]] and [[destination|the target]].\n"
        );
        assert_eq!(
            cave.backlink_slugs("destination").unwrap(),
            vec!["source".to_string()]
        );
    }

    #[test]
    fn renaming_rewrites_a_note_s_links_to_itself() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("foo.md"), "I link to [[foo]] myself.\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.rename_note("foo", "bar").unwrap();

        let bar = std::fs::read_to_string(dir.path().join("bar.md")).unwrap();
        assert_eq!(bar, "I link to [[bar]] myself.\n");
    }

    #[test]
    fn renaming_leaves_links_in_code_blocks_alone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(
            dir.path().join("source.md"),
            "```\n[[target]]\n```\nreal [[target]]\n",
        )
        .unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.rename_note("target", "renamed").unwrap();

        let source = std::fs::read_to_string(dir.path().join("source.md")).unwrap();
        assert_eq!(source, "```\n[[target]]\n```\nreal [[renamed]]\n");
    }

    #[test]
    fn renaming_leaves_a_note_without_links_to_it_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        let other = "---\nmodified_at: \"2026-01-01T00:00:00Z\"\n---\nLinks to [[elsewhere]].\n";
        std::fs::write(dir.path().join("other.md"), other).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.rename_note("target", "renamed").unwrap();

        let after = std::fs::read_to_string(dir.path().join("other.md")).unwrap();
        assert_eq!(after, other);
    }

    // ── header edits ───────────────────────────────────────────────

    #[test]
    fn header_edits_give_a_note_without_frontmatter_a_full_block() {
        use crate::cave::HeaderEdit;
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("legacy.md"), "Legacy body").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_scanned().unwrap();

        cave.edit_note_header(
            "legacy",
            HeaderEdit::SetTags(vec!["legacy".into(), "migrated".into()]),
        )
        .unwrap();
        cave.edit_note_header("legacy", HeaderEdit::Icon(Some("Star".into())))
            .unwrap();
        let meta = cave
            .edit_note_header("legacy", HeaderEdit::Favorite(true))
            .unwrap();
        let raw = std::fs::read_to_string(dir.path().join("legacy.md")).unwrap();

        assert_eq!(meta.icon.as_deref(), Some("Star"));
        assert_eq!(meta.favorite, Some(true));
        assert!(
            raw.starts_with("---\n"),
            "frontmatter should be added: {raw}"
        );
        assert!(
            raw.contains("- legacy") && raw.contains("- migrated"),
            "tags should be persisted: {raw}"
        );
        assert!(
            raw.contains("icon: Star"),
            "icon should be persisted: {raw}"
        );
        assert!(
            raw.contains("favorite: true"),
            "favorite should be persisted: {raw}"
        );
        assert!(
            raw.contains("created_at:"),
            "created_at should be initialized: {raw}"
        );
        assert!(
            raw.contains("modified_at:"),
            "modified_at should be initialized: {raw}"
        );
        assert!(raw.ends_with("---\nLegacy body"), "the body is kept: {raw}");
        assert_eq!(
            crate::markdown::Markdown::new(&raw).tags(),
            vec!["legacy", "migrated"]
        );
    }

    // ── byte-identical round-trips ─────────────────────────────────

    /// A fixture note: slug, path in the test cave, original bytes.
    type FixtureNote = (String, std::path::PathBuf, Vec<u8>);

    /// A cave holding the edge-case fixtures of `tests/fixtures/roundtrip`,
    /// with the original bytes of each note.
    fn fixture_cave() -> (tempfile::TempDir, Cave, Vec<FixtureNote>) {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/roundtrip");
        let dir = tempfile::tempdir().unwrap();
        let mut notes = Vec::new();
        for entry in std::fs::read_dir(&fixtures).unwrap() {
            let path = entry.unwrap().path();
            let bytes = std::fs::read(&path).unwrap();
            let target = dir.path().join(path.file_name().unwrap());
            std::fs::write(&target, &bytes).unwrap();
            let slug = path.file_stem().unwrap().to_string_lossy().into_owned();
            notes.push((slug, target, bytes));
        }
        notes.sort();
        assert!(notes.len() >= 10, "fixtures missing");
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, cave, notes)
    }

    /// The frontmatter block of `raw` without its `modified_at` line.
    fn head_without_modified_at(raw: &str) -> String {
        let body = crate::markdown::Markdown::new(raw).body();
        raw[..raw.len() - body.len()]
            .split_inclusive('\n')
            .filter(|line| !line.starts_with("modified_at:"))
            .collect()
    }

    #[test]
    fn an_unedited_save_leaves_every_fixture_byte_identical() {
        let (_dir, mut cave, notes) = fixture_cave();
        for (slug, path, original) in &notes {
            let body = cave.read_note(slug).unwrap().content;
            cave.save_note(slug, &body).unwrap();
            assert_eq!(&std::fs::read(path).unwrap(), original, "save_note: {slug}");

            // Setting the tags a note already has writes nothing either.
            let raw = String::from_utf8(original.clone()).unwrap();
            let tags = crate::markdown::Markdown::new(&raw).tags();
            cave.edit_note_header(slug, crate::cave::HeaderEdit::SetTags(tags))
                .unwrap();
            assert_eq!(&std::fs::read(path).unwrap(), original, "set tags: {slug}");
        }
    }

    #[test]
    fn a_body_edit_changes_only_the_body_and_modified_at() {
        let (_dir, mut cave, notes) = fixture_cave();
        for (slug, path, original) in &notes {
            let original = String::from_utf8(original.clone()).unwrap();
            let body = cave.read_note(slug).unwrap().content;
            let edited = format!("{body}edited\n");
            cave.save_note(slug, &edited).unwrap();

            let saved = std::fs::read_to_string(path).unwrap();
            assert_eq!(cave.read_note(slug).unwrap().content, edited, "{slug}");
            assert!(saved.ends_with(&edited), "{slug}");
            assert_eq!(
                head_without_modified_at(&saved),
                head_without_modified_at(&original),
                "{slug}"
            );
            let well_formed = crate::markdown::Markdown::new(&original)
                .frontmatter()
                .is_some();
            if well_formed {
                let fm = crate::markdown::Markdown::new(&saved)
                    .frontmatter()
                    .cloned()
                    .unwrap();
                let stamp = fm.modified_at.unwrap();
                assert!(chrono::Utc::now() - stamp < chrono::Duration::minutes(1));
            } else {
                // Malformed (or no) frontmatter is kept verbatim.
                assert_eq!(saved, format!("{original}edited\n"), "{slug}");
            }
        }
    }

    #[test]
    fn fixture_edge_cases_read_with_the_expected_body() {
        let (_dir, cave, _notes) = fixture_cave();
        // A body starting with its own fenced block keeps it.
        let body = cave
            .read_note("Body starts with a yaml block")
            .unwrap()
            .content;
        assert!(body.starts_with("---\nkey: value\n---\n"), "{body}");
        // A paragraph between rules is body, not frontmatter.
        let body = cave.read_note("Rule block at start").unwrap().content;
        assert!(body.starts_with("---\nJust a paragraph"), "{body}");
        // Malformed frontmatter is hidden from the body, not shown or lost.
        let body = cave.read_note("Frontmatter malformed").unwrap().content;
        assert!(body.starts_with("# Frontmatter malformed"), "{body}");
        // CRLF frontmatter is still frontmatter.
        let body = cave.read_note("CRLF frontmatter").unwrap().content;
        assert!(body.starts_with("# CRLF frontmatter\r\n"), "{body:?}");
    }

    #[test]
    fn a_tag_edit_rewrites_only_the_tags_key() {
        let (_dir, mut cave, notes) = fixture_cave();
        let (slug, path, original) = notes
            .iter()
            .find(|(slug, ..)| slug == "Frontmatter unknown keys")
            .unwrap();
        let original = String::from_utf8(original.clone()).unwrap();
        let body = cave.read_note(slug).unwrap().content;
        cave.ensure_scanned().unwrap();
        cave.edit_note_header(
            slug,
            crate::cave::HeaderEdit::SetTags(vec!["inline".into(), "list".into(), "New".into()]),
        )
        .unwrap();

        let saved = std::fs::read_to_string(path).unwrap();
        let expected = original.replace("tags: [inline, list]", "tags: [inline, list, new]");
        assert_eq!(
            head_without_modified_at(&saved),
            head_without_modified_at(&expected)
        );
        assert!(saved.contains("\n# a YAML comment\ntitle: Custom title\naliases: [one, two]\n"));
        assert!(saved.contains("created_at: 2026-11-26T14:00:00Z\n"));
        assert!(saved.ends_with(&body));
    }

    #[test]
    fn a_created_at_with_a_zero_fraction_is_not_reformatted() {
        let dir = tempfile::tempdir().unwrap();
        let raw = "---\ncreated_at: \"2026-11-26T14:00:00.000000Z\"\nmodified_at: \"2026-11-26T14:00:00.000000Z\"\n---\nBody\n";
        std::fs::write(dir.path().join("note.md"), raw).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.save_note("note", "Changed\n").unwrap();
        let saved = std::fs::read_to_string(dir.path().join("note.md")).unwrap();
        assert!(
            saved.starts_with("---\ncreated_at: \"2026-11-26T14:00:00.000000Z\"\nmodified_at: \""),
            "{saved}"
        );
        assert!(!saved.contains("modified_at: \"2026-11-26T14:00:00.000000Z\""));
    }

    // ── backlinks ──────────────────────────────────────────────────

    #[test]
    fn opening_a_cave_indexes_its_backlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source-a.md"), "[[target]]\n").unwrap();
        std::fs::write(dir.path().join("source-b.md"), "[[target]]\n").unwrap();

        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.backlink_slugs("target").unwrap(),
            vec!["source-a".to_string(), "source-b".to_string()]
        );
    }

    #[test]
    fn a_link_to_an_anchor_backlinks_the_note_holding_it() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Section {#section}\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "[[section]]\n").unwrap();

        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // The anchor fragment is stripped: the backlink lands on the note.
        assert_eq!(
            cave.backlink_slugs("target").unwrap(),
            vec!["source".to_string()]
        );
    }

    #[test]
    fn a_link_to_an_anchor_in_a_note_named_with_a_hash_backlinks_that_note() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("C# notes.md"), "# Heading {#heading}\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "See [[heading]].\n").unwrap();

        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.backlink_slugs("C# notes").unwrap(),
            vec!["source".to_string()]
        );
    }

    #[test]
    fn repeated_links_from_one_note_give_one_backlink() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(
            dir.path().join("source.md"),
            "[[target]] and [[target|again]]\n",
        )
        .unwrap();

        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.backlink_slugs("target").unwrap(),
            vec!["source".to_string()]
        );
    }

    #[test]
    fn saving_a_note_updates_the_backlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "No links yet\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert!(cave.backlink_slugs("target").unwrap().is_empty());

        cave.save_note("source", "[[target]]\n").unwrap();

        assert_eq!(
            cave.backlink_slugs("target").unwrap(),
            vec!["source".to_string()]
        );
    }

    #[test]
    fn renaming_a_linking_note_updates_the_backlink_source() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "[[target]]\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.rename_note("source", "renamed-source").unwrap();

        assert_eq!(
            cave.backlink_slugs("target").unwrap(),
            vec!["renamed-source".to_string()]
        );
    }

    #[test]
    fn deleting_a_linking_note_drops_its_backlinks() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("source.md"), "[[target]]\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.delete_note("source").unwrap();

        assert!(cave.backlink_slugs("target").unwrap().is_empty());
    }

    #[test]
    fn deleting_a_folder_drops_the_backlinks_of_its_notes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::write(dir.path().join("target.md"), "# Target\n").unwrap();
        std::fs::write(dir.path().join("sub/source.md"), "[[target]]\n").unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.delete_folder(Path::new("sub")).unwrap();

        assert!(cave.backlink_slugs("target").unwrap().is_empty());
    }
}

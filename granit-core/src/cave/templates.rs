use super::helpers::{
    ensure_md_extension, normalize_note_name, template_meta_from_path, template_meta_with_icon,
    validate_folder_path, validate_name, write_atomic, write_new,
};
use super::{Cave, CaveError};
use crate::calendar::{day_slug, slug_date};
use chrono::Datelike;
use granit_types::{Document, DocumentMeta};
use std::path::{Path, PathBuf};

impl Cave {
    /// Create a new template in `.granit/templates`.
    pub fn create_template(&mut self, name: &str) -> Result<DocumentMeta, CaveError> {
        // The slug is the filename stem: "foo.md" must mean the template
        // "foo", not a template indexed under the slug "foo.md".
        let name = normalize_note_name(name);
        validate_name(name)?;

        let templates_dir = self.ensure_templates_dir()?;
        let base_filename = ensure_md_extension(name);

        let (filename, slug) = if name == "untitled" && self.templates.contains_key("untitled") {
            let mut n = 2u32;
            loop {
                let candidate_slug = format!("untitled-{n}");
                let candidate_file = format!("{candidate_slug}.md");
                if !self.templates.contains_key(&candidate_slug) {
                    break (candidate_file, candidate_slug);
                }
                n = n
                    .checked_add(1)
                    .ok_or_else(|| CaveError::SlugExhausted("untitled".into()))?;
            }
        } else if self.templates.contains_key(name) {
            return Err(CaveError::TemplateAlreadyExists(base_filename));
        } else {
            (base_filename, name.to_string())
        };

        let final_path = templates_dir.join(&filename);
        let initial_content = crate::markdown::Markdown::new_note();
        write_new(&final_path, &initial_content)?;
        self.templates.insert(slug, final_path.clone());

        Ok(template_meta_from_path(&final_path))
    }

    /// List all templates in `.granit/templates`, sorted by slug.
    pub fn list_templates(&self) -> Result<Vec<DocumentMeta>, CaveError> {
        let mut templates: Vec<DocumentMeta> = self
            .templates
            .values()
            .map(|abs| template_meta_with_icon(abs))
            .collect();
        templates.sort_by_key(|t| t.slug.to_lowercase());
        Ok(templates)
    }

    /// Read a template by slug.
    pub fn read_template(&self, slug: &str) -> Result<Document, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .templates
            .get(slug)
            .ok_or_else(|| CaveError::TemplateNotFound(slug.to_string()))?;

        let raw = std::fs::read_to_string(abs_path)?;
        let md = crate::markdown::Markdown::new(&raw);
        let body = md.body().to_string();
        let mut meta = template_meta_from_path(abs_path);
        meta.icon = md.icon();
        Ok(Document {
            meta,
            content: body,
        })
    }

    /// Read the raw file content of a template (including frontmatter).
    pub fn read_template_raw(&self, slug: &str) -> Result<String, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .templates
            .get(slug)
            .ok_or_else(|| CaveError::TemplateNotFound(slug.to_string()))?;
        Ok(std::fs::read_to_string(abs_path)?)
    }

    /// Save new content to an existing template (looked up by slug).
    pub fn save_template(&self, slug: &str, content: &str) -> Result<DocumentMeta, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .templates
            .get(slug)
            .ok_or_else(|| CaveError::TemplateNotFound(slug.to_string()))?;

        let existing_raw = std::fs::read_to_string(abs_path)?;
        let updated =
            crate::markdown::Markdown::rebuild(&existing_raw, content, None, None, None, None);
        if updated != existing_raw {
            write_atomic(abs_path, updated.as_str())?;
        }
        let mut meta = template_meta_from_path(abs_path);
        meta.icon = crate::markdown::Markdown::new(&updated).icon();
        Ok(meta)
    }

    /// Delete a template by slug.
    pub fn delete_template(&mut self, slug: &str) -> Result<(), CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .templates
            .get(slug)
            .ok_or_else(|| CaveError::TemplateNotFound(slug.to_string()))?
            .clone();

        std::fs::remove_file(&abs_path)?;
        self.templates.remove(slug);
        Ok(())
    }

    /// Rename an existing template in-place within `.granit/templates`.
    pub fn rename_template(
        &mut self,
        old_slug: &str,
        new_name: &str,
    ) -> Result<DocumentMeta, CaveError> {
        let new_name = normalize_note_name(new_name);
        validate_name(old_slug)?;
        validate_name(new_name)?;

        if old_slug == new_name {
            return self.read_template(old_slug).map(|template| template.meta);
        }

        let old_abs = self
            .templates
            .get(old_slug)
            .ok_or_else(|| CaveError::TemplateNotFound(old_slug.to_string()))?
            .clone();

        let new_filename = ensure_md_extension(new_name);
        let new_abs = old_abs
            .parent()
            .unwrap_or(Path::new(""))
            .join(&new_filename);

        if self.templates.contains_key(new_name) {
            return Err(CaveError::TemplateAlreadyExists(new_filename));
        }

        std::fs::rename(&old_abs, &new_abs)?;
        self.templates.remove(old_slug);
        self.templates.insert(new_name.to_string(), new_abs.clone());

        Ok(template_meta_with_icon(&new_abs))
    }

    /// Update a template's filename, content, and optionally tags and icon in one operation.
    pub fn update_template(
        &mut self,
        old_slug: &str,
        new_name: &str,
        content: &str,
        tags: Option<Vec<String>>,
        icon: Option<String>,
    ) -> Result<DocumentMeta, CaveError> {
        let new_name = normalize_note_name(new_name);
        validate_name(old_slug)?;
        validate_name(new_name)?;

        let old_abs = self
            .templates
            .get(old_slug)
            .ok_or_else(|| CaveError::TemplateNotFound(old_slug.to_string()))?
            .clone();

        let (final_abs, renamed) = if old_slug != new_name {
            let new_filename = ensure_md_extension(new_name);
            let new_abs = old_abs
                .parent()
                .unwrap_or(Path::new(""))
                .join(&new_filename);

            if self.templates.contains_key(new_name) {
                return Err(CaveError::TemplateAlreadyExists(new_filename));
            }

            std::fs::rename(&old_abs, &new_abs)?;
            (new_abs, true)
        } else {
            (old_abs.clone(), false)
        };

        let existing_raw = std::fs::read_to_string(&final_abs)?;
        let updated =
            crate::markdown::Markdown::rebuild(&existing_raw, content, tags, icon, None, None);
        let written = if updated == existing_raw {
            Ok(())
        } else {
            write_atomic(&final_abs, updated.as_str())
        };
        if let Err(e) = written {
            if renamed {
                if let Err(rollback_err) = std::fs::rename(&final_abs, &old_abs) {
                    return Err(CaveError::Io(format!(
                        "failed to write updated template after rename: {e}; rollback also failed: {rollback_err}"
                    )));
                }
            }
            return Err(e.into());
        }

        if renamed {
            self.templates.remove(old_slug);
            self.templates
                .insert(new_name.to_string(), final_abs.clone());
        }

        let mut meta = template_meta_from_path(&final_abs);
        meta.icon = crate::markdown::Markdown::new(&updated).icon();
        Ok(meta)
    }

    /// Apply one header edit (a tag or the icon) to the template `slug`,
    /// keeping its body as it is on disk. Templates have no favorite flag,
    /// so [`super::HeaderEdit::Favorite`] changes nothing; an edit that
    /// changes nothing writes nothing.
    pub fn edit_template_header(
        &self,
        slug: &str,
        edit: super::HeaderEdit,
    ) -> Result<DocumentMeta, CaveError> {
        validate_name(slug)?;
        let abs_path = self
            .templates
            .get(slug)
            .ok_or_else(|| CaveError::TemplateNotFound(slug.to_string()))?;
        let raw = std::fs::read_to_string(abs_path)?;
        let md = crate::markdown::Markdown::new(&raw);
        let changes = match edit {
            super::HeaderEdit::Favorite(_) => None,
            edit => edit.changes(&md),
        }
        .unwrap_or_default();
        let updated = crate::markdown::Markdown::rebuild(
            &raw,
            md.body(),
            changes.tags,
            changes.icon,
            None,
            None,
        );
        if updated != raw {
            write_atomic(abs_path, updated.as_str())?;
        }
        let mut meta = template_meta_from_path(abs_path);
        meta.icon = crate::markdown::Markdown::new(&updated).icon();
        Ok(meta)
    }

    // ── Template rendering helpers ─────────────────────────────────

    pub fn read_template_body(&self, slug: &str) -> Result<String, CaveError> {
        let raw = self.read_template_raw(slug)?;
        Ok(crate::markdown::Markdown::new(&raw).body().to_string())
    }

    /// The body of the template `template_slug` rendered for the note
    /// `note_slug` (see [`render_template_body`]).
    pub fn render_note_template(
        &self,
        template_slug: &str,
        note_slug: &str,
    ) -> Result<String, CaveError> {
        render_template_body(&self.read_template_body(template_slug)?, note_slug)
    }

    /// Open or create today's daily note in the given folder.
    ///
    /// `folder` is a relative path from the cave root (e.g. `"Daily"` or `"Notes/Daily"`).
    /// The folder is created if it does not yet exist.
    /// If the note for today already exists it is read and returned without modification.
    /// The note slug is today's date in `YYYY-MM-DD` format.
    pub fn open_daily_note(
        &mut self,
        folder: &str,
        template_slug: Option<&str>,
    ) -> Result<Document, CaveError> {
        self.open_daily_note_for_date(&crate::calendar::today_slug(), folder, template_slug)
    }

    /// The absolute path of the daily-note folder `folder` (relative to the
    /// cave root; empty for the root itself), created when missing. The
    /// folder is validated and checked to stay inside the cave before
    /// anything is created, so a symlink out of the cave is refused.
    pub(super) fn daily_folder(&self, folder: &str) -> Result<PathBuf, CaveError> {
        let folder_path = Path::new(folder);
        if !folder.is_empty() {
            validate_folder_path(folder_path)?;
        }
        let abs_folder = self.path.join(folder_path);
        self.check_containment(&abs_folder)?;
        std::fs::create_dir_all(&abs_folder)?;
        Ok(abs_folder)
    }

    /// The slugs of the daily notes in `folder` (or its subfolders; an empty
    /// folder means the whole cave): the notes named after a date
    /// (`YYYY-MM-DD`), for the calendar.
    pub fn daily_note_slugs(&self, folder: &str) -> std::collections::HashSet<String> {
        let folder = folder.trim_matches('/');
        let prefix = format!("{folder}/");
        self.notes
            .iter()
            .filter(|(slug, _)| slug_date(slug).is_some())
            .filter(|(_, abs_path)| {
                let dir = self.relative_dir(abs_path.parent().unwrap_or(&self.path));
                folder.is_empty() || dir == folder || dir.starts_with(&prefix)
            })
            .map(|(slug, _)| slug.clone())
            .collect()
    }

    /// Open or create a daily note for a specific date.
    ///
    /// `date` must be in `YYYY-MM-DD` format.
    /// `folder` is a relative path from the cave root (e.g. `"Daily"` or `"Notes/Daily"`).
    /// The folder is created if it does not yet exist, and must stay inside
    /// the cave. If the note already exists it is read and returned without
    /// modification; otherwise it is created as [`Cave::create_note`] creates
    /// a note from `template_slug`, and a template that is missing or fails
    /// to render is reported, creating nothing. The note takes the
    /// template's icon, or the calendar icon when it has none.
    pub fn open_daily_note_for_date(
        &mut self,
        date: &str,
        folder: &str,
        template_slug: Option<&str>,
    ) -> Result<Document, CaveError> {
        // `date` is an arbitrary IPC string that becomes a filename — require
        // a real date so it can never carry path separators (`../escape`)
        // or land an unreachable slug in the note index.
        if slug_date(date).is_none() {
            return Err(CaveError::InvalidName(format!(
                "invalid daily-note date: {date}"
            )));
        }

        // Validated even when the directory already exists, so an existing
        // `../…` never slips through.
        let abs_folder = self.daily_folder(folder)?;

        if !self.slug_taken(date) {
            self.create_note_in(&abs_folder, date, template_slug, Some(DAILY_NOTE_ICON))?;
        }

        self.read_note(date)
    }
}

/// The icon of a daily note whose template sets none.
pub(super) const DAILY_NOTE_ICON: &str = "Calendar";

/// `template_body` rendered with Tera for the note `note_slug`: `slug` is
/// set for every note, and the date variables (`date`, `tomorrow`,
/// `yesterday`, `year`, `month`, `day`, `weekday`, `weekday_short`) when
/// the slug is a daily-note date.
pub(super) fn render_template_body(
    template_body: &str,
    note_slug: &str,
) -> Result<String, CaveError> {
    let mut context = tera::Context::new();
    context.insert("slug", note_slug);

    if let Some(note_date) = slug_date(note_slug) {
        let tomorrow = note_date + chrono::Duration::days(1);
        let yesterday = note_date - chrono::Duration::days(1);
        context.insert("date", &day_slug(note_date));
        context.insert("tomorrow", &day_slug(tomorrow));
        context.insert("yesterday", &day_slug(yesterday));
        context.insert("year", &note_date.year());
        context.insert("month", &note_date.month());
        context.insert("day", &note_date.day());
        context.insert("weekday", &note_date.format("%A").to_string());
        context.insert("weekday_short", &note_date.format("%a").to_string());
    }

    Ok(tera::Tera::one_off(template_body, &context, false)?)
}

#[cfg(test)]
mod tests {
    use crate::cave::{Cave, CaveError};

    #[test]
    fn test_daily_note_slugs_are_the_dated_notes_in_the_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Daily/2026")).unwrap();
        std::fs::create_dir_all(dir.path().join("Elsewhere")).unwrap();
        std::fs::write(dir.path().join("Daily/2026-11-01.md"), "").unwrap();
        std::fs::write(dir.path().join("Daily/2026/2026-11-02.md"), "").unwrap();
        std::fs::write(dir.path().join("Daily/plan.md"), "").unwrap();
        std::fs::write(dir.path().join("Elsewhere/2026-11-03.md"), "").unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let mut slugs: Vec<String> = cave.daily_note_slugs("Daily").into_iter().collect();
        slugs.sort();
        assert_eq!(slugs, ["2026-11-01", "2026-11-02"]);
        assert_eq!(cave.daily_note_slugs("").len(), 3, "the whole cave");
    }

    #[test]
    fn test_templates_are_listed_separately_from_notes() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("real-note.md"), "# Note").unwrap();
        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/sample.md"),
            "template body",
        )
        .unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let notes = cave.list_notes().unwrap();
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].slug, "real-note");

        let templates = cave.list_templates().unwrap();
        assert_eq!(templates.len(), 1);
        assert_eq!(templates[0].slug, "sample");
    }

    #[test]
    fn test_update_template_renames_and_preserves_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        cave.create_template("daily-template").unwrap();
        let meta = cave
            .update_template(
                "daily-template",
                "renamed-template",
                "# Body\n",
                Some(vec!["journal".to_string()]),
                Some("Star".to_string()),
            )
            .unwrap();
        let template = cave.read_template("renamed-template").unwrap();
        let raw = cave.read_template_raw("renamed-template").unwrap();

        assert_eq!(meta.slug, "renamed-template");
        assert_eq!(template.content, "# Body\n");
        assert_eq!(template.meta.icon.as_deref(), Some("Star"));
        assert!(raw.contains("journal"));
    }

    #[test]
    fn test_open_daily_note_creates_folder_and_note() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let note = cave.open_daily_note("Daily", None).unwrap();

        assert_eq!(note.meta.slug, today);
        assert_eq!(note.meta.relative_path, format!("Daily/{today}.md"));
        assert!(dir.path().join("Daily").is_dir());
        assert!(dir.path().join(format!("Daily/{today}.md")).exists());
    }

    #[test]
    fn test_open_daily_note_for_date_rejects_non_date_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // A traversal "date" must error without creating any file or
        // leaving a stray entry in the slug index.
        for bad in ["../escape", "../../outside", "not-a-date", "2026-13-99"] {
            let err = cave
                .open_daily_note_for_date(bad, "Daily", None)
                .unwrap_err();
            assert!(matches!(err, CaveError::InvalidName(_)), "{bad}: {err:?}");
        }
        assert!(!dir.path().join("escape.md").exists());
        assert!(!dir.path().parent().unwrap().join("outside.md").exists());
        assert!(cave.notes.is_empty());
    }

    #[test]
    fn test_open_daily_note_for_date_rejects_invalid_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        // The folder is validated even if it happens to exist already.
        let err = cave
            .open_daily_note_for_date("2026-06-12", "../elsewhere", None)
            .unwrap_err();
        assert!(matches!(err, CaveError::InvalidName(_)), "{err:?}");
    }

    #[test]
    fn test_open_daily_note_uses_template_body_with_fresh_frontmatter() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.ensure_config().unwrap();

        std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
        std::fs::write(
            dir.path().join(".granit/templates/daily-template.md"),
            "---\ntags: [daily]\nicon: Calendar\n---\n# {{ date }}\nNext: {{ tomorrow }}\nYesterday: {{ yesterday }}\n{{ weekday }} / {{ weekday_short }}\n",
        )
        .unwrap();
        cave.templates = Cave::scan_templates(&dir.path().join(".granit/templates")).unwrap();
        cave.save_config(&granit_types::AppConfig {
            daily_note_template_slug: Some("daily-template".to_string()),
            ..granit_types::AppConfig::default()
        })
        .unwrap();

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let note = cave
            .open_daily_note("Daily", Some("daily-template"))
            .unwrap();
        let raw = cave.read_note_raw(&today).unwrap();

        assert!(
            raw.contains("created_at:"),
            "should have fresh frontmatter, got: {raw}"
        );
        assert!(
            raw.contains("icon: Calendar"),
            "should carry template icon, got: {raw}"
        );
        assert!(
            note.content.contains("# "),
            "should have rendered heading: {}",
            note.content
        );
        assert!(
            note.content.contains("Next:"),
            "should render tomorrow: {}",
            note.content
        );
    }

    #[test]
    fn test_open_daily_note_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let note1 = cave.open_daily_note("Daily", None).unwrap();
        let note2 = cave.open_daily_note("Daily", None).unwrap();
        assert_eq!(note1.meta.slug, note2.meta.slug);
    }

    #[test]
    fn test_open_daily_note_existing_folder() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Journal")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        let note = cave.open_daily_note("Journal", None).unwrap();
        assert_eq!(note.meta.slug, today);
        assert!(dir.path().join(format!("Journal/{today}.md")).exists());
    }

    /// A cave with the template `slug` holding `raw`.
    fn cave_with_template(dir: &std::path::Path, slug: &str, raw: &str) -> Cave {
        std::fs::create_dir_all(dir.join(".granit/templates")).unwrap();
        std::fs::write(dir.join(format!(".granit/templates/{slug}.md")), raw).unwrap();
        Cave::open(dir.to_path_buf()).unwrap()
    }

    #[test]
    fn a_deleted_daily_note_template_is_reported_and_creates_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .open_daily_note_for_date("2026-06-12", "Daily", Some("missing-template"))
            .unwrap_err();

        assert!(matches!(err, CaveError::TemplateNotFound(_)), "{err:?}");
        assert!(!dir.path().join("Daily/2026-06-12.md").exists());
        assert!(cave.notes.is_empty());
    }

    #[test]
    fn a_daily_note_template_that_fails_to_render_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = cave_with_template(dir.path(), "bad-template", "{{ if broken }}");

        let err = cave
            .open_daily_note_for_date("2026-06-12", "Daily", Some("bad-template"))
            .unwrap_err();

        assert!(matches!(err, CaveError::TemplateRender(_)), "{err:?}");
        assert!(!dir.path().join("Daily/2026-06-12.md").exists());
        assert!(cave.notes.is_empty());
    }

    #[test]
    fn an_existing_daily_note_is_opened_without_rendering_its_template() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("Daily")).unwrap();
        std::fs::write(dir.path().join("Daily/2026-06-12.md"), "kept\n").unwrap();
        let mut cave = cave_with_template(dir.path(), "bad-template", "{{ if broken }}");

        let note = cave
            .open_daily_note_for_date("2026-06-12", "Daily", Some("bad-template"))
            .unwrap();

        assert_eq!(note.content, "kept\n");
        assert_eq!(
            std::fs::read_to_string(dir.path().join("Daily/2026-06-12.md")).unwrap(),
            "kept\n"
        );
    }

    #[test]
    fn a_daily_note_takes_its_templates_icon() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave =
            cave_with_template(dir.path(), "day", "---\nicon: Star\n---\n# {{ date }}\n");

        let note = cave
            .open_daily_note_for_date("2026-06-12", "Daily", Some("day"))
            .unwrap();

        assert_eq!(note.meta.icon.as_deref(), Some("Star"));
        assert_eq!(note.content, "# 2026-06-12\n");
    }

    #[test]
    fn a_daily_note_without_a_template_icon_gets_the_calendar_icon() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = cave_with_template(dir.path(), "day", "# {{ date }}\n");

        let templated = cave
            .open_daily_note_for_date("2026-06-12", "Daily", Some("day"))
            .unwrap();
        let blank = cave
            .open_daily_note_for_date("2026-06-13", "Daily", None)
            .unwrap();

        assert_eq!(templated.meta.icon.as_deref(), Some("Calendar"));
        assert_eq!(blank.meta.icon.as_deref(), Some("Calendar"));
    }

    #[test]
    fn a_dated_note_created_as_a_new_note_gets_the_calendar_icon_too() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = cave_with_template(dir.path(), "day", "# {{ date }}\n");
        cave.save_config(&granit_types::AppConfig {
            daily_note_template_slug: Some("day".to_string()),
            ..granit_types::AppConfig::default()
        })
        .unwrap();

        let meta = cave.create_note("2026-06-12", None, None).unwrap();
        let note = cave.read_note(&meta.slug).unwrap();

        assert_eq!(meta.relative_path, "Daily/2026-06-12.md");
        assert_eq!(note.meta.icon.as_deref(), Some("Calendar"));
        assert_eq!(note.content, "# 2026-06-12\n");
    }

    #[test]
    fn a_plain_note_gets_no_fallback_icon() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_note("groceries", None, None).unwrap();

        assert_eq!(cave.read_note(&meta.slug).unwrap().meta.icon, None);
    }

    #[cfg(unix)]
    #[test]
    fn a_daily_folder_linked_out_of_the_cave_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("Daily")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .open_daily_note_for_date("2026-06-12", "Daily", None)
            .unwrap_err();

        assert!(matches!(err, CaveError::InvalidName(_)), "{err:?}");
        assert!(!outside.path().join("2026-06-12.md").exists());
        assert!(cave.notes.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_daily_subfolder_under_a_link_out_of_the_cave_is_not_created() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("Journal")).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let err = cave
            .open_daily_note_for_date("2026-06-12", "Journal/Daily", None)
            .unwrap_err();

        assert!(matches!(err, CaveError::InvalidName(_)), "{err:?}");
        assert!(!outside.path().join("Daily").exists());
    }
}

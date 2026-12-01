//! Presentation templates: CSS files in `.granit/presentations/`.
//!
//! A note is presented with the template named by its `presentation`
//! frontmatter field, which is the file stem of a `.css` file in this flat
//! directory. Assets (logos, fonts) sit beside the CSS files and are shared
//! between templates by relative path; only `.css` files are indexed.
//!
//! Nothing is seeded: a note without a template, or naming one that is
//! missing, is presented with the built-in template ([`BUILTIN_CSS`], served
//! by the presentation server, `present::fallback_template`). A new cave
//! template starts as [`STARTER_CSS`], which imports the built-in one and
//! lists the properties to override.

use super::helpers::{template_meta_from_path, validate_name, write_atomic, write_new};
use super::{Cave, CaveError};
use granit_types::{Document, DocumentMeta};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Directory under the cave root holding presentation templates.
pub const PRESENTATIONS_DIR: &str = ".granit/presentations";

/// The built-in template: the look of a note without a template of its own.
pub const BUILTIN_CSS: &str = include_str!("presentations/default.css");
/// What a new cave template starts as: the built-in template imported, and
/// the properties a template usually changes, commented out.
pub const STARTER_CSS: &str = include_str!("presentations/starter.css");

/// Strip any trailing `.css` extension(s) from a user-supplied name, so the
/// slug is always the file stem (as for note and template names).
fn normalize_presentation_name(name: &str) -> &str {
    let mut name = name;
    while let Some(stripped) = name.strip_suffix(".css") {
        name = stripped;
    }
    name
}

fn css_filename(slug: &str) -> String {
    format!("{slug}.css")
}

/// One choice of a note's presentation template picker
/// ([`Cave::presentation_choices`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresentationChoice {
    /// The `presentation` value a pick writes; `None` is "Default", which
    /// unsets the field (the deck uses the built-in stylesheet).
    pub name: Option<String>,
    /// Whether the note is presented with it now.
    pub current: bool,
    /// The template the note names is not in the cave (its deck uses the
    /// built-in stylesheet until it is).
    pub missing: bool,
}

impl PresentationChoice {
    /// What the picker shows: the template's name, or "Default".
    pub fn label(&self) -> &str {
        self.name.as_deref().unwrap_or("Default")
    }
}

impl Cave {
    /// Directory holding presentation templates and their assets.
    pub fn presentations_dir(&self) -> PathBuf {
        self.path.join(PRESENTATIONS_DIR)
    }

    /// Scan the flat presentations directory for `.css` files.
    pub fn scan_presentations(dir: &Path) -> Result<HashMap<String, PathBuf>, CaveError> {
        Self::scan_flat_dir(dir, "css")
    }

    /// List all presentation templates, sorted by slug.
    pub fn list_presentations(&self) -> Result<Vec<DocumentMeta>, CaveError> {
        let mut presentations: Vec<DocumentMeta> = self
            .presentations
            .values()
            .map(|abs| template_meta_from_path(abs))
            .collect();
        presentations.sort_by_key(|p| p.slug.to_lowercase());
        Ok(presentations)
    }

    /// The templates a note can be presented with, for the note's picker:
    /// "Default" first, then every template of the cave
    /// ([`Cave::list_presentations`]). `current` is the note's
    /// `presentation` field (trimmed; blank is none), matched as the
    /// presentation server matches it ([`Cave::presentation_path`]); the
    /// matching choice is `current`, "Default" when there is none. A name
    /// that matches no template is listed right after "Default", `current`
    /// and `missing`.
    pub fn presentation_choices(&self, current: Option<&str>) -> Vec<PresentationChoice> {
        let current = current.map(str::trim).filter(|name| !name.is_empty());
        let mut choices = vec![PresentationChoice {
            name: None,
            current: current.is_none(),
            missing: false,
        }];
        if let Some(name) = current.filter(|name| self.presentation_path(name).is_err()) {
            choices.push(PresentationChoice {
                name: Some(name.to_string()),
                current: true,
                missing: true,
            });
        }
        // Listing reads only the in-memory index; it cannot fail.
        let templates = self.list_presentations().unwrap_or_default();
        choices.extend(templates.into_iter().map(|meta| PresentationChoice {
            current: current == Some(meta.slug.as_str()),
            name: Some(meta.slug),
            missing: false,
        }));
        choices
    }

    /// Absolute path of the template `slug`, or `PresentationNotFound`.
    pub fn presentation_path(&self, slug: &str) -> Result<&Path, CaveError> {
        validate_name(slug)?;
        self.presentations
            .get(slug)
            .map(PathBuf::as_path)
            .ok_or_else(|| CaveError::PresentationNotFound(slug.to_string()))
    }

    /// Read a template by slug. The raw CSS is the document content.
    pub fn read_presentation(&self, slug: &str) -> Result<Document, CaveError> {
        let abs_path = self.presentation_path(slug)?;
        let content = std::fs::read_to_string(abs_path)?;
        Ok(Document {
            meta: template_meta_from_path(abs_path),
            content,
        })
    }

    /// Create a new template that starts as [`STARTER_CSS`].
    ///
    /// `"untitled"` auto-numbers on collision like notes and note templates;
    /// any other existing name is `PresentationAlreadyExists`.
    pub fn create_presentation(&mut self, name: &str) -> Result<DocumentMeta, CaveError> {
        let name = normalize_presentation_name(name);
        validate_name(name)?;

        let dir = self.presentations_dir();
        std::fs::create_dir_all(&dir)?;

        let slug = if name == "untitled" && self.presentations.contains_key("untitled") {
            let mut n = 2u32;
            loop {
                let candidate = format!("untitled-{n}");
                if !self.presentations.contains_key(&candidate) {
                    break candidate;
                }
                n = n
                    .checked_add(1)
                    .ok_or_else(|| CaveError::SlugExhausted("untitled".into()))?;
            }
        } else if self.presentations.contains_key(name) {
            return Err(CaveError::PresentationAlreadyExists(css_filename(name)));
        } else {
            name.to_string()
        };

        let final_path = dir.join(css_filename(&slug));
        write_new(&final_path, STARTER_CSS)?;
        self.presentations.insert(slug, final_path.clone());
        Ok(template_meta_from_path(&final_path))
    }

    /// Overwrite a template's CSS atomically.
    pub fn save_presentation(&self, slug: &str, content: &str) -> Result<DocumentMeta, CaveError> {
        let abs_path = self.presentation_path(slug)?;
        write_atomic(abs_path, content)?;
        Ok(template_meta_from_path(abs_path))
    }

    /// Rename a template in place. Notes referencing the old name are left
    /// untouched and show the reference as broken.
    pub fn rename_presentation(
        &mut self,
        old_slug: &str,
        new_name: &str,
    ) -> Result<DocumentMeta, CaveError> {
        let new_name = normalize_presentation_name(new_name);
        validate_name(new_name)?;
        let old_abs = self.presentation_path(old_slug)?.to_path_buf();

        if old_slug == new_name {
            return Ok(template_meta_from_path(&old_abs));
        }
        if self.presentations.contains_key(new_name) {
            return Err(CaveError::PresentationAlreadyExists(css_filename(new_name)));
        }

        let new_abs = old_abs
            .parent()
            .unwrap_or(Path::new(""))
            .join(css_filename(new_name));
        std::fs::rename(&old_abs, &new_abs)?;
        self.presentations.remove(old_slug);
        self.presentations
            .insert(new_name.to_string(), new_abs.clone());
        Ok(template_meta_from_path(&new_abs))
    }

    /// Delete a template. Notes referencing it are left untouched.
    pub fn delete_presentation(&mut self, slug: &str) -> Result<(), CaveError> {
        let abs_path = self.presentation_path(slug)?.to_path_buf();
        std::fs::remove_file(&abs_path)?;
        self.presentations.remove(slug);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cave_with_presentations(files: &[(&str, &str)]) -> (tempfile::TempDir, Cave) {
        let dir = tempfile::tempdir().unwrap();
        let presentations = dir.path().join(PRESENTATIONS_DIR);
        std::fs::create_dir_all(&presentations).unwrap();
        for (name, content) in files {
            std::fs::write(presentations.join(name), content).unwrap();
        }
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        (dir, cave)
    }

    // ── Choices ─────────────────────────────────────────────────────

    /// `(label, current, missing)` of each choice.
    fn choices(cave: &Cave, current: Option<&str>) -> Vec<(String, bool, bool)> {
        cave.presentation_choices(current)
            .iter()
            .map(|choice| (choice.label().to_string(), choice.current, choice.missing))
            .collect()
    }

    #[test]
    fn test_choices_list_default_then_the_templates() {
        let (_dir, cave) =
            cave_with_presentations(&[("corporate.css", "a"), ("brand.css", "b"), ("x.png", "")]);
        let row = |label: &str, current: bool| (label.to_string(), current, false);
        assert_eq!(
            choices(&cave, None),
            vec![
                row("Default", true),
                row("brand", false),
                row("corporate", false)
            ]
        );
        assert_eq!(choices(&cave, Some("  ")), choices(&cave, None));
        assert_eq!(
            choices(&cave, Some(" corporate ")),
            vec![
                row("Default", false),
                row("brand", false),
                row("corporate", true)
            ]
        );
        assert_eq!(cave.presentation_choices(None)[0].name, None);
    }

    #[test]
    fn test_choices_keep_a_missing_template_checked() {
        let (_dir, cave) = cave_with_presentations(&[("corporate.css", "a")]);
        // Matched as `presentation_path` matches: exactly.
        assert_eq!(
            choices(&cave, Some("Corporate")),
            vec![
                ("Default".to_string(), false, false),
                ("Corporate".to_string(), true, true),
                ("corporate".to_string(), false, false),
            ]
        );
        let (_dir, empty) = cave_with_presentations(&[]);
        assert_eq!(
            choices(&empty, None),
            vec![("Default".to_string(), true, false)]
        );
    }

    // ── Scanning ────────────────────────────────────────────────────

    #[test]
    fn test_scan_lists_css_files_and_ignores_assets() {
        let (_dir, cave) = cave_with_presentations(&[
            ("corporate.css", "body{}"),
            ("Zebra.css", "body{}"),
            ("logo.png", "png"),
            ("font.woff2", "font"),
            ("notes.md", "# not a template"),
        ]);

        let slugs: Vec<String> = cave
            .list_presentations()
            .unwrap()
            .into_iter()
            .map(|p| p.slug)
            .collect();
        assert_eq!(slugs, vec!["corporate".to_string(), "Zebra".to_string()]);

        let meta = &cave.list_presentations().unwrap()[0];
        assert_eq!(meta.relative_path, "corporate.css");
        assert!(meta.icon.is_none());
    }

    #[test]
    fn test_scan_missing_directory_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        let cave = Cave::open(dir.path().to_path_buf()).unwrap();
        assert!(cave.list_presentations().unwrap().is_empty());
        assert!(!dir.path().join(PRESENTATIONS_DIR).exists());
    }

    // ── Built-in template ───────────────────────────────────────────

    #[test]
    fn test_builtin_template_is_layered_and_uses_only_system_fonts() {
        // In its own layer, so any rule of a cave template that imports it
        // wins without a specificity fight.
        assert!(BUILTIN_CSS.contains("@layer granit-template {"));
        assert!(BUILTIN_CSS.contains("color-scheme: light dark"));
        assert!(BUILTIN_CSS.contains("--transition: slide"));
        assert!(!BUILTIN_CSS.contains("@font-face"));
        assert!(!BUILTIN_CSS.contains("http"));
    }

    /// The `(light, dark)` colours of `property: light-dark(#l, #d);` in the
    /// built-in template.
    fn light_dark(property: &str) -> (&'static str, &'static str) {
        let start = BUILTIN_CSS
            .find(&format!("{property}: light-dark("))
            .unwrap_or_else(|| panic!("{property} set"));
        let rest = &BUILTIN_CSS[start + property.len() + ": light-dark(".len()..];
        let (pair, _) = rest.split_once(')').unwrap();
        let (light, dark) = pair.split_once(", ").unwrap();
        (light, dark)
    }

    /// WCAG contrast ratio of two `#rrggbb` colours.
    fn contrast(a: &str, b: &str) -> f64 {
        let luminance = |hex: &str| {
            let channel = |i: usize| {
                let c = f64::from(u8::from_str_radix(&hex[1 + i..3 + i], 16).unwrap()) / 255.0;
                if c <= 0.03928 {
                    c / 12.92
                } else {
                    ((c + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(0) + 0.7152 * channel(2) + 0.0722 * channel(4)
        };
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn test_builtin_template_code_tokens_are_legible_on_the_code_surface() {
        let (surface_light, surface_dark) = light_dark("--surface");
        for token in [
            "comment",
            "keyword",
            "string",
            "number",
            "function",
            "type",
            "constant",
            "punctuation",
        ] {
            let (light, dark) = light_dark(&format!("--code-{token}"));
            assert!(contrast(light, surface_light) >= 4.5, "{token} light");
            assert!(contrast(dark, surface_dark) >= 4.5, "{token} dark");
        }
    }

    #[test]
    fn test_starter_imports_the_builtin_template_first() {
        // `@import` only works before every other rule.
        let first_rule = STARTER_CSS
            .lines()
            .map(str::trim)
            .find(|line| line.starts_with('@') || line.ends_with('{'))
            .unwrap();
        assert_eq!(first_rule, r#"@import url("../builtin/default.css");"#);
    }

    // ── CRUD ────────────────────────────────────────────────────────

    #[test]
    fn test_read_presentation_returns_raw_css() {
        let (_dir, cave) = cave_with_presentations(&[("corporate.css", "body { color: red }")]);
        let doc = cave.read_presentation("corporate").unwrap();
        assert_eq!(doc.meta.slug, "corporate");
        assert_eq!(doc.meta.relative_path, "corporate.css");
        assert_eq!(doc.content, "body { color: red }");

        assert!(matches!(
            cave.read_presentation("missing"),
            Err(CaveError::PresentationNotFound(_))
        ));
    }

    #[test]
    fn test_create_presentation_starts_from_the_starter() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        let meta = cave.create_presentation("corporate.css").unwrap();
        assert_eq!(meta.slug, "corporate");
        assert_eq!(meta.relative_path, "corporate.css");
        assert_eq!(
            cave.read_presentation("corporate").unwrap().content,
            STARTER_CSS
        );

        assert!(matches!(
            cave.create_presentation("corporate"),
            Err(CaveError::PresentationAlreadyExists(_))
        ));
    }

    #[test]
    fn test_create_presentation_untitled_auto_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();

        assert_eq!(
            cave.create_presentation("untitled").unwrap().slug,
            "untitled"
        );
        assert_eq!(
            cave.create_presentation("untitled").unwrap().slug,
            "untitled-2"
        );
        assert_eq!(
            cave.create_presentation("untitled").unwrap().slug,
            "untitled-3"
        );
    }

    #[test]
    fn test_save_presentation_overwrites_content() {
        let (dir, cave) = cave_with_presentations(&[("corporate.css", "old")]);
        let meta = cave.save_presentation("corporate", "new { }").unwrap();
        assert_eq!(meta.slug, "corporate");
        assert_eq!(
            std::fs::read_to_string(dir.path().join(PRESENTATIONS_DIR).join("corporate.css"))
                .unwrap(),
            "new { }"
        );
        assert!(matches!(
            cave.save_presentation("missing", "x"),
            Err(CaveError::PresentationNotFound(_))
        ));
    }

    #[test]
    fn test_rename_presentation_moves_file_and_index() {
        let (dir, mut cave) =
            cave_with_presentations(&[("corporate.css", "a"), ("other.css", "b")]);

        let meta = cave.rename_presentation("corporate", "brand.css").unwrap();
        assert_eq!(meta.slug, "brand");
        let presentations = dir.path().join(PRESENTATIONS_DIR);
        assert!(presentations.join("brand.css").exists());
        assert!(!presentations.join("corporate.css").exists());
        assert_eq!(cave.read_presentation("brand").unwrap().content, "a");

        // Same name is a no-op; an existing target is refused.
        assert_eq!(
            cave.rename_presentation("brand", "brand").unwrap().slug,
            "brand"
        );
        assert!(matches!(
            cave.rename_presentation("brand", "other"),
            Err(CaveError::PresentationAlreadyExists(_))
        ));
        assert!(matches!(
            cave.rename_presentation("missing", "x"),
            Err(CaveError::PresentationNotFound(_))
        ));
    }

    #[test]
    fn test_delete_presentation_removes_file() {
        let (dir, mut cave) = cave_with_presentations(&[("corporate.css", "a")]);
        cave.delete_presentation("corporate").unwrap();
        assert!(!dir
            .path()
            .join(PRESENTATIONS_DIR)
            .join("corporate.css")
            .exists());
        assert!(cave.list_presentations().unwrap().is_empty());
        assert!(matches!(
            cave.delete_presentation("corporate"),
            Err(CaveError::PresentationNotFound(_))
        ));
    }

    #[test]
    fn test_rename_and_delete_leave_referencing_notes_untouched() {
        let dir = tempfile::tempdir().unwrap();
        let note = "---\npresentation: corporate\n---\n# Talk\n";
        std::fs::write(dir.path().join("talk.md"), note).unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        cave.create_presentation("corporate").unwrap();

        cave.rename_presentation("corporate", "brand").unwrap();
        assert_eq!(cave.read_note_raw("talk").unwrap(), note);
        cave.delete_presentation("brand").unwrap();
        assert_eq!(cave.read_note_raw("talk").unwrap(), note);
    }

    // ── Name validation ─────────────────────────────────────────────

    #[test]
    fn test_presentation_name_validation() {
        let dir = tempfile::tempdir().unwrap();
        let mut cave = Cave::open(dir.path().to_path_buf()).unwrap();
        for bad in ["", "../escape", "sub/dir", ".hidden", ".css"] {
            assert!(
                matches!(
                    cave.create_presentation(bad),
                    Err(CaveError::InvalidName(_))
                ),
                "{bad:?} should be rejected"
            );
            assert!(
                matches!(cave.read_presentation(bad), Err(CaveError::InvalidName(_))),
                "{bad:?} should be rejected on read"
            );
        }
        assert!(!dir
            .path()
            .join(PRESENTATIONS_DIR)
            .join("escape.css")
            .exists());
    }

    #[test]
    fn test_normalize_presentation_name() {
        assert_eq!(normalize_presentation_name("a.css"), "a");
        assert_eq!(normalize_presentation_name("a.css.css"), "a");
        assert_eq!(normalize_presentation_name("a"), "a");
        assert_eq!(normalize_presentation_name("a.md"), "a.md");
    }
}

//! The staging area for the agent's note body edits.
//!
//! With `agent.review_edits` on, the agent's `edit_note`, `append_note` and
//! `update_note` tools do not write the note: they stage the new body here, per note, next
//! to the body that was on disk when the first edit was staged (`base`). The
//! difference is offered to the user as a list of [`Change`]s (a line diff,
//! one change per run of changed lines), each of which is kept (written) or
//! rejected (dropped from the proposal) on its own or all at once.
//!
//! [`PendingEdits`] holds plain values and never touches the disk: keeping a
//! change returns the body to write, and the caller writes it through its
//! normal save path, then moves the entry's base on ([`PendingEdits::advance_base`]).
//! The open [`Cave`](super::Cave) shares the [`CoreState`](crate::CoreState)'s
//! [`SharedPendingEdits`], so renaming, moving and deleting notes keeps the
//! entries in step, whoever does it.
//!
//! Line endings: lines are compared without their terminators (a CRLF and an
//! LF line with the same text are equal), the unchanged lines keep their bytes
//! from `base`, and lines the agent wrote get the note's own line ending (CRLF
//! when `base` uses CRLF throughout, else LF).

use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use parking_lot::Mutex;
use similar::{Algorithm, ChangeTag, DiffTag, TextDiff};

/// How many unchanged lines a [`Change`] shows before and after itself.
pub const CONTEXT_LINES: usize = 2;

/// The staging area shared by the core state, the open cave and the agent's
/// tools. Lock order: a holder of the cave lock may take this lock, never
/// the other way round (do not call into the cave while holding it).
pub type SharedPendingEdits = Arc<Mutex<PendingEdits>>;

/// Staged, unreviewed body edits of the agent, per note slug
/// (case-insensitive, like slugs).
#[derive(Debug, Default, Clone)]
pub struct PendingEdits {
    /// Lowercased slug → entry.
    entries: HashMap<String, Entry>,
    /// Bumped by everything that may change what is staged.
    revision: u64,
}

#[derive(Debug, Clone)]
struct Entry {
    /// The note's slug as the cave spells it.
    slug: String,
    /// The body on disk when the first edit was staged (moved on by
    /// [`PendingEdits::advance_base`] after a kept change).
    base: String,
    /// The body the agent proposes, with the note's line endings.
    proposed: String,
}

/// One change of a staged note: a run of lines removed from `base` and the
/// lines the agent put in their place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// Position of this change among the note's current changes, from the
    /// top (0-based). Stable while the entry does not change; after a keep
    /// or a reject the remaining changes are numbered afresh.
    pub index: usize,
    /// The 0-based body line of `base` the change starts at (for an
    /// insertion, the line the added lines go before).
    pub line: usize,
    /// The lines of `base` the change removes, without line terminators.
    pub removed: Vec<String>,
    /// The lines the change adds, without line terminators.
    pub added: Vec<String>,
    /// Up to [`CONTEXT_LINES`] unchanged lines before the change.
    pub context_before: Vec<String>,
    /// Up to [`CONTEXT_LINES`] unchanged lines after the change.
    pub context_after: Vec<String>,
    /// For a one-line-for-one-line replacement, the changed words of each
    /// side; `None` for any other change.
    pub words: Option<WordRanges>,
}

/// The changed parts of a one-line replacement, as byte ranges into
/// `Change::removed[0]` and `Change::added[0]` (adjacent changed words
/// merged). Both empty when only the line ending at the end of the note
/// changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WordRanges {
    pub removed: Vec<Range<usize>>,
    pub added: Vec<Range<usize>>,
}

/// What waits for review in one note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingSummary {
    pub slug: String,
    /// Lines added over all changes.
    pub added: usize,
    /// Lines removed over all changes.
    pub removed: usize,
    /// How many changes there are.
    pub changes: usize,
}

/// Which of the agent's note body edits are staged for review: all of them
/// while `agent.review_edits` is on, except those of notes in the brain
/// folder (`agent.brain_folder`), the agent's own. Asked per edit through
/// [`Cave::stages_agent_edit`](super::Cave::stages_agent_edit).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReviewPolicy {
    review_edits: bool,
    brain_folder: Option<String>,
}

impl ReviewPolicy {
    /// Review on or off, with `brain_folder` (cave-relative, already
    /// normalized) exempt from it.
    pub fn new(review_edits: bool, brain_folder: Option<&str>) -> Self {
        Self {
            review_edits,
            brain_folder: brain_folder.map(str::to_string),
        }
    }

    /// Whether edits are reviewed at all (`agent.review_edits`).
    pub fn reviews(&self) -> bool {
        self.review_edits
    }

    /// The brain folder whose notes' edits are written at once, while edits
    /// are reviewed; `None` with the review off, since then every edit is.
    pub fn brain_folder(&self) -> Option<&str> {
        self.brain_folder.as_deref().filter(|_| self.review_edits)
    }
}

impl From<&granit_types::AgentConfig> for ReviewPolicy {
    /// The policy of `config`: `review_edits` and the normalized
    /// [`AgentConfig::brain_folder`](granit_types::AgentConfig::brain_folder).
    fn from(config: &granit_types::AgentConfig) -> Self {
        Self::new(config.review_edits, config.brain_folder().as_deref())
    }
}

/// Why a review operation failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PendingError {
    #[error("Note {0} has no unreviewed changes")]
    NotStaged(String),

    #[error("Note {slug} has no change {index}")]
    NoSuchChange { slug: String, index: usize },

    #[error("Note {0} changed on disk after the agent's edit was staged")]
    BaseChanged(String),
}

impl PendingEdits {
    /// A number that changes whenever what is staged may have changed, so
    /// a host can tell whether a tool staged something since it last looked.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Whether nothing waits for review.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Whether the note `slug` has staged changes.
    pub fn contains(&self, slug: &str) -> bool {
        self.entries.contains_key(&slug.to_lowercase())
    }

    /// The body the agent proposes for `slug`, if it has staged changes.
    pub fn staged_body(&self, slug: &str) -> Option<String> {
        self.entry(slug).map(|entry| entry.proposed.clone())
    }

    /// The body the staged changes of `slug` are relative to.
    pub fn base(&self, slug: &str) -> Option<String> {
        self.entry(slug).map(|entry| entry.base.clone())
    }

    /// Stage `proposed` as the new body of `slug`, whose body on disk is
    /// `disk_body`. A note that already has staged changes keeps its
    /// original base (two edits make one entry). A proposal equal to the
    /// base removes the entry.
    pub fn stage(&mut self, slug: &str, disk_body: &str, proposed: &str) {
        self.revision += 1;
        let key = slug.to_lowercase();
        let base = match self.entries.get(&key) {
            Some(entry) => entry.base.clone(),
            None => disk_body.to_string(),
        };
        let diff = LineDiff::new(&base, proposed);
        let proposed = diff.proposed_with_base_endings();
        if proposed == base {
            self.entries.remove(&key);
            return;
        }
        self.entries.insert(
            key,
            Entry {
                slug: slug.to_string(),
                base,
                proposed,
            },
        );
    }

    /// The changes of `slug`, top to bottom (empty when it has none).
    pub fn changes(&self, slug: &str) -> Vec<Change> {
        self.entry(slug)
            .map(|entry| LineDiff::new(&entry.base, &entry.proposed).changes())
            .unwrap_or_default()
    }

    /// Every note with staged changes, ordered by slug (case-insensitive).
    pub fn summary(&self) -> Vec<PendingSummary> {
        let mut summary: Vec<PendingSummary> = self
            .entries
            .values()
            .map(|entry| {
                let diff = LineDiff::new(&entry.base, &entry.proposed);
                let (added, removed) = diff.blocks.iter().fold((0, 0), |(a, r), block| {
                    (a + block.new.len(), r + block.old.len())
                });
                PendingSummary {
                    slug: entry.slug.clone(),
                    added,
                    removed,
                    changes: diff.blocks.len(),
                }
            })
            .collect();
        summary.sort_by(|a, b| {
            a.slug
                .to_lowercase()
                .cmp(&b.slug.to_lowercase())
                .then_with(|| a.slug.cmp(&b.slug))
        });
        summary
    }

    /// The body of `slug` with only change `index` applied to its base, for
    /// the caller to write; then it calls [`Self::advance_base`] with it.
    /// `current_body` is the note's body on disk now: when it is no longer
    /// the base, the note changed under the staged edit and nothing is kept
    /// ([`PendingError::BaseChanged`]).
    pub fn keep(
        &self,
        slug: &str,
        index: usize,
        current_body: &str,
    ) -> Result<String, PendingError> {
        let entry = self.checked_entry(slug, current_body)?;
        let diff = LineDiff::new(&entry.base, &entry.proposed);
        if index >= diff.blocks.len() {
            return Err(PendingError::NoSuchChange {
                slug: entry.slug.clone(),
                index,
            });
        }
        Ok(diff.assemble(|block| block == index))
    }

    /// The proposed body of `slug`, all its changes kept, for the caller to
    /// write; then it calls [`Self::advance_base`] with it, which drops the
    /// entry. Checks `current_body` like [`Self::keep`].
    pub fn keep_all(&self, slug: &str, current_body: &str) -> Result<String, PendingError> {
        Ok(self.checked_entry(slug, current_body)?.proposed.clone())
    }

    /// Record that `body` (returned by [`Self::keep`] or [`Self::keep_all`])
    /// was written to `slug`: it becomes the base the remaining changes are
    /// relative to. An entry left with no change disappears.
    pub fn advance_base(&mut self, slug: &str, body: &str) {
        self.revision += 1;
        let key = slug.to_lowercase();
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        entry.base = body.to_string();
        if entry.base == entry.proposed {
            self.entries.remove(&key);
        }
    }

    /// Drop change `index` of `slug` from the proposal. An entry left with
    /// no change disappears.
    pub fn reject(&mut self, slug: &str, index: usize) -> Result<(), PendingError> {
        self.revision += 1;
        let key = slug.to_lowercase();
        let entry = self
            .entries
            .get_mut(&key)
            .ok_or_else(|| PendingError::NotStaged(slug.to_string()))?;
        let diff = LineDiff::new(&entry.base, &entry.proposed);
        if index >= diff.blocks.len() {
            return Err(PendingError::NoSuchChange {
                slug: entry.slug.clone(),
                index,
            });
        }
        entry.proposed = diff.assemble(|block| block != index);
        if entry.base == entry.proposed {
            self.entries.remove(&key);
        }
        Ok(())
    }

    /// Drop every staged change of `slug`; returns whether it had any.
    pub fn reject_all(&mut self, slug: &str) -> bool {
        self.revision += 1;
        self.entries.remove(&slug.to_lowercase()).is_some()
    }

    /// Drop everything (the cave closed or another one opened).
    pub fn clear(&mut self) {
        self.revision += 1;
        self.entries.clear();
    }

    /// The note `from` is now called `to`: move its entry, and rewrite the
    /// wiki-links to it in every staged base and proposal, as the rename
    /// rewrote them on disk.
    pub(crate) fn rename_note(&mut self, from: &str, to: &str) {
        self.revision += 1;
        if let Some(mut entry) = self.entries.remove(&from.to_lowercase()) {
            entry.slug = to.to_string();
            self.entries.insert(to.to_lowercase(), entry);
        }
        for entry in self.entries.values_mut() {
            for text in [&mut entry.base, &mut entry.proposed] {
                let renamed =
                    crate::markdown::Markdown::body_only(text).rename_wiki_links(from, to);
                if let Some(updated) = renamed {
                    *text = updated;
                }
            }
        }
    }

    fn entry(&self, slug: &str) -> Option<&Entry> {
        self.entries.get(&slug.to_lowercase())
    }

    fn checked_entry(&self, slug: &str, current_body: &str) -> Result<&Entry, PendingError> {
        let entry = self
            .entry(slug)
            .ok_or_else(|| PendingError::NotStaged(slug.to_string()))?;
        if entry.base != current_body {
            return Err(PendingError::BaseChanged(entry.slug.clone()));
        }
        Ok(entry)
    }
}

/// A run of changed lines: `old` indexes the base's lines, `new` the
/// proposal's.
#[derive(Debug, Clone)]
struct Block {
    old: Range<usize>,
    new: Range<usize>,
}

/// The line diff of a base and a proposal.
struct LineDiff<'a> {
    /// The base's lines with their terminators.
    old: Vec<&'a str>,
    /// The proposal's lines with their terminators.
    new: Vec<&'a str>,
    blocks: Vec<Block>,
    /// Whether lines the proposal adds end in CRLF.
    crlf: bool,
}

impl<'a> LineDiff<'a> {
    fn new(base: &'a str, proposed: &'a str) -> Self {
        let old: Vec<&str> = base.split_inclusive('\n').collect();
        let new: Vec<&str> = proposed.split_inclusive('\n').collect();
        let old_keys: Vec<Cow<str>> = old.iter().map(|line| line_key(line)).collect();
        let new_keys: Vec<Cow<str>> = new.iter().map(|line| line_key(line)).collect();
        let ops = similar::capture_diff_slices(Algorithm::Myers, &old_keys, &new_keys);

        // Positions come from walking the ops' lengths in order: similar's
        // Myers can report the other side's index of a delete or an insert
        // out of place.
        let mut blocks: Vec<Block> = Vec::new();
        let mut open: Option<Block> = None;
        let (mut old_at, mut new_at) = (0, 0);
        for op in &ops {
            let (tag, old_range, new_range) = op.as_tag_tuple();
            let (old_len, new_len) = (old_range.len(), new_range.len());
            if tag == DiffTag::Equal {
                if let Some(block) = open.take() {
                    blocks.push(block);
                }
            } else {
                let block = open.get_or_insert(Block {
                    old: old_at..old_at,
                    new: new_at..new_at,
                });
                block.old.end = old_at + old_len;
                block.new.end = new_at + new_len;
            }
            old_at += old_len;
            new_at += new_len;
        }
        blocks.extend(open);

        Self {
            old,
            new,
            blocks,
            crlf: uses_crlf(base),
        }
    }

    /// The base with the blocks `take_new` picks replaced by the proposal's
    /// lines (in the base's line ending), the others and every unchanged
    /// line as in the base.
    fn assemble(&self, take_new: impl Fn(usize) -> bool) -> String {
        let mut out = String::new();
        let mut at = 0;
        for (index, block) in self.blocks.iter().enumerate() {
            self.old[at..block.old.start]
                .iter()
                .for_each(|line| out.push_str(line));
            if take_new(index) {
                for line in &self.new[block.new.clone()] {
                    self.push_added(&mut out, line);
                }
            } else {
                self.old[block.old.clone()]
                    .iter()
                    .for_each(|line| out.push_str(line));
            }
            at = block.old.end;
        }
        self.old[at..].iter().for_each(|line| out.push_str(line));
        out
    }

    /// The proposal as stored: unchanged lines from the base, added lines
    /// in the base's line ending.
    fn proposed_with_base_endings(&self) -> String {
        self.assemble(|_| true)
    }

    fn push_added(&self, out: &mut String, line: &str) {
        let text = line_text(line);
        out.push_str(text);
        if line.ends_with('\n') {
            out.push_str(if self.crlf { "\r\n" } else { "\n" });
        }
    }

    fn changes(&self) -> Vec<Change> {
        self.blocks
            .iter()
            .enumerate()
            .map(|(index, block)| {
                let removed: Vec<String> = self.old[block.old.clone()]
                    .iter()
                    .map(|line| line_text(line).to_string())
                    .collect();
                let added: Vec<String> = self.new[block.new.clone()]
                    .iter()
                    .map(|line| line_text(line).to_string())
                    .collect();
                // Context is unchanged lines only: it stops at the
                // neighbouring changes.
                let prev_end = index.checked_sub(1).map_or(0, |i| self.blocks[i].old.end);
                let next_start = self
                    .blocks
                    .get(index + 1)
                    .map_or(self.old.len(), |next| next.old.start);
                let before =
                    block.old.start.saturating_sub(CONTEXT_LINES).max(prev_end)..block.old.start;
                let after = block.old.end..(block.old.end + CONTEXT_LINES).min(next_start);
                let words = (removed.len() == 1 && added.len() == 1)
                    .then(|| word_ranges(&removed[0], &added[0]));
                Change {
                    index,
                    line: block.old.start,
                    context_before: self.texts(before),
                    context_after: self.texts(after),
                    removed,
                    added,
                    words,
                }
            })
            .collect()
    }

    fn texts(&self, range: Range<usize>) -> Vec<String> {
        self.old[range]
            .iter()
            .map(|line| line_text(line).to_string())
            .collect()
    }
}

/// A line's comparison key: the line with a CRLF terminator read as LF, so
/// line endings alone never make a change (except at the end of the note,
/// where a line with and one without a terminator differ).
fn line_key(line: &str) -> Cow<'_, str> {
    match line.strip_suffix("\r\n") {
        Some(text) => Cow::Owned(format!("{text}\n")),
        None => Cow::Borrowed(line),
    }
}

/// A line without its terminator.
fn line_text(line: &str) -> &str {
    line.strip_suffix('\n')
        .map(|text| text.strip_suffix('\r').unwrap_or(text))
        .unwrap_or(line)
}

/// Whether `text` ends every line with CRLF (and has at least one line
/// break).
fn uses_crlf(text: &str) -> bool {
    let breaks = text.matches('\n').count();
    breaks > 0 && text.matches("\r\n").count() == breaks
}

/// The changed words of a one-line replacement.
fn word_ranges(removed: &str, added: &str) -> WordRanges {
    let diff = TextDiff::from_words(removed, added);
    let mut ranges = WordRanges {
        removed: Vec::new(),
        added: Vec::new(),
    };
    let (mut old_at, mut new_at) = (0, 0);
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            ChangeTag::Equal => {
                old_at += len;
                new_at += len;
            }
            ChangeTag::Delete => {
                push_range(&mut ranges.removed, old_at..old_at + len);
                old_at += len;
            }
            ChangeTag::Insert => {
                push_range(&mut ranges.added, new_at..new_at + len);
                new_at += len;
            }
        }
    }
    ranges
}

/// Append `range`, merging it into the last one when they touch.
fn push_range(ranges: &mut Vec<Range<usize>>, range: Range<usize>) {
    match ranges.last_mut() {
        Some(last) if last.end == range.start => last.end = range.end,
        _ => ranges.push(range),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn staged(base: &str, proposed: &str) -> PendingEdits {
        let mut pending = PendingEdits::default();
        pending.stage("Note", base, proposed);
        pending
    }

    #[test]
    fn a_replaced_line_is_one_change_with_context_and_words() {
        let pending = staged(
            "a\nb\nold word here\nc\nd\ne\n",
            "a\nb\nnew word here\nc\nd\ne\n",
        );
        let changes = pending.changes("note");
        assert_eq!(
            changes,
            vec![Change {
                index: 0,
                line: 2,
                removed: vec!["old word here".to_string()],
                added: vec!["new word here".to_string()],
                context_before: vec!["a".to_string(), "b".to_string()],
                context_after: vec!["c".to_string(), "d".to_string()],
                words: Some(WordRanges {
                    removed: std::iter::once(0..3).collect(),
                    added: std::iter::once(0..3).collect(),
                }),
            }]
        );
    }

    #[test]
    fn separate_runs_are_separate_changes() {
        let pending = staged(
            "one\ntwo\nthree\nfour\nfive\n",
            "ONE\ntwo\nthree\nfive\nsix\n",
        );
        let changes = pending.changes("NOTE");
        assert_eq!(changes.len(), 3, "{changes:?}");
        assert_eq!(changes[0].line, 0);
        assert_eq!(changes[0].removed, ["one"]);
        assert_eq!(changes[0].added, ["ONE"]);
        assert!(changes[0].context_before.is_empty());
        assert_eq!(changes[1].line, 3);
        assert_eq!(changes[1].removed, ["four"]);
        assert!(changes[1].added.is_empty());
        assert_eq!(changes[1].words, None);
        // An insertion at the end: no context after it.
        assert_eq!(changes[2].line, 5);
        assert_eq!(changes[2].added, ["six"]);
        // Context stops at the neighbouring change.
        assert_eq!(changes[2].context_before, ["five"]);
        assert_eq!(changes[1].context_before, ["two", "three"]);
        assert_eq!(changes[1].context_after, ["five"]);
        assert!(changes[2].context_after.is_empty());
        assert_eq!(
            changes.iter().map(|c| c.index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[test]
    fn keep_applies_one_change_and_advance_base_moves_on() {
        let mut pending = staged("one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
        let body = pending.keep("note", 1, "one\ntwo\nthree\n").unwrap();
        assert_eq!(body, "one\ntwo\nTHREE\n");
        pending.advance_base("note", &body);
        let changes = pending.changes("note");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].index, 0);
        assert_eq!(changes[0].added, ["ONE"]);

        let body = pending.keep("note", 0, &body).unwrap();
        pending.advance_base("note", &body);
        assert_eq!(body, "ONE\ntwo\nTHREE\n");
        assert!(pending.is_empty());
    }

    #[test]
    fn keep_refuses_a_changed_note_and_a_missing_change() {
        let pending = staged("one\n", "two\n");
        assert_eq!(
            pending.keep("note", 0, "edited\n"),
            Err(PendingError::BaseChanged("Note".to_string()))
        );
        assert_eq!(
            pending.keep_all("note", "edited\n"),
            Err(PendingError::BaseChanged("Note".to_string()))
        );
        assert_eq!(
            pending.keep("note", 1, "one\n"),
            Err(PendingError::NoSuchChange {
                slug: "Note".to_string(),
                index: 1
            })
        );
        assert_eq!(
            pending.keep("other", 0, ""),
            Err(PendingError::NotStaged("other".to_string()))
        );
    }

    #[test]
    fn reject_drops_one_change_and_reject_all_the_entry() {
        let mut pending = staged("one\ntwo\nthree\n", "ONE\ntwo\nTHREE\n");
        pending.reject("note", 0).unwrap();
        assert_eq!(
            pending.staged_body("note").as_deref(),
            Some("one\ntwo\nTHREE\n")
        );
        assert!(matches!(
            pending.reject("note", 5),
            Err(PendingError::NoSuchChange { .. })
        ));
        pending.reject("note", 0).unwrap();
        assert!(pending.is_empty(), "nothing left to review");

        let mut pending = staged("a\n", "b\n");
        assert!(pending.reject_all("NOTE"));
        assert!(!pending.reject_all("note"));
        assert!(pending.is_empty());
    }

    #[test]
    fn keep_all_returns_the_proposal() {
        let mut pending = staged("a\nb\n", "a\nc\n");
        let body = pending.keep_all("note", "a\nb\n").unwrap();
        assert_eq!(body, "a\nc\n");
        pending.advance_base("note", &body);
        assert!(pending.is_empty());
    }

    #[test]
    fn two_edits_merge_with_the_original_base() {
        let mut pending = PendingEdits::default();
        pending.stage("note", "a\nb\n", "A\nb\n");
        // The second edit builds on the staged text; disk still has the base.
        pending.stage("note", "a\nb\n", "A\nB\n");
        assert_eq!(pending.base("note").as_deref(), Some("a\nb\n"));
        assert_eq!(pending.changes("note").len(), 1);
        // A proposal back to the base removes the entry.
        pending.stage("note", "a\nb\n", "a\nb\n");
        assert!(!pending.contains("note"));
    }

    #[test]
    fn crlf_notes_diff_by_text_and_keep_their_line_endings() {
        let base = "one\r\ntwo\r\nthree\r\n";
        // The agent writes LF; unchanged lines are not changes.
        let pending = staged(base, "one\ntwo\nTHREE\nfour\n");
        assert_eq!(
            pending.staged_body("note").as_deref(),
            Some("one\r\ntwo\r\nTHREE\r\nfour\r\n")
        );
        let changes = pending.changes("note");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].line, 2);
        assert_eq!(changes[0].removed, ["three"]);
        assert_eq!(changes[0].added, ["THREE", "four"]);
        assert_eq!(changes[0].context_before, ["one", "two"]);
        assert_eq!(
            pending.keep("note", 0, base).unwrap(),
            "one\r\ntwo\r\nTHREE\r\nfour\r\n"
        );
    }

    #[test]
    fn the_trailing_newline_is_a_change_of_its_own() {
        // A note without a trailing newline gets a line added.
        let pending = staged("a\nb", "a\nb\nc");
        let changes = pending.changes("note");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].removed, ["b"]);
        assert_eq!(changes[0].added, ["b", "c"]);
        assert_eq!(pending.keep("note", 0, "a\nb").unwrap(), "a\nb\nc");

        // Only the final newline goes: one change whose words are equal.
        let pending = staged("a\nb\n", "a\nb");
        let changes = pending.changes("note");
        assert_eq!(changes.len(), 1);
        assert_eq!(
            changes[0].words,
            Some(WordRanges {
                removed: Vec::new(),
                added: Vec::new()
            })
        );
        assert_eq!(pending.keep("note", 0, "a\nb\n").unwrap(), "a\nb");
    }

    #[test]
    fn summary_counts_lines_and_is_ordered_by_slug() {
        let mut pending = PendingEdits::default();
        pending.stage("beta", "a\nb\n", "a\nB\nc\n");
        pending.stage("Alpha", "x\n", "");
        pending.stage("gamma", "same\n", "same\n");
        assert_eq!(
            pending.summary(),
            vec![
                PendingSummary {
                    slug: "Alpha".to_string(),
                    added: 0,
                    removed: 1,
                    changes: 1,
                },
                PendingSummary {
                    slug: "beta".to_string(),
                    added: 2,
                    removed: 1,
                    changes: 1,
                },
            ]
        );
    }

    #[test]
    fn rename_moves_the_entry_and_rewrites_links() {
        let mut pending = PendingEdits::default();
        pending.stage("old", "a\n", "b\n");
        pending.stage("linker", "See [[old]].\n", "See [[old]] again.\n");
        pending.rename_note("old", "new");
        assert!(!pending.contains("old"));
        assert_eq!(pending.staged_body("new").as_deref(), Some("b\n"));
        assert_eq!(pending.summary()[1].slug, "new");
        assert_eq!(pending.base("linker").as_deref(), Some("See [[new]].\n"));
        assert_eq!(
            pending.staged_body("linker").as_deref(),
            Some("See [[new]] again.\n")
        );
    }

    #[test]
    fn changes_follow_the_diff_order_whatever_indexes_similar_reports() {
        // similar's Myers reports the insert's old index out of place here.
        let base = "b\nb\n\nc\n";
        let proposed = "b\nc\nc\nc\na\nc\nc\na";
        let mut pending = staged(base, proposed);
        let changes = pending.changes("note");
        assert_eq!(changes.len(), 2, "{changes:?}");
        assert_eq!((changes[0].line, changes[1].line), (1, 4));
        assert_eq!(changes[0].removed, ["b", ""]);
        assert_eq!(changes[1].added.len(), 6);
        let body = pending.keep("note", 1, base).unwrap();
        pending.advance_base("note", &body);
        let body = pending.keep("note", 0, &body).unwrap();
        pending.advance_base("note", &body);
        assert_eq!(body, proposed);
        assert!(pending.is_empty());
    }

    #[test]
    fn cave_operations_carry_and_drop_entries() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("sub")).unwrap();
        std::fs::create_dir(dir.path().join("gone")).unwrap();
        std::fs::write(dir.path().join("a.md"), "a\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "b\n").unwrap();
        std::fs::write(dir.path().join("gone/c.md"), "c\n").unwrap();
        let mut cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        for slug in ["a", "b", "c"] {
            cave.stage_note_body(slug, "staged\n").unwrap();
        }
        let pending = cave.pending_edits().clone();

        cave.rename_note("a", "renamed").unwrap();
        assert_eq!(
            pending.lock().staged_body("renamed").as_deref(),
            Some("staged\n")
        );
        assert!(!pending.lock().contains("a"));

        cave.relocate_note("renamed", Some("again"), None).unwrap();
        assert!(pending.lock().contains("again"));

        // A move keeps the slug, and so the entry.
        cave.move_note("again", Some(std::path::Path::new("sub")))
            .unwrap();
        assert!(pending.lock().contains("again"));

        cave.delete_note("b").unwrap();
        assert!(!pending.lock().contains("b"));
        cave.delete_folder(std::path::Path::new("gone")).unwrap();
        assert!(!pending.lock().contains("c"));
        assert_eq!(pending.lock().summary().len(), 1);
    }

    #[test]
    fn a_change_is_kept_after_a_rename_rewrote_links_in_its_base() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("a.md"),
            "---\ntags: [x]\n---\nSee [[b]].\nEnd.\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("c.md"), "Also [[b|B]].\r\nEnd.\r\n").unwrap();
        std::fs::write(dir.path().join("b.md"), "Back to [[a]] and [[b]].\nTail.\n").unwrap();
        let mut cave = crate::cave::Cave::open(dir.path().to_path_buf()).unwrap();
        cave.stage_note_body("a", "See [[b]].\nEnd!\n").unwrap();
        cave.stage_note_body("c", "Also [[b|B]].\nEnd!\n").unwrap();
        cave.stage_note_body("b", "Back to [[a]] and [[b]].\nTail!\n")
            .unwrap();
        let pending = cave.pending_edits().clone();

        cave.rename_note("b", "bee").unwrap();

        // A note linking to the renamed one: frontmatter, then CRLF.
        for (slug, kept) in [
            ("a", "See [[bee]].\nEnd!\n"),
            ("c", "Also [[bee|B]].\r\nEnd!\r\n"),
        ] {
            let disk = cave.read_note(slug).unwrap().content;
            let body = pending.lock().keep(slug, 0, &disk).unwrap();
            assert_eq!(body, kept);
            cave.save_note(slug, &body).unwrap();
            pending.lock().advance_base(slug, &body);
            assert!(!pending.lock().contains(slug));
        }
        let a = std::fs::read_to_string(dir.path().join("a.md")).unwrap();
        assert!(a.starts_with("---\ntags: [x]\n"), "{a}");
        assert!(a.ends_with("See [[bee]].\nEnd!\n"), "{a}");

        // The renamed note itself, whose self-link was rewritten.
        let disk = cave.read_note("bee").unwrap().content;
        assert_eq!(disk, "Back to [[a]] and [[bee]].\nTail.\n");
        let body = pending.lock().keep_all("bee", &disk).unwrap();
        assert_eq!(body, "Back to [[a]] and [[bee]].\nTail!\n");
    }

    #[test]
    fn core_state_shares_and_clears_the_staging_area() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.md"), "a\n").unwrap();
        let state = crate::CoreState::new(granit_types::AppConfig::default());
        state.set_cave(Some(
            crate::cave::Cave::open(dir.path().to_path_buf()).unwrap(),
        ));
        state
            .with_cave(|cave| cave.stage_note_body("a", "b\n"))
            .unwrap();
        assert_eq!(state.pending_edits().summary()[0].slug, "a");

        // Opening a cave (or closing one) drops what the old one staged.
        state.install_cave(crate::open::prepare_cave(dir.path().to_path_buf()).unwrap());
        assert!(state.pending_edits().is_empty());
        state
            .with_cave(|cave| cave.stage_note_body("a", "b\n"))
            .unwrap();
        assert!(!state.pending_edits().is_empty());
        state.set_cave(None);
        assert!(state.pending_edits().is_empty());
    }

    /// Lines drawn from a small alphabet, so diffs have both equal and
    /// changed runs; some notes end without a newline, some use CRLF.
    fn body() -> impl Strategy<Value = String> {
        (
            prop::collection::vec(prop::sample::select(vec!["a", "b", "c", "d", ""]), 0..12),
            any::<bool>(),
            any::<bool>(),
        )
            .prop_map(|(lines, trailing, crlf)| {
                let eol = if crlf { "\r\n" } else { "\n" };
                let mut text = lines.join(eol);
                if trailing && !lines.is_empty() {
                    text.push_str(eol);
                }
                text
            })
    }

    proptest! {
        #[test]
        fn keeping_every_change_in_any_order_yields_the_proposal(
            base in body(),
            proposed in body(),
            picks in prop::collection::vec(any::<prop::sample::Index>(), 64),
        ) {
            let mut pending = PendingEdits::default();
            pending.stage("note", &base, &proposed);
            let Some(expected) = pending.staged_body("note") else {
                // Nothing to review: the proposal reads as the base.
                return Ok(());
            };
            let mut disk = base.clone();
            for pick in &picks {
                let changes = pending.changes("note");
                if changes.is_empty() {
                    break;
                }
                let index = pick.index(changes.len());
                disk = pending.keep("note", index, &disk).unwrap();
                pending.advance_base("note", &disk);
            }
            prop_assert!(pending.is_empty(), "changes left: {:?}", pending.changes("note"));
            prop_assert_eq!(disk, expected);
        }

        #[test]
        fn rejecting_every_change_yields_the_base(
            base in body(),
            proposed in body(),
            picks in prop::collection::vec(any::<prop::sample::Index>(), 64),
        ) {
            let mut pending = PendingEdits::default();
            pending.stage("note", &base, &proposed);
            for pick in &picks {
                let changes = pending.changes("note");
                if changes.is_empty() {
                    break;
                }
                pending.reject("note", pick.index(changes.len())).unwrap();
            }
            prop_assert!(pending.is_empty());
            // Nothing was written: the note keeps its base.
            prop_assert_eq!(pending.keep_all("note", &base), Err(PendingError::NotStaged("note".to_string())));
        }
    }
}

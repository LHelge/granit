//! Where a wiki-link points once it resolves: a note, and a heading anchor
//! in it when the target named an anchor.
//!
//! [`super::Cave::resolve_link`] returns this rather than an href string,
//! because a note name may itself hold `#` (`C# notes`): splitting
//! `"C# notes#intro"` again cannot tell the note from the anchor.

/// A resolved wiki-link target: the canonical slug of the note, and the id
/// of the heading anchor when the link named an anchor rather than a note.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ResolvedLink {
    /// The note's canonical slug, as stored in the cave.
    pub slug: String,
    /// The heading anchor id (`{#id}`), when the link named an anchor.
    pub anchor: Option<String>,
}

impl ResolvedLink {
    /// A link to the note `slug` itself.
    pub fn note(slug: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            anchor: None,
        }
    }

    /// A link to the heading anchor `anchor` in the note `slug`.
    pub fn anchor(slug: impl Into<String>, anchor: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            anchor: Some(anchor.into()),
        }
    }
}

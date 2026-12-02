//! Resolving the chat's `wiki:` links against the cave.
//!
//! The rewriter turns `[[target]]` into a link to `wiki:target`. The view's
//! `.link()` hook runs on every draw and must not lock anything, so the
//! panel resolves targets ahead of time into a [`LinkTargets`] snapshot
//! (when they arrive, and again after every cave change) and the hook only
//! looks them up: a resolved target stays a link, a broken one is drawn as
//! plain text. A click looks the target up in the same snapshot, so the note
//! and anchor come from the cave's [`ResolvedLink`], never from re-reading an
//! href (a note name may hold `#`).

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::base::text::Link;
use granit_core::cave::{Cave, ResolvedLink};

use super::wiki_links::WIKI_SCHEME;

/// Wiki-link targets by lowercase name, with what they resolve to (`None`:
/// broken). Shared with the view's link hooks as an immutable snapshot.
#[derive(Clone, Debug, Default)]
pub struct LinkTargets(Arc<HashMap<String, Option<ResolvedLink>>>);

impl LinkTargets {
    /// Resolve `targets` not seen yet (all of them when `refresh`) with
    /// `resolve`, which is the cave's [`Cave::resolve_link`].
    pub fn resolve(
        &mut self,
        targets: impl IntoIterator<Item = String>,
        refresh: bool,
        resolve: impl Fn(&str) -> Option<ResolvedLink>,
    ) {
        let mut map = (*self.0).clone();
        let mut names: Vec<String> = targets.into_iter().map(|t| t.to_lowercase()).collect();
        if refresh {
            names.extend(map.keys().cloned());
        }
        names.retain(|name| refresh || !map.contains_key(name));
        if names.is_empty() {
            return;
        }
        for name in names {
            let resolved = resolve(&name);
            map.insert(name, resolved);
        }
        self.0 = Arc::new(map);
    }

    /// Resolve against an open cave.
    pub fn resolve_in(&mut self, targets: Vec<String>, refresh: bool, cave: &Cave) {
        self.resolve(targets, refresh, |name| cave.resolve_link(name));
    }

    /// Forget every target.
    pub fn clear(&mut self) {
        self.0 = Arc::default();
    }

    /// The note `target` opens, when it has been resolved and exists.
    pub fn get(&self, target: &str) -> Option<&ResolvedLink> {
        self.0.get(&target.to_lowercase())?.as_ref()
    }

    /// The view's link hook: keep a `wiki:` link whose target resolves, or
    /// draw it as text when it is broken (or not resolved yet). Other links
    /// are left alone.
    pub fn retarget(&self, link: &Link) -> Option<Link> {
        match link.url.strip_prefix(WIKI_SCHEME) {
            Some(target) => self.get(target).map(|_| link.clone()),
            None => Some(link.clone()),
        }
    }

    /// Where a clicked link goes: a `wiki:` link to the note its target
    /// resolved to (`None` when it is broken), anything else outside.
    pub fn classify(&self, url: &str) -> Option<LinkTarget> {
        match url.strip_prefix(WIKI_SCHEME) {
            Some(target) => self.get(target).cloned().map(LinkTarget::Note),
            None => Some(LinkTarget::External(url.to_string())),
        }
    }
}

/// Where a clicked link goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A note of the cave, optionally at a heading anchor.
    Note(ResolvedLink),
    /// Anything else, for the system's opener if
    /// [`crate::external_links::is_external_url`] allows it.
    External(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn targets() -> LinkTargets {
        let mut targets = LinkTargets::default();
        targets.resolve(
            [
                "Note".to_string(),
                "Volvo".to_string(),
                "ghost".to_string(),
                "C# notes".to_string(),
                "Heading".to_string(),
            ],
            false,
            |name| match name {
                "note" => Some(ResolvedLink::note("Note")),
                "volvo" => Some(ResolvedLink::anchor("cars", "volvo")),
                "c# notes" => Some(ResolvedLink::note("C# notes")),
                "heading" => Some(ResolvedLink::anchor("C# notes", "Heading")),
                _ => None,
            },
        );
        targets
    }

    #[test]
    fn resolved_links_stay_links_and_broken_ones_are_text() {
        let targets = targets();
        let link = |url: &str| targets.retarget(&Link::new(url.to_string())).map(|l| l.url);
        assert_eq!(link("wiki:note").as_deref(), Some("wiki:note"));
        assert_eq!(link("wiki:Volvo").as_deref(), Some("wiki:Volvo"));
        assert_eq!(link("wiki:ghost"), None);
        assert_eq!(link("wiki:never-seen"), None);
        assert_eq!(
            link("https://example.com").as_deref(),
            Some("https://example.com")
        );
    }

    #[test]
    fn refreshing_re_resolves_known_targets() {
        let mut targets = targets();
        targets.resolve(Vec::new(), true, |name| {
            Some(ResolvedLink::note(format!("new-{name}")))
        });
        assert_eq!(targets.get("ghost"), Some(&ResolvedLink::note("new-ghost")));
    }

    #[test]
    fn a_clicked_anchor_link_opens_its_note_at_the_anchor() {
        assert_eq!(
            targets().classify("wiki:Volvo"),
            Some(LinkTarget::Note(ResolvedLink::anchor("cars", "volvo")))
        );
    }

    #[test]
    fn a_clicked_link_to_a_note_named_with_a_hash_opens_that_note() {
        assert_eq!(
            targets().classify("wiki:C# notes"),
            Some(LinkTarget::Note(ResolvedLink::note("C# notes")))
        );
        assert_eq!(
            targets().classify("wiki:Heading"),
            Some(LinkTarget::Note(ResolvedLink::anchor(
                "C# notes", "Heading"
            )))
        );
    }

    #[test]
    fn a_clicked_broken_link_goes_nowhere() {
        assert_eq!(targets().classify("wiki:ghost"), None);
        assert_eq!(targets().classify("wiki:never-seen"), None);
    }

    #[test]
    fn a_clicked_other_link_is_external() {
        assert_eq!(
            targets().classify("https://x.y"),
            Some(LinkTarget::External("https://x.y".into()))
        );
    }
}

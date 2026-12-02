---
id: duj.g3
title: "Open the right note from a chat link when its name holds a #"
status: done
priority: P1
created: "2026-12-02T20:17:13.605738164Z"
updated: "2026-12-02T21:38:24.829440165Z"
tags:
  - backend
  - frontend
depends_on:
  - duj.2t
attempts: 1
---

## Summary
`Cave::resolve_link` returns `"slug#anchor"` as one string and each view splits it itself, differently. The note view checks `lookup_slug` first and uses `rsplit_once('#')` (`note_view/links.rs:474-487`); the chat's `classify` uses `split_once('#')` with no slug check (`chat/links.rs:88-95`), so a chat link to a note named `C# notes` opens slug `C` at anchor ` notes`.

## Acceptance Criteria
- [ ] The core returns a structured target, e.g. `ResolvedLink { slug: String, anchor: Option<String> }`, from the link resolution the views use; no view splits an href on `#`.
- [ ] The chat's `LinkTargets` stores that target instead of a re-parsed href, and `classify` no longer parses a slug.
- [ ] Tests: a chat link and an editor link to `C# notes`, and to `C# notes#Heading`, open that note (at that heading).
- [ ] Docs: `architecture/core.md` or `markdown.md` where `resolve_link` is described; `app-chat.md` for `LinkTargets`.

## Implementation Notes
- Rendered HTML (slides, export) still needs an href string: keep a way to format the target as one (`Display` on `ResolvedLink`), in the core.
- Find every caller of `resolve_link` across `granit-core` and `granit-app` before changing its return type.

## Edge Cases
- A link to a missing note stays a broken link in both views.
- An anchor that itself holds `#`.
---
id: duj.2t
title: Open only web and mail links from the chat
status: done
priority: P1
created: "2026-12-02T20:16:06.096862418Z"
updated: "2026-12-02T21:07:47.399199199Z"
tags:
  - frontend
  - agent
attempts: 1
---

## Summary
The editor opens an external link only if `is_safe_external_url` allows it (`note_view/links.rs:109`: http, https, mailto). The chat calls `cx.open_url(&url)` on any link (`chat/mod.rs:1499`), and chat links are written by the model, so `file:` and app-handler URLs are reachable.

## Acceptance Criteria
- [ ] One shared guard (moved out of `note_view/links.rs` to a place both views use) opens external links for the editor and the chat.
- [ ] Clicking a `file:///…` or custom-scheme link in a chat reply opens nothing. Test in `chat/tests.rs`.
- [ ] `note_view/commands.rs:28` `is_url` is built on the same scheme list, so "is a URL" for Insert link and "may be opened" cannot drift.
- [ ] Docs: `architecture/app-chat.md` or `app-note-view.md`, wherever link opening is described.

## Edge Cases
- Scheme matching is case-insensitive (`HTTPS://`).
- A refused link does nothing silently, as in the editor today.
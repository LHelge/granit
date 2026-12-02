---
id: duj.ca
title: Give the note view's save, image and diagram paths typed errors
status: done
priority: P2
created: "2026-12-02T20:19:03.360910212Z"
updated: "2026-12-02T22:12:38.561230541Z"
tags:
  - editor
  - frontend
depends_on:
  - duj.ng
attempts: 1
---

## Summary
The save path has no error type. `write_snapshot -> Result<(), String>` (`note_view/mod.rs:1399`), `save_before_leaving` (`:810`), `Failed(String)` (`note_view/save.rs:30,41`), `note_view/header.rs:267-272`, `note_view/paste.rs:68,204-209`, the chat's `BeforeSend` (`chat/mod.rs:148`) and `agent_changed(Result<bool, String>)` (`:1219`) all carry strings; "the note's cave is no longer open" is a literal built in three places; `NoteSession::finish<E: Display>` (`save.rs:257`) is generic only because of that. `load_image` (`note_view/images.rs:97-108`) and `render_diagram` (`note_view/diagrams.rs:43-68`) return `Result<_, String>` with `map_err(|err| err.to_string())` and literals.

## Acceptance Criteria
- [ ] A `SaveError` `thiserror` enum in `save.rs` (`CaveClosed`, `Reviewing`, `Cave(#[from] CaveError)`) is returned by `write_snapshot`, `commit_description`, the paste path and `save_before_leaving`; `finish` takes `Result<(), SaveError>` and loses its generic parameter.
- [ ] `ImageError { NotAnImage, OutsideCave, Io(#[from] std::io::Error), Decode(..) }` and `DiagramError { Render(#[from] MermaidError), Rasterize(..), Empty }`; `ImageCache::finish` and `DiagramCache::finish` take them; the io calls use `?`.
- [ ] The text the header, the top bar and the image/diagram placeholders show is unchanged; stringify only there.
- [ ] `note_view/tests.rs` pass, including the save-failure and cave-closed cases.
- [ ] Docs: `architecture/app-note-view.md` (the save path).

## Edge Cases
- Saving while the agent's edits are under review stays refused with the same message.
- The save state must stay `Clone` if the view clones it for drawing: keep the text in the drawn state, the enum in the result.
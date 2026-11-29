---
id: gve.3u
title: The delete question links to the note it would delete
status: done
priority: P2
created: "2026-11-29T21:47:54.168897392Z"
updated: "2026-11-29T21:53:08.044744418Z"
attempts: 1
---

Asked during the run: in the chat's delete card (`granit-app/src/chat/delete_card.rs`, the agent asks to delete a note), the note's name should be a link that opens the note in the main area, so the user can look at it before answering. Open it the way chat links do (`ChatEvent::OpenNote` → `Workspace::open_note_at`). The card stays and keeps waiting for the answer; opening the note must not answer it (keys typed in the note never answer the card, as today). Only a note subject is a link; a folder question stays plain text (build only what is needed). The link looks like the chat's links (accent, pointer cursor, hover), carries a debug selector (e.g. `delete-confirm-note`). The question text stays the core's `DeleteSubject::question()` wording; if the name must be split out for the link, take it from the `DeleteSubject` rather than parsing the string, adding a core helper if needed. Update CLAUDE.md's delete card description and the wiki where it describes the delete question. Acceptance: an app test clicks the name and the note opens while the request still waits; a folder question has no link.
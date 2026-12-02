---
id: dqg
title: Split the cave and markdown tests that check several scenarios
status: open
priority: P3
created: "2026-12-02T23:54:57.825190199Z"
updated: "2026-12-02T23:54:57.825190199Z"
---

Found in duj.8y (rename-only, so these were left whole). Each still checks several outcomes; split by outcome per rust.md's Tests section.

- cave/notes.rs: a_note_survives_create_read_save_rename_and_delete, a_refused_relocation_changes_nothing
- cave/folders.rs: a_refused_folder_relocation_changes_nothing (five refusals), relocating_a_folder_renames_moves_or_does_both
- cave/agent_docs.rs: task_edits_splice_body_and_description_and_rename_moves_the_file, a_written_system_prompt_reads_back_and_a_missing_one_is_none
- cave/presentations.rs: renaming_a_presentation_moves_its_file
- cave/mod.rs: note_and_relative_dirs_are_slash_paths_from_the_cave_root, existing_folder_refuses_a_file_a_missing_folder_and_an_escape
- markdown/builder.rs: the_presentation_is_kept_replaced_or_cleared_as_asked
- markdown/presentation.rs: body_only_renders_a_leading_block_as_content

Also: agent and app tests named `<function>_<input>` without a test_ prefix could be renamed after their outcome.

Acceptance: one scenario per test, named after the outcome; the test count per crate does not drop.
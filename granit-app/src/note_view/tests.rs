//! Headless window tests of the note editor: loading and saving, the
//! stale-layout presses, wiki-links and completion, find, images, and the
//! byte-identical round-trip of the edge-case fixtures.

use std::path::Path;

use gpui::{
    point, px, AppContext as _, Context, Entity, EntityInputHandler, Focusable as _, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, Pixels, PlatformInput, Point, TestAppContext,
    VisualTestContext, Window,
};
use granit_core::agent::{AgentStream, AgentStreamItem, FinishedTurn};
use granit_core::cave::{DocumentHeader, HeaderEdit};
use granit_core::markdown::Markdown;
use zorite_editor::EditorState;

use super::save::{FlushOutcome, SaveError, SaveStatus};
use super::{wiki_links, NoteView, Reveal, AUTOSAVE_DELAY};
use crate::cave_ops;
use crate::events::{AgentDocKind, CaveEvent, CaveEvents};
use crate::host::Host;
use crate::tests::{fixture_cave, App};

/// Pasting an image from the clipboard.
mod paste;
/// Presenting the open note and following its edits.
mod present;

const NOTE_A_BODY: &str = "# A\n\nAlpha links [[b]].\n";
const NOTE_B: &str = "# B\n";

fn view(app: &App, cx: &mut TestAppContext) -> Entity<NoteView> {
    cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone())
}

/// Run `f` on the note view with the window, then let effects settle.
fn update_view<R>(
    app: &App,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut NoteView, &mut Window, &mut Context<NoteView>) -> R,
) -> R {
    let view = view(app, cx);
    let result = cx
        .update_window(app.window, |_, window, cx| {
            view.update(cx, |view, cx| f(view, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    result
}

fn editor(app: &App, cx: &mut TestAppContext) -> Entity<EditorState> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.editor().cloned())
        .expect("the editor is installed")
}

/// Run `f` on the editor with the window, then let effects settle.
fn update_editor<R>(
    app: &App,
    cx: &mut TestAppContext,
    f: impl FnOnce(&mut EditorState, &mut Window, &mut Context<EditorState>) -> R,
) -> R {
    let editor = editor(app, cx);
    let result = cx
        .update_window(app.window, |_, window, cx| {
            editor.update(cx, |editor, cx| f(editor, window, cx))
        })
        .unwrap();
    cx.run_until_parked();
    result
}

fn text(app: &App, cx: &mut TestAppContext) -> String {
    let view = view(app, cx);
    cx.read_entity(&view, |view, cx| {
        view.text(cx).unwrap_or_default().to_string()
    })
}

fn cursor(app: &App, cx: &mut TestAppContext) -> usize {
    let editor = editor(app, cx);
    cx.read_entity(&editor, |editor, _| editor.cursor())
}

fn open(app: &App, slug: &str, cx: &mut TestAppContext) {
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some(slug.to_string()), cx)
    });
}

/// Append `text` at the end of the note as typed input.
fn type_at_end(app: &App, text: &str, cx: &mut TestAppContext) {
    update_editor(app, cx, |editor, window, cx| {
        let end = editor.text().len();
        editor.set_cursor(end, cx);
        editor.replace_text_in_range(None, text, window, cx);
    });
}

/// Put the caret at `offset`, focus the editor and paint, so typed input
/// and bound keys reach it.
fn focus_at(app: &App, offset: usize, cx: &mut TestAppContext) {
    update_editor(app, cx, |editor, window, cx| {
        editor.set_cursor(offset, cx);
        editor.focus(window, cx);
    });
    app.draw(cx);
}

fn focus_at_end(app: &App, cx: &mut TestAppContext) {
    let end = text(app, cx).len();
    focus_at(app, end, cx);
}

fn type_text(app: &App, text: &str, cx: &mut TestAppContext) {
    cx.simulate_input(app.window, text);
    cx.run_until_parked();
    app.draw(cx);
}

fn keys(app: &App, keys: &str, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(app.window, keys);
    cx.run_until_parked();
    app.draw(cx);
}

fn read(dir: &Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn flush(app: &App, cx: &mut TestAppContext) -> FlushOutcome {
    update_view(app, cx, |view, _, cx| view.flush(cx))
}

#[gpui::test]
fn opening_and_switching_without_edits_writes_nothing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let note_a = read(dir.path(), "a.md");
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    assert_eq!(
        text(&app, cx),
        NOTE_A_BODY,
        "the editor never sees frontmatter"
    );
    app.draw(cx);
    open(&app, "b", cx);
    assert_eq!(text(&app, cx), NOTE_B);
    app.draw(cx);
    open(&app, "a", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();

    assert_eq!(read(dir.path(), "a.md"), note_a);
    assert_eq!(read(dir.path(), "sub/b.md"), NOTE_B);
}

#[gpui::test]
fn each_note_gets_a_fresh_editor_sharing_one_highlighter(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("code1.md"),
        "# One\n\n```rust\nfn a() {}\n```\n\n```rust\nfn b() {}\n```\n",
    )
    .unwrap();
    std::fs::write(
        dir.path().join("code2.md"),
        "# Two\n\n```rust\nstruct S;\n```\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "code1", cx);
    app.draw(cx);
    let first = editor(&app, cx);
    let languages = |cx: &mut TestAppContext| {
        let view = view(&app, cx);
        cx.read_entity(&view, |view, _| view.highlighter.languages())
    };
    assert_eq!(languages(cx), 1, "the code blocks were highlighted");

    open(&app, "code2", cx);
    app.draw(cx);
    let second = editor(&app, cx);
    assert_ne!(first.entity_id(), second.entity_id());
    assert_eq!(languages(cx), 1, "rust is parsed once for every editor");
}

#[gpui::test]
fn the_save_key_writes_at_once_and_keeps_frontmatter(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    focus_at_end(&app, cx);
    type_text(&app, "!", cx);
    assert_eq!(read(dir.path(), "a.md").matches('!').count(), 0);

    keys(&app, super::SAVE_KEY, cx);

    let raw = read(dir.path(), "a.md");
    assert!(
        raw.starts_with("---\nicon: Star\nfavorite: true\n"),
        "{raw}"
    );
    assert!(raw.ends_with("---\n# A\n\nAlpha links [[b]].\n!"), "{raw}");
    let view = view(&app, cx);
    let status = cx.read_entity(&view, |view, _| view.save_status());
    assert_eq!(status, Some(SaveStatus::Clean));
}

#[gpui::test]
fn edits_are_saved_after_the_holdoff(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "x", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY / 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "sub/b.md"), NOTE_B);

    // A further edit restarts the quiet period.
    type_at_end(&app, "y", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 3 / 4);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "sub/b.md"), NOTE_B);

    cx.executor().advance_clock(AUTOSAVE_DELAY);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\nxy");
}

#[gpui::test]
fn switching_notes_writes_pending_edits_to_the_old_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let note_a = read(dir.path(), "a.md");
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    open(&app, "a", cx);
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\nz");
    assert_eq!(text(&app, cx), NOTE_A_BODY);
    // The cancelled holdoff does not write the new note.
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "a.md"), note_a);
}

#[gpui::test]
fn a_failed_save_keeps_the_note_open(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    // Make the write fail: the note's folder is replaced by a file.
    std::fs::remove_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub"), "").unwrap();

    open(&app, "a", cx);

    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    assert_eq!(text(&app, cx), "# B\nz");
    let view = view(&app, cx);
    let status = cx.read_entity(&view, |view, _| view.save_status());
    assert!(matches!(status, Some(SaveStatus::Failed(_))), "{status:?}");
    app.draw(cx);
}

#[gpui::test]
fn pending_edits_are_written_on_quit(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "q", cx);
    cx.update(|cx| cx.shutdown());
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\nq");
}

#[gpui::test]
fn pending_edits_are_written_before_another_cave_opens(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "c", cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\nc");
    assert_eq!(read(other.path(), "sub/b.md"), NOTE_B);
    assert_eq!(app.active_note(cx), None);
}

#[gpui::test]
fn a_cave_switch_is_refused_while_the_edits_cannot_be_saved(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    std::fs::remove_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub"), "").unwrap();

    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });

    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(dir.path().to_path_buf())
    );
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
    assert_eq!(text(&app, cx), "# B\nz");
    let failure = cx.read_entity(&app.workspace, |workspace, _| workspace.failure());
    assert!(
        failure.is_some_and(|message| message.contains("could not be saved")),
        "the refusal is shown"
    );
    app.draw(cx);
}

#[gpui::test]
fn a_failed_write_is_the_caves_error(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    std::fs::remove_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub"), "").unwrap();

    let outcome = flush(&app, cx);
    let FlushOutcome::Failed(err) = outcome else {
        panic!("the write fails: {outcome:?}");
    };
    assert!(matches!(err, SaveError::Cave(_)), "{err:?}");
    let view = view(&app, cx);
    let status = cx.read_entity(&view, |view, _| view.save_status());
    assert_eq!(status, Some(SaveStatus::Failed(err.to_string())));
}

/// The core holds another cave (as it does when a cave switch was not
/// made through the workspace): the note's edits are not written into it.
#[gpui::test]
fn edits_are_not_saved_once_the_notes_cave_is_closed(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    cx.update(|cx| {
        let prepared = granit_core::open::prepare_cave(other.path().to_path_buf()).unwrap();
        Host::core(cx).install_cave(prepared);
    });

    let outcome = flush(&app, cx);
    assert!(
        matches!(outcome, FlushOutcome::Failed(SaveError::CaveClosed { .. })),
        "{outcome:?}"
    );
    let view = view(&app, cx);
    let status = cx.read_entity(&view, |view, _| view.save_status());
    assert_eq!(
        status,
        Some(SaveStatus::Failed(
            "the note's cave is no longer open".into()
        ))
    );
    let leaving = update_view(&app, cx, |view, _, cx| view.save_before_leaving(cx));
    assert_eq!(
        leaving.unwrap_err().to_string(),
        "the edits to b could not be saved: the note's cave is no longer open"
    );
    assert_eq!(read(dir.path(), "sub/b.md"), NOTE_B);
    assert_eq!(read(other.path(), "sub/b.md"), NOTE_B);
}

#[gpui::test]
fn edits_made_while_another_cave_opens_go_to_the_old_cave(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    let editor = editor(&app, cx);
    // Start the switch, then type before the new cave has been prepared.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace.update(cx, |workspace, cx| {
            workspace.open_cave(other.path().to_path_buf(), cx)
        });
        editor.update(cx, |editor, cx| {
            let end = editor.text().len();
            editor.set_cursor(end, cx);
            editor.replace_text_in_range(None, "late", window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();

    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(other.path().to_path_buf())
    );
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\nlate");
    assert_eq!(read(other.path(), "sub/b.md"), NOTE_B);
}

#[gpui::test]
fn a_clean_note_follows_changes_on_disk_and_a_dirty_one_keeps_its_edits(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    let agent_writes = |body: &str, cx: &mut TestAppContext| {
        let body = body.to_string();
        cx.update(|cx| {
            Host::core(cx)
                .with_cave(|cave| cave.save_note("b", &body))
                .unwrap();
            CaveEvents::emit(CaveEvent::NotesChanged, cx);
        });
        cx.run_until_parked();
    };

    agent_writes("# B from the agent\n", cx);
    assert_eq!(text(&app, cx), "# B from the agent\n");

    type_at_end(&app, "mine", cx);
    agent_writes("# B again\n", cx);
    assert_eq!(text(&app, cx), "# B from the agent\nmine");
    flush(&app, cx);
    assert_eq!(read(dir.path(), "sub/b.md"), "# B from the agent\nmine");
}

#[gpui::test]
fn a_renamed_note_keeps_its_pending_edits(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "!", cx);
    cx.update(|cx| cave_ops::rename_note("b", "c", cx)).unwrap();
    cx.run_until_parked();

    assert_eq!(app.active_note(cx).as_deref(), Some("c"));
    assert_eq!(text(&app, cx), "# B\n!");
    flush(&app, cx);
    assert_eq!(read(dir.path(), "sub/c.md"), "# B\n!");
}

#[gpui::test]
fn a_deleted_note_closes_without_writing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "!", cx);
    cx.update(|cx| cave_ops::delete_note("b", cx)).unwrap();
    cx.run_until_parked();

    assert_eq!(app.active_note(cx), None);
    assert!(!dir.path().join("sub/b.md").exists());
}

// ── Stale layout ────────────────────────────────────────────────────────

/// Window position of the painted text at byte `offset` of the open note.
fn painted_position(app: &App, offset: usize, cx: &mut TestAppContext) -> Point<Pixels> {
    let editor = editor(app, cx);
    let caret = cx
        .read_entity(&editor, |editor, _| editor.bounds_for_offset(offset))
        .expect("the offset was painted");
    point(caret.left() + px(2.), caret.top() + caret.size.height / 2.)
}

/// A cave with a note of many short lines next to the one-line `b`.
fn long_cave() -> (tempfile::TempDir, String) {
    let dir = fixture_cave();
    let long: String = (0..60).map(|i| format!("Line {i}\n")).collect();
    std::fs::write(dir.path().join("long.md"), &long).unwrap();
    (dir, long)
}

/// Run `act`, then deliver a left press at `position` before anything
/// paints again: on macOS, input queued behind a slow frame reaches the
/// views in that state.
fn press_before_paint(
    app: &App,
    position: Point<Pixels>,
    act: impl FnOnce(&App, &mut Window, &mut gpui::App),
    cx: &mut TestAppContext,
) {
    cx.update_window(app.window, |_, window, cx| {
        act(app, window, cx);
        let _ = window.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 1,
                first_mouse: false,
            }),
            cx,
        );
        let _ = window.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Modifiers::none(),
                click_count: 1,
            }),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
}

/// A press over the previous note's lower rows, arriving after a switch to
/// a shorter note and before the next paint.
#[gpui::test]
fn a_press_before_the_switched_note_is_painted_does_not_panic(cx: &mut TestAppContext) {
    let (dir, long) = long_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "long", cx);
    app.draw(cx);
    let position = painted_position(&app, long.find("Line 20").unwrap(), cx);

    press_before_paint(
        &app,
        position,
        |app, _, cx| {
            app.workspace.update(cx, |workspace, cx| {
                workspace.open_note(Some("b".into()), cx)
            })
        },
        cx,
    );
    assert_eq!(text(&app, cx), NOTE_B);
    app.draw(cx);
}

/// Within one editor, an edit that removes lines leaves the painted layout
/// behind until the next paint. zorite-editor 0.11.7 indexed past its line
/// table on a press over a removed row; the patched editor ignores it.
#[gpui::test]
fn a_press_after_an_edit_before_paint_is_ignored(cx: &mut TestAppContext) {
    let (dir, long) = long_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "long", cx);
    app.draw(cx);
    let position = painted_position(&app, long.find("Line 20").unwrap(), cx);
    let editor = editor(&app, cx);

    // Select all and type over it, as the user would.
    press_before_paint(
        &app,
        position,
        |_, window, cx| {
            editor.update(cx, |editor, cx| {
                let utf16_len = editor.text().encode_utf16().count();
                editor.replace_text_in_range(Some(0..utf16_len), "x", window, cx);
            })
        },
        cx,
    );
    assert_eq!(text(&app, cx), "x");
    assert_eq!(cursor(&app, cx), 1, "the caret stays after the x");

    // The same for a host edit through `replace_range` (an accepted
    // completion), and one that keeps the line count but shortens lines.
    app.draw(cx);
    update_editor(&app, cx, |editor, _, cx| {
        let len = editor.text().len();
        editor.replace_range(0..len, &long, cx);
    });
    app.draw(cx);
    press_before_paint(
        &app,
        position,
        |_, _, cx| {
            editor.update(cx, |editor, cx| {
                let len = editor.text().len();
                editor.replace_range(0..len, &"y\n".repeat(60), cx);
            })
        },
        cx,
    );
    assert_eq!(cursor(&app, cx), 120, "the caret stays at the end");
    type_at_end(&app, "z", cx);
    assert_eq!(text(&app, cx), "y\n".repeat(60) + "z");
}

// ── Wiki-links ──────────────────────────────────────────────────────────

const LINKS: &str = "# Links\n\nPlain [[b]] and [[Räksmörgås och kaffe|fika]].\n\
                     Anchor [[volvo]] and [[Missing]].\n`[[b]]` code\n\n\
                     ```\n[[b]]\n```\n\n#tag here\n\nWeb [site](https://example.com/x).\n";

/// A cave with a link-rich note, a non-ASCII note, a note named like a tag
/// and a long note whose anchored heading is far below the fold.
fn link_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("links.md"), LINKS).unwrap();
    std::fs::write(dir.path().join("Räksmörgås och kaffe.md"), "# Fika\n").unwrap();
    std::fs::write(dir.path().join("tag.md"), "# Tag\n").unwrap();
    let filler = "Filler line.\n\n".repeat(150);
    std::fs::write(
        dir.path().join("long.md"),
        format!("# Long\n\n{filler}## Volvo {{#volvo}}\n\n{filler}"),
    )
    .unwrap();
    dir
}

fn open_links(cx: &mut TestAppContext) -> (tempfile::TempDir, App) {
    let dir = link_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "links", cx);
    app.draw(cx);
    (dir, app)
}

/// Click the painted text of byte `offset` in the open note.
fn click_offset(app: &App, offset: usize, cx: &mut TestAppContext) {
    let position = painted_position(app, offset, cx);
    let mut vcx = VisualTestContext::from_window(app.window, cx);
    vcx.simulate_mouse_move(position, None, Modifiers::none());
    vcx.simulate_click(position, Modifiers::none());
    cx.run_until_parked();
}

fn offset_in(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not found"))
}

#[gpui::test]
fn clicking_wiki_links_opens_the_target_note(cx: &mut TestAppContext) {
    let (dir, app) = open_links(cx);
    // Inside the label of a non-ASCII, labelled link.
    click_offset(&app, offset_in(LINKS, "fika]]"), cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("Räksmörgås och kaffe"));
    assert_eq!(text(&app, cx), "# Fika\n");
    assert_eq!(
        app.core_active_note(cx).as_deref(),
        Some("Räksmörgås och kaffe")
    );

    open(&app, "links", cx);
    app.draw(cx);
    click_offset(&app, offset_in(LINKS, "[[b]]") + 2, cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));

    // Nothing was written by navigating.
    assert_eq!(read(dir.path(), "links.md"), LINKS);
}

#[gpui::test]
fn links_in_code_and_tags_do_not_navigate(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    for needle in ["`[[b]]`", "\n[[b]]\n", "#tag"] {
        click_offset(&app, offset_in(LINKS, needle) + 3, cx);
        assert_eq!(app.active_note(cx).as_deref(), Some("links"), "{needle}");
        app.draw(cx);
    }
}

#[gpui::test]
fn broken_links_are_marked_and_create_their_note_when_clicked(cx: &mut TestAppContext) {
    let (dir, app) = open_links(cx);
    let view = view(&app, cx);
    let broken = cx.read_entity(&view, |view, cx| view.broken_links(cx));
    let missing = offset_in(LINKS, "[[Missing]]");
    assert_eq!(broken, vec![missing..missing + "[[Missing]]".len()]);

    click_offset(&app, missing + 3, cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("Missing"));
    assert!(dir.path().join("Missing.md").exists());

    // Back in the linking note, the link resolves now.
    open(&app, "links", cx);
    let broken = cx.read_entity(&view, |view, cx| view.broken_links(cx));
    assert!(broken.is_empty(), "{broken:?}");
}

#[gpui::test]
fn an_anchor_link_opens_the_note_and_scrolls_to_the_heading(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    click_offset(&app, offset_in(LINKS, "[[volvo]]") + 3, cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("long"));
    let body = text(&app, cx);
    let heading = Markdown::body_only(&body)
        .link_spans()
        .anchor_offset("volvo")
        .unwrap();
    assert_eq!(cursor(&app, cx), heading, "the caret is on the heading");

    // Frames are not scheduled in tests: the first paint lays the note
    // out, the second render scrolls.
    app.draw(cx);
    app.draw(cx);
    let view = view(&app, cx);
    let editor = editor(&app, cx);
    let (offset, viewport) = cx.read_entity(&view, |view, _| {
        (view.scroll.offset(), view.scroll.bounds())
    });
    assert!(offset.y < px(0.), "scrolled down");
    let top = cx
        .read_entity(&editor, |editor, _| editor.offset_screen_top(heading))
        .unwrap();
    assert!(
        top >= viewport.top() && top < viewport.top() + px(100.),
        "heading at {top:?}, viewport {viewport:?}"
    );
}

const HASH_LINKS: &str = "Note [[C# notes]] and heading [[Heading]].\n";
const HASH_NOTE: &str = "# C#\n\nIntro\n\n## Heading {#Heading}\n";

/// A note linking to `C# notes`, whose name holds `#`, and to its anchor.
fn open_hash_links(cx: &mut TestAppContext) -> (tempfile::TempDir, App) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("hash.md"), HASH_LINKS).unwrap();
    std::fs::write(dir.path().join("C# notes.md"), HASH_NOTE).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "hash", cx);
    app.draw(cx);
    (dir, app)
}

#[gpui::test]
fn a_link_to_a_note_named_with_a_hash_opens_that_note(cx: &mut TestAppContext) {
    let (_dir, app) = open_hash_links(cx);
    click_offset(&app, offset_in(HASH_LINKS, "[[C# notes]]") + 3, cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("C# notes"));
    assert_eq!(text(&app, cx), HASH_NOTE);
}

#[gpui::test]
fn a_link_to_an_anchor_in_a_note_named_with_a_hash_opens_it_at_the_heading(
    cx: &mut TestAppContext,
) {
    let (_dir, app) = open_hash_links(cx);
    click_offset(&app, offset_in(HASH_LINKS, "[[Heading]]") + 3, cx);
    assert_eq!(app.active_note(cx).as_deref(), Some("C# notes"));
    assert_eq!(
        cursor(&app, cx),
        offset_in(HASH_NOTE, "## Heading"),
        "the caret is on the heading"
    );
}

#[gpui::test]
fn a_note_opens_at_a_line(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note_at("long".into(), Some(Reveal::Line(200)), cx)
    });
    let line = wiki_links::line_offset(&text(&app, cx), 200);
    assert_eq!(cursor(&app, cx), line);
    app.draw(cx);
    app.draw(cx);
    let view = view(&app, cx);
    let offset = cx.read_entity(&view, |view, _| view.scroll.offset());
    assert!(offset.y < px(0.), "scrolled down");
}

#[test]
fn reveals_point_into_the_text() {
    let text = "# A {#a}\nline\n";
    assert_eq!(Reveal::Anchor("A".into()).offset_in(text), Some(0));
    assert_eq!(Reveal::Anchor("b".into()).offset_in(text), None);
    assert_eq!(Reveal::Line(1).offset_in(text), Some(9));
    // A setext heading is an anchor too, found at its text line; a heading
    // in code is not.
    let text = "Intro\n\nSaab {#saab}\n----\n\n```\n# B {#b}\n```\n";
    assert_eq!(Reveal::Anchor("SAAB".into()).offset_in(text), Some(7));
    assert_eq!(Reveal::Anchor("b".into()).offset_in(text), None);
}

#[gpui::test]
fn a_note_opens_at_a_setext_anchor(cx: &mut TestAppContext) {
    let dir = link_cave();
    let filler = "Filler line.\n\n".repeat(150);
    let body = format!("# Setext\n\n{filler}Saab {{#saab}}\n----\n\n{filler}");
    std::fs::write(dir.path().join("setext.md"), &body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note_at("setext".into(), Some(Reveal::Anchor("saab".into())), cx)
    });
    assert_eq!(cursor(&app, cx), offset_in(&body, "Saab {#saab}"));
    app.draw(cx);
    app.draw(cx);
    let view = view(&app, cx);
    let offset = cx.read_entity(&view, |view, _| view.scroll.offset());
    assert!(offset.y < px(0.), "scrolled down");
}

#[gpui::test]
fn external_links_open_through_the_platform(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    click_offset(&app, offset_in(LINKS, "site]") + 1, cx);
    assert_eq!(cx.opened_url().as_deref(), Some("https://example.com/x"));
    assert_eq!(app.active_note(cx).as_deref(), Some("links"));
}

// ── Completion ──────────────────────────────────────────────────────────

fn completion_labels(app: &App, cx: &mut TestAppContext) -> Option<Vec<String>> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| {
        view.completion()
            .map(|c| c.labels().into_iter().map(str::to_string).collect())
    })
}

#[gpui::test]
fn typing_double_brackets_offers_notes_and_anchors(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    focus_at_end(&app, cx);
    type_text(&app, "[[", cx);
    let labels = completion_labels(&app, cx).expect("popup open");
    for expected in [
        "a",
        "b",
        "links",
        "long",
        "Räksmörgås och kaffe",
        "volvo",
        "Missing",
    ] {
        assert!(
            labels.iter().any(|l| l == expected),
            "{expected} in {labels:?}"
        );
    }
    // The popup is anchored at the painted `[[`.
    let view = view(&app, cx);
    cx.update_window(app.window, |_, _, cx| {
        view.update(cx, |view, cx| assert!(view.render_completion(cx).is_some()))
    })
    .unwrap();

    type_text(&app, "räk", cx);
    assert_eq!(
        completion_labels(&app, cx).unwrap(),
        ["Räksmörgås och kaffe", "räk"]
    );
    keys(&app, "enter", cx);
    assert!(completion_labels(&app, cx).is_none(), "closed after accept");
    let text = text(&app, cx);
    assert!(text.ends_with("[[Räksmörgås och kaffe]]"), "{text:?}");
    // The caret sits after the closing brackets: typing continues there.
    type_text(&app, "!", cx);
    assert!(self::text(&app, cx).ends_with("kaffe]]!"));
}

#[gpui::test]
fn arrows_select_tab_accepts_and_escape_dismisses(cx: &mut TestAppContext) {
    let (dir, app) = open_links(cx);
    focus_at_end(&app, cx);
    let before = text(&app, cx);
    type_text(&app, "[[lo", cx);
    assert_eq!(
        completion_labels(&app, cx).unwrap(),
        ["long", "volvo", "lo"]
    );
    keys(&app, "down", cx);
    let view = view(&app, cx);
    let selected = cx.read_entity(&view, |view, _| view.completion().unwrap().selected());
    assert_eq!(selected, 1);
    // The arrow moved the selection, not the caret.
    assert_eq!(text(&app, cx), format!("{before}[[lo"));
    keys(&app, "up up", cx);
    keys(&app, "down tab", cx);
    assert_eq!(text(&app, cx), format!("{before}[[long]]"));

    type_text(&app, " [[b", cx);
    assert!(completion_labels(&app, cx).is_some());
    keys(&app, "escape", cx);
    assert!(completion_labels(&app, cx).is_none());
    // Dismissed stays dismissed while typing in the same link; Enter edits
    // again.
    type_text(&app, "x", cx);
    assert!(completion_labels(&app, cx).is_none());
    keys(&app, "enter", cx);
    assert_eq!(text(&app, cx), format!("{before}[[long]] [[bx\n"));

    // The accepted completion is saved like typed text.
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    let saved = read(dir.path(), "links.md");
    assert!(saved.ends_with("[[long]] [[bx\n"), "{saved:?}");
}

#[gpui::test]
fn no_completion_inside_code(cx: &mut TestAppContext) {
    let (_dir, app) = open_links(cx);
    focus_at_end(&app, cx);
    // An unclosed backtick is not code yet, so this completes...
    type_text(&app, "`[[", cx);
    assert!(completion_labels(&app, cx).is_some());
    // ...until the span is closed around the link.
    type_text(&app, "x`", cx);
    assert!(completion_labels(&app, cx).is_none());
    keys(&app, "left", cx);
    assert!(completion_labels(&app, cx).is_none());
    // Indented code after a blank line.
    keys(&app, "end enter enter", cx);
    type_text(&app, "    [[", cx);
    let text = text(&app, cx);
    assert!(text.ends_with("\n\n    [["), "{text:?}");
    assert!(
        completion_labels(&app, cx).is_none(),
        "inside indented code"
    );
}

#[gpui::test]
fn the_link_and_task_keys_edit_like_the_web_editor(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    keys(&app, super::TOGGLE_TASK_KEY, cx);
    assert_eq!(text(&app, cx), "# B\n- [ ] ");
    keys(&app, super::INSERT_LINK_KEY, cx);
    assert_eq!(text(&app, cx), "# B\n- [ ] [[]]");
    assert!(
        completion_labels(&app, cx).is_some(),
        "link completion opens"
    );
    keys(&app, super::TOGGLE_TASK_KEY, cx);
    assert_eq!(text(&app, cx), "# B\n- [x] [[]]");
    flush(&app, cx);
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\n- [x] [[]]");
}

#[gpui::test]
fn the_today_link_key_inserts_a_link_to_todays_daily_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    type_text(&app, "on old", cx);
    let typed = "# B\non old";
    assert_eq!(text(&app, cx), typed);

    // Over a selection: the link replaces it, the caret lands after it.
    let today = granit_core::calendar::today_slug();
    let old = offset_in(typed, "old");
    update_view(&app, cx, |view, window, cx| {
        view.select_range(old..typed.len(), window, cx)
    });
    keys(&app, super::TODAY_LINK_KEY, cx);
    let linked = format!("# B\non [[{today}]]");
    assert_eq!(text(&app, cx), linked);
    assert_eq!(cursor(&app, cx), linked.len());
    assert!(
        completion_labels(&app, cx).is_none(),
        "link completion stays closed"
    );

    // One undo step brings the selected text back.
    keys(&app, "ctrl-z", cx);
    assert_eq!(text(&app, cx), typed);

    // At a bare caret it is inserted there.
    focus_at(&app, old, cx);
    keys(&app, super::TODAY_LINK_KEY, cx);
    assert_eq!(text(&app, cx), format!("# B\non [[{today}]]old"));
    assert_eq!(cursor(&app, cx), old + today.len() + 4);

    // Only text: the daily note is not created.
    flush(&app, cx);
    assert_eq!(
        read(dir.path(), "sub/b.md"),
        format!("# B\non [[{today}]]old")
    );
    for folder in ["", "Daily/", "sub/"] {
        let note = dir.path().join(format!("{folder}{today}.md"));
        assert!(!note.exists(), "{note:?} was created");
    }
}

// ── Find ────────────────────────────────────────────────────────────────

#[gpui::test]
fn find_highlights_and_steps_through_matches(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("find.md"),
        "Volvo one\n\nvolvo two\n\nVOLVO three\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "find", cx);
    focus_at(&app, 0, cx);
    keys(&app, super::FIND_KEY, cx);
    let view = view(&app, cx);
    assert!(cx.read_entity(&view, |view, _| view.find_state().is_some()));
    let focused = cx
        .update_window(app.window, |_, window, cx| {
            view.read(cx).find_input_focus(window, cx)
        })
        .unwrap();
    assert!(focused, "the find field has focus");

    update_view(&app, cx, |view, window, cx| {
        view.set_find_query("volvo", window, cx)
    });
    let state = cx.read_entity(&view, |view, _| view.find_state()).unwrap();
    assert_eq!(state.0, [0..5, 11..16, 22..27]);
    assert_eq!(state.1, Some(0));
    app.draw(cx);

    keys(&app, "enter", cx);
    assert_eq!(
        cx.read_entity(&view, |v, _| v.find_state()).unwrap().1,
        Some(1)
    );
    keys(&app, "shift-enter", cx);
    keys(&app, "shift-enter", cx);
    assert_eq!(
        cx.read_entity(&view, |v, _| v.find_state()).unwrap().1,
        Some(2)
    );

    // An edit updates the matches.
    type_at_end(&app, "volvo", cx);
    assert_eq!(
        cx.read_entity(&view, |v, _| v.find_state())
            .unwrap()
            .0
            .len(),
        4
    );

    keys(&app, "escape", cx);
    assert!(cx.read_entity(&view, |view, _| view.find_state().is_none()));
    let editor = editor(&app, cx);
    let focused = cx
        .update_window(app.window, |_, window, cx| {
            editor.read(cx).focus_handle(cx).is_focused(window)
        })
        .unwrap();
    assert!(focused, "the editor has focus again");
}

const FIND_NOTE: &str = "Volvo one\n\nvolvo two\n\nVOLVO three\n";

fn find_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("find.md"), FIND_NOTE).unwrap();
    dir
}

fn find_active(app: &App, cx: &mut TestAppContext) -> Option<usize> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.find_state())
        .expect("the find bar is open")
        .1
}

fn click_selector(app: &App, selector: &'static str, cx: &mut TestAppContext) {
    let mut vcx = VisualTestContext::from_window(app.window, cx);
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    vcx.simulate_click(bounds.center(), Modifiers::none());
    vcx.run_until_parked();
    let _ = vcx.update(|window, cx| window.draw(cx));
}

#[gpui::test]
fn the_find_button_and_the_next_and_previous_keys_step_through_matches(cx: &mut TestAppContext) {
    let dir = find_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "find", cx);
    app.draw(cx);
    let view = view(&app, cx);
    assert!(cx.read_entity(&view, |view, _| view.find_state().is_none()));
    click_selector(&app, "note-find", cx);
    assert!(cx.read_entity(&view, |view, _| view.find_state().is_some()));

    update_view(&app, cx, |view, window, cx| {
        view.set_find_query("volvo", window, cx)
    });
    assert_eq!(find_active(&app, cx), Some(0));
    keys(&app, super::FIND_NEXT_KEY, cx);
    assert_eq!(find_active(&app, cx), Some(1));
    keys(&app, super::FIND_PREVIOUS_KEY, cx);
    keys(&app, super::FIND_PREVIOUS_KEY, cx);
    assert_eq!(find_active(&app, cx), Some(2), "wraps to the last match");
    keys(&app, "escape", cx);
    assert!(cx.read_entity(&view, |view, _| view.find_state().is_none()));

    // From the editor, find-next reopens the bar on the last query at the
    // first match after the caret, and find-previous at the one before.
    focus_at(&app, offset_in(FIND_NOTE, "volvo two") + 1, cx);
    keys(&app, super::FIND_NEXT_KEY, cx);
    let state = cx.read_entity(&view, |view, _| view.find_state()).unwrap();
    assert_eq!(state, (vec![0..5, 11..16, 22..27], Some(2)));
    keys(&app, "escape", cx);
    focus_at(&app, offset_in(FIND_NOTE, "volvo two") + 1, cx);
    keys(&app, super::FIND_PREVIOUS_KEY, cx);
    assert_eq!(find_active(&app, cx), Some(1));
    keys(&app, "escape", cx);

    // A selected word seeds the query.
    update_editor(&app, cx, |editor, window, cx| {
        editor.focus(window, cx);
        editor.replace_and_mark_text_in_range(Some(6..9), "one", Some(0..3), window, cx);
        editor.unmark_text(window, cx);
    });
    keys(&app, super::FIND_KEY, cx);
    let state = cx.read_entity(&view, |view, _| view.find_state()).unwrap();
    assert_eq!(state.0.len(), 1);
    assert_eq!(state.0[0], 6..9);
}

#[gpui::test]
fn find_and_replace_replaces_one_match_or_all_of_them(cx: &mut TestAppContext) {
    let dir = find_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "find", cx);
    focus_at(&app, 0, cx);
    keys(&app, super::FIND_KEY, cx);
    update_view(&app, cx, |view, window, cx| {
        view.set_find_query("volvo", window, cx);
        view.set_replace_text("Saab", window, cx);
    });
    app.draw(cx);

    // Enter in the replace field replaces the current match.
    keys(&app, "enter", cx);
    assert_eq!(text(&app, cx), "Saab one\n\nvolvo two\n\nVOLVO three\n");
    let view = view(&app, cx);
    let state = cx.read_entity(&view, |view, _| view.find_state()).unwrap();
    assert_eq!(state, (vec![10..15, 21..26], Some(0)));

    // A replacement that still matches is stepped over.
    update_view(&app, cx, |view, window, cx| {
        view.set_replace_text("volvos", window, cx);
        view.replace_current(window, cx);
    });
    assert_eq!(text(&app, cx), "Saab one\n\nvolvos two\n\nVOLVO three\n");
    assert_eq!(find_active(&app, cx), Some(1));

    update_view(&app, cx, |view, window, cx| {
        view.set_replace_text("Saab", window, cx);
        view.replace_all(window, cx);
    });
    assert_eq!(text(&app, cx), "Saab one\n\nSaabs two\n\nSaab three\n");
    let state = cx.read_entity(&view, |view, _| view.find_state()).unwrap();
    assert_eq!(state, (vec![], None));
    assert_eq!(
        cx.read_entity(&view, |view, _| view.save_status()),
        Some(SaveStatus::Edited)
    );

    // Replace all is one undo step.
    keys(&app, "escape", cx);
    keys(&app, "ctrl-z", cx);
    assert_eq!(text(&app, cx), "Saab one\n\nvolvos two\n\nVOLVO three\n");
    flush(&app, cx);
    assert_eq!(
        read(dir.path(), "find.md"),
        "Saab one\n\nvolvos two\n\nVOLVO three\n"
    );
}

#[gpui::test]
fn replace_all_is_one_edit_over_the_matches(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("dashes.md"), "a-b-a").unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "dashes", cx);
    focus_at(&app, 0, cx);
    keys(&app, super::FIND_KEY, cx);
    let replace_all = |query: &str, cx: &mut TestAppContext| {
        update_view(&app, cx, |view, window, cx| {
            view.set_find_query(query, window, cx);
            view.set_replace_text("xy", window, cx);
            let text = view.text(cx)?.to_string();
            view.find.as_ref()?.replace_all_edit(&text, cx)
        })
    };
    let edit = replace_all("a", cx).expect("two matches");
    assert_eq!(edit.range, 0..5);
    assert_eq!(edit.text, "xy-b-xy");
    assert_eq!(edit.caret, 7);
    assert!(replace_all("zzz", cx).is_none(), "no match, no edit");
}

// ── Select next, alerts, copy ───────────────────────────────────────────

fn selection(app: &App, cx: &mut TestAppContext) -> std::ops::Range<usize> {
    update_editor(app, cx, |editor, window, cx| {
        editor.selected_text_range(false, window, cx).unwrap().range
    })
}

#[gpui::test]
fn select_next_selects_the_word_then_its_next_occurrence(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("pets.md"), "cat dog cat\ncat").unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "pets", cx);
    focus_at(&app, 1, cx);
    keys(&app, super::SELECT_NEXT_KEY, cx);
    assert_eq!(selection(&app, cx), 0..3);
    // The key no longer duplicates, and selecting is not an edit.
    assert_eq!(text(&app, cx), "cat dog cat\ncat");
    let view = view(&app, cx);
    assert_eq!(
        cx.read_entity(&view, |view, _| view.save_status()),
        Some(SaveStatus::Clean)
    );
    keys(&app, super::SELECT_NEXT_KEY, cx);
    assert_eq!(selection(&app, cx), 8..11);
    keys(&app, super::SELECT_NEXT_KEY, cx);
    assert_eq!(selection(&app, cx), 12..15);
    keys(&app, super::SELECT_NEXT_KEY, cx);
    assert_eq!(selection(&app, cx), 0..3, "wraps to the top");
    // Typing replaces the selection like any other.
    type_text(&app, "bird", cx);
    assert_eq!(text(&app, cx), "bird dog cat\ncat");
}

#[test]
fn select_next_finds_words_and_occurrences() {
    use super::commands::select_next;
    let text = "foo_bar, foo_bar baz";
    assert_eq!(select_next(text, 2..2), Some(0..7));
    assert_eq!(select_next(text, 7..7), Some(0..7), "touching its end");
    assert_eq!(select_next(text, 0..7), Some(9..16));
    assert_eq!(select_next(text, 9..16), Some(0..7));
    assert_eq!(select_next(text, 17..20), None, "the only one");
    assert_eq!(select_next("a  b", 2..2), None, "no word at the caret");
    assert_eq!(select_next("är år", 3..3), Some(0..3));
}

#[gpui::test]
fn typing_an_alert_marker_offers_the_alert_types(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    keys(&app, "enter", cx);
    type_text(&app, "> [!", cx);
    assert_eq!(
        completion_labels(&app, cx).expect("popup open"),
        [
            "[!NOTE]",
            "[!TIP]",
            "[!IMPORTANT]",
            "[!WARNING]",
            "[!CAUTION]"
        ]
    );
    let view = view(&app, cx);
    cx.update_window(app.window, |_, _, cx| {
        view.update(cx, |view, cx| assert!(view.render_completion(cx).is_some()))
    })
    .unwrap();
    type_text(&app, "wa", cx);
    assert_eq!(completion_labels(&app, cx).unwrap(), ["[!WARNING]"]);
    keys(&app, "enter", cx);
    assert!(completion_labels(&app, cx).is_none(), "closed after accept");
    type_text(&app, "Careful", cx);
    // (Enter after a heading leaves a blank line.)
    assert_eq!(text(&app, cx), "# B\n\n> [!WARNING]\n> Careful");
}

/// The fixture cave with tags in frontmatter and text: `work` on two
/// notes, `workshop`, `plan` and `home` on one each, and frontmatter tags
/// no inline `#tag` can spell (`möte`, `work log`).
fn completion_tag_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("tagged.md"),
        "---\ntags: [Work]\n---\n#workshop and #plan\n",
    )
    .unwrap();
    std::fs::write(dir.path().join("other.md"), "#work at #home\n").unwrap();
    // Tags that cannot be written as an inline `#tag`, never offered.
    std::fs::write(
        dir.path().join("möten.md"),
        "---\ntags: [möte, work log, mötesplats]\n---\nAgenda\n",
    )
    .unwrap();
    dir
}

#[gpui::test]
fn typing_a_hash_offers_the_caves_tags(cx: &mut TestAppContext) {
    let dir = completion_tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    keys(&app, "enter", cx);
    type_text(&app, "#", cx);
    // A bare `#` (an empty heading to the parser) lists the most used.
    assert_eq!(
        completion_labels(&app, cx).expect("popup open"),
        ["work", "home", "plan", "workshop"]
    );
    let view = view(&app, cx);
    cx.update_window(app.window, |_, _, cx| {
        view.update(cx, |view, cx| assert!(view.render_completion(cx).is_some()))
    })
    .unwrap();
    type_text(&app, "m", cx);
    assert!(completion_labels(&app, cx).is_none(), "no möte to offer");
    keys(&app, "backspace", cx);
    type_text(&app, "wo", cx);
    assert_eq!(completion_labels(&app, cx).unwrap(), ["work", "workshop"]);
    keys(&app, "down up enter", cx);
    assert!(completion_labels(&app, cx).is_none(), "closed after accept");
    type_text(&app, " done", cx);
    assert_eq!(text(&app, cx), "# B\n\n#work done");

    // Escape dismisses it for that `#`; a space closes it.
    type_text(&app, " #p", cx);
    assert_eq!(completion_labels(&app, cx).unwrap(), ["plan"]);
    keys(&app, "escape", cx);
    type_text(&app, "l", cx);
    assert!(completion_labels(&app, cx).is_none(), "dismissed");
    type_text(&app, " #h", cx);
    assert!(completion_labels(&app, cx).is_some());
    type_text(&app, " ", cx);
    assert!(completion_labels(&app, cx).is_none(), "a space closes it");
}

#[gpui::test]
fn tags_are_counted_again_in_the_background_after_a_cave_change(cx: &mut TestAppContext) {
    let dir = completion_tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    keys(&app, "enter", cx);
    type_text(&app, "#", cx);
    assert!(completion_labels(&app, cx).is_some());
    keys(&app, "escape", cx);
    type_text(&app, " ", cx);

    // Another note gains a tag; the next `#` lists it once the counts,
    // made on the background executor, arrive.
    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.save_note("other", "#work at #home #fresh\n"))
            .unwrap();
        CaveEvents::emit(CaveEvent::NotesChanged, cx);
    });
    cx.run_until_parked();
    type_text(&app, "#fr", cx);
    assert_eq!(completion_labels(&app, cx).unwrap(), ["fresh"]);
}

#[gpui::test]
fn no_tag_completion_in_code_after_a_word_or_for_a_heading(cx: &mut TestAppContext) {
    let dir = completion_tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    focus_at_end(&app, cx);
    keys(&app, "enter", cx);
    type_text(&app, "word#wo", cx);
    assert!(completion_labels(&app, cx).is_none(), "glued to a word");
    // Inside a closed code span.
    type_text(&app, " `#w`", cx);
    let inside = text(&app, cx).len() - 1;
    focus_at(&app, inside, cx);
    type_text(&app, "o", cx);
    assert!(text(&app, cx).ends_with(" `#wo`"), "{:?}", text(&app, cx));
    assert!(completion_labels(&app, cx).is_none(), "in a code span");
    // A heading's `# ` closes the popup the `#` opened.
    focus_at_end(&app, cx);
    keys(&app, "enter", cx);
    type_text(&app, "#", cx);
    assert!(completion_labels(&app, cx).is_some());
    type_text(&app, " ", cx);
    assert!(completion_labels(&app, cx).is_none(), "a heading");
    type_text(&app, "Title", cx);
    assert!(completion_labels(&app, cx).is_none());
}

#[gpui::test]
fn tags_are_offered_in_templates_too(cx: &mut TestAppContext) {
    let dir = completion_tag_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(dir.path().join(".granit/templates/day.md"), "Day\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_template("day".into(), cx)
    });
    app.draw(cx);
    focus_at_end(&app, cx);
    type_text(&app, "#pl", cx);
    assert_eq!(completion_labels(&app, cx).unwrap(), ["plan"]);
    keys(&app, "tab", cx);
    assert_eq!(text(&app, cx), "Day\n#plan");
}

#[gpui::test]
fn copy_note_puts_rendered_html_and_the_body_on_the_clipboard(cx: &mut TestAppContext) {
    let copied = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
    let record = copied.clone();
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    cx.update(|cx| {
        crate::clipboard::set_writer(
            move |html, plain| {
                record
                    .borrow_mut()
                    .push((html.to_string(), plain.to_string()));
                Ok(())
            },
            cx,
        )
    });
    open(&app, "a", cx);
    // Pending edits are copied too.
    type_at_end(&app, "**Bold** move.\n", cx);
    app.draw(cx);
    click_selector(&app, "note-copy", cx);

    let copied = copied.borrow().clone();
    assert_eq!(copied.len(), 1);
    let (html, plain) = &copied[0];
    assert_eq!(plain, &format!("{NOTE_A_BODY}**Bold** move.\n"));
    assert!(html.contains("<h1"), "{html}");
    assert!(html.contains("<strong>Bold</strong>"), "{html}");
    // Wiki-links flatten to their text outside the app.
    assert!(
        !html.contains("[[b]]") && html.contains("Alpha links b"),
        "{html}"
    );

    let view = view(&app, cx);
    assert!(cx.read_entity(&view, |view, _| view.just_copied()));
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(2));
    cx.run_until_parked();
    assert!(!cx.read_entity(&view, |view, _| view.just_copied()));
}

#[gpui::test]
fn copy_note_falls_back_to_plain_text_without_a_rich_clipboard(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    update_view(&app, cx, |view, _, cx| view.copy_as_html(cx));
    let item = cx.read_from_clipboard().expect("something was copied");
    assert_eq!(item.text().as_deref(), Some(NOTE_A_BODY));
}

// ── Images ──────────────────────────────────────────────────────────────

#[gpui::test]
fn relative_images_load_from_the_note_directory(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::create_dir_all(dir.path().join("sub/img")).unwrap();
    std::fs::write(
        dir.path().join("sub/img/pic.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="160"><rect width="200" height="160" fill="red"/></svg>"#,
    )
    .unwrap();
    std::fs::write(
        dir.path().join("sub/pics.md"),
        "# Pics\n\n![pic](img/pic.svg)\n\nText\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "pics", cx);
    cx.run_until_parked();
    let view = view(&app, cx);
    let path = dir.path().join("sub/img/pic.svg");
    assert!(
        cx.read_entity(&view, |view, _| view.image_cache.get(&path).is_some()),
        "the image was decoded"
    );

    app.draw(cx);
    let editor = editor(&app, cx);
    let rows = cx.read_entity(&editor, |editor, _| editor.row_layout());
    let (image_row, text_row) = (rows[2].1, rows[4].1);
    assert!(
        image_row > text_row * 2.,
        "the image line is drawn as the image: {rows:?}"
    );
}

#[gpui::test]
fn images_written_in_code_are_not_loaded(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let svg = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><rect width="10" height="10" fill="red"/></svg>"#;
    for name in ["span.svg", "fenced.svg", "shown.svg"] {
        std::fs::write(dir.path().join(name), svg).unwrap();
    }
    std::fs::write(
        dir.path().join("code.md"),
        "`![span](span.svg)`\n\n```\n![fenced](fenced.svg)\n```\n\n![shown](<shown.svg> \"Title\")\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "code", cx);
    cx.run_until_parked();
    let view = view(&app, cx);
    let loaded = |name: &str| {
        let path = dir.path().join(name);
        cx.read_entity(&view, |view, _| view.image_cache.get(&path).is_some())
    };
    assert!(loaded("shown.svg"), "an image outside code is decoded");
    assert!(!loaded("span.svg"), "not in a code span");
    assert!(!loaded("fenced.svg"), "not in a code block");
}

#[gpui::test]
fn images_follow_a_moved_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let svg = |side: u32| {
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{side}" height="{side}"><rect width="{side}" height="{side}" fill="red"/></svg>"#
        )
    };
    for folder in ["sub/img", "img"] {
        std::fs::create_dir_all(dir.path().join(folder)).unwrap();
    }
    std::fs::write(dir.path().join("sub/img/pic.svg"), svg(100)).unwrap();
    std::fs::write(dir.path().join("img/pic.svg"), svg(200)).unwrap();
    std::fs::write(dir.path().join("sub/pics.md"), "![pic](img/pic.svg)\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "pics", cx);
    let view = view(&app, cx);
    let root_image = dir.path().join("img/pic.svg");
    assert!(cx.read_entity(&view, |view, _| view.image_cache.get(&root_image).is_none()));

    cx.update(|cx| cave_ops::move_note("pics", None, cx))
        .unwrap();
    cx.run_until_parked();

    assert!(
        cx.read_entity(&view, |view, _| view.image_cache.get(&root_image).is_some()),
        "the image is resolved from the note's new folder"
    );
    app.draw(cx);
}

// ── Diagrams ────────────────────────────────────────────────────────────

const FLOWCHART: &str = "flowchart TD\n    A[Open a cave] --> B[Write a note]\n";

#[gpui::test]
fn a_mermaid_block_is_drawn_as_its_diagram(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("diagram.md"),
        format!("# Diagram\n\n```mermaid\n{FLOWCHART}```\n\nText\n"),
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "diagram", cx);
    cx.run_until_parked();
    let view = view(&app, cx);
    assert_eq!(cx.read_entity(&view, |view, _| view.diagrams.ready()), 1);
    // Keyed by the block's lines, as the editor passes them (no final
    // newline).
    let source = FLOWCHART.trim_end();
    assert!(cx.read_entity(&view, |view, _| view.diagrams.get(source).is_some()));

    app.draw(cx);
    let editor = editor(&app, cx);
    let rows = cx.read_entity(&editor, |editor, _| editor.row_layout());
    let (diagram_row, text_row) = (rows[2].1, rows[7].1);
    assert!(
        diagram_row > text_row * 4.,
        "the block is drawn as the diagram: {rows:?}"
    );
}

#[gpui::test]
fn an_invalid_mermaid_block_stays_its_source(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("broken.md"),
        "```mermaid\nflowchart TD\n    A[unclosed --> B{{\n```\n\nText\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "broken", cx);
    cx.run_until_parked();
    let view = view(&app, cx);
    assert_eq!(cx.read_entity(&view, |view, _| view.diagrams.ready()), 0);
    assert_eq!(cx.read_entity(&view, |view, _| view.diagrams.failed()), 1);
    app.draw(cx);
    // Still typeable: the source is the editor's text.
    focus_at_end(&app, cx);
    type_text(&app, "!", cx);
    assert!(text(&app, cx).ends_with("Text\n!"));
}

#[gpui::test]
fn an_edited_diagram_renders_once_typing_pauses(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("typing.md"), "Text\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "typing", cx);
    type_at_end(&app, &format!("```mermaid\n{FLOWCHART}```\n"), cx);
    let view = view(&app, cx);
    assert_eq!(
        cx.read_entity(&view, |view, _| view.diagrams.ready()),
        0,
        "not while typing"
    );
    cx.executor().advance_clock(super::DIAGRAM_DELAY);
    cx.run_until_parked();
    assert_eq!(cx.read_entity(&view, |view, _| view.diagrams.ready()), 1);
}

#[gpui::test]
fn diagrams_render_again_in_a_new_theme(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("diagram.md"),
        format!("```mermaid\n{FLOWCHART}```\n"),
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "diagram", cx);
    let view = view(&app, cx);
    let before = cx.read_entity(&view, |view, _| view.diagrams.theme());
    let dark = before.dark;
    cx.update_window(app.window, |_, window, cx| {
        let mode = if dark {
            gpui_kit::component::ThemeMode::Light
        } else {
            gpui_kit::component::ThemeMode::Dark
        };
        gpui_kit::component::Theme::change(mode, Some(window), cx);
    })
    .unwrap();
    cx.run_until_parked();
    let after = cx.read_entity(&view, |view, _| view.diagrams.theme());
    assert_ne!(after.dark, dark);
    assert_ne!(after.text, before.text);
    assert_eq!(
        cx.read_entity(&view, |view, _| view.diagrams.ready()),
        1,
        "rendered again"
    );
}

/// A diagram's labels are SVG text that GPUI's `SvgRenderer` (resvg with
/// the system fonts) draws: with the labels in pure red, the bitmap has red
/// pixels, and none without labels.
#[gpui::test]
fn diagram_labels_rasterize_through_gpui(cx: &mut TestAppContext) {
    let svg = cx.update(|cx| cx.svg_renderer());
    let theme = granit_core::markdown::MermaidTheme {
        dark: false,
        background: "#ffffff".into(),
        surface: "#ffffff".into(),
        surface_alt: "#eeeeee".into(),
        line: "#000000".into(),
        text: "#ff0000".into(),
        accent: "#0000ff".into(),
        font_family: "sans-serif".into(),
    };
    let red_pixels = |source: &str| {
        let diagram = super::diagrams::render_diagram(source, &theme, &svg).expect("rendered");
        let bytes = diagram.image.as_bytes(0).expect("a frame").to_vec();
        // BGRA, premultiplied.
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 200 && p[1] < 60 && p[0] < 60 && p[3] > 200)
            .count()
    };
    let labelled = red_pixels("flowchart LR\n    A[Open a cave] --> B[Write]\n");
    let blank = red_pixels("flowchart LR\n    A[\" \"] --> B[\" \"]\n");
    assert!(
        labelled > 100,
        "the labels are drawn: {labelled} red pixels"
    );
    assert_eq!(blank, 0, "nothing else is in the text colour");
}

/// A diagram taller than GPUI's bitmap cap (8192 px, 4096 logical px at
/// 2×) keeps its own size: its bitmap is scaled down, not its layout.
#[gpui::test]
fn a_tall_diagram_keeps_its_size(cx: &mut TestAppContext) {
    let svg = cx.update(|cx| cx.svg_renderer());
    let theme = super::style::mermaid_theme(&gpui_kit::component::Theme::default());
    let mut source = String::from("sequenceDiagram\n");
    for n in 0..200 {
        source.push_str(&format!("    A->>B: message {n}\n"));
    }
    let diagram = super::diagrams::render_diagram(&source, &theme, &svg).expect("rendered");
    let document = theme.render(&source).unwrap();
    let (width, height) = granit_core::markdown::mermaid_svg_size(&document).unwrap();
    assert!(height > 4096., "taller than the cap: {height}");
    assert!(
        (diagram.width - width).abs() < 1.,
        "{} vs {width}",
        diagram.width
    );
    assert!(
        (diagram.height - height).abs() / height < 0.01,
        "{} vs {height}",
        diagram.height
    );
    let bitmap = diagram.image.size(0);
    assert!(i32::from(bitmap.height) <= 8192, "the bitmap is capped");
}

#[gpui::test]
fn an_invalid_diagram_is_a_render_error(cx: &mut TestAppContext) {
    let svg = cx.update(|cx| cx.svg_renderer());
    let theme = super::style::mermaid_theme(&gpui_kit::component::Theme::default());
    let result = super::diagrams::render_diagram("not a diagram at all", &theme, &svg);
    assert!(
        matches!(result, Err(super::diagrams::DiagramError::Render(_))),
        "{:?}",
        result.err()
    );
}

#[gpui::test]
fn an_image_that_cannot_be_shown_says_why(cx: &mut TestAppContext) {
    use super::images::{load_image, ImageError};

    let svg = cx.update(|cx| cx.svg_renderer());
    let cave = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(cave.path().join("doc.pdf"), "%PDF").unwrap();
    std::fs::write(cave.path().join("broken.png"), "not a png").unwrap();
    std::fs::write(outside.path().join("away.png"), "not a png").unwrap();

    let load = |name: &str| load_image(cave.path(), &cave.path().join(name), svg.clone());
    assert!(matches!(load("doc.pdf"), Err(ImageError::NotAnImage)));
    assert!(matches!(load("missing.png"), Err(ImageError::Io(_))));
    assert!(matches!(load("broken.png"), Err(ImageError::Decode(_))));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            outside.path().join("away.png"),
            cave.path().join("link.png"),
        )
        .unwrap();
        assert!(matches!(load("link.png"), Err(ImageError::OutsideCave)));
    }
}

// ── Round-trip ──────────────────────────────────────────────────────────

/// The edge-case fixtures of the core crate's round-trip tests, opened in
/// the editor: the editor reads every body back byte for byte, and writing
/// that text leaves each file byte-identical.
#[gpui::test]
fn the_round_trip_fixtures_survive_the_editor_byte_for_byte(cx: &mut TestAppContext) {
    let fixtures =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../granit-core/tests/fixtures/roundtrip");
    let dir = tempfile::tempdir().unwrap();
    let mut notes = Vec::new();
    for entry in std::fs::read_dir(&fixtures).unwrap() {
        let path = entry.unwrap().path();
        let bytes = std::fs::read(&path).unwrap();
        std::fs::write(dir.path().join(path.file_name().unwrap()), &bytes).unwrap();
        let slug = path.file_stem().unwrap().to_string_lossy().into_owned();
        notes.push((slug, path.file_name().unwrap().to_owned(), bytes));
    }
    notes.sort();
    assert!(notes.len() >= 10, "fixtures missing");

    let app = App::with_cave(dir.path(), cx);
    for (slug, file, original) in &notes {
        open(&app, slug, cx);
        app.draw(cx);
        let body = cx
            .update(|cx| cave_ops::read_note(slug, cx))
            .unwrap()
            .content;
        let shown = text(&app, cx);
        assert_eq!(shown, body, "{slug}: the editor changed the body on load");

        // An unedited save writes nothing; a save of the editor's text
        // writes the same bytes.
        assert!(matches!(flush(&app, cx), FlushOutcome::Unchanged), "{slug}");
        cx.update(|cx| cave_ops::save_note(slug, &shown, cx))
            .unwrap();
        let after = std::fs::read(dir.path().join(file)).unwrap();
        assert!(after == *original, "{slug}: the file changed on save");
    }
}

#[gpui::test]
fn display_math_sharing_a_line_with_words_stays_put_while_typing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let body = "Words before $$x^2$$ words after\n";
    std::fs::write(dir.path().join("math.md"), body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "math", cx);
    assert_eq!(text(&app, cx), body);
    focus_at(&app, body.len() - 1, cx);
    type_text(&app, " more.", cx);
    assert_eq!(text(&app, cx), "Words before $$x^2$$ words after more.\n");
}

#[gpui::test]
fn undo_never_applies_the_editors_load_normalization(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let body = "Words before $$x^2$$ words after\n";
    std::fs::write(dir.path().join("math.md"), body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "math", cx);
    focus_at(&app, body.len() - 1, cx);

    // Right after opening: nothing to undo.
    keys(&app, "ctrl-z", cx);
    assert_eq!(text(&app, cx), body);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "math.md"), body);
    let view = view(&app, cx);
    let status = cx.read_entity(&view, |view, _| view.save_status());
    assert_eq!(status, Some(SaveStatus::Clean));

    // A real edit undoes back to the loaded body, and no further.
    type_text(&app, "!", cx);
    keys(&app, "ctrl-z", cx);
    assert_eq!(text(&app, cx), body);
    keys(&app, "ctrl-z", cx);
    assert_eq!(text(&app, cx), body);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), "math.md"), body);
}

#[gpui::test]
fn enter_in_a_crlf_note_writes_crlf(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let body = "# CRLF\r\n\r\nfirst\r\nsecond\r\n";
    std::fs::write(dir.path().join("crlf.md"), body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "crlf", cx);
    assert_eq!(text(&app, cx), body);
    focus_at(&app, offset_in(body, "first") + "first".len(), cx);
    keys(&app, "enter", cx);
    type_text(&app, "x", cx);
    flush(&app, cx);
    assert_eq!(
        read(dir.path(), "crlf.md"),
        "# CRLF\r\n\r\nfirst\r\nx\r\nsecond\r\n"
    );
}

const TEMPLATE: &str = "---\nicon: Star\n# keep me\ntags: [day]\n---\n# {{ weekday }} {{ date }}\n\n{% if day == 1 %}New month!{% endif %}\n\n[[{{ yesterday }}]] · [[b]]\n";
const TEMPLATE_BODY: &str =
    "# {{ weekday }} {{ date }}\n\n{% if day == 1 %}New month!{% endif %}\n\n[[{{ yesterday }}]] · [[b]]\n";

fn template_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(dir.path().join(".granit/templates/day.md"), TEMPLATE).unwrap();
    // A note of the same name is another document.
    std::fs::write(dir.path().join("day.md"), "# The note\n").unwrap();
    dir
}

fn open_template(app: &App, slug: &str, cx: &mut TestAppContext) {
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_template(slug.to_string(), cx)
    });
}

#[gpui::test]
fn a_template_round_trips_through_the_editor(cx: &mut TestAppContext) {
    let dir = template_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    open_template(&app, "day", cx);
    app.draw(cx);

    assert_eq!(
        text(&app, cx),
        TEMPLATE_BODY,
        "Tera syntax loads as written"
    );
    assert_eq!(app.active_note(cx), None, "no note is active");
    let view = view(&app, cx);
    let broken = cx.read_entity(&view, |view, cx| view.broken_links(cx));
    assert!(
        broken.is_empty(),
        "placeholder links are not broken: {broken:?}"
    );

    // Unedited: switching away and back writes nothing.
    open(&app, "day", cx);
    assert_eq!(text(&app, cx), "# The note\n", "the note of that name");
    open_template(&app, "day", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), ".granit/templates/day.md"), TEMPLATE);
    assert!(matches!(flush(&app, cx), FlushOutcome::Unchanged));
    let shown = text(&app, cx);
    cx.update(|cx| cave_ops::save_template("day", &shown, cx))
        .unwrap();
    assert_eq!(read(dir.path(), ".granit/templates/day.md"), TEMPLATE);

    // Edited: autosaved to the template, frontmatter kept, the note of the
    // same name untouched.
    type_at_end(&app, "{{ slug }}", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    // (The core stamps `modified_at`, as for notes and in the Tauri app.)
    let raw = read(dir.path(), ".granit/templates/day.md");
    assert!(
        raw.starts_with("---\nicon: Star\n# keep me\ntags: [day]\nmodified_at: "),
        "{raw}"
    );
    assert!(
        raw.ends_with(&format!("---\n{TEMPLATE_BODY}{{{{ slug }}}}")),
        "{raw}"
    );
    assert_eq!(read(dir.path(), "day.md"), "# The note\n");

    // Pending edits are written before a note opens.
    type_at_end(&app, "!", cx);
    open(&app, "b", cx);
    assert!(read(dir.path(), ".granit/templates/day.md").ends_with("{{ slug }}!"));
    assert_eq!(read(dir.path(), "day.md"), "# The note\n");

    // A note made from it is rendered from the saved template.
    let body = cx
        .update(|cx| {
            Host::core(cx).with_cave(|cave| cave.render_note_template("day", "2026-12-01"))
        })
        .unwrap();
    assert_eq!(
        body,
        "# Tuesday 2026-12-01\n\nNew month!\n\n[[2026-11-30]] · [[b]]\n2026-12-01!"
    );
}

#[gpui::test]
fn a_broken_link_in_a_template_creates_no_note(cx: &mut TestAppContext) {
    let dir = template_cave();
    let app = App::with_cave(dir.path(), cx);
    open_template(&app, "day", cx);
    app.draw(cx);
    update_view(&app, cx, |view, _, cx| {
        view.navigate_to_link("{{ yesterday }}", cx)
    });
    assert!(!dir.path().join("{{ yesterday }}.md").exists());
    let shown = cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.open_template_slug(cx)
    });
    assert_eq!(shown.as_deref(), Some("day"));

    // A link to an existing note still opens it.
    update_view(&app, cx, |view, _, cx| view.navigate_to_link("b", cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
}

// ── Agent skills and tasks ──────────────────────────────────────────────

const SKILL: &str = "---\n# written by hand\nname: helper\ndescription: \"Old: help\"\nlicense: MIT\n---\n\nUse [[b]] and [[{{ active_note }}]].\n";
const SKILL_BODY: &str = "Use [[b]] and [[{{ active_note }}]].\n";
const TASK: &str =
    "---\ndescription: Sum up\n---\n\nSummarize {{ input }} for [[{{ active_note }}]].\n";

fn agent_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    let skill = dir.path().join(".granit/agent/skills/helper");
    std::fs::create_dir_all(&skill).unwrap();
    std::fs::write(skill.join("SKILL.md"), SKILL).unwrap();
    std::fs::create_dir_all(dir.path().join(".granit/agent/tasks")).unwrap();
    std::fs::write(dir.path().join(".granit/agent/tasks/summarize.md"), TASK).unwrap();
    dir
}

fn open_agent_doc(app: &App, kind: AgentDocKind, name: &str, cx: &mut TestAppContext) {
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_agent_doc(kind, name.to_string(), cx)
    });
}

fn description(app: &App, cx: &mut TestAppContext) -> Option<String> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, cx| view.description_text(cx))
}

#[gpui::test]
async fn a_skill_round_trips_through_the_editor(cx: &mut TestAppContext) {
    let dir = agent_cave();
    let path = ".granit/agent/skills/helper/SKILL.md";
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    open_agent_doc(&app, AgentDocKind::Skill, "helper", cx);
    app.draw(cx);

    assert_eq!(text(&app, cx), SKILL_BODY, "the body, without frontmatter");
    assert_eq!(app.active_note(cx), None, "no note is active");
    assert_eq!(description(&app, cx).as_deref(), Some("Old: help"));
    let view = view(&app, cx);
    // Skills are never rendered with Tera: an unresolved link is broken,
    // as in a note.
    let broken = cx.read_entity(&view, |view, cx| view.broken_links(cx));
    assert_eq!(broken.len(), 1, "{broken:?}");
    assert!(
        SKILL_BODY[broken[0].clone()].contains("{{ active_note }}"),
        "{broken:?}"
    );

    // Unedited: switching away and back writes nothing, nor resets the agent.
    let generation = cx.update(|cx| Host::core(cx).agent_generation());
    open(&app, "b", cx);
    open_agent_doc(&app, AgentDocKind::Skill, "helper", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(read(dir.path(), path), SKILL);
    assert!(matches!(flush(&app, cx), FlushOutcome::Unchanged));
    assert_eq!(
        cx.update(|cx| Host::core(cx).agent_generation()),
        generation
    );

    // Something in the chat, to see that a skill edit leaves it.
    let chat = cx.read_entity(&app.workspace, |workspace, _| workspace.chat().clone());
    let items = vec![
        Ok(AgentStreamItem::Text("Hello there.".into())),
        Ok(AgentStreamItem::Done(FinishedTurn::default())),
    ];
    let task = chat.update(cx, |chat, cx| {
        chat.run_stream(
            async move { Ok(AgentStream::from_items(items)) },
            "hi".into(),
            generation,
            cx,
        );
        chat.take_stream().unwrap()
    });
    // The stream is read on the tokio runtime, outside GPUI's test
    // executor.
    cx.executor().allow_parking();
    task.await;
    cx.run_until_parked();
    let transcript = cx.read_entity(&chat, |chat, _| chat.transcript().to_string());
    assert!(transcript.contains("Hello there."), "{transcript}");

    // Edited: autosaved under the frontmatter, kept byte for byte, and the
    // agent is reset (as the Tauri app's update_skill does), while the chat
    // keeps its transcript.
    type_at_end(&app, "Then stop.\n", cx);
    cx.executor().advance_clock(AUTOSAVE_DELAY * 2);
    cx.run_until_parked();
    assert_eq!(
        read(dir.path(), path),
        format!("{SKILL}Then stop.\n"),
        "only the body changed"
    );
    assert!(cx.update(|cx| Host::core(cx).agent_generation()) > generation);
    assert_eq!(
        cx.read_entity(&chat, |chat, _| chat.transcript().to_string()),
        transcript,
        "the chat stays"
    );

    // The description: Enter writes just that key.
    update_view(&app, cx, |view, window, cx| {
        view.type_description("  Help with notes: all of them ", window, cx);
        view.commit_description(cx)
    });
    assert_eq!(
        read(dir.path(), path),
        format!("{SKILL}Then stop.\n").replace("\"Old: help\"", "\"Help with notes: all of them\"")
    );
    let listed = cx.update(|cx| cave_ops::list_agent_docs(AgentDocKind::Skill, cx).unwrap());
    assert_eq!(listed[0].description, "Help with notes: all of them");

    // A description typed but not committed is written before another
    // document opens, like pending body edits.
    update_view(&app, cx, |view, window, cx| {
        view.type_description("Helps", window, cx)
    });
    type_at_end(&app, "!", cx);
    open(&app, "a", cx);
    let raw = read(dir.path(), path);
    assert!(raw.contains("\ndescription: \"Helps\"\n"), "{raw}");
    assert!(raw.ends_with("Then stop.\n!"), "{raw}");
    assert_eq!(app.active_note(cx).as_deref(), Some("a"));

    // A broken link in a skill creates no note; one to a note opens it.
    open_agent_doc(&app, AgentDocKind::Skill, "helper", cx);
    app.draw(cx);
    update_view(&app, cx, |view, _, cx| {
        view.navigate_to_link("{{ active_note }}", cx)
    });
    assert!(!dir.path().join("{{ active_note }}.md").exists());
    update_view(&app, cx, |view, _, cx| view.navigate_to_link("b", cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));
}

#[gpui::test]
fn a_task_is_edited_and_renamed_in_the_editor(cx: &mut TestAppContext) {
    let dir = agent_cave();
    let app = App::with_cave(dir.path(), cx);
    open_agent_doc(&app, AgentDocKind::Task, "summarize", cx);
    app.draw(cx);
    assert_eq!(
        text(&app, cx),
        "Summarize {{ input }} for [[{{ active_note }}]].\n"
    );
    assert_eq!(description(&app, cx).as_deref(), Some("Sum up"));
    let generation = cx.update(|cx| Host::core(cx).agent_generation());

    // Pending edits follow a rename from the header's title.
    type_at_end(&app, "Be brief.", cx);
    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx);
        view.type_title("brief", window, cx);
        view.commit_title(cx);
    });
    let tasks = dir.path().join(".granit/agent/tasks");
    assert!(!tasks.join("summarize.md").exists());
    let shown = cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.open_agent_doc_name(cx)
    });
    assert_eq!(shown, Some((AgentDocKind::Task, "brief".into())));
    assert!(matches!(flush(&app, cx), FlushOutcome::Saved));
    assert_eq!(read(&tasks, "brief.md"), format!("{TASK}Be brief."));

    update_view(&app, cx, |view, window, cx| {
        view.type_description("Summarize briefly", window, cx);
        view.commit_description(cx)
    });
    assert_eq!(
        read(&tasks, "brief.md"),
        format!("{TASK}Be brief.").replace("Sum up", "Summarize briefly")
    );
    assert_eq!(
        cx.update(|cx| Host::core(cx).agent_generation()),
        generation,
        "tasks do not reset the agent"
    );

    // The rendered prompt is the saved one.
    let prompt = cx
        .update(|cx| crate::agent_ops::render_task("brief", "the notes", cx))
        .unwrap_err()
        .to_string();
    assert!(prompt.contains("active_note"), "no note is open: {prompt}");
    open(&app, "a", cx);
    let prompt = cx
        .update(|cx| crate::agent_ops::render_task("brief", "the notes", cx))
        .unwrap();
    assert_eq!(prompt, "Summarize the notes for [[a]].\nBe brief.");
}

// ── Header ──────────────────────────────────────────────────────────────

fn header(app: &App, cx: &mut TestAppContext) -> DocumentHeader {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.header_info().cloned())
        .expect("the header is loaded")
}

fn header_tags(app: &App, cx: &mut TestAppContext) -> Vec<String> {
    header(app, cx).tags
}

/// The explorer's (icon path, favorite) of the note `slug`.
fn explorer_decoration(app: &App, slug: &str, cx: &mut TestAppContext) -> (String, bool) {
    let explorer = app.explorer(cx);
    let decorations = cx.read_entity(&explorer, |explorer, cx| explorer.note_decorations(cx));
    let (_, decoration) = decorations
        .into_iter()
        .find(|(shown, _)| shown == slug)
        .expect("the note is shown");
    (decoration.icon.to_string(), decoration.favorite)
}

#[gpui::test]
fn the_favorite_star_changes_only_favorite_and_keeps_typed_text(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    assert!(header(&app, cx).favorite);
    type_at_end(&app, "typed", cx);

    update_view(&app, cx, |view, _, cx| view.toggle_favorite(cx));

    let raw = read(dir.path(), "a.md");
    assert!(
        raw.starts_with("---\nicon: Star\nfavorite: false\n"),
        "only the favorite key changed: {raw}"
    );
    assert!(raw.contains("\nmodified_at: "), "{raw}");
    assert!(
        raw.ends_with("---\n# A\n\nAlpha links [[b]].\ntyped"),
        "the typed text was written first: {raw}"
    );
    assert_eq!(text(&app, cx), "# A\n\nAlpha links [[b]].\ntyped");
    assert!(!header(&app, cx).favorite);
    assert_eq!(
        explorer_decoration(&app, "a", cx),
        ("note-icons/Star.svg".into(), false)
    );

    update_view(&app, cx, |view, _, cx| view.toggle_favorite(cx));
    assert!(read(dir.path(), "a.md").starts_with("---\nicon: Star\nfavorite: true\n"));
    assert!(header(&app, cx).favorite);
    assert!(
        explorer_decoration(&app, "a", cx).1,
        "the explorer star is back"
    );
    app.draw(cx);
}

#[gpui::test]
fn a_header_edit_whose_typed_text_cannot_be_saved_changes_nothing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "z", cx);
    std::fs::remove_dir_all(dir.path().join("sub")).unwrap();
    std::fs::write(dir.path().join("sub"), "").unwrap();

    update_view(&app, cx, |view, _, cx| view.toggle_favorite(cx));

    let view = view(&app, cx);
    let error = cx.read_entity(&view, |view, _| view.header_error().cloned());
    assert!(
        error.is_some_and(|error| error.contains("could not be saved")),
        "the refusal is shown"
    );
    assert_eq!(text(&app, cx), "# B\nz", "the typed text is kept");
    app.draw(cx);
}

#[gpui::test]
fn the_icon_picker_searches_sets_and_removes_the_icon(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    update_view(&app, cx, |view, window, cx| {
        view.open_icon_picker(window, cx)
    });
    app.draw(cx);

    let shown = update_view(&app, cx, |view, window, cx| {
        view.search_icons("ALARM", window, cx)
    })
    .expect("the picker is open");
    assert!(shown.contains(&"AlarmClock"), "{shown:?}");
    assert!(shown.len() < granit_types::NOTE_ICONS.len());
    app.draw(cx);

    update_view(&app, cx, |view, _, cx| {
        view.choose_icon(Some("AlarmClock".into()), cx)
    });
    let view = view(&app, cx);
    assert!(!cx.read_entity(&view, |view, _| view.icon_picker_open()));
    assert!(
        read(dir.path(), "a.md").starts_with("---\nicon: AlarmClock\nfavorite: true\n"),
        "only the icon key changed"
    );
    assert_eq!(header(&app, cx).icon.as_deref(), Some("AlarmClock"));
    assert_eq!(
        explorer_decoration(&app, "a", cx),
        ("note-icons/AlarmClock.svg".into(), true)
    );

    update_view(&app, cx, |view, _, cx| view.choose_icon(None, cx));
    let raw = read(dir.path(), "a.md");
    assert!(raw.starts_with("---\nfavorite: true\n"), "{raw}");
    assert!(!raw.contains("icon:"), "{raw}");
    assert_eq!(header(&app, cx).icon, None);
    app.draw(cx);
}

#[gpui::test]
fn clicking_the_icon_button_opens_the_picker_and_outside_closes_it(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    let view = view(&app, cx);

    let mut vcx = VisualTestContext::from_window(app.window, cx);
    let trigger = vcx
        .debug_bounds("note-icon-trigger")
        .expect("the icon button is drawn");
    assert!(vcx.debug_bounds("note-icon-grid").is_none());
    vcx.simulate_click(trigger.center(), Modifiers::none());
    vcx.run_until_parked();
    let _ = vcx.update(|window, cx| window.draw(cx));
    let _ = vcx.update(|window, cx| window.draw(cx));

    assert!(
        vcx.read_entity(&view, |view, _| view.icon_picker_open()),
        "the trigger opened the picker"
    );
    assert!(
        vcx.debug_bounds("note-icon-grid").is_some(),
        "the icon grid is shown"
    );

    // A press outside the popover dismisses it, and the view follows.
    let far = trigger.center() + point(px(400.), px(400.));
    vcx.simulate_click(far, Modifiers::none());
    vcx.run_until_parked();
    let _ = vcx.update(|window, cx| window.draw(cx));
    assert!(!vcx.read_entity(&view, |view, _| view.icon_picker_open()));
    assert!(vcx.debug_bounds("note-icon-grid").is_none());
}

#[gpui::test]
fn the_header_scrolls_with_the_note_in_one_centred_column(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let body: String = (0..200).map(|line| format!("Line {line}\n\n")).collect();
    std::fs::write(dir.path().join("long.md"), body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "long", cx);
    app.draw(cx);
    let view = view(&app, cx);
    let bounds = |selector: &'static str, cx: &mut TestAppContext| {
        VisualTestContext::from_window(app.window, cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };

    // The page column is centred in the scroll area and no wider than the
    // text column plus its padding.
    let viewport = cx.read_entity(&view, |view, _| view.scroll.bounds());
    let page = bounds("note-page", cx);
    assert!(page.size.width <= px(760.), "{page:?}");
    assert!(
        (page.center().x - viewport.center().x).abs() < px(1.),
        "page {page:?}, viewport {viewport:?}"
    );
    let title = bounds("note-title", cx);
    assert!(
        title.left() >= page.left() + px(40.),
        "{title:?} in {page:?}"
    );
    let find = bounds("note-find", cx);

    // Scrolling moves the title away; the top bar stays.
    cx.read_entity(&view, |view, _| {
        view.scroll.set_offset(gpui::point(px(0.), px(-300.)))
    });
    app.draw(cx);
    assert_eq!(bounds("note-title", cx).top(), title.top() - px(300.));
    assert_eq!(bounds("note-find", cx), find);
}

#[gpui::test]
fn the_breadcrumb_shows_a_notes_folders_and_a_badge_for_other_kinds(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::create_dir_all(dir.path().join("deep/er")).unwrap();
    std::fs::write(dir.path().join("deep/er/nested.md"), "# Nested\n").unwrap();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(dir.path().join(".granit/templates/meeting.md"), "Agenda\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    let view = view(&app, cx);
    let crumbs = |cx: &mut TestAppContext| cx.read_entity(&view, |view, _| view.breadcrumb());
    assert_eq!(crumbs(cx), None, "no note is open");

    open(&app, "a", cx);
    assert_eq!(crumbs(cx), Some((None, vec![])), "a root note has no path");
    open(&app, "nested", cx);
    assert_eq!(
        crumbs(cx),
        Some((None, vec!["deep".to_string(), "er".to_string()]))
    );
    app.draw(cx);

    app.update_workspace(cx, |workspace, cx| {
        workspace.open_template("meeting".to_string(), cx)
    });
    assert_eq!(
        crumbs(cx),
        Some((Some("Template"), vec![])),
        "a template is named by its badge, not by .granit/templates"
    );
    app.draw(cx);
}

#[gpui::test]
fn add_tag_is_a_pill_until_it_is_clicked(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "add-tag", cx);
    let drawn = VisualTestContext::from_window(app.window, cx).debug_bounds("add-tag");
    assert!(drawn.is_none(), "the input took the pill's place");
    update_view(&app, cx, |view, window, cx| {
        view.type_tag("work", true, window, cx)
    });
    assert_eq!(header_tags(&app, cx), vec!["work"]);
}

#[gpui::test]
fn tags_are_added_on_enter_or_a_comma_and_removed_from_their_pill(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);

    update_view(&app, cx, |view, window, cx| {
        view.type_tag("Work, pla", false, window, cx)
    });
    assert_eq!(header_tags(&app, cx), vec!["work"]);
    let view = view(&app, cx);
    assert_eq!(
        cx.read_entity(&view, |view, cx| view.tag_input_text(cx)),
        "pla"
    );

    update_view(&app, cx, |view, window, cx| {
        view.type_tag("Plan", true, window, cx)
    });
    // A tag already there is not added twice.
    update_view(&app, cx, |view, window, cx| {
        view.type_tag(" WORK ", true, window, cx)
    });
    assert_eq!(header_tags(&app, cx), vec!["work", "plan"]);
    assert_eq!(
        cx.read_entity(&view, |view, cx| view.tag_input_text(cx)),
        ""
    );
    let raw = read(dir.path(), "a.md");
    assert!(
        raw.starts_with("---\nicon: Star\nfavorite: true\n"),
        "the other keys are untouched: {raw}"
    );
    assert!(raw.ends_with("---\n# A\n\nAlpha links [[b]].\n"), "{raw}");
    app.draw(cx);

    update_view(&app, cx, |view, _, cx| {
        view.edit_header(HeaderEdit::RemoveTag("work".into()), cx)
    });
    assert_eq!(header_tags(&app, cx), vec!["plan"]);
    let tags = cx
        .update(|cx| Host::core(cx).with_cave(|cave| cave.list_tags()))
        .unwrap();
    assert!(tags.tags.contains_key("plan") && !tags.tags.contains_key("work"));
}

#[gpui::test]
fn the_header_shows_dates_word_count_and_reading_time(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("dated.md"),
        "---\ncreated_at: 2026-01-02T03:04:05Z\nmodified_at: 2026-01-03T03:04:05Z\n---\none two three\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "dated", cx);
    app.draw(cx);

    let shown = header(&app, cx).stats;
    let expected = cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| Ok(Markdown::new(&cave.read_note_raw("dated")?).stats()))
            .unwrap()
    });
    assert_eq!(shown, expected, "the core's dates and counts");
    assert!(shown.created_display.is_some() && shown.modified_display.is_some());
    assert_eq!((shown.word_count, shown.reading_minutes), (3, 1));

    // A save updates the count and the modified date.
    type_at_end(&app, "four", cx);
    flush(&app, cx);
    let saved = header(&app, cx).stats;
    assert_eq!(saved.word_count, 4);
    assert_ne!(saved.modified_display, shown.modified_display);
    assert_eq!(saved.created_display, shown.created_display);
    app.draw(cx);
}

#[gpui::test]
fn editing_the_title_renames_the_note_and_keeps_typed_text(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "!", cx);

    // Escape (cancel) and a blank title rename nothing.
    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx)
    });
    app.draw(cx);
    update_view(&app, cx, |view, _, cx| view.cancel_title_edit(cx));
    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx);
        view.type_title("  ", window, cx);
        view.commit_title(cx);
    });
    assert_eq!(app.active_note(cx).as_deref(), Some("b"));

    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx);
        view.type_title("renamed", window, cx);
        view.commit_title(cx);
    });

    assert_eq!(app.active_note(cx).as_deref(), Some("renamed"));
    assert!(!dir.path().join("sub/b.md").exists());
    assert_eq!(text(&app, cx), "# B\n!", "the typed text follows the note");
    assert!(
        read(dir.path(), "a.md").contains("[[renamed]]"),
        "links follow"
    );
    flush(&app, cx);
    assert_eq!(read(dir.path(), "sub/renamed.md"), "# B\n!");

    // A taken name is refused and shown.
    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx);
        view.type_title("a", window, cx);
        view.commit_title(cx);
    });
    assert_eq!(app.active_note(cx).as_deref(), Some("renamed"));
    let view = view(&app, cx);
    assert!(cx.read_entity(&view, |view, _| view.header_error().is_some()));
    app.draw(cx);
}

#[gpui::test]
fn the_backlinks_section_lists_and_opens_the_linking_notes(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    let backlinks: Vec<String> = header(&app, cx)
        .backlinks
        .into_iter()
        .map(|meta| meta.slug)
        .collect();
    assert_eq!(backlinks, vec!["a"]);
    update_view(&app, cx, |view, _, cx| view.toggle_backlinks(cx));
    app.draw(cx);

    update_view(&app, cx, |view, _, cx| view.open_backlink("a".into(), cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("a"));
    assert!(header(&app, cx).backlinks.is_empty());
}

#[gpui::test]
fn a_template_header_edits_icon_tags_and_name(cx: &mut TestAppContext) {
    let dir = template_cave();
    let app = App::with_cave(dir.path(), cx);
    open_template(&app, "day", cx);
    app.draw(cx);
    let shown = header(&app, cx);
    assert_eq!(shown.icon.as_deref(), Some("Star"));
    assert_eq!(shown.tags, vec!["day"]);
    assert!(!shown.favorite && shown.backlinks.is_empty());
    type_at_end(&app, "x", cx);

    update_view(&app, cx, |view, _, cx| {
        view.choose_icon(Some("Zap".into()), cx)
    });
    update_view(&app, cx, |view, window, cx| {
        view.type_tag("Daily", true, window, cx)
    });

    let raw = read(dir.path(), ".granit/templates/day.md");
    assert!(
        raw.starts_with("---\nicon: Zap\n# keep me\ntags: [day, daily]\n"),
        "only the touched keys changed: {raw}"
    );
    assert!(raw.ends_with(&format!("---\n{TEMPLATE_BODY}x")), "{raw}");
    assert_eq!(read(dir.path(), "day.md"), "# The note\n");
    let listed = cx.update(|cx| cave_ops::list_templates(cx)).unwrap();
    assert_eq!(listed[0].icon.as_deref(), Some("Zap"), "the panel's icon");

    update_view(&app, cx, |view, window, cx| {
        view.start_title_edit(window, cx);
        view.type_title("week", window, cx);
        view.commit_title(cx);
    });
    let shown = cx.read_entity(&app.workspace, |workspace, cx| {
        workspace.open_template_slug(cx)
    });
    assert_eq!(shown.as_deref(), Some("week"));
    assert!(dir.path().join(".granit/templates/week.md").exists());
    assert_eq!(text(&app, cx), format!("{TEMPLATE_BODY}x"));
    app.draw(cx);
}

// --- Reviewing the agent's staged edits ---

/// Stage `body` as the agent's proposal for `slug`, as a tool does, and
/// announce it as the chat does after the tool's result.
fn stage(slug: &str, body: &str, cx: &mut TestAppContext) {
    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.stage_note_body(slug, body))
            .unwrap();
        crate::review_ops::announce(cx);
    });
    cx.run_until_parked();
}

/// The review's (changes, current change, message), `None` with the editor
/// shown.
fn review(app: &App, cx: &mut TestAppContext) -> Option<(usize, usize, Option<String>)> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.review_state())
}

fn review_lines(app: &App, cx: &mut TestAppContext) -> Vec<(char, String, bool)> {
    let view = view(app, cx);
    cx.read_entity(&view, |view, _| view.review_lines())
}

/// Two changes to note `a`: its first and its third line.
const TWO_CHANGES: &str = "# A!\n\nAlpha links [[b]] too.\n";

#[gpui::test]
fn a_staged_edit_shows_the_review_instead_of_the_editor(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let note_a = read(dir.path(), "a.md");
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    assert_eq!(review(&app, cx), None);

    stage("a", TWO_CHANGES, cx);
    app.draw(cx);

    assert_eq!(review(&app, cx), Some((2, 0, None)));
    assert_eq!(read(dir.path(), "a.md"), note_a, "nothing is written");
    assert_eq!(
        review_lines(&app, cx),
        vec![
            ('\u{2212}', "# A".to_string(), false),
            ('+', "# A!".to_string(), false),
            (' ', String::new(), false),
            (' ', String::new(), false),
            ('\u{2212}', "Alpha links [[b]].".to_string(), false),
            ('+', "Alpha links [[b]] too.".to_string(), false),
        ]
    );
    // A change to a note that is not open changes nothing in the main area.
    stage("b", "# B\n\nMore.\n", cx);
    assert_eq!(review(&app, cx), Some((2, 0, None)));
    // Opening it shows its review; going back shows the first one again.
    open(&app, "b", cx);
    assert_eq!(review(&app, cx), Some((1, 0, None)));
    open(&app, "a", cx);
    assert_eq!(review(&app, cx), Some((2, 0, None)));
    app.draw(cx);
}

#[gpui::test]
fn keeping_one_change_and_rejecting_the_other_writes_only_the_kept_one(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    stage("a", TWO_CHANGES, cx);

    update_view(&app, cx, |view, _, cx| view.keep_change(1, cx));
    let kept = "# A\n\nAlpha links [[b]] too.\n";
    let file = read(dir.path(), "a.md");
    assert!(
        file.starts_with("---\nicon: Star\nfavorite: true\n"),
        "{file}"
    );
    assert!(file.ends_with(&format!("---\n{kept}")), "{file}");
    assert_eq!(review(&app, cx), Some((1, 0, None)));
    app.draw(cx);

    update_view(&app, cx, |view, _, cx| view.reject_change(0, cx));
    assert_eq!(review(&app, cx), None, "nothing is left to review");
    assert_eq!(
        read(dir.path(), "a.md"),
        file,
        "a rejected change leaves no trace"
    );
    assert!(cx.update(|cx| !crate::review_ops::has_pending(cx)));
    // The editor is back, with the kept body.
    app.draw(cx);
    assert_eq!(text(&app, cx), kept);
    let editor_text = update_editor(&app, cx, |editor, _, _| editor.text().to_string());
    assert_eq!(editor_text, kept);
}

#[gpui::test]
fn keep_all_writes_the_proposal_and_reject_all_writes_nothing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let note_a = read(dir.path(), "a.md");
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);

    stage("a", TWO_CHANGES, cx);
    update_view(&app, cx, |view, _, cx| view.reject_all_changes(cx));
    assert_eq!(review(&app, cx), None);
    assert_eq!(read(dir.path(), "a.md"), note_a);
    assert_eq!(text(&app, cx), NOTE_A_BODY);

    stage("a", TWO_CHANGES, cx);
    update_view(&app, cx, |view, _, cx| view.keep_all_changes(cx));
    assert_eq!(review(&app, cx), None);
    assert!(read(dir.path(), "a.md").ends_with(&format!("---\n{TWO_CHANGES}")));
    app.draw(cx);
    assert_eq!(text(&app, cx), TWO_CHANGES);
}

#[gpui::test]
fn the_review_keys_step_keep_and_reject(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    focus_at(&app, 0, cx);
    // The review takes the focus the editor had, so its keys work at once.
    stage("a", TWO_CHANGES, cx);
    app.draw(cx);

    keys(&app, super::NEXT_CHANGE_KEY, cx);
    assert_eq!(review(&app, cx), Some((2, 1, None)));
    keys(&app, super::NEXT_CHANGE_KEY, cx);
    assert_eq!(review(&app, cx), Some((2, 0, None)), "wraps around");
    keys(&app, super::PREVIOUS_CHANGE_KEY, cx);
    assert_eq!(review(&app, cx), Some((2, 1, None)));

    keys(&app, super::REJECT_CHANGE_KEY, cx);
    assert_eq!(review(&app, cx), Some((1, 0, None)));
    keys(&app, super::KEEP_CHANGE_KEY, cx);
    assert_eq!(review(&app, cx), None);
    assert!(read(dir.path(), "a.md").ends_with("---\n# A!\n\nAlpha links [[b]].\n"));
    // Typing goes to the editor again.
    app.draw(cx);
    type_text(&app, "x", cx);
    assert_eq!(text(&app, cx), "x# A!\n\nAlpha links [[b]].\n");
}

#[gpui::test]
fn more_staged_changes_update_the_review_and_keep_the_current_change(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    stage("a", "# A\n\nAlpha links [[b]] too.\n", cx);
    assert_eq!(review(&app, cx), Some((1, 0, None)));

    // The agent's next edit adds a change above the current one.
    stage("a", TWO_CHANGES, cx);
    assert_eq!(review(&app, cx), Some((2, 1, None)));
    app.draw(cx);
}

#[gpui::test]
fn unsaved_edits_are_written_before_the_review_shows(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    type_at_end(&app, "typed\n", cx);
    assert_eq!(read(dir.path(), "sub/b.md"), NOTE_B, "not yet saved");

    // The agent staged against the file as it was before the typing.
    stage("b", "# B\n\nAgent.\n", cx);

    assert_eq!(read(dir.path(), "sub/b.md"), "# B\ntyped\n");
    // The note is no longer what the agent edited: only rejecting is left.
    let (changes, _, message) = review(&app, cx).unwrap();
    assert_eq!(changes, 1);
    assert!(message.unwrap().contains("changed on disk"));
    update_view(&app, cx, |view, _, cx| view.keep_all_changes(cx));
    let (_, _, message) = review(&app, cx).unwrap();
    assert!(message.unwrap().contains("changed on disk"));
    assert_eq!(read(dir.path(), "sub/b.md"), "# B\ntyped\n");
    app.draw(cx);

    update_view(&app, cx, |view, _, cx| view.reject_all_changes(cx));
    assert_eq!(review(&app, cx), None);
    assert_eq!(text(&app, cx), "# B\ntyped\n");
}

#[gpui::test]
fn the_review_follows_a_rename_and_closes_with_a_deleted_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    stage("b", "# B\n\nAgent.\n", cx);
    assert_eq!(review(&app, cx), Some((1, 0, None)));

    // Renamed from the header or the explorer: the staged entry follows.
    cx.update(|cx| cave_ops::rename_note("b", "bee", cx))
        .unwrap();
    cx.run_until_parked();
    assert_eq!(app.active_note(cx).as_deref(), Some("bee"));
    assert_eq!(review(&app, cx), Some((1, 0, None)));
    update_view(&app, cx, |view, _, cx| view.keep_all_changes(cx));
    assert_eq!(read(dir.path(), "sub/bee.md"), "# B\n\nAgent.\n");

    stage("bee", "# B\n\nAgent again.\n", cx);
    assert!(review(&app, cx).is_some());
    cx.update(|cx| cave_ops::delete_note("bee", cx)).unwrap();
    cx.run_until_parked();
    assert_eq!(app.active_note(cx), None);
    assert_eq!(review(&app, cx), None);
    assert!(cx.update(|cx| !crate::review_ops::has_pending(cx)));
}

#[gpui::test]
fn code_and_table_lines_of_the_review_are_monospace(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(
        dir.path().join("t.md"),
        "Intro\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nEnd\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "t", cx);
    stage(
        "t",
        "Intro!\n\n| a | b |\n|---|---|\n| 1 | 2 |\n| 3 | 4 |\n\nEnd\n",
        cx,
    );
    app.draw(cx);
    let lines = review_lines(&app, cx);
    let mono = |text: &str| {
        lines
            .iter()
            .find(|(_, line, _)| line == text)
            .map(|(sign, _, mono)| (*sign, *mono))
    };
    assert_eq!(mono("Intro!"), Some(('+', false)));
    assert_eq!(mono("| 3 | 4 |"), Some(('+', true)));
    assert_eq!(mono("| 1 | 2 |"), Some((' ', true)));
    assert_eq!(mono("End"), Some((' ', false)));
}

#[gpui::test]
fn a_typed_tag_is_added_when_the_input_loses_the_focus(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    // Focus events reach only an active window.
    cx.update_window(app.window, |_, window, _| window.activate_window())
        .unwrap();
    app.draw(cx);
    click_selector(&app, "add-tag", cx);
    update_view(&app, cx, |view, window, cx| {
        view.type_tag(" Idea ", false, window, cx);
    });
    app.draw(cx);
    assert_eq!(
        read(dir.path(), "sub/b.md"),
        NOTE_B,
        "not added while typing"
    );

    // A click elsewhere: the editor takes the focus.
    update_editor(&app, cx, |editor, window, cx| editor.focus(window, cx));
    app.draw(cx);
    cx.run_until_parked();

    assert_eq!(header_tags(&app, cx), vec!["idea"]);
    assert!(read(dir.path(), "sub/b.md").contains("idea"));
    let view = view(&app, cx);
    assert_eq!(
        cx.read_entity(&view, |view, cx| view.tag_input_text(cx)),
        ""
    );
    // The input is the pill again.
    app.draw(cx);
    let pill = VisualTestContext::from_window(app.window, cx).debug_bounds("add-tag");
    assert!(pill.is_some());
}

#[gpui::test]
fn a_hovered_link_is_styled_by_what_it_points_to(cx: &mut TestAppContext) {
    use super::style::HoveredLink;
    use zorite_markdown::syntax::LinkHit;

    let (_dir, app) = open_links(cx);
    let kind = |hit: LinkHit, cx: &mut TestAppContext| {
        update_view(&app, cx, |view, _, cx| view.hovered_link(Some(&hit), cx))
    };
    let page = |target: &str| LinkHit::Page(target.to_string());
    assert_eq!(kind(page("b"), cx), HoveredLink::Link);
    assert_eq!(kind(page("volvo"), cx), HoveredLink::Link, "an anchor");
    assert_eq!(kind(page("Missing"), cx), HoveredLink::Broken);
    // `#tag` is a page to the editor, but no wiki-link: a note named `tag`
    // exists, and still it is drawn as it is.
    assert_eq!(kind(page("tag"), cx), HoveredLink::Other);
    let url = LinkHit::Url("https://example.com/x".into());
    assert_eq!(kind(url, cx), HoveredLink::Link);
    let none = update_view(&app, cx, |view, _, cx| view.hovered_link(None, cx));
    assert_eq!(none, HoveredLink::Other);
}

#[gpui::test]
fn a_hovered_placeholder_link_in_a_template_is_never_broken(cx: &mut TestAppContext) {
    use super::style::HoveredLink;
    use zorite_markdown::syntax::LinkHit;

    let dir = template_cave();
    let app = App::with_cave(dir.path(), cx);
    open_template(&app, "day", cx);
    app.draw(cx);
    let hit = LinkHit::Page("{{ yesterday }}".into());
    let kind = update_view(&app, cx, |view, _, cx| view.hovered_link(Some(&hit), cx));
    assert_eq!(kind, HoveredLink::Link);
}

#[gpui::test]
fn a_tag_pill_shows_its_name_and_grows_its_remove_button_on_hover(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    update_view(&app, cx, |view, window, cx| {
        view.type_tag("work", true, window, cx)
    });
    app.draw(cx);
    let bounds = |selector: &'static str, cx: &mut TestAppContext| {
        VisualTestContext::from_window(app.window, cx)
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"))
    };
    let pill = bounds("tag-pill-0", cx);
    assert_eq!(
        bounds("remove-tag-0", cx).size.width,
        px(0.),
        "no room taken"
    );

    let mut vcx = VisualTestContext::from_window(app.window, cx);
    vcx.simulate_mouse_move(pill.center(), None, Modifiers::none());
    vcx.run_until_parked();
    let _ = vcx.update(|window, cx| window.draw(cx));
    let hovered = bounds("tag-pill-0", cx);
    assert_eq!(hovered.origin.x, pill.origin.x, "the left edge stays");
    assert!(hovered.size.width > pill.size.width, "the pill grows");
    assert_eq!(bounds("remove-tag-0", cx).size.width, px(14.));

    click_selector(&app, "remove-tag-0", cx);
    assert!(header_tags(&app, cx).is_empty());
    assert_eq!(
        sidebar_tab(&app, cx),
        crate::panels::SidebarTab::Notes,
        "the remove button only removes"
    );
}

// ── Clicking a tag ──────────────────────────────────────────────────────

const TAGGED: &str = "# Tagged\n\nSome #Work here.\n\n`#code` and [[b]].\n";

/// A cave whose note `tagged` carries `#Work` in its text, plus `other`
/// carrying it too.
fn tag_cave() -> tempfile::TempDir {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("tagged.md"), TAGGED).unwrap();
    std::fs::write(dir.path().join("other.md"), "# Other\n\n#work\n").unwrap();
    dir
}

fn sidebar_tab(app: &App, cx: &mut TestAppContext) -> crate::panels::SidebarTab {
    cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab())
}

fn sidebar_shown(app: &App, cx: &mut TestAppContext) -> bool {
    cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_shown())
}

fn hide_sidebar(app: &App, cx: &mut TestAppContext) {
    let workspace = app.workspace.clone();
    cx.update_window(app.window, |_, window, cx| {
        workspace.update(cx, |workspace, cx| workspace.toggle_sidebar(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    app.draw(cx);
    assert!(!sidebar_shown(app, cx));
}

/// The tags panel's expanded tag, its rows and its selected row.
fn tags_panel(app: &App, cx: &mut TestAppContext) -> (Option<String>, Vec<String>, Option<usize>) {
    let tags = cx.read_entity(&app.workspace, |workspace, _| workspace.tags().clone());
    cx.read_entity(&tags, |panel, cx| {
        (
            panel.expanded_tag().map(str::to_string),
            panel.visible_rows(cx),
            panel.selected_row(cx),
        )
    })
}

/// The Tags tab is shown with `work` expanded and selected.
fn assert_work_selected(app: &App, cx: &mut TestAppContext) {
    app.draw(cx);
    assert!(sidebar_shown(app, cx), "a hidden sidebar is shown");
    assert_eq!(sidebar_tab(app, cx), crate::panels::SidebarTab::Tags);
    let (expanded, rows, selected) = tags_panel(app, cx);
    assert_eq!(expanded.as_deref(), Some("work"));
    let row = rows
        .iter()
        .position(|row| row == "work (2)")
        .unwrap_or_else(|| panic!("work is listed: {rows:?}"));
    assert_eq!(rows[row + 1..row + 3], ["  other", "  tagged"]);
    assert_eq!(selected, Some(row));
}

#[gpui::test]
fn clicking_an_inline_tag_opens_the_tags_panel_on_it(cx: &mut TestAppContext) {
    let dir = tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "tagged", cx);
    app.draw(cx);
    hide_sidebar(&app, cx);

    click_offset(&app, offset_in(TAGGED, "#Work") + 2, cx);
    assert_work_selected(&app, cx);
    assert!(saved_sidebar_visible(&dir), "showing the sidebar is saved");
    assert_eq!(
        app.active_note(cx).as_deref(),
        Some("tagged"),
        "no navigation"
    );
}

fn saved_sidebar_visible(dir: &tempfile::TempDir) -> bool {
    granit_core::cave::Cave::open(dir.path().to_path_buf())
        .unwrap()
        .load_config()
        .unwrap()
        .sidebar
        .visible
}

#[gpui::test]
fn a_hash_word_in_code_and_a_wiki_link_do_not_open_the_tags_panel(cx: &mut TestAppContext) {
    let dir = tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "tagged", cx);
    app.draw(cx);

    click_offset(&app, offset_in(TAGGED, "#code") + 2, cx);
    assert_eq!(sidebar_tab(&app, cx), crate::panels::SidebarTab::Notes);
    assert_eq!(tags_panel(&app, cx).0, None);

    click_offset(&app, offset_in(TAGGED, "[[b]]") + 2, cx);
    assert_eq!(
        app.active_note(cx).as_deref(),
        Some("b"),
        "links still work"
    );
    assert_eq!(sidebar_tab(&app, cx), crate::panels::SidebarTab::Notes);
}

#[gpui::test]
fn a_tag_typed_and_clicked_before_the_save_is_listed(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    type_at_end(&app, "\nNew #fresh tag\n", cx);
    app.draw(cx);

    let body = text(&app, cx);
    click_offset(&app, offset_in(&body, "#fresh") + 2, cx);
    app.draw(cx);
    let (expanded, rows, _) = tags_panel(&app, cx);
    assert_eq!(expanded.as_deref(), Some("fresh"), "{rows:?}");
    assert!(rows.contains(&"  a".to_string()), "{rows:?}");
    assert!(read(dir.path(), "a.md").contains("#fresh"), "saved first");
}

#[gpui::test]
fn clicking_a_tag_in_a_template_opens_the_tags_panel(cx: &mut TestAppContext) {
    let dir = tag_cave();
    std::fs::create_dir_all(dir.path().join(".granit/templates")).unwrap();
    std::fs::write(
        dir.path().join(".granit/templates/meeting.md"),
        "# Meeting\n\nFiled under #work.\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open_template(&app, "meeting", cx);
    app.draw(cx);

    click_offset(&app, "# Meeting\n\nFiled under #w".len(), cx);
    assert_work_selected(&app, cx);
}

#[gpui::test]
fn clicking_a_tag_pill_opens_the_tags_panel_on_it(cx: &mut TestAppContext) {
    let dir = tag_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    update_view(&app, cx, |view, window, cx| {
        view.type_tag("work", true, window, cx)
    });
    app.draw(cx);
    hide_sidebar(&app, cx);

    click_selector(&app, "tag-pill-0", cx);
    app.draw(cx);
    assert!(sidebar_shown(&app, cx));
    assert_eq!(sidebar_tab(&app, cx), crate::panels::SidebarTab::Tags);
    let (expanded, rows, selected) = tags_panel(&app, cx);
    assert_eq!(expanded.as_deref(), Some("work"));
    let row = rows.iter().position(|row| row == "work (3)").unwrap();
    assert_eq!(rows[row + 1..row + 4], ["  a", "  other", "  tagged"]);
    assert_eq!(selected, Some(row));
    assert_eq!(
        header_tags(&app, cx),
        ["work"],
        "the pill's click removes nothing"
    );
}

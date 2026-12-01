//! The Present button and key, the debounced push of the editor's text to
//! the slides, and the decks closed by a cave switch, a rename and a delete.
//! The page is fetched from the real server over loopback.

use std::io::{Read as _, Write as _};
use std::net::TcpStream;

use gpui::TestAppContext;

use super::{click_selector, fixture_cave, open, type_at_end, App};
use crate::host::{Host, HostOptions};
use crate::note_view::present::PRESENT_PUSH_DELAY;
use crate::present_ops;
use crate::workspace::StartupCave;

/// GET `url` (an `http://127.0.0.1:<port>/…` URL of the presentation
/// server): the status line and the body.
fn fetch(url: &str) -> String {
    let rest = url.strip_prefix("http://").expect("an http URL");
    let (host, path) = rest.split_at(rest.find('/').expect("a path"));
    let mut stream = TcpStream::connect(host).expect("the server listens");
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = String::new();
    stream.read_to_string(&mut response).unwrap();
    response
}

fn is_presented(slug: &str, cx: &mut TestAppContext) -> bool {
    cx.update(|cx| present_ops::is_presented(slug, cx))
}

/// Present `slug` again: the URL of its deck.
fn deck_url(slug: &str, cx: &mut TestAppContext) -> String {
    cx.update(|cx| present_ops::present(slug, cx)).unwrap()
}

#[gpui::test]
fn the_button_and_the_key_present_the_open_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let options = HostOptions {
        open_browser: true,
        ..Default::default()
    };
    let app = App::start(options, StartupCave::Open(dir.path().to_path_buf()), cx);
    open(&app, "a", cx);
    app.draw(cx);
    assert!(!is_presented("a", cx));

    click_selector(&app, "note-present", cx);
    assert!(is_presented("a", cx));
    // The test platform records the URL instead of opening a browser.
    let opened = cx.opened_url().expect("the deck is opened");
    assert!(opened.contains("/deck/a"), "{opened}");
    let page = fetch(&opened);
    assert!(page.starts_with("HTTP/1.1 200"), "{page}");
    assert!(page.contains("Alpha links"), "{page}");

    // The key, wherever the focus is; the same note again is the same deck.
    open(&app, "b", cx);
    cx.simulate_keystrokes(app.window, crate::note_view::PRESENT_NOTE_KEY);
    cx.run_until_parked();
    assert!(is_presented("b", cx));
    assert!(cx.opened_url().unwrap().contains("/deck/b"));
    open(&app, "a", cx);
    click_selector(&app, "note-present", cx);
    assert_eq!(cx.opened_url().as_deref(), Some(opened.as_str()));
    assert_eq!(deck_url("a", cx), opened);
}

#[gpui::test]
fn tests_never_open_a_browser(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    assert!(!cx.update(|cx| Host::opens_browser(cx)));
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    assert!(is_presented("a", cx));
    assert_eq!(cx.opened_url(), None);
}

#[gpui::test]
fn an_edit_reaches_the_slides_after_the_pause(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    // Typed before presenting and not saved yet: the slides show it at once.
    type_at_end(&app, "\nUnsaved line.\n", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    let url = deck_url("a", cx);
    assert!(fetch(&url).contains("Unsaved line."));

    type_at_end(&app, "\nLive line.\n", cx);
    cx.executor().advance_clock(PRESENT_PUSH_DELAY / 2);
    cx.run_until_parked();
    assert!(!fetch(&url).contains("Live line."), "not before the pause");
    cx.executor().advance_clock(PRESENT_PUSH_DELAY);
    cx.run_until_parked();
    let page = fetch(&url);
    assert!(page.contains("Live line."), "{page}");
    assert!(
        !std::fs::read_to_string(dir.path().join("a.md"))
            .unwrap()
            .contains("Live line."),
        "the slides follow the editor, not the saved file"
    );

    // Typed and left at once: the edit still reaches the slides.
    type_at_end(&app, "\nLast line.\n", cx);
    open(&app, "b", cx);
    cx.run_until_parked();
    assert!(fetch(&url).contains("Last line."));
}

fn followed(slug: &str, cx: &mut TestAppContext) -> Option<usize> {
    cx.update(|cx| present_ops::followed(slug, cx))
}

#[gpui::test]
fn a_caret_move_reaches_the_server(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let body = "# One\n\ntext\n\n---\n\n# Two\n\nmore\n\n---\n\n# Three\n";
    std::fs::write(dir.path().join("deck.md"), body).unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "deck", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    // Presenting pushes the caret with the text: the body's start.
    assert_eq!(followed("deck", cx), Some(0));

    // A caret move alone, no edit and no pause.
    super::update_editor(&app, cx, |editor, _, cx| {
        editor.set_cursor(body.find("# Three").unwrap(), cx)
    });
    assert_eq!(followed("deck", cx), Some(2));
    super::update_editor(&app, cx, |editor, _, cx| {
        editor.set_cursor(body.find("more").unwrap(), cx)
    });
    assert_eq!(followed("deck", cx), Some(1));

    // Typing a new slide: its caret travels with the text after the pause,
    // so the slide it names is one the deck has.
    type_at_end(&app, "\n\n---\n\n# Four\n", cx);
    assert_eq!(followed("deck", cx), Some(2), "the caret at the old end");
    cx.executor().advance_clock(PRESENT_PUSH_DELAY);
    cx.run_until_parked();
    assert_eq!(followed("deck", cx), Some(3));
    assert!(fetch(&format!("{}/slides", deck_url("deck", cx))).contains("Four"));
}

#[gpui::test]
fn a_template_changed_on_disk_reaches_the_deck(cx: &mut TestAppContext) {
    let dir = cave_with_templates();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    let slides = format!("{}/slides", deck_url("a", cx));
    assert!(fragment_template(&slides).contains("/builtin/"));

    // An agent tool writes only the frontmatter and announces
    // `NotesChanged`; the body and the editor are unchanged.
    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.set_note_presentation("a", Some("default-dark".into())))
            .unwrap();
        crate::events::CaveEvents::emit(crate::events::CaveEvent::NotesChanged, cx);
    });
    cx.run_until_parked();
    assert!(
        fragment_template(&slides).ends_with("/presentations/default-dark.css"),
        "{}",
        fragment_template(&slides)
    );
}

#[gpui::test]
fn a_cave_switch_closes_every_deck(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    let url = deck_url("a", cx);

    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });

    let open_cave = cx.update(|cx| Host::cave_path(cx));
    assert_eq!(open_cave.as_deref(), Some(other.path()));
    assert!(!is_presented("a", cx));
    assert!(fetch(&url).starts_with("HTTP/1.1 404"));
}

#[gpui::test]
fn a_renamed_or_deleted_note_closes_its_deck(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "b", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    assert!(is_presented("a", cx) && is_presented("b", cx));

    cx.update(|cx| crate::cave_ops::rename_note("a", "renamed", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!is_presented("a", cx));
    assert!(is_presented("b", cx));

    cx.update(|cx| crate::cave_ops::delete_note("b", cx))
        .unwrap();
    cx.run_until_parked();
    assert!(!is_presented("b", cx));
}

#[gpui::test]
fn templates_are_not_presented(cx: &mut TestAppContext) {
    let dir = super::template_cave();
    let app = App::with_cave(dir.path(), cx);
    // The template `day`; a note of the same name exists too.
    super::open_template(&app, "day", cx);
    app.draw(cx);
    let mut vcx = gpui::VisualTestContext::from_window(app.window, cx);
    assert!(vcx.debug_bounds("note-present").is_none(), "no button");
    cx.simulate_keystrokes(app.window, crate::note_view::PRESENT_NOTE_KEY);
    cx.run_until_parked();
    assert!(!is_presented("day", cx));
}

#[gpui::test]
fn a_note_reloaded_from_disk_reaches_its_slides(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("tasks.md"), "# Tasks\n\n- [ ] Ship it\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "tasks", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    // The live fragment: the slides without the page script.
    let slides = format!("{}/slides", deck_url("tasks", cx));
    assert!(!fetch(&slides).contains("checked"));

    // Ticked in the Todos panel: saved, and the clean editor reloads.
    let todo = cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.list_todos())
            .unwrap()
            .incomplete
            .into_iter()
            .find(|todo| todo.slug == "tasks")
            .unwrap()
    });
    cx.update(|cx| crate::cave_ops::toggle_todo(&todo, false, cx))
        .unwrap();
    cx.run_until_parked();
    assert!(super::text(&app, cx).contains("[x] Ship it"));
    let fragment = fetch(&slides);
    assert!(fragment.contains("checked"), "{fragment}");
}

/// The `data-template` of the live fragment at `slides`.
fn fragment_template(slides: &str) -> String {
    let fragment = fetch(slides);
    let start = fragment
        .find("data-template=\"")
        .unwrap_or_else(|| panic!("a template in {fragment}"))
        + "data-template=\"".len();
    let end = start + fragment[start..].find('"').unwrap();
    fragment[start..end].to_string()
}

/// Whether the row `selector` of an open menu is drawn.
fn drawn(app: &App, selector: &'static str, cx: &mut TestAppContext) -> bool {
    let mut vcx = gpui::VisualTestContext::from_window(app.window, cx);
    vcx.debug_bounds(selector).is_some()
}

/// The note's `presentation` field as the header shows it.
fn header_presentation(app: &App, cx: &mut TestAppContext) -> Option<String> {
    super::header(app, cx).presentation
}

/// A fixture cave with two presentation templates of its own.
fn cave_with_templates() -> tempfile::TempDir {
    let dir = fixture_cave();
    let presentations = dir.path().join(".granit/presentations");
    std::fs::create_dir_all(&presentations).unwrap();
    for name in ["default-dark", "default-light"] {
        std::fs::write(presentations.join(format!("{name}.css")), ":root {}").unwrap();
    }
    dir
}

#[gpui::test]
fn the_template_picker_lists_default_and_the_caves_templates(cx: &mut TestAppContext) {
    let dir = cave_with_templates();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present-template", cx);
    for row in [
        "note-present-template-default",
        "note-present-template-default-dark",
        "note-present-template-default-light",
    ] {
        assert!(drawn(&app, row, cx), "{row}");
    }
    let choices = cx.update(|cx| crate::cave_ops::presentation_choices(None, cx).unwrap());
    let labels: Vec<&str> = choices.iter().map(|choice| choice.label()).collect();
    assert_eq!(labels, ["Default", "default-dark", "default-light"]);
    assert!(choices[0].current, "the note has none: Default is checked");
}

#[gpui::test]
fn a_cave_without_templates_offers_only_default(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    // Nothing is seeded into a cave.
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    app.draw(cx);
    click_selector(&app, "note-present-template", cx);
    assert!(drawn(&app, "note-present-template-default", cx));
    assert!(!drawn(&app, "note-present-template-default-dark", cx));
}

#[gpui::test]
fn a_pick_sets_only_the_field_and_a_presented_deck_follows(cx: &mut TestAppContext) {
    let dir = cave_with_templates();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "a", cx);
    // Typed and not saved yet: the pick writes it first.
    type_at_end(&app, "\nTyped line.\n", cx);
    app.draw(cx);
    click_selector(&app, "note-present", cx);
    let slides = format!("{}/slides", deck_url("a", cx));
    assert!(fragment_template(&slides).contains("/builtin/"));

    click_selector(&app, "note-present-template", cx);
    click_selector(&app, "note-present-template-default-dark", cx);
    let raw = std::fs::read_to_string(dir.path().join("a.md")).unwrap();
    assert!(raw.contains("presentation: default-dark"), "{raw}");
    assert!(raw.contains("icon: Star") && raw.contains("favorite: true"));
    assert!(raw.contains("Typed line."), "the editor was saved first");
    assert_eq!(
        header_presentation(&app, cx).as_deref(),
        Some("default-dark")
    );
    // No manual push and no pause: the deck switched with the pick.
    assert!(
        fragment_template(&slides).ends_with("/presentations/default-dark.css"),
        "{}",
        fragment_template(&slides)
    );

    click_selector(&app, "note-present-template", cx);
    click_selector(&app, "note-present-template-default-light", cx);
    assert!(fragment_template(&slides).ends_with("/presentations/default-light.css"));

    // "Default" removes the field; the deck goes back to the built-in one.
    click_selector(&app, "note-present-template", cx);
    click_selector(&app, "note-present-template-default", cx);
    let raw = std::fs::read_to_string(dir.path().join("a.md")).unwrap();
    assert!(!raw.contains("presentation"), "{raw}");
    assert_eq!(header_presentation(&app, cx), None);
    assert!(fragment_template(&slides).contains("/builtin/"));
}

#[gpui::test]
fn a_missing_template_is_an_extra_checked_row(cx: &mut TestAppContext) {
    let dir = cave_with_templates();
    std::fs::write(
        dir.path().join("talk.md"),
        "---\npresentation: gone\n---\n# Talk\n",
    )
    .unwrap();
    let app = App::with_cave(dir.path(), cx);
    open(&app, "talk", cx);
    app.draw(cx);
    assert_eq!(header_presentation(&app, cx).as_deref(), Some("gone"));
    click_selector(&app, "note-present-template", cx);
    assert!(drawn(&app, "note-present-template-gone", cx));
    let choices = cx.update(|cx| crate::cave_ops::presentation_choices(Some("gone"), cx).unwrap());
    let rows: Vec<(&str, bool, bool)> = choices
        .iter()
        .map(|choice| (choice.label(), choice.current, choice.missing))
        .collect();
    assert_eq!(
        rows,
        [
            ("Default", false, false),
            ("gone", true, true),
            ("default-dark", false, false),
            ("default-light", false, false),
        ]
    );

    // Picking an existing one replaces it; the missing row is gone.
    click_selector(&app, "note-present-template-default-light", cx);
    assert_eq!(
        header_presentation(&app, cx).as_deref(),
        Some("default-light")
    );
    click_selector(&app, "note-present-template", cx);
    assert!(!drawn(&app, "note-present-template-gone", cx));
}

#[gpui::test]
fn a_note_renamed_or_deleted_by_an_agent_tool_closes_its_deck(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    for slug in ["a", "b"] {
        open(&app, slug, cx);
        app.draw(cx);
        click_selector(&app, "note-present", cx);
    }
    assert!(is_presented("a", cx) && is_presented("b", cx));

    // A tool changes the cave through the core and announces only
    // `NotesChanged`.
    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.rename_note("a", "renamed").map(|_| ()))
            .unwrap();
        crate::events::CaveEvents::emit(crate::events::CaveEvent::NotesChanged, cx);
    });
    cx.run_until_parked();
    assert!(!is_presented("a", cx));
    assert!(is_presented("b", cx), "a note that still exists stays");

    cx.update(|cx| {
        Host::core(cx)
            .with_cave(|cave| cave.delete_note("b"))
            .unwrap();
        crate::events::CaveEvents::emit(crate::events::CaveEvent::NotesChanged, cx);
    });
    cx.run_until_parked();
    assert!(!is_presented("b", cx));
}

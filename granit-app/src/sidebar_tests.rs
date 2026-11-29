//! Headless window tests of the sidebar: hiding and showing it, resizing it
//! by its edge, and its note count; of the chat collapsing in a narrow
//! window; and of the empty states: no cave, no note, and panels with
//! nothing to list.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{point, px, AppContext as _, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use granit_core::cave::Cave;
use granit_types::AppConfig;

use crate::config_ops::{ConfigEvent, ConfigEvents};
use crate::explorer::Entry;
use crate::host::Host;
use crate::tests::{fixture_cave, App};
use crate::workspace::{RAIL_WIDTH, SIDEBAR_MIN_WIDTH, TOGGLE_SIDEBAR_KEY};

/// The config the cave has on disk.
fn saved_config(dir: &tempfile::TempDir) -> AppConfig {
    Cave::open(dir.path().to_path_buf())
        .unwrap()
        .load_config()
        .unwrap()
}

fn shown(app: &App, cx: &mut TestAppContext) -> bool {
    cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_shown())
}

fn note_count(app: &App, cx: &mut TestAppContext) -> usize {
    cx.read_entity(&app.workspace, |workspace, _| workspace.note_count())
}

fn press_toggle(app: &App, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(app.window, TOGGLE_SIDEBAR_KEY);
    cx.run_until_parked();
    app.draw(cx);
}

#[gpui::test]
fn the_sidebar_toggles_and_remembers_it_in_the_cave(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    assert!(shown(&app, cx), "a new cave shows the sidebar");
    assert!(saved_config(&dir).sidebar.visible);

    press_toggle(&app, cx);
    assert!(!shown(&app, cx));
    assert!(
        !saved_config(&dir).sidebar.visible,
        "saved in sidebar.visible"
    );

    press_toggle(&app, cx);
    assert!(shown(&app, cx));
    assert!(saved_config(&dir).sidebar.visible);

    // Hiding it with the keyboard in its search box takes the focus back,
    // so the key shows it again.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.focus_search(window, cx))
    })
    .unwrap();
    app.draw(cx);
    press_toggle(&app, cx);
    assert!(!shown(&app, cx));
    press_toggle(&app, cx);
    assert!(
        shown(&app, cx),
        "the key still works once the sidebar is gone"
    );

    // What the header's and the rail's buttons call; the next start keeps
    // it hidden.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_sidebar(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    app.draw(cx);
    assert!(!saved_config(&dir).sidebar.visible);
    let reopened = App::with_cave(dir.path(), cx);
    assert!(!shown(&reopened, cx), "a hidden sidebar stays hidden");
    reopened.draw(cx);
}

fn search_notes(app: &App, cx: &mut TestAppContext) {
    cx.simulate_keystrokes(app.window, crate::workspace::SEARCH_NOTES_KEY);
    cx.run_until_parked();
    app.draw(cx);
}

#[gpui::test]
fn the_search_key_shows_a_hidden_sidebar(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    press_toggle(&app, cx);
    assert!(!shown(&app, cx));

    search_notes(&app, cx);
    assert!(shown(&app, cx), "the search box is drawn to take the keys");
    assert!(saved_config(&dir).sidebar.visible, "and that is remembered");
    assert_eq!(
        cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab()),
        crate::panels::SidebarTab::Search
    );

    // The keyboard is in the search box; the workspace's keys still work.
    press_toggle(&app, cx);
    assert!(!shown(&app, cx));
    press_toggle(&app, cx);
    assert!(shown(&app, cx));
}

#[gpui::test]
fn opening_a_cave_with_a_hidden_sidebar_keeps_the_keys_working(cx: &mut TestAppContext) {
    let hidden = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(hidden.path(), cx);
    app.draw(cx);
    press_toggle(&app, cx);
    assert!(!saved_config(&hidden).sidebar.visible);

    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    app.draw(cx);
    assert!(shown(&app, cx), "the other cave shows its sidebar");

    // With the keyboard in the sidebar's search box, open the cave whose
    // sidebar is hidden.
    search_notes(&app, cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(hidden.path().to_path_buf(), cx)
    });
    app.draw(cx);
    assert!(!shown(&app, cx));
    press_toggle(&app, cx);
    assert!(shown(&app, cx), "the toggle key still works");
}

#[gpui::test]
fn a_hidden_sidebar_stops_its_panel_from_refreshing(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::write(dir.path().join("a.md"), "---\ntags: [one]\n---\n# A\n").unwrap();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.show_tab(crate::panels::SidebarTab::Tags, cx)
    });
    let tags = cx.read_entity(&app.workspace, |workspace, _| workspace.tags().clone());
    let rows = |cx: &mut TestAppContext| cx.read_entity(&tags, |panel, cx| panel.visible_rows(cx));
    assert_eq!(rows(cx), ["one (1)"]);
    app.draw(cx);

    press_toggle(&app, cx);
    std::fs::write(dir.path().join("a.md"), "---\ntags: [two]\n---\n# A\n").unwrap();
    cx.update(|cx| crate::events::CaveEvents::emit(crate::events::CaveEvent::NotesChanged, cx));
    cx.run_until_parked();
    assert_eq!(rows(cx), ["one (1)"], "a hidden panel does not query");

    press_toggle(&app, cx);
    assert_eq!(rows(cx), ["two (1)"], "it reruns when shown again");
}

#[gpui::test]
fn without_a_cave_only_the_rail_is_shown(cx: &mut TestAppContext) {
    let app = App::start(
        crate::host::HostOptions::default(),
        crate::workspace::StartupCave::None,
        cx,
    );
    app.draw(cx);
    assert!(!shown(&app, cx), "the no-cave screen takes its place");
    press_toggle(&app, cx);
    assert!(!shown(&app, cx), "the toggle needs a cave");
    let mut window = VisualTestContext::from_window(app.window, cx);
    assert!(
        window.debug_bounds("rail-tab-notes").is_none(),
        "the rail has no panels to offer"
    );
    assert!(window.debug_bounds("rail-keyboard-shortcuts").is_some());
}

/// Click the rail button `selector`.
fn click_rail(app: &App, selector: &'static str, cx: &mut TestAppContext) {
    let mut window = VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    app.draw(&mut window);
}

#[gpui::test]
fn a_rail_click_shows_a_hidden_sidebar_on_that_panel_and_saves_it(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    let tab = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab())
    };

    // Shown: a click only switches the panel.
    click_rail(&app, "rail-tab-tags", cx);
    assert!(shown(&app, cx));
    assert_eq!(tab(cx), crate::panels::SidebarTab::Tags);

    press_toggle(&app, cx);
    assert!(!shown(&app, cx));
    assert!(!saved_config(&dir).sidebar.visible);

    // Hidden: the rail is still there, and a click brings the sidebar back.
    click_rail(&app, "rail-tab-todos", cx);
    assert!(shown(&app, cx));
    assert_eq!(tab(cx), crate::panels::SidebarTab::Todos);
    assert!(saved_config(&dir).sidebar.visible, "and that is remembered");

    // The search button also puts the keyboard in the search box.
    press_toggle(&app, cx);
    click_rail(&app, "rail-tab-search", cx);
    assert!(shown(&app, cx));
    assert_eq!(tab(cx), crate::panels::SidebarTab::Search);

    // The chat toggle left the rail for the bar above the note.
    let chat = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| workspace.chat_visible())
    };
    let before = chat(cx);
    assert!(VisualTestContext::from_window(app.window, cx)
        .debug_bounds("rail-toggle-chat")
        .is_none());
    click_rail(&app, "note-chat", cx);
    assert_ne!(chat(cx), before);

    // While the settings take the note's place, the rail holds it.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    app.draw(cx);
    assert!(VisualTestContext::from_window(app.window, cx)
        .debug_bounds("note-chat")
        .is_none());
    click_rail(&app, "rail-toggle-chat", cx);
    assert_eq!(chat(cx), before);
}

fn resize(app: &App, width: f32, cx: &mut TestAppContext) {
    VisualTestContext::from_window(app.window, cx).simulate_resize(gpui::size(px(width), px(800.)));
    cx.run_until_parked();
    app.draw(cx);
    cx.run_until_parked();
}

/// Whether the chat is drawn, and whether the note's chat button says so.
fn chat_drawn(app: &App, cx: &mut TestAppContext) -> (bool, bool) {
    cx.read_entity(&app.workspace, |workspace, cx| {
        (
            workspace.chat_shown(cx),
            workspace.note_view().read(cx).chat_shown(),
        )
    })
}

#[gpui::test]
fn a_narrow_window_collapses_the_chat_without_hiding_it(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // The defaults: a 320 px sidebar and a 320 px chat.
    resize(&app, 1200., cx);
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    app.draw(cx);
    cx.run_until_parked();
    assert_eq!(chat_drawn(&app, cx), (true, true));

    // 900 px leaves the note 900 - 48 - 320 - 320 = 212 px: too little.
    resize(&app, 900., cx);
    assert_eq!(chat_drawn(&app, cx), (false, false), "collapsed");
    assert!(shown(&app, cx), "the sidebar stays");
    assert!(
        saved_config(&dir).agent_panel.visible,
        "the setting is kept"
    );

    resize(&app, 1200., cx);
    assert_eq!(chat_drawn(&app, cx), (true, true), "back with room");
}

#[gpui::test]
fn asking_for_a_collapsed_chat_hides_the_sidebar_to_make_room(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    resize(&app, 900., cx);
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    app.draw(cx);
    cx.run_until_parked();
    assert_eq!(
        chat_drawn(&app, cx),
        (false, false),
        "no room beside the sidebar"
    );
    assert!(saved_config(&dir).agent_panel.visible);

    // The toggle again shows it rather than hiding the wanted chat: the
    // sidebar makes room (900 - 48 - 320 = 532 px for the note).
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    app.draw(cx);
    cx.run_until_parked();
    assert_eq!(chat_drawn(&app, cx), (true, true));
    assert!(!shown(&app, cx));
    assert!(
        !saved_config(&dir).sidebar.visible,
        "remembered like a hide"
    );

    // Shown, the toggle hides it as before.
    app.update_workspace(cx, |workspace, cx| workspace.toggle_chat(cx));
    app.draw(cx);
    cx.run_until_parked();
    assert_eq!(chat_drawn(&app, cx), (false, false));
    assert!(!saved_config(&dir).agent_panel.visible);
}

#[gpui::test]
fn dragging_the_edge_resizes_the_sidebar_and_saves_the_width_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    assert_eq!(saved_config(&dir).sidebar.width, 320);
    app.draw(cx);
    let mut window = VisualTestContext::from_window(app.window, cx);
    // The sidebar starts right of the rail, at its default width.
    let edge = px(RAIL_WIDTH + 320.);
    let y = window.update(|window, _| window.viewport_size()).height / 2.;
    let saves = Rc::new(Cell::new(0));
    let _counting = window.update(|_, cx| {
        let saves = saves.clone();
        cx.subscribe(&ConfigEvents::entity(cx), move |_, _: &ConfigEvent, _| {
            saves.set(saves.get() + 1)
        })
    });

    window.simulate_mouse_move(point(edge - px(2.), y), None, Modifiers::default());
    window.simulate_mouse_down(
        point(edge - px(2.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    for x in [edge + px(20.), edge + px(80.)] {
        window.simulate_mouse_move(point(x, y), MouseButton::Left, Modifiers::default());
        app.draw(&mut window);
    }
    let dragging = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| {
            workspace.sidebar_resize().is_dragging()
        })
    };
    assert!(dragging(&mut window));
    assert_eq!(saves.get(), 0, "nothing is saved while dragging");
    assert_eq!(saved_config(&dir).sidebar.width, 320);

    window.simulate_mouse_up(
        point(edge + px(80.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    app.draw(&mut window);
    assert!(!dragging(&mut window));
    assert_eq!(saves.get(), 1, "the width is saved once");
    assert_eq!(saved_config(&dir).sidebar.width, 400);
    assert_eq!(
        window.update(|_, cx| Host::core(cx).lock_config().sidebar.width),
        400
    );

    // A drag past the widest width stops there.
    let edge = px(RAIL_WIDTH + 400.);
    window.simulate_mouse_move(point(edge - px(2.), y), None, Modifiers::default());
    window.simulate_mouse_down(
        point(edge - px(2.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    for x in [edge + px(20.), px(900.)] {
        window.simulate_mouse_move(point(x, y), MouseButton::Left, Modifiers::default());
        app.draw(&mut window);
    }
    window.simulate_mouse_up(point(px(900.), y), MouseButton::Left, Modifiers::default());
    app.draw(&mut window);
    assert_eq!(saved_config(&dir).sidebar.width, 600);

    // A drag past the narrowest width stops there.
    let edge = px(RAIL_WIDTH + 600.);
    window.simulate_mouse_move(point(edge - px(2.), y), None, Modifiers::default());
    window.simulate_mouse_down(
        point(edge - px(2.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    for x in [edge - px(20.), px(RAIL_WIDTH + 10.)] {
        window.simulate_mouse_move(point(x, y), MouseButton::Left, Modifiers::default());
        app.draw(&mut window);
    }
    window.simulate_mouse_up(
        point(px(RAIL_WIDTH + 10.), y),
        MouseButton::Left,
        Modifiers::default(),
    );
    app.draw(&mut window);
    assert_eq!(saved_config(&dir).sidebar.width, SIDEBAR_MIN_WIDTH as u16);
}

#[gpui::test]
fn the_footer_counts_the_notes(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    assert_eq!(note_count(&app, cx), 2, "a and sub/b");

    app.update_explorer(cx, |explorer, window, cx| {
        explorer.new_note(None, window, cx)
    });
    assert_eq!(note_count(&app, cx), 3);
    app.draw(cx);

    app.update_explorer(cx, |explorer, _, cx| {
        explorer.cancel_rename(cx);
        explorer.delete(Entry::Note("untitled".into()), cx);
        explorer.delete(Entry::Folder("sub".into()), cx);
    });
    assert_eq!(note_count(&app, cx), 1);
    app.draw(cx);
}

#[test]
fn the_count_reads_as_the_tauri_app_does() {
    use crate::workspace::note_count_label;
    assert_eq!(note_count_label(0), "0 notes");
    assert_eq!(note_count_label(1), "1 note");
    assert_eq!(note_count_label(2), "2 notes");
}

#[gpui::test]
fn the_welcome_screen_offers_to_open_or_restore_a_cave(cx: &mut TestAppContext) {
    let app = App::start(
        crate::host::HostOptions::default(),
        crate::workspace::StartupCave::None,
        cx,
    );
    app.draw(cx);
    // Opening asks for a folder; nothing is picked here, so nothing opens.
    click_rail(&app, "open-cave-main", cx);
    assert_eq!(cx.update(|cx| Host::cave_path(cx)), None);

    click_rail(&app, "disaster-restore-main", cx);
    assert!(
        cx.read_entity(&app.workspace, |workspace, _| workspace
            .disaster_restore()
            .is_some()),
        "the restore view took the welcome's place"
    );
}

#[gpui::test]
fn the_no_note_screen_leads_to_a_note(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.draw(cx);
    assert_eq!(app.active_note(cx), None);

    click_rail(&app, "empty-search", cx);
    assert_eq!(
        cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab()),
        crate::panels::SidebarTab::Search
    );

    click_rail(&app, "empty-daily-note", cx);
    assert_eq!(
        app.active_note(cx),
        Some(granit_core::calendar::today_slug()),
        "today's daily note was created and opened"
    );

    app.update_workspace(cx, |workspace, cx| workspace.open_note(None, cx));
    app.draw(cx);
    let notes = note_count(&app, cx);
    click_rail(&app, "empty-new-note", cx);
    assert_eq!(note_count(&app, cx), notes + 1, "a note was created");
    assert!(app.active_note(cx).is_some(), "and opened");
    assert_eq!(
        cx.read_entity(&app.workspace, |workspace, _| workspace.sidebar_tab()),
        crate::panels::SidebarTab::Notes,
        "in the explorer, where it is named"
    );
}

#[gpui::test]
fn every_panel_of_an_empty_cave_draws_its_empty_line(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let app = App::with_cave(dir.path(), cx);
    assert_eq!(note_count(&app, cx), 0);
    let empty_line = |cx: &mut TestAppContext| {
        VisualTestContext::from_window(app.window, cx)
            .debug_bounds(crate::panels::EMPTY_SELECTOR)
            .is_some()
    };
    for tab in crate::panels::SidebarTab::ALL {
        app.update_workspace(cx, |workspace, cx| workspace.show_tab(tab, cx));
        cx.run_until_parked();
        app.draw(cx);
        assert!(empty_line(cx), "{tab:?} says what it would list");
    }

    // A cave with notes lists them instead.
    let full = fixture_cave();
    let app = App::with_cave(full.path(), cx);
    app.draw(cx);
    assert!(VisualTestContext::from_window(app.window, cx)
        .debug_bounds(crate::panels::EMPTY_SELECTOR)
        .is_none());
}

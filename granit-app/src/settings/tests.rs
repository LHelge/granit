//! Headless window tests of the settings view and of applying settings live.

use gpui::{AppContext as _, Entity, Focusable as _, TestAppContext};
use gpui_kit::component::ActiveTheme as _;
use granit_types::{Accent, DarkFlavour, ProviderConfig, ProviderEntry, ThemeChoice};

use super::fields::probe;
use super::SettingsView;
use crate::config_ops;
use crate::host::Host;
use crate::tests::{fixture_cave, App};

/// Change the config as a settings field does, and let effects settle.
fn update(cx: &mut TestAppContext, f: impl FnOnce(&mut granit_types::AppConfig)) {
    cx.update(|cx| config_ops::update_config(cx, f)).unwrap();
    cx.run_until_parked();
}

/// Open the settings with page `page` shown, and draw them.
fn open_settings(app: &App, page: usize, cx: &mut TestAppContext) -> Entity<SettingsView> {
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    let view = cx
        .read_entity(&app.workspace, |workspace, _| workspace.settings().cloned())
        .expect("the settings are open");
    view.update(cx, |view, cx| view.show_page(page, cx));
    cx.run_until_parked();
    app.draw(cx);
    view
}

fn saved_config(dir: &tempfile::TempDir) -> String {
    std::fs::read_to_string(dir.path().join(".granit/config.yml")).unwrap()
}

#[gpui::test]
fn a_theme_change_rethemes_the_editor(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    let view = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
    let styled = |cx: &mut TestAppContext| {
        cx.read_entity(&view, |view, cx| {
            (
                cx.theme().is_dark(),
                view.highlight_theme_name(),
                cx.theme().highlight_theme.name.clone(),
            )
        })
    };

    update(cx, |config| config.set_theme_choice(ThemeChoice::Dark));
    let (dark, dark_editor, dark_theme) = styled(cx);
    assert!(dark, "the app is dark");
    assert_eq!(dark_editor, dark_theme, "the editor follows");

    update(cx, |config| config.set_theme_choice(ThemeChoice::Light));
    let (dark, light_editor, light_theme) = styled(cx);
    assert!(!dark, "the app is light");
    assert_eq!(light_editor, light_theme, "the editor follows");
    assert_ne!(light_editor, dark_editor);
    assert!(saved_config(&dir).contains("theme: light"));
    app.draw(cx);
}

#[gpui::test]
fn picking_a_dark_flavour_rethemes_at_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx)
    });
    let view = cx.read_entity(&app.workspace, |workspace, _| workspace.note_view().clone());
    let styled = |cx: &mut TestAppContext| {
        cx.read_entity(&view, |view, cx| {
            (
                cx.theme().background,
                view.highlight_theme_name(),
                cx.theme().highlight_theme.name.clone(),
            )
        })
    };
    update(cx, |config| config.set_theme_choice(ThemeChoice::Dark));
    let (frappe, _, _) = styled(cx);
    assert_eq!(frappe, gpui::rgb(0x303446).into(), "Frappé by default");

    update(cx, |config| config.dark_flavour = DarkFlavour::Mocha);
    let (mocha, editor, theme) = styled(cx);
    assert!(cx.update(|cx| cx.theme().is_dark()));
    assert_eq!(mocha, gpui::rgb(0x1e1e2e).into(), "Mocha's base");
    assert_eq!(editor, theme, "the editor follows");
    assert!(saved_config(&dir).contains("dark_flavour: mocha"));

    // While light, a flavour is saved but nothing visible changes.
    update(cx, |config| config.set_theme_choice(ThemeChoice::Light));
    let (light, _, _) = styled(cx);
    update(cx, |config| config.dark_flavour = DarkFlavour::Macchiato);
    assert_eq!(styled(cx).0, light);
    assert!(saved_config(&dir).contains("dark_flavour: macchiato"));

    // The flavour is kept for the next time the mode is dark.
    update(cx, |config| config.set_theme_choice(ThemeChoice::Dark));
    assert_eq!(styled(cx).0, gpui::rgb(0x24273a).into(), "Macchiato's base");
    open_settings(&app, 0, cx);
}

/// Click the element with the debug selector `selector`, then redraw.
fn click(app: &App, selector: &'static str, cx: &mut TestAppContext) {
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), gpui::Modifiers::default());
    window.run_until_parked();
    app.draw(&mut window);
}

#[gpui::test]
fn the_mode_segments_cards_and_swatches_change_the_theme_at_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open_settings(&app, 0, cx);
    let config = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            let core = Host::core(cx);
            let config = core.lock_config();
            (config.theme_choice(), config.dark_flavour, config.accent)
        })
    };
    let theme =
        |cx: &mut TestAppContext| cx.update(|cx| (cx.theme().background, cx.theme().primary));

    click(&app, "theme-mode-dark", cx);
    assert_eq!(config(cx).0, ThemeChoice::Dark);
    assert_eq!(theme(cx).0, gpui::rgb(0x303446).into(), "Frappé's base");

    // A dark card picks the dark flavour.
    click(&app, "flavour-card-mocha", cx);
    assert_eq!(config(cx).1, DarkFlavour::Mocha);
    assert_eq!(theme(cx).0, gpui::rgb(0x1e1e2e).into(), "Mocha's base");
    assert!(saved_config(&dir).contains("dark_flavour: mocha"));

    // Latte is the light flavour, not a choice: a click changes nothing.
    click(&app, "flavour-card-latte", cx);
    assert_eq!(
        config(cx),
        (ThemeChoice::Dark, DarkFlavour::Mocha, Accent::Mauve)
    );

    click(&app, "accent-swatch-blue", cx);
    assert_eq!(config(cx).2, Accent::Blue);
    assert_eq!(theme(cx).1, gpui::rgb(0x89b4fa).into(), "Mocha's blue");
    assert!(saved_config(&dir).contains("accent: blue"));

    // The clicked swatch has the keyboard: Enter and Space pick it again.
    for key in ["enter", "space"] {
        update(cx, |config| config.accent = Accent::Mauve);
        app.draw(cx);
        cx.simulate_keystrokes(app.window, key);
        cx.run_until_parked();
        assert_eq!(
            config(cx).2,
            Accent::Blue,
            "{key} activates the focused swatch"
        );
    }

    click(&app, "theme-mode-light", cx);
    assert_eq!(config(cx).0, ThemeChoice::Light);
    assert_eq!(theme(cx).0, gpui::rgb(0xeff1f5).into(), "Latte's base");
    assert_eq!(theme(cx).1, gpui::rgb(0x1e66f5).into(), "Latte's blue");
}

#[test]
fn a_flavours_miniature_colours_come_from_its_own_theme() {
    use crate::theme::Flavour;
    let mocha = Flavour::Dark(DarkFlavour::Mocha).colors();
    assert_eq!(mocha.base, gpui::rgb(0x1e1e2e).into());
    assert_eq!(mocha.mantle, gpui::rgb(0x181825).into());
    assert_eq!(mocha.line, gpui::rgb(0x313244).into());
    assert_eq!(mocha.text, gpui::rgb(0xcdd6f4).into());
    let latte = Flavour::Latte.colors();
    assert_eq!(latte.base, gpui::rgb(0xeff1f5).into());
    assert_eq!(latte.text, gpui::rgb(0x4c4f69).into());
}

#[gpui::test]
fn picking_an_accent_rethemes_light_and_dark_at_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let primary = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().primary);

    update(cx, |config| config.set_theme_choice(ThemeChoice::Light));
    assert_eq!(primary(cx), gpui::rgb(0x8839ef).into(), "Latte's mauve");

    update(cx, |config| config.accent = Accent::Blue);
    assert_eq!(primary(cx), gpui::rgb(0x1e66f5).into(), "Latte's blue");
    assert_eq!(cx.update(|cx| cx.theme().link), primary(cx));
    assert!(saved_config(&dir).contains("accent: blue"));

    // The dark theme was given the accent too.
    update(cx, |config| config.set_theme_choice(ThemeChoice::Dark));
    assert_eq!(primary(cx), gpui::rgb(0x8caaee).into(), "Frappé's blue");
    update(cx, |config| config.dark_flavour = DarkFlavour::Mocha);
    assert_eq!(primary(cx), gpui::rgb(0x89b4fa).into(), "Mocha's blue");

    update(cx, |config| config.accent = Accent::Green);
    assert_eq!(primary(cx), gpui::rgb(0xa6e3a1).into(), "Mocha's green");
    open_settings(&app, 0, cx);
}

#[gpui::test]
fn a_daisyui_theme_in_the_cave_opens_as_its_catppuccin_flavour(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    std::fs::create_dir_all(dir.path().join(".granit")).unwrap();
    std::fs::write(dir.path().join(".granit/config.yml"), "theme: dracula\n").unwrap();

    let app = App::with_cave(dir.path(), cx);

    assert!(cx.update(|cx| cx.theme().is_dark()), "dracula is dark");
    assert_eq!(
        saved_config(&dir),
        "theme: dracula\n",
        "reading the theme rewrites nothing"
    );

    // Opening the settings and drawing them changes nothing either.
    open_settings(&app, 0, cx);
    assert_eq!(saved_config(&dir), "theme: dracula\n");
}

#[gpui::test]
fn the_settings_key_opens_and_closes_the_settings(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let is_open = |cx: &mut TestAppContext| {
        cx.read_entity(&app.workspace, |workspace, _| {
            workspace.settings().is_some()
        })
    };

    cx.simulate_keystrokes(app.window, crate::workspace::TOGGLE_SETTINGS_KEY);
    cx.run_until_parked();
    assert!(is_open(cx), "the key opens the settings");
    app.draw(cx);

    cx.simulate_keystrokes(app.window, crate::workspace::TOGGLE_SETTINGS_KEY);
    cx.run_until_parked();
    assert!(!is_open(cx), "the key closes them again");

    // Opening a note from the explorer closes them too.
    open_settings(&app, 0, cx);
    app.update_explorer(cx, |explorer, _, cx| explorer.select_row(2, cx));
    assert!(!is_open(cx));
    assert_eq!(app.active_note(cx).as_deref(), Some("a"));
}

#[gpui::test]
fn every_page_draws_its_own_fields(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // A field only its page draws; the Backup page has none of these.
    let marks = [
        Some("flavour-card-latte"),
        Some("images-folder"),
        Some("brain-folder"),
        Some("provider-0-type"),
        None,
    ];
    for (page, mark) in marks.into_iter().enumerate() {
        let view = open_settings(&app, page, cx);
        assert_eq!(cx.read_entity(&view, |view, _| view.error().cloned()), None);
        let mut window = gpui::VisualTestContext::from_window(app.window, cx);
        for other in marks.into_iter().flatten() {
            assert_eq!(
                window.debug_bounds(other).is_some(),
                Some(other) == mark,
                "page {page}: {other}"
            );
        }
        cx.update_window(app.window, |_, window, cx| {
            app.workspace
                .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
        })
        .unwrap();
        cx.run_until_parked();
        app.draw(cx);
    }
}

#[gpui::test]
fn api_keys_are_masked_and_saved_without_active_cave(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    update(cx, |config| {
        config.agent.providers.push(ProviderEntry {
            name: None,
            provider: ProviderConfig::Anthropic {
                api_key: "sk-old".to_string().into(),
            },
        })
    });

    // The Providers page.
    open_settings(&app, 3, cx);

    let key = probe::input("provider-1-api-key").expect("the API key field is drawn");
    assert!(cx.read_entity(&key, |input, _| input.presentation().is_masked()));
    assert_eq!(cx.read_entity(&key, |input, _| input.value()), "sk-old");
    let name = probe::input("provider-1-name").expect("the name field is drawn");
    assert!(!cx.read_entity(&name, |input, _| input.presentation().is_masked()));

    // Typing a key saves it to the cave once typing pauses.
    type_into(&app, &key, &["s", "sk", "sk-new"], cx);
    let provider = cx.update(|cx| Host::core(cx).lock_config().agent.providers[1].clone());
    assert_eq!(
        provider.provider.api_key().map(|key| key.expose()),
        Some("sk-new")
    );
    assert!(
        saved_config(&dir).contains("api_key: sk-old"),
        "not saved yet"
    );

    pause(cx);
    let yaml = saved_config(&dir);
    assert!(yaml.contains("api_key: sk-new"), "{yaml}");
    assert!(!yaml.contains("active_cave"), "{yaml}");
    app.draw(cx);
}

#[test]
fn the_type_picker_offers_seven_provider_types() {
    let labels: Vec<String> = super::agent::provider_types()
        .into_iter()
        .map(|(_, label)| label.to_string())
        .collect();
    assert_eq!(
        labels,
        [
            "Ollama",
            "Anthropic",
            "OpenAI",
            "Gemini",
            "Mistral",
            "OpenRouter",
            "OpenAI-compatible"
        ]
    );
}

/// The type picker is drawn with the type's icon, and a row of its menu
/// (icon and label) changes the type.
#[gpui::test]
fn the_type_picker_shows_icons_and_picks_a_type(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // The Providers page, with the default Ollama provider.
    open_settings(&app, 3, cx);
    click(&app, "provider-0-type", cx);
    for (kind, _) in ProviderConfig::TYPES {
        let selector: &'static str = format!("provider-type-{kind}").leak();
        let mut window = gpui::VisualTestContext::from_window(app.window, cx);
        assert!(
            window.debug_bounds(selector).is_some(),
            "{kind} is in the menu"
        );
    }
    click(&app, "provider-type-gemini", cx);
    let provider = cx.update(|cx| Host::core(cx).lock_config().agent.providers[0].clone());
    assert_eq!(provider.provider.provider_type(), "gemini");
    assert!(saved_config(&dir).contains("provider: gemini"));
    app.draw(cx);
}

#[gpui::test]
fn a_hosted_provider_has_a_masked_api_key_and_no_base_url(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    update(cx, |config| config.agent.add_provider());
    // Only the page's visible groups are drawn, so the one provider below
    // the default Ollama takes each type in turn.
    for kind in ["openai-api", "gemini", "openrouter"] {
        update(cx, |config| config.agent.set_provider_type(1, kind));

        // The Providers page.
        open_settings(&app, 3, cx);
        let key = probe::input("provider-1-api-key")
            .unwrap_or_else(|| panic!("{kind}: the API key field is drawn"));
        assert!(cx.read_entity(&key, |input, _| input.presentation().is_masked()));
        assert!(
            probe::input("provider-1-base-url").is_none(),
            "{kind} has no base URL"
        );

        // A typed key is saved under the provider's own tag.
        let typed = format!("key-for-{kind}");
        type_into(&app, &key, &[&typed], cx);
        pause(cx);
        let yaml = saved_config(&dir);
        assert!(
            yaml.contains(&format!("- provider: {kind}\n      api_key: {typed}")),
            "{yaml}"
        );

        // Close the settings again.
        cx.update_window(app.window, |_, window, cx| {
            app.workspace
                .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }
    app.draw(cx);
}

/// Replace the text of `input` with each of `texts` in turn, as typing does.
fn type_into(
    app: &App,
    input: &Entity<gpui_kit::component::input::InputState>,
    texts: &[&str],
    cx: &mut TestAppContext,
) {
    for text in texts {
        cx.update_window(app.window, |_, window, cx| {
            input.update(cx, |input, cx| input.replace_all(*text, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }
}

/// Let the typing pause long enough for deferred edits to commit.
fn pause(cx: &mut TestAppContext) {
    cx.executor().advance_clock(config_ops::COMMIT_DELAY * 2);
    cx.run_until_parked();
}

fn agent_generation(cx: &mut TestAppContext) -> u64 {
    cx.update(|cx| Host::core(cx).agent_generation())
}

#[gpui::test]
fn typing_in_an_agent_field_resets_the_agent_once(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open_settings(&app, 3, cx);
    let name = probe::input("provider-0-name").expect("the name field is drawn");
    let generation = agent_generation(cx);

    type_into(&app, &name, &["L", "Lo", "Loc", "Local"], cx);
    assert_eq!(agent_generation(cx), generation, "no reset while typing");

    pause(cx);
    assert_eq!(
        agent_generation(cx),
        generation + 1,
        "one reset for the edit"
    );
    assert!(saved_config(&dir).contains("name: Local"));

    // A switch still applies at once.
    update(cx, |config| config.agent.rag.enabled = false);
    assert_eq!(agent_generation(cx), generation + 2);
}

#[gpui::test]
fn closing_the_settings_commits_a_pending_edit(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open_settings(&app, 3, cx);
    let name = probe::input("provider-0-name").expect("the name field is drawn");
    type_into(&app, &name, &["Box"], cx);

    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    cx.run_until_parked();

    assert!(saved_config(&dir).contains("name: Box"));
}

/// Makes a directory of the cave read-only while alive, so the files in it
/// cannot be written (they are replaced atomically, through a file beside
/// them): `.granit` for `config.yml`, `.granit/agent` for the system prompt.
#[cfg(unix)]
struct ReadOnlyConfig(std::path::PathBuf);

#[cfg(unix)]
impl ReadOnlyConfig {
    fn new(dir: &tempfile::TempDir) -> Self {
        Self::dir(dir, ".granit")
    }

    fn dir(dir: &tempfile::TempDir, relative: &str) -> Self {
        let path = dir.path().join(relative);
        Self::set_mode(&path, 0o555);
        Self(path)
    }

    fn set_mode(path: &std::path::Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyConfig {
    fn drop(&mut self) {
        Self::set_mode(&self.0, 0o755);
    }
}

#[cfg(unix)]
#[gpui::test]
fn a_failed_save_refuses_a_cave_switch_and_keeps_the_edit(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 3, cx);
    let name = probe::input("provider-0-name").expect("the name field is drawn");
    let generation = agent_generation(cx);

    let read_only = ReadOnlyConfig::new(&dir);
    type_into(&app, &name, &["Box"], cx);
    pause(cx);
    assert!(
        cx.read_entity(&view, |view, _| view.error().is_some()),
        "the failed save is shown"
    );
    assert!(!saved_config(&dir).contains("name: Box"));
    assert_eq!(agent_generation(cx), generation, "nothing was applied");
    assert!(
        cx.update(|cx| config_ops::has_unsaved(cx)),
        "the edit is kept"
    );

    // Another cave does not open while the edit cannot be saved.
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(dir.path().to_path_buf())
    );
    let failure = cx.read_entity(&app.workspace, |workspace, _| workspace.failure());
    assert!(
        failure.is_some_and(|message| message.contains("settings could not be saved")),
        "the refusal says why"
    );
    assert!(
        cx.read_entity(&app.workspace, |workspace, _| workspace
            .settings()
            .is_some()),
        "the settings stay open"
    );

    // Closing the settings keeps the edit pending too: the switch still refuses.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(dir.path().to_path_buf())
    );

    // Once the config can be written, the next save writes the edit and,
    // as it changed the agent config, resets the agent.
    drop(read_only);
    update(cx, |config| config.daily_note_folder = "Journal".into());
    let yaml = saved_config(&dir);
    assert!(yaml.contains("name: Box"), "{yaml}");
    assert!(yaml.contains("Journal"), "{yaml}");
    assert_eq!(agent_generation(cx), generation + 1);

    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(other.path().to_path_buf())
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_system_prompt_that_cannot_be_written_outlives_the_settings(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let other = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 2, cx);
    let generation = agent_generation(cx);
    let prompt_path = dir.path().join(".granit/agent/system.md");
    let original = std::fs::read_to_string(&prompt_path).unwrap();

    let read_only = ReadOnlyConfig::dir(&dir, ".granit/agent");
    let prompt = cx.read_entity(&view, |view, _| view.prompt().clone());
    cx.update_window(app.window, |_, window, cx| {
        prompt.update(cx, |prompt, cx| prompt.replace_all("Be brief.", window, cx))
    })
    .unwrap();
    cx.run_until_parked();

    // Closed before the typing pause: the write fails, and the view is gone.
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.read_entity(&app.workspace, |workspace, _| workspace
        .settings()
        .is_none()));
    assert_eq!(std::fs::read_to_string(&prompt_path).unwrap(), original);
    assert!(
        cx.update(|cx| config_ops::has_unsaved(cx)),
        "the prompt is kept"
    );

    // Another cave does not open while it cannot be written.
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(dir.path().to_path_buf())
    );
    let failure = cx.read_entity(&app.workspace, |workspace, _| workspace.failure());
    assert!(failure.is_some_and(|message| message.contains("settings could not be saved")));
    assert_eq!(agent_generation(cx), generation);

    // Reopened settings show the pending prompt, not the file, and say it
    // is not saved; closing them untouched keeps it pending.
    let shown_prompt = |cx: &mut TestAppContext| {
        let view = open_settings(&app, 2, cx);
        let prompt = cx.read_entity(&view, |view, _| view.prompt().clone());
        let text = cx.read_entity(&prompt, |prompt, _| prompt.value().to_string());
        let error = cx.read_entity(&view, |view, _| view.error().is_some());
        (prompt, text, error)
    };
    let close_settings = |cx: &mut TestAppContext| {
        cx.update_window(app.window, |_, window, cx| {
            app.workspace
                .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    };
    let (_, text, error) = shown_prompt(cx);
    assert_eq!(text, "Be brief.");
    assert!(error, "the failed write is shown again");
    close_settings(cx);
    assert!(cx.update(|cx| config_ops::has_unsaved(cx)));

    // Editing the shown prompt replaces the pending one.
    let (prompt, text, _) = shown_prompt(cx);
    assert_eq!(text, "Be brief.", "still pending after an untouched close");
    cx.update_window(app.window, |_, window, cx| {
        prompt.update(cx, |prompt, cx| {
            prompt.replace_all("Be briefer.", window, cx)
        })
    })
    .unwrap();
    cx.run_until_parked();
    close_settings(cx);
    assert_eq!(std::fs::read_to_string(&prompt_path).unwrap(), original);

    // Once it can be, the switch writes it (resetting the agent) and opens.
    drop(read_only);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_cave(other.path().to_path_buf(), cx)
    });
    assert_eq!(
        std::fs::read_to_string(&prompt_path).unwrap(),
        "Be briefer."
    );
    assert_eq!(
        cx.update(|cx| Host::cave_path(cx)),
        Some(other.path().to_path_buf())
    );
    assert!(!cx.update(|cx| config_ops::has_unsaved(cx)));
}

#[cfg(unix)]
#[gpui::test]
fn a_successful_write_keeps_a_pending_failure_shown(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 3, cx);
    let name = probe::input("provider-0-name").expect("the name field is drawn");

    let _read_only = ReadOnlyConfig::new(&dir);
    type_into(&app, &name, &["Box"], cx);
    pause(cx);
    assert!(cx.read_entity(&view, |view, _| view.error().is_some()));

    // The system prompt lives in `.granit/agent/`, which is still writable.
    let prompt = cx.read_entity(&view, |view, _| view.prompt().clone());
    cx.update_window(app.window, |_, window, cx| {
        prompt.update(cx, |prompt, cx| prompt.replace_all("Be brief.", window, cx))
    })
    .unwrap();
    pause(cx);
    assert_eq!(
        std::fs::read_to_string(dir.path().join(".granit/agent/system.md")).unwrap(),
        "Be brief."
    );
    assert!(
        cx.read_entity(&view, |view, _| view.error().is_some()),
        "the unsaved name is still reported"
    );
}

#[cfg(unix)]
#[gpui::test]
fn a_successful_deferred_save_clears_a_stale_error(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 3, cx);
    let name = probe::input("provider-0-name").expect("the name field is drawn");

    let read_only = ReadOnlyConfig::new(&dir);
    type_into(&app, &name, &["Box"], cx);
    pause(cx);
    assert!(cx.read_entity(&view, |view, _| view.error().is_some()));

    // Writable again: the next typing pause saves, and the error goes.
    drop(read_only);
    type_into(&app, &name, &["Boxes"], cx);
    pause(cx);
    assert!(saved_config(&dir).contains("name: Boxes"));
    assert!(
        cx.read_entity(&view, |view, _| view.error().is_none()),
        "the stale error is cleared"
    );
}

#[gpui::test]
fn number_fields_commit_on_enter_and_blur(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open_settings(&app, 2, cx);
    let field = probe::input("max-history").expect("the max history field is drawn");
    let generation = agent_generation(cx);

    // Focus events reach only an active window.
    cx.update_window(app.window, |_, window, cx| {
        window.activate_window();
        field.update(cx, |input, cx| input.focus(window, cx))
    })
    .unwrap();
    app.draw(cx);
    type_into(&app, &field, &["4", "42"], cx);
    assert_eq!(
        cx.update(|cx| Host::core(cx).lock_config().agent.max_history),
        42
    );
    assert!(
        !saved_config(&dir).contains("max_history: 42"),
        "not saved yet"
    );

    // Enter commits at once, without the typing pause.
    cx.simulate_keystrokes(app.window, "enter");
    cx.run_until_parked();
    assert!(saved_config(&dir).contains("max_history: 42"));
    assert_eq!(agent_generation(cx), generation + 1);

    // So does leaving the field.
    type_into(&app, &field, &["43"], cx);
    cx.update_window(app.window, |_, window, cx| {
        app.workspace.update(cx, |workspace, cx| {
            window.focus(&workspace.focus_handle(cx), cx)
        })
    })
    .unwrap();
    app.draw(cx);
    cx.run_until_parked();
    assert!(saved_config(&dir).contains("max_history: 43"));
    assert_eq!(agent_generation(cx), generation + 2);
}

#[gpui::test]
fn the_rag_context_limits_are_typed_fields_that_reset_the_agent(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // Tall enough for the RAG group under the system prompt: the page only
    // keeps the state of the groups it draws.
    gpui::VisualTestContext::from_window(app.window, cx)
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
    open_settings(&app, 2, cx);
    let score = probe::input("rag-min-score").expect("the minimum score field is drawn");
    let chars = probe::input("rag-max-context-chars").expect("the context cap field is drawn");
    let rag =
        |cx: &mut TestAppContext| cx.update(|cx| Host::core(cx).lock_config().agent.rag.clone());
    let value = |input: &Entity<gpui_kit::component::input::InputState>,
                 cx: &mut TestAppContext| {
        cx.read_entity(input, |input, _| input.value().to_string())
    };
    assert_eq!(value(&score, cx), "0.30", "two decimals");
    assert_eq!(value(&chars, cx), "6000");
    let generation = agent_generation(cx);

    // Rounded to two decimals and clamped to 0–1.
    type_into(&app, &score, &["0.", "0.4", "0.456"], cx);
    assert_eq!(rag(cx).min_score, 0.46);
    type_into(&app, &score, &["3"], cx);
    assert_eq!(rag(cx).min_score, 1.0);
    type_into(&app, &score, &["0.35"], cx);
    type_into(&app, &chars, &["100000"], cx);
    assert_eq!(rag(cx).max_context_chars, 50_000);
    type_into(&app, &chars, &["2500"], cx);
    assert_eq!(agent_generation(cx), generation, "not saved while typing");

    pause(cx);
    let saved = saved_config(&dir);
    assert!(saved.contains("min_score: 0.35"), "{saved}");
    assert!(saved.contains("max_context_chars: 2500"), "{saved}");
    assert_eq!(
        agent_generation(cx),
        generation + 1,
        "one reset for the edits"
    );
}

/// The brain folder picker offers "None" and the cave's folders, checks the
/// configured one in any spelling, and keeps one that does not exist.
#[test]
fn the_brain_folder_choices_are_none_and_the_folders() {
    let folders = || vec!["Brain".to_string(), "Brain/old".to_string()];
    let choices = |stored: Option<&str>| {
        let mut config = granit_types::AppConfig::default();
        config.agent.brain_folder = stored.map(str::to_string);
        let choices = super::agent::brain_folder_choices(folders(), &config);
        let values: Vec<String> = choices
            .options
            .iter()
            .map(|(value, _)| value.to_string())
            .collect();
        (values, choices.selected.to_string())
    };
    assert_eq!(
        choices(None),
        (
            vec!["".into(), "Brain".into(), "Brain/old".into()],
            "".into()
        )
    );
    assert_eq!(choices(Some(" ")).1, "", "a blank setting is none");
    assert_eq!(
        choices(Some("./brain/")),
        (
            vec!["".into(), "Brain".into(), "Brain/old".into()],
            "Brain".into()
        ),
        "the listed folder is checked"
    );
    assert_eq!(
        choices(Some("Gone/")),
        (
            vec!["".into(), "Gone".into(), "Brain".into(), "Brain/old".into()],
            "Gone".into()
        ),
        "a missing folder stays selectable"
    );
}

#[gpui::test]
fn the_brain_folder_picker_writes_the_config(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // Tall enough that the picker is not under the page's fold, where a
    // click does not reach it.
    gpui::VisualTestContext::from_window(app.window, cx)
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
    open_settings(&app, 2, cx);
    let brain = |cx: &mut TestAppContext| {
        cx.update(|cx| Host::core(cx).lock_config().agent.brain_folder.clone())
    };
    assert_eq!(brain(cx), None);
    assert!(!saved_config(&dir).contains("brain_folder"));
    let generation = agent_generation(cx);

    // The menu lists none and the fixture's folders; a pick saves at once.
    click(&app, "brain-folder", cx);
    for selector in ["brain-folder-none", "brain-folder-sub"] {
        let mut window = gpui::VisualTestContext::from_window(app.window, cx);
        assert!(window.debug_bounds(selector).is_some(), "{selector}");
    }
    click(&app, "brain-folder-empty", cx);
    assert_eq!(brain(cx).as_deref(), Some("empty"));
    assert!(saved_config(&dir).contains("brain_folder: empty"));
    assert_eq!(agent_generation(cx), generation + 1, "the agent is reset");

    // A typed spelling of a listed folder is kept when that folder is picked.
    update(cx, |config| {
        config.agent.brain_folder = Some("./Sub/".into())
    });
    click(&app, "brain-folder", cx);
    click(&app, "brain-folder-sub", cx);
    assert_eq!(brain(cx).as_deref(), Some("./Sub/"));

    // None unsets it.
    click(&app, "brain-folder", cx);
    click(&app, "brain-folder-none", cx);
    assert_eq!(brain(cx), None);
    assert!(!saved_config(&dir).contains("brain_folder"));
}

#[gpui::test]
fn the_pickers_follow_new_folders_and_templates_once_read(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 1, cx);
    let lists = |cx: &mut TestAppContext| cx.read_entity(&view, |view, _| view.cave_lists());
    let (folders, templates) = lists(cx);
    assert_eq!(folders, ["empty", "sub"]);
    assert!(templates.is_empty(), "{templates:?}");

    // Each change emits a cave event; the lists are reread off the UI
    // thread, so they change only once that read lands.
    let (folder, template) = cx.update(|cx| {
        let folder = crate::cave_ops::create_folder(None, cx).unwrap();
        let template = crate::cave_ops::create_template(cx).unwrap();
        (folder, template.slug)
    });
    assert_eq!(
        lists(cx).0,
        ["empty", "sub"],
        "not read on the event's thread"
    );
    cx.run_until_parked();
    let (folders, templates) = lists(cx);
    assert!(folders.contains(&folder), "{folders:?}");
    assert_eq!(templates, [template]);
    app.draw(cx);
}

/// The images folder picker offers "None" and the cave's folders, checks
/// the configured one in any spelling, and keeps one that does not exist.
#[test]
fn the_images_folder_choices_are_none_and_the_folders() {
    let folders = || vec!["Images".to_string(), "Images/old".to_string()];
    let choices = |stored: Option<&str>| {
        let config = granit_types::AppConfig {
            images_folder: stored.map(str::to_string),
            ..granit_types::AppConfig::default()
        };
        let choices = super::notes::images_folder_choices(folders(), &config);
        let values: Vec<String> = choices
            .options
            .iter()
            .map(|(value, _)| value.to_string())
            .collect();
        (values, choices.selected.to_string())
    };
    assert_eq!(
        choices(None),
        (
            vec!["".into(), "Images".into(), "Images/old".into()],
            "".into()
        )
    );
    assert_eq!(choices(Some(" / ")).1, "", "a blank setting is none");
    assert_eq!(choices(Some("./images/")).1, "Images", "listed: checked");
    assert_eq!(
        choices(Some("New/")),
        (
            vec![
                "".into(),
                "New".into(),
                "Images".into(),
                "Images/old".into()
            ],
            "New".into()
        ),
        "a folder that does not exist yet stays selectable"
    );
}

#[gpui::test]
fn the_images_folder_picker_writes_the_config(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    gpui::VisualTestContext::from_window(app.window, cx)
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(2400.)));
    open_settings(&app, 1, cx);
    let images = |cx: &mut TestAppContext| {
        cx.update(|cx| Host::core(cx).lock_config().images_folder.clone())
    };
    assert_eq!(images(cx), None);
    assert!(!saved_config(&dir).contains("images_folder"));
    let generation = agent_generation(cx);

    // The menu lists none and the fixture's folders; a pick saves at once
    // and leaves the agent alone.
    click(&app, "images-folder", cx);
    for selector in ["images-folder-none", "images-folder-sub"] {
        let mut window = gpui::VisualTestContext::from_window(app.window, cx);
        assert!(window.debug_bounds(selector).is_some(), "{selector}");
    }
    click(&app, "images-folder-empty", cx);
    assert_eq!(images(cx).as_deref(), Some("empty"));
    assert!(saved_config(&dir).contains("images_folder: empty"));
    assert_eq!(agent_generation(cx), generation, "the agent is not reset");

    // A typed spelling of a listed folder is kept when that folder is picked.
    update(cx, |config| config.images_folder = Some("./Sub/".into()));
    click(&app, "images-folder", cx);
    click(&app, "images-folder-sub", cx);
    assert_eq!(images(cx).as_deref(), Some("./Sub/"));

    // None unsets it.
    click(&app, "images-folder", cx);
    click(&app, "images-folder-none", cx);
    assert_eq!(images(cx), None);
    assert!(!saved_config(&dir).contains("images_folder"));
    assert_eq!(agent_generation(cx), generation, "the agent is not reset");
}

#[gpui::test]
fn the_agent_page_no_longer_offers_the_reasoning_effort(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    open_settings(&app, 2, cx);
    let mut window = gpui::VisualTestContext::from_window(app.window, cx);
    // The page is drawn (the brain folder beside where the effort was is
    // there), but the effort is picked in the chat's composer now.
    assert!(window.debug_bounds("brain-folder").is_some());
    for selector in [
        "reasoning-auto",
        "reasoning-off",
        "reasoning-low",
        "reasoning-medium",
        "reasoning-high",
    ] {
        assert!(window.debug_bounds(selector).is_none(), "{selector}");
    }
}

#[gpui::test]
fn editing_the_system_prompt_writes_it_once_and_resets_the_agent(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let view = open_settings(&app, 2, cx);
    let generation = agent_generation(cx);

    let prompt = cx.read_entity(&view, |view, _| view.prompt().clone());
    for text in ["B", "Be", "Be brief."] {
        cx.update_window(app.window, |_, window, cx| {
            prompt.update(cx, |prompt, cx| prompt.replace_all(text, window, cx))
        })
        .unwrap();
        cx.run_until_parked();
    }
    assert_eq!(agent_generation(cx), generation, "no reset while typing");

    pause(cx);
    let written = std::fs::read_to_string(dir.path().join(".granit/agent/system.md")).unwrap();
    assert_eq!(written, "Be brief.");
    assert_eq!(agent_generation(cx), generation + 1);
    assert!(cx.read_entity(&view, |view, _| view.error().is_none()));
}

#[gpui::test]
fn font_changes_apply_to_the_editor_and_chat_live(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    app.update_workspace(cx, |workspace, cx| {
        workspace.open_note(Some("a".into()), cx);
        workspace.toggle_chat(cx);
    });
    app.draw(cx);
    let (note_view, chat) = cx.read_entity(&app.workspace, |workspace, _| {
        (workspace.note_view().clone(), workspace.chat().clone())
    });
    let drawn = |cx: &mut TestAppContext| {
        (
            cx.read_entity(&note_view, |view, _| view.drawn_font()),
            cx.read_entity(&chat, |chat, _| chat.drawn_font()),
        )
    };

    // Defaults: the note in the theme's UI font at 16, the chat at 14.
    let ui_font = cx.update(|cx| cx.theme().font_family.clone());
    let (note, chat_font) = drawn(cx);
    assert_eq!(note, Some((ui_font.clone(), gpui::px(16.))));
    assert_eq!(chat_font, Some((ui_font, gpui::px(14.))));

    update(cx, |config| {
        config.reading_font.font_family = "monospace".into();
        config.reading_font.font_size = 20;
        config.agent_font.font_size = 11;
    });
    app.draw(cx);

    let mono = cx.update(|cx| cx.theme().mono_font_family.clone());
    let (note, chat_font) = drawn(cx);
    assert_eq!(note, Some((mono, gpui::px(20.))));
    assert_eq!(chat_font.map(|(_, size)| size), Some(gpui::px(11.)));
}

#[test]
fn the_font_list_keeps_the_generics_and_an_unknown_stored_family() {
    use super::fields::font_choices;
    use gpui_kit::component::searchable_list::SearchableListItem as _;

    let theme = gpui_kit::component::Theme::default();
    let fonts: Vec<gpui::SharedString> = vec!["Fira Sans".into(), "Iosevka".into()];
    let values = |current: &str| -> Vec<String> {
        font_choices(&fonts, current, &theme)
            .iter()
            .map(|choice| choice.value().to_string())
            .collect()
    };
    assert_eq!(
        values("Iosevka"),
        ["sans-serif", "monospace", "Fira Sans", "Iosevka"]
    );
    assert_eq!(
        values("sans-serif"),
        ["sans-serif", "monospace", "Fira Sans", "Iosevka"]
    );
    // Another generic, or a font no longer installed, stays selectable.
    assert_eq!(
        values("serif"),
        ["sans-serif", "monospace", "serif", "Fira Sans", "Iosevka"]
    );

    let choices = font_choices(&fonts, "", &theme);
    let matching = |query: &str| -> Vec<String> {
        choices
            .iter()
            .filter(|choice| choice.matches(query))
            .map(|choice| choice.title().to_string())
            .collect()
    };
    assert_eq!(matching("iose"), ["Iosevka"]);
    assert_eq!(matching("MONO"), ["Theme monospace font"]);
    assert_eq!(matching("sans"), ["Theme font", "Fira Sans"]);
}

#[gpui::test]
fn picking_a_font_saves_it_and_follows_the_config(cx: &mut TestAppContext) {
    use gpui_kit::component::select::SelectEvent;

    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    // Tall enough for the font groups under the flavour cards: the page
    // only keeps the state of the groups it draws.
    gpui::VisualTestContext::from_window(app.window, cx)
        .simulate_resize(gpui::size(gpui::px(1100.), gpui::px(1600.)));
    open_settings(&app, 0, cx);
    let select = probe::font("font-family-Note font").expect("the note font picker is drawn");
    let selected = |cx: &mut TestAppContext| {
        cx.read_entity(&select, |select, _| select.selected_value().cloned())
    };
    assert_eq!(selected(cx).as_deref(), Some("sans-serif"));

    // A pick is saved at once.
    select.update(cx, |_, cx| {
        cx.emit(SelectEvent::Confirm(Some("monospace".into())))
    });
    cx.run_until_parked();
    let family = |cx: &mut TestAppContext| {
        cx.update(|cx| {
            Host::core(cx)
                .lock_config()
                .reading_font
                .font_family
                .clone()
        })
    };
    assert_eq!(family(cx), "monospace");
    assert!(saved_config(&dir).contains("monospace"));

    // A change made elsewhere shows as the choice, even a family the list
    // did not have.
    update(cx, |config| {
        config.reading_font.font_family = "serif".into()
    });
    app.draw(cx);
    assert_eq!(selected(cx).as_deref(), Some("serif"));
}

#[gpui::test]
fn a_chat_pick_commits_a_pending_field_edit_first(cx: &mut TestAppContext) {
    use std::cell::Cell;
    use std::rc::Rc;

    let dir = fixture_cave();
    let _app = App::with_cave(dir.path(), cx);
    let agent_events = Rc::new(Cell::new(0));
    let _subscription = cx.update(|cx| {
        let agent_events = agent_events.clone();
        cx.subscribe(
            &config_ops::ConfigEvents::entity(cx),
            move |_, event: &config_ops::ConfigEvent, _| {
                if event.agent {
                    agent_events.set(agent_events.get() + 1);
                }
            },
        )
    });
    let generation = agent_generation(cx);

    // A Brave key typed in the settings, waiting for its typing pause.
    cx.update(|cx| {
        config_ops::edit_config(cx, |config| {
            config.agent.tool_config.web_search.api_key = Some("BSA-key".to_string().into())
        })
    });
    cx.run_until_parked();

    // The model is picked in the chat meanwhile.
    let changed = cx
        .update(|cx| crate::agent_ops::select_model("qwen3".into(), cx))
        .unwrap();
    cx.run_until_parked();
    assert!(changed);

    // The edit was committed and announced first, then the pick saved.
    let yaml = saved_config(&dir);
    assert!(yaml.contains("api_key: BSA-key"), "{yaml}");
    assert!(yaml.contains("selected_model: qwen3"), "{yaml}");
    assert_eq!(agent_events.get(), 1, "the settings edit is announced");
    assert_eq!(agent_generation(cx), generation + 2, "one reset each");

    // Nothing is left to commit after the pause.
    pause(cx);
    assert_eq!(agent_generation(cx), generation + 2);
    assert_eq!(agent_events.get(), 1);

    // Re-picking the same model changes nothing.
    let changed = cx
        .update(|cx| crate::agent_ops::select_model("qwen3".into(), cx))
        .unwrap();
    assert!(!changed);
    assert_eq!(agent_generation(cx), generation + 2);
}

#[gpui::test]
fn the_size_sliders_resize_as_dragged_and_save_on_release(cx: &mut TestAppContext) {
    use gpui::px;
    use gpui_kit::component::slider::{SliderEvent, SliderState, SliderValue};

    use super::fields::probe;
    use crate::ui;

    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let drawn = || (ui::rail_icon_size(), ui::icon_size(), ui::row_text_size());
    assert_eq!(drawn(), (px(16.), px(16.), px(13.)), "the defaults");
    // Tall enough for the group under the flavour cards: the page only
    // keeps the state of the groups it draws.
    gpui::VisualTestContext::from_window(app.window, cx)
        .simulate_resize(gpui::size(px(1100.), px(1800.)));
    open_settings(&app, 0, cx);
    let slider = |key: &str| probe::slider(key).unwrap_or_else(|| panic!("{key} is drawn"));
    let (rail, buttons, rows) = (
        slider("size-rail-icons"),
        slider("size-button-icons"),
        slider("size-sidebar-items"),
    );
    let drag = |slider: &Entity<SliderState>, size: f32, cx: &mut TestAppContext| {
        slider.update(cx, |_, cx| {
            cx.emit(SliderEvent::Change(SliderValue::Single(size)))
        });
        cx.run_until_parked();
        app.draw(cx);
    };
    let release = |slider: &Entity<SliderState>, size: f32, cx: &mut TestAppContext| {
        slider.update(cx, |_, cx| {
            cx.emit(SliderEvent::Release(SliderValue::Single(size)))
        });
        cx.run_until_parked();
    };

    // Dragging resizes at once, each slider its own part, and saves
    // nothing yet.
    drag(&rail, 24., cx);
    assert_eq!(drawn(), (px(24.), px(16.), px(13.)));
    drag(&buttons, 20., cx);
    assert_eq!(drawn(), (px(24.), px(20.), px(13.)));
    assert_eq!(
        ui::icon_button_size(),
        px(32.),
        "a button grows with its icon"
    );
    drag(&rows, 16., cx);
    assert_eq!(drawn(), (px(24.), px(20.), px(16.)));
    // A row's icon and height follow its text.
    assert_eq!((ui::row_icon_size(), ui::row_height()), (px(19.), px(31.)));
    // So do the favorite star and the folder chevron.
    assert_eq!(ui::row_mark_size(), px(15.));
    assert!(!saved_config(&dir).contains("rail_icon_size: 24"));

    // Releasing a thumb saves its size in the cave.
    release(&rail, 24., cx);
    release(&buttons, 20., cx);
    release(&rows, 16., cx);
    let saved = saved_config(&dir);
    for line in [
        "rail_icon_size: 24",
        "\nicon_size: 20",
        "sidebar_item_size: 16",
    ] {
        assert!(saved.contains(line), "{line} in {saved}");
    }
    assert_eq!(drawn(), (px(24.), px(20.), px(16.)));

    // A change of the config from elsewhere moves the sizes and the thumb.
    update(cx, |config| config.sidebar_item_size = 14);
    app.draw(cx);
    assert_eq!(ui::row_text_size(), px(14.));
    assert_eq!(
        cx.read_entity(&rows, |slider, _| slider.value().start()),
        14.
    );

    // The sidebar and the note draw at the largest sizes.
    update(cx, |config| {
        config.rail_icon_size = 28;
        config.icon_size = 24;
        config.sidebar_item_size = 18;
    });
    cx.update_window(app.window, |_, window, cx| {
        app.workspace
            .update(cx, |workspace, cx| workspace.toggle_settings(window, cx))
    })
    .unwrap();
    cx.run_until_parked();
    app.draw(cx);

    // A cave without the settings opens with the defaults.
    let other = fixture_cave();
    let path = other.path().to_path_buf();
    app.update_workspace(cx, |workspace, cx| workspace.open_cave(path, cx));
    assert_eq!(drawn(), (px(16.), px(16.), px(13.)));
    app.draw(cx);
}

#[gpui::test]
fn the_code_font_is_the_themes_monospace_font(cx: &mut TestAppContext) {
    use gpui_kit::component::ActiveTheme as _;

    let dir = fixture_cave();
    let app = App::with_cave(dir.path(), cx);
    let mono = |cx: &mut TestAppContext| cx.update(|cx| cx.theme().mono_font_family.clone());
    let own = mono(cx);

    // A chosen family replaces the theme's monospace font, which the
    // editor's code, the chat and the review draw with.
    update(cx, |config| config.code_font_family = "Courier Test".into());
    assert_eq!(mono(cx).as_ref(), "Courier Test");
    assert!(saved_config(&dir).contains("code_font_family: Courier Test"));
    app.draw(cx);

    // A theme change keeps it.
    update(cx, |config| {
        config.set_theme_choice(granit_types::ThemeChoice::Light)
    });
    assert_eq!(mono(cx).as_ref(), "Courier Test");

    // `monospace` is the theme's own again.
    update(cx, |config| config.code_font_family = "monospace".into());
    assert_eq!(mono(cx), own);

    // A cave without the setting opens with the theme's own.
    update(cx, |config| config.code_font_family = "Courier Test".into());
    let other = fixture_cave();
    let path = other.path().to_path_buf();
    app.update_workspace(cx, |workspace, cx| workspace.open_cave(path, cx));
    assert_eq!(mono(cx), own);
}

#[test]
fn the_web_search_entry_says_which_search_is_in_effect() {
    use super::agent::{provider_search_hint, web_search_hint};

    let mut config = granit_types::AppConfig::default();
    let anthropic = vec![ProviderEntry {
        name: None,
        provider: ProviderConfig::Anthropic {
            api_key: "k".to_string().into(),
        },
    }];
    // Off by default, whatever the provider.
    for providers in [config.agent.providers.clone(), anthropic.clone()] {
        config.agent.providers = providers;
        config.agent.selected_provider = 0;
        assert_eq!(
            web_search_hint(&config),
            "Not available: add a Brave key, or turn on the provider's own search \
             (Anthropic, OpenAI)."
        );
    }

    // On, with a provider that searches.
    config.agent.tool_config.web_search.provider_search = true;
    assert_eq!(
        web_search_hint(&config),
        "Searches the web with the provider's own search, which the provider bills per search."
    );
    assert!(provider_search_hint(&config).contains("billed"));

    // On, with one that does not (the default Ollama).
    config.agent.providers = granit_types::AppConfig::default().agent.providers;
    assert!(
        web_search_hint(&config).starts_with("The selected provider has no search of its own"),
        "{}",
        web_search_hint(&config)
    );

    // A Brave key wins, and the switch says it has no effect.
    config.agent.providers = anthropic;
    config.agent.tool_config.web_search.api_key = Some("BSA-key".to_string().into());
    assert_eq!(web_search_hint(&config), "Searches the web with Brave.");
    assert!(provider_search_hint(&config).contains("no effect"));
}

#[gpui::test]
fn the_provider_search_switch_saves_at_once_and_resets_the_agent(cx: &mut TestAppContext) {
    let dir = fixture_cave();
    let _app = App::with_cave(dir.path(), cx);
    let generation = agent_generation(cx);
    update(cx, |config| {
        config.agent.tool_config.web_search.provider_search = true
    });
    assert!(saved_config(&dir).contains("provider_search: true"));
    assert_eq!(agent_generation(cx), generation + 1);
}

//! The Agent page (conversation limits, the system prompt, RAG and tools)
//! and the Providers page (with masked API keys).
//!
//! The provider and model the chat uses are picked in the chat panel.

use std::rc::Rc;

use gpui::{
    div, prelude::FluentBuilder as _, Anchor, App, Axis, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, Styled as _,
};
use gpui_kit::component::{
    button::{Button, ButtonVariants},
    input::{Textarea, TextareaState},
    menu::{DropdownMenu as _, PopupMenuItem},
    setting::{NumberFieldOptions, SettingField, SettingGroup, SettingItem, SettingPage},
    ActiveTheme as _, Disableable as _, IconName, Side, Sizable as _,
};
use granit_core::cave::same_folder;
use granit_types::{
    AppConfig, ProviderConfig, ProviderEntry, RagConfig, ReasoningEffort, ToolInfo,
    DEFAULT_SYSTEM_PROMPT_TEMPLATE, EMBEDDING_MODELS,
};

use super::fields::{decimal_field, number_field, reasoning_field, text_field, TextFieldOptions};
use super::{getter, SettingsCtx};
use crate::assets::{provider_icon, AppIcon};
use crate::config_ops;
use crate::host::Host;
use crate::ui;

/// The `EMBEDDING_MODELS` id standing for the built-in model.
const DEFAULT_EMBEDDING_MODEL: &str = "default";

/// The Agent page: conversation limits, system prompt, RAG and tools.
pub fn page(ctx: &SettingsCtx, prompt: &Entity<TextareaState>, cx: &App) -> SettingPage {
    let core = Host::core(cx);
    let config = core.lock_config().clone();
    let folders = core
        .with_cave(|cave| cave.list_folders())
        .unwrap_or_default();
    let tools = granit_core::agent::tools::tool_info_list();
    SettingPage::new("Agent")
        .icon(AppIcon::Bot)
        .resettable(false)
        .group(conversation_group(ctx, &config, folders))
        .group(prompt_group(ctx, prompt))
        .group(rag_group(ctx, &config))
        .group(tools_group(ctx, &config, &tools))
}

/// The Providers page: one group per configured provider.
pub fn providers_page(ctx: &SettingsCtx, cx: &App) -> SettingPage {
    let config = Host::core(cx).lock_config().clone();
    SettingPage::new("Providers")
        .icon(AppIcon::Wrench)
        .resettable(false)
        .group(providers_group(ctx, &config))
        .groups(
            config
                .agent
                .providers
                .iter()
                .enumerate()
                .map(|(index, entry)| provider_group(ctx, index, entry)),
        )
}

fn number(min: f64, max: f64, step: f64) -> NumberFieldOptions {
    NumberFieldOptions { min, max, step }
}

fn conversation_group(ctx: &SettingsCtx, config: &AppConfig, folders: Vec<String>) -> SettingGroup {
    SettingGroup::new()
        .title("Conversation")
        .item(
            SettingItem::new(
                "Max history",
                number_field(
                    "max-history",
                    "Max history",
                    number(1., 10_000., 1.),
                    getter(|config| config.agent.max_history as f64),
                    ctx.typed_setter(|config, value: f64| {
                        config.agent.max_history = value as usize
                    }),
                ),
            )
            .description("Messages kept in the conversation; older ones are dropped."),
        )
        .item(
            SettingItem::new(
                "Max turns",
                number_field(
                    "max-turns",
                    "Max turns",
                    number(1., 1_000., 1.),
                    getter(|config| config.agent.max_turns as f64),
                    ctx.typed_setter(|config, value: f64| config.agent.max_turns = value as usize),
                ),
            )
            .description(
                "Rounds of tool calls the agent may take per message; a round may hold \
                 several calls. A reply that reaches the limit fails.",
            ),
        )
        .item(
            SettingItem::new(
                "Reasoning",
                reasoning_field(
                    getter(|config| config.agent.reasoning),
                    ctx.setter(|config, effort: ReasoningEffort| config.agent.reasoning = effort),
                ),
            )
            // Five segments are wider than a field beside its title has.
            .layout(gpui::Axis::Vertical)
            .description(
                "How hard a reasoning model thinks before it answers. Auto leaves it to the \
                 model; a model that cannot follow the choice answers as it would.",
            ),
        )
        .item(
            SettingItem::new(
                "Review edits",
                SettingField::switch(getter(|config| config.agent.review_edits), {
                    let ctx = ctx.clone();
                    move |on: bool, cx: &mut App| {
                        // Refused while changes wait for review.
                        ctx.report(crate::review_ops::set_review_edits(on, cx), cx)
                    }
                }),
            )
            .description(
                "Show the agent's changes to a note as a diff to keep or reject, instead of \
                 writing them at once.",
            ),
        )
        .item(
            SettingItem::new(
                "Brain folder",
                brain_folder_field(ctx, brain_folder_choices(folders, config)),
            )
            .description(
                "A folder of the agent's own notes: its changes there are written at once, \
                 without review.",
            ),
        )
}

/// The brain folder picker's choices, as (value, label), and the value of
/// the one that is checked.
pub(super) struct BrainFolderChoices {
    pub options: Vec<(SharedString, SharedString)>,
    pub selected: SharedString,
}

/// "None" (the empty value, which unsets the brain folder: never the cave
/// root), then the cave's folders. The configured folder is checked where a
/// listed folder is the same ([`same_folder`]: a stored `./Brain/` checks
/// `Brain`); one that does not exist stays selectable under "None", as typed
/// minus its stray separators, as the daily-note folder's picker keeps its
/// folder.
pub(super) fn brain_folder_choices(folders: Vec<String>, config: &AppConfig) -> BrainFolderChoices {
    let configured = config.agent.brain_folder();
    let mut options: Vec<(SharedString, SharedString)> =
        vec![(SharedString::default(), "None".into())];
    let mut selected = SharedString::default();
    for folder in folders {
        if configured
            .as_deref()
            .is_some_and(|brain| same_folder(&folder, brain))
        {
            selected = folder.clone().into();
        }
        options.push((folder.clone().into(), folder.into()));
    }
    if let Some(brain) = configured.filter(|_| selected.is_empty()) {
        selected = brain.clone().into();
        options.insert(1, (brain.clone().into(), brain.into()));
    }
    BrainFolderChoices { options, selected }
}

/// The brain folder picker: the Kit's scrollable dropdown, as a custom field
/// so that tests find the button (`brain-folder`) and the menu's rows
/// (`brain-folder-none`, `brain-folder-<folder>`). A pick saves at once; the
/// folder already configured (in any spelling) leaves the config as it is.
fn brain_folder_field(
    ctx: &SettingsCtx,
    choices: BrainFolderChoices,
) -> SettingField<SharedString> {
    let set = Rc::new(ctx.setter(|config, folder: SharedString| {
        if folder.is_empty() {
            config.agent.brain_folder = None;
        } else if !config
            .agent
            .brain_folder()
            .is_some_and(|brain| same_folder(&folder, &brain))
        {
            config.agent.brain_folder = Some(folder.to_string());
        }
    }));
    let BrainFolderChoices { options, selected } = choices;
    SettingField::render(move |render, _, _| {
        let label = options
            .iter()
            .find(|(value, _)| *value == selected)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| selected.clone());
        let (options, selected, set) = (options.clone(), selected.clone(), set.clone());
        Button::new("brain-folder")
            .outline()
            .with_size(render.size())
            .when(render.layout() == Axis::Vertical, |button| button.w_full())
            .disabled(render.is_disabled())
            .accessibility_label(format!("Brain folder: {label}"))
            .dropdown_caret(true)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(label)
                    .debug_selector(|| "brain-folder".into()),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                let menu = options.iter().fold(menu, |menu, (value, label)| {
                    let selector = if value.is_empty() {
                        "brain-folder-none".to_string()
                    } else {
                        format!("brain-folder-{value}")
                    };
                    let (value, label, set) = (value.clone(), label.clone(), set.clone());
                    menu.item(
                        PopupMenuItem::element(move |_, _| {
                            let selector = selector.clone();
                            div()
                                .child(label.clone())
                                .debug_selector(move || selector.clone())
                        })
                        .checked(value == selected)
                        .on_click(move |_, _, cx| set(value.clone(), cx)),
                    )
                });
                menu.scrollable(true)
            })
    })
}

fn prompt_group(ctx: &SettingsCtx, prompt: &Entity<TextareaState>) -> SettingGroup {
    let editor = prompt.clone();
    let reset = prompt.clone();
    let ctx = ctx.clone();
    SettingGroup::new()
        .title("System prompt")
        .description(
            "Stored in .granit/agent/system.md, saved when you pause typing. Supports the Tera \
             variables mode, tools, icons, skills, rag, review_edits, brain_folder, today, \
             year, month, day and weekday.",
        )
        .item(SettingItem::render(move |_, _, cx| {
            Textarea::new(&editor)
                .w_full()
                .font_family(cx.theme().mono_font_family.clone())
        }))
        .item(SettingItem::render(move |_, _, _| {
            let reset = reset.clone();
            let ctx = ctx.clone();
            Button::new("reset-system-prompt")
                .outline()
                .small()
                .icon(IconName::Undo2)
                .label("Reset to the default prompt")
                .on_click(move |_, window, cx| {
                    // Undoable in the editor: the text is replaced, not reset.
                    reset.update(cx, |prompt, cx| {
                        prompt.replace_all(DEFAULT_SYSTEM_PROMPT_TEMPLATE, window, cx)
                    });
                    let result =
                        config_ops::write_system_prompt(DEFAULT_SYSTEM_PROMPT_TEMPLATE, cx);
                    ctx.report(result, cx);
                })
        }))
}

fn rag_group(ctx: &SettingsCtx, config: &AppConfig) -> SettingGroup {
    let disabled = !config.agent.rag.enabled;
    let min_score = RagConfig::MIN_SCORE_RANGE;
    let max_chars = RagConfig::MAX_CONTEXT_CHARS_RANGE;
    let models = EMBEDDING_MODELS
        .iter()
        .map(|(id, label)| (SharedString::from(*id), SharedString::from(*label)))
        .collect();
    SettingGroup::new()
        .title("Embeddings (RAG)")
        .item(
            SettingItem::new(
                "Note context",
                SettingField::switch(
                    getter(|config| config.agent.rag.enabled),
                    ctx.setter(|config, value: bool| config.agent.rag.enabled = value),
                ),
            )
            .description("In Ask mode, add the passages of your notes that match each message."),
        )
        .item(
            SettingItem::new(
                "Passages per message",
                number_field(
                    "rag-top-n",
                    "Passages per message",
                    number(1., 20., 1.),
                    getter(|config| config.agent.rag.top_n as f64),
                    ctx.typed_setter(|config, value: f64| config.agent.rag.top_n = value as usize),
                ),
            )
            .description("The most passages added to one message.")
            .disabled(disabled),
        )
        .item(
            SettingItem::new(
                "Minimum score",
                decimal_field(
                    "rag-min-score",
                    "Minimum score",
                    number(min_score.0, min_score.1, 0.05),
                    2,
                    getter(|config| config.agent.rag.min_score()),
                    ctx.typed_setter(|config, value: f64| config.agent.rag.min_score = value),
                ),
            )
            .description("Passages scoring below this are left out (0–1).")
            .disabled(disabled),
        )
        .item(
            SettingItem::new(
                "Max context characters",
                number_field(
                    "rag-max-context-chars",
                    "Max context characters",
                    number(max_chars.0 as f64, max_chars.1 as f64, 500.),
                    getter(|config| config.agent.rag.max_context_chars() as f64),
                    ctx.typed_setter(|config, value: f64| {
                        config.agent.rag.max_context_chars = value as usize
                    }),
                ),
            )
            .description("The most note text added to one message.")
            .disabled(disabled),
        )
        .item(
            SettingItem::new(
                "Embedding model",
                SettingField::scrollable_dropdown(
                    models,
                    getter(|config| {
                        config
                            .agent
                            .rag
                            .embedding_model
                            .clone()
                            .unwrap_or_else(|| DEFAULT_EMBEDDING_MODEL.to_string())
                            .into()
                    }),
                    ctx.setter(|config, value: SharedString| {
                        config.agent.rag.embedding_model =
                            (value.as_ref() != DEFAULT_EMBEDDING_MODEL).then(|| value.to_string());
                    }),
                ),
            )
            .description("Changing the model embeds every note again.")
            .disabled(disabled),
        )
}

fn tools_group(ctx: &SettingsCtx, config: &AppConfig, tools: &[ToolInfo]) -> SettingGroup {
    let mut group = SettingGroup::new()
        .title("Tools")
        .description("Tools the agent may call.");
    for tool in tools {
        let name = tool.name.clone();
        let enabled = !config.agent.disabled_tools.contains(&name);
        group = group.item(
            SettingItem::new(
                SharedString::from(name.clone()),
                SettingField::switch(
                    {
                        let name = name.clone();
                        getter(move |config| !config.agent.disabled_tools.contains(&name))
                    },
                    {
                        let name = name.clone();
                        ctx.setter(move |config, on: bool| {
                            let disabled = &mut config.agent.disabled_tools;
                            disabled.retain(|tool| tool != &name);
                            if !on {
                                disabled.push(name.clone());
                            }
                        })
                    },
                ),
            )
            .description(match name.as_str() {
                "web_search" => web_search_hint(config),
                _ => tool.description.clone(),
            }),
        );
        match name.as_str() {
            "web_search" => {
                group = group
                    .item(
                        SettingItem::new(
                            "Use the provider's own web search",
                            SettingField::switch(
                                getter(|config| {
                                    config.agent.tool_config.web_search.provider_search
                                }),
                                ctx.setter(|config, on: bool| {
                                    config.agent.tool_config.web_search.provider_search = on
                                }),
                            ),
                        )
                        .description(provider_search_hint(config))
                        .disabled(!enabled || has_brave_key(config)),
                    )
                    .item(
                        SettingItem::new(
                            "Brave API key",
                            text_field(
                                "web-search-key",
                                TextFieldOptions {
                                    masked: true,
                                    placeholder: "BSA-…",
                                },
                                getter(|config| {
                                    config
                                        .agent
                                        .tool_config
                                        .web_search
                                        .api_key
                                        .clone()
                                        .unwrap_or_default()
                                }),
                                ctx.typed_setter(|config, key: String| {
                                    config.agent.tool_config.web_search.api_key =
                                        (!key.trim().is_empty()).then_some(key);
                                }),
                            ),
                        )
                        .description(
                            "With a key, Brave searches; without one, the provider's own \
                             search where it has one.",
                        )
                        .disabled(!enabled),
                    )
                    .item(
                        SettingItem::new(
                            "Max search results",
                            number_field(
                                "web-search-max-results",
                                "Max search results",
                                number(1., 20., 1.),
                                getter(|config| {
                                    config.agent.tool_config.web_search.max_results as f64
                                }),
                                ctx.typed_setter(|config, value: f64| {
                                    config.agent.tool_config.web_search.max_results =
                                        value as usize;
                                }),
                            ),
                        )
                        .disabled(!enabled),
                    );
            }
            "web_fetch" => {
                group = group.item(
                    SettingItem::new(
                        "Max fetched characters",
                        number_field(
                            "web-fetch-max-chars",
                            "Max fetched characters",
                            number(1_000., 1_000_000., 1_000.),
                            getter(|config| {
                                config.agent.tool_config.web_fetch.max_output_chars as f64
                            }),
                            ctx.typed_setter(|config, value: f64| {
                                config.agent.tool_config.web_fetch.max_output_chars =
                                    value as usize;
                            }),
                        ),
                    )
                    .disabled(!enabled),
                );
            }
            _ => {}
        }
    }
    group
}

/// What the web_search entry says: which search is in effect for the
/// selected provider and the Brave key (`web_search_backend`), whether or
/// not the tool is switched on.
pub(super) fn web_search_hint(config: &AppConfig) -> String {
    use granit_core::agent::tools::{web_search_backend, WebSearchSource};
    let hint = match web_search_backend(&config.agent) {
        Some(WebSearchSource::Brave) => "Searches the web with Brave.",
        Some(WebSearchSource::Provider) => {
            "Searches the web with the provider's own search, which the provider bills per \
             search."
        }
        None if config.agent.tool_config.web_search.provider_search => {
            "The selected provider has no search of its own: add a Brave key or pick \
             Anthropic or OpenAI."
        }
        None => {
            "Not available: add a Brave key, or turn on the provider's own search \
             (Anthropic, OpenAI)."
        }
    };
    hint.to_string()
}

/// Whether a Brave key is set, which makes the provider search switch moot.
fn has_brave_key(config: &AppConfig) -> bool {
    config
        .agent
        .tool_config
        .web_search
        .api_key
        .as_deref()
        .is_some_and(|key| !key.trim().is_empty())
}

/// What the provider search switch says: that a Brave key overrides it, or
/// what turning it on does.
pub(super) fn provider_search_hint(config: &AppConfig) -> &'static str {
    if has_brave_key(config) {
        "Has no effect while a Brave key is set: Brave searches."
    } else {
        "Without a Brave key, Anthropic and OpenAI search the web themselves, billed by the \
         provider per search."
    }
}

/// The provider list's header: what is wrong with it, and adding one.
fn providers_group(ctx: &SettingsCtx, config: &AppConfig) -> SettingGroup {
    let problem = config.agent.validate().err();
    let ctx = ctx.clone();
    SettingGroup::new()
        .title("Providers")
        .description("The chat panel picks the provider and model to use.")
        .item(SettingItem::render(move |_, _, cx| {
            let ctx = ctx.clone();
            let danger = cx.theme().danger;
            gpui::div()
                .flex()
                .flex_col()
                .gap_2()
                .children(problem.clone().map(|problem| {
                    div()
                        .text_sm()
                        .text_color(danger)
                        .child(format!("The agent will not start: {problem}"))
                }))
                .child(
                    Button::new("add-provider")
                        .outline()
                        .small()
                        .icon(IconName::Plus)
                        .label("Add provider")
                        .on_click(move |_, _, cx| {
                            ctx.update(cx, |config| config.agent.add_provider())
                        }),
                )
                .into_any_element()
        }))
}

/// Read the provider at `index` with `f` (a default when it is gone).
fn read_provider<T: Default + 'static>(
    index: usize,
    f: impl Fn(&ProviderEntry) -> T + 'static,
) -> impl Fn(&App) -> T + 'static {
    getter(move |config| {
        config
            .agent
            .providers
            .get(index)
            .map(&f)
            .unwrap_or_default()
    })
}

/// Change the provider at `index` with `f`, if it is still there (a typed
/// field: committed when typing pauses).
fn write_provider<T: 'static>(
    ctx: &SettingsCtx,
    index: usize,
    f: impl Fn(&mut ProviderEntry, T) + 'static,
) -> impl Fn(T, &mut App) + 'static {
    ctx.typed_setter(move |config, value| {
        if let Some(entry) = config.agent.providers.get_mut(index) {
            f(entry, value);
        }
    })
}

/// The type picker's choices, as (`provider_type`, label): every
/// [`ProviderConfig::TYPES`], in its order.
pub(super) fn provider_types() -> Vec<(SharedString, SharedString)> {
    ProviderConfig::TYPES
        .iter()
        .map(|(id, label)| (SharedString::from(*id), SharedString::from(*label)))
        .collect()
}

/// The type picker of the provider at `index`: the Kit's dropdown field as
/// a custom field, so that the button and every menu row show the type's
/// icon ([`provider_icon`]) before its label. A pick saves at once.
fn provider_type_field(ctx: &SettingsCtx, index: usize) -> SettingField<SharedString> {
    let get = read_provider(index, |entry| {
        SharedString::from(entry.provider.provider_type().to_string())
    });
    let set = Rc::new(ctx.setter(move |config, kind: SharedString| {
        config.agent.set_provider_type(index, &kind);
    }));
    SettingField::render(move |render, _, cx| {
        let current = get(cx);
        let types = provider_types();
        let label = types
            .iter()
            .find(|(kind, _)| *kind == current)
            .map(|(_, label)| label.clone())
            .unwrap_or_else(|| current.clone());
        let set = set.clone();
        Button::new(SharedString::from(format!("provider-{index}-type")))
            .outline()
            .with_size(render.size())
            .when(render.layout() == Axis::Vertical, |button| button.w_full())
            .disabled(render.is_disabled())
            .accessibility_label(format!("Type: {label}"))
            .dropdown_caret(true)
            // The selectors let tests find the button and the menu's rows.
            .child(
                ui::icon_label(provider_icon(&current), label, false, cx)
                    .debug_selector(move || format!("provider-{index}-type")),
            )
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                // The check goes to the right: a row's icon is on the left.
                types
                    .iter()
                    .fold(menu.check_side(Side::Right), |menu, (kind, label)| {
                        let checked = *kind == current;
                        let (icon, label) = (provider_icon(kind), label.clone());
                        let (kind, set) = (kind.clone(), set.clone());
                        let selector = format!("provider-type-{kind}");
                        menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                let selector = selector.clone();
                                ui::icon_label(icon, label.clone(), checked, cx)
                                    .debug_selector(move || selector.clone())
                            })
                            .checked(checked)
                            .on_click(move |_, _, cx| set(kind.clone(), cx)),
                        )
                    })
            })
    })
}

fn provider_group(ctx: &SettingsCtx, index: usize, entry: &ProviderEntry) -> SettingGroup {
    let mut group = SettingGroup::new()
        .title(format!("Provider {}: {}", index + 1, entry.display_name()))
        .item(SettingItem::new("Type", provider_type_field(ctx, index)))
        .item(SettingItem::new(
            "Name",
            text_field(
                format!("provider-{index}-name"),
                TextFieldOptions {
                    masked: false,
                    placeholder: "Optional",
                },
                read_provider(index, |entry| entry.name.clone().unwrap_or_default()),
                write_provider(ctx, index, |entry, name: String| {
                    entry.name = (!name.trim().is_empty()).then_some(name);
                }),
            ),
        ));
    if entry.provider.base_url().is_some() {
        let placeholder = match entry.provider {
            ProviderConfig::Ollama { .. } => "http://localhost:11434",
            _ => "https://api.openai.com/v1",
        };
        group = group.item(SettingItem::new(
            "Base URL",
            text_field(
                format!("provider-{index}-base-url"),
                TextFieldOptions {
                    masked: false,
                    placeholder,
                },
                read_provider(index, |entry| {
                    entry.provider.base_url().unwrap_or_default().to_string()
                }),
                write_provider(ctx, index, |entry, url: String| {
                    entry.provider.set_base_url(&url)
                }),
            ),
        ));
    }
    if entry.provider.api_key().is_some() {
        group = group.item(SettingItem::new(
            "API key",
            text_field(
                format!("provider-{index}-api-key"),
                TextFieldOptions {
                    masked: true,
                    placeholder: "API key",
                },
                read_provider(index, |entry| {
                    entry.provider.api_key().unwrap_or_default().to_string()
                }),
                write_provider(ctx, index, |entry, key: String| {
                    entry.provider.set_api_key(&key)
                }),
            ),
        ));
    }
    let ctx = ctx.clone();
    group.item(SettingItem::render(move |_, _, _| {
        let ctx = ctx.clone();
        Button::new(SharedString::from(format!("remove-provider-{index}")))
            .ghost()
            .small()
            .icon(AppIcon::Trash)
            .label("Remove provider")
            .on_click(move |_, _, cx| ctx.update(cx, |config| config.agent.remove_provider(index)))
    }))
}

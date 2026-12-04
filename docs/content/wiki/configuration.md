---
title: Configuration
category: Reference
tags: [config, yaml, reference]
---

Every cave stores its own settings in a `config.yml` file inside its `.granit/` directory. The
configuration is **cave-local**: opening a different cave loads a different set of settings, and
nothing is shared between caves. The only piece of state kept outside the cave is the path of the
last-open cave, which the app keeps in its own settings folder so it can reopen your most recent
cave on startup — that path is never written into any cave's `config.yml`.

Most settings have sensible defaults and can be changed in the app's settings, so you rarely need
to edit `config.yml` by hand. This page documents every user-facing key for the times you do. Any
key you omit falls back to its default, so a minimal config file is valid.

# What lives in `.granit/`

| Path | What it holds |
|---|---|
| `config.yml` | The cave's settings, described on this page. |
| `templates/` | Note [[templates]]. |
| `agent/` | The agent's `system.md` ([[system-prompt]]), `skills/` and `tasks/` ([[skills-and-tasks]]). |
| `presentations/` | Slide templates (CSS) and their assets, see [[presentations#templates]]. |
| `conversation.json` | The chat's saved conversation, restored when the cave opens and deleted by **New conversation** (see [[ai-agent#saved-conversation]]). |
| `embeddings.bin` | The cache of the RAG index, rebuilt when missing (see [[agent-tools-and-rag]]). |
| `backup.key` | The cached backup key (see [[#backup]]). |

Everything here except `embeddings.bin` and `backup.key` goes into [[backups]].

# The settings

The settings button at the bottom of the icon rail, or `Cmd/Ctrl+,`, shows the settings in the main area
in place of the open note; the same key or opening a note closes them. Pages on the left —
**Appearance**, **Notes**, **Agent**, **Providers**, and **Backup** — group the settings, and a
search box filters them.

There is no Save button. Switches, pickers, and buttons save at once. Text and number fields save
when you stop typing for half a second, press Enter, or leave the field, and anything still pending
is saved when the settings close or another cave opens. If a save fails, the error is shown above
the pages and the change is kept and retried with the next one.

The provider and model in use, the reasoning effort, the agent mode, and whether the chat panel is shown are picked in
the [[ai-agent|chat panel]] rather than the settings, and the sidebar and chat widths by dragging
their edges.

# Example config

The following is a complete `.granit/config.yml` with realistic values. It exercises every section
of the configuration.

```yml
# Theme and fonts
theme: dark
dark_flavour: mocha
accent: blue

reading_font:
  font_family: "Georgia"
  font_size: 16
agent_font:
  font_family: "Inter"
  font_size: 14
code_font_family: "JetBrains Mono"
icon_size: 18
rail_icon_size: 20
sidebar_item_size: 14

# Sidebar panels
sidebar:
  visible: true
  width: 320
  calendar_visible: true
agent_panel:
  visible: false
  width: 320

# Daily notes
daily_note_folder: "Daily"
daily_note_template_slug: "daily-template"

# Images
images_folder: Images

# Cloud backups
backup:
  backend_url: "https://backup.example.com"
  api_key: "grnt_..."

# AI agent
agent:
  providers:
    - name: "Local Ollama"
      provider: ollama
      base_url: "http://localhost:11434"
    - name: "Claude"
      provider: anthropic
      api_key: "sk-ant-..."
  selected_provider: 1
  selected_model: "claude-sonnet-4-6"
  mode: agent
  max_history: 100
  max_turns: 100
  reasoning: medium
  reasoning_migrated: true
  review_edits: true
  brain_folder: Brain
  disabled_tools:
    - delete_note
  tool_config:
    web_search:
      api_key: "BSA-..."
      max_results: 5
    web_fetch:
      max_output_chars: 100000
  rag:
    enabled: true
    top_n: 5
    embedding_model: null
    min_score: 0.3
    max_context_chars: 6000
```

> [!NOTE]
> API keys are stored in plain text inside the cave's `.granit/config.yml`. Keep that file out of
> any directory you sync or share publicly.

# Theme

`theme` (string, default `"system"`) selects the theme: `light`, `dark`, or `system`, which follows
the operating system's light or dark appearance.

`dark_flavour` (string, default `"frappe"`) selects the Catppuccin flavour the dark theme shows:
`frappe`, `macchiato` or `mocha`. An unknown value reads as `frappe`.

`accent` (string, default `"mauve"`) selects the accent colour of links, selected rows, primary
buttons and focus rings, in light and dark: `rosewater`, `flamingo`, `pink`, `mauve`, `red`,
`maroon`, `peach`, `yellow`, `green`, `teal`, `sky`, `sapphire`, `blue` or `lavender`. An unknown
value reads as `mauve`.

See [[themes]] for the themes and how values from earlier versions are read.

# Fonts

The note editor and the chat panel each have their own font. A font block has two keys:

- `font_family` (string) — an installed font family, e.g. `"JetBrains Mono"`, or `"sans-serif"` /
  `"monospace"` for the theme's own fonts.
- `font_size` (number) — size in pixels.

| Key | Surface | Default family | Default size |
| --- | --- | --- | --- |
| `reading_font` | Note editor | `sans-serif` | `16` |
| `agent_font` | Agent chat panel | `sans-serif` | `14` |

`code_font_family` (string, default `"monospace"`) is the family of inline code, code blocks and
the app's other monospaced text: an installed family, or `"monospace"` for the theme's own.

Three sizes in pixels, each changed with a slider on the Appearance page (see [[themes#sizes]]); a
value outside its range reads as the nearest end:

- `rail_icon_size` (default `16`, `14`–`28`) — the icons of the rail at the window's edge.
- `icon_size` (default `16`, `14`–`24`) — the icons of the icon buttons.
- `sidebar_item_size` (default `13`, `11`–`18`) — the text of the sidebar's rows; a row's icon and
  height follow it.

A `markdown_font` block from earlier versions is kept but not used. Fonts are also covered on the
[[themes]] page.

# Sidebar panels {#sidebar-panels}

The two side panels each store their own visibility and width, both changed in the app rather
than in the settings. See [[explorer]] for what the left sidebar contains.

| Key | Panel | Default `visible` | Default `width` | Width range |
| --- | --- | --- | --- | --- |
| `sidebar` | Left explorer sidebar | `true` | `320` | 240–600 |
| `agent_panel` | Right agent chat panel | `false` | `320` | 240–640 |

Each block has:

- `visible` (boolean) — whether the panel is shown. Hiding or showing a panel saves it.
- `width` (number) — panel width in pixels, saved when you finish dragging the panel's edge. A
  width outside the panel's range is shown at the nearest end of it.

The `sidebar` block also has `calendar_visible` (boolean, default `true`): whether the
[[daily-notes#calendar|calendar]] at the bottom of the sidebar shows its month grid. Folding or
unfolding the calendar saves it.

# Daily notes

These keys control where daily notes are created and whether they start from a template. They are
on the **Notes** page of the settings; see [[daily-notes]] for the feature itself.

- `daily_note_folder` (string, default `"Daily"`) — folder, relative to the cave root, where daily
  notes are stored.
- `daily_note_template_slug` (string, optional) — slug of a template used to seed a new daily note.
  Omit the key (or set it to `null`) to create blank daily notes.

# Images folder {#images-folder}

- `images_folder` (string, optional, not written while unset) — a folder, relative to the cave
  root (e.g. `Images` or `assets/img`), where images you paste or drop into a note are saved.
  Unset, an image is saved beside its note. Extra `/` and `.` parts are ignored (`./Images/` is
  `Images`) and the folder is matched by name ignoring case; a blank value, `/` or `.` means none.
  The folder need not exist yet: it is created with the first image saved in it.

It is the **Images folder** picker on the **Notes** page of the settings, which offers "None" and
the cave's folders and saves at once; the [[explorer]] marks the folder with an image icon. The
setting is a name: renaming the folder does not change it.

# Backup

The `backup` block connects the cave to a self-hosted backup server; it is set on the **Backup**
page of the settings. See [[backups]] for the feature, including an important warning about
syncing the cave's key file.

- `backup.backend_url` (string, default empty) — public origin of the backup server.
- `backup.api_key` (string, default empty) — API key created on the **Keys** page of the
  backup server (see [[backup-server#managing-api-keys]]).

The encryption passphrase is deliberately **not** part of the configuration; only the derived
key is cached, in `.granit/backup.key`.

# Agent

The `agent` block configures the integrated AI assistant. Providers are edited on the
**Providers** page of the settings, everything else on the **Agent** page, except the provider,
model, and mode in use, which the chat panel picks. See [[ai-agent]] for an overview and
[[agent-tools-and-rag]] for the tools and retrieval behavior.

## Providers

`providers` is a list of provider entries. Each entry has an optional `name` (a display label for
disambiguation) plus a `provider` discriminator that selects the type and its fields:

| `provider` | Fields | Notes |
| --- | --- | --- |
| `ollama` | `base_url` (optional) | Local Ollama. Defaults to `http://localhost:11434` when omitted. |
| `anthropic` | `api_key` (required) | Anthropic Claude models. |
| `openai-api` | `api_key` (required) | OpenAI's own API. |
| `gemini` | `api_key` (required) | Google Gemini models. |
| `mistral` | `api_key` (required) | Mistral models. |
| `openrouter` | `api_key` (required) | OpenRouter, which serves models of many vendors. |
| `openai` | `api_key` (required), `base_url` (required) | Any OpenAI/ChatGPT-compatible endpoint at a custom base URL (**OpenAI-compatible** in the settings). |

```yml
providers:
  - provider: ollama
    base_url: "http://localhost:11434"
  - name: "Claude"
    provider: anthropic
    api_key: "sk-ant-..."
  - provider: openai-api
    api_key: "sk-proj-..."
  - provider: gemini
    api_key: "AIza..."
  - provider: openrouter
    api_key: "sk-or-..."
  - name: "Local LLM"
    provider: openai
    api_key: "sk-..."
    base_url: "http://localhost:1234/v1"
```

At least one provider must be configured; the Providers page says why the agent will not start
when the list is not valid.

## Provider and model selection

- `selected_provider` (number, default `0`) — zero-based index into the `providers` list selecting
  the active provider.
- `selected_model` (string, optional) — last-used model id. When omitted, the active provider's
  built-in default model is used: `qwen3.5:9b` for Ollama, `claude-sonnet-4-6` for Anthropic,
  `gpt-6.2-sol` for OpenAI and OpenAI-compatible endpoints, `gemini-4-hydrogen` for Gemini,
  `mistral-small-latest` for Mistral and `anthropic/claude-sonnet-5.5` for OpenRouter.

## Mode and limits

- `mode` (`agent` | `ask`, default `agent`) — operating mode. `agent` gives the assistant full tool
  access; `ask` is a read-only Q&A mode that injects RAG context. See [[ai-agent]] for the
  difference.
- `max_history` (number, default `100`) — maximum number of messages the agent remembers of the
  conversation, counting your messages, its replies, and each tool call and tool result. Once
  the limit is exceeded, the oldest exchanges are dropped whole (a message together with
  everything the agent did to answer it); the latest exchange is always kept, even when it
  alone is longer. Must be greater than 0. See [[ai-agent#conversation-memory]].
- `max_turns` (number, default `100`) — maximum number of tool-call rounds per prompt; one round
  may hold several tool calls. A reply that reaches the limit fails and is not kept in the
  conversation. A cave whose `config.yml` already has a value keeps it (older caves were written
  with the earlier default, `10`); change it under **Settings → Agent → Max turns**. Must
  be greater than 0.
- `reasoning` (`auto` | `off` | `low` | `medium` | `high`, default `medium`) — how hard a
  reasoning model thinks before it answers. `auto` sends no reasoning option, so the provider's
  default applies; a model that does not take the stored value runs at the nearest one it does,
  without the value changing. A cave without the key, or with any other value, uses `medium`. It
  is picked in the chat panel, right of the model picker; see [[ai-agent#reasoning]].
- `reasoning_migrated` (boolean) — written by Granit; leave it alone. Granit 0.12 and 0.13 wrote
  `reasoning: auto` into every config they saved, so when a cave without this key is opened, a
  stored `auto` becomes `medium` once and the key is written as `true`; an `auto` picked after
  that is kept.

## System prompt, skills, and tasks

The system prompt is not part of `config.yml`: it lives as an editable Tera-templated file at
`.granit/agent/system.md`, alongside the cave's skills (`.granit/agent/skills/`) and slash-command
tasks (`.granit/agent/tasks/`). See [[system-prompt]] and [[skills-and-tasks]].

A `system_prompt` key from older versions is still accepted: on the first open its value is
migrated into `.granit/agent/system.md` and the key is removed from the config.

## Tools

- `disabled_tools` (list of strings, optional) — names of agent tools that should not be registered.
  Omit the key to enable every tool. The **Tools** group of the Agent settings page has a switch
  per tool. See [[agent-tools-and-rag]] for the available tool names.
- `tool_config` — per-tool settings:
  - `web_search`:
    - `api_key` (string, optional) — Brave Search API key. With it, `web_search` searches with
      Brave (see [[agent-tools-and-rag#web-search]]).
    - `max_results` (number, default `5`) — maximum Brave search results returned.
    - `provider_search` (boolean, default `false`) — without a Brave key, let the selected
      provider search the web itself (Anthropic, OpenAI), billed by the provider per search.
      The **Use the provider's own web search** switch in the Agent settings. Written only
      when on.
  - `web_fetch`:
    - `max_output_chars` (number, default `100000`) — maximum characters returned by a single
      `web_fetch` call. A longer page is cut and ends with a notice saying so.

## Reviewing edits

- `review_edits` (boolean, default `true`) — whether the agent's changes to the text of a note
  (`edit_note`, `append_note`, `update_note`) are staged for your review instead of written to the note at once.
  `false` makes them write immediately. It is the **Review edits** switch in the **Note edits**
  group of the **Agent** page of the settings, which cannot be turned off while changes wait for review. See
  [[ai-agent#reviewing-edits]] and [[agent-tools-and-rag#reviewed-edits]].
- `brain_folder` (string, optional, not written while unset) — a folder (relative to the cave
  root, e.g. `Brain` or `work/brain`) that belongs to the agent: while `review_edits` is on, its
  changes to the text of notes in it, at any depth, are written at once. Spaces around each part,
  extra `/` and `.` parts are ignored (`./Brain/` is `Brain`), and the folder is matched by name
  ignoring case; a blank value, `/` or `.` means none. It is the **Brain folder** picker on the
  **Agent** page of the settings, under **Review edits**, which lists **None** and the cave's
  existing folders and saves at once; a value written by hand is kept until another folder is
  picked. Changing it starts a new conversation. See [[ai-agent#brain-folder]].

## RAG

The `rag` block configures retrieval-augmented generation over your cave. Retrieved context is only
injected in `ask` mode. See [[agent-tools-and-rag]] for how the vector index is built and updated.

- `enabled` (boolean, default `true`) — whether RAG is active (**Note context** in the settings).
- `top_n` (number, default `5`) — the most passages added to one message in `ask` mode, and
  the number of `semantic_search` results when the agent asks for no count (**Passages per
  message**).
- `min_score` (number, default `0.3`, 0–1) — the lowest similarity a passage needs to be added
  (**Minimum score**). A higher value adds less, and only closer matches.
- `max_context_chars` (number, default `6000`, 500–50000) — the most characters of note text
  added to one message (**Max context characters**).
- `embedding_model` (string, optional) — `fastembed` model identifier (for example
  `AllMiniLML6V2`). When omitted (or `null`), the built-in default embedding model is used.

# Keys not written by hand

An `active_cave` key is never written into a cave's `config.yml`: the path of the open cave is
runtime state, and the last-open cave path is kept by the app, outside any cave.

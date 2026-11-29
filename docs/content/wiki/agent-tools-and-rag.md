---
title: Agent Tools and RAG
category: AI Agent
tags: [agent, tools, rag, configuration]
---

In Agent mode the AI agent works through a set of tools that read and modify your cave, and in Ask mode it draws on a local retrieval index built from your notes. This page lists the available tools, explains how to disable individual ones, and describes how retrieval (RAG) is built and kept up to date. For provider setup and the difference between the modes, see [[ai-agent]].

# Tool catalog

The agent has access to the following tools. Read-only tools are available in both modes; the tools that change your cave are available only in Agent mode.

| Tool | What it does |
|------|--------------|
| `read_note` | Read a note by slug, or the currently active note: its text (up to 2000 lines at a time), tags, favorite flag, icon, created and modified dates, headings and backlinks |
| `list_notes` | List notes with their path, last-modified date and tags; narrowed by part of the name, a folder (with its subfolders), a folder to leave out (with its subfolders), a tag or the notes changed since a date (`YYYY-MM-DD`, from the start of that day, or `YYYY-MM-DD HH:MM:SS`, in local time), sorted by name or most recently modified first; at most 200 notes unless the agent asks for more |
| `create_note` | Create a new markdown note in the cave, optionally with tags, as a favorite, with an icon or a presentation template |
| `update_note` | Replace the entire body of a note, or set its tags, favorite flag, icon or presentation template without touching the body |
| `edit_note` | Find and replace text within a note's body |
| `append_note` | Add text at the end of a note's body (or the active note's), after one blank line |
| `delete_note` | Delete a note from the cave |
| `move_note` | Rename a note, move it to another folder, or both; links to a renamed note are updated |
| `create_folder` | Create a new folder in the cave |
| `move_folder` | Rename a folder, move it under another parent, or both |
| `delete_folder` | Delete a folder and all its notes |
| `open_daily_note` | Open or create a daily note — today's, or any date passed as `YYYY-MM-DD` |
| `list_folders` | List all folders in the cave |
| `list_templates` | List the cave's note [[templates]] |
| `list_tags` | List all note tags, from frontmatter and `#tags` in the text, with the number of notes carrying each tag |
| `list_broken_links` | List the wiki-links that point to no note or heading, each with the notes that contain it |
| `search_content` | Search inside note bodies (full-text); at most 50 notes unless the agent asks for more |
| `semantic_search` | Find passages of notes related to a query by meaning, using the retrieval index: each result names the note, the heading the passage is under, its first line and a snippet of its text |
| `list_todos` | List todo checkboxes from notes, with optional filtering |
| `toggle_todo` | Toggle the completion status of a todo checkbox in a note |
| `use_skill` | Load the full instructions of a [[skills-and-tasks|skill]] by name |
| `read_agent_doc` | Read one of the agent's own [[skills-and-tasks|skills or tasks]] |
| `write_agent_doc` | Create or update one of the agent's own skills or tasks |
| `web_fetch` | Fetch a webpage and return its content as markdown |
| `web_search` | Search the web: with Brave Search, or with the provider's own search (see [[#web-search]]) |

`create_note` accepts an optional template slug, so the agent can seed new notes from your [[templates]]. The tags `read_note`, `list_notes` and `list_tags` report, and the tag `list_notes` filters by, are all of a note's tags: its frontmatter `tags` and the `#tags` in its text (see [[notes-and-markdown#tags]]), in lowercase. The tags the agent gives `create_note` or `update_note` are the note's whole frontmatter tag list: they are stored trimmed, lowercased and without a leading `#`, without duplicates, and an empty list removes every frontmatter tag; a `#tag` in the text stays until the agent edits the text. These changes touch only their own keys in the note's frontmatter, so your own keys and comments stay as they are. `append_note` keeps the note's line endings; to add to a daily note, the agent opens it with `open_daily_note` and then appends to it. `read_note` reads a long note in parts: it returns the first 2000 lines, says how many lines the note has, and lists the note's headings with their line numbers, so the agent can read on from a line or jump to a section. Line numbers count the note's text only, not its frontmatter. When `list_notes` or `search_content` finds more notes than it returns, it tells the agent how many matched, so the agent can narrow its search. A few tools are registered only when their requirements are met: `web_search` needs a Brave Search API key or a provider that searches the web itself (see [[#web-search]]), and `semantic_search` needs retrieval to be enabled (see below). `web_fetch` is always available and needs no API key.

When a tool call fails, the agent is told why, for example "Note not found: meeting" or "Text to replace not found in note", so it can correct the call and try again. These messages name notes and folders, never your API keys.

> [!WARNING]
> In Agent mode the agent can create, edit, move, and delete notes and folders. These actions write to your files. Review what the agent proposes, and keep your cave under version control or backed up if you let the agent make changes unattended.

`delete_note` and `delete_folder` never run without your approval: before each call the chat asks you, and a call you deny reaches the agent as declined by you, not as a failed tool, with nothing deleted. A call naming a note or folder that does not exist is not asked about; the agent gets the tool's own error. A folder that cannot be read is not deleted, and the agent is told so. See [[ai-agent#approving-deletes]].

# Web search {#web-search}

`web_search` has two sources, and the agent sees the same tool either way:

- **Brave Search**, when a Brave Search API key is set in the **Tools** group of the **Agent** settings page. Granit runs the search and returns up to **Max search results** results (5 by default). The key wins whichever provider you chat with.
- **The provider's own search**, when no key is set, **Use the provider's own web search** is on (it is off by default) and the selected provider is Anthropic or OpenAI. The provider runs the search itself and answers with the pages it found. Anthropic searches at most 5 times per request; OpenAI decides how many searches to run. Each search is billed by the provider, on top of the tokens.

With neither, the agent has no web search. Gemini, Mistral, OpenRouter, Ollama and OpenAI-compatible endpoints search only through Brave. The **web_search** entry in the settings says which source is in effect.

A search shows in the chat like any other tool call: "Searching the web for “…”…" while it runs, then its line in the conversation. The pages the answer cites become links after the sentences that cite them, and open in your browser.

Web search changes nothing in your cave, so it is available in Ask mode too. A model or account of Anthropic or OpenAI that cannot use the provider's search fails the request with the provider's error in the chat; turn **Use the provider's own web search** off, or switch `web_search` off (see [[#disabling-tools]]), to chat with it.

# Reviewed edits {#reviewed-edits}

With `agent.review_edits` on (the default, see [[configuration]]), `edit_note`, `append_note` and `update_note` do not write the note's text: they stage the new text, and the note on disk keeps its old text until the change is kept. The agent is told so in its tool results (`"staged": true`) and in the [[system-prompt|default system prompt]]. Several edits to the same note in one conversation add up to one set of changes against the text the note had before the first of them.

- `read_note` returns the staged text of a note that has unreviewed changes and says so, so the agent's next edit builds on its earlier ones. The other read tools (`search_content`, `list_todos`, `semantic_search`) read the notes on disk and do not see staged text.
- Only the text is staged. A tags, favorite, icon or presentation change in `create_note` or `update_note` is written at once (and leaves the staged text keepable), as are creating, renaming, moving and (once you approve it) deleting notes and folders, `open_daily_note`, `toggle_todo` and `write_agent_doc`. The agent's `toggle_todo` refuses a note that has unreviewed changes; the agent changes such a checkbox with `edit_note`, which is staged with the rest.
- Notes in the [[ai-agent#brain-folder|brain folder]] (`agent.brain_folder`) are the exception: their text is written at once and the tools return `"staged": false`, unless the note already has staged changes. The three tools' descriptions name the folder.
- Renaming or moving a note keeps its staged changes; deleting it drops them. Staged changes are kept in memory only, so Granit asks what to do with them before another cave opens or the app closes.

You keep or reject the staged changes in the note itself; see [[ai-agent#reviewing-edits]].

With `review_edits` off, these tools write the note at once.

# Disabling tools {#disabling-tools}

You can keep specific tools from being registered with their switches in the **Tools** group of the **Agent** settings page, which also holds the Brave Search API key, the provider search switch and the limits of `web_search` and `web_fetch`. A disabled tool is never offered to the model, regardless of mode. For example, you might disable `delete_note` and `delete_folder` to keep the agent from removing anything. The switches write the `disabled_tools` list of the cave's config — see [[configuration]].

Note that switching to Ask mode already removes every cave-modifying tool, so `disabled_tools` is mainly for restricting Agent mode further.

> [!NOTE]
> Earlier versions had `search_notes`, `rename_note` and `rename_folder`; `list_notes`, `move_note` and `move_folder` replace them. A `disabled_tools` entry with an old name is ignored and does not disable the new tool, so switch the new one off if you want it off. A system prompt, skill or task of your own that names an old tool is not rewritten: change it to the new name.

# Retrieval (RAG)

In Ask mode the agent answers from your notes using retrieval-augmented generation. Your notes are embedded into vectors locally, on the CPU, using [fastembed](https://github.com/qdrant/fastembed) — no external service is involved and your note content does not leave your machine for embedding. The resulting vectors are cached in `.granit/embeddings.bin` inside the cave so they do not have to be recomputed on every launch.

The embedding model reads only the first few hundred words of a text, so a note is indexed in passages of at most about 200 words each. A note that short is one passage. A longer one is split along its headings: a section that fits is one passage. A section that is too long is split between its paragraphs, lists, tables and code blocks, and a code block is cut only when it alone is too long. Each passage is embedded together with the note's title and the headings it lies under (for example `Volvo > Service > Brakes`), so a passage deep in a long note is found as easily as its opening. The note's frontmatter is never embedded.

`semantic_search` returns at most two passages of any one note, so a single long note cannot fill the results. Its `line` is the passage's first line, counted like `read_note` counts lines, so the agent can read on from there.

> [!NOTE]
> Caches written before the passage index are discarded: the first time a cave opens after the update, every note is embedded again in the background. Until that has finished, `semantic_search` and Ask mode find nothing, or only the notes embedded so far.

In Ask mode, each message you send is searched for in the index, and the passages that match it are added to the request, not whole notes. Only passages scoring at least the minimum score are added, best first, at most two of any one note, and only as many as fit in the size limit: a passage that does not fit is left out whole, never cut. A message that matches nothing, such as "hi", gets no note context at all. Each passage reaches the model headed by its note as a wiki-link, the headings it lies under and its first line, for example `[[volvo]] > Service > Brakes (line 12)`, so the model can link to the note and read the whole of it with `read_note`. The default system prompt explains this to the model; a cave whose `system.md` was seeded before keeps its own wording until you reset it (see [[system-prompt]]). Passages come from the notes on disk; an agent edit still waiting for review is not in them.

The **Embeddings (RAG)** group of the **Agent** settings page holds the settings:

| Setting | Key | Default | What it does |
|---|---|---|---|
| **Note context** | `rag.enabled` | on | Builds the index and adds passages in Ask mode. |
| **Passages per message** | `rag.top_n` | 5 | The most passages added to one message. |
| **Minimum score** | `rag.min_score` | 0.30 | Passages scoring below this are left out (0–1). |
| **Max context characters** | `rag.max_context_chars` | 6000 | The most note text added to one message (500–50000). |
| **Embedding model** | `rag.embedding_model` | built-in | Changing it embeds every note again. |

With the built-in model, the passage that answers a question typically scores between 0.3 and 0.65, and the best passage for a question your notes say nothing about stays below about 0.2. Raise the minimum score if unrelated passages show up; lower it if a short question on a short note finds nothing. Changing the passage count, the minimum score or the size limit starts a new conversation, as other agent settings do, but embeds nothing again.

The same index also powers the `semantic_search` tool, which is available in **both** modes whenever retrieval is enabled. In Agent mode, where no context is injected automatically, this is how the model finds notes by meaning on its own initiative; in Ask mode it lets the model dig beyond the automatically added passages. The [[system-prompt|default system prompt]] explains this arrangement to the model, and only when it is actually true.

The index is built or rebuilt in the background when a cave is opened or when the RAG configuration changes. After that it is updated incrementally as you work: creating, saving, renaming, or deleting a note updates only that note's passages (all of them together) rather than rebuilding the whole index. The same goes for what the agent writes: a note it creates, a change it writes at once (to a page of its brain folder, or any note while edits are not reviewed), a note it renames or deletes. A change waiting for your review is not indexed until you keep it. A changed note is embedded again about half a minute after its last change, so several saves in a row cost one update. On open, only notes changed since they were last embedded are embedded again.

> [!NOTE]
> Retrieval context is injected automatically only in Ask mode. In Agent mode the model gathers information through the tools above — including `semantic_search` — instead. See [[ai-agent]] for the mode distinction and [[configuration]] for the RAG settings.

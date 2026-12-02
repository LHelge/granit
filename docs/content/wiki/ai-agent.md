---
title: AI Agent
category: AI Agent
tags: [agent, providers, configuration]
---

Granit includes an integrated AI agent that runs alongside your notes. It connects to a language-model provider of your choice, streams its responses into the chat panel, and can either answer questions about your cave or act on it directly. This page covers the chat panel, choosing a provider and model, and the difference between the two operating modes. For the tool catalog and retrieval settings, see [[agent-tools-and-rag]].

# The chat panel

The chat panel sits on the right of the window. Show or hide it with the chat button at the top right of the note (in the icon rail while the settings are open) or `Cmd/Ctrl+Shift+A`; whether it is shown is saved per cave. Drag its left edge to resize it.

Type a message in the box at the bottom and press Enter (or the send button) to send it; Shift+Enter starts a new line. While a reply is running, the send button becomes a stop button that ends the reply and keeps what has arrived, in the chat and in the agent's memory of the conversation. Typing `/` at the start lists the built-in commands and your [[skills-and-tasks#tasks|tasks]]: the arrow keys move through the list, Enter picks the highlighted entry and Escape closes it. The keyboard shortcuts dialog (the keyboard button in the icon rail) lists these keys under **Chat**. The panel's header switches between the **Ask** and **Agent** modes, and its **New conversation** button starts over with an empty history; the provider, model and [[#reasoning|reasoning]] pickers sit under the input.

Built-in commands are run by Granit itself and never sent to the model. There is one:

- `/clear` starts a new conversation, exactly like the **New conversation** button: it stops a running reply, empties the chat and the agent's memory of it, and deletes the saved conversation. Changes waiting for your review and attached notes stay. Type it alone and press Enter; it works while a reply is running too (you can type in the input then, but anything else is sent only once the reply has ended). `/clear` followed by more text is not the command: it is sent as a message, or to a task named `clear` if you have one. A task named `clear` is otherwise hidden behind the command in the `/` list; its **Run task** button still runs it.

Changing the provider, the model, or the mode stops a reply that is still running and clears the conversation, because the agent starts fresh with the new setup.

## Conversation memory {#conversation-memory}

Within a conversation the agent remembers not only what was said but also what it did: the notes it read, the searches it ran and the results it got, and the changes it made. A follow-up question can build on that without the agent reading the same notes again. A reply you stop is remembered as the text that had arrived, without its tool calls; a reply that fails is not remembered.

How much is kept is set by **Max history** on the **Agent** page of the settings (`agent.max_history`, see [[configuration]]), counted in messages, where every tool call and tool result counts as one. When the limit is reached, the oldest exchanges are forgotten whole. The memory lasts until **New conversation** or a change of provider, model or mode; see [[#saved-conversation]] for what happens when you open another cave or quit Granit.

## The conversation is saved with the cave {#saved-conversation}

Each cave keeps its current conversation. When you open the cave again, after opening another one or restarting Granit, the chat is back as you left it: the messages, tool calls, errors and thoughts (folded), scrolled to the bottom, with links pointing at the notes as they are now; the agent remembers what was said and done, and the context meter goes on from where it was. There is one conversation per cave and no list of earlier ones.

It is saved after every reply that finishes, is stopped or fails, in `.granit/conversation.json` inside the cave. Opening another cave, closing the window or quitting while a reply is running stops it and keeps what had arrived. **New conversation** deletes the file, and so does anything else that clears the chat: a change of provider, model or mode, or of another agent setting (except the [[#reasoning|reasoning effort]], which keeps the conversation). A conversation comes back only when the cave's selected provider type, model and mode are the ones it was held with; if they changed (for example by editing `config.yml` by hand), it is dropped and the file deleted. A file Granit cannot read back (damaged, or from another version) is ignored and removed; the cave opens as usual.

What does not come back: a reply that was still running, changes waiting for [[#reviewing-edits|review]], attached notes, and a delete question that was waiting for an answer. The file is limited to 2 MB: a very long conversation is saved whole as you see it, but the agent's memory of it is shortened, the oldest exchanges first. The file is part of the cave, so it is included in [[backups]] and in anything else that copies the cave (a sync service, git) — the conversation can quote whole notes, including ones you later deleted. There is no setting to turn saving off.

## Context meter {#context-meter}

Everything the agent remembers is sent to the model again with every message, so a long conversation fills the model's context. After the first reply, a small meter next to the send button shows how full it is: a thin bar and a percentage such as `42%` when Granit knows the model's context size, turning to the warning colour from 80 %, or just the token count (`18.4k`) for a model it does not know. Hover it for the details: the context in tokens, the input (and how much of it came from the provider's cache), output and reasoning tokens of the whole conversation, and an estimated price when one is known for the model. Providers that report no token counts, as Ollama and many OpenAI-compatible servers do while streaming, show no meter. It starts over with the conversation; a stopped or failed reply leaves it as it was.

When the conversation no longer fits, the provider refuses the message and the chat says the conversation is too long; start a **New conversation** to go on.

Granit asks every hosted provider (all but Ollama and an OpenAI-compatible endpoint) to cache the unchanged start of each request (the instructions, the tools and the earlier turns), so a long conversation is not paid for in full on every message where the provider supports it. There is no setting for it.

## Attaching notes

Above the input, the open note is offered as a chip with a `+` button. Attaching it adds the note's current text — including edits not yet saved — and the text selected in the editor at that moment to every message you send, so the agent can work with exactly what you are looking at without being asked to read it. The conversation shows only what you typed.

Attach as many notes as you like, one chip each; remove one with its `×`. Attachments stay until you remove them or open another cave. Templates are never offered.

# Choosing a provider

The agent supports seven kinds of providers. You configure one or more of them on the **Providers** page of the settings (**Add provider**, then the type, an optional name to tell similar entries apart, and its URL or API key), and pick the active one under the chat's input. Each provider is shown with its type's logo there and in the settings' type picker, so a provider you have renamed is still recognisable; an OpenAI-compatible endpoint gets a plug.

- **Ollama** — a local model server running on your own machine. Free, private, and offline. Defaults to `http://localhost:11434`; set a custom base URL if Ollama runs elsewhere. No API key required.
- **Anthropic** — Claude models via the Anthropic API. Requires an API key.
- **OpenAI** — OpenAI's models via OpenAI's own API. Requires an API key.
- **Gemini** — Google's Gemini models via the Gemini API. Requires an API key (from Google AI Studio).
- **Mistral** — Mistral models via the Mistral API. Requires an API key.
- **OpenRouter** — models of many vendors through one OpenRouter account. Requires an API key. Its model list is long and sorted by name, so each vendor's models stand together. Some of its models cannot use tools; with one of those the reply fails with OpenRouter's reason.
- **OpenAI-compatible** — any other endpoint that speaks the OpenAI API, such as a self-hosted or third-party server. Set its base URL plus an API key.

> [!TIP]
> Ollama is the zero-cost option. It runs entirely on your hardware, needs no API key, and keeps your notes on your machine. If you want to try the agent without signing up for a paid service, install Ollama, pull a model, and point Granit at it.

> [!NOTE]
> Provider settings, including API keys, are stored per cave in that cave's `.granit/config.yml`. Keys are not shared between caves and are never written into your note files. See [[configuration]] for the full settings layout.

# Selecting a model

Once the chat panel is shown, Granit asks the active provider for the models it offers and lists them in the model picker. The choices are therefore dynamic: with Ollama you see the models you have pulled locally, and with a hosted provider you see the models that account can access. If the provider cannot be reached, the picker says the models are unavailable, with the reason on hover. If no model is selected, the agent falls back to a provider-specific default.

Click the model picker to open the list above it, with the cursor in a **Search models** field. Typing narrows the list to the models whose name or id contains what you typed, ignoring case; a search that finds nothing says **No models match**. Up and Down move through the list, Enter or a click picks the highlighted model, and Escape or a click outside closes the list without a change. The model in use has a check mark and is highlighted and scrolled into view when the list opens. Where a model's name differs from its id, the id is shown muted at the right of its row.

Models that cannot chat are left out of the list: embedding, speech (text-to-speech, transcription, Whisper), image and video generation, moderation, and similar models that some providers list beside their chat models (OpenAI and Gemini especially, and the embedding models you may have pulled into Ollama). Granit recognizes them by words in their ids, such as `embed`, `tts`, `whisper`, `dall-e`, `image` or `moderation`. OpenRouter's list is not narrowed this way: it lists only models that answer in text, including some that can also make images. The model in use always stays in the list, even if it is one of these.

# Ask mode and Agent mode

The agent operates in one of two modes, switched with the mode picker in the chat panel.

- **Ask mode** is for questions about your existing notes. The passages of your notes that match each message are added to it as context, so the model can answer from what you have written. Ask mode is read-only — it does not modify your cave.
- **Agent mode** gives the model the full toolset, so it can create, edit, move, and delete notes and folders, manage daily notes and todos, search, and fetch from the web. No retrieval context is injected automatically in Agent mode; the model gathers what it needs through tools instead, including semantic search over the retrieval index.

The agent is told which mode it is in, so it will not offer edits it cannot perform in Ask mode. The retrieval mechanism and the available tools are described in [[agent-tools-and-rag]].

# Reviewing edits {#reviewing-edits}

When the agent changes the text of a note, the change is not written to the file. It waits for you, and the note shows a review in place of the editor:

- A bar at the top says how many changes there are and how many lines they add and remove, with **Reject all** and **Keep all** for the whole note and arrows to step through the changes.
- Each change is a card with the lines around it: removed lines are struck through on a red tint with a `−` in the margin, added lines are on a green tint with a `+`, and where a single line was reworded the changed words are marked. The text is the note's Markdown source. **Keep** writes that one change to the note; **Reject** drops it.

While any note has changes waiting, the chat panel shows a card above the input: **N notes to review**, each note with the lines its changes add and remove. Click a note to open it and see its review, or use the card's **Reject all** and **Keep all** to decide everything at once. The card stays when you start a new conversation or switch model, because the changes belong to the cave and not to the conversation.

The note on disk only changes when you keep something, and a rejected change leaves no trace. When no change is left, the editor comes back. While the review is shown the top bar says "Edited by the agent" and find and copy are off; the title, icon and tags can still be edited.

| Key | Action |
|---|---|
| `Cmd/Ctrl+Down` | Next change |
| `Cmd/Ctrl+Up` | Previous change |
| `Cmd/Ctrl+Enter` | Keep the current change |
| `Cmd/Ctrl+Backspace` | Reject the current change |

Things to know:

- Your own unsaved edits are written before a message goes to the agent, so it works on the note as you see it.
- If the note changes on disk after the agent edited it (for example a todo ticked from the sidebar), the changes no longer fit and can only be rejected; ask the agent again. **Keep all** in the chat keeps the other notes and leaves such a note on the card with the reason.
- Only changes to a note's text are reviewed. Creating, renaming, moving notes, and ticking todos, happen at once; deleting asks first (see [[#approving-deletes]]).
- Unreviewed changes are kept in memory only. Before another cave opens or Granit closes, it asks whether to keep them all or discard them. A backup cannot be restored while changes wait for review.
- To have the agent's edits written at once instead, turn off **Review edits** in the **Note edits** group of the **Agent** page of the settings (`agent.review_edits`, see [[configuration]]). Like other agent settings, changing it starts a new conversation.

What the agent's tools see of staged text is described in [[agent-tools-and-rag#reviewed-edits]].

# The brain folder {#brain-folder}

A brain folder is a folder of the cave that belongs to the agent: its own knowledge base of pages it writes from your notes, such as people, projects, topics and decisions. Pick it in **Brain folder** in the **Note edits** group of the **Agent** page of the settings, right under **Review edits** (`agent.brain_folder`, see [[configuration#reviewing-edits]]): the list holds the cave's folders, so create the folder in the explorer first. **None**, the default, means there is no brain folder; the cave root cannot be one. A configured folder that no longer exists stays listed and selected until you pick another.

- With **Review edits** on, the agent's changes to the text of a note in the brain folder, or in any folder below it, are written at once. Its changes to every other note still wait for your review.
- The folder is matched by name, ignoring case: `Brain` holds `Brain/Alex Morgan.md` and `brain/projects/Garden.md`, but not `Brainstorm/Ideas.md`.
- A note that already has a change waiting for review keeps being reviewed, even if it is moved into the brain folder or the setting changes meanwhile. A note moved out of the folder is yours again: the agent's next change to it waits for review.
- Deleting a note or folder in the brain still asks first (see [[#approving-deletes]]).
- The brain folder is an ordinary folder: it shows in the explorer, with a brain icon instead of the folder icon (see [[explorer#notes]]), and links, backlinks, tags and search work across it and your notes. A note can only be created in a folder that exists, so if the brain folder is deleted (or a subfolder of it is needed), the agent creates it first (with `create_folder`).
- The setting is a name, not a link to the folder: if you rename or move the folder, change the setting too.
- Note names are unique across the whole cave, so a brain page cannot share a name with one of your notes. The agent is told that a name already taken outside the folder is your page for that subject, which it links to instead of making a second page.

With a brain folder set, the default system prompt tells the agent about it in Agent mode. A cave whose `system.md` was written before the setting existed does not get that text by itself; [[system-prompt#brain-folder]] has the block to paste. Changing the setting starts a new conversation, like other agent settings.

[[second-brain]] shows how to put a brain to work: a skill with its conventions and tasks to copy that build it from your notes and from outside sources you hand it (a web page, a pasted email or chat), prepare a meeting from it and check it.

# Approving deletes {#approving-deletes}

A delete cannot be undone, so before the agent deletes a note or a folder it asks you. The reply pauses, the status line says **Waiting for you…**, and a card above the message box says what would go: "Delete the note Volvo?", or for a folder everything in it, since deleting a folder removes all of it: "Delete the folder Projects/Old with 3 notes, 40 other files and 2 folders?" (images, attachments and hidden files and folders count too; "empty" means there is nothing in it at all). If the chat panel is hidden, it opens for the question.

In a note's question the note's name is a link: click it to open the note and look at it before you answer. The question keeps waiting meanwhile.

- **Delete** deletes it, and the reply goes on.
- **Deny** leaves everything as it is. The tool call's line ends in "— denied", and the agent is told that you declined, so it carries on without it. Escape on the card denies too.

If you were in the chat when the question came, **Deny** has the focus, so Enter or Escape picks it; if you were typing in a note, the focus stays there and your keys go to the note, never to the card. After you answer, the focus goes back where it was.

If the agent deletes several things in one reply, it asks about each in turn. A question can wait as long as you like; the reply does not time out meanwhile. Stopping the reply, starting a new conversation, changing the provider, model or mode, opening another cave or restoring a backup counts as Deny, and nothing is deleted afterwards. If the note or folder the agent names does not exist, there is nothing to ask and the agent is told so; if a folder cannot be read, it is not deleted, you are not asked, and the agent is told why. There is no setting to skip the question; to keep the agent from deleting at all, disable the two tools (see [[agent-tools-and-rag#disabling-tools]]). In Ask mode the agent has no delete tools.

# Making it yours

The agent's behavior is customizable through files in your cave:

- The [[system-prompt]] is a Tera-templated file holding the agent's standing instructions, edited on the **Agent** page of the settings.
- [[skills-and-tasks|Skills]] teach the agent reusable workflows it loads on demand.
- [[skills-and-tasks#tasks|Tasks]] are reusable prompts you invoke with `/task-name` in the chat.

Skills and tasks are managed from the **Agent files** tab of the [[explorer]] sidebar. The **Agent** settings page also holds the conversation limits (**Max history**, **Max turns**), retrieval, and the tool switches.

# Streaming responses {#streaming-responses}

The agent streams its output, and the chat formats it as it arrives: headings, lists, tables, and code blocks take shape while the model is still writing. You can select and copy text across messages. Your own messages are bubbles on the right, each tool call is one compact line, and errors are set apart as blocks, so in Agent mode you can follow what the agent is doing in real time; when a tool changes notes, the sidebar and the open note follow.

While the agent works and no text is arriving, a line with a spinner right below the last entry of the chat says what it is doing (in a long conversation that is just above the message box, and it stays there while you scroll back): **Thinking…** while the model works, or what a running tool does, such as "Reading Volvo…", "Searching notes for “brakes”…" or "Fetching example.com…" ("Running 3 tools…" when several run at once). It goes away while reply text arrives, comes back when the agent moves on to a tool, and goes when the reply ends. A tool call's line appears in the chat once the call has finished; a call that failed ends in "— failed", and the agent is told it failed, so it can try something else. A call that was still running when you stopped the reply, or when the reply failed, ends in "— stopped": it may already have changed a note.

Wiki-links in a reply are clickable: a plain click opens the note, or the heading for an anchor target, while a link to a note that does not exist shows as plain text. Web and mail links (`http`, `https` or `mailto`) open in your browser or mail app; any other link, such as a `file:` link, does nothing when clicked. Task checkboxes in replies are display only.

# Reasoning {#reasoning}

Reasoning models think before they answer, and Granit shows that thinking. While the model thinks, the last lines of its thought appear in a muted block under **Thinking…**, at most four lines, the newest at the bottom. When the model moves on to its answer or a tool, the thought becomes one muted line in the chat, "Thought for 12 s" ("Thought for 1 min 5 s" from a minute), above what follows. The time counts from when the model started on it (your message was sent, or the tool before it finished) until it moved on, so it includes the wait for the model's first word. Click the line to read the whole thought under it, and click it again to fold it away. A model that thinks between tool calls gets one line per thought, in order. Some providers send only a summary of the thinking, or none at all: then the line has nothing to open. A stopped or failed reply keeps the thoughts that arrived; a new conversation clears them with the rest of the chat. The thinking never becomes part of the reply text.

How hard the model thinks is picked in the chat, with the reasoning picker (a brain icon and the effort's name) right of the model picker under the input: **Auto** leaves it to the model and provider, **Off** asks the model not to think, and **Low**, **Medium** (the default) and **High** ask for more or less effort. The picker offers only what the selected model takes, as Granit's built-in model list describes it: a model that cannot stop thinking has no **Off**, one with a single level offers just that, and a model that does not reason, or one the list does not know (such as a model of an OpenAI-compatible server), shows no picker at all and is sent nothing. For an Ollama model the list does not describe, Granit asks Ollama whether the model can think: if it can, the picker offers **Auto**, **Off** and **On**. When the model in use does not take the effort you chose, it runs at the nearest one it does (**Medium** where it has it, else **Auto**), and the picker shows that; your choice is kept for the models that take it. The choice is saved with the cave and applies from the next message: the conversation stays, and a reply that is running goes on as it started. See [[configuration]] for the `agent.reasoning` key.

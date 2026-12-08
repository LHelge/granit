---
title: Notes & Markdown
category: Notes & Writing
tags: [markdown, notes, editing]
---

Every note in a cave is a plain Markdown file. Granit opens it in a live-preview editor, where you read and write in the same place. The filename stem is the note's title and identity — see [[cave-rules]] for the full naming model. This page covers the editor, the note header, and the frontmatter fields Granit understands.

# The live-preview editor

A note opens in one editor that is both the reading and the writing view. Markdown is formatted as you type: headings take their size, emphasis and inline code are styled, lists and blockquotes indent, tables render as a grid, fenced code blocks are highlighted for common languages, task-list items show checkboxes, and [GitHub alerts](https://docs.github.com/en/get-started/writing-on-github/getting-started-with-writing-and-formatting-on-github/basic-writing-and-formatting-syntax#alerts) (`> [!NOTE]` and friends) get a colored bar and title. The Markdown markers themselves — `**`, `#`, `[[`, and so on — are hidden and appear only around the caret, so you edit the source wherever you are typing and see the formatted result everywhere else.

Hover a heading to fold the section under it. Clicking a link follows it; see [[wiki-links#following-links]].

The editor font is the **Note font** of the settings, see [[themes]]. Code keeps the theme's monospace font.

## Saving is automatic

You never need to save manually. Granit writes your changes two seconds after typing pauses, and at once when you press `Cmd/Ctrl+S`, open another note, click outside the editor, switch caves, or close the window. A note you opened but did not change is never written, and neither is one you typed in and then changed back.

The bar above the note shows whether it has unsaved changes (**Saved**, **Edited**, or the error of a failed save). If a save fails, the note stays open with its edits instead of switching to another note or cave, so nothing you typed is lost.

# The note header

A bar stays fixed above the note. On its left it shows where the note is — its folder path and name — and the save state; on its right are the **Find and replace**, **Copy**, **Present** (see [[presentations]]), **Favorite** (the star, see [[explorer#favorites]]), and chat buttons.

Below the bar, the note is laid out as a page: a centred column, at most 680 pixels wide, that starts with the note's metadata and scrolls with the text. The metadata is edited in place rather than as raw YAML:

- **Icon** — click it to pick one from a searchable grid, or choose **Remove icon**.
- **Title** — click it to rename the note. Enter or clicking away applies the new name, Escape cancels. A rename also rewrites every wiki-link pointing at the note (see [[cave-rules]]).
- **Tags** — each tag is a pill; click it to show the tag in the Tags tab, hover it for its remove button. Click **Add tag**, type, and press Enter or a comma to add one; clicking elsewhere adds what you typed too. Tags are trimmed and lowercased, and a leading `#` is dropped, so typing `#work` adds `work`. The pills are the frontmatter `tags` list only; a `#tag` written in the text is not shown as a pill (see [[#tags]]).
- **Dates and length** — one line with the created and modified dates, word count, and reading time.
- **Backlinks** — the same line ends with the number of notes that link to this one; click it to list them, and click one to open it.

A header change saves the editor's pending edits first, then changes only its own frontmatter field.

# Editing shortcuts

- **Structure** — `Enter` continues lists and task lists; on an empty item it ends the list. `Tab` and `Shift+Tab` indent and outdent list items, and move between cells in a table.
- **Formatting** — `Cmd/Ctrl+B` bold, `Cmd/Ctrl+I` italic, `Cmd/Ctrl+U` underline, `Cmd/Ctrl+E` inline code, `Cmd/Ctrl+Shift+X` strikethrough, `Cmd/Ctrl+Shift+H` highlight, each toggled on the selection.
- **Links and tasks** — `Cmd/Ctrl+K` wraps the selection as a wiki-link (a selected URL becomes a Markdown link instead) or inserts an empty `[[]]`. `Cmd/Ctrl+Shift+K` inserts a link to today's [[daily-notes|daily note]], `[[YYYY-MM-DD]]`, at the caret or in place of the selection. `Cmd/Ctrl+L` toggles the task checkbox on the current or selected lines, turning a plain list item into a task.
- **Lines** — `Alt+Shift+Up` / `Alt+Shift+Down` move lines, `Cmd/Ctrl+Shift+D` duplicates them.
- **Select next** — `Cmd/Ctrl+D` selects the word at the caret, then moves the selection to its next occurrence.
- **Undo** — `Cmd/Ctrl+Z` undoes, `Cmd/Ctrl+Shift+Z` redoes.
- **Completion** — typing `[[` completes note names (see [[wiki-links#writing-links]]), typing `> [!` at the start of a line offers the five alert types, and typing `#` offers the cave's tags (see [[#tags]]).

The keyboard button at the bottom of the icon rail opens the full list, read from the app's own key bindings.

# Find and replace

`Cmd/Ctrl+F`, or the search button in the bar above the note, opens a find bar under it. It starts with the selected text when the selection is on one line, else with the last search. Matching ignores case. Enter and `Shift+Enter` step to the next and previous match, as do `Cmd/Ctrl+G` and `Cmd/Ctrl+Shift+G`, which also work with the bar closed. In the replace field, Enter or **Replace** replaces the current match and **All** replaces every match in one undoable step. Escape closes the bar.

# Copying a note

The copy button in the bar above the note puts the note on the clipboard as rich text. Pasting into Word, Teams, or an email keeps headings, lists, and formatting; pasting into a plain-text target yields the raw Markdown instead. Unsaved edits are included; frontmatter is not.

Because wiki-links only mean something inside your cave, they are flattened to their visible text in the copied rich text, while regular web links stay clickable. Task checkboxes are converted to ☐/☑ symbols so their state survives the paste.

# Frontmatter

Notes may begin with a YAML frontmatter block delimited by `---`. The editor never shows it; the note header edits the fields Granit understands:

- `tags` — a list of strings, indexed cave-wide with the `#tags` in the text (see [[#tags]]) and surfaced in the Tags tab of the [[explorer]].
- `created_at` / `modified_at` — when the note was created and last changed.
- `icon` — an optional icon shown next to the note.
- `favorite` — a boolean flag; favorite notes appear in the Favorites tab of the [[explorer]].
- `presentation` — the stylesheet the note's slides use when it is presented, see [[presentations#templates]].

A minimal example:

```markdown
---
tags: [project, draft]
favorite: true
---

# Section heading

Body text starts here.
```

## How Granit writes frontmatter

Granit never rewrites a note it has not changed. Saving a note whose text you did not edit leaves the file exactly as it was, and `modified_at` is only updated when the body changes or when you change a field in the note header (tags, icon, favorite). When it does write, only the lines of the changed keys are touched: other keys, their order, YAML comments, flow-style lists such as `tags: [a, b]`, quoting and Windows (CRLF) line endings are kept, and `created_at` is never reformatted.

A block at the top of a note counts as frontmatter when it opens with a `---` line, closes with a `---` (or `...`) line, and holds `key: value` entries. A paragraph, heading or list between two rules is shown as part of the note instead. Frontmatter that is not valid YAML is hidden and kept as written; fix it in another text editor. A block that starts the body of a note that already has frontmatter stays part of the body.

> [!IMPORTANT]
> Frontmatter does **not** set the note's title. The title always comes from the filename stem. See [[cave-rules]] for why filenames are the single source of identity.

# Tags

A note's tags are the frontmatter `tags` list together with every `#tag` written in its text, as in Obsidian. Both count the same: the Tags tab of the [[explorer]] and the agent's tag tools list a note under `work` whether it says `tags: [work]`, `#work` in a paragraph, or both (then once). Tags are compared in lowercase and without a leading `#`, so `#Work` in the text, `work` and `"#work"` in the frontmatter are one tag.

In the text, a tag is a `#` followed by letters `a`–`z`, digits, `_`, `-` or `/` (`#area/sub-topic` is one tag), and the `#` must not be glued to a word (`C#` is no tag). A letter outside that set, such as `å`, ends the name. These are the `#tags` the editor colours. A heading's `# ` is followed by a space and is never a tag, and nothing counts inside inline code or code blocks, raw HTML, links (`[[note#anchor]]`, `[text](https://x.se/#a)`) or a bare web address such as `https://x.se/#section`.

Click a `#tag` in the text, or a tag pill in the note header, to open the Tags tab of the [[explorer]] on that tag, with its notes listed (a hidden sidebar is shown). This works in templates and the agent's skills and tasks too. The note is saved first, so a tag you have just typed is listed.

Typing `#` where a tag can start offers the cave's tags that can be written as a `#tag` (a frontmatter tag such as `möte` or `work log` is left out), most used first, each with the number of notes carrying it. Typing on narrows the list to the tags that start with what you typed (or that have a part after a `/`, `-` or `_` that does, so `#lo` finds `project/log`); Up and Down choose, Enter or Tab completes the tag, Escape closes the list for that tag. A space or any other character that cannot be part of a tag closes it, so `# ` starts a heading as usual. Nothing is offered after a word (`C#`) or inside code, raw HTML or links. The list works in notes, templates and the agent's skills and tasks.

# Local images

An image whose path has no scheme, such as `![diagram](img/diagram.png)`, is loaded from the cave: the path resolves relative to the note's own folder, and a path starting with `/` resolves from the cave root. An image on a line of its own is shown in place in the editor. Images outside the cave cannot be shown.

## Pasting an image {#paste-image}

Paste (Ctrl+V, Cmd+V on macOS) while the clipboard holds a picture, such as a screenshot or an image copied in a browser, and the picture is saved as a file in the cave and linked at the caret on a line of its own, with a blank line before and after it where needed. It shows at once; one undo takes the line out again (the file stays).

- **Where**: in the cave's [[configuration#images-folder|images folder]], created with the first image, and linked from the cave root (`![](/Images/meeting-20261201-142503.png)`), so the link keeps working when the note moves. Without an images folder the file goes beside the note and is linked by its name (`![](meeting-20261201-142503.png)`).
- **Name**: the note's name, the date and the time, `<note>-<YYYYMMDD>-<HHMMSS>`, with `-2`, `-3`, … when that name is taken. A space, a colon or a parenthesis in the note's name is written `%20`, `%3A`, `%28`, … in the link. Renaming the note later does not rename the file.
- **Format**: PNG, JPEG, GIF, WebP and SVG are saved as they are; anything else (a BMP, a TIFF, raw pixels) is saved as PNG. Images are not resized or compressed.
- When the clipboard holds text as well as a picture (a spreadsheet cell, a selection in a browser), the text is pasted, as before.
- Images can be pasted into notes only: in a template or one of the agent's skills or tasks the paste is refused, with a message under the header. A paste that cannot be saved shows its error there too and inserts nothing.
- The editor's right-click menu's Paste pastes text only; use the key for a picture.

## Pasting or dropping image files {#image-files}

Image files work the same way. Copy one or more files in your file manager and paste them into the note, or drag them from the file manager and drop them anywhere on the note's page: each image is copied into the images folder (or beside the note) under the same kind of name, keeping its format, and linked on a line of its own at the caret, in the order you chose them, as one undo step. A dropped file goes in at the caret, not where you let go of it.

- **Which files**: the ones the editor can show, by their extension: PNG, JPEG, GIF, WebP, SVG, BMP, TIFF and ICO. Other files and folders are skipped, and a message under the header says how many.
- **Files already in the cave** are linked where they are instead of copied: by their name when they are in the note's folder, else from the cave root (`![](/assets/chart.png)`). A file in a hidden folder (one whose name starts with a dot, such as `.granit`) is copied instead, since slides cannot show it from there.
- A file that cannot be read is named under the header with the reason; the others still go in.
- As with a pasted picture, files can be added to notes only, and not while the [[ai-agent#reviewing-edits|agent's changes]] to the note are being reviewed.

# Raw HTML

Raw HTML in a note is never run. The editor shows it as written, apart from the underline (`<u>`) and colored-text markup it formats, and the copied rich text sanitizes it, so scripts and dangerous attributes are stripped. Rely on Markdown rather than arbitrary HTML.

# Task-list checkboxes

Markdown task lists show as checkboxes in the editor:

```markdown
- [ ] Draft the outline
- [x] Collect references
```

Click a checkbox, or use `Cmd/Ctrl+L` on its line, to toggle it; the change is saved like any other edit. The same tasks are gathered in the Todos tab — see [[todos]]. Checkboxes in the agent chat are display only.

# Code blocks

Hovering a code block shows its language and a **Copy** button at its top right. Click the language to pick another one from the list; the choice is written after the opening fence.

# Diagrams

A fenced code block tagged `mermaid` is drawn as its [Mermaid](https://mermaid.js.org) diagram while the caret is elsewhere. Move the caret into it with the arrow keys to edit the source; the diagram is drawn again a moment after you stop typing. Notes, note templates, skills and tasks all draw them.

````markdown
```mermaid
flowchart LR
    Idea --> Draft --> Note
```
````

- **Diagram types**: flowchart, sequence, class, state, entity-relationship, gantt, pie, mindmap, timeline, git graph, user journey, quadrant chart and XY chart. Other types stay as source.
- **Colours** follow the app's theme and accent, and change with them: boxes on the panel colour with an accent border, lines and labels in the text colours. Some parts keep Mermaid's own colours: the git graph's branches, pie slices, the gantt chart's critical tasks, and the user journey's faces and actor dots. Colours set in the diagram (`style`, `classDef`) are kept.
- **When a diagram stays source**: when it has a syntax error, is of a type Granit does not draw, is longer than 32 KB, is too large to draw (a flowchart with well over a thousand edges, say), or takes longer than two seconds. The source stays editable; nothing else tells you why.
- Granit draws diagrams itself, without Mermaid's JavaScript, so a diagram can look slightly different than on a web page. Labels use Mermaid's default font.
- Slides draw the same diagrams in the template's colours (see [[presentations#diagrams]]); the note's copied rich text holds the source.

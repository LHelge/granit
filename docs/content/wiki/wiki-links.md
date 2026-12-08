---
title: Wiki-links
category: Notes & Writing
tags: [wiki-links, linking, navigation]
---

Wiki-links connect your notes into a web of references. Granit resolves them by filename across the entire cave rather than by relative path, so a link works no matter where the target note lives in the folder tree. This page covers link syntax, heading anchors, writing and following links, broken links, and backlinks. For how filenames define a note's identity, see [[cave-rules]].

# Linking to a note

A wiki-link wraps a note's slug (its filename without the `.md` extension) in double brackets. To link to a note named `Volvo`, you would write `[[Volvo]]` in your Markdown.

To show different link text, add a label after a pipe. Writing `[[Volvo|the car]]` links to the `Volvo` note but displays "the car".

Link syntax inside inline code, code blocks and raw HTML blocks is plain text: it is not a link, not a backlink, never marked broken, and `[[` completion stays off there.

> [!IMPORTANT]
> Links resolve by **filename across the whole cave**, not by relative path. Because filenames are globally unique (see [[cave-rules]]), the slug alone always identifies exactly one note, regardless of which subfolder it sits in.

# Heading anchors

Any heading can be made a link target by giving it an explicit id with a pandoc-style attribute. Writing a heading as `# Volvo {#volvo}` registers the anchor `volvo`. An underlined (setext) heading takes the attribute on its text line, `Volvo {#volvo}` above a line of `===` or `---`.

What makes Granit distinctive is that anchor ids live in the **same global namespace as note filenames**. Once a heading declares an id, you can link to it with a plain wiki-link — `[[Volvo]]` — exactly as if it were a note. Following the link opens the note with that heading at the top of the editor.

Plain headings without a `{#id}` attribute are not link targets.

> [!WARNING]
> Anchor ids must be globally unique against both note slugs and all other anchors. A duplicate id causes Granit to refuse to open the cave until the conflict is resolved.

# Writing links {#writing-links}

Typing `[[` opens completion over everything linkable: note slugs, heading anchors (with the note they are in), and — shown in italics as "no note yet" — broken-link targets already used elsewhere in the cave, so repeated references to a not-yet-created note converge on one spelling. If nothing matches what you typed, a "new note" entry links it verbatim as a new target. `Up` and `Down` move through the list, `Enter` or `Tab` inserts the selected entry and closes the link with `]]`, and `Escape` dismisses it.

`Cmd/Ctrl+K` wraps the current selection as a wiki-link directly, or inserts an empty `[[]]` when nothing is selected.

`Cmd/Ctrl+Shift+K` inserts a link to today's [[daily-notes|daily note]] at the caret, or in place of the selection: `[[YYYY-MM-DD]]` with today's date. It only writes the link. If today's note does not exist yet, the link is a broken link (see below) until you click it or open today's note.

# Following links {#following-links}

A plain click on a link follows it: a wiki-link opens its note (with the heading at the top for an anchor target), and a web link (`http`, `https` or `mailto`) opens in your browser; a link with any other scheme, such as `file:`, does nothing. To edit a link instead, move the caret into it with the arrow keys; its Markdown shows while the caret is inside.

Links in the agent's chat replies are clickable the same way; see [[ai-agent#streaming-responses]].

# Broken links

A wiki-link whose slug matches no note and no anchor is a broken link. The editor draws broken links faded, in a muted colour, so you can tell them from working links at a glance — for example, after renaming or deleting a note that other notes still reference. Under the pointer a link brightens and gets a thicker underline, and a broken one grows less faded. Clicking a broken link creates the missing note in the cave root and opens it.

In a [[templates|template]] or an agent [[skills-and-tasks#tasks|task]], links may be placeholders filled in later (such as `[[{{ yesterday }}]]`), so they are never marked broken, and clicking one that does not resolve does nothing.

# Backlinks

Granit tracks backlinks: for any note, it knows which other notes link to it. Backlinks are maintained automatically as you edit, and the note header counts them; a click on the count lists them — see [[notes-and-markdown#the-note-header]].

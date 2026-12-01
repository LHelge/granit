---
id: znr
title: The editor's right-click Paste does not paste images
status: open
priority: P3
created: "2026-12-01T22:49:10.904352415Z"
updated: "2026-12-01T22:49:10.904352415Z"
tags:
  - editor
---

## Summary

Found in the images epic (4na.5e). The image paste handles the `Paste` action when zorite-editor propagates it, which only the key does: the editor's context-menu Paste calls the editor directly, so an image on the clipboard does nothing there. Documented in the wiki as a limitation.

## Acceptance Criteria

- [ ] The context menu's Paste saves and links a clipboard image (and image files) like the key, or zorite-editor is changed to dispatch the action (Bears `bvr` lists what is asked of the editor)

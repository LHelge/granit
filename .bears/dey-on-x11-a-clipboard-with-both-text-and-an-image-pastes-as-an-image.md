---
id: dey
title: On X11 a clipboard with both text and an image pastes as an image
status: open
priority: P3
created: "2026-12-01T22:49:10.877006279Z"
updated: "2026-12-01T22:49:10.877006279Z"
tags:
  - editor
---

## Summary

Found in the images epic (4na.5e). GPUI 0.3.12's X11 clipboard asks for image formats before text, so a clipboard that offers both (a copied spreadsheet cell, a browser selection) can come back as an image only; zorite-editor then passes `Paste` on and the note view pastes a picture, where the epic's rule is that text wins. Wayland, macOS and Windows are not known to be affected; none was tried live.

## Acceptance Criteria

- [ ] Reproduced (or ruled out) on a real X11 session with a spreadsheet cell and a browser selection
- [ ] If real: text wins on X11 too (ask the clipboard for text through arboard before taking GPUI's image, or a GPUI upgrade that fixes the order), with a test over the fake clipboard

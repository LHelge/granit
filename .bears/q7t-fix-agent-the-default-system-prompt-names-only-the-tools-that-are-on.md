---
id: q7t
title: "fix(agent): the default system prompt names only the tools that are on"
status: open
priority: P3
created: "2026-11-29T08:21:23.873821912Z"
updated: "2026-11-29T08:21:23.873821912Z"
tags:
  - agent
---

## Summary
Noted in the epic review of the agent epic (t8d). `DEFAULT_SYSTEM_PROMPT_TEMPLATE` (`granit-types/src/agent.rs`) names `append_note`, `create_note` and `update_note` in Agent mode even when they are in `disabled_tools`; its shared paragraph tells Ask mode to use `open_daily_note`, which Ask mode does not have; and it says the user starts a presentation with the Present button, which the GPUI app does not have.

## Acceptance Criteria
- [ ] Sentences about a tool are wrapped in `{% if "<tool>" in tools %}`
- [ ] The Present-button sentence is removed or reworded (see Bears `74m`)
- [ ] Tests render the default prompt in Ask mode and with tools disabled and find no absent tool named
- [ ] Docs: `system-prompt.md` if it describes the default prompt's content. Existing caves keep their own `system.md`.
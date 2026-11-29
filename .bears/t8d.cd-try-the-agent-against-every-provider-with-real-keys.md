---
id: t8d.cd
title: Try the agent against every provider with real keys
status: open
priority: P1
created: "2026-11-29T01:00:59.798810646Z"
updated: "2026-11-29T02:24:53.043456212Z"
tags:
  - agent
  - manual
depends_on:
  - t8d.zf
  - t8d.4q
  - t8d.pp
  - t8d.66
---

## Summary
No test reaches a provider, so the rig upgrade and the new providers are only proven by running the app with real keys. A manual pass for the user, on a copy of a cave (`cargo run -- <cave copy>`). Worth doing once right after the rig upgrade too (the first three boxes), before the rest lands.

## Acceptance Criteria
- [ ] Ollama (local model): a reply streams, a tool call works (ask it to read a note), the model list loads
- [ ] Anthropic: the same, plus a model id rig does not know (the `max_tokens` fallback)
- [ ] Mistral and a generic OpenAI-compatible endpoint: the same
- [ ] OpenAI, Gemini and OpenRouter: reply, tool call, model list
- [ ] The status row animates while thinking and names the running tool; reasoning shows and folds for a reasoning model at Low and High, and Off / Auto do not break a model without reasoning
- [ ] A follow-up question about a note read earlier is answered without reading it again
- [ ] Ask mode: a question about something deep inside a long note is answered from the injected passage; "hi" adds no note context (check the token meter)
- [ ] `delete_note` asks first; Deny keeps the note
- [ ] The token meter moves, and with Anthropic the tooltip shows cached tokens from the second message on
- [ ] Close and reopen the app: the conversation is back and a follow-up works
- [ ] Web search without a Brave key on Anthropic, OpenAI and Gemini
- [ ] Provider icons look right in Latte and one dark flavour

## Notes
Report anything that fails as a new task under this epic.
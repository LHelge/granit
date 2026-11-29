---
id: t8d.bh
title: "feat(agent): the agent remembers the notes it read and the tools it ran earlier in a conversation"
status: done
priority: P1
created: "2026-11-29T00:58:01.965264077Z"
updated: "2026-11-29T01:27:07.784289349Z"
tags:
  - agent
  - backend
depends_on:
  - t8d.mv
attempts: 1
---

## Summary
Today a finished turn is recorded as two messages, the user's prompt and the final reply text (`Agent::record_exchange`). Tool calls and their results are dropped, so in the next turn the model no longer knows what it read or changed and reads the same notes again. Keep the whole turn instead, as rig returns it.

## Acceptance Criteria
- [ ] `AgentStreamItem::Done` carries the turn's messages (`PromptResponse.messages`: the user prompt, assistant messages with tool calls and reasoning, tool results) unmodified
- [ ] `Agent::record_turn(messages)` replaces `record_exchange` for a finished reply; the chat (`ChatPanel::finish` / `record`) passes the messages on, still only when the agent generation is unchanged
- [ ] A reply the user stops (`ChatPanel::stop_by_user`) is still recorded as prompt + the text that arrived (there is no complete message list for it)
- [ ] History is trimmed in whole turns: `max_history` stays a message count, but the oldest **turn** is dropped as a unit, so history never starts with a tool result or an assistant message whose tool call lost its result. At least the latest turn is always kept, even when it alone exceeds `max_history`
- [ ] Tests: a canned stream with a tool call, then a second `stream_with_history`, receives history containing the tool call and result; trimming never splits a turn; a stopped reply records two messages
- [ ] Docs: `CLAUDE.md` (AI agent, `chat/`), `docs/content/wiki/ai-agent.md` and the `max_history` entry of `configuration.md`

## Implementation Notes
- `granit-core/src/agent/mod.rs`: `history: VecDeque<Message>`, `push_history`, `record_exchange`, `snapshot`, `AgentStream::from_items` (tests build canned streams with it).
- `granit-app/src/chat/mod.rs`: `run_stream`, `finish`, `record`, `stop_by_user`, the `Exchange` struct.
- Do not rewrite or filter the messages: rig replays signed reasoning (`Reasoning.native`) only when it is unmodified.
- The prompt recorded is the one sent (`build_agent_prompt` output, attachments included), as today.

## Edge Cases
- Tool results can be large (a whole note): `max_history` counts messages, not size. Leave size limits to the token meter task; do not truncate results here.
- A turn that hit `max_turns` or failed mid-way is not recorded (as today for failures).
- The provider, model or mode changing resets the agent and so the history, as today.
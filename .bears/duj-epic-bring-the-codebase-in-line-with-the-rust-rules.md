---
id: duj
title: "Epic: Bring the codebase in line with the Rust rules"
type: epic
status: open
priority: P1
created: "2026-12-02T20:15:16.104087016Z"
updated: "2026-12-02T20:15:16.104087016Z"
tags:
  - backend
  - frontend
  - agent
  - refactor
---

## Scope

A review of every crate against `.claude/rules/rust.md` (and the crate rules beside it) on 2026-12-02, at commit `491eb5c`, found about ten real defects and wide gaps against the newer design rules: typed errors, narrow module APIs, behaviour on types, standard traits, duplication, module docs. This epic fixes the defects first, makes the mechanical rules enforce themselves through lints, then brings each area in line.

It also applies the two rules added after the review: **newtypes** (a `Secret` type for keys, tokens and passphrases above all) and **typestate** where the order of calls matters.

Line numbers in the tasks are those of `491eb5c` and drift as tasks land: find the item by name.

## Rules for every task here

- A refactor task changes no behaviour a user sees unless its acceptance criteria say so. Existing tests keep passing; a test is rewritten only where the API it calls goes away.
- A finding the implementer judges wrong on reading the code is left alone and named in the commit body, not forced.
- No new dependency except where a task names it.
- `architecture/` follows where a task changes a module's structure, an owner or an invariant; the module's `//!` follows always.

## Acceptance Criteria

- [ ] The defects (notes differing only by case, presigned URLs in errors, chat link schemes, `#` in linked note names, daily-note containment, the RAG index on an unscanned cave, todos in code blocks, file work on the UI thread) are fixed, each with a test that fails without the fix.
- [ ] A workspace `[lints]` table enforces the mechanical rules, and clippy passes with `-D warnings` on every crate.
- [ ] No `String`-typed error (`Result<_, String>`, `Io(String)` built from a typed source) remains outside the places a view draws its message.
- [ ] Every key, token and passphrase in a config or request type is a `Secret`.
- [ ] Every non-test `.rs` file has a `//!` module doc.
- [ ] No item is `pub` that only its own module uses.
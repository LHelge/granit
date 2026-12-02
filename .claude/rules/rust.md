---
paths:
  - "**/*.rs"
  - "**/Cargo.toml"
---

# Rust rules

These hold in every crate. The crate's own rules (`granit-core.md`, `granit-app.md`, `backend.md`) add to them.

- **Behaviour lives on types and traits.** Prefer a method on the type that owns the data over a free function taking it as an argument. A free function is for what belongs to no type, or where a method cannot work (it must run without the owner's lock, say); then its doc comment gives the reason.
- **Deep modules, narrow APIs.** A module hides its complexity behind a few public items: private by default, `pub(crate)` before `pub`, no helper types or intermediate steps leaked for a caller's convenience. Callers should not need to know the order of the steps inside.
- **Standard traits before named functions:** `From` / `TryFrom` for conversions, `Display` for user-facing text, `FromStr` for parsing, `Default`, `AsRef`, `Iterator`, rather than `to_x`, `x_from_y` or `format_x` functions. Error conversions are `#[from]`, so `?` does the work.
- **Newtypes where a bare type loses meaning or safety.** Wrap a primitive when its value carries an invariant, a unit or a risk: a validated name, a byte size, a secret. The newtype is built only through a constructor that checks the invariant, so code holding one need not check again. Not for every string: a wrapper with no invariant and one use is noise.
- **Typestate where the order of calls matters.** When steps must happen in a fixed order (reserve then write, parse then verify then decrypt), each step returns the type the next step is a method on, so the wrong order does not compile and no doc comment has to state it. Only for a real sequence with distinct states; two calls in one function need no types.
- **Avoid duplication, but keep the code readable.** Share logic through a function, a method or a trait. Do not reach for a macro, or a generic abstraction over two similar cases, to remove a few repeated lines: repetition that reads plainly beats indirection that has to be decoded.
- **Errors:** `thiserror`, one enum per module; a domain's enum joins a wider one with `#[from]`. Never `anyhow`. An error message says what failed in the user's terms and holds nothing secret.
- **No panics on real input:** no `unwrap` or `expect` outside tests. Return the module's error instead.
- **Lints:** no `unsafe`, no `dbg!` or `todo!`, no `print!`/`println!` (the server's CLI output in `backend/src/cli.rs` and `main.rs` excepted): log with the `log` macros. An exception to a lint is `#[expect(lint, reason = "…")]` on the smallest item, never `#[allow]`. Clippy runs with `-D warnings`; a warning is fixed, not silenced. The root `Cargo.toml`'s `[workspace.lints]`, which every crate takes, enforces these and the `unwrap`/`expect` rule; `clippy.toml` lets tests unwrap, expect and print.
- **Secrets:** never log or put in an error a passphrase, a derived key, an API key or a token. One is held in the `Secret` newtype, whose `Debug` prints `[redacted]` and which has no `Display`, so a struct holding it can derive `Debug`; its value is read through one explicit method, at the place that sends or uses it.
- **Async:** blocking work (file trees, archives, hashing, key derivation, embedding) runs in `spawn_blocking`. No mutex is held across an `.await` or taken twice on one path.
- **Dependencies:** add with `cargo add`, never by hand-editing versions in `Cargo.toml`, and only with a clear need. Say what a dependency costs when it is large (binary size, build time).
- **Scope:** build what the task needs. No trait with one implementation, no generic parameter with one use, no configuration nobody asked for, unless a test needs the seam.
- **Module docs:** how a module works is written in its own `//!` doc comment, next to the code, and changed with it. Public items that are not obvious from their signature get a `///` line saying what they promise, not how they do it.

## Tests

- Unit tests sit next to the code they cover, in a `#[cfg(test)] mod tests` or a sibling `*_tests.rs`.
- One scenario per test, named after the outcome (`rename_to_an_existing_slug_is_refused`).
- Cover the failure cases, not only the happy path: the missing note, the duplicate name, the path outside the cave, the cave that changed underneath.
- A test that asserts nothing, or that cannot fail, counts as missing.
- A test reaches no network and no real user directory: temp dirs, the in-memory fakes, `HostOptions::default()`.

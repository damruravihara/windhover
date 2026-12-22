---
name: add-command
description: Add or change a Tauri command, the calls between Windhover's interface and its Rust core. Use when the interface needs something new from Rust, or when a command's input or output changes.
---

# Add or change a command

Work through these in order. A missed step often shows up only when the app runs.

1. **Types in Rust:** add the request and response to `src-tauri/src/models.rs`. They are sent in camelCase.
2. **Logic:** put it in the module it belongs to (`db.rs`, `sync.rs`, `mail.rs`, `files.rs`), with a test.
3. **Command:** add it to `src-tauri/src/commands.rs`. Check all input here, because the page is not trusted to have done so. Limit the size of lists and text. Return `AppResult`, with an error people can understand.
4. **Register it** in `generate_handler!` in `src-tauri/src/lib.rs`.
5. **Types in TypeScript:** mirror them in `src/types.ts`.
6. **Call:** add it to `src/lib/api.ts`. Nothing else may call `invoke`.
7. **Test stand-in:** add the same behavior to `src/testing/mockBackend.ts`, including a way to fail.
8. **Tests:** cover the success and the failure in `scripts/e2e.mjs`, or in `scripts/e2e-mail.mjs` for writing and receiving mail. For a command that depends on Windows, add a call to `scripts/desktop-smoke.mjs`.

Then use the `run-checks` skill. Include the desktop part: the browser tests use the stand-in, so they do not notice a command that is missing or misspelled in Rust.

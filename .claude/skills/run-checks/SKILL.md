---
name: run-checks
description: Run Windhover's full set of checks (types, contrast, Rust tests, formatting, lints, browser tests and the desktop app). Use before a commit or pull request, or when asked to test or verify everything.
---

# Run all checks

Run from the project root. Steps in the same group do not depend on each other, so run them at the same time.

**1. Build**

- `npm run build`
- `npm run build:e2e`

**2. Check**

- `npm run check:contrast`
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`
- `npm run test:rust`, then `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`. These share a build folder, so run them one after the other.
- With `npm run preview:e2e` running in the background, `node scripts/e2e.mjs` and `node scripts/e2e-mail.mjs`. The first takes about three minutes. Allow at least five before calling it stuck.

**3. Desktop app**, if anything in `src` or `src-tauri` changed

- `npm run desktop:build`, then `npm run test:desktop`. The build takes a few minutes. The test opens a real window, using its own empty data folder.

**4. Finish**

- Stop the preview server you started, by its process ID.
- Run `git status`. The browser tests rewrite `docs/screenshots`. Look at the images that changed, and restore those the change was not meant to affect.
- Report each check as passed, failed or not run. Show the output of any failure.

If a browser test fails, check that port 4173 serves the test build you just made, and not an older one.

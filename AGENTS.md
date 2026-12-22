# Instructions for coding agents

Windhover is a Windows mail app: Tauri 2, a Rust core in `src-tauri/src`, and a React 19 and TypeScript interface in `src`. Read `docs/ARCHITECTURE.md` before changing sync, storage or how mail is shown.

## Commands

```powershell
npm ci                      # install
npm run build               # types and production interface
npm run test:rust           # Rust tests
npm run check:contrast      # theme contrast
npm run desktop:build       # src-tauri/target/release/windhover.exe
npm run desktop:installer   # the Windows installer, in target/release/bundle/nsis
```

`CONTRIBUTING.md` lists every check. `cargo` commands need `--manifest-path src-tauri/Cargo.toml` when run from the project root. The Rust build embeds `dist`, so run `npm run build` first in a fresh copy.

## Always

- **Protect real mail.** Never open, read or copy the user's database or saved sign-ins. Set `WINDHOVER_DATA_DIR` to an empty folder whenever you start the app.
- **Use made-up data.** Tests, docs and screenshots use addresses ending in `.example` or `.test`.
- **Keep secrets out** of the database, logs, error messages and the repository. The Microsoft client ID in `microsoft.rs` is public by design and is not a secret.
- **Treat everything in a message as hostile:** HTML, headers, file names and addresses.
- **Test what you change.** Add a test for each bug you fix. Say plainly what you could not test.
- **Ask first** before adding a dependency, sending test mail, or changing the app identifier, the database layout or a Tauri permission.

## Style

- Match the code around you. Comments explain why, not what.
- Errors shown to people say what happened and what to do next, in plain words.
- Do not hold the database lock across an `await`.
- Only `src/lib/api.ts` calls Rust commands. `src/lib/window.ts` handles the window buttons.
- `shared/themes.json` is generated. Edit `scripts/generate-themes.mjs` instead.
- Update the docs in the same change. Leave out numbers that go stale, such as test counts and file sizes.

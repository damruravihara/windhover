# Contributing

Bug reports, ideas and pull requests are welcome. Please open an issue before starting anything large. Report security problems privately, as described in [SECURITY.md](SECURITY.md).

Never put real mail, addresses, passwords or tokens in an issue, a test or a screenshot.

## Set up

Install the tools listed in the [README](README.md#install), then:

```powershell
npm ci
$env:WINDHOVER_DATA_DIR = "$PWD\.windhover-data"   # keeps test mail apart from your own
npm run desktop:dev
```

Saved sign-ins always go to Windows Credential Manager, even with a separate data folder.

## Checks

| Command | What it checks |
| --- | --- |
| `npm run build` | Types and the production interface |
| `npm run check:contrast` | Text contrast in every theme |
| `npm run test:rust` | The Rust core |
| `cargo fmt --manifest-path src-tauri/Cargo.toml --check` | Rust formatting |
| `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | Rust lints |
| `npm run test:e2e` | The interface, in Google Chrome with made-up mail |
| `npm run test:desktop` | The built Windows app |

`test:e2e` needs the test build running in a second terminal:

```powershell
npm run build:e2e
npm run preview:e2e
```

`test:desktop` needs `npm run desktop:build` first. All but `test:desktop` also run on GitHub for every pull request.

The interface tests rewrite `docs/screenshots`. Only commit the images you meant to change.

`npm run bench` times the database with 25,000 generated messages. Run it before and after a change to a query or an index.

## If the app does not start

If WebView2 reports that access was denied, set `WINDHOVER_DATA_DIR` to a folder you can write to, or run `start-windhover.cmd`.

## AI coding tools

[AGENTS.md](AGENTS.md) holds the instructions for them. Rules and skills for Claude Code are in `.claude`. You are responsible for what you submit, however it was written.

## License

Contributions are accepted under the [MIT License](LICENSE).

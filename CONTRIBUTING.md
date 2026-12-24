# Contributing

Bug reports, ideas and pull requests are welcome. Please open an issue before starting anything large. Report security problems privately, as described in [SECURITY.md](SECURITY.md).

Never put real mail, addresses, passwords or tokens in an issue, a test or a screenshot.

## Set up

Install the tools listed in the [README](README.md#build-it-yourself), then:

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

`npm run desktop:installer` builds the installer and collects the license texts it includes. A new dependency without a license file stops it; `scripts/collect-licenses.mjs` explains what to add.

The interface tests rewrite `docs/screenshots`. Only commit the images you meant to change.

`npm run bench` times imports and warm queries in an in-memory database. Use `npm run bench -- 100000` for a larger generated mailbox. Compare the same mailbox size before and after a change.

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_sync_transfer -- --nocapture` to compare selective sync with generated whole-message responses. The test counts structure and body FETCH response bytes for a pair of messages sharing a MIME layout, excluding the common folder and flags requests. It disconnects the in-memory server before checking SQLite search, message content and attachment metadata. The result depends on the fixture and does not measure latency or peak memory.

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_attachment_transfer -- --nocapture` to compare opening an individual attachment with fetching the entire message. The in-memory IMAP fixture contains two identically named files. It verifies the selected bytes and counts all FETCH responses, including structure and MIME headers. Live latency depends on the server and the additional round trips.

To compare embedded image transfers, run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_image_transfer -- --nocapture`. An in-memory IMAP server serves the same generated message through both paths. The test checks that the decoded images match and reports FETCH response bytes, excluding login and mailbox selection. It does not measure network latency or memory use.

For the Windows app, run `npm run desktop:build` and then `npm run bench:desktop`. The desktop smoke test starts with an empty temporary profile, adds generated mail and reloads the inbox. Leave the window visible and untouched until it closes. The benchmark skips screenshots and removes its test profile on exit.

The report includes private working memory and idle CPU across Windhover and its WebView2 processes. CPU is a percentage of total machine capacity. The interaction times include browser automation, and search includes the delay while typing. Inbox reload measures an already running window. These checks do not measure live mail delivery, network sync or cold startup. Compare runs on the same machine at the same display size, with other workloads quiet.

## Releases

1. Set the new version in `package.json`, `src-tauri/Cargo.toml` and `src-tauri/tauri.conf.json`.
2. Push a matching tag, such as `v0.2.0`. GitHub builds the installer and adds it to a draft release with its checksum.
3. Install that file, try it, and then publish the draft.

Share only installers built on GitHub. One built on your computer contains folder paths with your Windows user name.

## If the app does not start

If WebView2 reports that access was denied, set `WINDHOVER_DATA_DIR` to a folder you can write to, or run `start-windhover.cmd`.

## AI coding tools

[AGENTS.md](AGENTS.md) holds the instructions for them. Rules and skills for Claude Code are in `.claude`. You are responsible for what you submit, however it was written.

## License

Contributions are accepted under the [MIT License](LICENSE).

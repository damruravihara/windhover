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

None of these sign in to a real mail provider. [Checking Gmail and Microsoft by hand](docs/PROVIDER-CHECKLIST.md) covers that with a spare account.

The interface tests rewrite `docs/screenshots`. Only commit the images you meant to change.

`npm run bench` times imports and warm queries in an in-memory database. Use `npm run bench -- 100000` for a larger generated mailbox. Add `--long-bodies` to give each message a few kilobytes of text, which shows the cost of queries that read message rows. Compare the same mailbox size and options before and after a change.

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_sync_transfer -- --nocapture` to compare selective sync with generated whole-message responses. The test counts structure and body FETCH response bytes for a pair of messages sharing a MIME layout, excluding the common folder and flags requests. It disconnects the in-memory server before checking SQLite search, message content and attachment metadata. The result depends on the fixture and does not measure latency or peak memory.

Run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_attachment_transfer -- --nocapture` to compare opening an individual attachment with fetching the entire message. The in-memory IMAP fixture contains two identically named files. It verifies the selected bytes and counts all FETCH responses, including structure and MIME headers. Live latency depends on the server and the additional round trips.

To compare embedded image transfers, run `cargo test --manifest-path src-tauri/Cargo.toml --lib selective_image_transfer -- --nocapture`. An in-memory IMAP server serves the same generated message through both paths. The test checks that the decoded images match and reports FETCH response bytes, excluding login and mailbox selection. It does not measure network latency or memory use.

Run `node scripts/bench-html.mjs` to measure how the reader cleans large generated messages in Google Chrome, one plain and one designed. It reports the text passed through the HTML parser and serializer, the time taken, and the DOM nodes and memory in use before garbage collection. The character counts repeat exactly. The time and memory vary, so close other work first. To compare with an earlier version, save a copy of its `src/lib/sanitize.ts` and add `--source path/to/copy.ts`. This excludes layout and painting.

### Windows resource benchmarks

Run `npm run bench:resources` after building the interface. It runs two release tests in separate Windows processes so each has an independent peak working set. Each process includes a simulated IMAP server connected through an in-memory stream. The sync case imports generated mail into in-memory SQLite. The attachment case streams a large file through the download, decode, cache and file-writing path, then releases the cache. It leaves the external viewer closed. The report includes the working set before and after each operation, the process peak and the memory remaining above the starting point after cache release.

Run `npm run desktop:build` followed by `npm run bench:desktop` for the desktop measurements. Leave the window untouched. The harness launches a new process with an empty temporary profile and times how long it takes to observe the sign-in heading. This includes debugger connection and automation overhead. OS caches may be warm. It seeds 100,000 synthetic messages and measures inbox reload, opening mail, search, and idle CPU and private working set while visible and minimized. The second visible sample follows a reading pause long enough for the idle memory request. Compare `visibleIdlePrivateWorkingSetMiB` with the same field from a baseline run and check `firstOpenAfterIdleMs` for the cost of returning to the inbox. CPU is a percentage of total machine capacity across the app and its WebView2 processes. Search includes the typing delay. The harness checks that the native WebView child window hides and reappears with its parent and that the selected message survives restoration. It reports the first message open after restore separately because the median can hide a slow first interaction. It then closes the window and removes the test profile.

Each minimize cycle samples memory twice. `minimizedPrivateWorkingSetMiB` is the reading about nine seconds after minimizing. It depends on timing, because WebView2 trims its processes about 30 seconds after the app requests low memory. `minimizedIdlePrivateWorkingSetMiB` is taken just before restore, after a 15-second CPU measurement and a wait that lets the trim finish. Reports from before that wait was added can show a much higher value for the same build. In this cycle the attached debugger keeps the page partly awake and the readings vary widely, so they have fixed limits but are not compared with a baseline. Use the detached readings below for comparisons. Inspect `minimizedMemoryMiB` for the Windhover and WebView2 shares of each reading.

After the search timings, the harness returns to the original message and minimizes again. Playwright disconnects for this interval because its focus emulation can keep the page reporting itself as visible. After restore the harness checks that a timer fired while the page was hidden and the selected message survived. This exercises the timer mechanism used by background mail checks without contacting a provider. Compare `detachedMinimizedIdlePrivateWorkingSetMiB` and `detachedMinimizedIdleCpuPercent` across runs. Inspect `detachedMinimizedMemoryMiB` for the process breakdown. The second cycle follows more mailbox activity, so differences between cycles cannot be attributed solely to the debugger. When an older baseline lacks a later measurement, only its absolute limit applies.

Reports go to `test-results/core-release.json` and `test-results/desktop-release.json`. The limits in `scripts/bench-checks.mjs` catch large regressions. To check a change against a previous run, save a copy of the JSON and append `-- --baseline path/to/copy.json` to the matching npm command. Compare the same machine, build profile, display size and theme with other workloads quiet. The comparison allows 30% growth with a minimum tolerance of 50 ms, 12 MiB or 0.25 CPU percentage points. Rerun noisy results before drawing conclusions. Search time in the desktop benchmark varies most, so compare the median of several runs, and alternate between the two builds when a difference is small. A baseline from one unusually low run can fail a later run that is normal.

GitHub runs the resource cases in separate debug processes and tests the regression checks. Desktop timing requires an interactive Windows session. None of these fixtures measures live provider performance.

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

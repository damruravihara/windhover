---
paths:
  - "src/lib/sanitize.ts"
  - "src/components/{MailFrame,ReadingPane}.tsx"
  - "src-tauri/src/{files,notify,text}.rs"
  - "src-tauri/tauri.conf.json"
  - "src-tauri/capabilities/**"
---

# Untrusted content

Senders control everything in a message. Assume it is trying to run code, track the reader or overwrite a file.

- Never render message HTML that has not been through `sanitizeEmail`.
- Never add `allow-scripts` to the mail frame. It has `allow-same-origin`, and the two together would undo the sandbox.
- Nothing remote may load before **Show images** is chosen. That includes CSS `url()`, `background`, fonts and `srcset`.
- Class names and IDs from a message must not reach the app's own stylesheet.
- Open links only through the `open_external` command, which allows `http` and `https`.
- Clean attachment names with `safe_name`, write with `write_new`, and keep the mark that says a file came from the internet.
- `can_open` is a list of allowed types. Never turn it into a list of blocked ones.
- Escape text from a message before putting it in a notification.
- Do not loosen the content policy or add a Tauri permission without asking.

For each change, add a test with a hostile example as well as a normal one.

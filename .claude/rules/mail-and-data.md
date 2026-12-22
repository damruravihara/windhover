---
paths:
  - "src-tauri/src/{commands,db,legacy,mail,microsoft,secrets,sync,sync_tests}.rs"
  - "src-tauri/src/db/**/*.rs"
---

# Mail and data

A mistake here can lose someone's mail.

## Server

- Never send a plain `EXPUNGE` or `CLOSE`. Remove specific UIDs with `UID EXPUNGE`, and leave the message marked if the server does not support it.
- Add the new copy before removing the old one. If a step fails, two copies are acceptable and none is not.
- Fetch with `BODY.PEEK[]`, so that reading a message does not mark it as read. Use `EXAMINE` when only reading.
- UIDs change when a message moves or UIDVALIDITY changes. Check the `Message-ID` before acting on a message found by UID.
- A local change stays pending until the server confirms it. Never clear it on failure.
- Gmail behaves differently: labels are folders, and deleting may only archive. Handle it explicitly.
- Give every network step a timeout. Require TLS or STARTTLS; there is no unencrypted option outside tests.

## Database

- Existing users have data. Add columns in `migrate()` and test upgrading an old database, not only creating a new one.
- Bind every value as a parameter. Pass search text through `build_fts_query`.
- Do network work first, then take the lock and write in one transaction.
- Run `npm run bench` before and after changing a query or an index.

## Sign-ins

- Secrets go through `secrets.rs` only. Removing an account must remove all of its entries.
- Do not put tokens, passwords or message text in an error or a log.

Changes to `sync.rs` or to drafts also need the `test-mail-server` skill, because the normal tests do not talk to a server.

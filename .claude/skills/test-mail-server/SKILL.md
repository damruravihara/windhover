---
name: test-mail-server
description: Test Windhover's IMAP sync, drafts and attachments against a real Dovecot mail server in Docker. Use after changing sync.rs, drafts, moving or deleting mail, or attachment downloads.
---

# Test against a real mail server

The normal tests skip these because they need a server. The server is a throwaway one with made-up mail. Never point these tests at a real account.

**1. Check Docker** with `docker info`. If it is not running, ask before starting it: Docker Desktop also starts any other containers that are set to restart.

**2. Start the server** (Git Bash). It accepts any user name with the password `pass`, and is reachable only from this computer.

```bash
docker run -d --name windhover-test-dovecot -p 127.0.0.1:31143:143 dovecot/dovecot:2.3.21
sleep 5
MSYS_NO_PATHCONV=1 docker exec windhover-test-dovecot sh -c \
  'printf "\ndisable_plaintext_auth = no\nssl = no\n" >> /etc/dovecot/dovecot.conf && doveadm reload'
```

**3. Run the tests**

```bash
WINDHOVER_TEST_IMAP=127.0.0.1:31143 cargo test --manifest-path src-tauri/Cargo.toml --lib live_server -- --ignored
```

**4. Test a server without `MOVE`**, if you changed how mail is moved. Add this setting and run step 3 again:

```bash
MSYS_NO_PATHCONV=1 docker exec windhover-test-dovecot sh -c \
  'printf "imap_capability = IMAP4rev1 LITERAL+ UIDPLUS\n" >> /etc/dovecot/dovecot.conf && doveadm reload'
```

**5. Clean up**, even if a test failed: `docker rm -fv windhover-test-dovecot`. The `-v` also removes the mail and settings volumes that this server creates.

This does not cover Microsoft, Gmail or sending. Say so when you report the result. A person can check those with `docs/PROVIDER-CHECKLIST.md` and a spare account.

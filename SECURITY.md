# Security

Windhover handles mail and sign-ins, so security reports are very welcome.

## Reporting a problem

Please do not open a public issue. On this repository's GitHub page, open the **Security** tab and choose **Report a vulnerability**. Only the maintainer sees the report.

Include what you did, what happened, and the version or commit. Do not include real mail, passwords or tokens.

This is a small project without a guaranteed response time. Fixes go into the newest version only.

## Especially interesting

- Mail that runs scripts, leaves its frame, or loads remote content before **Show images** is chosen
- Attachments that are written outside the chosen folder, replace a file, or start a program
- Passwords, tokens or mail ending up in logs, in the database in the wrong form, or on the network
- Any connection that sends a sign-in or mail without TLS

[How it is built](docs/ARCHITECTURE.md#showing-a-message) describes how these are handled today.

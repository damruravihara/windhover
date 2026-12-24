# Windhover

A calm, local-first mail app for Windows, with a glass interface and a Rust core.

![The Windhover inbox](docs/screenshots/01-inbox-light.png)

> **Early preview.** Windhover works, but it is young. Keep your usual mail app at hand, and read the [limits](#limits) first.

## What it does

- Connects to **Outlook and Microsoft 365**, **Gmail** (with an app password), and other **IMAP/SMTP** mail servers
- Syncs all folders both ways, and works offline with the mail it has
- Moves mail to built-in folders and your own server folders, even offline
- Keeps text and HTML available for offline reading and search. When the server supports it, Windhover skips attachment contents during sync. Opening or saving a file requests just that attachment when possible.
- Writes, replies and forwards with attachments, and saves drafts to your mail server
- Checks for new mail in the background and shows Windows notifications
- Shows embedded logos and signatures with **Load embedded images**. Windhover requests just the embedded images when the mail server supports it. Remote images stay blocked.
- Blocks remote images until you allow them, and has no tracking or telemetry
- Comes with five themes, each in light and dark

| Dark mode | Themes |
| --- | --- |
| ![Dark mode](docs/screenshots/15-liquid-glass-dark.png) | ![The theme picker](docs/screenshots/13-theme-picker.png) |

The screenshots show made-up mail.

## Install

1. Download the setup file, ending in `-setup.exe`, from the newest version on the [Releases page](https://github.com/damruravihara/windhover/releases).
2. Run it. It installs for your Windows account only and needs no administrator rights.

You need Windows 10 or 11, 64-bit. The setup file is not signed, so Windows may warn about an unknown publisher. To check your download, compare the output of `Get-FileHash` in PowerShell with `SHA256SUMS.txt` on the same page.

To update, close Windhover and run the newer setup file. Your mail and accounts stay. To remove Windhover, first read [Removing it](PRIVACY.md#removing-it).

### Build it yourself

You need [Rust](https://rustup.rs) stable with the MSVC toolchain, and [Node.js](https://nodejs.org) 20.19 or newer.

```powershell
npm ci
npm run desktop:installer
```

The setup file is then in `src-tauri\target\release\bundle\nsis`.

## Connect your mail

**Outlook, Hotmail and Microsoft 365:** choose **Outlook / Microsoft 365** and sign in on Microsoft's page. Outlook.com may need IMAP turned on in its settings. Most work and school accounts need an administrator to approve the app first; if yours does, Windhover gives you a message to send them.

**Gmail:** turn on 2-Step Verification, create an [app password](https://myaccount.google.com/apppasswords), and enter it with your address.

**Other servers:** enter the server names and, where your provider offers one, an app password. Connections are always encrypted.

### Using your own Microsoft app registration

The built-in registration is for official builds. If you distribute your own version, register an app in the [Microsoft Entra admin center](https://entra.microsoft.com):

1. Allow both organizational and personal accounts.
2. Add the **Mobile and desktop applications** platform with the redirect URI `http://localhost`. No client secret is needed.
3. Set `WINDHOVER_MS_CLIENT_ID` to the application's client ID before you build.

## Keyboard shortcuts

| Keys | Action |
| --- | --- |
| `Ctrl` `K` | Open the command palette |
| `/` | Search |
| `C` | Write a message |
| `J` / `K` | Next / previous message |
| `R` | Reply |
| `S` | Star |
| `U` | Mark as read or unread |
| `E` | Archive |
| `M` | Move to a folder |
| `Delete` | Move to Trash |
| `Ctrl` `Enter` | Send |
| `Esc` | Close |

## Conversations

Replies are grouped by default within the messages loaded for the current folder or filter. Select the number below a sender's avatar to expand or collapse the conversation. Opening the group leaves unread messages unread. Select a reply to read it, or use **J** and **K** to move through visible rows.

Use **Group by conversation** beside the folder title to switch back to individual messages. Windhover remembers your choice. Search results and drafts always stay separate. Loading older mail can reveal more replies.

## Moving mail

Open a message and choose **Move to folder** in the toolbar or press **M**. Type part of a folder name, then choose it with the arrow keys and **Enter**. Press **Esc** to cancel. You can also click a folder.

The picker shows destinations in the current mailbox, including your own folders from the last sync. Starred is a filtered view. Drafts use the separate draft editor. Moves are saved locally and sync when you reconnect. If a custom destination disappears before the move reaches the server, check the original folder.

## Limits

- Sync starts with recent mail. In a folder's **All** tab, scroll to the bottom and choose **Load older mail** to download another batch. Downloaded mail stays available for offline reading and search.
- Windhover checks for mail while open, including when minimized. You can read downloaded mail offline. When the connection returns, Windhover checks all folders and tries to upload pending changes.
- The sidebar shows the next retry after a sync problem. Choose **Sync mail now** to try sooner. If you see **Check sign-in**, check your account settings and try syncing manually. Windhover never automatically resends an outgoing email.
- You write in plain text. Formatted drafts from other apps lose their formatting when edited here.
- Opening or saving attachments needs a connection unless the file is cached. Windhover keeps recently downloaded files from one message in memory. Forwarding needs the complete set of attachments and may download the whole message.
- You can attach up to eight files, 10 MB each and 20 MB in total.
- Sending, drafts and attachments have been tried with Outlook, but nothing has been tested with Gmail yet.

## More

- [How it is built](docs/ARCHITECTURE.md)
- [Contributing](CONTRIBUTING.md)
- [Privacy](PRIVACY.md): what is stored, and what the app connects to
- [Security](SECURITY.md): how to report a problem privately

## License

[MIT](LICENSE). Bundled fonts, icons and libraries keep their own licenses; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). The "Liquid Glass" theme is an independent design and is not made or endorsed by Apple.

# Checking Gmail and Microsoft by hand

The automatic tests use made-up mail and never sign in to a real provider. This list covers what they cannot. Go through it once per provider, before a release or after a change to sync, drafts or sending.

## You need

- **A spare Gmail or Microsoft account** with no private mail. The steps move, change and delete messages.
- **A second address you own**, to exchange mail with it. Do not add this one to Windhover. Never send from the spare account to itself, because that tests something else.
- **The spare account's webmail**, open in a browser. "Webmail" below always means the spare account.

Get the spare account ready:

| Provider | Before you start |
| --- | --- |
| Gmail | Turn on 2-Step Verification and create an [app password](https://support.google.com/accounts/answer/185833). Google does not offer app passwords on every account. |
| Outlook.com | Turn on **Let devices and apps use IMAP** in the [mail settings](https://support.microsoft.com/office/8361e398-8af4-4e97-b147-6c6c4ac95353). |
| Microsoft 365 | An administrator may have to approve Windhover, and to allow IMAP and authenticated SMTP for the mailbox. |

In webmail, create a folder (a label in Gmail) called `Windhover test`. Then send about ten short messages from the second address to the spare account, one of them with a file attached and one with a picture placed in the text.

## Start a separate copy

This keeps the test away from the Windhover you use every day. In PowerShell, from the project root:

```powershell
npm run desktop:build
$test = "$env:USERPROFILE\windhover-provider-test"
New-Item -ItemType Directory $test
Copy-Item src-tauri\target\release\windhover.exe $test
@'
@echo off
set "WINDHOVER_DATA_DIR=%~dp0data"
start "" "%~dp0windhover.exe"
'@ | Set-Content -Encoding ascii "$test\start-test.cmd"
& "$test\start-test.cmd"
```

Always start it with `start-test.cmd`. Opening `windhover.exe` directly uses your everyday mail.

**Stop if you see any mail.** The first start must show the sign-in screen. If it does not, close the window and check the steps above.

## Checks

Changes reach the server a few seconds after you make them, so wait a moment and refresh webmail before you compare. If webmail has not caught up after a minute, count the step as failed.

### Reading

- [ ] **1. Sign in.** Add the spare account. The ten messages appear in the Inbox, and the status at the bottom left shows no problem.
- [ ] **2. Folders.** Sent, Drafts, Archive, Junk and Trash show the same mail as webmail. `Windhover test` is under **Folders**. No second Sent, Junk or Trash is listed there, also not under another name such as **Deleted**.
- [ ] **3. Read and star.** Open a message and star another. Webmail shows both changes. Then mark one as unread and star one in webmail, and choose **Sync mail now**. Windhover shows both.
- [ ] **4. Many at once.** In webmail, mark all ten as unread. Sync, then choose **Mark all as read**. Webmail shows all ten as read.
- [ ] **5. With pauses.** Mark five messages as unread in webmail, and sync. Open three of them a few seconds apart. Wait a minute and open the fourth. Straight away, disconnect and reconnect the network, wait until the status no longer says **Offline**, and open the fifth. Webmail shows all five as read.
- [ ] **6. Attachment and picture.** Open the attached file, then save it. Both match the original. In the message with the picture, choose **Load embedded images** if it is offered. The picture appears.

### Moving

- [ ] **7. Archive, move, delete.** Archive one message, move one to `Windhover test`, and move one to Trash. In webmail, each has left the Inbox and is in the right place: for Gmail, the archived one is in **All Mail**.
- [ ] **8. Back again.** In Windhover, move the archived message back to the Inbox. After a sync, it is in the Inbox once and no longer in Archive.

### Writing

- [ ] **9. Draft.** Start a message with a subject and some text, and close it. Webmail shows one draft. Reopen it in Windhover, change the text, and close it. Webmail still shows one draft, with the new text. Gmail also keeps the old version in its bin, which is expected.
- [ ] **10. Discard.** Open that draft again and discard it. It leaves Drafts in Windhover and in webmail.
- [ ] **11. Send.** Send a message with an attachment to the second address. It arrives once, and the file opens. After two minutes, Sent shows one copy in Windhover and one in webmail. The file opens from Sent too.
- [ ] **12. Reply.** Answer that message from the second address, then reply to the answer from Windhover. All three appear as one conversation in both mailboxes.

### In the background

- [ ] **13. Notification.** Minimize Windhover and send a new message from the second address. Windows shows one notification within about four minutes. Clicking it opens that message.
- [ ] **14. Offline.** Disconnect the network. Star one message, archive another, and close Windhover. Start it again with `start-test.cmd`: both changes are still there. Reconnect. Webmail shows both changes.
- [ ] **15. Left open.** Leave Windhover open for more than an hour, then star a message. Webmail shows the star, and the status does not say **Check sign-in**. Microsoft sign-ins expire after about an hour and have to be renewed without asking you.
- [ ] **16. Older mail (optional).** This needs a folder with more than 200 messages. Scroll to the bottom of **All** and choose **Load older mail** until it is no longer offered. No message is missing or listed twice.

## Write down the result

For each provider, note the date, the commit (`git rev-parse --short HEAD`), the kind of account, and the numbers of the steps that failed. For a failure, add what you expected, what happened, and the words in Windhover's notice or status.

Leave out addresses, passwords and message text, and check screenshots for them.

## Clean up

The order matters. Saved sign-ins are in Windows Credential Manager, so deleting the folder does not remove them.

1. In the test copy, open **Settings**, then **Accounts**, and remove the spare account.
2. Close Windhover and delete the `windhover-provider-test` folder from your user folder. Delete the attachment you saved from Downloads.
3. Gmail: delete the app password in your Google Account. Microsoft: remove Windhover from the account's app permissions.

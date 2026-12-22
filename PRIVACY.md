# Privacy

Windhover runs on your computer. There is no Windhover server, account, analytics or telemetry, and the developer receives nothing from the app.

## What it connects to

- **Your mail servers**, to download, change and send your mail.
- **Microsoft**, if you add a Microsoft account. You sign in on Microsoft's page in your browser, and the app never sees that password.
- **Servers chosen by a message's sender**, only after you choose **Show images** in that message. They can then see that you opened it.
- **Websites**, only when you click a link. They open in your browser.

## What it stores

- **Mail and account settings** are in a database in your Windows user profile, under `AppData\Roaming\desktop.windhover.mail`. The database is not encrypted, so anyone who can read your Windows files can read it.
- **Passwords and Microsoft sign-in tokens** are in Windows Credential Manager.
- **Attachments you save** go to your Downloads folder. Copies made to open one are removed the next time the app starts.

## Removing it

Removing an account in **Settings** deletes its mail and sign-in from this computer. Mail on the server stays. You can withdraw the app's access to a Microsoft account at any time in your Microsoft account's app permissions.

Uninstalling Windhover keeps your mail database, so you can install it again later. Tick **Delete the application data** in the uninstaller to remove the database too. Neither choice removes saved sign-ins, so remove your accounts in **Settings** before you uninstall. If you have already uninstalled, delete the entries ending in `desktop.windhover.mail` in Windows Credential Manager.

use crate::error::{AppError, AppResult};
use crate::files;
use crate::mail::{self, Credential};
use crate::microsoft::{self, StoredToken};
use crate::models::*;
use crate::secrets;
use crate::sync;
use crate::{db::Database, AppState};
use base64::Engine as _;
use chrono::Utc;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};
use std::time::{Duration, Instant};
use tauri::ipc::{Channel, JavaScriptChannelId};
use tauri::{AppHandle, Manager, State, Webview};
use tokio::sync::oneshot;

const MICROSOFT_IMAP_HOST: &str = "outlook.office365.com";
/// How long a connection waits for another change after sending one.
const KEEP_OPEN: Duration = Duration::from_secs(30);
/// How long a kept connection may take to show that it still works.
const KEPT_ANSWER: Duration = Duration::from_secs(5);
const MAX_FILES: usize = 8;
const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
const MAX_TOTAL_BYTES: u64 = 20 * 1024 * 1024;

/// A message's files with their contents.
type MailFiles = Arc<Vec<mail::MailFile>>;

/// Only a complete download can be forwarded. Individual files are keyed
/// by the displayed position because a message can repeat a filename.
pub enum CachedFiles {
    Complete(MailFiles),
    Selected(HashMap<usize, MailFiles>),
}

impl CachedFiles {
    fn complete(&self) -> Option<MailFiles> {
        match self {
            Self::Complete(files) => Some(files.clone()),
            Self::Selected(_) => None,
        }
    }

    fn get(&self, shown: &[Attachment], index: usize) -> Option<(MailFiles, usize)> {
        match self {
            Self::Complete(files) => Some((files.clone(), find_file(shown, files, index)?)),
            Self::Selected(files) => {
                let cached = files.get(&index)?;
                let file = &cached.first()?.0;
                let wanted = shown.get(index)?;
                (file.name == wanted.name && (wanted.size == 0 || file.size == wanted.size))
                    .then(|| (cached.clone(), 0))
            }
        }
    }

    fn remember(&mut self, index: usize, file: MailFiles) {
        let Self::Selected(files) = self else { return };
        let bytes = file[0].0.size;
        if bytes > MAX_TOTAL_BYTES {
            return;
        }
        if files.len() >= MAX_FILES
            || files.values().map(|entry| entry[0].0.size).sum::<u64>() + bytes > MAX_TOTAL_BYTES
        {
            files.clear();
        }
        files.insert(index, file);
    }
}

/// The secret needed to talk to an account's mail servers right now.
async fn credential(state: &AppState, account: &Account) -> AppResult<Credential> {
    if account.auth != "microsoft" {
        return secrets::load_password(&account.id).map(Credential::Password);
    }
    let mut tokens = state.tokens.lock().await;
    if let Some((token, until)) = tokens.get(&account.id) {
        if Instant::now() < *until {
            return Ok(Credential::AccessToken(token.clone()));
        }
    }
    let stored: StoredToken = serde_json::from_str(&secrets::load_long_secret(&account.id)?)?;
    let (access_token, lifetime, next) = microsoft::refresh(&stored).await?;
    save_token(&account.id, &next)?;
    tokens.insert(
        account.id.clone(),
        (access_token.clone(), Instant::now() + lifetime),
    );
    Ok(Credential::AccessToken(access_token))
}

fn account_lock(state: &AppState, account_id: &str) -> Arc<tokio::sync::Mutex<()>> {
    state
        .account_locks
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .entry(account_id.to_string())
        .or_default()
        .clone()
}

async fn connect(state: &AppState, account: &Account) -> AppResult<mail::ImapSession> {
    let credential = credential(state, account).await?;
    mail::connect_imap(
        &account.imap_host,
        account.imap_port,
        &account.username,
        &credential,
    )
    .await
}

async fn logout(mut session: mail::ImapSession) {
    let _ = tokio::time::timeout(Duration::from_secs(5), session.logout()).await;
}

/// Returns a ticket for the connection if it was kept open.
async fn push_now(state: &AppState, account_id: &str) -> AppResult<Option<u64>> {
    let lock = account_lock(state, account_id);
    let _running = lock.lock().await;
    if !lock_db(state)?.has_changes(account_id)? {
        return Ok(None);
    }
    let account = { lock_db(state)?.get_account(account_id)? };
    let mut session = match state.kept.take(account_id, KEPT_ANSWER).await {
        Some(session) => session,
        None => connect(state, &account).await?,
    };
    if let Err(error) = sync::push(&mut session, &state.db, account_id).await {
        logout(session).await;
        return Err(error);
    }
    let ticket = state.kept.keep(account_id, session);
    // The account may have been removed in the meantime.
    if let Err(error) = lock_db(state)?.get_account(account_id) {
        state.kept.forget(account_id);
        return Err(error);
    }
    Ok(Some(ticket))
}

/// Send changes to the server shortly after they are made. Several changes in
/// quick succession go together. A failure leaves them pending for the next
/// sync, which reports it.
fn push_soon(app: AppHandle, account_id: String) {
    let queued = app
        .state::<AppState>()
        .queued_pushes
        .lock()
        .map(|mut queued| queued.insert(account_id.clone()))
        .unwrap_or(false);
    if !queued {
        return;
    }
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let state = app.state::<AppState>();
        if let Ok(mut queued) = state.queued_pushes.lock() {
            queued.remove(&account_id);
        }
        if let Ok(Some(ticket)) = push_now(state.inner(), &account_id).await {
            tokio::time::sleep(KEEP_OPEN).await;
            if let Some(session) = state.kept.expire(&account_id, ticket) {
                logout(session).await;
            }
        }
    });
}

/// Link a message sent from here to the copy the server filed in Sent. Returns
/// false if the server has not filed it yet.
async fn find_sent_copy(state: &AppState, account_id: &str, id: &str) -> AppResult<bool> {
    let lock = account_lock(state, account_id);
    let _running = lock.lock().await;
    if lock_db(state)?.location(id)?.is_some() {
        return Ok(true);
    }
    let account = { lock_db(state)?.get_account(account_id)? };
    let mut session = connect(state, &account).await?;
    let pulled = sync::pull(&mut session, &state.db, account_id, sync::Scope::Sent).await;
    logout(session).await;
    pulled?;
    Ok(lock_db(state)?.location(id)?.is_some())
}

/// Servers need a moment to file sent mail, so look a few times. If it does not
/// show up, the next full sync finds it.
fn find_sent_copy_soon(app: AppHandle, account_id: String, id: String) {
    tauri::async_runtime::spawn(async move {
        for seconds in [4, 15, 60] {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            let state = app.state::<AppState>();
            if let Ok(true) = find_sent_copy(state.inner(), &account_id, &id).await {
                return;
            }
        }
    });
}

fn save_token(account_id: &str, token: &StoredToken) -> AppResult<()> {
    secrets::save_long_secret(account_id, &serde_json::to_string(token)?)
}

fn lock_db(state: &AppState) -> AppResult<MutexGuard<'_, Database>> {
    state
        .db
        .lock()
        .map_err(|_| AppError::Validation("The local mail index is busy. Try again.".into()))
}

fn validate_account_input(input: &AddAccountInput) -> AppResult<()> {
    let required = [
        ("Account name", &input.label),
        ("Your name", &input.owner_name),
        ("Email address", &input.email),
        ("Username", &input.username),
        ("IMAP server", &input.imap_host),
        ("SMTP server", &input.smtp_host),
    ];
    for (label, value) in required {
        if value.trim().is_empty() {
            return Err(AppError::Validation(format!("{label} is required.")));
        }
    }
    if input.password.is_empty() {
        return Err(AppError::Validation(
            "An app password is required to connect.".into(),
        ));
    }
    if !input.email.contains('@') || input.email.chars().any(char::is_whitespace) {
        return Err(AppError::Validation("Enter a valid email address.".into()));
    }
    if input.imap_port == 0 || input.smtp_port == 0 {
        return Err(AppError::Validation(
            "IMAP and SMTP ports must be between 1 and 65535.".into(),
        ));
    }
    for (label, host) in [
        ("IMAP server", &input.imap_host),
        ("SMTP server", &input.smtp_host),
    ] {
        if host.chars().any(char::is_whitespace) || host.contains("://") {
            return Err(AppError::Validation(format!(
                "{label} should be a hostname such as imap.example.com, not a URL."
            )));
        }
    }
    Ok(())
}

fn validate_outgoing(input: &SendInput) -> AppResult<()> {
    if input.subject.trim().is_empty() && input.body.trim().is_empty() {
        return Err(AppError::Validation(
            "Write a subject or a message before sending.".into(),
        ));
    }
    if crate::db::parse_contact_list(&input.to).is_empty() {
        return Err(AppError::Validation(
            "Add at least one valid recipient.".into(),
        ));
    }
    for (field, value) in [("Cc", &input.cc), ("Bcc", &input.bcc)] {
        // One bad address makes the whole list unreadable; never drop the rest.
        if !value.trim().is_empty() && crate::db::parse_contact_list(value).is_empty() {
            return Err(AppError::Validation(format!(
                "Check the {field} addresses: at least one is not complete."
            )));
        }
    }
    if input.attachments.len() > MAX_FILES {
        return Err(AppError::Validation(
            "A message can carry up to 8 attachments.".into(),
        ));
    }
    let mut total = 0u64;
    for attachment in &input.attachments {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(&attachment.data_base64)
            .map_err(|_| AppError::Validation("An attachment could not be decoded.".into()))?;
        if decoded.len() as u64 > MAX_FILE_BYTES {
            return Err(AppError::Validation(format!(
                "{} is larger than the 10 MB attachment limit.",
                attachment.name
            )));
        }
        total += decoded.len() as u64;
    }
    if total > MAX_TOTAL_BYTES {
        return Err(AppError::Validation(
            "Attachments total more than the 20 MB message limit.".into(),
        ));
    }
    Ok(())
}

#[tauri::command]
pub fn set_mailbox_idle(window: tauri::WebviewWindow, idle: bool) {
    #[cfg(windows)]
    if window.label() == "main" && matches!(window.is_minimized(), Ok(false)) {
        crate::webview::request_memory_target(&window, idle);
    }
    #[cfg(not(windows))]
    let _ = (window, idle);
}

#[tauri::command]
pub async fn list_accounts(state: State<'_, AppState>) -> AppResult<Vec<Account>> {
    lock_db(state.inner())?.list_accounts()
}

#[tauri::command]
pub async fn list_messages(
    state: State<'_, AppState>,
    request: ListRequest,
) -> AppResult<Vec<MessageSummary>> {
    lock_db(state.inner())?.list_messages(&request)
}

#[tauri::command]
pub async fn search_messages(
    state: State<'_, AppState>,
    request: SearchRequest,
) -> AppResult<Vec<MessageSummary>> {
    lock_db(state.inner())?.search_messages(&request)
}

#[tauri::command]
pub async fn get_message(state: State<'_, AppState>, id: String) -> AppResult<MessageDetail> {
    lock_db(state.inner())?.get_message(&id)
}

#[tauri::command]
pub async fn set_message_state(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SetStateRequest,
) -> AppResult<MessageSummary> {
    let summary = lock_db(state.inner())?.set_message_state(&request)?;
    push_soon(app, summary.account_id.clone());
    Ok(summary)
}

#[tauri::command]
pub async fn mark_view_read(
    app: AppHandle,
    state: State<'_, AppState>,
    request: MarkViewReadRequest,
) -> AppResult<usize> {
    let changed = lock_db(state.inner())?.mark_view_read(&request)?;
    push_soon(app, request.account_id);
    Ok(changed)
}

#[tauri::command]
pub async fn list_folders(
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<Vec<FolderInfo>> {
    lock_db(state.inner())?.custom_folders(&account_id)
}

#[tauri::command]
pub async fn get_counts(state: State<'_, AppState>, account_id: String) -> AppResult<Counts> {
    lock_db(state.inner())?.counts(&account_id)
}

#[tauri::command]
pub async fn add_account(
    state: State<'_, AppState>,
    request: AddAccountInput,
) -> AppResult<Account> {
    validate_account_input(&request)?;
    mail::verify_imap(
        &request.imap_host,
        request.imap_port,
        &request.username,
        &Credential::Password(request.password.clone()),
    )
    .await?;

    let account = { lock_db(state.inner())?.add_account(&request)? };
    if let Err(error) = secrets::save_password(&account.id, &request.password) {
        let _ = lock_db(state.inner()).and_then(|db| db.remove_account(&account.id));
        return Err(error);
    }
    Ok(account)
}

#[tauri::command]
pub fn microsoft_config() -> MicrosoftConfig {
    MicrosoftConfig {
        has_built_in_client_id: !microsoft::BUILT_IN_CLIENT_ID.is_empty(),
        approval_url: microsoft::approval_url(microsoft::BUILT_IN_CLIENT_ID),
    }
}

/// Sign in through the browser, then add the mailbox. Signing in again with
/// the same address refreshes that account instead of adding a second one.
#[tauri::command]
pub async fn sign_in_microsoft(
    state: State<'_, AppState>,
    client_id: String,
) -> AppResult<Account> {
    let client_id = microsoft::resolve_client_id(&client_id)?;
    let (cancel, cancelled) = oneshot::channel();
    // Replacing the sender cancels any earlier attempt.
    *state
        .sign_in_cancel
        .lock()
        .map_err(|_| AppError::Validation("Sign-in is busy. Try again.".into()))? = Some(cancel);

    let signed_in = tokio::select! {
        result = microsoft::sign_in(&client_id, |url| open::that_detached(url)) => result?,
        _ = cancelled => return Err(AppError::Validation("Sign-in cancelled.".into())),
    };
    mail::verify_imap(
        MICROSOFT_IMAP_HOST,
        993,
        &signed_in.email,
        &Credential::AccessToken(signed_in.access_token),
    )
    .await?;

    let existing = lock_db(state.inner())?
        .list_accounts()?
        .into_iter()
        .find(|account| {
            account.auth == "microsoft" && account.email.eq_ignore_ascii_case(&signed_in.email)
        });
    if let Some(account) = existing {
        save_token(&account.id, &signed_in.token)?;
        return Ok(account);
    }

    let input = AddAccountInput {
        label: "Outlook".into(),
        owner_name: signed_in.name,
        email: signed_in.email.clone(),
        username: signed_in.email.clone(),
        password: String::new(),
        imap_host: MICROSOFT_IMAP_HOST.into(),
        imap_port: 993,
        smtp_host: microsoft::smtp_host(&signed_in.email).into(),
        smtp_port: 587,
    };
    let account = { lock_db(state.inner())?.add_account_with_auth(&input, "microsoft")? };
    if let Err(error) = save_token(&account.id, &signed_in.token) {
        let _ = secrets::delete_secret(&account.id);
        let _ = lock_db(state.inner()).and_then(|db| db.remove_account(&account.id));
        return Err(error);
    }
    Ok(account)
}

#[tauri::command]
pub fn cancel_sign_in(state: State<'_, AppState>) {
    if let Ok(mut cancel) = state.sign_in_cancel.lock() {
        if let Some(cancel) = cancel.take() {
            let _ = cancel.send(());
        }
    }
}

#[tauri::command]
pub async fn remove_account(state: State<'_, AppState>, account_id: String) -> AppResult<()> {
    lock_db(state.inner())?.get_account(&account_id)?;
    let _ = secrets::delete_secret(&account_id);
    state.tokens.lock().await.remove(&account_id);
    let removed = lock_db(state.inner())?.remove_account(&account_id);
    state.kept.forget(&account_id);
    removed
}

#[tauri::command]
pub async fn load_older(
    state: State<'_, AppState>,
    account_id: String,
    view: String,
    before: Option<u32>,
) -> AppResult<Option<u32>> {
    let state = state.inner();
    let lock = account_lock(state, &account_id);
    let _running = lock.lock().await;
    let account = { lock_db(state)?.get_account(&account_id)? };
    let mut session = connect(state, &account).await?;
    let result = sync::load_older(&mut session, &state.db, &account.id, &view, before).await;
    logout(session).await;
    result
}

/// Send pending changes, then bring every folder up to date, or only the Inbox
/// for a quick check. `inbox_ready` hears when the Inbox can be shown before the
/// rest is done.
#[tauri::command]
pub async fn sync_account(
    webview: Webview,
    state: State<'_, AppState>,
    account_id: String,
    inbox_only: Option<bool>,
    inbox_ready: Option<JavaScriptChannelId>,
) -> Result<SyncReport, crate::error::SyncFailure> {
    let scope = match inbox_only {
        Some(true) => sync::Scope::Inbox,
        _ => sync::Scope::Everything,
    };
    let inbox_ready: Option<Channel<()>> = inbox_ready.map(|id| id.channel_on(webview));
    let state = state.inner();
    let lock = account_lock(state, &account_id);
    let _running = lock.lock().await;
    let account = { lock_db(state)?.get_account(&account_id)? };

    let mut session = connect(state, &account).await?;
    let push_error = sync::push(&mut session, &state.db, &account.id)
        .await
        .err()
        .map(|error| error.to_string());
    if push_error.is_some() {
        // The connection may be what failed; pull over a fresh one.
        logout(session).await;
        session = connect(state, &account).await?;
    }
    let pulled = sync::pull_inbox_first(&mut session, &state.db, &account.id, scope, || {
        if let Some(channel) = &inbox_ready {
            let _ = channel.send(());
        }
    })
    .await;
    logout(session).await;
    let pulled = pulled?;

    Ok(SyncReport {
        fetched: pulled.fetched,
        new_messages: pulled.new_messages,
        changed: pulled.changed,
        new_inbox: pulled.new_inbox,
        push_error,
        synced_at: Utc::now().timestamp_millis(),
    })
}

/// Gmail and Microsoft file sent mail themselves; other servers usually do not.
fn saves_sent_copy(smtp_host: &str) -> bool {
    [
        "smtp.gmail.com",
        "smtp.office365.com",
        "smtp-mail.outlook.com",
    ]
    .iter()
    .any(|host| smtp_host.eq_ignore_ascii_case(host))
}

async fn append_to_sent(state: &AppState, account: &Account, raw: &[u8]) -> AppResult<()> {
    let Some(folder) = lock_db(state)?.sent_folder(&account.id)? else {
        return Ok(());
    };
    let mut session = connect(state, account).await?;
    let appended = tokio::time::timeout(
        mail::COMMAND_TIMEOUT,
        session.append(&folder, Some("(\\Seen)"), None, raw),
    )
    .await;
    logout(session).await;
    match appended {
        Ok(Ok(())) => Ok(()),
        _ => Err(AppError::Mail(
            "The sent copy could not be saved on the server.".into(),
        )),
    }
}

#[tauri::command]
pub async fn send_message(
    app: AppHandle,
    state: State<'_, AppState>,
    request: SendInput,
) -> AppResult<MessageDetail> {
    validate_outgoing(&request)?;
    let state = state.inner();
    let account = { lock_db(state)?.get_account(&request.account_id)? };
    let thread =
        { lock_db(state)?.thread(request.reply_to_id.as_deref(), request.draft_id.as_deref())? };
    let domain = account.email.rsplit('@').next().unwrap_or("localhost");
    let message_id = format!("<{}@{domain}>", uuid::Uuid::new_v4().simple());

    let credential = credential(state, &account).await?;
    let raw = mail::send_smtp(
        &account,
        &credential,
        &request,
        &message_id,
        thread.as_ref(),
    )
    .await?;
    // Store the local row first: a sync that sees the server's copy must find it.
    let sent =
        { lock_db(state)?.insert_outgoing(&account, &request, &message_id, thread.as_ref())? };
    if let Some(draft) = &request.draft_id {
        // The mail has gone, so a leftover draft must not look like a failure.
        let _ = lock_db(state)?.discard_draft(draft);
        push_soon(app.clone(), account.id.clone());
    }
    if !saves_sent_copy(&account.smtp_host) {
        // The mail has gone; failing to file a copy must not look like a
        // failed send, and the local copy remains.
        let _ = append_to_sent(state, &account, &raw).await;
    }
    if !request.attachments.is_empty() {
        // Its files open at once, without waiting for the server's copy.
        if let (Ok(mut last), Ok(files)) = (
            state.last_files.try_lock(),
            decode_files(request.attachments),
        ) {
            *last = Some((sent.summary.id.clone(), CachedFiles::Complete(files)));
        }
    }
    find_sent_copy_soon(app, account.id, sent.summary.id.clone());
    Ok(sent)
}

#[tauri::command]
pub async fn save_draft(
    state: State<'_, AppState>,
    request: SaveDraftRequest,
) -> AppResult<String> {
    lock_db(state.inner())?.save_draft(&request)
}

#[tauri::command]
pub async fn load_draft(state: State<'_, AppState>, id: String) -> AppResult<DraftContent> {
    lock_db(state.inner())?.load_draft(&id)
}

/// The composer closed, so what it saved can go to the server.
#[tauri::command]
pub async fn close_drafts(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
) -> AppResult<()> {
    lock_db(state.inner())?.close_drafts(&account_id)?;
    push_soon(app, account_id);
    Ok(())
}

#[tauri::command]
pub async fn discard_draft(
    app: AppHandle,
    state: State<'_, AppState>,
    account_id: String,
    id: String,
) -> AppResult<()> {
    lock_db(state.inner())?.discard_draft(&id)?;
    push_soon(app, account_id);
    Ok(())
}

fn decode_files(files: Vec<OutgoingAttachment>) -> AppResult<MailFiles> {
    let decoded = files
        .into_iter()
        .map(|file| {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&file.data_base64)
                .map_err(|_| AppError::Validation("An attachment could not be decoded.".into()))?;
            let size = bytes.len() as u64;
            let (name, mime) = (file.name, file.mime);
            Ok((Attachment { name, size, mime }, bytes))
        })
        .collect::<AppResult<Vec<_>>>()?;
    Ok(Arc::new(decoded))
}

/// The files of a message, from the server unless it is a draft kept here.
async fn message_files(state: &AppState, id: &str) -> AppResult<MailFiles> {
    if let Some(files) = lock_db(state)?.draft_files(id)? {
        return decode_files(files);
    }
    // Held during the download, so a second click waits instead of repeating it.
    let mut last = state.last_files.lock().await;
    if let Some(files) = last
        .as_ref()
        .filter(|(cached, _)| cached == id)
        .and_then(|(_, cache)| cache.complete())
    {
        return Ok(files);
    }
    let (mut session, location) = message_session(state, id).await?;
    let raw = sync::fetch_message(&mut session, &location).await;
    logout(session).await;
    let raw = raw?;
    let files: MailFiles = Arc::new(mail::extract_files(&raw)?.1);
    *last = Some((id.to_string(), CachedFiles::Complete(files.clone())));
    Ok(files)
}

async fn message_session(
    state: &AppState,
    id: &str,
) -> AppResult<(mail::ImapSession, crate::db::Location)> {
    let account_id = lock_db(state)?.get_message(id)?.summary.account_id;
    let mut location = lock_db(state)?.location(id)?;
    for seconds in [0, 3, 6] {
        if location.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        find_sent_copy(state, &account_id, id).await?;
        location = lock_db(state)?.location(id)?;
    }
    let location = location.ok_or_else(|| {
        AppError::Validation(
            "Your mail server has not filed this message yet. Try again in a minute.".into(),
        )
    })?;
    let account = { lock_db(state)?.get_account(&account_id)? };
    Ok((connect(state, &account).await?, location))
}

#[tauri::command]
pub async fn load_inline_images(
    state: State<'_, AppState>,
    id: String,
    ids: Vec<String>,
) -> AppResult<mail::InlineImages> {
    let (mut session, location) = message_session(state.inner(), &id).await?;
    let images = sync::fetch_inline_images(&mut session, &location, &ids).await;
    logout(session).await;
    images
}

/// Which of the message's files is the one listed at `index`. A server may label
/// or encode a sent file a little differently, so the same name in the same
/// place is enough when nothing matches exactly.
fn find_file(shown: &[Attachment], files: &[mail::MailFile], index: usize) -> Option<usize> {
    let wanted = shown.get(index)?;
    let is_at = |test: &dyn Fn(&Attachment) -> bool| {
        files
            .get(index)
            .is_some_and(|(file, _)| test(file))
            .then_some(index)
    };
    // Header-only sync has no decoded size. Prefer the original position
    // even when another attachment with the same name is empty.
    if wanted.size == 0 {
        return is_at(&|file| file.name == wanted.name);
    }
    is_at(&|file| file == wanted)
        .or_else(|| files.iter().position(|(file, _)| file == wanted))
        .or_else(|| is_at(&|file| file.name == wanted.name))
}

/// The file shown at `index`, by the list the reader has on screen.
async fn message_file(state: &AppState, id: &str, index: usize) -> AppResult<(MailFiles, usize)> {
    let shown = lock_db(state)?.get_message(id)?.attachments;
    let unavailable = || AppError::Validation("That attachment is no longer available.".into());
    shown.get(index).ok_or_else(unavailable)?;
    if let Some(files) = lock_db(state)?.draft_files(id)? {
        return CachedFiles::Complete(decode_files(files)?)
            .get(&shown, index)
            .ok_or_else(unavailable);
    }
    let mut last = state.last_files.lock().await;
    if let Some(hit) = last
        .as_ref()
        .filter(|(cached, _)| cached == id)
        .and_then(|(_, cache)| cache.get(&shown, index))
    {
        return Ok(hit);
    }
    let (mut session, location) = message_session(state, id).await?;
    let download = sync::fetch_attachment(&mut session, &location, &shown, index).await;
    logout(session).await;
    match download? {
        sync::AttachmentDownload::Complete(files) => {
            let cache = CachedFiles::Complete(Arc::new(files));
            let hit = cache.get(&shown, index).ok_or_else(unavailable)?;
            *last = Some((id.to_owned(), cache));
            Ok(hit)
        }
        sync::AttachmentDownload::Selected(file) => {
            let files = Arc::new(vec![file]);
            if !matches!(last.as_ref(), Some((cached, CachedFiles::Selected(_))) if cached == id) {
                *last = Some((id.to_owned(), CachedFiles::Selected(HashMap::new())));
            }
            if let Some((_, cache)) = last.as_mut() {
                cache.remember(index, files.clone());
            }
            Ok((files, 0))
        }
    }
}

/// Every file of a message, ready to be attached to another one.
#[tauri::command]
pub async fn load_attachments(
    state: State<'_, AppState>,
    id: String,
) -> AppResult<Vec<OutgoingAttachment>> {
    let files = message_files(state.inner(), &id).await?;
    let total: u64 = files.iter().map(|(file, _)| file.size).sum();
    if let Some((file, _)) = files.iter().find(|(file, _)| file.size > MAX_FILE_BYTES) {
        return Err(AppError::Validation(format!(
            "{} is larger than the 10 MB attachment limit.",
            file.name
        )));
    }
    if files.len() > MAX_FILES || total > MAX_TOTAL_BYTES {
        return Err(AppError::Validation(
            "The original has more than 8 files or 20 MB. Save the ones you need and attach those."
                .into(),
        ));
    }
    Ok(files
        .iter()
        .map(|(file, bytes)| OutgoingAttachment {
            name: file.name.clone(),
            mime: file.mime.clone(),
            size: file.size,
            data_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        })
        .collect())
}

/// Save one attachment in Downloads and return the name it was given.
#[tauri::command]
pub async fn save_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    index: usize,
) -> AppResult<String> {
    let (files, at) = message_file(state.inner(), &id, index).await?;
    let folder = app.path().download_dir().map_err(|error| {
        AppError::Validation(format!("The Downloads folder could not be found: {error}"))
    })?;
    let (file, bytes) = &files[at];
    let path = files::write_new(&folder, &file.name, bytes)?;
    Ok(path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default())
}

pub fn opened_files_dir(app: &AppHandle) -> tauri::Result<PathBuf> {
    Ok(app.path().app_cache_dir()?.join("opened"))
}

/// Open one attachment in its usual app.
#[tauri::command]
pub async fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    index: usize,
) -> AppResult<()> {
    let shown = lock_db(state.inner())?.get_message(&id)?.attachments;
    if shown
        .get(index)
        .is_some_and(|file| !files::can_open(&file.name))
    {
        return Err(AppError::Validation(
            "This type of file could run a program, so Windhover will not open it. You can save it instead."
                .into(),
        ));
    }
    let (files, at) = message_file(state.inner(), &id, index).await?;
    let folder = opened_files_dir(&app)
        .map_err(|error| AppError::Validation(format!("The file could not be opened: {error}")))?
        .join(uuid::Uuid::new_v4().simple().to_string());
    let (file, bytes) = &files[at];
    let path = files::write_new(&folder, &file.name, bytes)?;
    open::that_detached(path)
        .map_err(|error| AppError::Validation(format!("The file could not be opened: {error}")))
}

/// Announce new mail; the page calls this only while it is not in front.
#[tauri::command]
pub async fn notify_new_mail(
    app: AppHandle,
    account_id: String,
    messages: Vec<NewMail>,
) -> AppResult<()> {
    let Some(first) = messages.first() else {
        return Ok(());
    };
    let (title, body) = if messages.len() == 1 {
        (first.from_name.clone(), first.subject.clone())
    } else {
        let mut names: Vec<&str> = Vec::new();
        for message in &messages {
            if !names.contains(&message.from_name.as_str()) {
                names.push(&message.from_name);
            }
        }
        names.truncate(4);
        (format!("{} new messages", messages.len()), names.join(", "))
    };
    #[cfg(windows)]
    crate::notify::show(&app, &title, &body, account_id, first.id.clone())
        .map_err(|error| AppError::Validation(format!("The notification failed: {error}")))?;
    #[cfg(not(windows))]
    let _ = (app, account_id, title, body);
    Ok(())
}

#[tauri::command]
pub async fn open_external(url: String) -> AppResult<()> {
    let lower = url.to_ascii_lowercase();
    if !(lower.starts_with("https://") || lower.starts_with("http://")) {
        return Err(AppError::Validation(
            "Only web links can be opened from a message.".into(),
        ));
    }
    open::that_detached(url)
        .map_err(|error| AppError::Validation(format!("The link could not be opened: {error}")))
}

#[cfg(all(test, windows))]
mod resources;

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str, mime: &str) -> Attachment {
        Attachment {
            name: name.into(),
            size: 3,
            mime: mime.into(),
        }
    }

    #[test]
    fn cached_selections_reuse_bytes_but_cannot_replace_a_forward() {
        let mut cache = CachedFiles::Selected(HashMap::new());
        let mut shown = [
            file("same.pdf", "application/pdf"),
            file("same.pdf", "application/pdf"),
        ];
        let first = Arc::new(vec![(shown[0].clone(), vec![1, 2, 3])]);
        let second = Arc::new(vec![(shown[1].clone(), vec![4, 5, 6])]);
        cache.remember(0, first.clone());
        assert!(cache.get(&shown, 1).is_none());
        cache.remember(1, second.clone());
        shown[0].size = 0;
        assert!(Arc::ptr_eq(&cache.get(&shown, 0).unwrap().0, &first));
        assert!(Arc::ptr_eq(&cache.get(&shown, 1).unwrap().0, &second));
        assert!(cache.complete().is_none());
        shown[0].name = "different.pdf".into();
        assert!(cache.get(&shown, 0).is_none());

        let mut oversized = shown[0].clone();
        oversized.size = MAX_TOTAL_BYTES + 1;
        cache.remember(0, Arc::new(vec![(oversized, Vec::new())]));
        assert!(cache.get(&shown, 0).is_none());
        let all = Arc::new(vec![first[0].clone(), second[0].clone()]);
        let complete = CachedFiles::Complete(all.clone());
        assert!(Arc::ptr_eq(&complete.complete().unwrap(), &all));
        assert_eq!(complete.get(&shown, 1).unwrap().1, 1);
    }

    #[test]
    fn deferred_files_with_duplicate_names_keep_their_positions() {
        let mut unknown = file("a.pdf", "application/pdf");
        unknown.size = 0;
        let shown = [unknown.clone(), unknown.clone()];
        let files = [
            (file("a.pdf", "application/pdf"), vec![1, 2, 3]),
            (unknown, vec![]),
        ];
        assert_eq!(find_file(&shown, &files, 0), Some(0));
        assert_eq!(find_file(&shown, &files, 1), Some(1));
    }

    #[test]
    fn a_listed_file_is_found_even_if_the_server_relabels_it() {
        let shown = [
            file("a.pdf", "application/pdf"),
            file("b.csv", "text/csv"),
            file("c.txt", "text/plain"),
        ];
        let files = vec![
            (file("b.csv", "text/csv"), vec![]),
            (file("a.pdf", "application/pdf"), vec![]),
            (file("c.txt", "application/octet-stream"), vec![]),
        ];
        assert_eq!(find_file(&shown, &files, 0), Some(1));
        assert_eq!(find_file(&shown, &files, 1), Some(0));
        assert_eq!(find_file(&shown, &files, 2), Some(2));
        assert_eq!(find_file(&shown, &files, 3), None);
        assert_eq!(find_file(&shown, &files[..2], 2), None);
    }
}

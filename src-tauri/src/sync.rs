//! Two-way IMAP sync for every folder of an account.
//!
//! Each row remembers where its message lives on the server and what the
//! server last said about it. Any difference from the local state is a change
//! that still has to be pushed, so changes survive restarts and working offline.

use crate::db::{Database, DraftUpload, Flag, Location, Pending, RemoteFlags, Removal};
use crate::error::{AppError, AppResult};
use crate::mail::{build_draft, parse_rfc822, COMMAND_TIMEOUT};
use crate::models::NewMail;
use async_imap::imap_proto::{AttributeValue, MailboxDatum, Response, Status};
use async_imap::types::NameAttribute;
use async_imap::Session;
use base64::Engine as _;
use futures_util::StreamExt;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite};

/// How many of the newest messages of each folder are downloaded.
pub const PER_FOLDER: usize = 200;
/// How many messages are looked at together. Their size decides how many are
/// then downloaded together.
const CHUNK: usize = 100;
/// How many messages have their flags changed by one command.
const FLAG_CHUNK: usize = 100;
/// Whole messages can be 25 MB or more, so moving one gets longer.
const TRANSFER_TIMEOUT: Duration = Duration::from_secs(240);

pub trait Stream: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + std::fmt::Debug + Send> Stream for T {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    /// The name as the server spells it; always sent back unchanged.
    pub name: String,
    /// inbox, sent, drafts, archive, junk, trash or custom.
    pub role: &'static str,
    /// Gmail's "All Mail": the archive, which also repeats every other folder.
    pub all_mail: bool,
}

impl Folder {
    /// The value stored in `messages.folder`.
    pub fn key(&self) -> String {
        match self.role {
            "custom" => format!("folder:{}", self.name),
            role => role.to_string(),
        }
    }
}

pub struct Listed {
    pub name: String,
    pub delimiter: Option<String>,
    pub attributes: Vec<NameAttribute<'static>>,
}

#[derive(Default, Debug)]
pub struct PullReport {
    pub fetched: usize,
    pub new_messages: usize,
    /// True when the server had anything Windhover did not already know.
    pub changed: bool,
    /// Unread Inbox mail that arrived, unless the Inbox was being filled for
    /// the first time.
    pub new_inbox: Vec<NewMail>,
}

fn lock(db: &Mutex<Database>) -> AppResult<MutexGuard<'_, Database>> {
    db.lock()
        .map_err(|_| AppError::Validation("The local mail index is busy. Try again.".into()))
}

fn imap_error(context: &str, error: impl std::fmt::Display) -> AppError {
    AppError::Mail(format!("{context}: {error}"))
}

async fn timed<T>(
    context: &str,
    future: impl Future<Output = async_imap::error::Result<T>>,
) -> AppResult<T> {
    tokio::time::timeout(COMMAND_TIMEOUT, future)
        .await
        .map_err(|_| AppError::Mail(format!("{context}: the server did not answer in time.")))?
        .map_err(|e| imap_error(context, e))
}

/// Read a response stream to its end, so the next command starts clean.
async fn drain<T>(
    context: &str,
    stream: impl futures_util::Stream<Item = async_imap::error::Result<T>>,
) -> AppResult<Vec<T>> {
    let mut stream = std::pin::pin!(stream);
    let mut items = Vec::new();
    loop {
        let next = tokio::time::timeout(COMMAND_TIMEOUT, stream.next())
            .await
            .map_err(|_| {
                AppError::Mail(format!("{context}: the server did not answer in time."))
            })?;
        match next {
            Some(item) => items.push(item.map_err(|e| imap_error(context, e))?),
            None => return Ok(items),
        }
    }
}

/// Decide what each server folder is. Special-use attributes (RFC 6154) win;
/// otherwise the usual names are recognised.
pub fn classify(listed: &[Listed]) -> Vec<Folder> {
    let attribute_role = |entry: &Listed| {
        entry.attributes.iter().find_map(|a| match a {
            NameAttribute::Sent => Some("sent"),
            NameAttribute::Drafts => Some("drafts"),
            NameAttribute::Junk => Some("junk"),
            NameAttribute::Trash => Some("trash"),
            NameAttribute::Archive | NameAttribute::All => Some("archive"),
            _ => None,
        })
    };
    let name_role = |entry: &Listed| {
        let mut name = entry.name.to_ascii_lowercase();
        if let Some(delimiter) = entry.delimiter.as_deref() {
            for parent in ["inbox", "[gmail]", "[google mail]"] {
                if let Some(rest) = name.strip_prefix(&format!("{parent}{delimiter}")) {
                    name = rest.to_string();
                }
            }
        }
        match name.as_str() {
            "sent" | "sent items" | "sent messages" | "sent mail" => Some("sent"),
            "drafts" => Some("drafts"),
            "junk" | "junk email" | "junk e-mail" | "spam" | "bulk mail" => Some("junk"),
            "trash" | "deleted items" | "deleted messages" | "bin" => Some("trash"),
            "archive" => Some("archive"),
            _ => None,
        }
    };
    let skipped = |entry: &Listed| {
        entry.attributes.iter().any(|a| match a {
            NameAttribute::NoSelect | NameAttribute::Flagged => true,
            NameAttribute::Extension(other) => {
                other.eq_ignore_ascii_case("\\Important")
                    || other.eq_ignore_ascii_case("\\NonExistent")
            }
            _ => false,
        })
    };

    let usable: Vec<&Listed> = listed.iter().filter(|entry| !skipped(entry)).collect();
    let mut roles: HashMap<&str, &'static str> = HashMap::new();
    let mut taken: HashSet<&'static str> = HashSet::new();
    for entry in &usable {
        if entry.name.eq_ignore_ascii_case("inbox") {
            roles.insert(&entry.name, "inbox");
            taken.insert("inbox");
        }
    }
    type Rule<'a> = &'a dyn Fn(&Listed) -> Option<&'static str>;
    let rules: [Rule; 2] = [&attribute_role, &name_role];
    for rule in rules {
        for entry in &usable {
            if roles.contains_key(entry.name.as_str()) {
                continue;
            }
            if let Some(role) = rule(entry) {
                if taken.insert(role) {
                    roles.insert(&entry.name, role);
                }
            }
        }
    }

    let mut folders: Vec<Folder> = usable
        .iter()
        .map(|entry| Folder {
            name: entry.name.clone(),
            role: roles.get(entry.name.as_str()).copied().unwrap_or("custom"),
            all_mail: entry.attributes.contains(&NameAttribute::All),
        })
        .collect();
    // Inbox first. All Mail last, so only what is nowhere else counts as archived.
    folders.sort_by_key(|folder| (folder.all_mail, folder.role != "inbox"));
    folders
}

/// Folder names travel as modified UTF-7 (RFC 3501 5.1.3); decode for display.
pub fn display_name(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start + 1..];
        let Some(end) = rest.find('-') else {
            out.push('&');
            break;
        };
        let encoded = &rest[..end];
        if encoded.is_empty() {
            out.push('&');
        } else {
            let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                .decode(encoded.replace(',', "/"))
                .unwrap_or_default();
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_be_bytes(*pair))
                .collect();
            out.push_str(&String::from_utf16_lossy(&units));
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

async fn list_folders<T: Stream>(session: &mut Session<T>) -> AppResult<Vec<Folder>> {
    let context = "Could not list the folders";
    let names = timed(context, session.list(Some(""), Some("*"))).await?;
    let listed: Vec<Listed> = drain(context, names)
        .await?
        .iter()
        .map(|name| Listed {
            name: name.name().to_string(),
            delimiter: name.delimiter().map(str::to_string),
            attributes: name
                .attributes()
                .iter()
                .map(|a| match a {
                    NameAttribute::NoSelect => NameAttribute::NoSelect,
                    NameAttribute::All => NameAttribute::All,
                    NameAttribute::Archive => NameAttribute::Archive,
                    NameAttribute::Drafts => NameAttribute::Drafts,
                    NameAttribute::Flagged => NameAttribute::Flagged,
                    NameAttribute::Junk => NameAttribute::Junk,
                    NameAttribute::Sent => NameAttribute::Sent,
                    NameAttribute::Trash => NameAttribute::Trash,
                    NameAttribute::Extension(other) => {
                        NameAttribute::Extension(other.to_string().into())
                    }
                    _ => NameAttribute::Unmarked,
                })
                .collect(),
        })
        .collect();
    if listed.is_empty() {
        return Err(AppError::Mail("The server listed no folders.".into()));
    }
    Ok(classify(&listed))
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// Runs a command and returns whether the server accepted it. The library ends
/// fetches, searches and flag changes without an error when the server refuses,
/// which would look like an empty answer or a finished change.
async fn accepted<T: Stream>(
    session: &mut Session<T>,
    context: &str,
    command: String,
    mut each: impl FnMut(&Response<'_>),
) -> AppResult<bool> {
    let id = timed(context, session.run_command(command)).await?;
    loop {
        let response = timed(context, async { Ok(session.read_response().await?) })
            .await?
            .ok_or_else(|| AppError::Mail(format!("{context}: the connection was closed.")))?;
        match response.parsed() {
            Response::Done { tag, status, .. } if *tag == id => {
                return Ok(matches!(status, Status::Ok));
            }
            response => each(response),
        }
    }
}

fn refused(context: &str) -> AppError {
    AppError::Mail(format!("{context}: the server refused. Try again later."))
}

/// Runs a command that lists flags. Messages already marked for deletion have
/// none.
async fn list_flags<T: Stream>(
    session: &mut Session<T>,
    command: String,
) -> AppResult<Vec<(u32, Option<RemoteFlags>)>> {
    let context = "Could not read the folder";
    let mut listed = Vec::new();
    let complete = accepted(session, context, command, |response| {
        let Response::Fetch(_, attributes) = response else {
            return;
        };
        let mut uid = None;
        let mut state = RemoteFlags::default();
        let mut deleted = false;
        for attribute in attributes {
            match attribute {
                AttributeValue::Uid(value) => uid = Some(*value),
                AttributeValue::Flags(flags) => {
                    let has = |name| flags.iter().any(|f| f.eq_ignore_ascii_case(name));
                    state.read = has("\\Seen");
                    state.starred = has("\\Flagged");
                    deleted = has("\\Deleted");
                }
                _ => {}
            }
        }
        if let Some(uid) = uid {
            listed.push((uid, (!deleted).then_some(state)));
        }
    })
    .await?;
    if complete {
        Ok(listed)
    } else {
        Err(refused(context))
    }
}

/// Every message in the selected mailbox with its flags.
async fn all_flags<T: Stream>(session: &mut Session<T>) -> AppResult<HashMap<u32, RemoteFlags>> {
    let listed = list_flags(session, "UID FETCH 1:* (UID FLAGS)".into()).await?;
    Ok(present(listed))
}

/// The flags a regular check needs: the newest messages and everything cached.
/// Listing a whole mailbox every two minutes would add up to gigabytes a day.
async fn recent_flags<T: Stream>(
    session: &mut Session<T>,
    exists: u32,
    known: &HashSet<u32>,
) -> AppResult<HashMap<u32, RemoteFlags>> {
    let page = PER_FOLDER as u32;
    if exists <= page {
        return all_flags(session).await;
    }
    let newest = format!("FETCH {}:* (UID FLAGS)", exists - page + 1);
    let mut listed = list_flags(session, newest).await?;
    let lowest = listed.iter().map(|(uid, _)| *uid).min();
    let kept = listed.iter().filter(|(_, flags)| flags.is_some()).count();
    let Some(lowest) = lowest.filter(|_| kept >= PER_FOLDER) else {
        // Messages marked for deletion took up part of the page.
        return all_flags(session).await;
    };
    if let Some(oldest) = known.iter().min().filter(|uid| **uid < lowest) {
        let cached = format!("UID FETCH {oldest}:{} (UID FLAGS)", lowest - 1);
        listed.extend(list_flags(session, cached).await?);
    }
    Ok(present(listed))
}

fn present(listed: Vec<(u32, Option<RemoteFlags>)>) -> HashMap<u32, RemoteFlags> {
    listed
        .into_iter()
        .filter_map(|(uid, flags)| Some((uid, flags?)))
        .collect()
}

async fn message_ids<T: Stream>(
    session: &mut Session<T>,
    uids: &[u32],
) -> AppResult<HashMap<u32, String>> {
    let context = "Could not read message headers";
    let fetches = timed(
        context,
        session.uid_fetch(uid_set(uids), "(UID BODY.PEEK[HEADER])"),
    )
    .await?;
    let mut ids = HashMap::new();
    for fetch in drain(context, fetches).await? {
        if let (Some(uid), Some(header)) = (fetch.uid, fetch.header()) {
            if let Ok(message) = parse_rfc822(header, uid, true, false) {
                ids.insert(uid, message.message_id);
            }
        }
    }
    Ok(ids)
}

enum Page {
    Recent,
    Older(Option<u32>),
}

fn select_page(
    mut uids: Vec<u32>,
    page: Page,
    skip: impl Fn(u32) -> bool,
) -> (Vec<u32>, Option<u32>) {
    uids.sort_unstable_by(|a, b| b.cmp(a));
    match page {
        Page::Recent => {
            uids.truncate(PER_FOLDER);
            uids.retain(|uid| !skip(*uid));
            (uids, None)
        }
        Page::Older(before) => {
            // Leave recent arrivals to normal sync so they still generate notifications.
            uids.drain(..PER_FOLDER.min(uids.len()));
            uids.retain(|uid| before.is_none_or(|end| *uid < end) && !skip(*uid));
            let more = uids.len() > PER_FOLDER;
            uids.truncate(PER_FOLDER);
            // Advance even past duplicates skipped in Gmail's All Mail.
            let next = if more { uids.last().copied() } else { None };
            (uids, next)
        }
    }
}

pub async fn load_older<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    view: &str,
    before: Option<u32>,
) -> AppResult<Option<u32>> {
    let folders = list_folders(session).await?;
    let folder = folders
        .iter()
        .find(|folder| folder.key() == view)
        .ok_or_else(|| {
            AppError::Validation(
                "This folder is unavailable. Sync your account and try again.".into(),
            )
        })?;
    pull_folder(
        session,
        db,
        account_id,
        folder,
        &mut PullReport::default(),
        Page::Older(before),
    )
    .await
}

async fn pull_folder<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    folder: &Folder,
    report: &mut PullReport,
    page: Page,
) -> AppResult<Option<u32>> {
    let context = format!("Could not open {}", display_name(&folder.name));
    let mailbox = timed(&context, session.select(&folder.name)).await?;
    let seen_before = {
        let previous = lock(db)?.uid_validity(account_id, &folder.name)?;
        previous.is_some() && previous == mailbox.uid_validity
    };
    let known = lock(db)?.enter_folder(account_id, folder, mailbox.uid_validity)?;
    // Old draft copies waiting to be removed must not come back.
    let mut leaving = lock(db)?.removals(account_id)?;
    leaving.retain(|removal| removal.mailbox == folder.name);
    let recent = matches!(page, Page::Recent);
    let server = if mailbox.exists == 0 {
        HashMap::new()
    } else if recent {
        recent_flags(session, mailbox.exists, &known).await?
    } else {
        all_flags(session).await?
    };
    if recent {
        report.changed |= lock(db)?.reconcile(account_id, folder, &server)?;
    }
    let page = if !recent && !seen_before {
        Page::Older(None)
    } else {
        page
    };
    let (wanted, next) = select_page(server.keys().copied().collect(), page, |uid| {
        known.contains(&uid) || leaving.iter().any(|removal| removal.uid == Some(uid))
    });

    for chunk in wanted.chunks(CHUNK) {
        let mut chunk = chunk.to_vec();
        if folder.all_mail {
            let ids = message_ids(session, &chunk).await?;
            let db = lock(db)?;
            chunk.retain(|uid| match ids.get(uid) {
                Some(id) => !db.has_message(account_id, id).unwrap_or(false),
                None => true,
            });
        }
        if chunk.is_empty() {
            continue;
        }
        for batch in download::prepare(session, &chunk).await? {
            let mut messages = download::batch(session, batch, &server).await?;
            messages.retain(|message| {
                !leaving
                    .iter()
                    .any(|removal| removal.message_id == message.message_id)
            });
            for message in &mut messages {
                message.folder = folder.key();
            }
            report.fetched += messages.len();
            let added = lock(db)?.insert_remote(account_id, &folder.name, messages)?;
            report.new_messages += added.len();
            report.changed |= !added.is_empty();
            if recent && folder.role == "inbox" && seen_before {
                report
                    .new_inbox
                    .extend(added.into_iter().filter(|message| message.unread));
            }
        }
    }
    Ok(next)
}

/// Which folders a sync looks at.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Only the Inbox: cheap enough to run every couple of minutes.
    Inbox,
    /// Only Sent, to find the server's copy of a message just sent.
    Sent,
    Everything,
}

/// Bring the folders in scope up to date with the server.
pub async fn pull<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    scope: Scope,
) -> AppResult<PullReport> {
    pull_inbox_first(session, db, account_id, scope, || {}).await
}

/// Like `pull`, and calls `inbox_ready` when the Inbox has something new to show
/// and other folders are still to come. They can take much longer.
pub async fn pull_inbox_first<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    scope: Scope,
    inbox_ready: impl Fn(),
) -> AppResult<PullReport> {
    let mut folders = list_folders(session).await?;
    let changed = lock(db)?.save_folders(account_id, &folders)?;
    match scope {
        Scope::Inbox => folders.retain(|folder| folder.role == "inbox"),
        Scope::Sent => folders.retain(|folder| folder.role == "sent"),
        Scope::Everything => {}
    }
    let mut report = PullReport {
        changed,
        ..Default::default()
    };
    let mut first_error = None;
    for folder in &folders {
        // One folder the server will not open must not stop the others.
        match pull_folder(session, db, account_id, folder, &mut report, Page::Recent).await {
            Ok(_) if folder.role == "inbox" && folders.len() > 1 && report.changed => inbox_ready(),
            Ok(_) => {}
            Err(error) => {
                first_error.get_or_insert(error);
            }
        }
    }
    match first_error {
        Some(error) => Err(error),
        None => Ok(report),
    }
}

async fn find_uid<T: Stream>(session: &mut Session<T>, message_id: &str) -> AppResult<Option<u32>> {
    // A made-up id (the message had none) cannot be searched for.
    if message_id.is_empty()
        || message_id.starts_with("synth:")
        || message_id.contains(['"', '\\', '\r', '\n'])
    {
        return Ok(None);
    }
    let context = "Could not find the message";
    let command = format!("UID SEARCH HEADER Message-ID \"{message_id}\"");
    let mut found = None;
    let complete = accepted(session, context, command, |response| {
        if let Response::MailboxData(MailboxDatum::Search(uids)) = response {
            found = found.max(uids.iter().copied().max());
        }
    })
    .await?;
    if complete {
        Ok(found)
    } else {
        Err(refused(context))
    }
}

/// Changes the flags of messages. Returns whether the server accepted it.
async fn try_store<T: Stream>(
    session: &mut Session<T>,
    uids: &[u32],
    change: &str,
) -> AppResult<bool> {
    let command = format!("UID STORE {} {change}", uid_set(uids));
    accepted(session, "Could not update the message", command, |_| {}).await
}

async fn store<T: Stream>(session: &mut Session<T>, uid: u32, change: &str) -> AppResult<()> {
    if try_store(session, &[uid], change).await? {
        Ok(())
    } else {
        Err(refused("Could not update the message"))
    }
}

/// The server folder for a local destination, created if the server has none.
async fn target_folder<T: Stream>(
    session: &mut Session<T>,
    folders: &mut Vec<Folder>,
    key: &str,
) -> AppResult<String> {
    if let Some(folder) = folders.iter().find(|folder| folder.key() == key) {
        return Ok(folder.name.clone());
    }
    let (role, name) = match key {
        "archive" => ("archive", "Archive"),
        "trash" => ("trash", "Trash"),
        "junk" => ("junk", "Junk"),
        "sent" => ("sent", "Sent"),
        "drafts" => ("drafts", "Drafts"),
        _ => {
            return Err(AppError::Mail(
                "The destination folder is no longer available. Choose another folder.".into(),
            ))
        }
    };
    timed("Could not create the folder", session.create(name)).await?;
    folders.push(Folder {
        name: name.to_string(),
        role,
        all_mail: false,
    });
    Ok(name.to_string())
}

#[derive(Clone, Copy)]
struct Server {
    has_move: bool,
    has_uidplus: bool,
    is_gmail: bool,
}

async fn move_message<T: Stream>(
    session: &mut Session<T>,
    server: Server,
    uid: u32,
    target: &str,
) -> AppResult<()> {
    let context = "Could not move the message";
    if server.has_move {
        return timed(context, session.uid_mv(uid.to_string(), target)).await;
    }
    timed(context, session.uid_copy(uid.to_string(), target)).await?;
    // The copy is there. Failing now would add another one at every retry, so a
    // refusal leaves the message in both folders.
    if !try_store(session, &[uid], "+FLAGS.SILENT (\\Deleted)").await? {
        return Ok(());
    }
    // A plain EXPUNGE would also destroy other messages marked for deletion,
    // so without UIDPLUS the original is left marked (and hidden by Windhover).
    if server.has_uidplus {
        let responses = timed(context, session.uid_expunge(uid.to_string())).await?;
        drain(context, responses).await?;
    }
    Ok(())
}

/// Sends the read and star changes of messages in the open folder. Messages that
/// need the same change share a command, because one each is a round trip each when
/// a whole folder is marked as read. Returns the messages that failed.
async fn push_flags<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    changes: &[(u32, &Pending)],
    first_error: &mut Option<AppError>,
) -> AppResult<HashSet<String>> {
    let mut failed = HashSet::new();
    for (flag, on) in [
        (Flag::Read, true),
        (Flag::Read, false),
        (Flag::Starred, true),
        (Flag::Starred, false),
    ] {
        let sign = if on { '+' } else { '-' };
        let command = match flag {
            Flag::Read => format!("{sign}FLAGS.SILENT (\\Seen)"),
            Flag::Starred => format!("{sign}FLAGS.SILENT (\\Flagged)"),
        };
        let due: Vec<(u32, &str)> = changes
            .iter()
            .filter(|(_, change)| {
                let (local, server) = match flag {
                    Flag::Read => (change.read, change.server_read),
                    Flag::Starred => (change.starred, change.server_starred),
                };
                local == on && server != on
            })
            .map(|(uid, change)| (*uid, change.id.as_str()))
            .collect();
        for group in due.chunks(FLAG_CHUNK) {
            let uids: Vec<u32> = group.iter().map(|(uid, _)| *uid).collect();
            let ids: Vec<&str> = group.iter().map(|(_, id)| *id).collect();
            match try_store(session, &uids, &command).await {
                Ok(true) => lock(db)?.pushed_flag(&ids, flag, on)?,
                // One message the server will not change must not hold up the rest.
                Ok(false) if group.len() > 1 => {
                    for (uid, id) in group {
                        match store(session, *uid, &command).await {
                            Ok(()) => lock(db)?.pushed_flag(&[id], flag, on)?,
                            Err(error) => {
                                first_error.get_or_insert(error);
                                failed.insert(id.to_string());
                            }
                        }
                    }
                }
                result => {
                    let error = result
                        .err()
                        .unwrap_or_else(|| refused("Could not update the message"));
                    first_error.get_or_insert(error);
                    failed.extend(ids.iter().map(|id| id.to_string()));
                }
            }
        }
    }
    Ok(failed)
}

async fn push_move<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    server: Server,
    folders: &mut Vec<Folder>,
    uid: u32,
    change: &Pending,
) -> AppResult<()> {
    let target = target_folder(session, folders, &change.folder).await?;
    move_message(session, server, uid, &target).await?;
    lock(db)?.pushed_move(&change.id, &target, &change.folder)
}

/// Store the latest version of a draft in the server's Drafts folder. The copy
/// it replaces is only queued for removal once this one is safely there.
async fn push_draft<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    folders: &mut Vec<Folder>,
    draft: &DraftUpload,
) -> AppResult<()> {
    let account = lock(db)?.get_account(account_id)?;
    let domain = account.email.rsplit('@').next().unwrap_or("localhost");
    let message_id = format!("<{}@{domain}>", uuid::Uuid::new_v4().simple());
    let raw = build_draft(&account, &draft.message, &message_id, draft.thread.as_ref())?;
    let mailbox = target_folder(session, folders, "drafts").await?;

    let context = "Could not save the draft on the server";
    let append = session.append(&mailbox, Some("(\\Seen \\Draft)"), None, raw);
    tokio::time::timeout(TRANSFER_TIMEOUT, append)
        .await
        .map_err(|_| AppError::Mail(format!("{context}: the server did not answer in time.")))?
        .map_err(|e| imap_error(context, e))?;
    lock(db)?.draft_uploaded(account_id, &draft.id, draft.revision, &mailbox, &message_id)?;

    locate(session, db, &draft.id, &mailbox, &message_id).await
}

/// Note the number of a message that was just added to a folder. Without it the
/// next sync links the message by its Message-ID, so a refusal is not an error.
async fn locate<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    id: &str,
    mailbox: &str,
    message_id: &str,
) -> AppResult<()> {
    let opened = timed("Could not open a folder", session.select(mailbox)).await?;
    if let Ok(Some(uid)) = find_uid(session, message_id).await {
        lock(db)?.locate(id, uid, opened.uid_validity)?;
    }
    Ok(())
}

/// Take one superseded, sent or discarded draft off the server.
async fn remove_old_draft<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    server: Server,
    folders: &mut Vec<Folder>,
    removal: &Removal,
) -> AppResult<()> {
    if !folders.iter().any(|folder| folder.name == removal.mailbox) {
        return lock(db)?.removed(removal.id);
    }
    let opened = timed("Could not open a folder", session.select(&removal.mailbox)).await?;
    let uid = match removal.uid {
        Some(uid) if removal.uid_validity == opened.uid_validity => Some(uid),
        // The number is unknown or means something else by now.
        _ => find_uid(session, &removal.message_id).await?,
    };
    if let Some(uid) = uid {
        if server.is_gmail {
            // Gmail may only archive what is expunged; the bin deletes it.
            let bin = target_folder(session, folders, "trash").await?;
            move_message(session, server, uid, &bin).await?;
        } else {
            store(session, uid, "+FLAGS.SILENT (\\Deleted)").await?;
            if server.has_uidplus {
                let context = "Could not remove the old draft";
                let responses = timed(context, session.uid_expunge(uid.to_string())).await?;
                drain(context, responses).await?;
            }
        }
    }
    lock(db)?.removed(removal.id)
}

/// Take superseded, sent and discarded drafts off the server. One that fails
/// is tried again next time and does not hold up the others.
async fn remove_old_drafts<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
    server: Server,
    folders: &mut Vec<Folder>,
) -> AppResult<()> {
    let removals = lock(db)?.removals(account_id)?;
    let mut result = Ok(());
    for removal in &removals {
        let removed = remove_old_draft(session, db, server, folders, removal).await;
        result = result.and(removed);
    }
    result
}

mod attachments;
mod download;
mod images;
pub use attachments::{fetch_attachment, AttachmentDownload};
pub use images::fetch_inline_images;

async fn message_uid<T: Stream>(session: &mut Session<T>, location: &Location) -> AppResult<u32> {
    let opened = timed(
        "Could not open the folder",
        session.examine(&location.mailbox),
    )
    .await?;
    let numbered = location
        .uid
        .filter(|_| location.uid_validity == opened.uid_validity);
    let uid = match numbered {
        Some(uid) => Some(uid),
        None => find_uid(session, &location.message_id).await?,
    };
    uid.ok_or_else(missing_message)
}

fn missing_message() -> AppError {
    AppError::Mail(
        "This message is no longer in that folder on the server. Sync, then try again.".into(),
    )
}

async fn fetch_parts<T: Stream>(
    session: &mut Session<T>,
    uid: u32,
    query: &str,
) -> AppResult<Vec<async_imap::types::Fetch>> {
    let context = "The download was interrupted";
    tokio::time::timeout(TRANSFER_TIMEOUT, async {
        let fetches = session
            .uid_fetch(uid.to_string(), query)
            .await
            .map_err(|e| imap_error(context, e))?;
        let mut replies = drain(context, fetches).await?;
        replies.retain(|fetch| fetch.uid == Some(uid));
        Ok(replies)
    })
    .await
    .map_err(|_| AppError::Mail(format!("{context}: it took too long.")))?
}

fn verify_message(location: &Location, header: &[u8]) -> AppResult<()> {
    // Never hand over the files of some other message.
    // Check the header without decoding all attachments before the caller needs them.
    use mailparse::MailHeaderMap;
    if location.message_id.starts_with('<')
        && mailparse::parse_headers(header)
            .ok()
            .and_then(|(headers, _)| headers.get_first_value("Message-ID"))
            .unwrap_or_default()
            .trim()
            != location.message_id
    {
        return Err(AppError::Mail(
            "The server returned a different message. Sync, then try again.".into(),
        ));
    }
    Ok(())
}

async fn whole_message<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
    uid: u32,
) -> AppResult<Vec<u8>> {
    let replies = fetch_parts(session, uid, "(UID BODY.PEEK[])").await?;
    let raw = replies
        .iter()
        .find_map(|fetch| fetch.body())
        .ok_or_else(missing_message)?;
    verify_message(location, raw)?;
    Ok(raw.to_vec())
}

/// Download one whole message without marking it read.
pub async fn fetch_message<T: Stream>(
    session: &mut Session<T>,
    location: &Location,
) -> AppResult<Vec<u8>> {
    let uid = message_uid(session, location).await?;
    whole_message(session, location, uid).await
}

/// Send local read, star and folder changes and drafts to the server. A change
/// that fails stays pending and is tried again next time.
pub async fn push<T: Stream>(
    session: &mut Session<T>,
    db: &Mutex<Database>,
    account_id: &str,
) -> AppResult<()> {
    if !lock(db)?.has_changes(account_id)? {
        return Ok(());
    }
    let changes = lock(db)?.pending(account_id)?;
    let drafts = lock(db)?.draft_uploads(account_id)?;
    let capabilities = timed(
        "Could not ask what the server supports",
        session.capabilities(),
    )
    .await?;
    let server = Server {
        has_move: capabilities.has_str("MOVE"),
        has_uidplus: capabilities.has_str("UIDPLUS"),
        is_gmail: capabilities.has_str("X-GM-EXT-1"),
    };
    let mut folders = list_folders(session).await?;

    let mut moved = Vec::new();
    let mut first_error = None;
    for changes in changes.chunk_by(|a, b| a.mailbox == b.mailbox) {
        let mailbox = &changes[0].mailbox;
        let opened = match timed("Could not open a folder", session.select(mailbox)).await {
            Ok(opened) => opened,
            Err(error) => {
                first_error.get_or_insert(error);
                continue;
            }
        };
        let mut numbered = Vec::new();
        for change in changes {
            // After a UIDVALIDITY change the stored number means a different message.
            let current =
                change.uid_validity.is_none() || change.uid_validity == opened.uid_validity;
            match change.uid {
                Some(uid) if current => numbered.push((uid, change)),
                Some(_) => {}
                None => match find_uid(session, &change.message_id).await {
                    Ok(uid) => numbered.extend(uid.map(|uid| (uid, change))),
                    Err(error) => {
                        first_error.get_or_insert(error);
                    }
                },
            }
        }
        let failed = push_flags(session, db, &numbered, &mut first_error).await?;
        for (uid, change) in numbered {
            // Moving first would lose the number that the flags still need.
            if change.folder == change.server_folder || failed.contains(&change.id) {
                continue;
            }
            match push_move(session, db, server, &mut folders, uid, change).await {
                Ok(()) => moved.push(change.id.clone()),
                Err(error) => {
                    first_error.get_or_insert(error);
                }
            }
        }
    }

    // Moving gives a message a new number; look it up in its new folder.
    for id in moved {
        let Some((mailbox, message_id)) = lock(db)?.unlocated(&id)? else {
            continue;
        };
        locate(session, db, &id, &mailbox, &message_id).await?;
    }

    for draft in &drafts {
        if let Err(error) = push_draft(session, db, account_id, &mut folders, draft).await {
            first_error.get_or_insert(error);
        }
    }
    if let Err(error) = remove_old_drafts(session, db, account_id, server, &mut folders).await {
        first_error.get_or_insert(error);
    }

    match first_error {
        Some(error) => Err(error),
        None => Ok(()),
    }
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;

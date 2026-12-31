use super::*;

#[path = "sync/attachment_tests.rs"]
mod attachment_tests;
#[path = "sync/download_tests.rs"]
mod download_tests;
use crate::mail::extract_files;
use crate::models::{
    AddAccountInput, DraftContent, ListRequest, MessageSummary, OutgoingAttachment,
    SaveDraftRequest, SetStateRequest,
};
use async_imap::types::Flag;
use tokio::net::TcpStream;

#[test]
fn history_skips_cached_mail_and_advances_across_gaps() {
    let mut uids: Vec<u32> = (1..=PER_FOLDER as u32 * 3).map(|n| n * 2).collect();
    let cached = |uid| uid > PER_FOLDER as u32 * 4;
    let (recent, _) = select_page(uids.clone(), Page::Recent, cached);
    assert!(recent.is_empty());
    let (history, _) = select_page(uids.clone(), Page::Older(None), |_| false);
    assert!(history.iter().all(|uid| !cached(*uid)));
    let (first, next) = select_page(uids.clone(), Page::Older(None), cached);
    assert_eq!(first.len(), PER_FOLDER);
    assert_eq!(next, first.last().copied());
    uids.push(99999);
    let (second, end) = select_page(uids, Page::Older(next), |uid| uid == 4);
    assert_eq!(second.len(), PER_FOLDER - 1);
    assert_eq!(second.last(), Some(&2));
    assert!(!second.contains(&4));
    assert!(second.iter().all(|uid| *uid < next.unwrap()));
    assert_eq!(end, None);
}

pub(super) async fn scripted_session(
    script: Vec<(&'static str, String)>,
) -> (
    Session<tokio::io::DuplexStream>,
    Location,
    tokio::task::JoinHandle<usize>,
) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(64 * 1024);
    let peer = tokio::spawn(async move {
        let mut server = BufReader::new(server);
        let mut transferred = 0;
        let setup = [
            ("LOGIN", String::new()),
            (
                "EXAMINE",
                "* 1 EXISTS\r\n* OK [UIDVALIDITY 9] valid\r\n".into(),
            ),
        ];
        for (expected, reply) in setup.into_iter().chain(script) {
            let mut line = String::new();
            server.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            if expected.starts_with("UID") {
                assert_eq!(command, expected);
            } else {
                assert!(command.starts_with(expected));
            }
            let end = format!("{tag} OK done\r\n");
            if expected.starts_with("UID") {
                transferred += reply.len() + end.len();
            }
            server.write_all(reply.as_bytes()).await.unwrap();
            server.write_all(end.as_bytes()).await.unwrap();
        }
        transferred
    });
    let session = async_imap::Client::new(client)
        .login("reader", "fixture")
        .await
        .unwrap();
    let location = Location {
        account_id: "demo".into(),
        mailbox: "INBOX".into(),
        uid: Some(7),
        uid_validity: Some(9),
        message_id: "<note@demo.test>".into(),
    };
    (session, location, peer)
}

fn listed(name: &str, attributes: Vec<NameAttribute<'static>>) -> Listed {
    Listed {
        name: name.into(),
        delimiter: Some("/".into()),
        attributes,
    }
}

fn roles(folders: &[Folder]) -> Vec<(&str, &str)> {
    folders
        .iter()
        .map(|folder| (folder.name.as_str(), folder.role))
        .collect()
}

#[test]
fn gmail_folders_are_mapped_by_attribute_and_virtual_ones_skipped() {
    let folders = classify(&[
        listed("[Gmail]", vec![NameAttribute::NoSelect]),
        listed("[Gmail]/All Mail", vec![NameAttribute::All]),
        listed("[Gmail]/Starred", vec![NameAttribute::Flagged]),
        listed(
            "[Gmail]/Important",
            vec![NameAttribute::Extension("\\Important".into())],
        ),
        listed("[Gmail]/Bin", vec![NameAttribute::Trash]),
        listed("[Gmail]/Sent Mail", vec![NameAttribute::Sent]),
        listed("INBOX", vec![]),
        listed("Receipts", vec![]),
    ]);
    assert_eq!(
        roles(&folders),
        [
            ("INBOX", "inbox"),
            ("[Gmail]/Bin", "trash"),
            ("[Gmail]/Sent Mail", "sent"),
            ("Receipts", "custom"),
            ("[Gmail]/All Mail", "archive"),
        ]
    );
    assert!(folders.last().unwrap().all_mail);
}

#[test]
fn folders_without_attributes_are_recognised_by_name() {
    let folders = classify(&[
        listed("INBOX", vec![]),
        listed("Sent Items", vec![]),
        listed("Deleted Items", vec![]),
        listed("Junk Email", vec![]),
        listed("INBOX/Drafts", vec![]),
        listed("Clients/Sent", vec![]),
    ]);
    let found: HashMap<&str, &str> = roles(&folders).into_iter().collect();
    assert_eq!(found["Sent Items"], "sent");
    assert_eq!(found["Deleted Items"], "trash");
    assert_eq!(found["Junk Email"], "junk");
    assert_eq!(found["INBOX/Drafts"], "drafts");
    assert_eq!(found["Clients/Sent"], "custom");
}

#[test]
fn folder_names_are_decoded_for_display_only() {
    assert_eq!(display_name("Entw&APw-rfe"), "Entwürfe");
    assert_eq!(display_name("R&-D"), "R&D");
    assert_eq!(display_name("Plain"), "Plain");
}

type Imap = Session<TcpStream>;

async fn sign_in(address: &str, user: &str) -> Imap {
    let stream = TcpStream::connect(address).await.expect("test server");
    async_imap::Client::new(stream)
        .login(user, "pass")
        .await
        .map_err(|(error, _)| error)
        .expect("test sign-in")
}

async fn deliver(client: &mut Imap, folder: &str, subject: &str) {
    let raw = format!(
        "From: Mira <mira@example.test>\r\nTo: me@example.test\r\nSubject: {subject}\r\n\
         Message-ID: <{subject}@example.test>\r\nDate: Tue, 17 Mar 2026 10:30:00 +0000\r\n\
         \r\nBody of {subject}.\r\n"
    );
    client
        .append(folder, None, None, raw)
        .await
        .expect("append");
}

/// Subject and flags of everything in a folder, as another mail app sees it.
async fn look(client: &mut Imap, folder: &str) -> Vec<(String, bool, bool)> {
    let mailbox = client.select(folder).await.expect("select");
    if mailbox.exists == 0 {
        return Vec::new();
    }
    let fetches = client
        .uid_fetch("1:*", "(UID FLAGS BODY.PEEK[HEADER])")
        .await
        .unwrap();
    let mut seen: Vec<_> = drain("look", fetches)
        .await
        .unwrap()
        .iter()
        .map(|fetch| {
            let subject = parse_rfc822(fetch.header().unwrap(), 1, true, false)
                .unwrap()
                .subject;
            (
                subject,
                fetch.flags().any(|flag| flag == Flag::Seen),
                fetch.flags().any(|flag| flag == Flag::Flagged),
            )
        })
        .collect();
    seen.sort();
    seen
}

async fn uid_of(client: &mut Imap, folder: &str, subject: &str) -> String {
    client.select(folder).await.unwrap();
    find_uid(client, &format!("<{subject}@example.test>"))
        .await
        .unwrap()
        .expect("message on server")
        .to_string()
}

fn view(db: &Mutex<Database>, account: &str, view: &str) -> Vec<MessageSummary> {
    let mut messages = db
        .lock()
        .unwrap()
        .list_messages(&ListRequest {
            account_id: account.into(),
            view: view.into(),
            filter: None,
            limit: Some(100),
            offset: None,
        })
        .unwrap();
    messages.sort_by(|a, b| a.subject.cmp(&b.subject));
    messages
}

fn subjects(db: &Mutex<Database>, account: &str, folder: &str) -> Vec<String> {
    view(db, account, folder)
        .into_iter()
        .map(|message| message.subject)
        .collect()
}

/// Only the oldest body (UID 5) should be requested, and only once.
async fn serve_copy(stream: tokio::io::DuplexStream, raw: String, newer: usize) -> Vec<String> {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let mut stream = BufReader::new(stream);
    let mut opened = Vec::new();
    let mut fetched = false;
    let mut line = String::new();
    while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
        let (tag, command) = line.trim_end().split_once(' ').unwrap();
        let reply = if command.starts_with("LIST") {
            "* LIST () \"/\" \"INBOX\"\r\n* LIST (\\Sent) \"/\" \"Sent\"\r\n".to_string()
        } else if let Some(name) = command.strip_prefix("SELECT ") {
            opened.push(name.trim_matches('"').to_string());
            format!("* {} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n", newer + 1)
        } else if command.starts_with("UID FETCH 1:*") {
            (1..=newer + 1)
                .map(|i| format!("* {i} FETCH (UID {} FLAGS (\\Seen))\r\n", i + 4))
                .collect()
        } else if command == "UID FETCH 5 (UID BODYSTRUCTURE)" {
            // A server omitting BODYSTRUCTURE must still sync through the old path.
            String::new()
        } else if command.starts_with("UID FETCH") {
            assert_eq!(command, "UID FETCH 5 (UID FLAGS BODY.PEEK[])");
            assert!(!fetched);
            fetched = true;
            let size = raw.len();
            format!("* 1 FETCH (UID 5 FLAGS (\\Seen) BODY[] {{{size}}}\r\n{raw})\r\n")
        } else {
            String::new()
        };
        let reply = format!("{reply}{tag} OK done\r\n");
        stream.write_all(reply.as_bytes()).await.unwrap();
        line.clear();
    }
    assert!(fetched);
    opened
}

fn test_account() -> (Database, crate::models::Account) {
    let db = Database::open_in_memory().unwrap();
    let account = db
        .add_account(&AddAccountInput {
            label: "Test".into(),
            owner_name: "Me".into(),
            email: "me@example.test".into(),
            username: "me".into(),
            password: String::new(),
            imap_host: "localhost".into(),
            imap_port: 143,
            smtp_host: "localhost".into(),
            smtp_port: 587,
        })
        .unwrap();
    (db, account)
}

#[tokio::test]
async fn offline_move_uses_the_server_name_and_links_the_new_uid() {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (mut db, account) = test_account();
    let folders = classify(&[listed("INBOX", vec![]), listed("Work/Team A", vec![])]);
    db.save_folders(&account.id, &folders).unwrap();
    let raw = b"From: a@sender.test\r\nSubject: Agenda\r\nMessage-ID: <plan@sender.test>\r\n\r\nHi";
    let message = parse_rfc822(raw, 42, false, true).unwrap();
    let added = db
        .insert_remote(&account.id, "INBOX", vec![message])
        .unwrap();
    let id = added[0].id.clone();
    db.set_message_state(&SetStateRequest {
        id: id.clone(),
        folder: Some("folder:Work/Team A".into()),
        read: None,
        starred: None,
    })
    .unwrap();
    let db = Mutex::new(db);
    let (client, server) = tokio::io::duplex(8192);
    let task = tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut line = String::new();
        let mut moves = Vec::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let data = if command.starts_with("CAPABILITY") {
                "* CAPABILITY IMAP4rev1 MOVE\r\n"
            } else if command.starts_with("LIST") {
                "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"Work/Team A\"\r\n"
            } else if command.starts_with("SELECT") {
                "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n"
            } else if command.starts_with("UID MOVE") {
                moves.push(command.to_string());
                ""
            } else if command.starts_with("UID SEARCH") {
                "* SEARCH 88\r\n"
            } else {
                ""
            };
            stream
                .write_all(format!("{data}{tag} OK done\r\n").as_bytes())
                .await
                .unwrap();
            line.clear();
        }
        moves
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    push(&mut session, &db, &account.id).await.unwrap();
    push(&mut session, &db, &account.id).await.unwrap();
    drop(session);
    assert_eq!(task.await.unwrap(), ["UID MOVE 42 \"Work/Team A\""]);
    let db = db.lock().unwrap();
    let location = db.location(&id).unwrap().unwrap();
    assert_eq!(location.mailbox, "Work/Team A");
    assert_eq!(location.uid, Some(88));
    assert!(db.pending(&account.id).unwrap().is_empty());
}

/// Pushes twice to a server that refuses commands containing `refuse`.
/// Returns whether each push worked and the commands that change or find mail.
async fn push_twice(
    db: &Mutex<Database>,
    account_id: &str,
    refuse: &'static str,
) -> ([bool; 2], Vec<String>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (client, server) = tokio::io::duplex(8192);
    let task = tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut line = String::new();
        let mut commands = Vec::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let refused = !refuse.is_empty() && command.contains(refuse);
            let data = if command.starts_with("CAPABILITY") {
                "* CAPABILITY IMAP4rev1 UIDPLUS\r\n"
            } else if command.starts_with("LIST") {
                "* LIST () \"/\" \"INBOX\"\r\n* LIST () \"/\" \"Archive\"\r\n\
                 * LIST () \"/\" \"Drafts\"\r\n"
            } else if command.starts_with("SELECT") {
                "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n"
            } else if command.starts_with("UID SEARCH") && !refused {
                "* SEARCH 88\r\n"
            } else {
                ""
            };
            if command.starts_with("UID") {
                commands.push(command.to_string());
            }
            let status = if refused { "NO not now" } else { "OK done" };
            let reply = format!("{data}{tag} {status}\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
            line.clear();
        }
        commands
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    let first = push(&mut session, db, account_id).await.is_ok();
    let second = push(&mut session, db, account_id).await.is_ok();
    drop(session);
    ([first, second], task.await.unwrap())
}

/// One unread message in the Inbox, changed in the given way but not yet sent.
fn changed_message(
    read: Option<bool>,
    starred: Option<bool>,
    folder: Option<&str>,
) -> (Mutex<Database>, String) {
    changed_messages(42..=42, |_| (read, starred, folder))
}

type Change<'a> = (Option<bool>, Option<bool>, Option<&'a str>);

fn changed_messages<'a>(
    uids: std::ops::RangeInclusive<u32>,
    change: impl Fn(u32) -> Change<'a>,
) -> (Mutex<Database>, String) {
    let (mut db, account) = test_account();
    let folders = classify(&[listed("INBOX", vec![]), listed("Archive", vec![])]);
    db.save_folders(&account.id, &folders).unwrap();
    for uid in uids {
        let raw = format!("Subject: Plan\r\nMessage-ID: <plan{uid}@sender.test>\r\n\r\nHi");
        let mut message = parse_rfc822(raw.as_bytes(), uid, false, false).unwrap();
        message.folder = "inbox".into();
        let added = db
            .insert_remote(&account.id, "INBOX", vec![message])
            .unwrap();
        let (read, starred, folder) = change(uid);
        db.set_message_state(&SetStateRequest {
            id: added[0].id.clone(),
            folder: folder.map(str::to_string),
            read,
            starred,
        })
        .unwrap();
    }
    (Mutex::new(db), account.id)
}

#[tokio::test]
async fn a_refused_read_or_star_change_stays_pending() {
    for (read, starred) in [(Some(true), None), (None, Some(true))] {
        let (db, account) = changed_message(read, starred, None);
        let (worked, commands) = push_twice(&db, &account, "UID STORE").await;
        assert_eq!(worked, [false, false]);
        assert_eq!(commands.len(), 2, "it is tried again");
        assert_eq!(db.lock().unwrap().pending(&account).unwrap().len(), 1);

        let (worked, commands) = push_twice(&db, &account, "").await;
        assert_eq!(worked, [true, true]);
        assert_eq!(commands.len(), 1, "it is sent once");
        assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
    }
}

#[tokio::test]
async fn messages_with_the_same_change_are_sent_together() {
    let (db, account) = changed_messages(1..=250, |uid| {
        (Some(true), (uid <= 2).then_some(true), None)
    });
    let (worked, commands) = push_twice(&db, &account, "").await;
    assert_eq!(worked, [true, true]);
    let changes: Vec<_> = commands
        .iter()
        .map(|command| {
            let mut words = command.splitn(4, ' ').skip(2);
            let count = words.next().unwrap().split(',').count();
            (count, words.next().unwrap())
        })
        .collect();
    let (read, star) = ("+FLAGS.SILENT (\\Seen)", "+FLAGS.SILENT (\\Flagged)");
    assert_eq!(changes, [(100, read), (100, read), (50, read), (2, star)]);
    assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
}

#[tokio::test]
async fn one_refused_message_does_not_hold_up_the_group() {
    let (db, account) = changed_messages(42..=44, |uid| {
        (Some(true), None, (uid != 42).then_some("archive"))
    });
    let (worked, commands) = push_twice(&db, &account, "43").await;
    assert_eq!(worked, [false, false]);
    let sent = |uids: &str| commands.iter().any(|c| c.starts_with(uids));
    assert!(sent("UID STORE 42,43,44 ") && sent("UID STORE 42 ") && sent("UID COPY 44 "));
    assert!(!sent("UID COPY 43 "), "the flags still need its number");
    let pending = db.lock().unwrap().pending(&account).unwrap();
    let left: Vec<_> = pending.iter().map(|change| change.uid).collect();
    assert_eq!(left, [Some(43)]);

    let (worked, _) = push_twice(&db, &account, "").await;
    assert_eq!(worked, [true, true]);
    assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
}

#[tokio::test]
async fn a_move_is_copied_once_if_the_original_cannot_be_removed() {
    for refuse in ["UID STORE", "UID EXPUNGE"] {
        let (db, account) = changed_message(None, None, Some("archive"));
        let (worked, commands) = push_twice(&db, &account, refuse).await;
        assert_eq!(worked, [true, true], "{refuse}");
        let count = |name| commands.iter().filter(|c| c.starts_with(name)).count();
        assert_eq!(count("UID COPY"), 1, "{refuse}");
        assert_eq!(count("UID EXPUNGE"), usize::from(refuse == "UID EXPUNGE"));
        assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
    }
}

#[tokio::test]
async fn a_move_is_done_even_if_its_new_number_cannot_be_looked_up() {
    let (db, account) = changed_message(None, None, Some("archive"));
    let (worked, _) = push_twice(&db, &account, "UID SEARCH").await;
    assert_eq!(worked, [true, true]);
    assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
}

#[tokio::test]
async fn an_old_draft_the_server_keeps_is_removed_later() {
    for refuse in ["UID STORE", "UID SEARCH"] {
        let (mut db, account) = test_account();
        for old in ["<first@example.test>", "<second@example.test>"] {
            db.draft_uploaded(&account.id, "discarded", 1, "Drafts", old)
                .unwrap();
        }
        let db = Mutex::new(db);
        let (worked, commands) = push_twice(&db, &account.id, refuse).await;
        assert_eq!(worked, [false, false], "{refuse}");
        let tried = commands.iter().filter(|c| c.starts_with(refuse)).count();
        assert_eq!(tried, 4, "one refusal does not hold up the other draft");
        assert_eq!(db.lock().unwrap().removals(&account.id).unwrap().len(), 2);

        let (worked, _) = push_twice(&db, &account.id, "").await;
        assert_eq!(worked, [true, true]);
        assert!(db.lock().unwrap().removals(&account.id).unwrap().is_empty());
    }
}

#[tokio::test]
async fn older_mail_only_downloads_missing_history_in_the_requested_folder() {
    let (mut db, account) = test_account();
    db.save_folders(&account.id, &classify(&[listed("INBOX", vec![])]))
        .unwrap();
    let db = Mutex::new(db);
    let raw = "From: mira@example.test\r\nTo: me@example.test\r\nSubject: Old postcard\r\n\
               Message-ID: <postcard@server.test>\r\n\r\nHello.\r\n";
    let (ours, theirs) = tokio::io::duplex(8192);
    let server = tokio::spawn(serve_copy(theirs, raw.into(), PER_FOLDER));
    let mut session = async_imap::Client::new(ours)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    for _ in 0..2 {
        let next = load_older(&mut session, &db, &account.id, "inbox", None)
            .await
            .unwrap();
        assert_eq!(next, None);
        assert_eq!(subjects(&db, &account.id, "inbox"), ["Old postcard"]);
    }
    drop(session);
    assert_eq!(server.await.unwrap(), ["INBOX", "INBOX"]);
}

/// Checks an Inbox whose cache holds `cached`, on a server that has `mail` and
/// refuses commands starting with `refuse`. Returns the result, the fetches the
/// server saw, and the UIDs and starred subjects still cached.
async fn check_inbox(
    mail: Vec<(u32, &'static str)>,
    cached: std::ops::RangeInclusive<u32>,
    refuse: &'static str,
) -> (
    AppResult<PullReport>,
    Vec<String>,
    HashSet<u32>,
    Vec<String>,
) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (mut db, account) = test_account();
    let folders = classify(&[listed("INBOX", vec![])]);
    db.save_folders(&account.id, &folders).unwrap();
    db.enter_folder(&account.id, &folders[0], Some(7)).unwrap();
    let messages = cached
        .map(|uid| {
            let raw = format!("Subject: s{uid}\r\nMessage-ID: <{uid}@sender.test>\r\n\r\nHi");
            let mut message = parse_rfc822(raw.as_bytes(), uid, false, false).unwrap();
            message.folder = "inbox".into();
            message
        })
        .collect();
    db.insert_remote(&account.id, "INBOX", messages).unwrap();
    let db = Mutex::new(db);
    let (client, server) = tokio::io::duplex(8192);
    let task = tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut line = String::new();
        let mut fetches = Vec::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let mut status = "OK done";
            let mut reply = String::new();
            if command.starts_with("LIST") {
                reply = "* LIST () \"/\" \"INBOX\"\r\n".into();
            } else if command.starts_with("SELECT") {
                reply = format!("* {} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n", mail.len());
            } else if command.contains("FETCH") {
                fetches.push(command.to_string());
                let set = command
                    .trim_start_matches("UID ")
                    .split(' ')
                    .nth(1)
                    .unwrap();
                let (from, to) = set.split_once(':').unwrap();
                let from: u32 = from.parse().unwrap();
                let to: u32 = to.parse().unwrap_or(u32::MAX);
                for (index, (uid, flags)) in mail.iter().enumerate() {
                    let number = index as u32 + 1;
                    let place = if command.starts_with("UID") {
                        *uid
                    } else {
                        number
                    };
                    if (from..=to).contains(&place) {
                        reply += &format!("* {number} FETCH (UID {uid} FLAGS ({flags}))\r\n");
                    }
                }
                if !refuse.is_empty() && command.starts_with(refuse) {
                    status = "NO try later";
                    reply.clear();
                }
            }
            let reply = format!("{reply}{tag} {status}\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
            line.clear();
        }
        fetches
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    let result = pull(&mut session, &db, &account.id, Scope::Inbox).await;
    drop(session);
    let starred = subjects(&db, &account.id, "starred");
    let left = db
        .lock()
        .unwrap()
        .enter_folder(&account.id, &folders[0], Some(7))
        .unwrap();
    (result, task.await.unwrap(), left, starred)
}

fn inbox(count: u32) -> Vec<(u32, &'static str)> {
    (1..=count).map(|uid| (uid, "")).collect()
}

#[tokio::test]
async fn a_check_of_a_large_folder_lists_only_new_and_cached_mail() {
    let (result, fetches, left, _) = check_inbox(inbox(1000), 801..=1000, "").await;
    assert!(!result.unwrap().changed);
    assert_eq!(fetches, ["FETCH 801:* (UID FLAGS)"]);
    assert_eq!(left.len(), 200);

    // Older cached mail still follows the server.
    let mut mail = inbox(1000);
    mail[699].1 = "\\Flagged";
    mail.remove(749);
    let (result, fetches, left, starred) = check_inbox(mail, 700..=1000, "").await;
    assert!(result.unwrap().changed);
    assert_eq!(
        fetches,
        ["FETCH 800:* (UID FLAGS)", "UID FETCH 700:800 (UID FLAGS)"]
    );
    assert_eq!(left, (700..=1000).filter(|uid| *uid != 750).collect());
    assert_eq!(starred, ["s700"]);
}

#[tokio::test]
async fn mail_marked_for_deletion_does_not_shorten_the_page() {
    let mut mail = inbox(300);
    mail[299].1 = "\\Deleted";
    let (result, fetches, left, _) = check_inbox(mail, 100..=300, "").await;
    result.unwrap();
    assert_eq!(
        fetches,
        ["FETCH 101:* (UID FLAGS)", "UID FETCH 1:* (UID FLAGS)"]
    );
    assert_eq!(left, (100..=299).collect());
}

/// Syncs an Inbox and a Sent folder holding one message each. Returns whether it
/// worked, and the folders opened with the moment the Inbox was announced.
async fn sync_two_folders(refuse: &'static str, scope: Scope) -> (bool, Vec<String>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    let (db, account) = test_account();
    let db = Mutex::new(db);
    let events = std::sync::Arc::new(Mutex::new(Vec::new()));
    let opened = events.clone();
    let (client, server) = tokio::io::duplex(8192);
    tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut line = String::new();
        let mut folder = String::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let mut status = "OK done";
            let reply = if command.starts_with("LIST") {
                "* LIST (\\Sent) \"/\" \"Sent\"\r\n* LIST () \"/\" \"INBOX\"\r\n".into()
            } else if let Some(name) = command.strip_prefix("SELECT ") {
                folder = name.trim_matches('"').to_string();
                opened.lock().unwrap().push(folder.clone());
                if folder == refuse {
                    status = "NO not now";
                }
                "* 1 EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n".into()
            } else if command.ends_with("(UID FLAGS)") {
                "* 1 FETCH (UID 5 FLAGS ())\r\n".into()
            } else if command.contains("BODY.PEEK[]") {
                let raw =
                    format!("Subject: {folder}\r\nMessage-ID: <{folder}@sender.test>\r\n\r\nHi");
                format!(
                    "* 1 FETCH (UID 5 FLAGS () BODY[] {{{}}}\r\n{raw})\r\n",
                    raw.len()
                )
            } else {
                String::new()
            };
            let reply = format!("{reply}{tag} {status}\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
            line.clear();
        }
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    let result = pull_inbox_first(&mut session, &db, &account.id, scope, || {
        let stored = subjects(&db, &account.id, "inbox").join(",");
        events.lock().unwrap().push(format!("ready: {stored}"));
    })
    .await;
    let events = events.lock().unwrap().clone();
    (result.is_ok(), events)
}

#[tokio::test]
async fn the_inbox_is_announced_before_other_folders_are_opened() {
    let everything = |refuse| sync_two_folders(refuse, Scope::Everything);
    let shown = ["INBOX", "ready: INBOX", "Sent"].map(String::from).to_vec();
    assert_eq!(everything("").await, (true, shown.clone()));
    assert_eq!(everything("Sent").await, (false, shown));
    let hidden = ["INBOX", "Sent"].map(String::from).to_vec();
    assert_eq!(everything("INBOX").await, (false, hidden));
    let quick = sync_two_folders("", Scope::Inbox).await;
    assert_eq!(quick, (true, vec!["INBOX".to_string()]));
}

#[tokio::test]
async fn a_refused_check_keeps_cached_mail() {
    for (count, refuse) in [(150, "UID FETCH 1:*"), (1000, "FETCH"), (1000, "UID FETCH")] {
        let cached = count - 149..=count;
        let cached = if refuse == "UID FETCH" {
            700..=1000
        } else {
            cached
        };
        let (result, _, left, _) = check_inbox(inbox(count), cached.clone(), refuse).await;
        assert!(result.is_err(), "{refuse}");
        assert_eq!(left, cached.collect(), "{refuse}");
    }
}

#[tokio::test]
async fn sent_mail_is_linked_to_the_server_copy_without_a_full_sync() {
    let (mut db, account) = test_account();
    let sent = db
        .insert_outgoing(
            &account,
            &crate::models::SendInput {
                account_id: account.id.clone(),
                to: "mira@example.test".into(),
                cc: String::new(),
                bcc: String::new(),
                subject: "The files".into(),
                body: "Here they are.".into(),
                attachments: Vec::new(),
                reply_to_id: None,
                draft_id: None,
            },
            "<ours@example.test>",
            None,
        )
        .unwrap()
        .summary;
    assert!(db.location(&sent.id).unwrap().is_none());

    // Microsoft gives sent mail an id of its own.
    let date = chrono::Utc::now().to_rfc2822();
    let raw = format!(
        "From: me@example.test\r\nTo: mira@example.test\r\nSubject: The files\r\n\
         Message-ID: <theirs@server.test>\r\nDate: {date}\r\n\r\nHere they are.\r\n"
    );
    let (ours, theirs) = tokio::io::duplex(8192);
    let server = tokio::spawn(serve_copy(theirs, raw, 0));
    let db = Mutex::new(db);
    let mut session = async_imap::Client::new(ours)
        .login("me", "pass")
        .await
        .map_err(|(error, _)| error)
        .unwrap();
    let report = pull(&mut session, &db, &account.id, Scope::Sent)
        .await
        .unwrap();
    drop(session);

    assert_eq!(server.await.unwrap(), ["Sent"]);
    assert_eq!(report.new_messages, 0);
    let location = db.lock().unwrap().location(&sent.id).unwrap().unwrap();
    assert_eq!((location.mailbox.as_str(), location.uid), ("Sent", Some(5)));
    assert_eq!(location.message_id, "<theirs@server.test>");
    assert_eq!(subjects(&db, &account.id, "sent"), ["The files"]);
}

/// Runs against a real IMAP server with plaintext sign-in, password "pass":
/// `WINDHOVER_TEST_IMAP=127.0.0.1:31143 cargo test live_server -- --ignored`
#[tokio::test]
#[ignore = "needs a test IMAP server"]
async fn live_server_two_way_sync() {
    let address = std::env::var("WINDHOVER_TEST_IMAP").expect("WINDHOVER_TEST_IMAP");
    let user = format!("u{}", uuid::Uuid::new_v4().simple());
    let mut other = sign_in(&address, &user).await;
    for folder in ["Sent", "Trash", "Projects"] {
        other.create(folder).await.unwrap();
    }
    for subject in ["one", "two", "three"] {
        deliver(&mut other, "INBOX", subject).await;
    }
    deliver(&mut other, "Projects", "plan").await;

    let db = Database::open_in_memory().unwrap();
    let account = db
        .add_account(&AddAccountInput {
            label: "Test".into(),
            owner_name: "Me".into(),
            email: "me@example.test".into(),
            username: user.clone(),
            password: String::new(),
            imap_host: "localhost".into(),
            imap_port: 143,
            smtp_host: "localhost".into(),
            smtp_port: 587,
        })
        .unwrap()
        .id;
    let db = Mutex::new(db);
    let mut session = sign_in(&address, &user).await;

    let first = pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(first.new_messages, 4);
    assert_eq!(subjects(&db, &account, "inbox"), ["one", "three", "two"]);
    assert_eq!(subjects(&db, &account, "folder:Projects"), ["plan"]);
    let custom = db.lock().unwrap().custom_folders(&account).unwrap();
    assert_eq!(custom[0].name, "Projects");
    assert_eq!(custom[0].unread, 1);
    // A second sync downloads nothing again.
    assert_eq!(
        pull(&mut session, &db, &account, Scope::Everything)
            .await
            .unwrap()
            .fetched,
        0
    );

    // Read, star, archive (no Archive folder yet) and trash, then push.
    let id = |folder: &str, subject: &str| {
        view(&db, &account, folder)
            .into_iter()
            .find(|message| message.subject == subject)
            .expect("local message")
            .id
    };
    let change = |id: String, read: Option<bool>, starred: Option<bool>, folder: Option<&str>| {
        db.lock()
            .unwrap()
            .set_message_state(&SetStateRequest {
                id,
                read,
                starred,
                folder: folder.map(str::to_string),
            })
            .unwrap();
    };
    let one = id("inbox", "one");
    let three = id("inbox", "three");
    change(one.clone(), Some(true), None, None);
    change(id("inbox", "two"), None, Some(true), None);
    change(three.clone(), None, None, Some("archive"));
    change(id("folder:Projects", "plan"), None, None, Some("trash"));
    push(&mut session, &db, &account).await.unwrap();
    assert!(db.lock().unwrap().pending(&account).unwrap().is_empty());
    assert_eq!(
        look(&mut other, "INBOX").await,
        [("one".into(), true, false), ("two".into(), false, true)]
    );
    assert_eq!(look(&mut other, "Archive").await.len(), 1);
    assert_eq!(look(&mut other, "Trash").await[0].0, "plan");
    assert!(look(&mut other, "Projects").await.is_empty());

    // Moved messages keep their identity and are not duplicated.
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(id("archive", "three"), three);
    assert_eq!(subjects(&db, &account, "archive"), ["three"]);
    assert_eq!(subjects(&db, &account, "trash"), ["plan"]);

    // A moved message can be moved again.
    change(three.clone(), None, None, Some("trash"));
    push(&mut session, &db, &account).await.unwrap();
    assert!(look(&mut other, "Archive").await.is_empty());
    assert_eq!(look(&mut other, "Trash").await.len(), 2);

    // Changes made elsewhere arrive: unread, unstar, move and delete.
    let uid = uid_of(&mut other, "INBOX", "one").await;
    let done = other
        .uid_store(&uid, "-FLAGS.SILENT (\\Seen)")
        .await
        .unwrap();
    drain("store", done).await.unwrap();
    other.uid_mv(&uid, "Projects").await.unwrap();
    let uid = uid_of(&mut other, "INBOX", "two").await;
    let done = other
        .uid_store(&uid, "+FLAGS.SILENT (\\Deleted)")
        .await
        .unwrap();
    drain("store", done).await.unwrap();
    let gone = other.uid_expunge(&uid).await.unwrap();
    drain("expunge", gone).await.unwrap();
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert!(subjects(&db, &account, "inbox").is_empty());
    let moved = view(&db, &account, "folder:Projects");
    assert_eq!(moved.len(), 1);
    assert!(!moved[0].is_read);
}

/// Drafts reach the server once, replace their older copy, and leave when done,
/// without touching anything else in the folder.
#[tokio::test]
#[ignore = "needs a test IMAP server"]
async fn live_server_drafts_and_attachments() {
    let address = std::env::var("WINDHOVER_TEST_IMAP").expect("WINDHOVER_TEST_IMAP");
    let user = format!("u{}", uuid::Uuid::new_v4().simple());
    let mut other = sign_in(&address, &user).await;
    deliver(&mut other, "INBOX", "old").await;

    let db = Database::open_in_memory().unwrap();
    let account = db
        .add_account(&AddAccountInput {
            label: "Test".into(),
            owner_name: "Me".into(),
            email: "me@example.test".into(),
            username: user.clone(),
            password: String::new(),
            imap_host: "localhost".into(),
            imap_port: 143,
            smtp_host: "localhost".into(),
            smtp_port: 587,
        })
        .unwrap()
        .id;
    let db = Mutex::new(db);
    let mut session = sign_in(&address, &user).await;

    // Only mail that arrives after the first sync is announced.
    let first = pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert!(first.changed && first.new_inbox.is_empty());
    deliver(&mut other, "INBOX", "fresh").await;
    let quick = pull(&mut session, &db, &account, Scope::Inbox)
        .await
        .unwrap();
    assert_eq!(quick.new_inbox.len(), 1);
    assert_eq!(quick.new_inbox[0].subject, "fresh");
    let idle = pull(&mut session, &db, &account, Scope::Inbox)
        .await
        .unwrap();
    assert!(!idle.changed, "nothing new must mean no refresh");

    let bytes: Vec<u8> = (0..=255u8).cycle().take(300_000).collect();
    let save = |id: Option<String>, body: &str, with_file: bool| {
        let id = db
            .lock()
            .unwrap()
            .save_draft(&SaveDraftRequest {
                id,
                account_id: account.clone(),
                content: DraftContent {
                    to: "mira@example.test".into(),
                    subject: "Plan".into(),
                    body: body.into(),
                    mode: "new".into(),
                    ..DraftContent::default()
                },
                attachments: with_file.then(|| {
                    vec![OutgoingAttachment {
                        name: "data.bin".into(),
                        mime: "application/octet-stream".into(),
                        size: bytes.len() as u64,
                        data_base64: base64::engine::general_purpose::STANDARD.encode(&bytes),
                    }]
                }),
            })
            .unwrap();
        db.lock().unwrap().close_drafts(&account).unwrap();
        id
    };

    // Uploaded once, with its file; a full sync does not duplicate it.
    let id = save(None, "one", true);
    push(&mut session, &db, &account).await.unwrap();
    deliver(&mut other, "Drafts", "theirs").await;
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(subjects(&db, &account, "drafts"), ["Plan", "theirs"]);
    let location = db.lock().unwrap().location(&id).unwrap().unwrap();
    assert!(location.uid.is_some());
    let raw = fetch_message(&mut session, &location).await.unwrap();
    assert!(
        extract_files(&raw).unwrap().1[0].1 == bytes,
        "same bytes back"
    );

    // A stale number must be looked up again, never trusted.
    let mut stale = location.clone();
    stale.uid_validity = Some(1);
    stale.uid = Some(1);
    assert_eq!(fetch_message(&mut session, &stale).await.unwrap(), raw);
    let mut wrong = location.clone();
    wrong.message_id = "<someone-else@example.test>".into();
    assert!(fetch_message(&mut session, &wrong).await.is_err());

    // Editing replaces the copy on the server and leaves the other draft alone.
    assert_eq!(save(Some(id.clone()), "two", false), id);
    push(&mut session, &db, &account).await.unwrap();
    let seen: Vec<_> = look(&mut other, "Drafts")
        .await
        .into_iter()
        .map(|row| row.0)
        .collect();
    assert_eq!(seen, ["Plan", "theirs"]);
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(subjects(&db, &account, "drafts"), ["Plan", "theirs"]);
    let location = db.lock().unwrap().location(&id).unwrap().unwrap();
    let raw = fetch_message(&mut session, &location).await.unwrap();
    assert!(
        extract_files(&raw).unwrap().1[0].1 == bytes,
        "files survive an edit"
    );

    // A copy still waiting to be removed does not come back in a pull.
    db.lock().unwrap().discard_draft(&id).unwrap();
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(subjects(&db, &account, "drafts"), ["theirs"]);
    push(&mut session, &db, &account).await.unwrap();
    assert!(!db.lock().unwrap().has_changes(&account).unwrap());
    let seen: Vec<_> = look(&mut other, "Drafts")
        .await
        .into_iter()
        .map(|row| row.0)
        .collect();
    assert_eq!(seen, ["theirs"]);

    // A draft from another app can be taken over and rewritten here.
    let theirs = view(&db, &account, "drafts")[0].id.clone();
    assert!(!db.lock().unwrap().load_draft(&theirs).unwrap().written_here);
    save(Some(theirs), "mine now", false);
    push(&mut session, &db, &account).await.unwrap();
    pull(&mut session, &db, &account, Scope::Everything)
        .await
        .unwrap();
    assert_eq!(subjects(&db, &account, "drafts"), ["Plan"]);
    assert_eq!(look(&mut other, "Drafts").await.len(), 1);
    assert_eq!(
        look(&mut other, "INBOX").await.len(),
        2,
        "other mail is untouched"
    );
}

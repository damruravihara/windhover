//! Run each case in a fresh test process. Windows tracks the peak working
//! set for the lifetime of a process, including the in-memory IMAP peer.
use super::*;
use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream};

const COUNT: u32 = 200;
const ENCODED: usize = 12 * 1024 * 1024;
const TEXT: &str = "Content-Type: text/plain\r\n\r\n";
const FILE: &str = "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=brief.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n";

fn memory() -> (f64, f64) {
    let output = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(format!(
            "$p=Get-Process -Id {}; $p.WorkingSet64; $p.PeakWorkingSet64",
            std::process::id()
        ))
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    let mut values = text
        .split_whitespace()
        .map(|n| n.parse::<f64>().unwrap() / 1048576.0);
    (values.next().unwrap(), values.next().unwrap())
}

fn literal(s: &str) -> String {
    format!("{{{}}}\r\n{s}", s.len())
}

fn header(uid: u32) -> String {
    literal(&format!("From: a@bench.test\r\nSubject: Brief {uid}\r\nMessage-ID: <{uid}@bench.test>\r\nContent-Type: multipart/mixed; boundary=parts\r\n\r\n"))
}

fn structure() -> String {
    format!("((\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 8192 1)(\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" {ENCODED}) \"MIXED\")")
}

async fn serve(server: DuplexStream) {
    let mut peer = BufReader::new(server);
    let mut line = String::new();
    let text = literal(&"orchard ".repeat(1024));
    while peer.read_line(&mut line).await.unwrap() != 0 {
        let (tag, command) = line.trim_end().split_once(' ').unwrap();
        let reply = if command.starts_with("LOGIN ") {
            String::new()
        } else if command.starts_with("LIST ") {
            "* LIST () \"/\" \"INBOX\"\r\n".into()
        } else if command.starts_with("SELECT ") || command.starts_with("EXAMINE ") {
            format!("* {COUNT} EXISTS\r\n* OK [UIDVALIDITY 1] ok\r\n")
        } else if command == "UID FETCH 1:* (UID FLAGS)" {
            (1..=COUNT)
                .map(|uid| format!("* {uid} FETCH (UID {uid} FLAGS ())\r\n"))
                .collect()
        } else if command == "UID FETCH 1 (UID BODY.PEEK[2])" {
            // Stream the large file so the peer never holds a second copy.
            peer.write_all(format!("* 1 FETCH (UID 1 BODY[2] {{{ENCODED}}}\r\n").as_bytes())
                .await
                .unwrap();
            for _ in 0..ENCODED / 65536 {
                peer.write_all(&[b'A'; 65536]).await.unwrap();
            }
            ")\r\n".into()
        } else {
            let (uids, query) = command
                .strip_prefix("UID FETCH ")
                .unwrap()
                .split_once(' ')
                .unwrap();
            uids.split(',').map(|s| {
                let uid: u32 = s.parse().unwrap();
                let fields = match query {
                    "(UID BODYSTRUCTURE)" => format!("BODYSTRUCTURE {}", structure()),
                    "(UID BODY.PEEK[HEADER] BODYSTRUCTURE)" => format!("BODY[HEADER] {} BODYSTRUCTURE {}", header(uid), structure()),
                    "(UID BODY.PEEK[1.MIME] BODY.PEEK[2.MIME])" => format!("BODY[1.MIME] {} BODY[2.MIME] {}", literal(TEXT), literal(FILE)),
                    "(UID BODY.PEEK[HEADER] BODY.PEEK[1.MIME] BODY.PEEK[1] BODY.PEEK[2.MIME])" =>
                        format!("BODY[HEADER] {} BODY[1.MIME] {} BODY[1] {text} BODY[2.MIME] {}", header(uid), literal(TEXT), literal(FILE)),
                    _ => panic!("Unexpected benchmark request {query}"),
                };
                format!("* {uid} FETCH (UID {uid} {fields})\r\n")
            }).collect()
        };
        peer.write_all(reply.as_bytes()).await.unwrap();
        peer.write_all(format!("{tag} OK done\r\n").as_bytes())
            .await
            .unwrap();
        line.clear();
    }
}

async fn session() -> (
    async_imap::Session<DuplexStream>,
    tokio::task::JoinHandle<()>,
) {
    let (client, server) = tokio::io::duplex(65536);
    let task = tokio::spawn(serve(server));
    let session = async_imap::Client::new(client)
        .login("reader", "fixture")
        .await
        .unwrap();
    (session, task)
}

#[tokio::test]
#[ignore = "run in isolation with npm run bench:resources"]
async fn sync_memory() {
    let db = Database::open_in_memory().unwrap();
    let account = db
        .add_account(&AddAccountInput {
            label: "Benchmark".into(),
            owner_name: "Reader".into(),
            email: "reader@bench.test".into(),
            username: "reader".into(),
            password: String::new(),
            imap_host: "imap.bench.test".into(),
            imap_port: 993,
            smtp_host: "smtp.bench.test".into(),
            smtp_port: 587,
        })
        .unwrap();
    let db = std::sync::Mutex::new(db);
    let (mut session, peer) = session().await;
    let (before, _) = memory();
    let report = sync::pull(&mut session, &db, &account.id, sync::Scope::Inbox)
        .await
        .unwrap();
    assert_eq!(report.new_messages, COUNT as usize);
    drop(session);
    peer.await.unwrap();
    let (after, peak) = memory();
    println!(
        "WINDHOVER_BENCH {}",
        json!({"syncMessages": COUNT, "syncBeforeMiB":before, "syncPeakMiB":peak, "syncIndexedMiB":after})
    );
}

#[tokio::test]
#[ignore = "run in isolation with npm run bench:resources"]
async fn attachment_memory() {
    let (mut session, peer) = session().await;
    let location = crate::db::Location {
        account_id: "demo".into(),
        mailbox: "INBOX".into(),
        uid: Some(1),
        uid_validity: Some(1),
        message_id: "<1@bench.test>".into(),
    };
    let shown = [Attachment {
        name: "brief.pdf".into(),
        mime: "application/pdf".into(),
        size: 0,
    }];
    let (before, _) = memory();
    let sync::AttachmentDownload::Selected(file) =
        sync::fetch_attachment(&mut session, &location, &shown, 0)
            .await
            .unwrap()
    else {
        panic!("Expected a selective download");
    };
    drop(session);
    peer.await.unwrap();
    assert_eq!(file.1.len(), ENCODED / 4 * 3);
    let mut cache = CachedFiles::Selected(HashMap::new());
    cache.remember(0, Arc::new(vec![file]));
    let (files, at) = cache.get(&shown, 0).unwrap();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&dir).unwrap();
    let path = files::write_new(&dir, &files[at].0.name, &files[at].1).unwrap();
    drop(files);
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    let (cached, peak) = memory();
    drop(cache);
    let (after, _) = memory();
    println!(
        "WINDHOVER_BENCH {}",
        json!({"attachmentBytes": ENCODED / 4 * 3, "attachmentBeforeMiB":before, "attachmentPeakMiB":peak, "attachmentCachedMiB":cached, "attachmentReleasedMiB":after})
    );
}

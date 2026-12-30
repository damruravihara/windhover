use super::*;
use crate::models::SearchRequest;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const PLAIN: &str = "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n";
const HTML: &str = "Content-Type: text/html; charset=utf-8\r\n\r\n";
const FILE: &str = "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename=report.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n";
const NOTE: &str = "Content-Type: text/plain; name=note.txt\r\nContent-Disposition: attachment; filename=note.txt\r\n\r\n";
const TEXT: &str = "offline=20orchard";
const DESIGN: &str = "<p>offline <b>orchard</b></p>";
const QUERY: &str = "UID FETCH 8,7 (UID BODY.PEEK[HEADER] BODY.PEEK[1.1.MIME] BODY.PEEK[1.1] BODY.PEEK[1.2.MIME] BODY.PEEK[1.2] BODY.PEEK[2.MIME] BODY.PEEK[3.MIME])";

fn header(uid: u32) -> String {
    format!("From: a@sender.test\r\nSubject: Brief {uid}\r\nMessage-ID: <{uid}@sender.test>\r\nContent-Type: multipart/mixed; boundary=outer\r\n\r\n")
}

fn literal(data: &str) -> String {
    format!("{{{}}}\r\n{data}", data.len())
}

fn structure(uid: u32, size: usize) -> String {
    format!("* 1 FETCH (UID {uid} BODYSTRUCTURE (((\"TEXT\" \"PLAIN\" NIL NIL NIL \"QUOTED-PRINTABLE\" {} 1)(\"TEXT\" \"HTML\" NIL NIL NIL \"7BIT\" {} 1) \"ALTERNATIVE\")(\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" {size})(\"TEXT\" \"PLAIN\" (\"NAME\" \"note.txt\") NIL NIL \"7BIT\" 6 1) \"MIXED\"))\r\n", TEXT.len(), DESIGN.len())
}

fn sections(uid: u32) -> String {
    let mut reply = format!(
        "* 1 FETCH (UID {uid} BODY[HEADER] {}",
        literal(&header(uid))
    );
    for (path, value) in [
        ("1.1.MIME", PLAIN),
        ("1.1", TEXT),
        ("1.2.MIME", HTML),
        ("1.2", DESIGN),
        ("2.MIME", FILE),
        ("3.MIME", NOTE),
    ] {
        reply.push_str(&format!(" BODY[{path}] {}", literal(value)));
    }
    reply + ")\r\n"
}

fn whole(uid: u32, size: usize) -> String {
    let body = format!("{}--outer\r\nContent-Type: multipart/alternative; boundary=inner\r\n\r\n--inner\r\n{PLAIN}{TEXT}\r\n--inner\r\n{HTML}{DESIGN}\r\n--inner--\r\n--outer\r\n{FILE}{}\r\n--outer\r\n{NOTE}secret\r\n--outer--\r\n", header(uid), "A".repeat(size));
    format!(
        "* 1 FETCH (UID {uid} FLAGS () BODY[] {})\r\n",
        literal(&body)
    )
}

async fn sync_pair(size: usize, incomplete: bool) -> usize {
    let (mut db, account) = test_account();
    let folders = classify(&[listed("INBOX", vec![])]);
    db.save_folders(&account.id, &folders).unwrap();
    let db = Mutex::new(db);
    let (client, server) = tokio::io::duplex(65536);
    let task = tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut bytes = 0;
        let mut script = vec![
            ("LOGIN", String::new()),
            (
                "SELECT",
                "* 2 EXISTS\r\n* OK [UIDVALIDITY 7] valid\r\n".into(),
            ),
            (
                "UID FETCH 1:* (UID FLAGS)",
                "* 1 FETCH (UID 7 FLAGS (\\Seen))\r\n* 2 FETCH (UID 8 FLAGS (\\Flagged))\r\n"
                    .into(),
            ),
            (
                "UID FETCH 8,7 (UID BODYSTRUCTURE)",
                structure(7, size) + &structure(8, size),
            ),
            (
                QUERY,
                sections(7)
                    + &if incomplete {
                        sections(8).replace("BODY[1.2]", "BODY[4]")
                    } else {
                        sections(8)
                    },
            ),
        ];
        if incomplete {
            script.push(("UID FETCH 8 (UID FLAGS BODY.PEEK[])", whole(8, size)));
        }
        for (index, (expected, response)) in script.into_iter().enumerate() {
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            if index < 2 {
                assert!(command.starts_with(expected));
            } else {
                assert_eq!(command, expected);
            }
            let reply = format!("{response}{tag} OK done\r\n");
            if index >= 3 {
                bytes += reply.len();
            }
            stream.write_all(reply.as_bytes()).await.unwrap();
        }
        bytes
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "fixture")
        .await
        .unwrap();
    let mut report = PullReport::default();
    pull_folder(
        &mut session,
        &db,
        &account.id,
        &folders[0],
        &mut report,
        Page::Recent,
    )
    .await
    .unwrap();
    drop(session);
    let bytes = task.await.unwrap();
    assert_eq!(report.fetched, 2);
    let db = db.lock().unwrap();
    let hits = db
        .search_messages(&SearchRequest {
            account_id: account.id,
            query: "orchard".into(),
            limit: None,
        })
        .unwrap();
    assert_eq!(hits.len(), 2);
    for hit in hits {
        let detail = db.get_message(&hit.id).unwrap();
        assert_eq!(detail.body_text, "offline orchard");
        assert_eq!(detail.body_html.trim(), DESIGN);
        assert_eq!(hit.is_read, hit.subject == "Brief 7");
        assert_eq!(hit.is_starred, hit.subject == "Brief 8");
        assert!(hit.has_attachments);
        assert_eq!(detail.attachments.len(), 2);
        assert_eq!(detail.attachments[0].name, "report.pdf");
        assert_eq!(detail.attachments[1].name, "note.txt");
        assert_eq!(
            detail.attachments[0].size > 0,
            incomplete && hit.subject == "Brief 8"
        );
    }
    bytes
}

#[test]
fn omitted_readable_text_requires_a_full_retry() {
    let leaves = vec![(PLAIN.as_bytes().to_vec(), false)];
    assert!(crate::mail::index_sections(header(7).as_bytes(), &leaves, 7, false, false).is_none());
    assert!(crate::mail::index_sections(PLAIN.as_bytes(), &[], 7, false, false).is_none());
    let file = crate::mail::index_sections(FILE.as_bytes(), &[], 7, false, false).unwrap();
    assert_eq!(file.attachments[0].name, "report.pdf");
}

#[tokio::test]
async fn selective_sync_transfer() {
    let size = 2 * 1024 * 1024;
    let before = whole(7, size).len() + whole(8, size).len() + "A0004 OK done\r\n".len();
    let after = sync_pair(size, false).await;
    println!("IMAP sync FETCH response bytes: whole {before}, selective {after}");
    assert!(after < before / 100);
}

#[tokio::test]
async fn only_incomplete_message_is_retried() {
    sync_pair(32, true).await;
}

/// Downloads messages whose text has the given declared sizes, oldest first.
/// A size of 0 stands for a message with a file whose parts the server leaves out.
/// The server hangs up instead of answering body request number `lost`. Returns
/// whether it worked, the UIDs of each body request, and the UIDs stored.
async fn download_sizes(
    sizes: Vec<Option<u64>>,
    lost: usize,
) -> (bool, Vec<Vec<u32>>, HashSet<u32>) {
    let (mut db, account) = test_account();
    let folders = classify(&[listed("INBOX", vec![])]);
    db.save_folders(&account.id, &folders).unwrap();
    let db = Mutex::new(db);
    let (client, server) = tokio::io::duplex(65536);
    let task = tokio::spawn(async move {
        let mut stream = BufReader::new(server);
        let mut line = String::new();
        let mut requests: Vec<Vec<u32>> = Vec::new();
        while stream.read_line(&mut line).await.unwrap_or(0) > 0 {
            let (tag, command) = line.trim_end().split_once(' ').unwrap();
            let count = sizes.len() as u32;
            let uids = || -> Vec<u32> {
                let set = command.split(' ').nth(2).unwrap();
                set.split(',').map(|uid| uid.parse().unwrap()).collect()
            };
            let reply: String = if command.starts_with("SELECT") {
                format!("* {count} EXISTS\r\n* OK [UIDVALIDITY 7] ok\r\n")
            } else if command.ends_with("(UID FLAGS)") {
                (1..=count)
                    .map(|uid| format!("* {uid} FETCH (UID {uid} FLAGS ())\r\n"))
                    .collect()
            } else if command.ends_with("(UID BODYSTRUCTURE)") {
                uids()
                    .into_iter()
                    .filter_map(|uid| Some((uid, sizes[uid as usize - 1]?)))
                    .map(|(uid, size)| match size {
 0 => structure(uid, 9_000_000),
 _ => format!("* {uid} FETCH (UID {uid} BODYSTRUCTURE (\"TEXT\" \"HTML\" NIL NIL NIL \"7BIT\" {size} 1))\r\n"),
 })
                    .collect()
            } else if command.contains("BODY.PEEK[]") {
                requests.push(uids());
                if requests.len() == lost {
                    return requests;
                }
                uids()
                    .into_iter()
                    .map(|uid| {
                        let raw =
                            format!("Subject: s{uid}\r\nMessage-ID: <{uid}@sender.test>\r\n\r\nHi");
                        format!(
                            "* {uid} FETCH (UID {uid} FLAGS () BODY[] {})\r\n",
                            literal(&raw)
                        )
                    })
                    .collect()
            } else {
                String::new()
            };
            let reply = format!("{reply}{tag} OK done\r\n");
            stream.write_all(reply.as_bytes()).await.unwrap();
            line.clear();
        }
        requests
    });
    let mut session = async_imap::Client::new(client)
        .login("me", "fixture")
        .await
        .unwrap();
    let mut report = PullReport::default();
    let result = pull_folder(
        &mut session,
        &db,
        &account.id,
        &folders[0],
        &mut report,
        Page::Recent,
    )
    .await;
    drop(session);
    let stored = db
        .lock()
        .unwrap()
        .enter_folder(&account.id, &folders[0], Some(7))
        .unwrap();
    (result.is_ok(), task.await.unwrap(), stored)
}

const MIB: u64 = 1024 * 1024;

#[tokio::test]
async fn small_messages_are_downloaded_together() {
    let (done, requests, stored) = download_sizes(vec![Some(40_000); 150], 0).await;
    assert!(done);
    let counts: Vec<_> = requests.iter().map(Vec::len).collect();
    assert_eq!(counts, [100, 50]);
    assert_eq!(stored.len(), 150);
}

#[tokio::test]
async fn large_messages_are_split_and_a_lost_connection_keeps_finished_batches() {
    let large = vec![Some(3 * MIB); 5];
    let (done, requests, stored) = download_sizes(large.clone(), 0).await;
    assert!(done);
    assert_eq!(requests, [vec![5, 4], vec![3, 2], vec![1]]);
    assert_eq!(stored.len(), 5);

    let (done, _, stored) = download_sizes(large, 2).await;
    assert!(!done);
    assert_eq!(stored, HashSet::from([5, 4]));
}

#[tokio::test]
async fn a_message_over_the_limit_or_of_unknown_size_is_still_downloaded() {
    let small = Some(1000);
    let mixed = vec![small, small, Some(50 * MIB), small, small];
    let (done, requests, stored) = download_sizes(mixed, 0).await;
    assert!(done);
    assert_eq!(requests, [vec![5, 4], vec![3], vec![2, 1]]);
    assert_eq!(stored.len(), 5);

    let (done, requests, stored) = download_sizes(vec![None; 50], 0).await;
    assert!(done);
    let counts: Vec<_> = requests.iter().map(Vec::len).collect();
    assert_eq!(counts, [20, 20, 10]);
    assert_eq!(stored.len(), 50);
}

#[tokio::test]
async fn whole_messages_with_files_are_not_all_requested_at_once() {
    let mut sizes = vec![Some(0); 50];
    sizes.extend([Some(1000); 10]);
    let (done, requests, stored) = download_sizes(sizes, 0).await;
    assert!(done);
    let counts: Vec<_> = requests.iter().map(Vec::len).collect();
    assert_eq!(counts, [10, 20, 20, 10]);
    assert_eq!(stored.len(), 60);
}

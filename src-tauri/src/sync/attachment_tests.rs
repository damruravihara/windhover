use super::{scripted_session, *};
use crate::models::Attachment;

const META: &str = "UID FETCH 7 (UID BODY.PEEK[HEADER] BODYSTRUCTURE)";
const HEADERS: &str = "UID FETCH 7 (UID BODY.PEEK[1.MIME] BODY.PEEK[2.1.MIME] BODY.PEEK[2.2.MIME])";
const FILE: &str = "UID FETCH 7 (UID BODY.PEEK[2.2])";
const WHOLE: &str = "UID FETCH 7 (UID BODY.PEEK[])";
const HEADER: &str =
    "Message-ID: <note@demo.test>\r\nContent-Type: multipart/mixed; boundary=outer\r\n\r\n";
const TEXT: &str = "Content-Type: text/plain\r\n\r\n";
const MIME: &str = "Content-Type: application/pdf\r\nContent-Disposition: attachment; filename*=utf-8''note%20file.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n";
const DATA: &str = "SGVsbG8=";

fn listed_files() -> [Attachment; 2] {
    std::array::from_fn(|_| Attachment {
        name: "note file.pdf".into(),
        mime: "application/pdf".into(),
        size: 0,
    })
}

fn literal(data: &str) -> String {
    format!("{{{}}}\r\n{data}", data.len())
}

fn metadata(size: usize) -> String {
    format!("* 1 FETCH (UID 7 BODY[HEADER] {} BODYSTRUCTURE ((\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" {size})((\"TEXT\" \"PLAIN\" NIL NIL NIL \"7BIT\" 2 1)(\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" 8) \"MIXED\") \"MIXED\"))\r\n", literal(HEADER))
}

fn headers() -> String {
    format!(
        "* 1 FETCH (UID 7 BODY[1.MIME] {} BODY[2.1.MIME] {} BODY[2.2.MIME] {})\r\n",
        literal(MIME),
        literal(TEXT),
        literal(MIME)
    )
}

fn selected(data: &str) -> String {
    format!("* 1 FETCH (UID 7 BODY[2.2] {})\r\n", literal(data))
}

fn whole(size: usize) -> String {
    let raw = format!("{HEADER}--outer\r\n{MIME}{}\r\n--outer\r\nContent-Type: multipart/mixed; boundary=inner\r\n\r\n--inner\r\n{TEXT}Hi\r\n--inner\r\n{MIME}{DATA}\r\n--inner--\r\n--outer--\r\n", "A".repeat(size));
    format!("* 1 FETCH (UID 7 BODY[] {})\r\n", literal(&raw))
}

async fn run(script: Vec<(&'static str, String)>) -> (AppResult<AttachmentDownload>, usize) {
    let (mut session, location, peer) = scripted_session(script).await;
    let result = fetch_attachment(&mut session, &location, &listed_files(), 1).await;
    drop(session);
    (result, peer.await.unwrap())
}

#[tokio::test]
async fn selective_attachment_transfer() {
    let size = 4 * 1024 * 1024;
    let (mut session, location, peer) = scripted_session(vec![(WHOLE, whole(size))]).await;
    let raw = fetch_message(&mut session, &location).await.unwrap();
    let (_, files) = extract_files(&raw).unwrap();
    let before = peer.await.unwrap();
    let (result, after) = run(vec![
        (META, metadata(size)),
        (HEADERS, headers()),
        (FILE, selected(DATA)),
    ])
    .await;
    let AttachmentDownload::Selected(file) = result.unwrap() else {
        panic!("expected one file")
    };
    assert_eq!(file.1, b"Hello");
    assert_eq!(file, files[1]);
    assert_eq!(file.0.name, files[0].0.name);
    println!("Attachment FETCH response bytes: whole {before}, selective {after}");
    assert!(after < before / 100);
}

#[tokio::test]
async fn missing_sections_and_relabelled_files_use_verified_fallback() {
    for mut script in [
        vec![(META, String::new())],
        vec![
            (META, metadata(8)),
            (HEADERS, headers().replace("note%", "else%")),
        ],
        vec![
            (META, metadata(8)),
            (HEADERS, headers()),
            (FILE, String::new()),
        ],
    ] {
        script.push((WHOLE, whole(8)));
        let AttachmentDownload::Complete(files) = run(script).await.0.unwrap() else {
            panic!("expected whole message")
        };
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].1, b"Hello");
    }
}

#[tokio::test]
async fn mismatched_messages_and_truncated_files_fail_closed() {
    for script in [
        vec![(META, metadata(8).replace("note@", "else@"))],
        vec![
            (META, String::new()),
            (WHOLE, whole(8).replace("note@", "else@")),
        ],
        vec![
            (META, metadata(8)),
            (HEADERS, headers()),
            (FILE, selected("SGVs")),
        ],
    ] {
        assert!(run(script).await.0.is_err());
    }
}

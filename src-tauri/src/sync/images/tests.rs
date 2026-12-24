use super::*;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const HEADER: &str =
    "Message-ID: <note@demo.test>\r\nContent-Type: multipart/mixed; boundary=outer\r\n\r\n";
const MIME: &str = "Content-Type: image/gif\r\nContent-ID: <logo@demo.test>\r\nContent-Transfer-Encoding: base64\r\n\r\n";
const GIF: &str = "R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==";
const META: &str = "UID FETCH 7 (UID BODY.PEEK[HEADER] BODYSTRUCTURE)";
const PART: &str = "UID FETCH 7 (UID BODY.PEEK[1.2.MIME] BODY.PEEK[1.2])";
const WHOLE: &str = "UID FETCH 7 (UID BODY.PEEK[])";

fn literal(value: &str) -> String {
    format!("{{{}}}\r\n{value}", value.len())
}

fn metadata(logo_size: usize, attachment_size: usize) -> String {
    format!("* 1 FETCH (UID 7 BODY[HEADER] {} BODYSTRUCTURE (((\"TEXT\" \"HTML\" NIL NIL NIL \"7BIT\" 31 1)(\"IMAGE\" \"GIF\" NIL \"<logo@demo.test>\" NIL \"BASE64\" {logo_size}) \"RELATED\")(\"APPLICATION\" \"PDF\" NIL NIL NIL \"BASE64\" {attachment_size}) \"MIXED\"))\r\n", literal(HEADER))
}

fn section() -> String {
    format!(
        "* 1 FETCH (UID 7 BODY[1.2.MIME] {} BODY[1.2] {})\r\n",
        literal(MIME),
        literal(GIF)
    )
}

fn message(size: usize) -> String {
    let padding = "A".repeat(size);
    let raw = format!("{HEADER}--outer\r\nContent-Type: multipart/related; boundary=inner\r\n\r\n--inner\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:logo@demo.test\">\r\n--inner\r\n{MIME}{GIF}\r\n--inner--\r\n--outer\r\nContent-Type: application/pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n{padding}\r\n--outer--\r\n");
    format!("* 1 FETCH (UID 7 BODY[] {})\r\n", literal(&raw))
}

// Exercise async-imap's real response parser. Count server bytes after login and EXAMINE.
async fn run(
    script: Vec<(&'static str, String)>,
    selective: bool,
) -> (AppResult<InlineImages>, usize) {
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
    let mut session = async_imap::Client::new(client)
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
    let ids = ["logo@demo.test".to_string(), "icon@demo.test".to_string()];
    let result = if selective {
        fetch_inline_images(&mut session, &location, &ids).await
    } else {
        super::super::fetch_message(&mut session, &location)
            .await
            .and_then(|raw| mail::inline_images(&raw, &ids))
    };
    drop(session);
    (result, peer.await.unwrap())
}

#[tokio::test]
async fn selective_image_transfer() {
    let size = 4 * 1024 * 1024;
    let (full, before) = run(vec![(WHOLE, message(size))], false).await;
    let (selected, after) = run(
        vec![(META, metadata(GIF.len(), size)), (PART, section())],
        true,
    )
    .await;
    let images = selected.unwrap();
    assert_eq!(
        images["logo@demo.test"],
        format!("data:image/gif;base64,{GIF}")
    );
    assert_eq!(images, full.unwrap());
    println!("IMAP FETCH response bytes: whole {before}, selective {after}");
    assert!(after < before / 100);
}

#[tokio::test]
async fn batch_uses_numeric_paths_and_rechecks_each_mime_id() {
    let structure = metadata(GIF.len(), GIF.len()).replace(
        "\"APPLICATION\" \"PDF\" NIL NIL",
        "\"IMAGE\" \"GIF\" NIL \"<icon@demo.test>\"",
    );
    let command =
        "UID FETCH 7 (UID BODY.PEEK[1.2.MIME] BODY.PEEK[1.2] BODY.PEEK[2.MIME] BODY.PEEK[2])";
    let second = section().replace("1.2", "2").replace("logo@", "icon@");
    for (response, expected) in [(second.clone(), 2), (second.replace("icon@", "fake@"), 1)] {
        let replies = format!("{response}{}", section());
        let images = run(vec![(META, structure.clone()), (command, replies)], true)
            .await
            .0
            .unwrap();
        assert_eq!(images.len(), expected);
        assert!(images.contains_key("logo@demo.test"));
    }
}

#[tokio::test]
async fn missing_structure_or_sections_fall_back_to_verified_message() {
    for mut script in [
        vec![(META, String::new())],
        vec![(META, metadata(GIF.len(), 8)), (PART, String::new())],
    ] {
        script.push((WHOLE, message(8)));
        assert_eq!(run(script, true).await.0.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn wrong_message_or_ineligible_parts_never_download_the_body() {
    let wrong = metadata(GIF.len(), 8).replace("note@", "else@");
    let error = run(vec![(META, wrong)], true).await.0.unwrap_err();
    assert!(error.to_string().contains("different message"));
    for response in [
        metadata(IMAGE_BUDGET * 3, 8),
        metadata(GIF.len(), 8).replace("logo@", "else@"),
        metadata(GIF.len(), 8).replace("\"PDF\" NIL NIL", "\"PDF\" NIL \"<logo@demo.test>\""),
    ] {
        assert!(run(vec![(META, response)], true)
            .await
            .0
            .unwrap()
            .is_empty());
    }
}

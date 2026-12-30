use serde_json::json;
use std::time::Instant;
use windhover_lib::db::Database;
use windhover_lib::models::*;

fn bench<F: FnMut() -> usize>(
    name: &str,
    iterations: usize,
    mut operation: F,
) -> serde_json::Value {
    for _ in 0..3 {
        let _ = operation();
    }
    let mut samples = Vec::with_capacity(iterations);
    let mut last_count = 0usize;
    for _ in 0..iterations {
        let started = Instant::now();
        last_count = operation();
        samples.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let average = samples.iter().sum::<f64>() / samples.len() as f64;
    let p95_index = ((samples.len() as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(samples.len() - 1);
    json!({
        "name": name,
        "iterations": iterations,
        "averageMs": average,
        "p95Ms": samples[p95_index],
        "lastResultCount": last_count
    })
}

// The desktop harness starts Windhover with a fresh temporary profile, waits
// for the empty sign-in screen, then seeds only that profile and reloads.
fn desktop_fixture() -> Database {
    let target = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .canonicalize()
        .unwrap();
    let dir = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert_eq!(dir.parent(), Some(target.as_path()));
    assert!(dir
        .file_name()
        .unwrap()
        .to_string_lossy()
        .starts_with("bench-"));
    let path = dir.join("windhover.db").canonicalize().unwrap();
    assert_eq!(path.parent(), Some(dir.as_path()));
    let db = Database::open(&path).expect("open the isolated benchmark profile");
    assert!(db.list_accounts().unwrap().is_empty());
    db
}

fn main() {
    let desktop = std::env::args().nth(1).as_deref() == Some("--desktop");
    let long_bodies = std::env::args().any(|value| value == "--long-bodies");
    let total_messages: usize = std::env::args()
        .nth(1)
        .and_then(|value| value.parse().ok())
        .unwrap_or(if desktop { 100_000 } else { 25_000 });
    let mut db = if desktop {
        desktop_fixture()
    } else {
        Database::open_in_memory().expect("open benchmark database")
    };
    let account = db
        .add_account(&AddAccountInput {
            label: "Benchmark".into(),
            owner_name: "Avery Lane".into(),
            email: "avery@benchmark.example".into(),
            username: "avery@benchmark.example".into(),
            password: "not-used".into(),
            imap_host: "imap.benchmark.example".into(),
            imap_port: 993,
            smtp_host: "smtp.benchmark.example".into(),
            smtp_port: 587,
        })
        .expect("add benchmark account");

    let now = chrono::Utc::now().timestamp_millis();
    let me = vec![Contact {
        name: "Avery Lane".into(),
        email: account.email.clone(),
    }];
    let senders = [
        ("Mira Patel", "mira@halcyonfield.example"),
        ("Jonah Reyes", "jonah@halcyonfield.example"),
        ("Noor Al-Sayed", "noor@halcyonfield.example"),
        ("Elif Demir", "elif@halcyonfield.example"),
    ];
    let mut incoming = Vec::with_capacity(total_messages);
    for index in 0..total_messages {
        let (sender_name, sender_email) = senders[index % senders.len()];
        let folder = if index % 19 == 0 { "archive" } else { "inbox" };
        // Newsletter-sized text, varied so that search scores differ.
        let details: String = (0..if long_bodies { 100 + index % 100 } else { 0 })
            .map(|part| {
                format!(
                    " Planning detail {} for the example team.",
                    (index + part) % 997
                )
            })
            .collect();
        let body_text = format!(
            "Quarterly roadmap review note {index}. The team discussed launch timing, \
             the customer interview summary, an invoice question, and the studio schedule. \
             Reference token windhoveritem{index} is unique to this message.{details}"
        );
        incoming.push(IncomingMessage {
            folder: folder.into(),
            remote_uid: (index + 1) as u32,
            from_name: sender_name.into(),
            from_email: sender_email.into(),
            to: me.clone(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: format!("Roadmap review note {index}"),
            snippet: body_text.chars().take(150).collect(),
            body_html: format!("<p>{body_text}</p>"),
            body_text,
            timestamp: now - index as i64 * 60_000,
            is_read: index % 5 != 0,
            is_starred: index % 23 == 0,
            accent: (index % 6) as u8,
            attachments: Vec::new(),
            in_reply_to: String::new(),
            references: String::new(),
            reply_to: Vec::new(),
            message_id: format!("<{index}@benchmark.example>"),
        });
    }

    let insert_started = Instant::now();
    let inserted = db
        .insert_remote(&account.id, "INBOX", incoming)
        .expect("seed benchmark messages");
    let insert_ms = insert_started.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(inserted.len(), total_messages);
    if desktop {
        println!("Seeded {total_messages} generated messages in {insert_ms:.0} ms");
        return;
    }

    let first_message_id = db
        .list_messages(&ListRequest {
            account_id: account.id.clone(),
            view: "inbox".into(),
            filter: None,
            limit: Some(1),
            offset: None,
        })
        .expect("list first message")[0]
        .id
        .clone();

    let results = vec![
        bench("list_newest_100", 300, || {
            db.list_messages(&ListRequest {
                account_id: account.id.clone(),
                view: "inbox".into(),
                filter: None,
                limit: Some(100),
                offset: None,
            })
            .expect("list benchmark")
            .len()
        }),
        bench(
            "search_fts5_roadmap_50",
            if long_bodies { 30 } else { 100 },
            || {
                db.search_messages(&SearchRequest {
                    account_id: account.id.clone(),
                    query: "roadmap".into(),
                    limit: Some(50),
                })
                .expect("search benchmark")
                .len()
            },
        ),
        bench("search_fts5_unique_token", 500, || {
            db.search_messages(&SearchRequest {
                account_id: account.id.clone(),
                query: "windhoveritem12345".into(),
                limit: Some(10),
            })
            .expect("search benchmark")
            .len()
        }),
        bench("open_message_detail", 1000, || {
            db.get_message(&first_message_id)
                .expect("detail benchmark")
                .body_html
                .len()
        }),
        bench("counts_for_sidebar", 500, || {
            let counts = db.counts(&account.id).expect("counts benchmark");
            counts.inbox_unread as usize
        }),
    ];

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "report": "Windhover local core benchmark",
            "messages": total_messages,
            "longBodies": long_bodies,
            "batchInsertMs": insert_ms,
            "batchInsertMessagesPerSecond": total_messages as f64 / (insert_ms / 1000.0),
            "storage": "in-memory SQLite with FTS5; single process, warm cache",
            "results": results
        }))
        .unwrap()
    );
}

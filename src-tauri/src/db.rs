use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::sync::{display_name, Folder};
use crate::text::{make_snippet, plain_to_html, strip_html_text};
use chrono::Utc;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection, OptionalExtension, Row};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::Duration;

mod drafts;
pub use drafts::{message_id_list, DraftUpload, Location, Removal, Thread};

const VALID_FOLDERS: [&str; 6] = ["inbox", "sent", "drafts", "archive", "junk", "trash"];

const SUMMARY_COLS: &str = "m.id, m.account_id, m.folder, m.from_name, m.from_email, \
    m.subject, m.snippet, m.timestamp, m.is_read, m.is_starred, \
    COALESCE((SELECT json_group_array(label) FROM (SELECT label FROM message_labels ml \
    WHERE ml.message_rowid = m.rowid ORDER BY label)), '[]') AS labels_json, \
    m.accent, COALESCE(m.message_id, ''), m.in_reply_to, m.refs";

/// Messages a search reads one by one before it loads every date at once.
const MAX_SEARCH_READS: usize = 500;
/// Answered from an index alone. The table holds the bodies in front of the date.
const ACCOUNT_DATES: &str = "SELECT rowid, timestamp FROM messages WHERE account_id = ?1";

// Keep recipient and attachment arrays out of list and search results.
// Older malformed metadata should not prevent the rest of a page loading.
const LIST_METADATA: &str = "CASE WHEN json_valid(m.to_json) THEN \
    COALESCE(NULLIF(json_extract(m.to_json, '$[0].name'), ''), json_extract(m.to_json, '$[0].email')) END, \
    CASE WHEN json_valid(m.attachments_json) THEN json_array_length(m.attachments_json) > 0 ELSE 0 END";

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS accounts (
    id TEXT PRIMARY KEY,
    label TEXT NOT NULL,
    owner_name TEXT NOT NULL,
    email TEXT NOT NULL,
    username TEXT NOT NULL,
    imap_host TEXT NOT NULL,
    imap_port INTEGER NOT NULL,
    smtp_host TEXT NOT NULL,
    smtp_port INTEGER NOT NULL,
    is_demo INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS messages (
    rowid INTEGER PRIMARY KEY AUTOINCREMENT,
    id TEXT NOT NULL UNIQUE,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder TEXT NOT NULL,
    from_name TEXT NOT NULL,
    from_email TEXT NOT NULL,
    to_json TEXT NOT NULL,
    cc_json TEXT NOT NULL DEFAULT '[]',
    bcc_json TEXT NOT NULL DEFAULT '[]',
    subject TEXT NOT NULL,
    snippet TEXT NOT NULL,
    body_html TEXT NOT NULL,
    body_text TEXT NOT NULL,
    timestamp INTEGER NOT NULL,
    is_read INTEGER NOT NULL DEFAULT 0,
    is_starred INTEGER NOT NULL DEFAULT 0,
    accent INTEGER NOT NULL DEFAULT 0,
    remote_uid INTEGER,
    attachments_json TEXT NOT NULL DEFAULT '[]'
);

CREATE INDEX IF NOT EXISTS idx_messages_account_view
    ON messages(account_id, folder, timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_messages_account_starred
    ON messages(account_id, is_starred, timestamp DESC);
CREATE INDEX IF NOT EXISTS idx_messages_account_folder_read
    ON messages(account_id, folder, is_read);
CREATE INDEX IF NOT EXISTS idx_messages_account_read_folder
    ON messages(account_id, is_read, folder);

CREATE TABLE IF NOT EXISTS message_labels (
    message_rowid INTEGER NOT NULL REFERENCES messages(rowid) ON DELETE CASCADE,
    label TEXT NOT NULL,
    PRIMARY KEY (message_rowid, label)
);
CREATE INDEX IF NOT EXISTS idx_message_labels_label ON message_labels(label, message_rowid);

CREATE VIRTUAL TABLE IF NOT EXISTS message_fts USING fts5(
    subject,
    sender_name,
    sender_email,
    body_text,
    tokenize = 'unicode61 remove_diacritics 2'
);

CREATE TABLE IF NOT EXISTS mailboxes (
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    role TEXT NOT NULL,
    uid_validity INTEGER,
    PRIMARY KEY (account_id, name)
);

CREATE TABLE IF NOT EXISTS drafts (
    message_id TEXT PRIMARY KEY REFERENCES messages(id) ON DELETE CASCADE,
    content TEXT NOT NULL,
    attachments TEXT NOT NULL DEFAULT '[]',
    revision INTEGER NOT NULL DEFAULT 1,
    uploaded INTEGER NOT NULL DEFAULT 0,
    is_open INTEGER NOT NULL DEFAULT 1
);

CREATE TABLE IF NOT EXISTS server_removals (
    id INTEGER PRIMARY KEY,
    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    mailbox TEXT NOT NULL,
    uid INTEGER,
    uid_validity INTEGER,
    message_id TEXT NOT NULL
);

CREATE TRIGGER IF NOT EXISTS messages_ai AFTER INSERT ON messages BEGIN
    INSERT INTO message_fts(rowid, subject, sender_name, sender_email, body_text)
    VALUES (new.rowid, new.subject, new.from_name, new.from_email, new.body_text);
END;
"#;

// SQLite stores the trigger definition without the terminating semicolon.
const DELETE_TRIGGER: &str = "CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
    DELETE FROM message_fts WHERE rowid = old.rowid;
END";

pub struct Database {
    conn: Connection,
}

/// A message's flags on the server.
#[derive(Clone, Copy, Default, Debug)]
pub struct RemoteFlags {
    pub read: bool,
    pub starred: bool,
}

/// A local change still to be sent to the server.
#[derive(Clone, Debug)]
pub struct Pending {
    pub id: String,
    pub mailbox: String,
    pub uid: Option<u32>,
    pub uid_validity: Option<u32>,
    pub message_id: String,
    pub read: bool,
    pub starred: bool,
    pub folder: String,
    pub server_read: bool,
    pub server_starred: bool,
    pub server_folder: String,
}

/// A mark on a message that the server keeps too.
#[derive(Clone, Copy)]
pub enum Flag {
    Read,
    Starred,
}

struct NewMessage<'a> {
    id: &'a str,
    account_id: &'a str,
    folder: &'a str,
    from_name: &'a str,
    from_email: &'a str,
    to: &'a [Contact],
    cc: &'a [Contact],
    bcc: &'a [Contact],
    subject: &'a str,
    snippet: &'a str,
    body_html: &'a str,
    body_text: &'a str,
    timestamp: i64,
    is_read: bool,
    is_starred: bool,
    accent: u8,
    labels: &'a [String],
    attachments: &'a [Attachment],
    remote_uid: Option<i64>,
}

impl Database {
    pub fn open(path: &Path) -> AppResult<Self> {
        let conn = if path == Path::new(":memory:") {
            Connection::open_in_memory()?
        } else {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            Connection::open(path)?
        };

        conn.busy_timeout(Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA temp_store = MEMORY;
             PRAGMA foreign_keys = ON;",
        )?;

        let db = Self { conn };
        db.migrate()?;
        Ok(db)
    }

    pub fn open_in_memory() -> AppResult<Self> {
        Self::open(Path::new(":memory:"))
    }

    fn migrate(&self) -> AppResult<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(SCHEMA)?;
        // Older builds used an incompatible FTS delete command. Repair it before
        // removing demo mail, without changing the schema on every launch.
        let current: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema
             WHERE type = 'trigger' AND name = 'messages_ad' AND sql = ?1)",
            [DELETE_TRIGGER],
            |row| row.get(0),
        )?;
        if !current {
            tx.execute_batch("DROP TRIGGER IF EXISTS messages_ad")?;
            tx.execute_batch(DELETE_TRIGGER)?;
        }

        let has_auth: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('accounts') WHERE name = 'auth_kind')",
            [],
            |row| row.get(0),
        )?;
        if !has_auth {
            tx.execute(
                "ALTER TABLE accounts ADD COLUMN auth_kind TEXT NOT NULL DEFAULT 'password'",
                [],
            )?;
        }
        let has_remote: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('messages')
                           WHERE name = 'remote_mailbox')",
            [],
            |row| row.get(0),
        )?;
        if !has_remote {
            // Mail synced before all folders were: it is in INBOX on the server.
            // Calling the server flags "off" pushes what was read, starred,
            // archived or trashed locally, and pulls everything else.
            tx.execute_batch(
                "ALTER TABLE messages ADD COLUMN remote_mailbox TEXT;
                 ALTER TABLE messages ADD COLUMN message_id TEXT;
                 ALTER TABLE messages ADD COLUMN server_folder TEXT;
                 ALTER TABLE messages ADD COLUMN server_read INTEGER;
                 ALTER TABLE messages ADD COLUMN server_starred INTEGER;
                 UPDATE messages
                    SET remote_mailbox = 'INBOX', server_folder = 'inbox',
                        server_read = 0, server_starred = 0
                  WHERE id LIKE 'imap:%' AND remote_uid IS NOT NULL;",
            )?;
        }
        let has_thread: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('messages') WHERE name = 'refs')",
            [],
            |row| row.get(0),
        )?;
        if !has_thread {
            tx.execute_batch(
                "ALTER TABLE messages ADD COLUMN in_reply_to TEXT NOT NULL DEFAULT '';
                 ALTER TABLE messages ADD COLUMN reply_to_json TEXT NOT NULL DEFAULT '[]';
                 ALTER TABLE messages ADD COLUMN refs TEXT NOT NULL DEFAULT '';",
            )?;
        }
        // No composer survives a restart, so every draft may be uploaded again.
        tx.execute("UPDATE drafts SET is_open = 0 WHERE is_open <> 0", [])?;
        tx.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_messages_remote
                 ON messages(account_id, remote_mailbox, remote_uid);
             CREATE INDEX IF NOT EXISTS idx_messages_message_id
                 ON messages(account_id, message_id);",
        )?;
        // Earlier previews seeded a demonstration mailbox. Remove it, messages
        // first so the search index triggers run for each of them.
        tx.execute_batch(
            "DELETE FROM messages WHERE account_id IN (SELECT id FROM accounts WHERE is_demo = 1);
             DELETE FROM accounts WHERE is_demo = 1;",
        )?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if version < 1 {
            Self::rebuild_styled_previews(&tx)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Earlier builds put a message's CSS into its preview and search text.
    fn rebuild_styled_previews(tx: &rusqlite::Transaction<'_>) -> AppResult<()> {
        // Finish each read before updating the table. Keep only one body in
        // memory, even when an entire mailbox needs new previews.
        let mut next = tx.prepare(
            "SELECT rowid, body_html FROM messages
             WHERE rowid >= ?1 AND body_html LIKE '%<style%' ORDER BY rowid LIMIT 1",
        )?;
        let mut update =
            tx.prepare("UPDATE messages SET snippet = ?2, body_text = ?3 WHERE rowid = ?1")?;
        let mut index = tx.prepare("UPDATE message_fts SET body_text = ?2 WHERE rowid = ?1")?;
        let mut start = Some(i64::MIN);
        while let Some(first) = start {
            let Some((rowid, html)) = next
                .query_row([first], |row| {
                    Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
                })
                .optional()?
            else {
                break;
            };
            start = rowid.checked_add(1);
            let text = strip_html_text(&html);
            if !text.is_empty() {
                update.execute(params![rowid, make_snippet(&text), text])?;
                index.execute(params![rowid, text])?;
            }
        }
        tx.execute_batch("PRAGMA user_version = 1")?;
        Ok(())
    }

    fn insert_message(conn: &Connection, message: &NewMessage<'_>) -> AppResult<()> {
        conn.prepare_cached(
            "INSERT INTO messages
                (id, account_id, folder, from_name, from_email, to_json, cc_json, bcc_json,
                 subject, snippet, body_html, body_text, timestamp, is_read, is_starred,
                 accent, remote_uid, attachments_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15,
                     ?16, ?17, ?18)",
        )?
        .execute(params![
            message.id,
            message.account_id,
            message.folder,
            message.from_name,
            message.from_email,
            serde_json::to_string(message.to)?,
            serde_json::to_string(message.cc)?,
            serde_json::to_string(message.bcc)?,
            message.subject,
            message.snippet,
            message.body_html,
            message.body_text,
            message.timestamp,
            message.is_read as i64,
            message.is_starred as i64,
            message.accent as i64,
            message.remote_uid,
            serde_json::to_string(message.attachments)?,
        ])?;

        let rowid = conn.last_insert_rowid();
        for label in message.labels {
            conn.execute(
                "INSERT OR IGNORE INTO message_labels (message_rowid, label) VALUES (?1, ?2)",
                params![rowid, label],
            )?;
        }
        Ok(())
    }

    pub fn list_accounts(&self) -> AppResult<Vec<Account>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, owner_name, email, username, imap_host, imap_port,
                    smtp_host, smtp_port, auth_kind, created_at
             FROM accounts
             ORDER BY created_at ASC",
        )?;
        let rows = stmt.query_map([], account_from_row)?;
        let mut accounts = Vec::new();
        for row in rows {
            accounts.push(row?);
        }
        Ok(accounts)
    }

    pub fn get_account(&self, id: &str) -> AppResult<Account> {
        let account = self
            .conn
            .query_row(
                "SELECT id, label, owner_name, email, username, imap_host, imap_port,
                        smtp_host, smtp_port, auth_kind, created_at
                 FROM accounts WHERE id = ?1",
                params![id],
                account_from_row,
            )
            .optional()?;
        account.ok_or_else(|| AppError::Validation("That account no longer exists.".into()))
    }

    pub fn add_account(&self, input: &AddAccountInput) -> AppResult<Account> {
        self.add_account_with_auth(input, "password")
    }

    pub fn add_account_with_auth(&self, input: &AddAccountInput, auth: &str) -> AppResult<Account> {
        let id = format!("acct-{}", uuid::Uuid::new_v4().simple());
        let created_at = Utc::now().timestamp_millis();
        self.conn.execute(
            "INSERT INTO accounts
                (id, label, owner_name, email, username, imap_host, imap_port, smtp_host,
                 smtp_port, auth_kind, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                id,
                input.label.trim(),
                input.owner_name.trim(),
                input.email.trim(),
                input.username.trim(),
                input.imap_host.trim(),
                input.imap_port as i64,
                input.smtp_host.trim(),
                input.smtp_port as i64,
                auth,
                created_at,
            ],
        )?;
        self.get_account(&id)
    }

    pub fn remove_account(&self, id: &str) -> AppResult<()> {
        let changed = self
            .conn
            .execute("DELETE FROM accounts WHERE id = ?1", params![id])?;
        if changed == 0 {
            return Err(AppError::Validation(
                "That account no longer exists.".into(),
            ));
        }
        Ok(())
    }

    pub fn list_messages(&self, request: &ListRequest) -> AppResult<Vec<MessageSummary>> {
        let mut conditions = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        add_view_conditions(
            &request.view,
            &request.account_id,
            &mut conditions,
            &mut values,
        )?;

        match request.filter.as_deref().unwrap_or("all") {
            "all" => {}
            "unread" => conditions.push("m.is_read = 0".to_string()),
            "starred" => conditions.push("m.is_starred = 1".to_string()),
            other => {
                return Err(AppError::Validation(format!(
                    "Unknown message filter: {other}"
                )))
            }
        }

        let limit = request.limit.unwrap_or(200).clamp(1, 500) as i64;
        let offset = request.offset.unwrap_or(0) as i64;
        let sql = format!(
            "SELECT {SUMMARY_COLS}, {LIST_METADATA} FROM messages m
             WHERE {}
             ORDER BY m.timestamp DESC, m.rowid DESC
             LIMIT ? OFFSET ?",
            conditions.join(" AND ")
        );
        values.push(Value::Integer(limit));
        values.push(Value::Integer(offset));

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params_from_iter(values.iter()), summary_from_row)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn search_messages(&self, request: &SearchRequest) -> AppResult<Vec<MessageSummary>> {
        let Some(fts_query) = build_fts_query(&request.query) else {
            return Ok(Vec::new());
        };
        let limit = request.limit.unwrap_or(60).clamp(1, 200) as usize;
        // Rank inside the search index. A common word matches most of a mailbox,
        // and reading each of those messages, bodies included, is the slow part.
        let mut ranked: Vec<(i64, f64)> = self
            .conn
            .prepare(
                "SELECT rowid, bm25(message_fts, 8.0, 3.0, 2.0, 1.0)
                 FROM message_fts WHERE message_fts MATCH ?1",
            )?
            .query_map([fts_query], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        ranked.sort_unstable_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut date = self
            .conn
            .prepare("SELECT timestamp FROM messages WHERE rowid = ?1 AND account_id = ?2")?;
        // Many equal scores, or another account's matches, can still mean a long
        // run of reads. Then all dates come from an index that holds no bodies.
        let mut dates: Option<HashMap<i64, i64>> = None;
        let mut hits: Vec<(i64, f64, i64)> = Vec::new();
        for (reads, (rowid, score)) in ranked.into_iter().enumerate() {
            // Equal scores show the newest first, so a tie is read to its end.
            if hits.len() >= limit && hits.last().is_some_and(|last| last.1 != score) {
                break;
            }
            if reads == MAX_SEARCH_READS {
                dates = Some(self.account_dates(&request.account_id)?);
            }
            let found = match &dates {
                Some(dates) => dates.get(&rowid).copied(),
                None => date
                    .query_row(params![rowid, &request.account_id], |row| row.get(0))
                    .optional()?,
            };
            if let Some(timestamp) = found {
                hits.push((rowid, score, timestamp));
            }
        }
        hits.sort_by(|a, b| a.1.total_cmp(&b.1).then(b.2.cmp(&a.2)));
        hits.truncate(limit);

        let sql =
            format!("SELECT {SUMMARY_COLS}, {LIST_METADATA} FROM messages m WHERE m.rowid = ?1");
        let mut stmt = self.conn.prepare(&sql)?;
        hits.iter()
            .map(|hit| Ok(stmt.query_row([hit.0], summary_from_row)?))
            .collect()
    }

    /// When each message of an account arrived, by row.
    fn account_dates(&self, account_id: &str) -> AppResult<HashMap<i64, i64>> {
        Ok(self
            .conn
            .prepare(ACCOUNT_DATES)?
            .query_map([account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?)
    }

    pub fn get_message(&self, id: &str) -> AppResult<MessageDetail> {
        let sql = format!(
            "SELECT {SUMMARY_COLS}, m.to_json, m.cc_json, m.bcc_json, m.body_html, m.body_text,
                    m.attachments_json, m.reply_to_json
             FROM messages m WHERE m.id = ?1"
        );
        let detail = self
            .conn
            .query_row(&sql, params![id], |row| {
                let to = parse_contacts_json(&row.get::<_, String>("to_json")?);
                let cc_json: String = row.get("cc_json")?;
                let bcc_json: String = row.get("bcc_json")?;
                let attachments =
                    parse_attachments_json(&row.get::<_, String>("attachments_json")?);
                let reply_to_json: String = row.get("reply_to_json")?;
                Ok(MessageDetail {
                    summary: read_summary(row, recipient_label(&to), !attachments.is_empty())?,
                    to,
                    cc: parse_contacts_json(&cc_json),
                    bcc: parse_contacts_json(&bcc_json),
                    body_html: row.get("body_html")?,
                    body_text: row.get("body_text")?,
                    attachments,
                    reply_to: parse_contacts_json(&reply_to_json),
                })
            })
            .optional()?;
        detail.ok_or_else(|| AppError::Validation("That message is no longer available.".into()))
    }

    fn get_summary(&self, id: &str) -> AppResult<MessageSummary> {
        let sql = format!("SELECT {SUMMARY_COLS}, {LIST_METADATA} FROM messages m WHERE m.id = ?1");
        let summary = self
            .conn
            .query_row(&sql, params![id], summary_from_row)
            .optional()?;
        summary.ok_or_else(|| AppError::Validation("That message is no longer available.".into()))
    }

    pub fn set_message_state(&self, request: &SetStateRequest) -> AppResult<MessageSummary> {
        let folder = request.folder.as_deref();
        if let Some(folder) = folder {
            let allowed = if let Some(name) = folder.strip_prefix("folder:") {
                self.conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mailboxes b JOIN messages m
                     ON m.account_id = b.account_id
                     WHERE m.id = ?1 AND b.name = ?2 AND b.role = 'custom')",
                    params![request.id, name],
                    |row| row.get::<_, bool>(0),
                )?
            } else {
                VALID_FOLDERS.contains(&folder) && folder != "drafts"
            };
            if !allowed {
                return Err(AppError::Validation(
                    "That folder is unavailable. Sync your mailbox and choose another folder."
                        .into(),
                ));
            }
        }

        if let Some(read) = request.read {
            self.conn.execute(
                "UPDATE messages SET is_read = ?1 WHERE id = ?2",
                params![read as i64, &request.id],
            )?;
        }
        if let Some(starred) = request.starred {
            self.conn.execute(
                "UPDATE messages SET is_starred = ?1 WHERE id = ?2",
                params![starred as i64, &request.id],
            )?;
        }
        if let Some(folder) = folder {
            self.conn.execute(
                "UPDATE messages SET folder = ?1 WHERE id = ?2",
                params![folder, &request.id],
            )?;
        }
        self.get_summary(&request.id)
    }

    pub fn mark_view_read(&self, request: &MarkViewReadRequest) -> AppResult<usize> {
        let mut conditions = Vec::new();
        let mut values: Vec<Value> = Vec::new();
        add_view_conditions(
            &request.view,
            &request.account_id,
            &mut conditions,
            &mut values,
        )?;
        conditions.push("m.is_read = 0".to_string());
        let sql = format!(
            "UPDATE messages SET is_read = 1
             WHERE id IN (SELECT m.id FROM messages m WHERE {})",
            conditions.join(" AND ")
        );
        let changed = self.conn.execute(&sql, params_from_iter(values.iter()))?;
        Ok(changed)
    }

    pub fn counts(&self, account_id: &str) -> AppResult<Counts> {
        let scalar = |sql: &str| -> AppResult<i64> {
            Ok(self
                .conn
                .query_row(sql, params![account_id], |row| row.get(0))?)
        };

        let inbox_unread = scalar(
            "SELECT COUNT(*) FROM messages
             WHERE account_id = ?1 AND folder = 'inbox' AND is_read = 0",
        )?;
        let starred_total = scalar(
            "SELECT COUNT(*) FROM messages
             WHERE account_id = ?1 AND is_starred = 1 AND folder NOT IN ('trash', 'junk')",
        )?;
        let drafts_total = scalar(
            "SELECT COUNT(*) FROM messages
             WHERE account_id = ?1 AND folder = 'drafts'",
        )?;
        let junk_unread = scalar(
            "SELECT COUNT(*) FROM messages
             WHERE account_id = ?1 AND folder = 'junk' AND is_read = 0",
        )?;

        let mut labels_unread = BTreeMap::new();
        let mut stmt = self.conn.prepare(
            "SELECT ml.label, COUNT(*)
             FROM messages m
             JOIN message_labels ml ON ml.message_rowid = m.rowid
             WHERE m.account_id = ?1 AND m.is_read = 0
               AND m.folder NOT IN ('trash', 'junk')
             GROUP BY ml.label",
        )?;
        let rows = stmt.query_map(params![account_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (label, count) = row?;
            labels_unread.insert(label, count);
        }

        Ok(Counts {
            inbox_unread,
            starred_total,
            drafts_total,
            junk_unread,
            labels_unread,
        })
    }

    /// Record the folders the server has, and drop cached mail of folders that
    /// are gone.
    pub fn save_folders(&mut self, account_id: &str, folders: &[Folder]) -> AppResult<bool> {
        let tx = self.conn.transaction()?;
        let stored: Vec<(String, String)> = tx
            .prepare("SELECT name, role FROM mailboxes WHERE account_id = ?1")?
            .query_map([account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut changed = folders.len() != stored.len();
        for (name, role) in stored {
            let current = folders.iter().find(|folder| folder.name == name);
            if current.map(|folder| folder.role) != Some(role.as_str()) {
                changed = true;
                // A pending offline move must not strand mail in a vanished folder.
                // Locally sent messages have no server folder until linked.
                if role == "custom" {
                    tx.execute(
                        "UPDATE messages SET folder = COALESCE(server_folder, 'sent')
                         WHERE account_id = ?1 AND folder = ?2 AND server_folder IS NOT folder",
                        params![account_id, format!("folder:{name}")],
                    )?;
                }
            }
            if current.is_none() {
                drafts::keep_unsent(&tx, account_id, &name)?;
                tx.execute(
                    "DELETE FROM messages WHERE account_id = ?1 AND remote_mailbox = ?2",
                    params![account_id, name],
                )?;
                tx.execute(
                    "DELETE FROM mailboxes WHERE account_id = ?1 AND name = ?2",
                    params![account_id, name],
                )?;
            }
        }
        for folder in folders {
            tx.execute(
                "INSERT INTO mailboxes (account_id, name, role) VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id, name) DO UPDATE SET role = excluded.role",
                params![account_id, folder.name, folder.role],
            )?;
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Note the folder's UIDVALIDITY, forgetting its cached mail if the server
    /// renumbered it. Returns the UIDs already stored.
    pub fn enter_folder(
        &mut self,
        account_id: &str,
        folder: &Folder,
        uid_validity: Option<u32>,
    ) -> AppResult<HashSet<u32>> {
        let previous: Option<u32> = self
            .conn
            .query_row(
                "SELECT uid_validity FROM mailboxes WHERE account_id = ?1 AND name = ?2",
                params![account_id, folder.name],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        if previous.is_some() && previous != uid_validity {
            drafts::keep_unsent(&self.conn, account_id, &folder.name)?;
            self.conn.execute(
                "DELETE FROM messages WHERE account_id = ?1 AND remote_mailbox = ?2",
                params![account_id, folder.name],
            )?;
        }
        self.conn.execute(
            "UPDATE mailboxes SET uid_validity = ?3 WHERE account_id = ?1 AND name = ?2",
            params![account_id, folder.name, uid_validity],
        )?;
        let uids = self
            .conn
            .prepare(
                "SELECT remote_uid FROM messages
                 WHERE account_id = ?1 AND remote_mailbox = ?2 AND remote_uid IS NOT NULL",
            )?
            .query_map(params![account_id, folder.name], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(uids)
    }

    /// The UIDVALIDITY this folder had when it was last synced.
    pub fn uid_validity(&self, account_id: &str, mailbox: &str) -> AppResult<Option<u32>> {
        Ok(self
            .conn
            .query_row(
                "SELECT uid_validity FROM mailboxes WHERE account_id = ?1 AND name = ?2",
                params![account_id, mailbox],
                |row| row.get(0),
            )
            .optional()?
            .flatten())
    }

    /// Apply the server's view of a folder to the cached copy. The server wins
    /// for anything that was not changed locally since it was last seen.
    /// Returns whether the server had anything different to say.
    pub fn reconcile(
        &mut self,
        account_id: &str,
        folder: &Folder,
        server: &HashMap<u32, RemoteFlags>,
    ) -> AppResult<bool> {
        let key = folder.key();
        let mut changed = 0;
        let tx = self.conn.transaction()?;
        let stored: Vec<(String, u32)> = tx
            .prepare(
                "SELECT id, remote_uid FROM messages
                 WHERE account_id = ?1 AND remote_mailbox = ?2 AND remote_uid IS NOT NULL",
            )?
            .query_map(params![account_id, folder.name], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        for (id, uid) in stored {
            match server.get(&uid) {
                // Deleted or moved elsewhere; a move shows up in its new folder.
                None => {
                    if !drafts::keep_if_unsent(&tx, &id)? {
                        tx.execute("DELETE FROM messages WHERE id = ?1", [&id])?;
                    }
                    changed += 1;
                }
                Some(flags) => {
                    changed += tx.execute(
                        "UPDATE messages SET
                            is_read = CASE WHEN is_read = server_read THEN ?2 ELSE is_read END,
                            is_starred = CASE WHEN is_starred = server_starred
                                              THEN ?3 ELSE is_starred END,
                            folder = CASE WHEN folder = server_folder THEN ?4 ELSE folder END,
                            server_read = ?2, server_starred = ?3, server_folder = ?4
                         WHERE id = ?1 AND (server_read IS NOT ?2 OR server_starred IS NOT ?3
                                            OR server_folder IS NOT ?4)",
                        params![id, flags.read as i64, flags.starred as i64, key],
                    )?;
                }
            }
        }
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn has_message(&self, account_id: &str, message_id: &str) -> AppResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE account_id = ?1 AND message_id = ?2)",
            params![account_id, message_id],
            |row| row.get(0),
        )?)
    }

    /// Store downloaded messages, returning the new ones. A message
    /// Windhover already holds without a server number (sent from here, or just
    /// moved) is matched rather than added a second time.
    pub fn insert_remote(
        &mut self,
        account_id: &str,
        mailbox: &str,
        incoming: Vec<IncomingMessage>,
    ) -> AppResult<Vec<NewMail>> {
        let tx = self.conn.transaction()?;
        let mut added = Vec::new();

        for message in incoming {
            // Keep the Message-ID lookup separate so SQLite can use its index
            // instead of scanning the account for every incoming message.
            let mut existing: Option<String> = tx
                .prepare_cached(
                    "SELECT id FROM messages
                     WHERE account_id = ?1 AND message_id = ?3 AND remote_uid IS NULL
                       AND (remote_mailbox IS NULL OR remote_mailbox = ?2)
                     LIMIT 1",
                )?
                .query_row(params![account_id, mailbox, message.message_id], |row| {
                    row.get(0)
                })
                .optional()?;

            // Some providers rewrite the Message-ID of newly sent mail.
            if existing.is_none() && message.folder == "sent" {
                existing = tx
                    .prepare_cached(
                        "SELECT id FROM messages
                         WHERE account_id = ?1 AND remote_mailbox IS NULL AND remote_uid IS NULL
                           AND server_folder IS NULL AND id LIKE 'local-%'
                           AND subject = ?2 AND ABS(timestamp - ?3) < 600000
                         LIMIT 1",
                    )?
                    .query_row(
                        params![account_id, message.subject, message.timestamp],
                        |row| row.get(0),
                    )
                    .optional()?;
            }

            if let Some(id) = existing {
                // Local values are kept; differences from the server get pushed.
                tx.execute(
                    "UPDATE messages SET
                        remote_mailbox = ?2, remote_uid = ?3, message_id = ?4,
                        is_starred = CASE WHEN server_folder IS NULL
                                          THEN MAX(is_starred, ?6) ELSE is_starred END,
                        server_folder = ?7, server_read = ?5, server_starred = ?6
                     WHERE id = ?1",
                    params![
                        id,
                        mailbox,
                        message.remote_uid,
                        message.message_id,
                        message.is_read as i64,
                        message.is_starred as i64,
                        message.folder,
                    ],
                )?;
                continue;
            }

            let id = format!("imap:{account_id}:{}", uuid::Uuid::new_v4().simple());
            let new_message = NewMessage {
                id: &id,
                account_id,
                folder: &message.folder,
                from_name: &message.from_name,
                from_email: &message.from_email,
                to: &message.to,
                cc: &message.cc,
                bcc: &message.bcc,
                subject: &message.subject,
                snippet: &message.snippet,
                body_html: &message.body_html,
                body_text: &message.body_text,
                timestamp: message.timestamp,
                is_read: message.is_read,
                is_starred: message.is_starred,
                accent: message.accent,
                labels: &[],
                attachments: &message.attachments,
                remote_uid: Some(message.remote_uid as i64),
            };
            Self::insert_message(&tx, &new_message)?;
            tx.prepare_cached(
                "UPDATE messages SET remote_mailbox = ?2, message_id = ?3, server_folder = folder,
                        server_read = is_read, server_starred = is_starred,
                        in_reply_to = ?4, refs = ?5, reply_to_json = ?6
                 WHERE id = ?1",
            )?
            .execute(params![
                id,
                mailbox,
                message.message_id,
                message.in_reply_to,
                message.references,
                serde_json::to_string(&message.reply_to)?,
            ])?;
            added.push(NewMail {
                id,
                from_name: message.from_name,
                subject: message.subject,
                unread: !message.is_read,
            });
        }

        tx.commit()?;
        Ok(added)
    }

    /// Local changes the server has not been told about.
    pub fn pending(&self, account_id: &str) -> AppResult<Vec<Pending>> {
        let pending = self
            .conn
            .prepare(
                "SELECT m.id, m.remote_mailbox, m.remote_uid, b.uid_validity,
                        COALESCE(m.message_id, ''), m.is_read, m.is_starred, m.folder,
                        m.server_read, m.server_starred, m.server_folder
                 FROM messages m
                 LEFT JOIN mailboxes b
                        ON b.account_id = m.account_id AND b.name = m.remote_mailbox
                 WHERE m.account_id = ?1 AND m.server_folder IS NOT NULL
                   AND (m.is_read != m.server_read OR m.is_starred != m.server_starred
                        OR m.folder != m.server_folder)
                 ORDER BY m.remote_mailbox, m.remote_uid",
            )?
            .query_map([account_id], |row| {
                Ok(Pending {
                    id: row.get(0)?,
                    mailbox: row.get(1)?,
                    uid: row.get(2)?,
                    uid_validity: row.get(3)?,
                    message_id: row.get(4)?,
                    read: row.get(5)?,
                    starred: row.get(6)?,
                    folder: row.get(7)?,
                    server_read: row.get(8)?,
                    server_starred: row.get(9)?,
                    server_folder: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(pending)
    }

    /// Record what was sent, not the current value: a change made while the
    /// push was running stays pending.
    pub fn pushed_flag(&mut self, ids: &[&str], flag: Flag, on: bool) -> AppResult<()> {
        let tx = self.conn.transaction()?;
        {
            let mut update = tx.prepare_cached(match flag {
                Flag::Read => "UPDATE messages SET server_read = ?2 WHERE id = ?1",
                Flag::Starred => "UPDATE messages SET server_starred = ?2 WHERE id = ?1",
            })?;
            for id in ids {
                update.execute(params![id, on as i64])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn pushed_move(&self, id: &str, mailbox: &str, folder: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE messages SET remote_mailbox = ?2, remote_uid = NULL, server_folder = ?3
             WHERE id = ?1",
            params![id, mailbox, folder],
        )?;
        Ok(())
    }

    /// The folder and Message-ID of a moved message still lacking its new number.
    pub fn unlocated(&self, id: &str) -> AppResult<Option<(String, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT remote_mailbox, COALESCE(message_id, '') FROM messages
                 WHERE id = ?1 AND remote_uid IS NULL AND remote_mailbox IS NOT NULL",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?)
    }

    pub fn locate(&self, id: &str, uid: u32, uid_validity: Option<u32>) -> AppResult<()> {
        self.conn.execute(
            "UPDATE messages SET remote_uid = ?2 WHERE id = ?1",
            params![id, uid],
        )?;
        self.conn.execute(
            "UPDATE mailboxes SET uid_validity = COALESCE(uid_validity, ?2)
             WHERE (account_id, name) =
                   (SELECT account_id, remote_mailbox FROM messages WHERE id = ?1)",
            params![id, uid_validity],
        )?;
        Ok(())
    }

    /// The server's name for the Sent folder, if a sync has found one.
    pub fn sent_folder(&self, account_id: &str) -> AppResult<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT name FROM mailboxes WHERE account_id = ?1 AND role = 'sent'",
                [account_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// The user's own folders with their unread counts.
    pub fn custom_folders(&self, account_id: &str) -> AppResult<Vec<FolderInfo>> {
        let mut folders: Vec<FolderInfo> = self
            .conn
            .prepare(
                "SELECT b.name,
                        (SELECT COUNT(*) FROM messages m
                         WHERE m.account_id = b.account_id AND m.folder = 'folder:' || b.name
                           AND m.is_read = 0)
                 FROM mailboxes b WHERE b.account_id = ?1 AND b.role = 'custom'",
            )?
            .query_map([account_id], |row| {
                let name: String = row.get(0)?;
                Ok(FolderInfo {
                    id: format!("folder:{name}"),
                    name: display_name(&name),
                    unread: row.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        folders.sort_by_key(|folder| folder.name.to_lowercase());
        Ok(folders)
    }

    /// Store a copy of a sent message in the local Sent folder.
    pub fn insert_outgoing(
        &mut self,
        account: &Account,
        input: &SendInput,
        message_id: &str,
        thread: Option<&Thread>,
    ) -> AppResult<MessageDetail> {
        let now = Utc::now().timestamp_millis();
        let id = format!("local-{}", uuid::Uuid::new_v4().simple());
        let to = parse_contact_list(&input.to);
        let cc = parse_contact_list(&input.cc);
        let bcc = parse_contact_list(&input.bcc);
        let subject = if input.subject.trim().is_empty() {
            "(No subject)".to_string()
        } else {
            input.subject.trim().to_string()
        };
        let snippet = make_snippet(&input.body);
        let body_html = plain_to_html(&input.body);
        let attachments: Vec<Attachment> = input
            .attachments
            .iter()
            .map(|a| Attachment {
                name: a.name.clone(),
                size: a.size,
                mime: a.mime.clone(),
            })
            .collect();

        let new_message = NewMessage {
            id: &id,
            account_id: &account.id,
            folder: "sent",
            from_name: &account.owner_name,
            from_email: &account.email,
            to: &to,
            cc: &cc,
            bcc: &bcc,
            subject: &subject,
            snippet: &snippet,
            body_html: &body_html,
            body_text: &input.body,
            timestamp: now,
            is_read: true,
            is_starred: false,
            accent: accent_for(&account.email),
            labels: &[],
            attachments: &attachments,
            remote_uid: None,
        };
        Self::insert_message(&self.conn, &new_message)?;
        self.conn.execute(
            "UPDATE messages SET message_id = ?2, in_reply_to = ?3, refs = ?4 WHERE id = ?1",
            params![
                id,
                message_id,
                thread.map_or("", |thread| &thread.parent),
                thread.map_or("", |thread| &thread.references),
            ],
        )?;
        self.get_message(&id)
    }
}

fn account_from_row(row: &Row<'_>) -> rusqlite::Result<Account> {
    Ok(Account {
        id: row.get(0)?,
        label: row.get(1)?,
        owner_name: row.get(2)?,
        email: row.get(3)?,
        username: row.get(4)?,
        imap_host: row.get(5)?,
        imap_port: row.get(6)?,
        smtp_host: row.get(7)?,
        smtp_port: row.get(8)?,
        auth: row.get(9)?,
        created_at: row.get(10)?,
    })
}

fn thread_ids(own: &str, parent: &str, references: &str) -> Vec<String> {
    // Keep the root and recent links even for a very long chain. Ignore
    // synthetic IDs, which can contain arbitrary sender and subject text.
    let mut ids = message_id_list(references);
    if ids.len() > 20 {
        ids.drain(1..ids.len() - 19);
    }
    for header in [parent, own] {
        if header.starts_with("synth:") {
            continue;
        }
        if let Some(id) = message_id_list(header).into_iter().next() {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    ids
}

fn recipient_label(to: &[Contact]) -> String {
    match to.first() {
        Some(contact) if !contact.name.is_empty() => contact.name.clone(),
        Some(contact) => contact.email.clone(),
        None => String::new(),
    }
}

fn summary_from_row(row: &Row<'_>) -> rusqlite::Result<MessageSummary> {
    let label = row.get_ref(15)?.as_str().unwrap_or_default();
    read_summary(row, label.to_owned(), row.get(16)?)
}

fn read_summary(
    row: &Row<'_>,
    recipient_label: String,
    has_attachments: bool,
) -> rusqlite::Result<MessageSummary> {
    let labels_json: String = row.get(10)?;
    Ok(MessageSummary {
        id: row.get(0)?,
        account_id: row.get(1)?,
        thread_ids: thread_ids(
            &row.get::<_, String>(12)?,
            &row.get::<_, String>(13)?,
            &row.get::<_, String>(14)?,
        ),
        folder: row.get(2)?,
        from_name: row.get(3)?,
        from_email: row.get(4)?,
        recipient_label,
        subject: row.get(5)?,
        snippet: row.get(6)?,
        timestamp: row.get(7)?,
        is_read: row.get::<_, i64>(8)? != 0,
        is_starred: row.get::<_, i64>(9)? != 0,
        labels: serde_json::from_str(&labels_json).unwrap_or_default(),
        has_attachments,
        accent: row.get::<_, i64>(11)? as u8,
    })
}

fn parse_contacts_json(json: &str) -> Vec<Contact> {
    serde_json::from_str(json).unwrap_or_default()
}

fn parse_attachments_json(json: &str) -> Vec<Attachment> {
    serde_json::from_str(json).unwrap_or_default()
}

fn add_view_conditions(
    view: &str,
    account_id: &str,
    conditions: &mut Vec<String>,
    values: &mut Vec<Value>,
) -> AppResult<()> {
    conditions.push("m.account_id = ?".to_string());
    values.push(Value::Text(account_id.to_string()));

    if view == "starred" {
        conditions.push("m.is_starred = 1".to_string());
        conditions.push("m.folder NOT IN ('trash', 'junk')".to_string());
    } else if let Some(label) = view.strip_prefix("label:") {
        if label.trim().is_empty() {
            return Err(AppError::Validation("Mailbox label is missing.".into()));
        }
        conditions.push(
            "EXISTS (SELECT 1 FROM message_labels ml
                     WHERE ml.message_rowid = m.rowid AND ml.label = ?)"
                .to_string(),
        );
        values.push(Value::Text(label.to_string()));
        conditions.push("m.folder NOT IN ('trash', 'junk')".to_string());
    } else if VALID_FOLDERS.contains(&view) || view.starts_with("folder:") {
        conditions.push("m.folder = ?".to_string());
        values.push(Value::Text(view.to_string()));
    } else {
        return Err(AppError::Validation(format!(
            "Unknown mailbox view: {view}"
        )));
    }
    Ok(())
}

/// Convert a user query into a safe FTS5 prefix query. Only word characters
/// survive, so FTS operators and column filters cannot be injected.
fn build_fts_query(query: &str) -> Option<String> {
    let tokens: Vec<String> = query
        .split_whitespace()
        .filter_map(|word| {
            let cleaned: String = word
                .chars()
                .filter(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect();
            if cleaned.is_empty() {
                None
            } else {
                // Lowercase so FTS5 keywords such as OR, AND, and NEAR can
                // never be interpreted as query operators.
                Some(format!("{}*", cleaned.to_lowercase()))
            }
        })
        .collect();
    if tokens.is_empty() {
        None
    } else {
        Some(tokens.join(" AND "))
    }
}

pub fn parse_contact_list(raw: &str) -> Vec<Contact> {
    let Ok(parsed) = mailparse::addrparse(raw) else {
        return Vec::new();
    };
    let mut contacts = Vec::new();
    for address in parsed.iter() {
        match address {
            mailparse::MailAddr::Single(info) => push_contact(info, &mut contacts),
            mailparse::MailAddr::Group(group) => {
                for info in &group.addrs {
                    push_contact(info, &mut contacts);
                }
            }
        }
    }
    contacts
}

/// The complete addresses in a field that is still being typed.
pub fn parse_partial_contacts(raw: &str) -> Vec<Contact> {
    let whole = parse_contact_list(raw);
    if !whole.is_empty() {
        return whole;
    }
    raw.split([',', ';']).flat_map(parse_contact_list).collect()
}

fn push_contact(info: &mailparse::SingleInfo, contacts: &mut Vec<Contact>) {
    let email = info.addr.trim().to_string();
    if email.is_empty() || !email.contains('@') {
        return;
    }
    let name = info
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| email.split('@').next().unwrap_or(&email).to_string());
    contacts.push(Contact { name, email });
}

pub fn accent_for(seed: &str) -> u8 {
    let sum: u32 = seed.chars().map(|ch| ch as u32).sum();
    (sum % 6) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: &str = "avery@windhover.example";

    fn account_input() -> AddAccountInput {
        AddAccountInput {
            label: "Test".into(),
            owner_name: "Avery Lane".into(),
            email: ME.into(),
            username: ME.into(),
            password: "not-stored".into(),
            imap_host: "imap.example.test".into(),
            imap_port: 993,
            smtp_host: "smtp.example.test".into(),
            smtp_port: 587,
        }
    }

    fn folder(name: &str, role: &'static str) -> Folder {
        Folder {
            name: name.into(),
            role,
            all_mail: false,
        }
    }

    fn incoming(uid: u32, subject: &str, read: bool, starred: bool) -> IncomingMessage {
        IncomingMessage {
            folder: "inbox".into(),
            remote_uid: uid,
            message_id: format!("<{uid}@example.test>"),
            from_name: "Mira Patel".into(),
            from_email: "mira@halcyonfield.example".into(),
            to: vec![Contact {
                name: "Avery Lane".into(),
                email: ME.into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.into(),
            snippet: format!("{subject} body"),
            body_html: format!("<p>{subject} body</p>"),
            body_text: format!("{subject} body"),
            timestamp: 1_700_000_000_000 + i64::from(uid),
            is_read: read,
            is_starred: starred,
            accent: 1,
            attachments: Vec::new(),
            in_reply_to: String::new(),
            references: String::new(),
            reply_to: Vec::new(),
        }
    }

    /// One account with three Inbox messages: 3 and 2 unread, 1 read and starred.
    fn fixture() -> (Database, String) {
        let mut db = Database::open_in_memory().expect("database");
        let id = db.add_account(&account_input()).expect("account").id;
        db.save_folders(&id, &[folder("INBOX", "inbox")]).unwrap();
        db.insert_remote(
            &id,
            "INBOX",
            vec![
                incoming(1, "Quiet launch plan", true, true),
                incoming(2, "Fieldnotes from the trip", false, false),
                incoming(3, "Invoice 11 or more", false, false),
            ],
        )
        .expect("messages");
        (db, id)
    }

    /// Search ranks in the index before it reads messages. That must give what
    /// sorting every match would, for few matches and for a mailbox full of them.
    #[test]
    fn search_ranking_matches_a_full_sort() {
        let mut db = Database::open_in_memory().unwrap();
        let mut second = account_input();
        second.email = "other@example.test".into();
        second.username = second.email.clone();
        let accounts = [account_input(), second].map(|input| db.add_account(&input).unwrap().id);
        for (index, account) in accounts.iter().enumerate() {
            let first = index as u32 * 10_000;
            let mail = (1..=MAX_SEARCH_READS as u32 + 200)
                .map(|n| {
                    // Repeats make long ties, and the dates are out of order.
                    let mut mail = incoming(first + n, "Harbor notes", true, false);
                    mail.body_text = format!("harbor {}", "lantern ".repeat(n as usize % 4));
                    mail.timestamp = 1_700_000_000_000 + i64::from(n * 7_919 % 10_007);
                    if n % 300 == 0 {
                        mail.subject = "Rare lantern".into();
                    }
                    mail
                })
                .collect();
            db.insert_remote(account, "INBOX", mail).unwrap();
        }
        for account in &accounts {
            for query in ["harbor", "lantern", "rare", "harbor lantern", "missing"] {
                for limit in [1, 80, 200] {
                    let expected: Vec<String> = db
                        .conn
                        .prepare(
                            "SELECT m.id FROM message_fts JOIN messages m ON m.rowid = message_fts.rowid
                             WHERE message_fts MATCH ?1 AND m.account_id = ?2
                             ORDER BY bm25(message_fts, 8.0, 3.0, 2.0, 1.0), m.timestamp DESC, m.rowid
                             LIMIT ?3",
                        )
                        .unwrap()
                        .query_map(
                            params![build_fts_query(query).unwrap(), account, limit],
                            |row| row.get(0),
                        )
                        .unwrap()
                        .collect::<rusqlite::Result<_>>()
                        .unwrap();
                    let found: Vec<String> = db
                        .search_messages(&SearchRequest {
                            account_id: account.clone(),
                            query: query.into(),
                            limit: Some(limit),
                        })
                        .unwrap()
                        .into_iter()
                        .map(|message| message.id)
                        .collect();
                    assert_eq!(found, expected, "{query}, limit {limit}");
                    assert_eq!(found.is_empty(), query == "missing");
                }
            }
        }
        let plan: String = db
            .conn
            .query_row(
                &format!("EXPLAIN QUERY PLAN {ACCOUNT_DATES}"),
                [&accounts[0]],
                |row| row.get("detail"),
            )
            .unwrap();
        assert!(plan.contains("COVERING INDEX"), "{plan}");
    }

    fn message_id(db: &Database, uid: u32) -> String {
        db.conn
            .query_row(
                "SELECT id FROM messages WHERE message_id = ?1",
                [format!("<{uid}@example.test>")],
                |row| row.get(0),
            )
            .expect("stored message")
    }

    fn request(account: &str, view: &str, filter: Option<&str>) -> ListRequest {
        ListRequest {
            account_id: account.into(),
            view: view.into(),
            filter: filter.map(str::to_string),
            limit: Some(100),
            offset: None,
        }
    }

    #[test]
    fn conversation_headers_keep_root_parent_and_own_id_without_synthetic_text() {
        let refs = (0..100)
            .map(|n| format!("<{n}@mail.test>"))
            .collect::<Vec<_>>()
            .join(" ");
        let ids = thread_ids("<own@mail.test>", "<parent@mail.test>", &refs);
        assert_eq!(ids.len(), 22);
        assert_eq!(ids[0], "<0@mail.test>");
        assert_eq!(
            &ids[19..],
            ["<99@mail.test>", "<parent@mail.test>", "<own@mail.test>"]
        );
        assert!(thread_ids("synth:date:<fake@mail.test>", "invalid", "<bad\r\nid>").is_empty());
    }

    #[test]
    fn summaries_keep_only_the_recipient_label_and_attachment_flag() {
        let (mut db, account) = fixture();
        let mut mail = incoming(40, "Postcards", false, false);
        mail.to.push(Contact {
            name: "Second".into(),
            email: "second@example.test".into(),
        });
        mail.attachments.push(Attachment {
            name: "map.pdf".into(),
            mime: "application/pdf".into(),
            size: 0,
        });
        let id = db
            .insert_remote(&account, "INBOX", vec![mail.clone()])
            .unwrap()[0]
            .id
            .clone();
        let listed = db.list_messages(&request(&account, "inbox", None)).unwrap();
        let found = db
            .search_messages(&SearchRequest {
                account_id: account.clone(),
                query: "Postcards".into(),
                limit: None,
            })
            .unwrap();
        let updated = db
            .set_message_state(&SetStateRequest {
                id: id.clone(),
                read: None,
                starred: Some(true),
                folder: None,
            })
            .unwrap();
        let detail = db.get_message(&id).unwrap();
        for row in [&listed[0], &found[0], &updated, &detail.summary] {
            assert_eq!(row.recipient_label, "Avery Lane");
            assert!(row.has_attachments);
            let json = serde_json::to_value(row).unwrap();
            assert!(json.get("to").is_none());
            assert!(json.get("attachments").is_none());
        }
        assert_eq!(detail.to, mail.to);
        assert_eq!(detail.attachments, mail.attachments);
    }

    #[test]
    fn summaries_handle_unnamed_recipients_and_damaged_metadata() {
        let (db, _) = fixture();
        let id = message_id(&db, 1);
        db.conn
            .execute(
                r#"UPDATE messages SET to_json = '[{"name":"","email":"a@x.test"}]' WHERE id = ?1"#,
                [&id],
            )
            .unwrap();
        assert_eq!(db.get_summary(&id).unwrap().recipient_label, "a@x.test");
        db.conn
            .execute(
                "UPDATE messages SET to_json = 'broken', attachments_json = 'broken' WHERE id = ?1",
                [&id],
            )
            .unwrap();
        let row = db.get_summary(&id).unwrap();
        assert!(row.recipient_label.is_empty());
        assert!(!row.has_attachments);
    }

    #[test]
    fn reply_links_survive_listing_search_and_state_changes() {
        let (mut db, account) = fixture();
        let mut reply = incoming(40, "Changed title", false, false);
        reply.in_reply_to = "<1@example.test>".into();
        reply.references = "<root@example.test> <1@example.test>".into();
        let added = db.insert_remote(&account, "INBOX", vec![reply]).unwrap();
        let expected = [
            "<root@example.test>",
            "<1@example.test>",
            "<40@example.test>",
        ];
        let id = &added[0].id;
        assert_eq!(db.get_message(id).unwrap().summary.thread_ids, expected);
        let page = db.list_messages(&request(&account, "inbox", None)).unwrap();
        assert_eq!(page[0].thread_ids, expected);
        let found = db
            .search_messages(&SearchRequest {
                account_id: account,
                query: "Changed".into(),
                limit: None,
            })
            .unwrap();
        assert_eq!(found[0].thread_ids, expected);
        let updated = db
            .set_message_state(&SetStateRequest {
                id: id.clone(),
                read: Some(true),
                starred: None,
                folder: None,
            })
            .unwrap();
        assert_eq!(updated.thread_ids, expected);
    }

    #[test]
    fn a_new_database_holds_no_accounts() {
        let db = Database::open_in_memory().unwrap();
        assert!(db.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn current_mailbox_keeps_its_schema_and_closed_drafts() {
        let (db, _) = fixture();
        db.conn
            .execute(
                "INSERT INTO drafts(message_id, content, is_open) VALUES (?1, '', 0)",
                [message_id(&db, 1)],
            )
            .unwrap();
        let snapshot = || {
            db.conn
                .query_row(
                    "SELECT schema_version, total_changes() FROM pragma_schema_version",
                    [],
                    |row| Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?)),
                )
                .unwrap()
        };
        let before = snapshot();
        db.migrate().unwrap();
        assert_eq!(snapshot(), before);
    }

    #[test]
    fn failed_preview_upgrade_rolls_back_and_can_retry() {
        let (db, _) = fixture();
        db.conn
            .execute_batch(
                "PRAGMA user_version = 0;
                 UPDATE messages SET body_html = '<style></style><p>Updated</p>';
                 UPDATE messages SET body_html = '<style></style>' WHERE rowid = 2;
                 CREATE TRIGGER fail_last BEFORE UPDATE OF snippet ON messages
                 WHEN old.rowid = 3 BEGIN SELECT RAISE(ABORT, 'interrupted'); END;",
            )
            .unwrap();
        let progress = || {
            db.conn
                .query_row(
                    "SELECT user_version,
                            (SELECT count(*) FROM messages WHERE snippet = 'Updated'),
                            (SELECT count(*) FROM message_fts WHERE message_fts MATCH 'updated')
                     FROM pragma_user_version",
                    [],
                    |r| {
                        Ok((
                            r.get::<_, i64>(0)?,
                            r.get::<_, i64>(1)?,
                            r.get::<_, i64>(2)?,
                        ))
                    },
                )
                .unwrap()
        };
        assert!(db.migrate().is_err());
        assert_eq!(progress(), (0, 0, 0));
        db.conn.execute_batch("DROP TRIGGER fail_last").unwrap();
        db.migrate().unwrap();
        assert_eq!(progress(), (1, 2, 2));
    }

    #[test]
    fn previews_holding_css_are_rebuilt_once() {
        let db = Database::open_in_memory().unwrap();
        db.conn
            .execute_batch(
                "INSERT INTO accounts (id, label, owner_name, email, username, imap_host,
                     imap_port, smtp_host, smtp_port, created_at)
                 VALUES ('a', 'A', 'A', 'a@x.test', 'a', 'h', 993, 'h', 587, 0);
                 INSERT INTO messages (id, account_id, folder, from_name, from_email, to_json,
                     cc_json, bcc_json, subject, snippet, body_html, body_text, timestamp,
                     is_read, is_starred, accent)
                 VALUES ('m', 'a', 'inbox', 'S', 's@x.test', '[]', '[]', '[]', 'Hi', 'p {}',
                     '<style>p {}</style><p>Quarterly</p>', 'p {} Quarterly', 0, 0, 0, 0);
                 PRAGMA user_version = 0;",
            )
            .unwrap();
        db.migrate().unwrap();
        let (snippet, hits): (String, i64) = db
            .conn
            .query_row(
                "SELECT snippet, (SELECT COUNT(*) FROM message_fts
                                   WHERE message_fts MATCH 'quarterly') FROM messages",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((snippet.as_str(), hits), ("Quarterly", 1));
    }

    #[test]
    fn opening_an_older_database_migrates_it_and_removes_the_demo_mailbox() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("windhover-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("windhover.db");
        {
            let db = Database::open(&path).unwrap();
            let real = db.add_account(&account_input()).unwrap();
            let demo = db.add_account(&account_input()).unwrap();
            // The obsolete trigger must be repaired before removing the demo account.
            db.conn
                .execute_batch(
                    "DROP TRIGGER messages_ad;
                     CREATE TRIGGER messages_ad AFTER DELETE ON messages BEGIN
                         INSERT INTO message_fts(message_fts, rowid) VALUES ('delete', old.rowid);
                     END;",
                )
                .unwrap();
            // Recreate the earlier schema: no auth_kind, one seeded account.
            db.conn
                .execute("ALTER TABLE accounts DROP COLUMN auth_kind", [])
                .unwrap();
            db.conn
                .execute("UPDATE accounts SET is_demo = 1 WHERE id = ?1", [&demo.id])
                .unwrap();
            let mut db = db;
            db.insert_remote(
                &demo.id,
                "INBOX",
                vec![incoming(1, "Seeded words", false, false)],
            )
            .unwrap();
            db.insert_remote(
                &real.id,
                "INBOX",
                vec![incoming(2, "Real words", false, false)],
            )
            .unwrap();
        }
        let db = Database::open(&path).unwrap();
        let accounts = db.list_accounts().unwrap();
        assert_eq!(accounts.len(), 1);
        assert_eq!(accounts[0].auth, "password");
        let indexed = |word: &str| -> i64 {
            db.conn
                .query_row(
                    "SELECT COUNT(*) FROM message_fts WHERE message_fts MATCH ?1",
                    [word],
                    |row| row.get(0),
                )
                .unwrap()
        };
        assert_eq!(indexed("seeded"), 0);
        assert_eq!(indexed("real"), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn removing_an_account_clears_its_mail_and_search_index() {
        let (db, account) = fixture();
        db.remove_account(&account).unwrap();
        assert!(db.list_accounts().unwrap().is_empty());
        let indexed: i64 = db
            .conn
            .query_row("SELECT COUNT(*) FROM message_fts", [], |row| row.get(0))
            .unwrap();
        assert_eq!(indexed, 0);
    }

    #[test]
    fn inbox_is_newest_first_and_filters_work() {
        let (db, account) = fixture();
        let all = db.list_messages(&request(&account, "inbox", None)).unwrap();
        assert_eq!(all.len(), 3);
        assert_eq!(all[0].id, message_id(&db, 3));
        let unread = db
            .list_messages(&request(&account, "inbox", Some("unread")))
            .unwrap();
        assert_eq!(unread.len(), 2);
        let starred = db
            .list_messages(&request(&account, "starred", None))
            .unwrap();
        assert_eq!(starred.len(), 1);
        let counts = db.counts(&account).unwrap();
        assert_eq!(counts.inbox_unread, 2);
        assert_eq!(counts.starred_total, 1);
    }

    #[test]
    fn full_text_search_returns_ranked_matches_and_ignores_operators() {
        let (db, account) = fixture();
        let search = |query: &str| {
            db.search_messages(&SearchRequest {
                account_id: account.clone(),
                query: query.into(),
                limit: Some(20),
            })
            .unwrap()
        };
        assert_eq!(search("quiet launch")[0].id, message_id(&db, 1));
        assert_eq!(search("fieldnotes").len(), 1);
        // Operators and punctuation are treated as ordinary words.
        let ids = |query: &str| -> Vec<String> {
            search(query)
                .into_iter()
                .map(|message| message.id)
                .collect()
        };
        assert_eq!(ids("\" OR 11 --"), ids("or 11"));
        assert!(search("zzzzznomatch").is_empty());
    }

    #[test]
    fn state_changes_update_counts_and_views() {
        let (db, account) = fixture();
        let change = |uid, read, starred, folder: Option<&str>| {
            db.set_message_state(&SetStateRequest {
                id: message_id(&db, uid),
                read,
                starred,
                folder: folder.map(str::to_string),
            })
        };
        let updated = change(1, None, Some(false), None).unwrap();
        assert!(!updated.is_starred);
        change(2, Some(true), None, None).unwrap();
        assert_eq!(db.counts(&account).unwrap().inbox_unread, 1);
        assert_eq!(
            change(2, None, None, Some("archive")).unwrap().folder,
            "archive"
        );
        let inbox = db.list_messages(&request(&account, "inbox", None)).unwrap();
        assert_eq!(inbox.len(), 2);
        assert!(change(2, None, None, Some("not-a-folder")).is_err());
    }

    #[test]
    fn custom_moves_are_account_scoped_and_recover_if_the_target_disappears() {
        let (mut db, account) = fixture();
        let mut other = account_input();
        other.email = "other@example.test".into();
        let other = db.add_account(&other).unwrap().id;
        let folders = [folder("INBOX", "inbox"), folder("Work/Team A", "custom")];
        db.save_folders(&other, &folders).unwrap();
        let id = message_id(&db, 2);
        let change = |target: &str| SetStateRequest {
            id: id.clone(),
            read: None,
            starred: None,
            folder: Some(target.into()),
        };
        let target = "folder:Work/Team A";
        for invalid in [target, "folder:INBOX", "starred", "drafts", "label:work"] {
            assert!(db.set_message_state(&change(invalid)).is_err());
        }
        assert!(db.save_folders(&account, &folders).unwrap());
        assert!(!db.save_folders(&account, &folders).unwrap());
        db.set_message_state(&change(target)).unwrap();
        assert_eq!(db.custom_folders(&account).unwrap()[0].unread, 1);
        assert_eq!(db.pending(&account).unwrap()[0].folder, target);
        assert!(db.pending(&other).unwrap().is_empty());
        db.set_message_state(&change("inbox")).unwrap();
        assert!(db.pending(&account).unwrap().is_empty());
        db.set_message_state(&change(target)).unwrap();
        assert!(db.save_folders(&account, &folders[..1]).unwrap());
        assert_eq!(db.get_summary(&id).unwrap().folder, "inbox");
        assert!(db.pending(&account).unwrap().is_empty());
    }

    #[test]
    fn mark_view_read_only_touches_that_view() {
        let (db, account) = fixture();
        db.set_message_state(&SetStateRequest {
            id: message_id(&db, 3),
            read: None,
            starred: None,
            folder: Some("junk".into()),
        })
        .unwrap();
        let changed = db
            .mark_view_read(&MarkViewReadRequest {
                account_id: account.clone(),
                view: "inbox".into(),
            })
            .unwrap();
        assert_eq!(changed, 1);
        assert_eq!(db.counts(&account).unwrap().inbox_unread, 0);
        assert_eq!(db.counts(&account).unwrap().junk_unread, 1);
    }

    #[test]
    fn outgoing_mail_is_stored_in_sent() {
        let (mut db, id) = fixture();
        let account = db.get_account(&id).unwrap();
        let detail = db
            .insert_outgoing(
                &account,
                &SendInput {
                    account_id: account.id.clone(),
                    to: "Mira Patel <mira@halcyonfield.example>".into(),
                    cc: String::new(),
                    bcc: String::new(),
                    subject: "A note from the test suite".into(),
                    body: "Hello Mira,\n\nThis is a <plain> message.".into(),
                    attachments: vec![OutgoingAttachment {
                        name: "note.txt".into(),
                        mime: "text/plain".into(),
                        size: 21,
                        data_base64: "SGVsbG8=".into(),
                    }],
                    reply_to_id: None,
                    draft_id: None,
                },
                "<sent@example.test>",
                None,
            )
            .unwrap();
        assert_eq!(detail.summary.folder, "sent");
        assert_eq!(detail.to[0].email, "mira@halcyonfield.example");
        assert!(detail.body_html.contains("&lt;plain&gt;"));
        assert!(detail.summary.has_attachments);
        let sent = db
            .list_messages(&ListRequest {
                account_id: id.clone(),
                view: "sent".into(),
                filter: None,
                limit: None,
                offset: None,
            })
            .unwrap();
        assert_eq!(sent[0].id, detail.summary.id);
        let hits = db
            .search_messages(&SearchRequest {
                account_id: id.clone(),
                query: "plain message".into(),
                limit: None,
            })
            .unwrap();
        assert!(hits.iter().any(|message| message.id == detail.summary.id));
    }

    fn flags(entries: &[(u32, bool, bool)]) -> HashMap<u32, RemoteFlags> {
        entries
            .iter()
            .map(|&(uid, read, starred)| (uid, RemoteFlags { read, starred }))
            .collect()
    }

    #[test]
    fn server_wins_unless_a_local_change_is_pending() {
        let (mut db, account) = fixture();
        let inbox = folder("INBOX", "inbox");
        let starred_locally = message_id(&db, 2);
        db.set_message_state(&SetStateRequest {
            id: starred_locally.clone(),
            read: None,
            starred: Some(true),
            folder: None,
        })
        .unwrap();
        let first = message_id(&db, 1);
        // The server: 1 became unread and unstarred, 2 was read, 3 is gone.
        db.reconcile(
            &account,
            &inbox,
            &flags(&[(1, false, false), (2, true, false)]),
        )
        .unwrap();
        let first = db.get_message(&first).unwrap().summary;
        assert!(!first.is_read && !first.is_starred);
        let second = db.get_message(&starred_locally).unwrap().summary;
        assert!(second.is_read && second.is_starred);
        let inbox_now = db.list_messages(&request(&account, "inbox", None)).unwrap();
        assert_eq!(inbox_now.len(), 2);
        let pending = db.pending(&account).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, starred_locally);
    }

    #[test]
    fn exact_sent_id_wins_over_a_similar_local_message() {
        let (mut db, id) = fixture();
        let account = db.get_account(&id).unwrap();
        let input = SendInput {
            account_id: id.clone(),
            to: "Mira <mira@example.test>".into(),
            cc: String::new(),
            bcc: String::new(),
            subject: "Meeting notes".into(),
            body: "Hello".into(),
            attachments: Vec::new(),
            reply_to_id: None,
            draft_id: None,
        };
        let first = db
            .insert_outgoing(&account, &input, "<first@example.test>", None)
            .unwrap();
        let second = db
            .insert_outgoing(&account, &input, "<second@example.test>", None)
            .unwrap();
        let mut copy = incoming(60, &input.subject, true, false);
        copy.folder = "sent".into();
        copy.message_id = "<second@example.test>".into();
        copy.timestamp = second.summary.timestamp;
        assert!(db
            .insert_remote(&id, "Sent", vec![copy])
            .unwrap()
            .is_empty());
        assert!(db.location(&first.summary.id).unwrap().is_none());
        assert_eq!(
            db.location(&second.summary.id).unwrap().unwrap().uid,
            Some(60)
        );
    }

    #[test]
    fn the_server_copy_of_sent_mail_joins_the_local_one() {
        let (mut db, id) = fixture();
        let account = db.get_account(&id).unwrap();
        for (uid, server_id) in [(50, "<sent-50@x>"), (51, "<rewritten@server>")] {
            let local = db
                .insert_outgoing(
                    &account,
                    &SendInput {
                        account_id: id.clone(),
                        to: "Mira <mira@example.test>".into(),
                        cc: String::new(),
                        bcc: String::new(),
                        subject: format!("Note {uid}"),
                        body: "Hello".into(),
                        attachments: Vec::new(),
                        reply_to_id: None,
                        draft_id: None,
                    },
                    &format!("<sent-{uid}@x>"),
                    None,
                )
                .unwrap()
                .summary;
            let mut copy = incoming(uid, &format!("Note {uid}"), true, false);
            copy.folder = "sent".into();
            copy.message_id = server_id.into();
            copy.timestamp = local.timestamp + 2_000;
            assert!(db
                .insert_remote(&id, "Sent", vec![copy])
                .unwrap()
                .is_empty());
            let stored: u32 = db
                .conn
                .query_row(
                    "SELECT remote_uid FROM messages WHERE id = ?1",
                    [&local.id],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(stored, uid);
        }
        assert!(db.pending(&id).unwrap().is_empty());
    }

    #[test]
    fn a_change_made_during_a_push_stays_pending() {
        let (mut db, account) = fixture();
        let id = message_id(&db, 2);
        for read in [true, false] {
            db.set_message_state(&SetStateRequest {
                id: id.clone(),
                read: Some(read),
                starred: None,
                folder: None,
            })
            .unwrap();
        }
        // The push had already sent "read".
        db.pushed_flag(&[&id], Flag::Read, true).unwrap();
        assert_eq!(db.pending(&account).unwrap().len(), 1);
    }

    #[test]
    fn a_renumbered_folder_is_fetched_again() {
        let (mut db, account) = fixture();
        let inbox = folder("INBOX", "inbox");
        assert_eq!(db.enter_folder(&account, &inbox, Some(7)).unwrap().len(), 3);
        assert_eq!(db.enter_folder(&account, &inbox, Some(7)).unwrap().len(), 3);
        assert!(db
            .enter_folder(&account, &inbox, Some(8))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn mail_from_before_folder_sync_is_upgraded_in_place() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!("windhover-test-{}", uuid::Uuid::new_v4()));
        let path = dir.join("windhover.db");
        let account = {
            let mut db = Database::open(&path).unwrap();
            let account = db.add_account(&account_input()).unwrap().id;
            db.insert_remote(
                &account,
                "INBOX",
                vec![incoming(5, "Old mail", true, false)],
            )
            .unwrap();
            // Recreate the earlier schema, with the message archived locally.
            db.conn
                .execute_batch(
                    "DROP INDEX idx_messages_remote;
                     DROP INDEX idx_messages_message_id;
                     UPDATE messages SET id = 'imap:x:5', folder = 'archive';
                     ALTER TABLE messages DROP COLUMN remote_mailbox;
                     ALTER TABLE messages DROP COLUMN message_id;
                     ALTER TABLE messages DROP COLUMN server_folder;
                     ALTER TABLE messages DROP COLUMN server_read;
                     ALTER TABLE messages DROP COLUMN server_starred;",
                )
                .unwrap();
            account
        };
        let db = Database::open(&path).unwrap();
        let pending = db.pending(&account).unwrap();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].mailbox, "INBOX");
        assert_eq!(pending[0].folder, "archive");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}

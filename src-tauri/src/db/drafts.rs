//! Drafts written in Windhover, and the reply headers that link a conversation.
//!
//! A draft is an ordinary row in `messages`, so it is listed and searched like
//! any other, plus a `drafts` row with exactly what the composer held. Each save
//! raises `revision`; `uploaded` is the revision the server has. The server
//! cannot edit a message, so a new version is stored first and the old copy is
//! then queued in `server_removals`.

use super::*;

/// The headers that place a reply in its conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub parent: String,
    pub references: String,
}

/// A draft version the server does not have yet.
#[derive(Debug)]
pub struct DraftUpload {
    pub id: String,
    pub revision: i64,
    pub message: SendInput,
    pub thread: Option<Thread>,
}

/// A superseded or finished draft to take off the server.
#[derive(Clone, Debug)]
pub struct Removal {
    pub id: i64,
    pub mailbox: String,
    pub uid: Option<u32>,
    pub uid_validity: Option<u32>,
    pub message_id: String,
}

/// Where a message lives on the server.
#[derive(Clone, Debug)]
pub struct Location {
    pub account_id: String,
    pub mailbox: String,
    pub uid: Option<u32>,
    pub uid_validity: Option<u32>,
    pub message_id: String,
}

/// The well-formed `<...>` ids in a header. Anything else is dropped, so text
/// from received mail cannot add headers of its own.
pub fn message_id_list(raw: &str) -> Vec<String> {
    raw.split('<')
        .skip(1)
        .filter_map(|rest| rest.split_once('>'))
        .map(|(id, _)| id)
        .filter(|id| !id.is_empty() && id.len() <= 250)
        .filter(|id| id.chars().all(|ch| ch.is_ascii_graphic()))
        .map(|id| format!("<{id}>"))
        .collect()
}

fn thread_from(parent: &str, in_reply_to: &str, references: &str) -> Option<Thread> {
    let parent = message_id_list(parent).into_iter().next()?;
    let mut chain = message_id_list(references);
    if chain.is_empty() {
        chain = message_id_list(in_reply_to);
    }
    chain.retain(|id| *id != parent);
    // Keep the start of a very long conversation and its latest messages.
    if chain.len() > 20 {
        chain.drain(1..chain.len() - 19);
    }
    chain.push(parent.clone());
    Some(Thread {
        parent,
        references: chain.join(" "),
    })
}

const UNSENT: &str =
    "EXISTS (SELECT 1 FROM drafts d WHERE d.message_id = messages.id AND d.revision > d.uploaded)";

/// Cut a folder's edited drafts loose from the server before its cached mail is
/// dropped, so what was typed survives and is uploaded again.
pub(super) fn keep_unsent(conn: &Connection, account_id: &str, mailbox: &str) -> AppResult<()> {
    conn.execute(
        &format!(
            "UPDATE messages SET remote_mailbox = NULL, remote_uid = NULL, server_folder = NULL
             WHERE account_id = ?1 AND remote_mailbox = ?2 AND {UNSENT}"
        ),
        params![account_id, mailbox],
    )?;
    Ok(())
}

/// The same for one message. Returns false if it holds nothing unsent.
pub(super) fn keep_if_unsent(conn: &Connection, id: &str) -> AppResult<bool> {
    Ok(conn.execute(
        &format!(
            "UPDATE messages SET remote_mailbox = NULL, remote_uid = NULL, server_folder = NULL
             WHERE id = ?1 AND {UNSENT}"
        ),
        [id],
    )? > 0)
}

fn queue_removal(conn: &Connection, id: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO server_removals (account_id, mailbox, uid, uid_validity, message_id)
         SELECT m.account_id, m.remote_mailbox, m.remote_uid, b.uid_validity,
                COALESCE(m.message_id, '')
         FROM messages m
         LEFT JOIN mailboxes b ON b.account_id = m.account_id AND b.name = m.remote_mailbox
         WHERE m.id = ?1 AND m.remote_mailbox IS NOT NULL",
        [id],
    )?;
    Ok(())
}

impl Database {
    /// Store what the composer holds and return the draft's id.
    pub fn save_draft(&mut self, request: &SaveDraftRequest) -> AppResult<String> {
        let account = self.get_account(&request.account_id)?;
        let content = &request.content;
        let to = parse_partial_contacts(&content.to);
        let cc = parse_partial_contacts(&content.cc);
        let bcc = parse_partial_contacts(&content.bcc);
        let subject = match content.subject.trim() {
            "" => "(No subject)",
            subject => subject,
        };
        let snippet = make_snippet(&content.body);
        let body_html = plain_to_html(&content.body);
        let now = Utc::now().timestamp_millis();
        let listed: Option<Vec<Attachment>> = request.attachments.as_ref().map(|files| {
            files
                .iter()
                .map(|file| Attachment {
                    name: file.name.clone(),
                    size: file.size,
                    mime: file.mime.clone(),
                })
                .collect()
        });
        let id = request
            .id
            .clone()
            .unwrap_or_else(|| format!("draft-{}", uuid::Uuid::new_v4().simple()));

        let tx = self.conn.transaction()?;
        let existing: Option<(i64, bool)> = tx
            .query_row(
                "SELECT rowid, folder = 'drafts' OR id IN (SELECT message_id FROM drafts)
                 FROM messages WHERE id = ?1 AND account_id = ?2",
                params![id, account.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        match existing {
            Some((_, false)) => {
                return Err(AppError::Validation("That message is not a draft.".into()))
            }
            Some((rowid, true)) => {
                tx.execute(
                    "UPDATE messages SET to_json = ?2, cc_json = ?3, bcc_json = ?4, subject = ?5,
                            snippet = ?6, body_html = ?7, body_text = ?8, timestamp = ?9,
                            attachments_json = COALESCE(?10, attachments_json)
                     WHERE rowid = ?1",
                    params![
                        rowid,
                        serde_json::to_string(&to)?,
                        serde_json::to_string(&cc)?,
                        serde_json::to_string(&bcc)?,
                        subject,
                        snippet,
                        body_html,
                        content.body,
                        now,
                        listed.as_ref().map(serde_json::to_string).transpose()?,
                    ],
                )?;
                tx.execute(
                    "UPDATE message_fts SET subject = ?2, body_text = ?3 WHERE rowid = ?1",
                    params![rowid, subject, content.body],
                )?;
            }
            None => Self::insert_message(
                &tx,
                &NewMessage {
                    id: &id,
                    account_id: &account.id,
                    folder: "drafts",
                    from_name: &account.owner_name,
                    from_email: &account.email,
                    to: &to,
                    cc: &cc,
                    bcc: &bcc,
                    subject,
                    snippet: &snippet,
                    body_html: &body_html,
                    body_text: &content.body,
                    timestamp: now,
                    is_read: true,
                    is_starred: false,
                    accent: accent_for(&account.email),
                    labels: &[],
                    attachments: listed.as_deref().unwrap_or_default(),
                    remote_uid: None,
                },
            )?,
        }
        let stored = DraftContent {
            attachments: Vec::new(),
            written_here: true,
            ..content.clone()
        };
        tx.execute(
            "INSERT INTO drafts (message_id, content, attachments)
             VALUES (?1, ?2, COALESCE(?3, '[]'))
             ON CONFLICT (message_id) DO UPDATE SET
                content = excluded.content, attachments = COALESCE(?3, attachments),
                revision = revision + 1, is_open = 1",
            params![
                id,
                serde_json::to_string(&stored)?,
                request
                    .attachments
                    .as_ref()
                    .map(serde_json::to_string)
                    .transpose()?,
            ],
        )?;
        tx.commit()?;
        Ok(id)
    }

    fn stored_draft(&self, id: &str) -> AppResult<Option<DraftContent>> {
        let stored: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT content, attachments FROM drafts WHERE message_id = ?1",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((content, attachments)) = stored else {
            return Ok(None);
        };
        let mut content: DraftContent = serde_json::from_str(&content)?;
        content.attachments = serde_json::from_str(&attachments)?;
        Ok(Some(content))
    }

    /// The files of a draft written here; `None` for any other message.
    pub fn draft_files(&self, id: &str) -> AppResult<Option<Vec<OutgoingAttachment>>> {
        Ok(self
            .stored_draft(id)?
            .filter(|draft| draft.attachments_from.is_none())
            .map(|draft| draft.attachments))
    }

    /// Reopen a draft, including one written in another mail app.
    pub fn load_draft(&self, id: &str) -> AppResult<DraftContent> {
        if let Some(content) = self.stored_draft(id)? {
            return Ok(content);
        }
        let detail = self.get_message(id)?;
        if detail.summary.folder != "drafts" {
            return Err(AppError::Validation("That message is not a draft.".into()));
        }
        let list = |contacts: &[Contact]| {
            contacts
                .iter()
                .map(|contact| contact.email.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        };
        Ok(DraftContent {
            to: list(&detail.summary.to),
            cc: list(&detail.cc),
            bcc: list(&detail.bcc),
            subject: match detail.summary.subject.as_str() {
                "(No subject)" => String::new(),
                subject => subject.to_string(),
            },
            body: detail.body_text,
            mode: "new".into(),
            attachments_from: (!detail.attachments.is_empty()).then(|| id.to_string()),
            ..DraftContent::default()
        })
    }

    /// The composer closed: its drafts may now go to the server.
    pub fn close_drafts(&self, account_id: &str) -> AppResult<()> {
        self.conn.execute(
            "UPDATE drafts SET is_open = 0
             WHERE message_id IN (SELECT id FROM messages WHERE account_id = ?1)",
            [account_id],
        )?;
        Ok(())
    }

    /// Forget a draft that was sent or thrown away, here and on the server.
    pub fn discard_draft(&mut self, id: &str) -> AppResult<()> {
        let tx = self.conn.transaction()?;
        let is_draft: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id = ?1
                           AND (folder = 'drafts' OR id IN (SELECT message_id FROM drafts)))",
            [id],
            |row| row.get(0),
        )?;
        if is_draft {
            queue_removal(&tx, id)?;
            tx.execute("DELETE FROM messages WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Drafts whose latest version is only here. One still open in the composer
    /// waits, and so does one whose files have not been added yet.
    pub fn draft_uploads(&self, account_id: &str) -> AppResult<Vec<DraftUpload>> {
        let waiting: Vec<(String, i64)> = self
            .conn
            .prepare(
                "SELECT d.message_id, d.revision FROM drafts d
                 JOIN messages m ON m.id = d.message_id
                 WHERE m.account_id = ?1 AND m.folder = 'drafts'
                   AND d.revision > d.uploaded AND d.is_open = 0",
            )?
            .query_map([account_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let mut uploads = Vec::new();
        for (id, revision) in waiting {
            let Some(draft) = self.stored_draft(&id)? else {
                continue;
            };
            if draft.attachments_from.is_some() {
                continue;
            }
            let reply_to_id = draft.reply_to_id.filter(|_| draft.mode != "forward");
            uploads.push(DraftUpload {
                revision,
                thread: self.thread(reply_to_id.as_deref(), Some(&id))?,
                message: SendInput {
                    account_id: account_id.to_string(),
                    to: draft.to,
                    cc: draft.cc,
                    bcc: draft.bcc,
                    subject: draft.subject,
                    body: draft.body,
                    attachments: draft.attachments,
                    reply_to_id,
                    draft_id: None,
                },
                id,
            });
        }
        Ok(uploads)
    }

    /// The server now holds `revision` under `message_id`. Any earlier copy, or
    /// this one if the draft has gone meanwhile, is queued for removal.
    pub fn draft_uploaded(
        &mut self,
        account_id: &str,
        id: &str,
        revision: i64,
        mailbox: &str,
        message_id: &str,
    ) -> AppResult<()> {
        let tx = self.conn.transaction()?;
        let still_here: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN drafts d ON d.message_id = m.id
                           WHERE m.id = ?1 AND m.folder = 'drafts')",
            [id],
            |row| row.get(0),
        )?;
        if still_here {
            queue_removal(&tx, id)?;
            tx.execute(
                "UPDATE messages SET remote_mailbox = ?2, remote_uid = NULL, message_id = ?3,
                        server_folder = 'drafts', server_read = 1, server_starred = 0
                 WHERE id = ?1",
                params![id, mailbox, message_id],
            )?;
            tx.execute(
                "UPDATE drafts SET uploaded = ?2 WHERE message_id = ?1",
                params![id, revision],
            )?;
        } else {
            tx.execute(
                "INSERT INTO server_removals (account_id, mailbox, message_id) VALUES (?1, ?2, ?3)",
                params![account_id, mailbox, message_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn removals(&self, account_id: &str) -> AppResult<Vec<Removal>> {
        let removals = self
            .conn
            .prepare(
                "SELECT id, mailbox, uid, uid_validity, message_id FROM server_removals
                 WHERE account_id = ?1 ORDER BY mailbox, id",
            )?
            .query_map([account_id], |row| {
                Ok(Removal {
                    id: row.get(0)?,
                    mailbox: row.get(1)?,
                    uid: row.get(2)?,
                    uid_validity: row.get(3)?,
                    message_id: row.get(4)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(removals)
    }

    pub fn removed(&self, removal: i64) -> AppResult<()> {
        self.conn
            .execute("DELETE FROM server_removals WHERE id = ?1", [removal])?;
        Ok(())
    }

    /// Whether anything is waiting to be sent to the server.
    pub fn has_changes(&self, account_id: &str) -> AppResult<bool> {
        Ok(!self.pending(account_id)?.is_empty()
            || !self.removals(account_id)?.is_empty()
            || !self.draft_uploads(account_id)?.is_empty())
    }

    /// Reply headers: from the message being answered or, for a reply drafted in
    /// another app, the ones that draft already carries.
    pub fn thread(
        &self,
        reply_to_id: Option<&str>,
        draft_id: Option<&str>,
    ) -> AppResult<Option<Thread>> {
        let headers = |id: &str| -> AppResult<Option<(String, String, String)>> {
            Ok(self
                .conn
                .query_row(
                    "SELECT COALESCE(message_id, ''), in_reply_to, refs FROM messages
                     WHERE id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?)
        };
        if let Some(id) = reply_to_id {
            return Ok(headers(id)?.and_then(|(own, parent, refs)| {
                // A stand-in id was made up here; nobody else knows it.
                if own.starts_with("synth:") {
                    return None;
                }
                thread_from(&own, &parent, &refs)
            }));
        }
        match draft_id {
            Some(id) => {
                Ok(headers(id)?.and_then(|(_, parent, refs)| thread_from(&parent, "", &refs)))
            }
            None => Ok(None),
        }
    }

    pub fn location(&self, id: &str) -> AppResult<Location> {
        self.conn
            .query_row(
                "SELECT m.account_id, m.remote_mailbox, m.remote_uid, b.uid_validity,
                        COALESCE(m.message_id, '')
                 FROM messages m
                 LEFT JOIN mailboxes b ON b.account_id = m.account_id AND b.name = m.remote_mailbox
                 WHERE m.id = ?1 AND m.remote_mailbox IS NOT NULL",
                [id],
                |row| {
                    Ok(Location {
                        account_id: row.get(0)?,
                        mailbox: row.get(1)?,
                        uid: row.get(2)?,
                        uid_validity: row.get(3)?,
                        message_id: row.get(4)?,
                    })
                },
            )
            .optional()?
            .ok_or_else(|| {
                AppError::Validation(
                    "This message has not been synced with the server yet. Sync, then try again."
                        .into(),
                )
            })
    }
}

#[cfg(test)]
#[path = "drafts_tests.rs"]
mod tests;

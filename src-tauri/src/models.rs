use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Contact {
    pub name: String,
    pub email: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    pub id: String,
    pub label: String,
    pub owner_name: String,
    pub email: String,
    pub username: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
    /// "password" or "microsoft".
    pub auth: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddAccountInput {
    pub label: String,
    pub owner_name: String,
    pub email: String,
    pub username: String,
    pub password: String,
    pub imap_host: String,
    pub imap_port: u16,
    pub smtp_host: String,
    pub smtp_port: u16,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub name: String,
    pub size: u64,
    pub mime: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageSummary {
    pub id: String,
    pub account_id: String,
    /// Bounded message identifiers for linking replies within this account.
    pub thread_ids: Vec<String>,
    pub folder: String,
    pub from_name: String,
    pub from_email: String,
    /// The list only needs the first addressee for mail sent by this account.
    pub recipient_label: String,
    pub subject: String,
    pub snippet: String,
    pub timestamp: i64,
    pub is_read: bool,
    pub is_starred: bool,
    pub labels: Vec<String>,
    pub has_attachments: bool,
    pub accent: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDetail {
    #[serde(flatten)]
    pub summary: MessageSummary,
    pub to: Vec<Contact>,
    pub cc: Vec<Contact>,
    pub bcc: Vec<Contact>,
    pub body_html: String,
    pub body_text: String,
    pub attachments: Vec<Attachment>,
    /// Where the sender wants replies to go, when that is not the From address.
    pub reply_to: Vec<Contact>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListRequest {
    pub account_id: String,
    pub view: String,
    #[serde(default)]
    pub filter: Option<String>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRequest {
    pub account_id: String,
    pub query: String,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetStateRequest {
    pub id: String,
    #[serde(default)]
    pub read: Option<bool>,
    #[serde(default)]
    pub starred: Option<bool>,
    #[serde(default)]
    pub folder: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MarkViewReadRequest {
    pub account_id: String,
    pub view: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingAttachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub data_base64: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SendInput {
    pub account_id: String,
    pub to: String,
    #[serde(default)]
    pub cc: String,
    #[serde(default)]
    pub bcc: String,
    pub subject: String,
    pub body: String,
    #[serde(default)]
    pub attachments: Vec<OutgoingAttachment>,
    /// The message being answered; never set for a forward.
    #[serde(default)]
    pub reply_to_id: Option<String>,
    /// The saved draft this message was written in, removed once it is sent.
    #[serde(default)]
    pub draft_id: Option<String>,
}

/// What the composer holds, as stored for a draft.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DraftContent {
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    /// new, reply, replyAll or forward.
    pub mode: String,
    pub reply_to_id: Option<String>,
    pub reply_to_name: String,
    /// A message whose files still have to be added to this one.
    pub attachments_from: Option<String>,
    pub attachments: Vec<OutgoingAttachment>,
    /// False for a draft written in another app.
    pub written_here: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveDraftRequest {
    #[serde(default)]
    pub id: Option<String>,
    pub account_id: String,
    pub content: DraftContent,
    /// `None` keeps the files already stored, so typing does not resend them.
    #[serde(default)]
    pub attachments: Option<Vec<OutgoingAttachment>>,
}

/// A message that has just arrived.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMail {
    pub id: String,
    pub from_name: String,
    pub subject: String,
    #[serde(skip)]
    pub unread: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub fetched: usize,
    pub new_messages: usize,
    /// True when anything shown in the app may have changed.
    pub changed: bool,
    /// Unread Inbox mail that arrived, except on a mailbox's first sync.
    pub new_inbox: Vec<NewMail>,
    /// Set when some local changes could not be sent to the server yet.
    pub push_error: Option<String>,
    pub synced_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Counts {
    pub inbox_unread: i64,
    pub starred_total: i64,
    pub drafts_total: i64,
    pub junk_unread: i64,
    pub labels_unread: BTreeMap<String, i64>,
}

/// A message produced by an IMAP sync, before it is written to SQLite.
#[derive(Clone, Debug)]
pub struct IncomingMessage {
    pub folder: String,
    pub remote_uid: u32,
    /// The Message-ID header, or a stand-in built from sender, date and subject.
    pub message_id: String,
    pub from_name: String,
    pub from_email: String,
    pub to: Vec<Contact>,
    pub cc: Vec<Contact>,
    pub bcc: Vec<Contact>,
    pub subject: String,
    pub snippet: String,
    pub body_html: String,
    pub body_text: String,
    pub timestamp: i64,
    pub is_read: bool,
    pub is_starred: bool,
    pub accent: u8,
    pub attachments: Vec<Attachment>,
    pub in_reply_to: String,
    pub references: String,
    pub reply_to: Vec<Contact>,
}

/// A folder of the user's own, shown in the sidebar.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderInfo {
    pub id: String,
    pub name: String,
    pub unread: i64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MicrosoftConfig {
    /// True when this build carries its own client ID.
    pub has_built_in_client_id: bool,
    /// Where an administrator approves the app for an organization.
    pub approval_url: String,
}

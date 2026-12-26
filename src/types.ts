export interface Contact {
  name: string;
  email: string;
}

export interface Account {
  id: string;
  label: string;
  ownerName: string;
  email: string;
  username: string;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  auth: "password" | "microsoft";
  createdAt: number;
}

export interface AddAccountInput {
  label: string;
  ownerName: string;
  email: string;
  username: string;
  password: string;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
}

export interface Attachment {
  name: string;
  size: number;
  mime: string;
}

export interface MessageSummary {
  id: string;
  accountId: string;
  threadIds: string[];
  folder: string;
  fromName: string;
  fromEmail: string;
  recipientLabel: string;
  subject: string;
  snippet: string;
  timestamp: number;
  isRead: boolean;
  isStarred: boolean;
  labels: string[];
  hasAttachments: boolean;
  accent: number;
}

export interface MessageDetail extends MessageSummary {
  to: Contact[];
  cc: Contact[];
  bcc: Contact[];
  bodyHtml: string;
  bodyText: string;
  attachments: Attachment[];
  /** Where the sender wants replies to go, when that is not the From address. */
  replyTo: Contact[];
}

export type MailFilter = "all" | "unread" | "starred";

export interface ListRequest {
  accountId: string;
  view: string;
  filter?: MailFilter;
  limit?: number;
  offset?: number;
}

export interface SearchRequest {
  accountId: string;
  query: string;
  limit?: number;
}

export interface SetStateRequest {
  id: string;
  read?: boolean;
  starred?: boolean;
  folder?: string;
}

export interface MarkViewReadRequest {
  accountId: string;
  view: string;
}

export interface OutgoingAttachment {
  name: string;
  mime: string;
  size: number;
  dataBase64: string;
}

export interface SendInput {
  accountId: string;
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
  attachments: OutgoingAttachment[];
  /** The message being answered; never set for a forward. */
  replyToId?: string | null;
  /** The saved draft this was written in, removed once it is sent. */
  draftId?: string | null;
}

export interface DraftContent {
  to: string;
  cc: string;
  bcc: string;
  subject: string;
  body: string;
  mode: ComposeMode;
  replyToId: string | null;
  replyToName: string;
  /** A message whose files still have to be added to this one. */
  attachmentsFrom: string | null;
}

export interface LoadedDraft extends DraftContent {
  attachments: OutgoingAttachment[];
  /** False for a draft written in another app. */
  writtenHere: boolean;
}

export interface SaveDraftRequest {
  id: string | null;
  accountId: string;
  content: DraftContent;
  /** Null keeps the files already stored. */
  attachments: OutgoingAttachment[] | null;
}

export interface NewMail {
  id: string;
  fromName: string;
  subject: string;
}

export interface SyncReport {
  fetched: number;
  newMessages: number;
  /** True when anything shown in the app may have changed. */
  changed: boolean;
  /** Unread Inbox mail that arrived, except on a mailbox's first sync. */
  newInbox: NewMail[];
  /** Set when some local changes could not be sent to the server yet. */
  pushError: string | null;
  syncedAt: number;
}

export interface Counts {
  inboxUnread: number;
  starredTotal: number;
  draftsTotal: number;
  junkUnread: number;
  labelsUnread: Record<string, number>;
}

export interface FolderInfo {
  id: string;
  name: string;
  unread: number;
}

export interface MicrosoftConfig {
  hasBuiltInClientId: boolean;
  /** Where an administrator approves the app for an organization. */
  approvalUrl: string;
}

export type ThemePreference = "light" | "dark" | "system";
export type ResolvedTheme = "light" | "dark";
export type SettingsTab = "accounts" | "appearance" | "shortcuts";
export type ToastKind = "success" | "info" | "error";

export interface ToastMessage {
  id: number;
  kind: ToastKind;
  message: string;
}

export type ComposeMode = "new" | "reply" | "replyAll" | "forward";

export interface ComposeState extends DraftContent {
  /** Different for every composer that is opened. */
  session: number;
  accountId: string;
  attachments: OutgoingAttachment[];
  /** Why the files of `attachmentsFrom` could not be added. */
  attachmentsError: string | null;
  showCcBcc: boolean;
  sending: boolean;
  error: string | null;
}


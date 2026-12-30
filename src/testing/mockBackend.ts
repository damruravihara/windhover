// An in-browser stand-in for the Rust mail engine, used only by the automated
// tests (`vite build --mode e2e`). Releases do not include it.
import fixtureJson from "./fixture.json";
import type {
  Account,
  AddAccountInput,
  Contact,
  Counts,
  FolderInfo,
  ListRequest,
  LoadedDraft,
  MarkViewReadRequest,
  MessageDetail,
  MessageSummary,
  MicrosoftConfig,
  NewMail,
  OutgoingAttachment,
  SaveDraftRequest,
  SearchRequest,
  SendInput,
  SetStateRequest,
  SyncReport,
} from "../types";
import { parseContacts } from "../lib/contacts";

const STORAGE_KEY = "windhover.mock.v1";
const SEED_VERSION = 3;

interface Fixture {
  account: { id: string; label: string; ownerName: string; email: string };
  messages: {
    id: string;
    folder: string;
    from: Contact;
    to: Contact[];
    cc?: Contact[];
    subject: string;
    preview: string;
    body: string;
    ageMinutes: number;
    read: boolean;
    starred: boolean;
    labels?: string[];
    attachments?: MessageDetail["attachments"];
    accent?: number;
  }[];
}

const fixture = fixtureJson as unknown as Fixture;

interface RuntimeMessage {
  id: string;
  threadIds?: string[];
  accountId: string;
  folder: string;
  fromName: string;
  fromEmail: string;
  to: Contact[];
  cc: Contact[];
  bcc: Contact[];
  subject: string;
  snippet: string;
  bodyHtml: string;
  bodyText: string;
  timestamp: number;
  isRead: boolean;
  isStarred: boolean;
  labels: string[];
  attachments: MessageDetail["attachments"];
  accent: number;
  draft?: LoadedDraft;
}

/** What the tests can look at and steer. */
interface TestHooks {
  older: string[][];
  failHistory: boolean;
  sent: SendInput[];
  opened: string[];
  notified: { accountId: string; messages: NewMail[] }[];
  syncs: { accountId: string; inboxOnly: boolean }[];
  syncProblems: Record<string, "connection" | "signin" | "pending" | "interrupted">;
  idleChanges: boolean[];
  holdSync?: Promise<void>;
  /** Holds a full sync after its Inbox is done. */
  holdFolders?: Promise<void>;
  holdMessage?: Promise<void>;
  holdFiles?: Promise<void>;
  incoming: { subject: string; fromName: string }[];
  failFiles: boolean;
  failDrafts: boolean;
  openMessage: (accountId: string, id: string) => void;
}
const hooks: TestHooks = {
  older: [],
  failHistory: false,
  sent: [],
  opened: [],
  notified: [],
  syncs: [],
  syncProblems: {},
  idleChanges: [],
  incoming: [],
  failFiles: false,
  failDrafts: false,
  openMessage: () => {},
};
(window as unknown as { windhoverTest: TestHooks }).windhoverTest = hooks;

export async function setMailboxIdle(idle: boolean): Promise<void> {
  hooks.idleChanges.push(idle);
}

interface RuntimeState {
  version: number;
  accounts: Account[];
  messages: RuntimeMessage[];
}

let state: RuntimeState | null = null;

function stripHtml(html: string): string {
  if (typeof DOMParser === "undefined") {
    return html.replace(/<[^>]*>/g, " ");
  }
  const document = new DOMParser().parseFromString(html, "text/html");
  return (document.body.textContent ?? "").replace(/\s+/g, " ").trim();
}

function plainTextToHtml(text: string): string {
  return text
    .replace(/\r\n/g, "\n")
    .split(/\n{2,}/)
    .map((paragraph) => paragraph.trim())
    .filter(Boolean)
    .map((paragraph) => {
      const escaped = paragraph
        .replace(/&/g, "&amp;")
        .replace(/</g, "&lt;")
        .replace(/>/g, "&gt;")
        .replace(/\n/g, "<br>");
      return `<p>${escaped}</p>`;
    })
    .join("");
}

function freshState(): RuntimeState {
  const now = Date.now();
  const account: Account = {
    id: fixture.account.id,
    label: fixture.account.label,
    ownerName: fixture.account.ownerName,
    email: fixture.account.email,
    username: fixture.account.email,
    imapHost: "imap.example.test",
    imapPort: 993,
    smtpHost: "smtp.example.test",
    smtpPort: 587,
    auth: "password",
    createdAt: now,
  };
  const messages: RuntimeMessage[] = fixture.messages.map((message) => ({
    id: message.id,
    accountId: account.id,
    folder: message.folder,
    fromName: message.from.name,
    fromEmail: message.from.email,
    to: message.to,
    cc: message.cc ?? [],
    bcc: [],
    subject: message.subject,
    snippet: message.preview,
    bodyHtml: message.body,
    bodyText: stripHtml(message.body),
    timestamp: now - message.ageMinutes * 60_000,
    isRead: message.read,
    isStarred: message.starred,
    labels: message.labels ?? [],
    attachments: message.attachments ?? [],
    accent: message.accent ?? 0,
  }));
  return { version: SEED_VERSION, accounts: [account], messages };
}

function loadState(): RuntimeState {
  if (state) {
    return state;
  }
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (raw) {
      const parsed = JSON.parse(raw) as RuntimeState;
      if (parsed.version === SEED_VERSION && Array.isArray(parsed.accounts)) {
        state = parsed;
        return state;
      }
    }
  } catch {
    // A malformed saved state simply resets to the fixture.
  }
  state = freshState();
  persist();
  return state;
}

function persist(): void {
  if (!state) return;
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(state));
  } catch {
    // Private browsing or a full disk must not break an in-memory run.
  }
}

function toSummary(message: RuntimeMessage): MessageSummary {
  const {
    to,
    cc: _cc,
    bcc: _bcc,
    bodyHtml: _bodyHtml,
    bodyText: _bodyText,
    draft: _draft,
    attachments,
    ...summary
  } = message;
  return {
    ...summary,
    recipientLabel: to[0]?.name || to[0]?.email || "",
    threadIds: message.threadIds ?? [`<${message.id}@mail.test>`],
    hasAttachments: attachments.length > 0,
  };
}

function toDetail(message: RuntimeMessage): MessageDetail {
  return {
    ...toSummary(message),
    to: message.to,
    cc: message.cc,
    bcc: message.bcc,
    bodyHtml: message.bodyHtml,
    bodyText: message.bodyText,
    attachments: message.attachments,
    replyTo: [],
  };
}

function viewMatches(message: RuntimeMessage, view: string): boolean {
  if (view === "starred") {
    return message.isStarred && message.folder !== "trash" && message.folder !== "junk";
  }
  if (view.startsWith("label:")) {
    const label = view.slice("label:".length);
    return (
      message.labels.includes(label) &&
      message.folder !== "trash" &&
      message.folder !== "junk"
    );
  }
  return message.folder === view;
}

function filterMatches(message: RuntimeMessage, filter: ListRequest["filter"]): boolean {
  if (filter === "unread") return !message.isRead;
  if (filter === "starred") return message.isStarred;
  return true;
}

function accentFor(seed: string): number {
  let sum = 0;
  for (const character of seed) sum += character.codePointAt(0) ?? 0;
  return sum % 6;
}

export async function listAccounts(): Promise<Account[]> {
  return [...loadState().accounts];
}

export async function listMessages(request: ListRequest): Promise<MessageSummary[]> {
  const current = loadState();
  const offset = request.offset ?? 0;
  const limit = Math.min(Math.max(request.limit ?? 200, 1), 500);
  return current.messages
    .filter((message) => message.accountId === request.accountId)
    .filter((message) => viewMatches(message, request.view))
    .filter((message) => filterMatches(message, request.filter))
    .sort((a, b) => b.timestamp - a.timestamp)
    .slice(offset, offset + limit)
    .map(toSummary);
}

export async function loadOlder(accountId: string, view: string, before?: number): Promise<number | null> {
  if (hooks.failHistory) throw new Error("Could not download older mail. Try again.");
  const current = loadState();
  let timestamp = Math.min(...current.messages.map((message) => message.timestamp));
  for (const subject of hooks.older.shift() ?? []) {
    current.messages.push({
      ...current.messages[0],
      id: crypto.randomUUID(),
      accountId,
      folder: view,
      subject,
      timestamp: --timestamp,
      isRead: false,
      isStarred: false,
    });
  }
  persist();
  return hooks.older.length ? (before ?? 1000) - 1 : null;
}

function normalizeSearch(text: string): string {
  return text
    .toLocaleLowerCase()
    .normalize("NFKD")
    .replace(/[\u0300-\u036f]/g, "");
}

export async function searchMessages(request: SearchRequest): Promise<MessageSummary[]> {
  const current = loadState();
  const terms = request.query
    .split(/\s+/)
    .map((term) => normalizeSearch(term.replace(/[^\p{L}\p{N}_]+/gu, "")))
    .filter(Boolean);
  if (terms.length === 0) return [];
  const limit = Math.min(Math.max(request.limit ?? 60, 1), 200);
  const scored = current.messages
    .filter((message) => message.accountId === request.accountId)
    .map((message) => {
      const subject = normalizeSearch(message.subject);
      const sender = normalizeSearch(`${message.fromName} ${message.fromEmail}`);
      const body = normalizeSearch(`${message.bodyText} ${message.snippet}`);
      const haystack = `${subject} ${sender} ${body} ${message.to.map((c) => `${c.name} ${c.email}`).join(" ")}`;
      if (!terms.every((term) => haystack.includes(term))) return null;
      let score = 0;
      for (const term of terms) {
        if (subject.includes(term)) score += 6;
        if (sender.includes(term)) score += 3;
        if (body.includes(term)) score += 1;
      }
      return { message, score };
    })
    .filter((entry): entry is { message: RuntimeMessage; score: number } => entry !== null)
    .sort((a, b) => b.score - a.score || b.message.timestamp - a.message.timestamp)
    .slice(0, limit);
  return scored.map((entry) => toSummary(entry.message));
}

export async function getMessage(id: string): Promise<MessageDetail> {
  if (hooks.holdMessage) await hooks.holdMessage;
  const message = loadState().messages.find((entry) => entry.id === id);
  if (!message) {
    throw new Error("That message is no longer available.");
  }
  return toDetail(message);
}

export async function setMessageState(request: SetStateRequest): Promise<MessageSummary> {
  const message = loadState().messages.find((entry) => entry.id === request.id);
  if (!message) {
    throw new Error("That message is no longer available.");
  }
  if (request.read !== undefined) message.isRead = request.read;
  if (request.starred !== undefined) message.isStarred = request.starred;
  if (request.folder !== undefined) message.folder = request.folder;
  persist();
  return toSummary(message);
}

export async function markViewRead(request: MarkViewReadRequest): Promise<number> {
  let changed = 0;
  for (const message of loadState().messages) {
    if (
      message.accountId === request.accountId &&
      viewMatches(message, request.view) &&
      !message.isRead
    ) {
      message.isRead = true;
      changed += 1;
    }
  }
  persist();
  return changed;
}

export async function getCounts(accountId: string): Promise<Counts> {
  const current = loadState();
  const messages = current.messages.filter((message) => message.accountId === accountId);
  const labelsUnread: Record<string, number> = {};
  for (const message of messages) {
    if (message.isRead || message.folder === "trash" || message.folder === "junk") continue;
    for (const label of message.labels) {
      labelsUnread[label] = (labelsUnread[label] ?? 0) + 1;
    }
  }
  return {
    inboxUnread: messages.filter((m) => m.folder === "inbox" && !m.isRead).length,
    starredTotal: messages.filter(
      (m) => m.isStarred && m.folder !== "trash" && m.folder !== "junk",
    ).length,
    draftsTotal: messages.filter((m) => m.folder === "drafts").length,
    junkUnread: messages.filter((m) => m.folder === "junk" && !m.isRead).length,
    labelsUnread,
  };
}

export async function listFolders(accountId: string): Promise<FolderInfo[]> {
  // The sample account has one folder of its own.
  if (accountId !== fixture.account.id) return [];
  const unread = loadState().messages.filter(
    (message) => message.accountId === accountId && message.folder === "folder:Projects" && !message.isRead,
  ).length;
  return [{ id: "folder:Projects", name: "Projects", unread }];
}

export async function sendMessage(request: SendInput): Promise<MessageDetail> {
  const current = loadState();
  const account = current.accounts.find((entry) => entry.id === request.accountId);
  if (!account) throw new Error("That account is no longer available.");
  const to = parseContacts(request.to);
  if (to.length === 0) throw new Error("Add at least one valid recipient.");
  if (!request.subject.trim() && !request.body.trim()) {
    throw new Error("Write a subject or a message before sending.");
  }
  const now = Date.now();
  const id = `local-${crypto.randomUUID?.() ?? now}`;
  const parent = current.messages.find((entry) =>
    entry.accountId === account.id && entry.id === request.replyToId);
  const message: RuntimeMessage = {
    id,
    threadIds: [...(parent ? toSummary(parent).threadIds : []), `<${id}@mail.test>`],
    accountId: account.id,
    folder: "sent",
    fromName: account.ownerName,
    fromEmail: account.email,
    to,
    cc: parseContacts(request.cc),
    bcc: parseContacts(request.bcc),
    subject: request.subject.trim() || "(No subject)",
    snippet: request.body.replace(/\s+/g, " ").trim(),
    bodyHtml: plainTextToHtml(request.body),
    bodyText: request.body,
    timestamp: now,
    isRead: true,
    isStarred: false,
    labels: [],
    attachments: request.attachments.map(({ name, size, mime }) => ({ name, size, mime })),
    accent: accentFor(account.email),
  };
  current.messages.push(message);
  if (request.draftId) {
    current.messages = current.messages.filter((entry) => entry.id !== request.draftId);
  }
  hooks.sent.push(request);
  persist();
  return toDetail(message);
}

export async function saveDraft(request: SaveDraftRequest): Promise<string> {
  if (hooks.failDrafts) throw new Error("The disk is full.");
  const current = loadState();
  const account = current.accounts.find((entry) => entry.id === request.accountId);
  if (!account) throw new Error("That account is no longer available.");
  const { content } = request;
  const existing = current.messages.find((entry) => entry.id === request.id);
  const id = existing?.id ?? `draft-${crypto.randomUUID()}`;
  const attachments = request.attachments ?? existing?.draft?.attachments ?? [];
  const row: RuntimeMessage = {
    id,
    accountId: account.id,
    folder: "drafts",
    fromName: account.ownerName,
    fromEmail: account.email,
    to: parseContacts(content.to),
    cc: parseContacts(content.cc),
    bcc: parseContacts(content.bcc),
    subject: content.subject.trim() || "(No subject)",
    snippet: content.body.replace(/\s+/g, " ").trim(),
    bodyHtml: plainTextToHtml(content.body),
    bodyText: content.body,
    timestamp: Date.now(),
    isRead: true,
    isStarred: existing?.isStarred ?? false,
    labels: [],
    attachments: attachments.map(({ name, size, mime }) => ({ name, size, mime })),
    accent: accentFor(account.email),
    draft: { ...content, attachments, writtenHere: true },
  };
  current.messages = [...current.messages.filter((entry) => entry.id !== id), row];
  persist();
  return id;
}

export async function loadDraft(id: string): Promise<LoadedDraft> {
  const message = loadState().messages.find((entry) => entry.id === id);
  if (!message || message.folder !== "drafts") throw new Error("That message is not a draft.");
  return (
    message.draft ?? {
      to: message.to.map((contact) => contact.email).join(", "),
      cc: "",
      bcc: "",
      subject: message.subject,
      body: message.bodyText,
      mode: "new",
      replyToId: null,
      replyToName: "",
      attachmentsFrom: message.attachments.length > 0 ? id : null,
      attachments: [],
      writtenHere: false,
    }
  );
}

export async function closeDrafts(_accountId: string): Promise<void> {}

export async function discardDraft(_accountId: string, id: string): Promise<void> {
  const current = loadState();
  current.messages = current.messages.filter((entry) => entry.id !== id);
  persist();
}

export async function loadInlineImages(id: string, ids: string[]): Promise<Record<string, string>> {
  if (id !== "demo-001" || !ids.includes("logo@demo.test")) return {};
  return { "logo@demo.test": "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAUwAOw==" };
}

export async function loadAttachments(id: string): Promise<OutgoingAttachment[]> {
  await hooks.holdFiles;
  if (hooks.failFiles) throw new Error("The server did not answer in time.");
  const message = loadState().messages.find((entry) => entry.id === id);
  return (message?.attachments ?? []).map((file) => ({ ...file, size: 5, dataBase64: "SGVsbG8=" }));
}

export async function saveAttachment(id: string, index: number): Promise<string> {
  const message = loadState().messages.find((entry) => entry.id === id);
  return message!.attachments[index].name.replace(/(\.[^.]+)$/, " (1)$1");
}

export async function openAttachment(id: string, index: number): Promise<void> {
  hooks.opened.push(`${id}/${index}`);
}

export async function notifyNewMail(accountId: string, messages: NewMail[]): Promise<void> {
  hooks.notified.push({ accountId, messages });
}

export async function onOpenMessage(
  open: (accountId: string, id: string) => void,
): Promise<() => void> {
  hooks.openMessage = open;
  return () => {};
}

export async function syncAccount(
  accountId: string,
  inboxOnly = false,
  onInbox: () => void = () => {},
): Promise<SyncReport> {
  hooks.syncs.push({ accountId, inboxOnly });
  const problem = hooks.syncProblems[accountId];
  if (hooks.holdSync) await hooks.holdSync;
  if (problem === "connection" || problem === "signin") {
    throw { message: "Mailbox unavailable.", needsSignIn: problem === "signin" };
  }
  const current = loadState();
  const newInbox: NewMail[] = hooks.incoming.splice(0).map(({ subject, fromName }) => {
    const id = `new-${crypto.randomUUID()}`;
    current.messages.push({
      ...current.messages[0],
      id,
      accountId,
      folder: "inbox",
      fromName,
      subject,
      timestamp: Date.now(),
      isRead: false,
      isStarred: false,
      labels: [],
      attachments: [],
      draft: undefined,
    });
    return { id, fromName, subject };
  });
  persist();
  if (!inboxOnly) {
    if (newInbox.length > 0) onInbox();
    if (hooks.holdFolders) await hooks.holdFolders;
  }
  if (problem === "interrupted") throw new Error("Download interrupted.");
  return {
    fetched: newInbox.length,
    newMessages: newInbox.length,
    changed: newInbox.length > 0,
    newInbox,
    pushError: problem === "pending" ? "Could not upload changes." : null,
    syncedAt: Date.now(),
  };
}

function createAccount(details: Omit<Account, "id" | "createdAt">): Account {
  const current = loadState();
  const account = { ...details, id: `acct-${current.accounts.length + 1}`, createdAt: Date.now() };
  current.accounts.push(account);
  persist();
  return account;
}

export async function addAccount(request: AddAccountInput): Promise<Account> {
  const { password, ...details } = request;
  if (password === "wrong") throw new Error("The IMAP sign-in was rejected.");
  return createAccount({ ...details, auth: "password" });
}

export async function microsoftConfig(): Promise<MicrosoftConfig> {
  return {
    hasBuiltInClientId: false,
    approvalUrl:
      "https://login.microsoftonline.com/organizations/v2.0/adminconsent?client_id=&scope=openid",
  };
}

export async function signInMicrosoft(clientId: string): Promise<Account> {
  if (clientId.startsWith("99999999")) {
    throw new Error("Your organization has to approve Windhover before you can sign in.");
  }
  return createAccount({
    label: "Outlook",
    ownerName: "Avery Lane",
    email: "avery@outlook.example",
    username: "avery@outlook.example",
    imapHost: "outlook.office365.com",
    imapPort: 993,
    smtpHost: "smtp-mail.outlook.com",
    smtpPort: 587,
    auth: "microsoft",
  });
}

export async function cancelSignIn(): Promise<void> {}

export async function removeAccount(accountId: string): Promise<void> {
  const current = loadState();
  current.accounts = current.accounts.filter((account) => account.id !== accountId);
  current.messages = current.messages.filter((message) => message.accountId !== accountId);
  persist();
}

export async function openExternal(url: string): Promise<void> {
  if (!/^https?:\/\//i.test(url)) {
    throw new Error("Only web links can be opened from a message.");
  }
  window.open(url, "_blank", "noopener,noreferrer");
}


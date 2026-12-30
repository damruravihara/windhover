import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  Account,
  AddAccountInput,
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

export const isDesktop = isTauri();

// The test build (`vite build --mode e2e`) swaps in an in-browser mail engine.
// The condition is a build-time constant, so releases never include it.
const testBuild = import.meta.env.MODE === "e2e";

/** False in a plain web browser, which has no mail engine to talk to. */
export const hasBackend = isDesktop || testBuild;

const desktop = {
  setMailboxIdle(idle: boolean): Promise<void> {
    return invoke("set_mailbox_idle", { idle });
  },

  listAccounts(): Promise<Account[]> {
    return invoke("list_accounts");
  },

  listMessages(request: ListRequest): Promise<MessageSummary[]> {
    return invoke("list_messages", { request });
  },

  loadOlder(accountId: string, view: string, before?: number): Promise<number | null> {
    return invoke("load_older", { accountId, view, before });
  },

  searchMessages(request: SearchRequest): Promise<MessageSummary[]> {
    return invoke("search_messages", { request });
  },

  getMessage(id: string): Promise<MessageDetail> {
    return invoke("get_message", { id });
  },

  setMessageState(request: SetStateRequest): Promise<MessageSummary> {
    return invoke("set_message_state", { request });
  },

  markViewRead(request: MarkViewReadRequest): Promise<number> {
    return invoke("mark_view_read", { request });
  },

  getCounts(accountId: string): Promise<Counts> {
    return invoke("get_counts", { accountId });
  },

  listFolders(accountId: string): Promise<FolderInfo[]> {
    return invoke("list_folders", { accountId });
  },

  addAccount(request: AddAccountInput): Promise<Account> {
    return invoke("add_account", { request });
  },

  microsoftConfig(): Promise<MicrosoftConfig> {
    return invoke("microsoft_config");
  },

  signInMicrosoft(clientId: string): Promise<Account> {
    return invoke("sign_in_microsoft", { clientId });
  },

  cancelSignIn(): Promise<void> {
    return invoke("cancel_sign_in");
  },

  removeAccount(accountId: string): Promise<void> {
    return invoke("remove_account", { accountId });
  },

  /** `onInbox` runs if the Inbox changed and other folders are still syncing. */
  syncAccount(
    accountId: string,
    inboxOnly = false,
    onInbox: () => void = () => {},
  ): Promise<SyncReport> {
    const inboxReady = new Channel<null>(onInbox);
    return invoke("sync_account", { accountId, inboxOnly, inboxReady });
  },

  sendMessage(request: SendInput): Promise<MessageDetail> {
    return invoke("send_message", { request });
  },

  /** Returns the draft's id. */
  saveDraft(request: SaveDraftRequest): Promise<string> {
    return invoke("save_draft", { request });
  },

  loadDraft(id: string): Promise<LoadedDraft> {
    return invoke("load_draft", { id });
  },

  /** The composer closed, so what it saved can go to the server. */
  closeDrafts(accountId: string): Promise<void> {
    return invoke("close_drafts", { accountId });
  },

  discardDraft(accountId: string, id: string): Promise<void> {
    return invoke("discard_draft", { accountId, id });
  },

  loadInlineImages(id: string, ids: string[]): Promise<Record<string, string>> {
    return invoke("load_inline_images", { id, ids });
  },

  loadAttachments(id: string): Promise<OutgoingAttachment[]> {
    return invoke("load_attachments", { id });
  },

  /** Saves to Downloads and returns the file's name there. */
  saveAttachment(id: string, index: number): Promise<string> {
    return invoke("save_attachment", { id, index });
  },

  openAttachment(id: string, index: number): Promise<void> {
    return invoke("open_attachment", { id, index });
  },

  notifyNewMail(accountId: string, messages: NewMail[]): Promise<void> {
    return invoke("notify_new_mail", { accountId, messages });
  },

  /** A notification was clicked. */
  async onOpenMessage(open: (accountId: string, id: string) => void): Promise<() => void> {
    if (!isDesktop) return () => {};
    return listen<[string, string]>("open-message", ({ payload }) => open(...payload));
  },

  openExternal(url: string): Promise<void> {
    return invoke("open_external", { url });
  },
};

export type Backend = typeof desktop;

export const api: Backend = testBuild
  ? await import("../testing/mockBackend")
  : desktop;

export function errorMessage(error: unknown): string {
  if (typeof error === "string") return error;
  if (error instanceof Error) return error.message;
  if (error && typeof error === "object" && "message" in error) {
    return String((error as { message: unknown }).message);
  }
  return "Something went wrong. Please try again.";
}


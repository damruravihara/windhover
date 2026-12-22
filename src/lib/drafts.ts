import type { ComposeState, DraftContent, OutgoingAttachment } from "../types";

export const MAX_FILES = 8;
export const MAX_FILE_BYTES = 10 * 1024 * 1024;
export const MAX_TOTAL_BYTES = 20 * 1024 * 1024;

/** What has been stored of the message in the composer. */
export interface DraftSession {
  session: number;
  /** The saved draft, or the draft from another app that is being edited. */
  id: string | null;
  /** Whether Windhover's own copy exists, not only the server's. */
  stored: boolean;
  text: string;
  files: OutgoingAttachment[];
  /** Saves run one at a time, in order. */
  queue: Promise<void>;
  /** Something was saved since the composer opened. */
  saved: boolean;
  /** Sent, discarded or closed: nothing may be saved any more. */
  done: boolean;
  warned: boolean;
}

export function draftContent(compose: ComposeState): DraftContent {
  const { to, cc, bcc, subject, body, mode, replyToId, replyToName, attachmentsFrom } = compose;
  return { to, cc, bcc, subject, body, mode, replyToId, replyToName, attachmentsFrom };
}

export function draftText(compose: ComposeState): string {
  return JSON.stringify(draftContent(compose));
}

export function startDraft(compose: ComposeState, id: string | null, stored: boolean): DraftSession {
  return {
    session: compose.session,
    id,
    stored,
    text: draftText(compose),
    files: compose.attachments,
    queue: Promise.resolve(),
    saved: false,
    done: false,
    warned: false,
  };
}

export function isUnsaved(draft: DraftSession, compose: ComposeState): boolean {
  return draftText(compose) !== draft.text || compose.attachments !== draft.files;
}

export function isBlank(compose: ComposeState): boolean {
  return (
    compose.attachments.length === 0 &&
    compose.attachmentsFrom === null &&
    [compose.to, compose.cc, compose.bcc, compose.subject, compose.body].every(
      (field) => !field.trim(),
    )
  );
}

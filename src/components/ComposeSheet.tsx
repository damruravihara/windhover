import {
  Paperclip,
  PaperPlaneTilt,
  ShieldCheck,
  Trash,
  X,
} from "@phosphor-icons/react";
import {
  useLayoutEffect,
  useRef,
  type ChangeEvent,
  type KeyboardEvent,
} from "react";
import { MAX_FILE_BYTES, MAX_FILES, MAX_TOTAL_BYTES } from "../lib/drafts";
import { formatBytes } from "../lib/format";
import type {
  Account,
  ComposeState,
  OutgoingAttachment,
} from "../types";
import { GlassLayer } from "./GlassLayer";

interface ComposeSheetProps {
  compose: ComposeState;
  account: Account | null;
  onChange: (patch: Partial<ComposeState>) => void;
  onSend: () => void;
  onClose: () => void;
  onDiscard: () => void;
  onRetryAttachments: () => void;
}

function readAsBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onerror = () => reject(new Error(`Could not read ${file.name}.`));
    reader.onload = () => {
      const result = String(reader.result ?? "");
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.readAsDataURL(file);
  });
}

function composeTitle(mode: ComposeState["mode"]): string {
  switch (mode) {
    case "reply":
      return "Reply";
    case "replyAll":
      return "Reply all";
    case "forward":
      return "Forward";
    default:
      return "New message";
  }
}

export function ComposeSheet({
  compose,
  account,
  onChange,
  onSend,
  onClose,
  onDiscard,
  onRetryAttachments,
}: ComposeSheetProps) {
  const waitingForFiles = compose.attachmentsFrom !== null;
  const fileInputRef = useRef<HTMLInputElement>(null);
  const toRef = useRef<HTMLInputElement>(null);
  const subjectRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLTextAreaElement>(null);

  // Before the next frame, not after it: by then someone may be typing in
  // another field, and their text would end up in this one.
  useLayoutEffect(() => {
    if (compose.mode === "new" && !compose.to.trim()) {
      toRef.current?.focus();
    } else if (compose.mode === "new" && !compose.subject.trim()) {
      subjectRef.current?.focus();
    } else if (compose.mode === "forward" && !compose.to.trim()) {
      toRef.current?.focus();
    } else {
      bodyRef.current?.focus();
    }
    // Write above the quoted message, not below it.
    bodyRef.current?.setSelectionRange(0, 0);
    if (bodyRef.current) bodyRef.current.scrollTop = 0;
    // Focus only when a new draft is opened, not on every keystroke.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [compose.session]);

  const addFiles = async (event: ChangeEvent<HTMLInputElement>) => {
    const files = Array.from(event.target.files ?? []);
    event.target.value = "";
    if (files.length === 0) return;

    if (compose.attachments.length + files.length > MAX_FILES) {
      onChange({ error: `A message can carry up to ${MAX_FILES} attachments.` });
      return;
    }

    const total =
      compose.attachments.reduce((sum, attachment) => sum + attachment.size, 0) +
      files.reduce((sum, file) => sum + file.size, 0);
    if (total > MAX_TOTAL_BYTES) {
      onChange({ error: "Attachments can total up to 20 MB for one message." });
      return;
    }

    const accepted: OutgoingAttachment[] = [];
    try {
      for (const file of files) {
        if (file.size > MAX_FILE_BYTES) {
          onChange({ error: `${file.name} is larger than the 10 MB attachment limit.` });
          return;
        }
        const dataBase64 = await readAsBase64(file);
        accepted.push({
          name: file.name,
          mime: file.type || "application/octet-stream",
          size: file.size,
          dataBase64,
        });
      }
    } catch (error) {
      onChange({ error: error instanceof Error ? error.message : "An attachment could not be read." });
      return;
    }
    onChange({ attachments: [...compose.attachments, ...accepted], error: null });
  };

  const removeAttachment = (index: number) => {
    onChange({
      attachments: compose.attachments.filter((_, itemIndex) => itemIndex !== index),
      error: null,
    });
  };

  const handleComposerKeys = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key === "Enter" && (event.ctrlKey || event.metaKey)) {
      event.preventDefault();
      if (!compose.sending && !waitingForFiles) onSend();
    }
  };

  const replyContext =
    compose.mode !== "new" && compose.replyToName
      ? `${compose.mode === "forward" ? "Forwarding" : "Replying to"} ${compose.replyToName}`
      : `Sending from ${account?.email ?? "your account"}`;

  return (
    <section
      className="compose-sheet"
      role="dialog"
      aria-modal="false"
      aria-label={composeTitle(compose.mode)}
      onKeyDown={handleComposerKeys}
    >
      <GlassLayer />
      <header className="compose-head">
        <div className="compose-head-copy">
          <span className="compose-title">{composeTitle(compose.mode)}</span>
          {compose.replyToName && (
            <span className="compose-reply-context">{replyContext}</span>
          )}
        </div>
        <button
          type="button"
          className="icon-btn"
          onClick={onClose}
          disabled={compose.sending}
          aria-label="Close composer"
          title="Close and keep as a draft (Esc)"
        >
          <X size={17} />
        </button>
      </header>

      <div className="compose-fields">
        <div className="compose-field compose-field-to">
          <label htmlFor="compose-to">To</label>
          <input
            ref={toRef}
            id="compose-to"
            value={compose.to}
            onChange={(event) => onChange({ to: event.target.value, error: null })}
            placeholder="name@example.com"
            autoComplete="off"
            spellCheck={false}
          />
          <button
            type="button"
            className="compose-cc-toggle"
            onClick={() => onChange({ showCcBcc: !compose.showCcBcc })}
          >
            {compose.showCcBcc ? "Hide Cc Bcc" : "Cc Bcc"}
          </button>
        </div>
        {compose.showCcBcc && (
          <>
            <div className="compose-field">
              <label htmlFor="compose-cc">Cc</label>
              <input
                id="compose-cc"
                value={compose.cc}
                onChange={(event) => onChange({ cc: event.target.value, error: null })}
                placeholder="Optional"
                autoComplete="off"
                spellCheck={false}
              />
            </div>
            <div className="compose-field">
              <label htmlFor="compose-bcc">Bcc</label>
              <input
                id="compose-bcc"
                value={compose.bcc}
                onChange={(event) => onChange({ bcc: event.target.value, error: null })}
                placeholder="Optional"
                autoComplete="off"
                spellCheck={false}
              />
            </div>
          </>
        )}
        <div className="compose-field compose-field-subject">
          <label htmlFor="compose-subject">Subject</label>
          <input
            ref={subjectRef}
            id="compose-subject"
            value={compose.subject}
            onChange={(event) => onChange({ subject: event.target.value, error: null })}
            placeholder="What is this about?"
            autoComplete="off"
          />
        </div>
      </div>

      {compose.attachments.length > 0 && (
        <div className="compose-attachments" aria-label="Attachments">
          {compose.attachments.map((attachment, index) => (
            <span className="compose-attachment-chip" key={`${attachment.name}-${index}`}>
              <Paperclip size={13} />
              <span className="compose-attachment-name">{attachment.name}</span>
              <span className="compose-attachment-size">
                {formatBytes(attachment.size)}
              </span>
              <button
                type="button"
                onClick={() => removeAttachment(index)}
                aria-label={`Remove ${attachment.name}`}
              >
                <X size={11} weight="bold" />
              </button>
            </span>
          ))}
        </div>
      )}

      {waitingForFiles && (
        <div
          className="compose-files-status"
          role={compose.attachmentsError ? "alert" : "status"}
        >
          {compose.attachmentsError ? (
            <>
              <span>The original files could not be added. {compose.attachmentsError}</span>
              <button type="button" onClick={onRetryAttachments}>
                Try again
              </button>
              <button
                type="button"
                onClick={() => onChange({ attachmentsFrom: null, attachmentsError: null })}
              >
                Continue without them
              </button>
            </>
          ) : (
            <span>Adding the original files...</span>
          )}
        </div>
      )}

      <div className="compose-body">
        <textarea
          ref={bodyRef}
          id="compose-body"
          value={compose.body}
          onChange={(event) => onChange({ body: event.target.value, error: null })}
          placeholder={
            compose.mode === "forward"
              ? "Add a note before you forward..."
              : compose.mode === "new"
                ? "Write something considered..."
                : "Write a reply..."
          }
          aria-label="Message body"
          spellCheck
        />
      </div>

      {compose.error && (
        <div className="compose-error" role="alert">
          {compose.error}
        </div>
      )}

      <footer className="compose-foot">
        <div className="compose-foot-left">
          <button
            type="button"
            className="icon-btn compose-attach-button"
            onClick={() => fileInputRef.current?.click()}
            aria-label="Attach files"
            title="Attach files (up to 10 MB each)"
            disabled={compose.sending || waitingForFiles}
          >
            <Paperclip size={17} />
          </button>
          <input
            ref={fileInputRef}
            type="file"
            multiple
            className="visually-hidden-file"
            onChange={addFiles}
            tabIndex={-1}
          />
          <span className="compose-transport">
            <ShieldCheck size={14} />
            SMTP over TLS
          </span>
        </div>
        <div className="compose-foot-right">
          <button
            type="button"
            className="icon-btn compose-attach-button"
            onClick={onDiscard}
            aria-label="Discard draft"
            title="Discard draft"
            disabled={compose.sending}
          >
            <Trash size={17} />
          </button>
          <kbd className="compose-send-kbd" title="Send with Ctrl+Enter">
            Ctrl ↵
          </kbd>
          <button
            type="button"
            className="btn-primary compose-send"
            onClick={onSend}
            disabled={compose.sending || waitingForFiles}
          >
            <PaperPlaneTilt size={16} weight="fill" />
            {compose.sending ? "Sending..." : "Send"}
          </button>
        </div>
      </footer>
    </section>
  );
}

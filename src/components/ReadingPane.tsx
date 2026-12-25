import {
  Archive,
  ArrowBendDoubleUpLeft,
  ArrowBendUpLeft,
  ArrowBendUpRight,
  ArrowLeft,
  DownloadSimple,
  Envelope,
  EnvelopeOpen,
  File,
  FileCsv,
  FileDoc,
  FilePdf,
  FolderOpen,
  Image as ImageIcon,
  Leaf,
  PaperPlaneTilt,
  PencilSimple,
  ShieldCheck,
  Star,
  Trash,
} from "@phosphor-icons/react";
import { useMemo, useState, type MouseEvent, type ReactNode } from "react";
import { api, errorMessage } from "../lib/api";
import { contactNames } from "../lib/contacts";
import {
  attachmentKind,
  describeLabels,
  formatBytes,
  formatFullDate,
} from "../lib/format";
import { labelName } from "../lib/folders";
import { sanitizeEmail } from "../lib/sanitize";
import { MailFrame } from "./MailFrame";
import type {
  Account,
  Attachment,
  ComposeMode,
  MessageDetail,
  ToastKind,
} from "../types";
import { Avatar } from "./Avatar";
import { GlassLayer } from "./GlassLayer";

interface ReadingPaneProps {
  loading: boolean;
  detail: MessageDetail | null;
  account: Account | null;
  onReply: (mode: ComposeMode) => void;
  onEditDraft: () => void;
  onBack: () => void;
  onToggleStar: (id: string) => void;
  onToggleRead: (id: string) => void;
  onMove: (id: string, folder: "archive" | "trash") => void;
  onChooseFolder: (id: string) => void;
  onMailto: (email: string) => void;
  onCompose: () => void;
  onToast: (message: string, kind?: ToastKind) => void;
}

const ATTACHMENT_ICONS: Record<ReturnType<typeof attachmentKind>, ReactNode> = {
  pdf: <FilePdf size={20} />,
  sheet: <FileCsv size={20} />,
  doc: <FileDoc size={20} />,
  image: <ImageIcon size={20} />,
  file: <File size={20} />,
};

function ReaderSkeleton() {
  return (
    <>
      <div className="reader-toolbar reader-toolbar-skeleton" aria-hidden="true">
        <GlassLayer />
        <span className="skeleton-block skeleton-tool" />
        <span className="skeleton-block skeleton-tool skeleton-tool-short" />
      </div>
      <div className="reader-scroll" aria-busy="true" aria-label="Opening message">
        <div className="message-paper">
          <span
            className="skeleton-block skeleton-line"
            style={{ width: "24%", height: 18, marginBottom: 20 }}
          />
          <span
            className="skeleton-block skeleton-line"
            style={{ width: "84%", height: 34, marginBottom: 10 }}
          />
          <span
            className="skeleton-block skeleton-line"
            style={{ width: "56%", height: 34, marginBottom: 28 }}
          />
          <div className="skeleton-from">
            <span className="skeleton-block skeleton-avatar" />
            <span className="skeleton-block skeleton-line" style={{ width: 180 }} />
          </div>
          <div className="skeleton-body">
            {[94, 88, 97, 72, 0, 90, 85, 66, 0, 92, 81, 60].map((width, index) =>
              width === 0 ? (
                <span key={index} className="skeleton-gap" />
              ) : (
                <span
                  key={index}
                  className="skeleton-block skeleton-line skeleton-paragraph-line"
                  style={{ width: `${width}%` }}
                />
              ),
            )}
          </div>
        </div>
      </div>
    </>
  );
}

function EmptyReader({ onCompose }: { onCompose: () => void }) {
  return (
    <div className="reader-empty">
      <div className="reader-empty-art" aria-hidden="true">
        <span className="reader-empty-tile">
          <EnvelopeOpen size={36} weight="light" />
        </span>
        <span className="reader-empty-orb">
          <Leaf size={17} weight="regular" />
        </span>
      </div>
      <h2>Your mail, with room to breathe.</h2>
      <p>
        Pick a message from the list to read it here. The controls stay close and
        everything else gets out of the way.
      </p>
      <button type="button" className="btn-secondary" onClick={onCompose}>
        <PaperPlaneTilt size={15} />
        Write a message
      </button>
    </div>
  );
}

export function ReadingPane({ loading, detail, onCompose, ...actions }: ReadingPaneProps) {
  return (
    <main className="reader" aria-label="Message">
      <GlassLayer />
      {detail ? (
        <MessageContent key={detail.id} detail={detail} {...actions} />
      ) : loading ? (
        <ReaderSkeleton />
      ) : (
        <EmptyReader onCompose={onCompose} />
      )}
    </main>
  );
}

type MessageContentProps = Omit<ReadingPaneProps, "loading" | "onCompose" | "detail"> & {
  detail: MessageDetail;
};

function MessageContent({
  detail,
  account,
  onReply,
  onEditDraft,
  onBack,
  onToggleStar,
  onToggleRead,
  onMove,
  onChooseFolder,
  onMailto,
  onToast,
}: MessageContentProps) {
  const [allowImages, setAllowImages] = useState(false);
  const [embedded, setEmbedded] = useState<Map<string, string>>();
  const [loadingImages, setLoadingImages] = useState(false);
  const sanitized = useMemo(
    () => sanitizeEmail(detail.bodyHtml ?? "", allowImages, embedded),
    [detail.bodyHtml, allowImages, embedded],
  );

  const isDraft = detail.folder === "drafts";
  const senderIsMe =
    !!account && detail.fromEmail.toLowerCase() === account.email.toLowerCase();
  const primaryRecipient = senderIsMe ? detail.to[0] : null;

  const handleContentClick = (event: { target: EventTarget | null; preventDefault(): void }) => {
    const target = event.target as HTMLElement;
    const anchor = target.closest("a");
    if (!anchor) return;
    event.preventDefault();
    const href = anchor.getAttribute("href") ?? "";
    if (href.toLowerCase().startsWith("mailto:")) {
      const recipient = decodeURIComponent(href.slice(7).split("?")[0] ?? "");
      if (recipient) onMailto(recipient);
      return;
    }
    if (/^https?:\/\//i.test(href)) {
      api.openExternal(href).catch((error) => onToast(errorMessage(error)));
    }
  };

  return (
    <>
      <div className="reader-toolbar">
        <GlassLayer />
        <div className="toolbar-group">
          <button
            type="button"
            className="icon-btn mobile-back-button"
            onClick={onBack}
            aria-label="Back to message list"
          >
            <ArrowLeft size={19} />
          </button>
          {isDraft ? (
            <button type="button" className="tool-button" onClick={onEditDraft}>
              <PencilSimple size={17} />
              <span>Edit draft</span>
            </button>
          ) : (
            <>
              <button type="button" className="tool-button" aria-label="Reply" onClick={() => onReply("reply")}>
                <ArrowBendUpLeft size={17} />
                <span>Reply</span>
              </button>
              <button
                type="button"
                className="tool-button"
                aria-label="Reply all"
                onClick={() => onReply("replyAll")}
              >
                <ArrowBendDoubleUpLeft size={17} />
                <span>Reply all</span>
              </button>
              <button
                type="button"
                className="tool-button"
                aria-label="Forward"
                onClick={() => onReply("forward")}
              >
                <ArrowBendUpRight size={17} />
                <span>Forward</span>
              </button>
            </>
          )}
        </div>

        <div className="toolbar-group toolbar-right">
          <button
            type="button"
            className={`icon-btn reader-star ${detail.isStarred ? "is-starred" : ""}`}
            onClick={() => onToggleStar(detail.id)}
            aria-label={detail.isStarred ? "Unstar message" : "Star message"}
            aria-pressed={detail.isStarred}
            title={detail.isStarred ? "Unstar" : "Star"}
          >
            <Star size={18} weight={detail.isStarred ? "fill" : "regular"} />
          </button>
          {!isDraft && (
            <button
              type="button"
              className="icon-btn"
              aria-label="Move to folder"
              aria-haspopup="dialog"
              title="Move to folder (M)"
              onClick={() => onChooseFolder(detail.id)}
            >
              <FolderOpen size={18} />
            </button>
          )}
          <button
            type="button"
            className="icon-btn"
            onClick={() => onMove(detail.id, "archive")}
            disabled={detail.folder === "archive"}
            aria-label="Archive message"
            title="Archive (E)"
          >
            <Archive size={18} />
          </button>
          <button
            type="button"
            className="icon-btn"
            onClick={() => onMove(detail.id, "trash")}
            disabled={detail.folder === "trash"}
            aria-label="Move to Trash"
            title="Move to Trash (Delete)"
          >
            <Trash size={18} />
          </button>
          <span className="tool-divider" aria-hidden="true" />
          <button
            type="button"
            className="icon-btn"
            onClick={() => onToggleRead(detail.id)}
            aria-label={detail.isRead ? "Mark as unread" : "Mark as read"}
            title={detail.isRead ? "Mark as unread (U)" : "Mark as read (U)"}
          >
            {detail.isRead ? <Envelope size={18} /> : <EnvelopeOpen size={18} />}
          </button>
        </div>
      </div>

      <div className="reader-scroll">
        <article className="message-paper">
          <header className="message-header">
            <div className="message-labels">
              {detail.labels.map((label) => (
                <span key={label} className="label-chip">
                  {labelName(label)}
                </span>
              ))}
              {(detail.folder === "drafts" || detail.folder === "junk") && (
                <span className="label-chip label-chip-status">
                  {detail.folder === "drafts" ? "Draft" : "Junk"}
                </span>
              )}
            </div>
            <h1>{detail.subject}</h1>
            <div className="message-from">
              <Avatar
                name={detail.fromName || detail.fromEmail}
                tone={detail.accent}
                size={42}
              />
              <div className="from-copy">
                <div className="from-line">
                  <strong>{detail.fromName || detail.fromEmail}</strong>
                  <span className="from-email">&lt;{detail.fromEmail}&gt;</span>
                </div>
                <div className="to-line">
                  to {contactNames(detail.to) || "undisclosed recipients"}
                </div>
              </div>
              <time
                className="message-time"
                dateTime={new Date(detail.timestamp).toISOString()}
                title={new Date(detail.timestamp).toLocaleString()}
              >
                {formatFullDate(detail.timestamp)}
              </time>
            </div>
            {detail.cc.length > 0 && (
              <div className="cc-line">Cc {contactNames(detail.cc)}</div>
            )}
            {detail.labels.length > 0 && (
              <span className="sr-only">Labels: {describeLabels(detail.labels)}</span>
            )}
          </header>

          {sanitized.inlineIds.length > 0 && sanitized.missingInline && (
            <div className="privacy-banner" aria-live="polite">
              <ImageIcon size={18} />
              <span>
                {embedded
                  ? "Some embedded images are missing, unsupported or too large."
                  : "This message includes images stored on your mail server."}
              </span>
              {!embedded && (
                <button
                  type="button"
                  disabled={loadingImages}
                  onClick={async () => {
                    setLoadingImages(true);
                    try {
                      const images = await api.loadInlineImages(detail.id, sanitized.inlineIds);
                      setEmbedded(new Map(Object.entries(images)));
                    } catch {
                      onToast("Could not load embedded images. Check your connection and try again.", "error");
                    } finally {
                      setLoadingImages(false);
                    }
                  }}
                >
                  {loadingImages ? "Loading?" : "Load embedded images"}
                </button>
              )}
            </div>
          )}

          {sanitized.blockedImages > 0 && !allowImages && (
            <div className="privacy-banner">
              <ShieldCheck size={18} />
              <span>
                {sanitized.blockedImages === 1
                  ? "One remote image is blocked to protect your privacy."
                  : `${sanitized.blockedImages} remote images are blocked to protect your privacy.`}
              </span>
              <button type="button" onClick={() => setAllowImages(true)}>
                Show images
              </button>
            </div>
          )}

          {sanitized.designed ? (
            <div className="email-content is-designed">
              <MailFrame html={sanitized.html} onClick={handleContentClick} />
            </div>
          ) : (
            <div
              className="email-content"
              onClick={handleContentClick}
              // Sanitised above: no scripts, forms, styles or remote media.
              dangerouslySetInnerHTML={{ __html: sanitized.html }}
            />
          )}

          {detail.attachments.length > 0 && (
            <section className="attachments" aria-label="Attachments">
              <h2>
                Attachments <span>{detail.attachments.length}</span>
              </h2>
              <div className="attachment-grid">
                {detail.attachments.map((attachment, index) => (
                  <AttachmentCard
                    key={`${attachment.name}-${index}`}
                    attachment={attachment}
                    messageId={detail.id}
                    index={index}
                    onToast={onToast}
                  />
                ))}
              </div>
            </section>
          )}

          <button
            type="button"
            className="reply-dock"
            onClick={() => (isDraft ? onEditDraft() : onReply("reply"))}
          >
            <Avatar
              name={detail.fromName || detail.fromEmail}
              tone={detail.accent}
              size={28}
            />
            <span className="reply-dock-text">
              {isDraft
                ? "Continue writing"
                : `Reply to ${
                    primaryRecipient
                      ? primaryRecipient.name || primaryRecipient.email
                      : detail.fromName || detail.fromEmail
                  }`}
              ...
            </span>
            <span className="reply-dock-action">
              {isDraft ? <PencilSimple size={15} /> : <ArrowBendUpLeft size={15} />}
              {isDraft ? "Edit" : "Reply"}
            </span>
          </button>
        </article>
      </div>
    </>
  );
}

function AttachmentCard({
  attachment,
  messageId,
  index,
  onToast,
}: {
  attachment: Attachment;
  messageId: string;
  index: number;
  onToast: ReadingPaneProps["onToast"];
}) {
  const [busy, setBusy] = useState<"open" | "save" | null>(null);

  const run = async (action: "open" | "save") => {
    setBusy(action);
    try {
      if (action === "open") {
        await api.openAttachment(messageId, index);
      } else {
        onToast(`Saved to Downloads as ${await api.saveAttachment(messageId, index)}.`, "success");
      }
    } catch (error) {
      onToast(errorMessage(error), "error");
    } finally {
      setBusy(null);
    }
  };

  return (
    <div className="attachment-card" aria-busy={busy !== null}>
      <button
        type="button"
        className="attachment-open"
        onClick={() => void run("open")}
        disabled={busy !== null}
        aria-label={`Open ${attachment.name}`}
        title={`Open ${attachment.name}`}
      >
        <span className="attachment-icon" aria-hidden="true">
          {ATTACHMENT_ICONS[attachmentKind(attachment)]}
        </span>
        <span className="attachment-info">
          <span className="attachment-name">{attachment.name}</span>
          <span className="attachment-size">
            {busy === null
              ? (attachment.size ? formatBytes(attachment.size) : "Size unavailable")
              : busy === "open"
                ? "Opening..."
                : "Saving..."}
          </span>
        </span>
      </button>
      <button
        type="button"
        className="icon-btn attachment-save"
        onClick={() => void run("save")}
        disabled={busy !== null}
        aria-label={`Save ${attachment.name}`}
        title="Save to Downloads"
      >
        <DownloadSimple size={17} />
      </button>
    </div>
  );
}


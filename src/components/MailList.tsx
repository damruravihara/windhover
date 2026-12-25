import {
  CaretDown,
  CaretRight,
  Chats,
  CheckCircle,
  Leaf,
  Paperclip,
  PencilLine,
  Star,
  Tray,
} from "@phosphor-icons/react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { SegmentedControl } from "glisse";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, type ReactNode, type RefObject } from "react";
import {
  displaySender,
  formatListTime,
  groupLabel,
  summaryLine,
} from "../lib/format";
import type { ConversationRow, useConversations } from "../lib/conversations";
import { labelName, viewTitle } from "../lib/folders";
import { useLiquidGlass } from "../lib/liquidGlass";
import { useLiquidTabs } from "../lib/liquidTabs";
import type {
  Account,
  MailFilter,
  MessageSummary,
} from "../types";
import { Avatar } from "./Avatar";
import { GlassLayer } from "./GlassLayer";

type VirtualRow =
  | { kind: "group"; key: string; label: string; count: number }
  | { kind: "message"; key: string; item: ConversationRow };

interface MailListProps {
  conversations: ReturnType<typeof useConversations>;
  messages: MessageSummary[];
  listKey: string;
  account: Account | null;
  view: string;
  /** Display name when the view is one of the user's own folders. */
  folderName?: string;
  filter: MailFilter;
  query: string;
  searchTerm: string;
  loading: boolean;
  moreCached: boolean;
  historyEnd: boolean;
  loadingOlder: boolean;
  onLoadMore: () => void;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onToggleStar: (id: string) => void;
  onFilterChange: (filter: MailFilter) => void;
  onMarkAllRead: () => void;
  onClearSearch: () => void;
  onCompose: () => void;
}

const FILTERS: { id: MailFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "unread", label: "Unread" },
  { id: "starred", label: "Starred" },
];

function buildRows(items: ConversationRow[], searching: boolean): VirtualRow[] {
  const rows: VirtualRow[] = [];
  let section: Extract<VirtualRow, { kind: "group" }> | undefined;
  for (const item of items) {
    const latest = item.members?.[0] ?? item.message;
    if (!searching && !item.nested) {
      const label = groupLabel(latest.timestamp);
      if (section?.label !== label) {
        section = { kind: "group", key: `group:${latest.id}`, label, count: 0 };
        rows.push(section);
      }
      section.count += item.members?.length ?? 1;
    }
    rows.push({ kind: "message", key: latest.id, item });
  }
  return rows;
}

function SkeletonRow({ index }: { index: number }) {
  return (
    <div className="mail-row skeleton-row" aria-hidden="true">
      <span className="skeleton-block skeleton-avatar" />
      <span className="skeleton-copy">
        <span
          className="skeleton-block skeleton-line"
          style={{ width: `${38 + (index % 3) * 9}%` }}
        />
        <span
          className="skeleton-block skeleton-line skeleton-line-subject"
          style={{ width: `${68 - (index % 3) * 6}%` }}
        />
        <span
          className="skeleton-block skeleton-line"
          style={{ width: `${82 - (index % 2) * 10}%` }}
        />
      </span>
    </div>
  );
}

function EmptyState({
  searching,
  filter,
  view,
  query,
  onClearSearch,
  onCompose,
}: {
  searching: boolean;
  filter: MailFilter;
  view: string;
  query: string;
  onClearSearch: () => void;
  onCompose: () => void;
}) {
  let icon: ReactNode;
  let title: string;
  let copy: string;
  let action: ReactNode = null;

  if (searching) {
    icon = <Leaf size={28} weight="light" />;
    title = `No matches for "${query.trim()}"`;
    copy = "Search covers downloaded mail. Open a folder and load older mail to search further back.";
    action = (
      <button type="button" className="btn-secondary" onClick={onClearSearch}>
        Clear search
      </button>
    );
  } else if (filter === "unread") {
    icon = <CheckCircle size={30} weight="light" />;
    title = "You are all caught up";
    copy = "There are no unread messages in this view. The rest can wait until you are ready.";
  } else if (filter === "starred") {
    icon = <Star size={30} weight="light" />;
    title = "Nothing starred here";
    copy = "Star a message and it will show up in this filter, ready when you need it.";
  } else {
    icon = view === "inbox" ? <Tray size={30} weight="light" /> : <Leaf size={30} weight="light" />;
    title = view === "inbox" ? "A quiet inbox" : `${viewTitle(view)} is empty`;
    copy =
      view === "inbox"
        ? "Nothing is waiting for you. Enjoy the quiet, or start a new conversation."
        : "There is nothing in this view right now.";
    if (view === "inbox" || view === "sent") {
      action = (
        <button type="button" className="btn-secondary" onClick={onCompose}>
          <PencilLine size={15} />
          Write a message
        </button>
      );
    }
  }

  return (
    <div className="list-empty">
      <span className="list-empty-icon" aria-hidden="true">
        {icon}
      </span>
      <h3>{title}</h3>
      <p>{copy}</p>
      {action}
    </div>
  );
}

export function MailList({
  conversations,
  messages,
  listKey,
  account,
  view,
  folderName,
  filter,
  query,
  searchTerm,
  loading,
  moreCached,
  historyEnd,
  loadingOlder,
  onLoadMore,
  selectedId,
  onSelect,
  onToggleStar,
  onFilterChange,
  onMarkAllRead,
  onClearSearch,
  onCompose,
}: MailListProps) {
  const parentRef = useRef<HTMLDivElement>(null);
  // Rows can reuse their markup while clicks still use the latest mailbox state.
  const actions = useRef({ onSelect, onToggleStar, onToggleGroup: conversations.toggleGroup });
  useLayoutEffect(() => {
    actions.current = { onSelect, onToggleStar, onToggleGroup: conversations.toggleGroup };
  });
  const searching = searchTerm.trim().length > 0;
  const liquidGlass = useLiquidGlass();
  const setFilterTabsRef = useLiquidTabs<HTMLDivElement>(
    searching || liquidGlass ? "hidden" : filter,
    '[aria-pressed="true"]',
  );
  const rows = useMemo(() => buildRows(conversations.rows, searching), [conversations.rows, searching]);

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => parentRef.current,
    estimateSize: (index) => (rows[index]?.kind === "group" ? 40 : 112),
    overscan: 6,
    getItemKey: (index) => rows[index]?.key ?? index,
  });

  const lastSelection = useRef<string | null>(null);
  useEffect(() => {
    if (selectedId === lastSelection.current) return;
    lastSelection.current = selectedId;
    const index = rows.findIndex(
      (row) => row.kind === "message" && row.item.message.id === selectedId,
    );
    if (index >= 0) {
      virtualizer.scrollToIndex(index, { align: "auto" });
    }
  }, [selectedId, rows, virtualizer]);

  const unreadVisible = messages.filter((message) => !message.isRead).length;
  const subline = summaryLine(
    view,
    messages.length,
    unreadVisible,
    searchTerm,
    messages.length,
  );
  const canMarkAllRead = !searching && unreadVisible > 0;
  const canDownload = filter === "all" && view !== "starred" && !view.startsWith("label:");

  return (
    <section className="list-pane" aria-label="Message list">
      <GlassLayer />
      <header className="list-header">
        <div className="list-title-row">
          <h2 className="list-title">{searching ? "Search results" : (folderName ?? viewTitle(view))}</h2>
          {!searching && view !== "drafts" && (
            <button
              type="button"
              className="icon-btn list-header-action conversation-mode"
              aria-label="Group by conversation"
              aria-pressed={conversations.enabled}
              title={conversations.enabled ? "Show individual messages" : "Group by conversation"}
              onClick={conversations.toggleEnabled}
            >
              <Chats size={18} weight={conversations.enabled ? "fill" : "regular"} />
            </button>
          )}
          {!searching && (
            <button
              type="button"
              className="icon-btn list-header-action"
              onClick={onMarkAllRead}
              disabled={!canMarkAllRead}
              aria-label="Mark all as read"
              title="Mark all as read"
            >
              <CheckCircle size={19} />
            </button>
          )}
        </div>
        <div className="list-controls-row">
          <span className="list-count" data-testid="list-count">
            {loading && messages.length === 0 ? "Loading mail..." : subline}
          </span>
          {!searching && liquidGlass && (
            <SegmentedControl
              className="filter-control"
              size="sm"
              aria-label="Filter messages"
              items={FILTERS.map(({ id, label }) => ({ value: id, label }))}
              value={filter}
              onValueChange={(value) => onFilterChange(value as MailFilter)}
            />
          )}
          {!searching && !liquidGlass && (
            <div
              className="segmented"
              role="group"
              aria-label="Filter messages"
              ref={setFilterTabsRef}
            >
              <span className="liquid-tab-indicator" aria-hidden="true" />
              {FILTERS.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  className={filter === entry.id ? "is-active" : ""}
                  aria-pressed={filter === entry.id}
                  data-filter={entry.id}
                  onClick={() => onFilterChange(entry.id)}
                >
                  {entry.label}
                </button>
              ))}
            </div>
          )}
        </div>
      </header>

      <div
        className="mail-scroll"
        ref={parentRef}
        onScroll={({ currentTarget }) => {
          const { scrollTop, scrollHeight, clientHeight } = currentTarget;
          if (moreCached && scrollHeight - scrollTop - clientHeight < 320) onLoadMore();
        }}
      >
        {loading && messages.length === 0 ? (
          <div className="mail-skeleton" aria-label="Loading messages">
            {Array.from({ length: 6 }, (_, index) => (
              <SkeletonRow key={index} index={index} />
            ))}
          </div>
        ) : messages.length === 0 ? (
          <EmptyState
            searching={searching}
            filter={filter}
            view={view}
            query={query}
            onClearSearch={onClearSearch}
            onCompose={onCompose}
          />
        ) : (
          <div
            // Replays the entrance once per view or filter, never on scroll.
            key={listKey}
            className="mail-virtual"
            role="list"
            aria-label="Messages"
            style={{ height: `${virtualizer.getTotalSize()}px` }}
          >
            {virtualizer.getVirtualItems().map((virtualRow) => {
              const row = rows[virtualRow.index];
              if (!row) return null;

              return (
                <div
                  key={row.key}
                  data-index={virtualRow.index}
                  ref={virtualizer.measureElement}
                  className="virtual-row"
                  style={{ transform: `translateY(${virtualRow.start}px)` }}
                >
                  {row.kind === "group" ? (
                    <div className="group-row" role="presentation">
                      <span>{row.label}</span>
                      <span className="group-count">{row.count}</span>
                      <span className="group-rule" />
                    </div>
                  ) : (
                    <MessageRow
                      {...row.item}
                      time={formatListTime(row.item.message.timestamp)}
                      actions={actions}
                      account={account}
                      selected={row.item.message.id === selectedId}
                    />
                  )}
                </div>
              );
            })}
          </div>
        )}
        {!loading && !searching && (moreCached || canDownload) && (
          <div className="mail-history" role="status">
            {historyEnd && !moreCached ? (
              "No older mail"
            ) : (
              <button type="button" className="btn-secondary" disabled={loadingOlder} onClick={onLoadMore}>
                {loadingOlder ? "Loading older mail..." : moreCached ? "Show more" : "Load older mail"}
              </button>
            )}
          </div>
        )}
      </div>
    </section>
  );
}

type RowActions = Pick<MailListProps, "onSelect" | "onToggleStar"> & {
  onToggleGroup: MailListProps["conversations"]["toggleGroup"];
};

const MessageRow = memo(function MessageRow({
  message,
  members,
  expanded,
  nested,
  account,
  selected,
  actions,
  time,
}: ConversationRow & {
  account: Account | null;
  selected: boolean;
  actions: RefObject<RowActions>;
  time: string;
}) {
  const unread = members?.filter((entry) => !entry.isRead).length ?? 0;
  const sender = displaySender(message, account);
  const senderKind =
    message.folder === "drafts"
      ? "Draft"
      : account && message.fromEmail.toLowerCase() === account.email.toLowerCase()
        ? "To"
        : "";

  return (
    <div
      className={`mail-row ${selected ? "is-selected" : ""} ${
        message.isRead ? "" : "is-unread"
      }`}
      role="listitem"
      data-message-id={message.id}
      data-nested={nested}
    >
      {members && (
        <button
          type="button"
          className="conversation-toggle"
          aria-expanded={expanded}
          aria-label={`${expanded ? "Collapse" : "Expand"} conversation, ${members.length} messages, ${unread} unread`}
          title={`${members.length} messages · ${unread} unread`}
          data-unread={unread > 0}
          onClick={() => actions.current.onToggleGroup(members)}
        >
          {expanded ? <CaretDown size={12} /> : <CaretRight size={12} />}
          {members.length}
        </button>
      )}
      <button
        type="button"
        className="mail-open"
        onClick={() => actions.current.onSelect(message.id)}
        aria-label={`${message.isRead ? "" : "Unread. "}${sender}. ${message.subject}`}
        aria-current={selected ? "true" : undefined}
      >
        <Avatar name={sender} tone={message.accent} size={36} />
        <span className="mail-copy">
          <span className="mail-top">
            {!message.isRead && <span className="unread-dot" aria-hidden="true" />}
            <span className="mail-sender">
              {senderKind && <span className="mail-kind">{senderKind}</span>}
              {sender}
            </span>
            <time className="mail-time" dateTime={new Date(message.timestamp).toISOString()}>
              {time}
            </time>
          </span>
          <span className="mail-subject">
            <span className="subject-text">{message.subject}</span>
            {message.hasAttachments && (
              <Paperclip size={13} weight="bold" aria-label="Has attachments" />
            )}
          </span>
          <span className="mail-snippet">{message.snippet}</span>
          <span className="mail-foot">
            {message.isStarred && (
              <span className="mail-foot-star" aria-label="Starred">
                <Star size={12} weight="fill" />
              </span>
            )}
            {message.labels.slice(0, 2).map((label) => (
              <span key={label} className="label-chip">
                {labelName(label)}
              </span>
            ))}
            {message.hasAttachments && (
              <span className="mail-foot-meta">
                {message.labels.length === 0 ? "Attachment" : ""}
              </span>
            )}
          </span>
        </span>
      </button>
      <button
        type="button"
        className={`star-btn ${message.isStarred ? "is-starred" : ""}`}
        onClick={() => actions.current.onToggleStar(message.id)}
        aria-label={message.isStarred ? "Unstar message" : "Star message"}
        aria-pressed={message.isStarred}
        title={message.isStarred ? "Unstar" : "Star"}
      >
        <Star size={17} weight={message.isStarred ? "fill" : "regular"} />
      </button>
    </div>
  );
});

import {
  ArrowsClockwise,
  CheckCircle,
  Command,
  GearSix,
  MagnifyingGlass,
  Moon,
  Palette,
  PencilLine,
  Star,
  Sun,
  Tray,
  X,
} from "@phosphor-icons/react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api, errorMessage } from "../lib/api";
import { displaySender, formatListTime } from "../lib/format";
import { getTheme, nextThemeId, type ThemeId } from "../lib/themes";
import type {
  Account,
  MessageSummary,
  ResolvedTheme,
  SettingsTab,
} from "../types";
import { Avatar } from "./Avatar";
import { GlassLayer } from "./GlassLayer";

interface PaletteAction {
  id: string;
  label: string;
  detail: string;
  hint?: string;
  icon: ReactNode;
  run: () => void;
}

type PaletteItem =
  | { kind: "action"; key: string; action: PaletteAction }
  | { kind: "message"; key: string; message: MessageSummary };

interface CommandPaletteProps {
  account: Account | null;
  resolvedTheme: ResolvedTheme;
  themeId: ThemeId;
  onClose: () => void;
  onCompose: () => void;
  onOpenSettings: (tab: SettingsTab) => void;
  onToggleTheme: () => void;
  onCycleTheme: () => void;
  onSync: () => void;
  onMarkAllRead: () => void;
  onNavigate: (view: string) => void;
  onOpenMessage: (message: MessageSummary) => void;
}

export function CommandPalette({
  account,
  resolvedTheme,
  themeId,
  onClose,
  onCompose,
  onOpenSettings,
  onToggleTheme,
  onCycleTheme,
  onSync,
  onMarkAllRead,
  onNavigate,
  onOpenMessage,
}: CommandPaletteProps) {
  const [query, setQuery] = useState("");
  const [results, setResults] = useState<MessageSummary[]>([]);
  const [loading, setLoading] = useState(false);
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const bodyRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const frame = window.requestAnimationFrame(() => inputRef.current?.focus());
    return () => window.cancelAnimationFrame(frame);
  }, []);

  const actions = useMemo<PaletteAction[]>(
    () => [
      {
        id: "compose",
        label: "Write a new message",
        detail: "Open a blank composer",
        hint: "C",
        icon: <PencilLine size={18} />,
        run: onCompose,
      },
      {
        id: "inbox",
        label: "Go to Inbox",
        detail: "Jump to your primary mailbox",
        icon: <Tray size={18} />,
        run: () => onNavigate("inbox"),
      },
      {
        id: "starred",
        label: "Go to Starred",
        detail: "Open the messages you saved",
        icon: <Star size={18} />,
        run: () => onNavigate("starred"),
      },
      {
        id: "sync",
        label: "Sync mail now",
        detail: "Send changes and fetch every folder",
        icon: <ArrowsClockwise size={18} />,
        run: onSync,
      },
      {
        id: "theme",
        label:
          resolvedTheme === "dark" ? "Switch to light appearance" : "Switch to dark appearance",
        detail: "Change the reading theme",
        icon: resolvedTheme === "dark" ? <Sun size={18} /> : <Moon size={18} />,
        run: onToggleTheme,
      },
      {
        id: "markall",
        label: "Mark this view as read",
        detail: "Clear the unread count where you are now",
        icon: <CheckCircle size={18} />,
        run: onMarkAllRead,
      },
      {
        id: "color-theme",
        label: "Cycle color theme",
        detail: `Currently ${getTheme(themeId).name}; switch to ${getTheme(nextThemeId(themeId)).name}`,
        icon: <Palette size={18} />,
        run: onCycleTheme,
      },
      {
        id: "settings",
        label: "Open settings",
        detail: "Accounts, appearance, and shortcuts",
        icon: <GearSix size={18} />,
        run: () => onOpenSettings("accounts"),
      },
      {
        id: "shortcuts",
        label: "View keyboard shortcuts",
        detail: "Work without reaching for the mouse",
        hint: "?",
        icon: <Command size={18} />,
        run: () => onOpenSettings("shortcuts"),
      },
    ],
    [
      onCompose,
      onMarkAllRead,
      onNavigate,
      onOpenSettings,
      onCycleTheme,
      onSync,
      onToggleTheme,
      resolvedTheme,
      themeId,
    ],
  );

  useEffect(() => {
    const trimmed = query.trim();
    setActiveIndex(0);
    if (!trimmed || !account) {
      setResults([]);
      setLoading(false);
      return;
    }
    let cancelled = false;
    setLoading(true);
    const timer = window.setTimeout(async () => {
      try {
        const matches = await api.searchMessages({
          accountId: account.id,
          query: trimmed,
          limit: 7,
        });
        if (!cancelled) {
          setResults(matches);
          setLoading(false);
        }
      } catch (error) {
        if (!cancelled) {
          setResults([]);
          setLoading(false);
          void errorMessage(error);
        }
      }
    }, 160);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [account, query]);

  const normalizedQuery = query.trim().toLowerCase();
  const matchingActions = useMemo(() => {
    if (!normalizedQuery) return actions;
    const terms = normalizedQuery.split(/\s+/).filter(Boolean);
    return actions.filter((action) => {
      const haystack = `${action.label} ${action.detail}`.toLowerCase();
      return terms.every((term) => haystack.includes(term));
    });
  }, [actions, normalizedQuery]);

  const items = useMemo<PaletteItem[]>(
    () => [
      ...matchingActions.map(
        (action): PaletteItem => ({ kind: "action", key: action.id, action }),
      ),
      ...results.map(
        (message): PaletteItem => ({ kind: "message", key: message.id, message }),
      ),
    ],
    [matchingActions, results],
  );

  useEffect(() => {
    if (activeIndex >= items.length) {
      setActiveIndex(Math.max(0, items.length - 1));
    }
  }, [activeIndex, items.length]);

  useEffect(() => {
    const active = bodyRef.current?.querySelector<HTMLElement>(
      `[data-palette-index="${activeIndex}"]`,
    );
    active?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, items.length]);

  const activate = (item: PaletteItem | undefined) => {
    if (!item) return;
    onClose();
    if (item.kind === "action") {
      item.action.run();
    } else {
      onOpenMessage(item.message);
    }
  };

  let runningIndex = -1;

  return (
    <div
      className="overlay overlay-top"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <section
        className="palette"
        role="dialog"
        aria-modal="true"
        aria-label="Command palette"
      >
        <GlassLayer />
        <div className="palette-input-row">
          <MagnifyingGlass size={19} />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                if (items.length > 0) {
                  setActiveIndex((index) => (index + 1) % items.length);
                }
              } else if (event.key === "ArrowUp") {
                event.preventDefault();
                if (items.length > 0) {
                  setActiveIndex((index) => (index - 1 + items.length) % items.length);
                }
              } else if (event.key === "Enter") {
                event.preventDefault();
                activate(items[activeIndex]);
              } else if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                onClose();
              }
            }}
            placeholder="Search mail or run a command..."
            aria-label="Search mail or run a command"
            autoComplete="off"
            spellCheck={false}
          />
          {query ? (
            <button
              type="button"
              className="palette-clear"
              onClick={() => {
                setQuery("");
                inputRef.current?.focus();
              }}
              aria-label="Clear palette search"
            >
              <X size={14} />
            </button>
          ) : (
            <kbd>Ctrl K</kbd>
          )}
        </div>

        <div className="palette-body" ref={bodyRef}>
          {matchingActions.length > 0 && (
            <div className="palette-section">
              <div className="palette-section-label">Actions</div>
              {matchingActions.map((action) => {
                runningIndex += 1;
                const index = runningIndex;
                const active = index === activeIndex;
                return (
                  <button
                    key={action.id}
                    type="button"
                    data-palette-index={index}
                    className={`palette-item ${active ? "is-active" : ""}`}
                    onMouseMove={() => setActiveIndex(index)}
                    onClick={() => activate(items[index])}
                  >
                    <span className="pi-icon" aria-hidden="true">
                      {action.icon}
                    </span>
                    <span className="pi-copy">
                      <span className="pi-title">{action.label}</span>
                      <span className="pi-sub">{action.detail}</span>
                    </span>
                    {action.hint && <kbd>{action.hint}</kbd>}
                  </button>
                );
              })}
            </div>
          )}

          {results.length > 0 && (
            <div className="palette-section">
              <div className="palette-section-label">Messages</div>
              {results.map((message) => {
                runningIndex += 1;
                const index = runningIndex;
                const active = index === activeIndex;
                const sender = displaySender(message, account);
                return (
                  <button
                    key={message.id}
                    type="button"
                    data-message-id={message.id}
                    data-palette-index={index}
                    className={`palette-item ${active ? "is-active" : ""}`}
                    onMouseMove={() => setActiveIndex(index)}
                    onClick={() => activate(items[index])}
                  >
                    <Avatar name={sender} tone={message.accent} size={30} />
                    <span className="pi-copy">
                      <span className="pi-title">
                        {sender}{" "}
                        <span className="pi-title-subject">{message.subject}</span>
                      </span>
                      <span className="pi-sub">{message.snippet}</span>
                    </span>
                    <span className="pi-hint">{formatListTime(message.timestamp)}</span>
                  </button>
                );
              })}
            </div>
          )}

          {loading && results.length === 0 && matchingActions.length === 0 && (
            <div className="palette-empty">Searching your local index...</div>
          )}
          {!loading && items.length === 0 && (
            <div className="palette-empty">
              <strong>No matches for "{query.trim()}"</strong>
              <span>Try a sender's name, a subject, or a shorter word.</span>
            </div>
          )}
        </div>

        <div className="palette-foot">
          <span>
            <kbd>↑</kbd>
            <kbd>↓</kbd> navigate
          </span>
          <span>
            <kbd>↵</kbd> open
          </span>
          <span>
            <kbd>Esc</kbd> close
          </span>
        </div>
      </section>
    </div>
  );
}

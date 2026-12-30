import { lazy, Suspense, useEffect, useLayoutEffect, useRef, useState } from "react";
import { useConversations } from "./lib/conversations";
import { watchMailboxActivity } from "./lib/mailboxActivity";
import { useMailboxSync } from "./lib/useMailboxSync";
import { viewTitle } from "./lib/folders";
import { api, errorMessage, hasBackend } from "./lib/api";
import { LiquidGlassContext } from "./lib/liquidGlass";
import { formatContactList } from "./lib/contacts";
import {
  draftContent,
  draftText,
  isBlank,
  isUnsaved,
  MAX_FILES,
  MAX_TOTAL_BYTES,
  startDraft,
  type DraftSession,
} from "./lib/drafts";
import { forwardedBody, messageText, quotedReply } from "./lib/text";
import {
  applyThemeTokens,
  DEFAULT_THEME_ID,
  isThemeId,
  nextThemeId,
  THEME_CATALOG_VERSION,
  THEME_STORAGE_KEY as COLOR_THEME_STORAGE_KEY,
  THEME_VERSION_STORAGE_KEY,
  type ThemeId,
} from "./lib/themes";
import { performWindowAction } from "./lib/window";
import type {
  Account,
  ComposeMode,
  ComposeState,
  Contact,
  Counts,
  FolderInfo,
  MailFilter,
  MessageDetail,
  MessageSummary,
  ResolvedTheme,
  SettingsTab,
  ThemePreference,
  ToastKind,
  ToastMessage,
} from "./types";

type Screen = typeof import("./components/MailWorkspace") | typeof import("./components/SignInScreen");

const SignInToasts = lazy(() =>
  import("./components/Toasts").then((module) => ({ default: module.Toasts })),
);
const ComposeSheet = lazy(() =>
  import("./components/ComposeSheet").then((module) => ({ default: module.ComposeSheet })),
);
const MoveDialog = lazy(() =>
  import("./components/MoveDialog").then((module) => ({ default: module.MoveDialog })),
);
const CommandPalette = lazy(() =>
  import("./components/CommandPalette").then((module) => ({ default: module.CommandPalette })),
);
const SettingsSheet = lazy(() =>
  import("./components/SettingsSheet").then((module) => ({ default: module.SettingsSheet })),
);

const SYNC_STORAGE_PREFIX = "windhover.lastSync.";
const THEME_STORAGE_KEY = "windhover.theme";

const AUTOSAVE_MS = 800;
const LIST_PAGE = 200;

let composeSessions = 0;

function blankCompose(accountId: string): ComposeState {
  composeSessions += 1;
  return {
    session: composeSessions,
    accountId,
    mode: "new",
    replyToId: null,
    replyToName: "",
    to: "",
    cc: "",
    bcc: "",
    subject: "",
    body: "",
    attachments: [],
    attachmentsFrom: null,
    attachmentsError: null,
    showCcBcc: false,
    sending: false,
    error: null,
  };
}

function readLastSynced(accountId: string): number | null {
  try {
    const raw = window.localStorage.getItem(`${SYNC_STORAGE_PREFIX}${accountId}`);
    const value = raw ? Number(raw) : NaN;
    return Number.isFinite(value) && value > 0 ? value : null;
  } catch {
    return null;
  }
}

function storeLastSynced(accountId: string, timestamp: number): void {
  try {
    window.localStorage.setItem(`${SYNC_STORAGE_PREFIX}${accountId}`, String(timestamp));
  } catch {
    // A storage quota failure only loses the display timestamp.
  }
}

function mergeSummary(detail: MessageDetail, summary: MessageSummary): MessageDetail {
  return { ...detail, ...summary };
}

function messageVisibleAfterMove(
  message: MessageSummary,
  view: string,
  filter: MailFilter,
  searchTerm: string,
): boolean {
  if (searchTerm) return true;
  if (view === "starred") {
    if (!message.isStarred || message.folder === "trash" || message.folder === "junk") {
      return false;
    }
  } else if (view.startsWith("label:")) {
    const label = view.slice("label:".length);
    if (
      !message.labels.includes(label) ||
      message.folder === "trash" ||
      message.folder === "junk"
    ) {
      return false;
    }
  } else if (message.folder !== view) {
    return false;
  }
  if (filter === "unread" && message.isRead) return false;
  if (filter === "starred" && !message.isStarred) return false;
  return true;
}

function buildReplyCompose(
  detail: MessageDetail,
  mode: Exclude<ComposeMode, "new">,
  account: Account,
): ComposeState {
  const myEmail = account.email.toLowerCase();
  const fromIsMe = detail.fromEmail.toLowerCase() === myEmail;
  const sender = detail.replyTo[0] ?? { name: detail.fromName, email: detail.fromEmail };
  const primary: Contact | undefined = fromIsMe
    ? detail.to.find((contact) => contact.email.toLowerCase() !== myEmail)
    : sender;

  let to: Contact[] = primary ? [primary] : [];
  let cc: Contact[] = [];
  if (mode === "replyAll") {
    const base = fromIsMe
      ? detail.to
      : [sender, ...detail.to];
    to = base.filter((contact) => contact.email.toLowerCase() !== myEmail);
    cc = detail.cc.filter((contact) => contact.email.toLowerCase() !== myEmail);
  } else if (mode === "forward") {
    to = [];
    cc = [];
  }

  const originalSubject = detail.subject.trim();
  const prefix = mode === "forward" ? "Fwd:" : "Re:";
  const subject = originalSubject.toLowerCase().startsWith(prefix.toLowerCase())
    ? originalSubject
    : `${prefix} ${originalSubject}`;

  const replyToName = primary?.name || primary?.email || "this message";
  return {
    ...blankCompose(account.id),
    mode,
    replyToId: detail.id,
    replyToName,
    to: mode === "forward" ? "" : formatContactList(to),
    cc: formatContactList(cc),
    subject,
    body: mode === "forward" ? forwardedBody(detail) : quotedReply(detail),
    attachmentsFrom: mode === "forward" && detail.attachments.length > 0 ? detail.id : null,
    showCcBcc: cc.length > 0,
  };
}

export default function App() {
  const [accounts, setAccounts] = useState<Account[]>([]);
  const [activeAccountId, setActiveAccountId] = useState("");
  const [counts, setCounts] = useState<Counts | null>(null);
  const [view, setView] = useState("inbox");
  const [folders, setFolders] = useState<FolderInfo[]>([]);
  const [filter, setFilter] = useState<MailFilter>("all");
  const [messages, setMessages] = useState<MessageSummary[]>([]);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [detail, setDetail] = useState<MessageDetail | null>(null);
  const [screen, setScreen] = useState<Screen | null>(null);
  const [screenFailed, setScreenFailed] = useState(false);
  const [loadingBoot, setLoadingBoot] = useState(true);
  const [openingInbox, setOpeningInbox] = useState(true);
  const [bootError, setBootError] = useState<string | null>(null);
  const [loadingList, setLoadingList] = useState(false);
  const [listKey, setListKey] = useState("");
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [listRefresh, setListRefresh] = useState(0);
  const [moreCached, setMoreCached] = useState(false);
  const [loadingOlder, setLoadingOlder] = useState(false);
  const [historyEnd, setHistoryEnd] = useState(false);
  const history = useRef<{ limit: number; before?: number; downloading?: boolean }>({ limit: LIST_PAGE });
  const [detailRefresh, setDetailRefresh] = useState(0);
  const [query, setQuery] = useState("");
  const [searchTerm, setSearchTerm] = useState("");
  const conversations = useConversations(messages, selectedId, !searchTerm && view !== "drafts");
  const [theme, setTheme] = useState<ThemePreference>(() => {
    try {
      const saved = window.localStorage.getItem(THEME_STORAGE_KEY);
      return saved === "light" || saved === "dark" || saved === "system" ? saved : "light";
    } catch {
      return "light";
    }
  });
  const [themeId, setThemeId] = useState<ThemeId>(() => {
    try {
      const saved = window.localStorage.getItem(COLOR_THEME_STORAGE_KEY);
      const catalogVersion = window.localStorage.getItem(THEME_VERSION_STORAGE_KEY);
      // A new theme catalog ships with Liquid Glass as its default. Bump the
      // version so an older saved choice (for example the former default theme)
      // is migrated once, while later user choices keep persisting normally.
      return catalogVersion === THEME_CATALOG_VERSION && isThemeId(saved)
        ? saved
        : DEFAULT_THEME_ID;
    } catch {
      return DEFAULT_THEME_ID;
    }
  });
  const [systemDark, setSystemDark] = useState(
    () => window.matchMedia?.("(prefers-color-scheme: dark)").matches ?? false,
  );
  const [compose, setCompose] = useState<ComposeState | null>(null);
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [moveId, setMoveId] = useState<string | null>(null);
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab>("accounts");
  const [sidebarOpen, setSidebarOpen] = useState(false);
  const [mobileReader, setMobileReader] = useState(false);
  const [lastSyncedAt, setLastSyncedAt] = useState<number | null>(null);
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  const searchInputRef = useRef<HTMLInputElement>(null);
  const selectedIdRef = useRef<string | null>(null);
  const pendingSelectRef = useRef<string | null>(null);
  const toastIdRef = useRef(0);
  // Timers and slow requests read these instead of the values they started with.
  const composeRef = useRef<ComposeState | null>(null);
  const draftRef = useRef<DraftSession | null>(null);
  const accountsRef = useRef<Account[]>([]);
  accountsRef.current = accounts;
  const activeAccountIdRef = useRef("");
  const quietListRef = useRef(false);

  const activeAccount = accounts.find((account) => account.id === activeAccountId) ?? null;
  const resolvedTheme: ResolvedTheme =
    theme === "system" ? (systemDark ? "dark" : "light") : theme;

  const dismissToast = (id: number) => {
    setToasts((previous) => previous.filter((toast) => toast.id !== id));
  };

  const pushToast = (kind: ToastKind, message: string) => {
    const id = ++toastIdRef.current;
    setToasts((previous) => [...previous.slice(-2), { id, kind, message }]);
    window.setTimeout(
      () => setToasts((previous) => previous.filter((toast) => toast.id !== id)),
      kind === "error" ? 6500 : 3800,
    );
  };

  const selectMessage = (id: string | null) => {
    setMoveId(null);
    const changed = selectedIdRef.current !== id;
    selectedIdRef.current = id;
    setSelectedId(id);
    if (changed) {
      setDetail(null);
      setLoadingDetail(id !== null);
    }
  };

  const applySummary = (summary: MessageSummary) => {
    setMessages((previous) =>
      previous.map((message) => (message.id === summary.id ? summary : message)),
    );
    setDetail((previous) =>
      previous && previous.id === summary.id ? mergeSummary(previous, summary) : previous,
    );
  };

  const refreshCounts = async (accountId: string) => {
    if (!accountId) return;
    try {
      const [nextCounts, nextFolders] = await Promise.all([
        api.getCounts(accountId),
        api.listFolders(accountId),
      ]);
      if (accountId !== activeAccountIdRef.current) return;
      setCounts(nextCounts);
      setFolders(nextFolders);
    } catch (error) {
      pushToast("error", errorMessage(error));
    }
  };

  const { status, syncNow } = useMailboxSync(
    accounts,
    activeAccountId,
    (account, reason) => {
      if (account.id !== activeAccountIdRef.current) return;
      void refreshCounts(account.id);
      quietListRef.current = reason !== "manual" && reason !== "startup";
      setListRefresh((value) => value + 1);
    },
    (account, report, reason, inboxShown) => {
      const active = account.id === activeAccountIdRef.current;
      const manual = reason === "manual";
      const startup = reason === "startup" && active;
      if (!report.pushError) {
        storeLastSynced(account.id, report.syncedAt);
        if (active) setLastSyncedAt(report.syncedAt);
      }
      if (active && (manual || startup || report.changed)) {
        void refreshCounts(account.id);
        // Recovery must not open and mark a newly arrived message as read.
        // Nor may the end of a sync, if the Inbox was shown while it ran.
        quietListRef.current = inboxShown || (!manual && !startup);
        setListRefresh((value) => value + 1);
      }
      if (manual || startup) {
        if (!report.pushError && (manual || report.newMessages > 0)) {
          pushToast("success", report.newMessages > 0
            ? `Synced · ${report.newMessages} new.`
            : "Your mail is up to date.");
        }
      } else if (report.newInbox.length > 0 && !document.hasFocus()) {
        void api.notifyNewMail(account.id, report.newInbox).catch(() => {});
      }
    },
    (message) => pushToast("error", message),
  );

  const activateAccount = (accountId: string) => {
    activeAccountIdRef.current = accountId;
    setActiveAccountId(accountId);
    setLastSyncedAt(readLastSynced(accountId));
    setView("inbox");
    setFilter("all");
    setQuery("");
    setSearchTerm("");
    setCounts(null);
    setFolders([]);
    pendingSelectRef.current = null;
    selectedIdRef.current = null;
    setSelectedId(null);
    setDetail(null);
    setLoadingDetail(false);
    setMobileReader(false);
    setListRefresh((value) => value + 1);
  };

  // Boot: load the accounts stored on this computer and check for new mail.
  useEffect(() => {
    if (!hasBackend) {
      setLoadingBoot(false);
      return;
    }
    let alive = true;
    (async () => {
      try {
        const loaded = await api.listAccounts();
        if (!alive) return;
        setAccounts(loaded);
        if (loaded.length > 0) {
          activeAccountIdRef.current = loaded[0].id;
          setActiveAccountId(loaded[0].id);
          setLastSyncedAt(readLastSynced(loaded[0].id));
        }
      } catch (error) {
        if (alive) setBootError(errorMessage(error));
      } finally {
        if (alive) setLoadingBoot(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  // Load only the chosen screen, in parallel with the local list and counts.
  const needsSignIn = !bootError && accounts.length === 0;
  useEffect(() => {
    if (loadingBoot) return;
    let active = true;
    const next = needsSignIn ? import("./components/SignInScreen") : import("./components/MailWorkspace");
    next.then(
      (module) => { if (active) setScreen(module); },
      () => { if (active) setScreenFailed(true); },
    );
    return () => { active = false; };
  }, [loadingBoot, needsSignIn]);

  // Apply appearance and color-theme tokens before paint so switching themes
  // never flashes the previous palette.
  useLayoutEffect(() => {
    document.documentElement.dataset.theme = resolvedTheme;
    document.documentElement.style.colorScheme = resolvedTheme;
    applyThemeTokens(themeId, resolvedTheme);
  }, [themeId, resolvedTheme]);

  useEffect(() => {
    try {
      window.localStorage.setItem(THEME_STORAGE_KEY, theme);
      window.localStorage.setItem(COLOR_THEME_STORAGE_KEY, themeId);
      window.localStorage.setItem(THEME_VERSION_STORAGE_KEY, THEME_CATALOG_VERSION);
    } catch {
      // Appearance simply falls back to light on the next launch.
    }
  }, [theme, themeId]);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onChange = (event: MediaQueryListEvent) => setSystemDark(event.matches);
    media.addEventListener("change", onChange);
    return () => media.removeEventListener("change", onChange);
  }, []);

  // Debounce direct search so each keystroke does not hit the FTS index.
  useEffect(() => {
    const trimmed = query.trim();
    if (!trimmed) {
      setSearchTerm("");
      return;
    }
    const timer = window.setTimeout(() => setSearchTerm(trimmed), 90);
    return () => window.clearTimeout(timer);
  }, [query]);

  useLayoutEffect(() => {
    history.current = { limit: LIST_PAGE };
    setMoreCached(false);
    setLoadingOlder(false);
    setHistoryEnd(false);
  }, [activeAccountId, view, filter, searchTerm]);

  const loadMore = async () => {
    if (loadingOlder || loadingList || searchTerm || !activeAccountId) return;
    const page = history.current;
    if (page.downloading || (!moreCached && historyEnd)) return;
    setLoadingOlder(true);
    page.downloading = true;
    try {
      if (moreCached) {
        const batch = await api.listMessages({
          accountId: activeAccountId, view, filter, offset: messages.length, limit: LIST_PAGE + 1,
        });
        if (page !== history.current) return;
        page.limit = messages.length + LIST_PAGE;
        setMoreCached(batch.length > LIST_PAGE);
        setMessages((current) => {
          const ids = new Set(current.map((message) => message.id));
          return current.concat(batch.slice(0, LIST_PAGE).filter((message) => !ids.has(message.id)));
        });
        setLoadingOlder(false);
        return;
      }
      const before = await api.loadOlder(activeAccountId, view, page.before);
      if (page !== history.current) return;
      page.before = before ?? undefined;
      setHistoryEnd(before === null);
      void refreshCounts(activeAccountId);
      // Server mail can sort anywhere in the list, including between cached rows.
      page.limit = Math.max(page.limit, messages.length + LIST_PAGE);
      quietListRef.current = true;
      setListRefresh((value) => value + 1);
    } catch (error) {
      if (page !== history.current) return;
      setLoadingOlder(false);
      pushToast("error", errorMessage(error));
    } finally {
      page.downloading = false;
    }
  };

  // Load a page of summaries for the current view, or FTS results for a query.
  useEffect(() => {
    if (!activeAccountId) return;
    let cancelled = false;
    // A background refresh neither shows a loading state nor opens a message:
    // opening one would mark mail as read that nobody has looked at.
    const quiet = quietListRef.current;
    quietListRef.current = false;
    if (!quiet) setLoadingList(true);
    (async () => {
      try {
        let limit = history.current.limit;
        const pending = pendingSelectRef.current;
        const next: MessageSummary[] = searchTerm
          ? await api.searchMessages({
              accountId: activeAccountId,
              query: searchTerm,
              limit: 80,
            })
          : [];
        // Refresh the visible range in bounded queries. One extra row tells
        // us whether scrolling can continue offline.
        while (!searchTerm && next.length <= limit) {
          const size = Math.min(500, limit + 1 - next.length);
          const batch = await api.listMessages({
            accountId: activeAccountId, view, filter, limit: size, offset: next.length,
          });
          if (cancelled) return;
          next.push(...batch);
          if (batch.length < size) break;
          // A palette result or notification may point past the first page.
          if (pending && next.length > limit && !next.slice(0, limit).some((row) => row.id === pending)) {
            limit += LIST_PAGE;
          }
        }
        if (cancelled) return;
        history.current.limit = limit;
        setMoreCached(!searchTerm && next.length > limit);
        if (!searchTerm && next.length > limit) next.pop();
        if (!history.current.downloading) setLoadingOlder(false);
        setMessages(next);
        setListKey(searchTerm ? "search" : `${view}:${filter}`);
        setLoadingList(false);

        pendingSelectRef.current = null;
        const current = selectedIdRef.current;
        let target: string | null = null;
        if (pending && next.some((message) => message.id === pending)) {
          target = pending;
        } else if (current && next.some((message) => message.id === current)) {
          target = current;
        } else if (!quiet) {
          target = next[0]?.id ?? null;
        }
        if (target !== current) {
          selectMessage(target);
        }
      } catch (error) {
        if (cancelled) return;
        setLoadingList(false);
        setLoadingOlder(false);
        if (quiet) {
          pushToast("error", errorMessage(error));
          return;
        }
        setMessages([]);
        selectMessage(null);
        pushToast("error", errorMessage(error));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [activeAccountId, view, filter, searchTerm, listRefresh]);

  // A delayed or failed workspace import must never mark unseen mail read.
  const readerReady = !needsSignIn && screen !== null && "ReadingPane" in screen;
  useEffect(() => {
    if (!readerReady) return;
    if (!selectedId) {
      setLoadingDetail(false);
      return;
    }
    let cancelled = false;
    setLoadingDetail(true);
    api
      .getMessage(selectedId)
      .then((message) => {
        if (cancelled) return;
        setDetail(message);
        setLoadingDetail(false);
        if (!message.isRead) {
          const readMessage = { ...message, isRead: true };
          setDetail(readMessage);
          setMessages((previous) =>
            previous.map((entry) =>
              entry.id === message.id ? { ...entry, isRead: true } : entry,
            ),
          );
          api
            .setMessageState({ id: message.id, read: true })
            .then(() => refreshCounts(activeAccountId))
            .catch((error) => pushToast("error", errorMessage(error)));
        }
      })
      .catch((error) => {
        if (cancelled) return;
        setLoadingDetail(false);
        setDetail(null);
        pushToast("error", errorMessage(error));
      });
    return () => {
      cancelled = true;
    };
  }, [readerReady, selectedId, activeAccountId, detailRefresh]);

  // Queue the first body before sidebar counts on the shared SQLite connection.
  const deferCounts = openingInbox && (!readerReady || loadingList);
  useEffect(() => {
    if (activeAccountId && !deferCounts) void refreshCounts(activeAccountId);
  }, [activeAccountId, deferCounts]);

  // Skip a placeholder render for fast local reads. One timeout spans both
  // requests so slow storage can't keep the controls off screen.
  const waitingForInbox = openingInbox && readerReady && !detail && (loadingList || loadingDetail);
  useEffect(() => {
    if (!screen || !openingInbox) return;
    if (!waitingForInbox) {
      setOpeningInbox(false);
      return;
    }
    const timer = window.setTimeout(() => setOpeningInbox(false), 100);
    return () => window.clearTimeout(timer);
  }, [screen, openingInbox, waitingForInbox]);

  const mailboxOpen = readerReady && !!activeAccountId;
  useEffect(() => {
    if (mailboxOpen) return watchMailboxActivity();
  }, [mailboxOpen]);

  const handleViewChange = (nextView: string) => {
    setView(nextView);
    setFilter("all");
    setQuery("");
    setSearchTerm("");
    pendingSelectRef.current = null;
    selectMessage(null);
    setSidebarOpen(false);
    setMobileReader(false);
    setListRefresh((value) => value + 1);
  };

  const handleFilterChange = (nextFilter: MailFilter) => {
    if (nextFilter === filter) return;
    setFilter(nextFilter);
    pendingSelectRef.current = null;
    selectMessage(null);
  };

  const handleClearSearch = () => {
    setQuery("");
    setSearchTerm("");
    pendingSelectRef.current = null;
    selectMessage(null);
  };

  const handleQueryChange = (value: string) => {
    setQuery(value);
    if (!value.trim()) setSearchTerm("");
    pendingSelectRef.current = null;
    selectMessage(null);
  };

  const handleOpenMessageFromPalette = (message: MessageSummary) => {
    const canShowInStarred =
      message.isStarred && message.folder !== "trash" && message.folder !== "junk";
    pendingSelectRef.current = message.id;
    setQuery("");
    setSearchTerm("");
    setFilter("all");
    setView(canShowInStarred ? "starred" : message.folder);
    selectedIdRef.current = null;
    setSelectedId(null);
    setDetail(null);
    setMobileReader(true);
    setListRefresh((value) => value + 1);
  };

  const handleSelectRow = (id: string) => {
    selectMessage(id);
    setMobileReader(true);
  };

  const handleToggleStar = async (id: string) => {
    const current =
      messages.find((message) => message.id === id) ??
      (detail?.id === id ? detail : null);
    if (!current) return;
    const nextStarred = !current.isStarred;
    const optimistic: MessageSummary = { ...current, isStarred: nextStarred };
    applySummary(optimistic);
    try {
      const saved = await api.setMessageState({ id, starred: nextStarred });
      applySummary(saved);
      void refreshCounts(activeAccountId);
      if (view === "starred" && !saved.isStarred && !searchTerm) {
        setListRefresh((value) => value + 1);
      }
    } catch (error) {
      applySummary(current);
      pushToast("error", errorMessage(error));
    }
  };

  const handleToggleRead = async (id: string) => {
    const current =
      messages.find((message) => message.id === id) ??
      (detail?.id === id ? detail : null);
    if (!current) return;
    const nextRead = !current.isRead;
    applySummary({ ...current, isRead: nextRead });
    try {
      const saved = await api.setMessageState({ id, read: nextRead });
      applySummary(saved);
      void refreshCounts(activeAccountId);
      if (filter === "unread" && saved.isRead && !searchTerm) {
        setListRefresh((value) => value + 1);
      }
    } catch (error) {
      applySummary(current);
      pushToast("error", errorMessage(error));
    }
  };

  const handleMove = async (id: string, destination: string) => {
    setMoveId(null);
    const current =
      messages.find((message) => message.id === id) ??
      (detail?.id === id ? detail : null);
    if (!current || current.folder === destination) return;
    const moved: MessageSummary = { ...current, folder: destination };
    const staysVisible = messageVisibleAfterMove(moved, view, filter, searchTerm);
    const visible = conversations.rows;
    const index = visible.findIndex((row) => row.message.id === id);
    const remaining = messages.filter((message) => message.id !== id);

    if (staysVisible) {
      applySummary(moved);
    } else {
      setMessages(remaining);
      if (selectedIdRef.current === id) {
        const next = visible[index + 1] ?? visible[index - 1];
        selectMessage(next?.message.id ?? null);
      }
    }

    try {
      const saved = await api.setMessageState({ id, folder: destination });
      if (staysVisible) applySummary(saved);
      void refreshCounts(activeAccountId);
      const name = folders.find((folder) => folder.id === destination)?.name ?? viewTitle(destination);
      const result = destination === "archive" ? "Message archived." : `Message moved to ${name}.`;
      pushToast("success", status.offline ? `${result} Will sync on reconnect.` : result);
    } catch (error) {
      pushToast("error", errorMessage(error));
      pendingSelectRef.current = id;
      setListRefresh((value) => value + 1);
    }
  };

  const handleMarkAllRead = async () => {
    if (!activeAccountId || searchTerm) return;
    try {
      const changed = await api.markViewRead({ accountId: activeAccountId, view });
      setMessages((previous) =>
        previous.map((message) => ({ ...message, isRead: true })),
      );
      setDetail((previous) => (previous ? { ...previous, isRead: true } : previous));
      void refreshCounts(activeAccountId);
      if (filter === "unread") setListRefresh((value) => value + 1);
      pushToast(
        "success",
        changed > 0
          ? `${changed} ${changed === 1 ? "message" : "messages"} marked as read.`
          : "Nothing was unread here.",
      );
    } catch (error) {
      pushToast("error", errorMessage(error));
    }
  };

  const updateCompose = (next: ComposeState | null) => {
    composeRef.current = next;
    setCompose(next);
  };

  const handleComposeChange = (patch: Partial<ComposeState>) => {
    if (composeRef.current) updateCompose({ ...composeRef.current, ...patch });
  };

  const refreshAfterDraft = (accountId: string) => {
    if (accountId !== activeAccountIdRef.current) return;
    void refreshCounts(accountId);
    setListRefresh((value) => value + 1);
    setDetailRefresh((value) => value + 1);
  };

  const saveDraft = (state: ComposeState): Promise<void> => {
    const draft = draftRef.current;
    if (!draft || draft.session !== state.session) return Promise.resolve();
    draft.queue = draft.queue
      .catch(() => {})
      .then(async () => {
        if (draft.done || !isUnsaved(draft, state)) return;
        // Files are large, so they are only sent when the list has changed.
        const keepFiles =
          (draft.stored && state.attachments === draft.files) ||
          (state.attachmentsFrom !== null && state.attachments.length === 0);
        const isNew = draft.id === null;
        draft.id = await api.saveDraft({
          id: draft.id,
          accountId: state.accountId,
          content: draftContent(state),
          attachments: keepFiles ? null : state.attachments,
        });
        draft.stored = true;
        draft.saved = true;
        draft.warned = false;
        draft.text = draftText(state);
        draft.files = state.attachments;
        if (isNew) void refreshCounts(state.accountId);
      });
    return draft.queue;
  };

  // Save shortly after typing pauses.
  useEffect(() => {
    if (!compose || compose.sending) return;
    const timer = window.setTimeout(() => {
      const draft = draftRef.current;
      if (isBlank(compose) && draft?.id === null) return;
      saveDraft(compose).catch((error) => {
        if (!draft || draft.warned) return;
        draft.warned = true;
        pushToast("error", `This draft is not being saved. ${errorMessage(error)}`);
      });
    }, AUTOSAVE_MS);
    return () => window.clearTimeout(timer);
  }, [compose]);

  /** Close the composer, keeping what was written. False if it has to stay. */
  const closeCompose = async (): Promise<boolean> => {
    const draft = draftRef.current;
    if (!composeRef.current || !draft) return true;
    const { accountId } = composeRef.current;
    let discarded = false;
    try {
      // Anything typed while a save was running is saved as well.
      for (;;) {
        const state: ComposeState | null = composeRef.current;
        if (!state || state.session !== draft.session) return true;
        if (state.sending) return false;
        if (isBlank(state) && (isUnsaved(draft, state) || draft.saved)) {
          await draft.queue.catch(() => {});
          if (composeRef.current !== state) continue;
          draft.done = true;
          if (draft.id) await api.discardDraft(accountId, draft.id);
          discarded = true;
        } else {
          await saveDraft(state);
        }
        if (composeRef.current === state) break;
      }
    } catch (error) {
      draft.done = false;
      handleComposeChange({ error: `The draft could not be saved. ${errorMessage(error)}` });
      return false;
    }
    draft.done = true;
    updateCompose(null);
    if (draft.saved && !discarded) {
      void api.closeDrafts(accountId).catch(() => {});
      pushToast("info", "Saved to Drafts.");
    }
    if (draft.saved || discarded) refreshAfterDraft(accountId);
    return true;
  };

  const loadOriginalFiles = async () => {
    const start = composeRef.current;
    const source = start?.attachmentsFrom;
    if (!start || !source) return;
    handleComposeChange({ attachmentsError: null });
    let patch: Partial<ComposeState>;
    try {
      const files = await api.loadAttachments(source);
      const own = composeRef.current?.attachments ?? [];
      const all = [...files, ...own];
      const total = all.reduce((sum, file) => sum + file.size, 0);
      patch =
        all.length > MAX_FILES || total > MAX_TOTAL_BYTES
          ? { attachmentsError: `A message can carry up to ${MAX_FILES} files and 20 MB.` }
          : { attachments: all, attachmentsFrom: null };
    } catch (error) {
      patch = { attachmentsError: errorMessage(error) };
    }
    const current = composeRef.current;
    if (current?.session !== start.session || current.attachmentsFrom !== source) return;
    const draft = draftRef.current;
    const untouched = draft && !draft.stored && !isUnsaved(draft, current);
    handleComposeChange(patch);
    if (untouched && composeRef.current) {
      // Files arriving is not an edit: closing now should not leave a draft.
      draft.text = draftText(composeRef.current);
      draft.files = composeRef.current.attachments;
    }
  };

  const showCompose = (next: ComposeState, draftId: string | null = null, stored = false) => {
    draftRef.current = startDraft(next, draftId, stored);
    updateCompose(next);
    setPaletteOpen(false);
    setSettingsOpen(false);
    setSidebarOpen(false);
    if (next.attachmentsFrom) void loadOriginalFiles();
  };

  const openComposeNew = async (recipient = "") => {
    if (!activeAccountId || !(await closeCompose())) return;
    showCompose({ ...blankCompose(activeAccountId), to: recipient });
  };

  const openReply = async (mode: ComposeMode) => {
    if (!detail || !activeAccount || mode === "new") return;
    if (!(await closeCompose())) return;
    showCompose(buildReplyCompose(detail, mode, activeAccount));
  };

  const openDraft = async () => {
    if (!detail || !(await closeCompose())) return;
    try {
      const { writtenHere, ...draft } = await api.loadDraft(detail.id);
      const next: ComposeState = {
        ...blankCompose(detail.accountId),
        ...draft,
        body: writtenHere ? draft.body : messageText(detail),
        showCcBcc: Boolean(draft.cc || draft.bcc),
      };
      showCompose(next, detail.id, writtenHere);
    } catch (error) {
      pushToast("error", errorMessage(error));
    }
  };

  const handleDiscardCompose = async () => {
    const state = composeRef.current;
    const draft = draftRef.current;
    if (!state || !draft || state.sending) return;
    const hasWork = draft.id !== null || isUnsaved(draft, state);
    if (hasWork && !isBlank(state) && !window.confirm("Discard this draft?")) return;
    draft.done = true;
    await draft.queue.catch(() => {});
    try {
      if (draft.id) await api.discardDraft(state.accountId, draft.id);
    } catch (error) {
      draft.done = false;
      handleComposeChange({ error: errorMessage(error) });
      return;
    }
    updateCompose(null);
    if (draft.id) refreshAfterDraft(state.accountId);
    if (hasWork) pushToast("info", "Draft discarded.");
  };

  const handleSendCompose = async () => {
    const draft = composeRef.current;
    const saved = draftRef.current;
    if (!draft || draft.sending || draft.attachmentsFrom) return;
    handleComposeChange({ sending: true, error: null });
    await saved?.queue.catch(() => {});
    try {
      await api.sendMessage({
        accountId: draft.accountId,
        to: draft.to,
        cc: draft.cc,
        bcc: draft.bcc,
        subject: draft.subject,
        body: draft.body,
        attachments: draft.attachments,
        replyToId: draft.mode === "forward" ? null : draft.replyToId,
        draftId: saved?.id,
      });
      if (saved) saved.done = true;
      updateCompose(null);
      pushToast("success", draft.mode === "forward" ? "Message forwarded." : "Message sent.");
      if (draft.accountId === activeAccountIdRef.current) {
        void refreshCounts(draft.accountId);
        setListRefresh((value) => value + 1);
      }
    } catch (error) {
      handleComposeChange({ sending: false, error: errorMessage(error) });
    }
  };

  const handleAccountSelect = (accountId: string) => {
    if (accountId === activeAccountId) return;
    activateAccount(accountId);
  };

  const handleAccountAdded = (account: Account) => {
    setAccounts((previous) => [...previous.filter((entry) => entry.id !== account.id), account]);
    setSettingsOpen(false);
    activateAccount(account.id);
    pushToast("success", `${account.label} connected.`);
  };

  const handleAccountRemoved = (accountId: string) => {
    const remaining = accounts.filter((account) => account.id !== accountId);
    setAccounts(remaining);
    if (composeRef.current?.accountId === accountId) {
      if (draftRef.current) draftRef.current.done = true;
      updateCompose(null);
    }
    if (activeAccountId === accountId) {
      const fallback = remaining[0];
      if (fallback) {
        activateAccount(fallback.id);
      } else {
        activeAccountIdRef.current = "";
        setActiveAccountId("");
        setSettingsOpen(false);
        setMessages([]);
        setCounts(null);
        selectedIdRef.current = null;
        setSelectedId(null);
        setDetail(null);
      }
    }
    pushToast("info", "Mailbox removed from this device.");
  };

  const handleOpenSettings = (tab?: SettingsTab) => {
    if (tab) setSettingsTab(tab);
    setSettingsOpen(true);
    setPaletteOpen(false);
    setSidebarOpen(false);
  };

  const handleWindowAction = async (action: "minimize" | "toggleMaximize" | "close") => {
    if (action === "close" && !(await closeCompose())) {
      if (composeRef.current?.sending) pushToast("info", "Your message is still being sent.");
      return;
    }
    performWindowAction(action).catch((error) => pushToast("error", errorMessage(error)));
  };

  // Clicking a notification opens the message it was about.
  const openFromNotification = (accountId: string, id: string) => {
    if (!accountsRef.current.some((account) => account.id === accountId)) return;
    if (accountId !== activeAccountIdRef.current) activateAccount(accountId);
    setQuery("");
    setSearchTerm("");
    setFilter("all");
    setView("inbox");
    pendingSelectRef.current = id;
    setMobileReader(true);
    setListRefresh((value) => value + 1);
  };
  const openFromNotificationRef = useRef(openFromNotification);
  openFromNotificationRef.current = openFromNotification;
  useEffect(() => {
    if (!hasBackend) return;
    const listening = api.onOpenMessage((accountId, id) =>
      openFromNotificationRef.current(accountId, id),
    );
    return () => void listening.then((stop) => stop());
  }, []);

  const cycleColorTheme = () => {
    setThemeId((current) => nextThemeId(current));
  };

  const moveSelection = (direction: 1 | -1) => {
    const visible = conversations.rows;
    if (!visible.length) return;
    const index = visible.findIndex((row) => row.message.id === selectedIdRef.current);
    const nextIndex = Math.min(visible.length - 1, Math.max(0, index + direction));
    const next = visible[nextIndex].message;
    if (next && next.id !== selectedIdRef.current) {
      selectMessage(next.id);
      setMobileReader(true);
    }
  };

  // Keyboard shortcuts are re-bound each render so they always see fresh state.
  useEffect(() => {
    if (!readerReady || waitingForInbox || !accounts.length || moveId) return;
    const onKeyDown = (event: KeyboardEvent) => {
      const target = event.target as HTMLElement | null;
      const editable =
        !!target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);
      const modifier = event.ctrlKey || event.metaKey;
      const key = event.key.toLowerCase();

      if (modifier && key === "k") {
        event.preventDefault();
        if (!compose) {
          setPaletteOpen((open) => {
            if (open) return false;
            setSettingsOpen(false);
            return true;
          });
        }
        return;
      }

      if (event.key === "Escape") {
        if (paletteOpen) {
          setPaletteOpen(false);
          return;
        }
        if (settingsOpen) {
          setSettingsOpen(false);
          return;
        }
        if (compose) {
          event.preventDefault();
          void closeCompose();
          return;
        }
        if (sidebarOpen) {
          setSidebarOpen(false);
          return;
        }
        if (query) {
          event.preventDefault();
          handleClearSearch();
          return;
        }
        if (editable) target.blur();
        return;
      }

      if (editable || compose || paletteOpen || settingsOpen) return;
      if (modifier || event.altKey) return;

      if (key === "c") {
        event.preventDefault();
        void openComposeNew();
      } else if (key === "/") {
        event.preventDefault();
        searchInputRef.current?.focus();
      } else if (key === "j") {
        event.preventDefault();
        moveSelection(1);
      } else if (key === "k") {
        event.preventDefault();
        moveSelection(-1);
      } else if (key === "s" && detail) {
        event.preventDefault();
        void handleToggleStar(detail.id);
      } else if (key === "u" && detail) {
        event.preventDefault();
        void handleToggleRead(detail.id);
      } else if (key === "r" && detail) {
        event.preventDefault();
        void (detail.folder === "drafts" ? openDraft() : openReply("reply"));
      } else if (key === "m" && detail && detail.folder !== "drafts") {
        event.preventDefault();
        setMoveId(detail.id);
      } else if (key === "e" && detail) {
        event.preventDefault();
        void handleMove(detail.id, "archive");
      } else if ((event.key === "Delete" || event.key === "Backspace") && detail) {
        event.preventDefault();
        void handleMove(detail.id, "trash");
      } else if (event.key === "?") {
        event.preventDefault();
        handleOpenSettings("shortcuts");
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  });

  const searching =
    query.trim().length > 0 && (loadingList || query.trim() !== searchTerm);

  const toggleTheme = () => setTheme(resolvedTheme === "dark" ? "light" : "dark");

  if (screenFailed) {
    return (
      <div className="fatal-banner" role="alert">
        Windhover could not load this screen.
        <button type="button" onClick={() => window.location.reload()}>Try again</button>
      </div>
    );
  }
  if (!screen || waitingForInbox || needsSignIn !== ("SignInScreen" in screen)) {
    return <div className="app" aria-busy="true" aria-label="Opening Windhover" />;
  }

  if ("SignInScreen" in screen) {
    const { SignInScreen } = screen;
    return (
      <LiquidGlassContext.Provider value={themeId === "liquid-glass"}>
        <div className="app signin-app" data-theme={resolvedTheme}>
          <SignInScreen
            available={hasBackend}
            resolvedTheme={resolvedTheme}
            onToggleTheme={toggleTheme}
            onWindowAction={handleWindowAction}
            onAdded={handleAccountAdded}
          />
          {toasts.length > 0 && (
            <Suspense fallback={null}>
              <SignInToasts toasts={toasts} onDismiss={dismissToast} />
            </Suspense>
          )}
        </div>
      </LiquidGlassContext.Provider>
    );
  }

  const { Sidebar, Titlebar, MailList, ReadingPane, Toasts } = screen;
  return (
    <LiquidGlassContext.Provider value={themeId === "liquid-glass"}>
      <div
        className={`app ${sidebarOpen ? "sidebar-open" : ""}`}
        data-theme={resolvedTheme}
      >
        <Sidebar
          accounts={accounts}
          activeAccount={activeAccount}
          counts={counts}
          folders={folders}
          view={view}
          status={status}
          lastSyncedAt={lastSyncedAt}
          onViewChange={handleViewChange}
          onCompose={() => openComposeNew()}
          onOpenSettings={handleOpenSettings}
          onSelectAccount={handleAccountSelect}
          onSync={syncNow}
        />

        {sidebarOpen && (
          <button
            type="button"
            className="sidebar-scrim"
            onClick={() => setSidebarOpen(false)}
            aria-label="Close navigation"
          />
        )}

        <div className="workspace">
          <Titlebar
            query={query}
            searchInputRef={searchInputRef}
            searching={searching}
            resolvedTheme={resolvedTheme}
            onQueryChange={handleQueryChange}
            onClearQuery={handleClearSearch}
            onOpenSettings={() => handleOpenSettings()}
            onToggleTheme={() => setTheme(resolvedTheme === "dark" ? "light" : "dark")}
            onOpenSidebar={() => setSidebarOpen(true)}
            onWindowAction={handleWindowAction}
          />

          {bootError && (
            <div className="fatal-banner" role="alert">
              <span>{bootError}</span>
              <button type="button" onClick={() => window.location.reload()}>
                Try again
              </button>
            </div>
          )}

          <div className={`mail-layout ${mobileReader ? "show-reader" : ""}`}>
            <MailList
              conversations={conversations}
              messages={messages}
              listKey={listKey}
              account={activeAccount}
              view={view}
              folderName={folders.find((folder) => folder.id === view)?.name}
              filter={filter}
              query={query}
              searchTerm={searchTerm}
              // A mailbox that never finished syncing is not empty yet.
              loading={loadingList || (status.running && lastSyncedAt === null && !searchTerm)}
              moreCached={moreCached}
              historyEnd={historyEnd}
              loadingOlder={loadingOlder}
              onLoadMore={() => void loadMore()}
              selectedId={selectedId}
              onSelect={handleSelectRow}
              onToggleStar={(id) => void handleToggleStar(id)}
              onFilterChange={handleFilterChange}
              onMarkAllRead={() => void handleMarkAllRead()}
              onClearSearch={handleClearSearch}
              onCompose={() => openComposeNew()}
            />
            <ReadingPane
              loading={loadingDetail}
              detail={detail}
              account={activeAccount}
              onReply={(mode) => void openReply(mode)}
              onEditDraft={() => void openDraft()}
              onBack={() => setMobileReader(false)}
              onToggleStar={(id) => void handleToggleStar(id)}
              onToggleRead={(id) => void handleToggleRead(id)}
              onMove={(id, folder) => void handleMove(id, folder)}
              onChooseFolder={setMoveId}
              onMailto={(email) => void openComposeNew(email)}
              onCompose={() => openComposeNew()}
              onToast={(message, kind = "info") => pushToast(kind, message)}
            />
          </div>
        </div>

        <Suspense fallback={null}>
          {detail && moveId === detail.id && (
            <MoveDialog
              current={detail.folder}
              folders={folders}
              onClose={() => setMoveId(null)}
              onMove={(folder) => void handleMove(detail.id, folder)}
            />
          )}
          {compose && (
            <ComposeSheet
              compose={compose}
              account={accounts.find((account) => account.id === compose.accountId) ?? null}
              onChange={handleComposeChange}
              onSend={() => void handleSendCompose()}
              onClose={() => void closeCompose()}
              onDiscard={() => void handleDiscardCompose()}
              onRetryAttachments={() => void loadOriginalFiles()}
            />
          )}

          {paletteOpen && (
            <CommandPalette
              account={activeAccount}
              resolvedTheme={resolvedTheme}
              themeId={themeId}
              onClose={() => setPaletteOpen(false)}
              onCompose={() => openComposeNew()}
              onOpenSettings={handleOpenSettings}
              onToggleTheme={() => setTheme(resolvedTheme === "dark" ? "light" : "dark")}
              onCycleTheme={cycleColorTheme}
              onSync={syncNow}
              onMarkAllRead={() => void handleMarkAllRead()}
              onNavigate={handleViewChange}
              onOpenMessage={handleOpenMessageFromPalette}
            />
          )}

          {settingsOpen && (
            <SettingsSheet
              initialTab={settingsTab}
              accounts={accounts}
              activeAccountId={activeAccountId}
              theme={theme}
              themeId={themeId}
              resolvedTheme={resolvedTheme}
              onClose={() => setSettingsOpen(false)}
              onThemeChange={setTheme}
              onThemeIdChange={setThemeId}
              onAccountAdded={handleAccountAdded}
              onAccountRemoved={handleAccountRemoved}
              onChooseAccount={(accountId) => {
                handleAccountSelect(accountId);
                setSettingsOpen(false);
              }}
              onToast={pushToast}
            />
          )}
        </Suspense>

        <Toasts toasts={toasts} onDismiss={dismissToast} />
      </div>
    </LiquidGlassContext.Provider>
  );
}

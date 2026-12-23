import {
  Archive,
  ArrowsClockwise,
  CaretUpDown,
  Check,
  CloudCheck,
  CloudSlash,
  FileText,
  FolderSimple,
  GearSix,
  PaperPlaneTilt,
  PencilLine,
  Plus,
  Star,
  Trash,
  Tray,
  WarningCircle,
} from "@phosphor-icons/react";
import {
  useEffect,
  useRef,
  useState,
  type KeyboardEvent,
  type ReactNode,
} from "react";
import { formatSyncStatus } from "../lib/format";
import type { SyncStatus } from "../lib/useMailboxSync";
import { useLiquidTabs } from "../lib/liquidTabs";
import {
  MORE_VIEWS,
  PRIMARY_VIEWS,
} from "../lib/folders";
import type { Account, Counts, FolderInfo, SettingsTab } from "../types";
import { Avatar } from "./Avatar";
import { GlassLayer } from "./GlassLayer";

interface SidebarProps {
  accounts: Account[];
  activeAccount: Account | null;
  counts: Counts | null;
  folders: FolderInfo[];
  view: string;
  status: SyncStatus;
  lastSyncedAt: number | null;
  onViewChange: (view: string) => void;
  onCompose: () => void;
  onOpenSettings: (tab?: SettingsTab) => void;
  onSelectAccount: (accountId: string) => void;
  onSync: () => void;
}

const PRIMARY_ICONS: Record<string, ReactNode> = {
  inbox: <Tray size={19} />,
  starred: <Star size={19} />,
  sent: <PaperPlaneTilt size={19} />,
  drafts: <FileText size={19} />,
};

const MORE_ICONS: Record<string, ReactNode> = {
  archive: <Archive size={19} />,
  junk: <WarningCircle size={19} />,
  trash: <Trash size={19} />,
};

function countFor(view: string, counts: Counts | null): { value: number; hot: boolean } {
  if (!counts) return { value: 0, hot: false };
  if (view === "inbox") return { value: counts.inboxUnread, hot: counts.inboxUnread > 0 };
  if (view === "drafts") return { value: counts.draftsTotal, hot: false };
  if (view === "junk") return { value: counts.junkUnread, hot: counts.junkUnread > 0 };
  if (view.startsWith("label:")) {
    const value = counts.labelsUnread[view.slice("label:".length)] ?? 0;
    return { value, hot: value > 0 };
  }
  return { value: 0, hot: false };
}

function syncCopy(status: SyncStatus, lastSync: string) {
  if (status.offline) return ["Offline", "Syncs on reconnect"];
  if (status.running) return ["Syncing mail...", lastSync];
  if (status.issue === "signin") return ["Check sign-in", "Sync paused"];
  if (status.issue && status.retryAt) {
    const time = new Date(status.retryAt).toLocaleTimeString();
    return [status.issue === "pending" ? "Changes pending" : "Sync interrupted", `Retry at ${time}`];
  }
  return [lastSync, "Local index · ready offline"];
}

export function Sidebar({
  accounts,
  activeAccount,
  counts,
  folders,
  view,
  status,
  lastSyncedAt,
  onViewChange,
  onCompose,
  onOpenSettings,
  onSelectAccount,
  onSync,
}: SidebarProps) {
  const [menuOpen, setMenuOpen] = useState(false);
  const [now, setNow] = useState(() => Date.now());
  const accountMenuRef = useRef<HTMLDivElement>(null);
  const syncing = status.running && !status.offline;
  const [title, subtitle] = syncCopy(status, formatSyncStatus(lastSyncedAt, now));

  const setNavRef = useLiquidTabs<HTMLDivElement>(view, '[aria-current="page"]', "y");

  // On short windows the list scrolls, so keep the current folder in view.
  useEffect(() => {
    document
      .querySelector('.sidebar-scroll [aria-current="page"]')
      ?.scrollIntoView({ block: "nearest" });
  }, [view]);

  // Up and down arrows walk the folder list; Home and End jump.
  const handleNavKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    const items = Array.from(event.currentTarget.querySelectorAll<HTMLElement>(".nav-item"));
    const index = items.indexOf(event.target as HTMLElement);
    if (index < 0) return;
    let next: number;
    if (event.key === "ArrowDown") next = (index + 1) % items.length;
    else if (event.key === "ArrowUp") next = (index - 1 + items.length) % items.length;
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = items.length - 1;
    else return;
    event.preventDefault();
    items[next]?.focus();
  };

  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(timer);
  }, []);

  useEffect(() => {
    if (!menuOpen) return;
    const closeOnOutsideClick = (event: MouseEvent) => {
      if (
        accountMenuRef.current &&
        !accountMenuRef.current.contains(event.target as Node)
      ) {
        setMenuOpen(false);
      }
    };
    document.addEventListener("mousedown", closeOnOutsideClick);
    return () => document.removeEventListener("mousedown", closeOnOutsideClick);
  }, [menuOpen]);

  const renderNavItem = (
    id: string,
    label: string,
    icon: ReactNode,
    iconOnly = false,
  ) => {
    const active = view === id;
    const folder = folders.find((entry) => entry.id === id);
    const count = folder
      ? { value: folder.unread, hot: folder.unread > 0 }
      : countFor(id, counts);
    return (
      <button
        key={id}
        type="button"
        className={`nav-item ${active ? "is-active" : ""}`}
        onClick={() => onViewChange(id)}
        aria-current={active ? "page" : undefined}
        title={label}
      >
        <span className="nav-icon" aria-hidden="true">
          {icon}
        </span>
        {!iconOnly && <span className="nav-label">{label}</span>}
        {!iconOnly && count.value > 0 && (
          <span className={`nav-count ${count.hot ? "is-hot" : ""}`}>
            {count.value > 99 ? "99+" : count.value}
          </span>
        )}
      </button>
    );
  };

  return (
    <aside className="sidebar" aria-label="Mailbox navigation">
      <GlassLayer />
      <div className="brand" data-tauri-drag-region="">
        <img className="brand-mark" src="./windhover-mark.svg" alt="" draggable={false} />
        <span className="brand-name">
          Windhover<span className="brand-dot">.</span>
        </span>
      </div>

      <button type="button" className="compose-button" onClick={onCompose}>
        <span className="compose-button-left">
          <PencilLine size={18} weight="bold" />
          <span>Compose</span>
        </span>
        <kbd className="compose-kbd">C</kbd>
      </button>

      <div className="sidebar-scroll" ref={setNavRef} onKeyDown={handleNavKeyDown}>
        <span className="liquid-tab-indicator" aria-hidden="true" />
        <nav className="sidebar-nav" aria-label="Folders">
          {PRIMARY_VIEWS.map((folder) =>
            renderNavItem(folder.id, folder.label, PRIMARY_ICONS[folder.id]),
          )}
          <div className="sidebar-rule" />
          {MORE_VIEWS.map((folder) =>
            renderNavItem(folder.id, folder.label, MORE_ICONS[folder.id]),
          )}
        </nav>

        {folders.length > 0 && (
          <>
            <div className="sidebar-label">Folders</div>
            <nav className="sidebar-nav" aria-label="Your folders">
              {folders.map((folder) =>
                renderNavItem(folder.id, folder.name, <FolderSimple size={19} />),
              )}
            </nav>
          </>
        )}

      </div>

      <div className="sidebar-footer">
        <div className="sidebar-status">
          <span className="status-icon" aria-hidden="true" data-warning={status.offline || !!status.issue}>
            {status.offline ? <CloudSlash size={17} /> : status.issue ? <WarningCircle size={17} /> : <CloudCheck size={17} />}
          </span>
          <span className="status-copy" role="status" aria-atomic="true">
            <span className="status-title">{title}</span>
            <span className="status-subtitle">{subtitle}</span>
          </span>
          <button
            type="button"
            className="status-sync"
            onClick={onSync}
            disabled={syncing || status.offline}
            aria-label="Sync mail now"
            title="Sync mail now"
          >
            <ArrowsClockwise
              size={16}
              className={syncing ? "is-spinning" : ""}
            />
          </button>
        </div>

        <div className="account-area" ref={accountMenuRef}>
          {menuOpen && (
            <div className="account-menu" role="menu" aria-label="Accounts">
              <GlassLayer />
              <div className="account-menu-label">Mailboxes</div>
              {accounts.map((account) => (
                <button
                  key={account.id}
                  type="button"
                  role="menuitemradio"
                  aria-checked={account.id === activeAccount?.id}
                  className="account-menu-item"
                  onClick={() => {
                    onSelectAccount(account.id);
                    setMenuOpen(false);
                  }}
                >
                  <Avatar
                    name={account.ownerName}
                    tone={3}
                    size={26}
                  />
                  <span className="account-menu-copy">
                    <strong>{account.label}</strong>
                    <small>{account.email}</small>
                  </span>
                  {account.id === activeAccount?.id && (
                    <Check size={15} weight="bold" className="account-menu-check" />
                  )}
                </button>
              ))}
              <div className="account-menu-divider" />
              <button
                type="button"
                role="menuitem"
                className="account-menu-item"
                onClick={() => {
                  setMenuOpen(false);
                  onOpenSettings("accounts");
                }}
              >
                <span className="account-menu-icon">
                  <Plus size={16} />
                </span>
                <span className="account-menu-copy">
                  <strong>Add a mailbox</strong>
                  <small>Connect IMAP + SMTP</small>
                </span>
              </button>
              <button
                type="button"
                role="menuitem"
                className="account-menu-item"
                onClick={() => {
                  setMenuOpen(false);
                  onOpenSettings("accounts");
                }}
              >
                <span className="account-menu-icon">
                  <GearSix size={16} />
                </span>
                <span className="account-menu-copy">
                  <strong>Account settings</strong>
                  <small>Servers, security, appearance</small>
                </span>
              </button>
            </div>
          )}

          <button
            type="button"
            className="account-card"
            onClick={() => setMenuOpen((open) => !open)}
            aria-haspopup="menu"
            aria-expanded={menuOpen}
          >
            <Avatar
              name={activeAccount?.ownerName ?? "Windhover"}
              tone={3}
              size={34}
            />
            <span className="account-copy">
              <strong>{activeAccount?.ownerName ?? "Loading..."}</strong>
              <small>{activeAccount?.email ?? ""}</small>
            </span>
            <CaretUpDown size={15} className="account-chevron" />
          </button>
        </div>
      </div>
    </aside>
  );
}


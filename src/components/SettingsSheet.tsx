import {
  Check,
  Laptop,
  LockKey,
  Moon,
  Plus,
  ShieldCheck,
  Sun,
  Trash,
  X,
} from "@phosphor-icons/react";
import {
  useState,
  type CSSProperties,
  type ReactNode,
} from "react";
import { api, errorMessage } from "../lib/api";
import { useLiquidTabs } from "../lib/liquidTabs";
import {
  COLOR_THEMES,
  getTheme,
  getThemeTokens,
  type ThemeId,
  type ThemeTokens,
} from "../lib/themes";
import type {
  Account,
  ResolvedTheme,
  SettingsTab,
  ThemePreference,
  ToastKind,
} from "../types";
import { Avatar } from "./Avatar";
import { ConnectMailbox } from "./ConnectMailbox";
import { GlassLayer } from "./GlassLayer";

interface SettingsSheetProps {
  initialTab: SettingsTab;
  accounts: Account[];
  activeAccountId: string;
  theme: ThemePreference;
  themeId: ThemeId;
  resolvedTheme: ResolvedTheme;
  onClose: () => void;
  onThemeChange: (theme: ThemePreference) => void;
  onThemeIdChange: (themeId: ThemeId) => void;
  onAccountAdded: (account: Account) => void;
  onAccountRemoved: (accountId: string) => void;
  onChooseAccount: (accountId: string) => void;
  onToast: (kind: ToastKind, message: string) => void;
}

const SHORTCUTS: { label: string; keys: string[] }[] = [
  { label: "Open command palette", keys: ["Ctrl", "K"] },
  { label: "Search mail", keys: ["/"] },
  { label: "Write a new message", keys: ["C"] },
  { label: "Next message", keys: ["J"] },
  { label: "Previous message", keys: ["K"] },
  { label: "Star the open message", keys: ["S"] },
  { label: "Move through folders (in sidebar)", keys: ["↑", "↓"] },
  { label: "Toggle read and unread", keys: ["U"] },
  { label: "Reply to the open message", keys: ["R"] },
  { label: "Archive the open message", keys: ["E"] },
  { label: "Move the open message to a folder", keys: ["M"] },
  { label: "Move the open message to Trash", keys: ["Delete"] },
  { label: "Send from the composer", keys: ["Ctrl", "Enter"] },
  { label: "Close a dialog or the composer", keys: ["Esc"] },
];

const MODE_OPTIONS: {
  id: ThemePreference;
  label: string;
  description: string;
  icon: ReactNode;
}[] = [
  {
    id: "light",
    label: "Light",
    description: "Bright and airy",
    icon: <Sun size={15} />,
  },
  {
    id: "dark",
    label: "Dark",
    description: "Deep and low-glare",
    icon: <Moon size={15} />,
  },
  {
    id: "system",
    label: "System",
    description: "Follow Windows",
    icon: <Laptop size={15} />,
  },
];

function previewVars(tokens: ThemeTokens): CSSProperties {
  return {
    "--pv-side": tokens.sidebar,
    "--pv-list": tokens["list-bg"],
    "--pv-reader": tokens.reader,
    "--pv-ink": tokens.ink,
    "--pv-line": tokens.line,
    "--pv-selected": tokens.selected,
    "--pv-accent": tokens.accent,
    "--pv-accent-soft": tokens["accent-soft"],
  } as CSSProperties;
}

function ThemePreview({
  tokens,
  glass = false,
}: {
  tokens: ThemeTokens;
  glass?: boolean;
}) {
  return (
    <span
      className={`theme-preview ${glass ? "is-glass" : ""}`}
      style={previewVars(tokens)}
      aria-hidden="true"
    >
      <span className="tp-side">
        <span className="tp-dot" />
        <span className="tp-side-line" />
        <span className="tp-side-line tp-side-line-short" />
        <span className="tp-side-line tp-side-line-short" />
      </span>
      <span className="tp-list">
        <span className="tp-list-title" />
        <span className="tp-msg is-active">
          <span className="tp-avatar" />
          <span className="tp-msg-lines">
            <span className="tp-msg-line is-strong" />
            <span className="tp-msg-line tp-msg-line-short" />
          </span>
        </span>
        <span className="tp-msg">
          <span className="tp-avatar" />
          <span className="tp-msg-lines">
            <span className="tp-msg-line is-strong" />
            <span className="tp-msg-line tp-msg-line-short" />
          </span>
        </span>
        <span className="tp-msg">
          <span className="tp-avatar" />
          <span className="tp-msg-lines">
            <span className="tp-msg-line is-strong" />
            <span className="tp-msg-line tp-msg-line-short" />
          </span>
        </span>
      </span>
      <span className="tp-main">
        <span className="tp-topline" />
        <span className="tp-title" />
        <span className="tp-line" />
        <span className="tp-line tp-line-short" />
        <span className="tp-accent" />
      </span>
    </span>
  );
}

export function SettingsSheet({
  initialTab,
  accounts,
  activeAccountId,
  theme,
  themeId,
  resolvedTheme,
  onClose,
  onThemeChange,
  onThemeIdChange,
  onAccountAdded,
  onAccountRemoved,
  onChooseAccount,
  onToast,
}: SettingsSheetProps) {
  const [tab, setTab] = useState<SettingsTab>(initialTab);
  const setSettingsTabsRef = useLiquidTabs<HTMLDivElement>(
    tab,
    '[role="tab"][aria-selected="true"]',
  );
  const [adding, setAdding] = useState(false);
  const [removingId, setRemovingId] = useState<string | null>(null);

  const removeAccount = async (account: Account) => {
    const confirmed = window.confirm(
      `Remove ${account.label}? Locally stored mail for this account will also be deleted.`,
    );
    if (!confirmed) return;
    setRemovingId(account.id);
    try {
      await api.removeAccount(account.id);
      onAccountRemoved(account.id);
    } catch (error) {
      onToast("error", errorMessage(error));
    } finally {
      setRemovingId(null);
    }
  };

  return (
    <div
      className="overlay overlay-sheet"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <section
        className="settings-sheet"
        role="dialog"
        aria-modal="true"
        aria-label="Settings"
      >
        <GlassLayer />
        <header className="settings-head">
          <div>
            <span className="settings-kicker">Windhover</span>
            <h2>Settings</h2>
          </div>
          <button
            type="button"
            className="icon-btn"
            onClick={onClose}
            aria-label="Close settings"
          >
            <X size={19} />
          </button>
        </header>

        <div
          className="settings-tabs"
          role="tablist"
          aria-label="Settings sections"
          ref={setSettingsTabsRef}
        >
          <span className="liquid-tab-indicator" aria-hidden="true" />
          {(
            [
              ["accounts", "Accounts"],
              ["appearance", "Appearance"],
              ["shortcuts", "Shortcuts"],
            ] as [SettingsTab, string][]
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              role="tab"
              aria-selected={tab === id}
              className={tab === id ? "is-active" : ""}
              onClick={() => setTab(id)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="settings-body" role="tabpanel">
          {tab === "accounts" && (
            <>
              <section className="settings-section">
                <h3>Your mailboxes</h3>
                <p className="settings-lead">
                  Read and send from more than one address.
                </p>
                <div className="settings-account-list">
                  {accounts.map((account) => (
                    <div
                      key={account.id}
                      className={`settings-account-card ${
                        account.id === activeAccountId ? "is-current" : ""
                      }`}
                    >
                      <Avatar
                        name={account.ownerName}
                        tone={3}
                        size={38}
                      />
                      <div className="settings-account-copy">
                        <div className="settings-account-title">
                          <strong>{account.label}</strong>
                          <span className="settings-badge">
                            {account.auth === "microsoft" ? "Microsoft" : "IMAP + SMTP"}
                          </span>
                          {account.id === activeAccountId && (
                            <span className="settings-badge settings-badge-current">
                              Current
                            </span>
                          )}
                        </div>
                        <span className="settings-account-email">
                          {account.ownerName} · {account.email}
                        </span>
                        <span className="settings-account-server">
                          {account.imapHost}:{account.imapPort} · {account.smtpHost}:
                          {account.smtpPort}
                        </span>
                      </div>
                      <div className="settings-account-actions">
                        {account.id !== activeAccountId && (
                          <button
                            type="button"
                            className="text-button"
                            onClick={() => onChooseAccount(account.id)}
                          >
                            Open
                          </button>
                        )}
                        <button
                          type="button"
                          className="icon-btn danger-icon"
                          onClick={() => void removeAccount(account)}
                          disabled={removingId === account.id}
                          aria-label={`Remove ${account.label}`}
                          title="Remove account"
                        >
                          <Trash size={16} />
                        </button>
                      </div>
                    </div>
                  ))}
                </div>
              </section>

              {!adding ? (
                <button
                  type="button"
                  className="btn-secondary add-account-trigger"
                  onClick={() => setAdding(true)}
                >
                  <Plus size={16} />
                  Add an account
                </button>
              ) : (
                <div className="add-account-form">
                  <div className="add-account-head">
                    <div>
                      <h3>Connect a mailbox</h3>
                      <p>Windhover tests the sign-in before saving anything.</p>
                    </div>
                    <button type="button" className="text-button" onClick={() => setAdding(false)}>
                      Cancel
                    </button>
                  </div>
                  <ConnectMailbox
                    onAdded={(account) => {
                      setAdding(false);
                      onAccountAdded(account);
                    }}
                  />
                </div>
              )}

              <div className="notice settings-notice">
                <ShieldCheck size={19} />
                <div>
                  <strong>Private by default.</strong>
                  <p>
                    IMAP uses implicit TLS. SMTP uses implicit TLS on port 465 and
                    STARTTLS on other ports. Passwords and sign-in tokens live in Windows
                    Credential Manager, never in the mail index.
                  </p>
                </div>
              </div>
            </>
          )}

          {tab === "appearance" && (
            <>
              <section className="settings-section">
                <h3>Mode</h3>
                <p className="settings-lead">
                  Choose Light, Dark or System, then pick a theme. Liquid Glass
                  adds real translucency, blur and floating panes; the other
                  palettes keep the same calm editorial layout.
                </p>
                <div
                  className="theme-grid mode-grid"
                  role="radiogroup"
                  aria-label="Appearance mode"
                >
                  {MODE_OPTIONS.map((option) => {
                    const active = theme === option.id;
                    const previewMode =
                      option.id === "system" ? resolvedTheme : option.id;
                    return (
                      <button
                        key={option.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        data-mode={option.id}
                        className={`theme-card mode-card ${active ? "is-active" : ""}`}
                        onClick={() => onThemeChange(option.id)}
                      >
                        <ThemePreview
                          tokens={getThemeTokens(themeId, previewMode)}
                          glass={getTheme(themeId).material === "glass"}
                        />
                        <span className="theme-card-label">
                          <span className="theme-card-name">
                            {option.icon}
                            {option.label}
                          </span>
                          {active && <Check size={14} weight="bold" />}
                        </span>
                        <span className="theme-card-description">
                          {option.description}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </section>

              <section className="settings-section color-themes-section">
                <div className="settings-section-heading">
                  <div>
                    <h3>Theme</h3>
                    <p className="settings-lead">
                      Now using <strong>{getTheme(themeId).name}</strong>:{" "}
                      {getTheme(themeId).tagline}
                    </p>
                  </div>
                  <span className="settings-badge">
                    {getTheme(themeId).material === "glass"
                      ? "Liquid Glass"
                      : "Windhover original"}
                  </span>
                </div>
                <div
                  className="theme-grid color-theme-grid"
                  role="radiogroup"
                  aria-label="Theme"
                >
                  {COLOR_THEMES.map((colorTheme) => {
                    const active = colorTheme.id === themeId;
                    return (
                      <button
                        key={colorTheme.id}
                        type="button"
                        role="radio"
                        aria-checked={active}
                        data-theme-id={colorTheme.id}
                        className={`theme-card color-theme-card ${
                          active ? "is-active" : ""
                        }`}
                        title={colorTheme.name}
                        onClick={() => onThemeIdChange(colorTheme.id)}
                      >
                        <ThemePreview
                          tokens={colorTheme.palette[resolvedTheme]}
                          glass={colorTheme.material === "glass"}
                        />
                        <span className="theme-card-label">
                          <span className="theme-card-name">{colorTheme.name}</span>
                          {active && <Check size={14} weight="bold" />}
                        </span>
                        <span className="theme-card-description">
                          {colorTheme.tagline}
                        </span>
                        <span
                          className={`theme-source ${
                            colorTheme.material === "glass" ? "is-glass" : ""
                          }`}
                        >
                          {colorTheme.material === "glass"
                            ? "Liquid Glass material"
                            : "Windhover palette"}
                        </span>
                      </button>
                    );
                  })}
                </div>
                <p className="theme-attribution">
                  Liquid Glass is Windhover's own layered glass material: real
                  backdrop blur, specular edge highlights and floating panes.
                  All five palettes are original Windhover designs.
                </p>
              </section>

              <section className="settings-section">
                <h3>Reading & privacy</h3>
                <div className="preference-row">
                  <span className="preference-icon" aria-hidden="true">
                    <ShieldCheck size={19} />
                  </span>
                  <div className="preference-copy">
                    <strong>Block remote images</strong>
                    <p>
                      Messages open without loading remote content. You can choose
                      Show images for one message at a time.
                    </p>
                  </div>
                  <span className="preference-pill">On by default</span>
                </div>
                <div className="preference-row">
                  <span className="preference-icon" aria-hidden="true">
                    <LockKey size={18} />
                  </span>
                  <div className="preference-copy">
                    <strong>Keep mail on this device</strong>
                    <p>
                      Your searchable index lives in the app data folder and works
                      without a connection. Windhover has no analytics or telemetry.
                    </p>
                  </div>
                  <span className="preference-pill">Offline ready</span>
                </div>
              </section>
            </>
          )}

          {tab === "shortcuts" && (
            <section className="settings-section">
              <h3>Keyboard shortcuts</h3>
              <p className="settings-lead">
                Single-key shortcuts work when you are not typing in a field. Use
                Ctrl+K from anywhere to jump to a command or a message.
              </p>
              <div className="shortcut-list">
                {SHORTCUTS.map((shortcut) => (
                  <div className="shortcut-row" key={shortcut.label}>
                    <span>{shortcut.label}</span>
                    <span className="shortcut-keys">
                      {shortcut.keys.map((key) => (
                        <kbd key={key}>{key}</kbd>
                      ))}
                    </span>
                  </div>
                ))}
              </div>
            </section>
          )}
        </div>

        <footer className="settings-foot">
          <span>Windhover 0.1.0 · MIT License</span>
          <span>Local-first mail for Windows</span>
        </footer>
      </section>
    </div>
  );
}

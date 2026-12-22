import { Minus, Moon, Square, Sun, X } from "@phosphor-icons/react";
import type { Account, ResolvedTheme } from "../types";
import { ConnectMailbox } from "./ConnectMailbox";

interface SignInScreenProps {
  /** False in a plain web browser, where there is no mail engine to talk to. */
  available: boolean;
  resolvedTheme: ResolvedTheme;
  onToggleTheme: () => void;
  onWindowAction: (action: "minimize" | "toggleMaximize" | "close") => void;
  onAdded: (account: Account) => void;
}

export function SignInScreen({
  available,
  resolvedTheme,
  onToggleTheme,
  onWindowAction,
  onAdded,
}: SignInScreenProps) {
  return (
    <>
      <header className="signin-bar" data-tauri-drag-region="">
        <button
          type="button"
          className="icon-btn"
          onClick={onToggleTheme}
          aria-label={resolvedTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"}
        >
          {resolvedTheme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
        </button>
        <div className="window-controls" aria-label="Window controls">
          <button
            type="button"
            className="window-btn"
            onClick={() => onWindowAction("minimize")}
            aria-label="Minimize window"
          >
            <Minus size={13} weight="bold" />
          </button>
          <button
            type="button"
            className="window-btn"
            onClick={() => onWindowAction("toggleMaximize")}
            aria-label="Maximize or restore window"
          >
            <Square size={11} weight="bold" />
          </button>
          <button
            type="button"
            className="window-btn window-btn-close"
            onClick={() => onWindowAction("close")}
            aria-label="Close window"
          >
            <X size={14} weight="bold" />
          </button>
        </div>
      </header>
      <main className="signin-scroll">
        <section className="signin-card">
          <h1>Sign in to Windhover</h1>
          {available ? (
            <>
              <p className="connect-help">
                Connect a mailbox to start. Mail is stored on this computer and sign-in
                details in Windows Credential Manager.
              </p>
              <ConnectMailbox onAdded={onAdded} />
            </>
          ) : (
            <p className="connect-help">
              Windhover runs as a desktop app. Start the Windows app to connect a mailbox.
            </p>
          )}
        </section>
      </main>
    </>
  );
}

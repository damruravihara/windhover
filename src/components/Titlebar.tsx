import {
  GearSix,
  List,
  LockKey,
  MagnifyingGlass,
  Minus,
  Moon,
  Square,
  Sun,
  X,
} from "@phosphor-icons/react";
import type { RefObject } from "react";
import type { ResolvedTheme } from "../types";
import { GlassLayer } from "./GlassLayer";

interface TitlebarProps {
  query: string;
  searchInputRef: RefObject<HTMLInputElement | null>;
  searching: boolean;
  resolvedTheme: ResolvedTheme;
  onQueryChange: (value: string) => void;
  onClearQuery: () => void;
  onOpenSettings: () => void;
  onToggleTheme: () => void;
  onOpenSidebar: () => void;
  onWindowAction: (action: "minimize" | "toggleMaximize" | "close") => void;
}

export function Titlebar({
  query,
  searchInputRef,
  searching,
  resolvedTheme,
  onQueryChange,
  onClearQuery,
  onOpenSettings,
  onToggleTheme,
  onOpenSidebar,
  onWindowAction,
}: TitlebarProps) {
  return (
    <header className="topbar" data-tauri-drag-region="">
      <GlassLayer />
      <button
        type="button"
        className="icon-btn mobile-menu-button"
        onClick={onOpenSidebar}
        aria-label="Open navigation"
      >
        <List size={20} />
      </button>

      <div className="search-field">
        <MagnifyingGlass size={17} aria-hidden="true" />
        <input
          ref={searchInputRef}
          id="mail-search"
          type="search"
          value={query}
          onChange={(event) => onQueryChange(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Escape") {
              event.stopPropagation();
              if (query) onClearQuery();
              else searchInputRef.current?.blur();
            }
          }}
          placeholder="Search mail, people, or words..."
          aria-label="Search mail"
          autoComplete="off"
          spellCheck={false}
        />
        {searching && <span className="search-pulse" aria-label="Searching" />}
        {query ? (
          <button
            type="button"
            className="search-clear"
            onClick={onClearQuery}
            aria-label="Clear search"
          >
            <X size={13} weight="bold" />
          </button>
        ) : (
          <kbd className="search-kbd" title="Press / to search">
            /
          </kbd>
        )}
      </div>

      <div className="topbar-actions">
        <span className="local-pill" title="Mail is indexed on this device">
          <LockKey size={14} />
          Local index
        </span>
        <button
          type="button"
          className="icon-btn"
          onClick={onToggleTheme}
          aria-label={
            resolvedTheme === "dark" ? "Switch to light theme" : "Switch to dark theme"
          }
          title={resolvedTheme === "dark" ? "Light theme" : "Dark theme"}
        >
          {resolvedTheme === "dark" ? <Sun size={18} /> : <Moon size={18} />}
        </button>
        <button
          type="button"
          className="icon-btn"
          onClick={onOpenSettings}
          aria-label="Open settings"
          title="Settings"
        >
          <GearSix size={18} />
        </button>
        <div className="window-controls" aria-label="Window controls">
          <button
            type="button"
            className="window-btn"
            onClick={() => onWindowAction("minimize")}
            aria-label="Minimize window"
            title="Minimize"
          >
            <Minus size={13} weight="bold" />
          </button>
          <button
            type="button"
            className="window-btn"
            onClick={() => onWindowAction("toggleMaximize")}
            aria-label="Maximize or restore window"
            title="Maximize"
          >
            <Square size={11} weight="bold" />
          </button>
          <button
            type="button"
            className="window-btn window-btn-close"
            onClick={() => onWindowAction("close")}
            aria-label="Close window"
            title="Close"
          >
            <X size={14} weight="bold" />
          </button>
        </div>
      </div>
    </header>
  );
}


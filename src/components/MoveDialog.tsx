import { FolderOpen, FolderSimple, X } from "@phosphor-icons/react";
import { useLayoutEffect, useRef, useState } from "react";
import { ALL_VIEWS } from "../lib/folders";
import type { FolderInfo } from "../types";
import { GlassLayer } from "./GlassLayer";

interface MoveDialogProps {
  current: string;
  folders: FolderInfo[];
  onClose: () => void;
  onMove: (folder: string) => void;
}

export function MoveDialog({ current, folders, onClose, onMove }: MoveDialogProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [query, setQuery] = useState("");
  const [highlight, setHighlight] = useState(0);
  const needle = query.trim().toLocaleLowerCase();
  const choices = [
    ...ALL_VIEWS.filter(({ id }) => id !== "starred" && id !== "drafts"),
    ...folders.map(({ id, name }) => ({ id, label: name })),
  ].filter(({ id, label }) => id !== current && label.toLocaleLowerCase().includes(needle));
  const active = Math.min(highlight, choices.length - 1);

  useLayoutEffect(() => {
    const element = dialog.current!;
    element.showModal();
    return () => element.close();
  }, []);

  useLayoutEffect(() => {
    dialog.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
  }, [active, query]);

  return (
    <dialog
      ref={dialog}
      className="move-dialog"
      aria-label="Move to folder"
      onCancel={onClose}
      onClick={(event) => {
        if (event.target === event.currentTarget) onClose();
      }}
    >
      <div className="palette">
        <GlassLayer />
        <div className="palette-input-row">
          <FolderOpen size={20} />
          <input
            role="combobox"
            aria-label="Find a folder"
            aria-expanded="true"
            aria-controls="move-folders"
            aria-activedescendant={active >= 0 ? `move-option-${active}` : undefined}
            placeholder="Move to folder..."
            autoComplete="off"
            spellCheck={false}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setHighlight(0);
            }}
            onKeyDown={(event) => {
              if (event.nativeEvent.isComposing || !choices.length) return;
              if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                event.preventDefault();
                const step = event.key === "ArrowDown" ? 1 : -1;
                setHighlight((active + step + choices.length) % choices.length);
              } else if (event.key === "Enter") {
                event.preventDefault();
                onMove(choices[active].id);
              }
            }}
          />
          <button type="button" className="icon-btn" aria-label="Cancel move" onClick={onClose}>
            <X size={17} />
          </button>
        </div>
        <div className="palette-body" id="move-folders" role="listbox" aria-label="Folders">
          {choices.map(({ id, label }, index) => (
            <div
              key={id}
              id={`move-option-${index}`}
              role="option"
              aria-selected={index === active}
              className={`palette-item ${index === active ? "is-active" : ""}`}
              onMouseDown={(event) => event.preventDefault()}
              onMouseMove={() => setHighlight(index)}
              onClick={() => onMove(id)}
            >
              <span className="pi-icon"><FolderSimple size={17} /></span>
              <bdi className="pi-title" title={label}>{label}</bdi>
            </div>
          ))}
        </div>
        {!choices.length && <div className="palette-empty" role="status">No matching folders</div>}
        <div className="palette-foot">
          <span><kbd>↑</kbd><kbd>↓</kbd> Choose</span>
          <span><kbd>Enter</kbd> Move</span>
          <span><kbd>Esc</kbd> Cancel</span>
        </div>
      </div>
    </dialog>
  );
}

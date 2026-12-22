import { CheckCircle, Info, WarningCircle, X } from "@phosphor-icons/react";
import type { ToastMessage } from "../types";
import { GlassLayer } from "./GlassLayer";

interface ToastsProps {
  toasts: ToastMessage[];
  onDismiss: (id: number) => void;
}

export function Toasts({ toasts, onDismiss }: ToastsProps) {
  return (
    <div className="toasts" aria-live="polite" aria-atomic="false">
      {toasts.map((toast) => (
        <div key={toast.id} className={`toast toast-${toast.kind}`} role="status">
          <GlassLayer />
          {toast.kind === "success" && <CheckCircle size={17} weight="fill" />}
          {toast.kind === "info" && <Info size={17} weight="fill" />}
          {toast.kind === "error" && <WarningCircle size={17} weight="fill" />}
          <span>{toast.message}</span>
          <button
            type="button"
            className="toast-close"
            onClick={() => onDismiss(toast.id)}
            aria-label="Dismiss notification"
          >
            <X size={12} weight="bold" />
          </button>
        </div>
      ))}
    </div>
  );
}


import type { Account, Attachment, MessageSummary } from "../types";
import { labelName } from "./folders";

const DAY = 86_400_000;

function startOfDay(date: Date): number {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate()).getTime();
}

// Keep the formatters across list renders while relative labels update.
const listTime = new Intl.DateTimeFormat("en-US", { hour: "numeric", minute: "2-digit" });
const listWeekday = new Intl.DateTimeFormat("en-US", { weekday: "short" });
const listDate = new Intl.DateTimeFormat("en-US", { month: "short", day: "numeric" });
const listDateWithYear = new Intl.DateTimeFormat("en-US", {
  month: "short", day: "numeric", year: "numeric",
});

export function formatListTime(timestamp: number, now = new Date()): string {
  const date = new Date(timestamp);
  const today = startOfDay(now);
  const messageDay = startOfDay(date);

  if (messageDay === today) {
    const minutes = Math.max(1, Math.floor((now.getTime() - timestamp) / 60_000));
    if (minutes < 60) {
      return `${minutes}m`;
    }
    return listTime.format(date);
  }
  if (today - messageDay === DAY) {
    return "Yesterday";
  }
  if (today - messageDay < 7 * DAY && today - messageDay > 0) {
    return listWeekday.format(date);
  }
  if (date.getFullYear() !== now.getFullYear()) {
    return listDateWithYear.format(date);
  }
  return listDate.format(date);
}

export function formatFullDate(timestamp: number): string {
  const date = new Date(timestamp);
  const sameYear = date.getFullYear() === new Date().getFullYear();
  return date.toLocaleString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
    year: sameYear ? undefined : "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}

export function groupLabel(timestamp: number, now = new Date()): string {
  const date = new Date(timestamp);
  const today = startOfDay(now);
  const messageDay = startOfDay(date);
  const difference = today - messageDay;
  if (difference <= 0) {
    return "Today";
  }
  if (difference === DAY) {
    return "Yesterday";
  }
  if (difference < 7 * DAY) {
    return "Earlier this week";
  }
  return "Older";
}

export function formatSyncStatus(timestamp: number | null, now = Date.now()): string {
  if (!timestamp) {
    return "Local index ready";
  }
  const minutes = Math.floor((now - timestamp) / 60_000);
  if (minutes < 1) {
    return "Synced just now";
  }
  if (minutes < 60) {
    return `Synced ${minutes}m ago`;
  }
  const hours = Math.floor(minutes / 60);
  if (hours < 24) {
    return `Synced ${hours}h ago`;
  }
  return `Synced ${new Date(timestamp).toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
  })}`;
}

export function initials(name: string): string {
  const cleaned = name.trim().replace(/[^\p{L}\p{N}\s'&-]/gu, " ");
  if (!cleaned) {
    return "?";
  }
  const words = cleaned.split(/\s+/).filter(Boolean);
  if (words.length === 1) {
    return Array.from(words[0]).slice(0, 2).join("").toUpperCase();
  }
  return `${Array.from(words[0])[0] ?? ""}${Array.from(words[words.length - 1])[0] ?? ""}`.toUpperCase();
}

export function displaySender(message: MessageSummary, account?: Account | null): string {
  if (account && message.fromEmail.toLowerCase() === account.email.toLowerCase()) {
    return message.to[0]?.name || message.to[0]?.email || "No recipient";
  }
  return message.fromName || message.fromEmail || "Unknown sender";
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) {
    return "0 KB";
  }
  if (bytes < 1024) {
    return `${bytes} B`;
  }
  if (bytes < 1024 * 1024) {
    return `${Math.round(bytes / 1024)} KB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}

export function attachmentKind(attachment: Attachment): "pdf" | "sheet" | "doc" | "image" | "file" {
  const mime = attachment.mime.toLowerCase();
  const name = attachment.name.toLowerCase();
  if (mime.includes("pdf") || name.endsWith(".pdf")) return "pdf";
  if (mime.includes("csv") || mime.includes("sheet") || name.endsWith(".csv") || name.endsWith(".xlsx")) return "sheet";
  if (mime.includes("image/")) return "image";
  if (mime.includes("word") || mime.includes("text/") || name.endsWith(".docx") || name.endsWith(".md")) return "doc";
  return "file";
}

export function summaryLine(view: string, count: number, unread: number, query: string, resultCount: number): string {
  if (query) {
    return resultCount === 1 ? "1 result" : `${resultCount} results`;
  }
  if (view === "starred") {
    return count === 1 ? "1 starred message" : `${count} starred messages`;
  }
  if (unread > 0) {
    return `${unread} unread · ${count} ${count === 1 ? "message" : "messages"}`;
  }
  return count === 1 ? "1 message" : `${count} messages`;
}

export function describeLabels(labels: string[]): string {
  return labels.map(labelName).join(", ");
}


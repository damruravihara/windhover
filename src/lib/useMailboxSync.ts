import { useEffect, useRef, useState } from "react";
import type { Account, SyncReport } from "../types";
import { api, errorMessage } from "./api";

const TICK_MS = 10_000;
const INBOX_MS = 2 * 60_000;
const FULL_MS = 15 * 60_000;
const RETURN_MS = 30_000;
const RETRY_MS = [30_000, 60_000, 120_000, 240_000, 300_000];

type Reason = "startup" | "timer" | "focus" | "online" | "manual";
type Issue = "failed" | "pending" | "signin";

interface Mailbox {
  running: boolean;
  reconnect: boolean;
  started: number;
  fullDue: number;
  failures: number;
  retryAt: number;
  issue?: Issue;
}

export interface SyncStatus {
  offline: boolean;
  running: boolean;
  issue?: Issue;
  retryAt?: number;
}

export function useMailboxSync(
  accounts: Account[],
  activeId: string,
  onInbox: (account: Account, reason: Reason) => void,
  onReport: (account: Account, report: SyncReport, reason: Reason, inboxShown: boolean) => void,
  onProblem: (message: string) => void,
) {
  const [offline, setOffline] = useState(() => !navigator.onLine);
  const [statuses, setStatuses] = useState<Record<string, Mailbox>>({});
  const mailboxes = useRef(new Map<string, Mailbox>());
  const callbacks = useRef({ onInbox, onReport, onProblem });
  callbacks.current = { onInbox, onReport, onProblem };

  const check = async (account: Account, reason: Reason) => {
    const { id } = account;
    const box = mailboxes.current.get(id);
    if (!box || !navigator.onLine) return;
    if (box.running) {
      // An old request may still be timing out when the network comes back.
      if (reason === "online") box.reconnect = true;
      return;
    }
    const now = Date.now();
    if (reason !== "manual" && box.issue === "signin") return;
    if (reason === "timer" || reason === "focus") {
      const interval = reason === "focus" ? RETURN_MS : INBOX_MS;
      const due = box.issue ? box.retryAt : box.started + interval;
      // Hidden windows tick about once a minute. A tick that lands just short of the
      // due time has to count, or the check waits for another whole minute.
      const early = reason === "timer" ? TICK_MS / 2 : 0;
      if (now + early < due) return;
    }
    const full = reason === "manual" || reason === "online" || now >= box.fullDue;
    const publish = () => {
      const snapshot = { ...box };
      setStatuses((previous) => ({ ...previous, [id]: snapshot }));
    };
    box.running = true;
    box.started = now;
    publish();

    const fail = (issue: Issue, message: string) => {
      if (navigator.onLine && (box.issue !== issue || reason === "manual")) {
        callbacks.current.onProblem(`${account.label}: ${message}`);
      }
      box.issue = issue;
      box.retryAt = Date.now() + RETRY_MS[Math.min(box.failures, RETRY_MS.length - 1)];
      box.failures++;
      if (full) box.fullDue = 0;
    };
    let inboxShown = false;
    try {
      const report = await api.syncAccount(id, !full, () => {
        // The signal and the report travel separately and may swap places.
        if (mailboxes.current.get(id) !== box || !box.running) return;
        inboxShown = true;
        callbacks.current.onInbox(account, reason);
      });
      if (mailboxes.current.get(id) !== box) return;
      // A failed pull may already have committed a batch that the retry skips.
      const refresh = box.issue === "failed";
      if (report.pushError) {
        fail("pending", `Some changes are still on this device. ${report.pushError}`);
      } else {
        box.issue = undefined;
        box.failures = 0;
        if (full) box.fullDue = now + FULL_MS;
      }
      callbacks.current.onReport(
        account, refresh ? { ...report, changed: true } : report, reason, inboxShown,
      );
    } catch (error) {
      if (mailboxes.current.get(id) !== box) return;
      const rejected = error && typeof error === "object" && "needsSignIn" in error
        && error.needsSignIn === true;
      fail(rejected ? "signin" : "failed", errorMessage(error));
    } finally {
      if (mailboxes.current.get(id) === box) {
        box.running = false;
        publish();
        if (box.reconnect) {
          box.reconnect = false;
          void check(account, "online");
        }
      }
    }
  };

  useEffect(() => {
    const boxes = mailboxes.current;
    for (const id of boxes.keys()) {
      if (!accounts.some((account) => account.id === id)) boxes.delete(id);
    }
    if (!accounts.length) return;
    setOffline(!navigator.onLine);
    for (const account of accounts) {
      if (boxes.has(account.id)) continue;
      boxes.set(account.id, {
        running: false, reconnect: false, started: 0, fullDue: 0, failures: 0, retryAt: 0,
      });
      void check(account, "startup");
    }
    const run = (reason: Reason) => {
      for (const account of accounts) void check(account, reason);
    };
    const focus = () => run("focus");
    const disconnect = () => setOffline(true);
    const reconnect = () => {
      setOffline(false);
      run("online");
    };
    const timer = window.setInterval(() => run("timer"), TICK_MS);
    window.addEventListener("focus", focus);
    window.addEventListener("offline", disconnect);
    window.addEventListener("online", reconnect);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", focus);
      window.removeEventListener("offline", disconnect);
      window.removeEventListener("online", reconnect);
    };
  }, [accounts]);

  const box = statuses[activeId];
  const status: SyncStatus = {
    offline,
    running: box?.running ?? false,
    issue: box?.issue,
    retryAt: box?.retryAt,
  };
  const syncNow = () => {
    const account = accounts.find((entry) => entry.id === activeId);
    if (offline) onProblem("You are offline. Mail will sync when you reconnect.");
    else if (account) void check(account, "manual");
  };
  return { status, syncNow };
}

import { useMemo, useState } from "react";
import type { MessageSummary } from "../types";

const PREFERENCE = "windhover.conversations";

export interface ConversationRow {
  message: MessageSummary;
  // Only the first row has the disclosure button and counts the group.
  members?: MessageSummary[];
  expanded?: boolean;
  nested?: boolean;
}

/** Link chains in either arrival order, even when the root isn't downloaded.
 * Entries arrive newest first. Never use the subject as an identifier. */
function groupMessages(messages: MessageSummary[]): MessageSummary[][] | null {
  let linked = false;
  const parents = messages.map((_, index) => index);
  const root = (index: number) => {
    while (parents[index] !== index) {
      parents[index] = parents[parents[index]];
      index = parents[index];
    }
    return index;
  };
  const owners = new Map<string, number>();
  messages.forEach((message, index) => {
    if (message.folder === "drafts") return;
    for (const header of message.threadIds) {
      const key = message.accountId + "\0" + header;
      const owner = owners.get(key);
      if (owner === undefined) owners.set(key, index);
      else if (owner !== index) {
        linked = true;
        parents[root(index)] = root(owner);
      }
    }
  });
  // Skip the group map and per-message arrays for a page of unrelated mail.
  if (!linked) return null;
  const groups = new Map<number, MessageSummary[]>();
  messages.forEach((message, index) => {
    const key = root(index);
    const group = groups.get(key);
    if (group) group.push(message);
    else groups.set(key, [message]);
  });
  return [...groups.values()];
}

export function useConversations(messages: MessageSummary[], selectedId: string | null, available: boolean) {
  const [enabled, setEnabled] = useState(() => {
    try {
      return localStorage.getItem(PREFERENCE) !== "off";
    } catch {
      return true;
    }
  });
  const [open, setOpen] = useState(new Set<string>());
  const groups = useMemo(
    () => available && enabled ? groupMessages(messages) : null,
    [messages, available, enabled],
  );
  // Flat lists do not change shape when the reader selection moves.
  const groupedSelection = groups ? selectedId : null;
  const rows = useMemo(() => {
    if (!groups) return messages.map((message): ConversationRow => ({ message }));
    const rows: ConversationRow[] = [];
    for (const members of groups) {
      if (members.length === 1) {
        rows.push({ message: members[0] });
        continue;
      }
      const expanded = members.some((message) => open.has(message.id));
      // Collapsing around an older selection must not change the open message.
      const selected = !expanded && members.find((message) => message.id === groupedSelection);
      rows.push({ message: selected || members[0], members, expanded });
      if (expanded) {
        for (const message of members.slice(1)) rows.push({ message, nested: true });
      }
    }
    return rows;
  }, [groups, messages, open, groupedSelection]);

  function toggleGroup(members: MessageSummary[]) {
    setOpen((previous) => {
      const next = new Set(previous);
      const close = members.some((message) => previous.has(message.id));
      for (const message of members) {
        if (close) next.delete(message.id);
        else next.add(message.id);
      }
      return next;
    });
  }

  function toggleEnabled() {
    setEnabled(!enabled);
    try {
      localStorage.setItem(PREFERENCE, enabled ? "off" : "on");
    } catch {
      // The choice still applies to this window.
    }
  }

  return { rows, enabled, toggleEnabled, toggleGroup };
}

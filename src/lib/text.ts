import type { MessageDetail } from "../types";
import { formatFullDate } from "./format";
import { formatContact } from "./contacts";

const HIDDEN = new Set(["STYLE", "SCRIPT", "TITLE", "HEAD", "TEMPLATE"]);
const BLOCKS = new Set([
  "ADDRESS", "ARTICLE", "BLOCKQUOTE", "DD", "DIV", "DL", "DT", "FIGURE", "FOOTER", "H1", "H2",
  "H3", "H4", "H5", "H6", "HEADER", "HR", "LI", "MAIN", "OL", "P", "PRE", "SECTION", "TABLE",
  "TR", "UL",
]);

/** Readable text with its line breaks. The parsed document is inert. */
export function htmlToText(html: string): string {
  const source = new DOMParser().parseFromString(html, "text/html");
  // Finished lines stay apart from the open one. Looking back over all the
  // text at every element froze the app on long messages.
  const lines: string[] = [];
  let line = "";
  let atGap = true; // The open line is empty or ends in a space.
  const endLine = () => {
    lines.push(line.trimEnd());
    line = "";
    atGap = true;
  };
  const newLine = () => {
    if (line.trim()) endLine();
  };
  const walk = (node: Node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      const words = (node.textContent ?? "").replace(/[\s\u00a0]+/g, " ");
      const added = atGap ? words.trimStart() : words;
      if (added) {
        line += added;
        atGap = added.endsWith(" ");
      }
      return;
    }
    if (!(node instanceof Element) || HIDDEN.has(node.tagName)) return;
    if (node.tagName === "BR") {
      endLine();
      return;
    }
    const block = BLOCKS.has(node.tagName);
    if (block) newLine();
    node.childNodes.forEach(walk);
    if (block) newLine();
    if (node.tagName === "P" && lines.at(-1) !== "") endLine();
    if ((node.tagName === "TD" || node.tagName === "TH") && !atGap) {
      line += " ";
      atGap = true;
    }
  };
  walk(source.body);
  endLine();
  return lines.join("\n").replace(/\n{3,}/g, "\n\n").trim();
}

/** The message as plain text. Text taken from HTML for search has no lines. */
export function messageText(detail: MessageDetail): string {
  return detail.bodyText.trim().includes("\n") || !detail.bodyHtml
    ? detail.bodyText.trim()
    : htmlToText(detail.bodyHtml);
}

export function quotedReply(detail: MessageDetail): string {
  const quote = messageText(detail)
    .split("\n")
    .map((line) => (line.startsWith(">") ? `>${line}` : `> ${line}`.trimEnd()))
    .join("\n");
  const sender = formatContact({ name: detail.fromName, email: detail.fromEmail });
  return `\n\nOn ${formatFullDate(detail.timestamp)}, ${sender} wrote:\n${quote}`;
}

export function forwardedBody(detail: MessageDetail): string {
  return [
    "",
    "",
    "---------- Forwarded message ----------",
    `From: ${detail.fromName} <${detail.fromEmail}>`,
    `Date: ${formatFullDate(detail.timestamp)}`,
    `Subject: ${detail.subject}`,
    `To: ${detail.to.map(formatContact).join(", ")}`,
    "",
    messageText(detail),
  ].join("\n");
}

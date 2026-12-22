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
  let text = "";
  const newLine = () => {
    text = text.replace(/[ \t]+$/, "");
    if (text && !text.endsWith("\n")) text += "\n";
  };
  const walk = (node: Node) => {
    if (node.nodeType === Node.TEXT_NODE) {
      const words = (node.textContent ?? "").replace(/[\s\u00a0]+/g, " ");
      text += /(^|\s)$/.test(text) ? words.trimStart() : words;
      return;
    }
    if (!(node instanceof Element) || HIDDEN.has(node.tagName)) return;
    if (node.tagName === "BR") {
      text = `${text.replace(/[ \t]+$/, "")}\n`;
      return;
    }
    const block = BLOCKS.has(node.tagName);
    if (block) newLine();
    node.childNodes.forEach(walk);
    if (block) newLine();
    if (node.tagName === "P" && !text.endsWith("\n\n")) text += "\n";
    if ((node.tagName === "TD" || node.tagName === "TH") && !/\s$/.test(text)) text += " ";
  };
  walk(source.body);
  return text.replace(/[ \t]+\n/g, "\n").replace(/\n{3,}/g, "\n\n").trim();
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

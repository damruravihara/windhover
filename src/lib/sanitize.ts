import DOMPurify from "dompurify";

export interface SanitizedEmail {
  html: string;
  blockedImages: number;
  inlineIds: string[];
  missingInline: boolean;
  /** The sender styled it: `html` is then a whole document for a sandboxed frame. */
  designed: boolean;
}

const REMOTE = /^\s*(https?:)?\/\//i;
const REMOTE_CSS = /url\(\s*['"]?\s*(https?:)?\/\//i;
const DESIGN = "style, [style], [bgcolor], [background], font, center, table:not([data-table])";

function isDataTable(table: HTMLTableElement): boolean {
  const layoutHints = ["width", "align", "cellpadding", "cellspacing"];
  if (table.querySelector("table") || layoutHints.some((name) => table.hasAttribute(name))) {
    return false;
  }
  const rows = Array.from(table.rows);
  return rows.length > 1 && rows.every((row) => row.cells.length > 1);
}

function cleanDocument(rawHtml: string) {
  return DOMPurify.sanitize(rawHtml, {
    USE_PROFILES: { html: true },
    WHOLE_DOCUMENT: true,
    FORBID_TAGS: [
      "map",
      "area",
      "script",
      "iframe",
      "frame",
      "object",
      "embed",
      "form",
      "input",
      "button",
      "textarea",
      "select",
      "option",
      "link",
      "meta",
      "base",
      "svg",
      "math",
      "video",
      "audio",
      "source",
      "canvas",
      "dialog",
    ],
    FORBID_ATTR: [
      "srcset",
      "sizes",
      "poster",
      "formaction",
      "ping",
      "autofocus",
    ],
    ALLOW_DATA_ATTR: false,
    ALLOW_ARIA_ATTR: false,
  });
}

/**
 * Mail HTML is untrusted input. Scripts, forms, embedded frames and media are
 * always removed. Mail with its own design keeps its styles and is shown in a
 * frame that cannot run scripts, whose policy blocks remote content until the
 * reader allows it. Plain mail takes Windhover's typography.
 */
export function sanitizeEmail(
  rawHtml: string,
  allowRemoteImages: boolean,
  embedded?: Map<string, string>,
): SanitizedEmail {
  let clean: string;
  try {
    clean = cleanDocument(rawHtml);
  } finally {
    // The shared sanitizer's diagnostic list otherwise keeps discarded DOM
    // nodes and their owner document alive until another message is opened.
    DOMPurify.removed.length = 0;
  }
  const document = new DOMParser().parseFromString(clean, "text/html");
  let blockedImages = 0;
  const inlineIds = new Set<string>();
  let missingInline = false;
  // Repeated references must not turn one large image into unbounded HTML.
  let remaining = 8 * 1024 * 1024;

  document.body.querySelectorAll("a").forEach((anchor) => {
    const href = (anchor.getAttribute("href") ?? "").trim();
    if (/^(https?:|mailto:)/i.test(href)) {
      anchor.setAttribute("rel", "noopener noreferrer nofollow");
      anchor.setAttribute("target", "_blank");
    } else {
      anchor.removeAttribute("href");
    }
  });

  document.body.querySelectorAll("img").forEach((image) => {
    const source = (image.getAttribute("src") ?? "").trim();
    if (/^cid:/i.test(source)) {
      image.removeAttribute("src");
      let id = source.slice(4);
      try {
        id = decodeURIComponent(id);
      } catch {
        // Some senders use a literal percent sign in the Content-ID.
      }
      id = id.trim().replace(/^<|>$/g, "");
      if (!id || id.length > 512) return;
      if (inlineIds.size < 32) inlineIds.add(id);
      const data = embedded?.get(id);
      if (data && data.length <= remaining) {
        remaining -= data.length;
        image.setAttribute("loading", "lazy");
        image.setAttribute("src", data);
      } else {
        missingInline = true;
      }
      return;
    }
    const isRemote = REMOTE.test(source);
    if (isRemote && !allowRemoteImages) {
      image.removeAttribute("src");
      image.removeAttribute("srcset");
      image.setAttribute("data-blocked-image", "true");
      if (!image.getAttribute("alt")) {
        // The banner explains; repeating it on every spacer and logo is noise.
        image.setAttribute("alt", "");
      }
      blockedImages += 1;
    } else {
      image.setAttribute("loading", "lazy");
      image.setAttribute("referrerpolicy", "no-referrer");
      image.removeAttribute("data-blocked-image");
    }
  });

  // Most tables in mail only lay out the page and are nested several deep. Only
  // ones that look like real data get Windhover's ruled, two-column styling.
  document.body.querySelectorAll("table").forEach((table) => {
    if (isDataTable(table)) {
      table.setAttribute("data-table", "true");
    } else {
      table.setAttribute("role", "presentation");
    }
  });

  const designed = document.querySelector(DESIGN) !== null;
  const status = { designed, inlineIds: [...inlineIds], missingInline };
  if (!designed) {
    // Class and ID names must not reach the app's own stylesheet.
    document.body.querySelectorAll("[class], [id]").forEach((element) => {
      element.removeAttribute("class");
      element.removeAttribute("id");
    });
    return { html: document.body.innerHTML, ...status, blockedImages };
  }

  if (!allowRemoteImages) {
    document.querySelectorAll("[background]").forEach((element) => {
      if (REMOTE.test(element.getAttribute("background") ?? "")) {
        element.removeAttribute("background");
        blockedImages += 1;
      }
    });
    document.querySelectorAll("style, [style]").forEach((element) => {
      const css = element.getAttribute("style") ?? element.textContent ?? "";
      if (REMOTE_CSS.test(css)) blockedImages += 1;
    });
  }
  return { html: frameDocument(document, allowRemoteImages), ...status, blockedImages };
}

function frameDocument(source: Document, allowRemoteImages: boolean): string {
  const images = allowRemoteImages ? "data: https:" : "data:";
  const policy = `default-src 'none'; style-src 'unsafe-inline'; img-src ${images}; base-uri 'none'; form-action 'none'`;
  const wrapper = source.createElement("div");
  wrapper.id = "windhover-mail";
  wrapper.append(...Array.from(source.body.childNodes));
  source.body.append(wrapper);
  const base = [
    "html, body { margin: 0; padding: 0; }",
    "body { background: #fff; color: #1f1f1f; font: 14px/1.5 'Segoe UI', sans-serif; overflow-wrap: break-word; }",
    "img { max-width: 100%; }",
    ".windhover-dark img { filter: invert(1) hue-rotate(180deg); }",
    "#windhover-mail { display: flow-root; padding: 16px; }",
  ].join("\n");
  // After the sender's styles: templates often stretch the page to 100%.
  const reset =
    ":root, :root > body, #windhover-mail { height: auto !important; min-height: 0 !important; }";
  // The policy comes first so it also governs the sender's own styles.
  return `<!doctype html><html><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${policy}"><style>${base}</style>${source.head.innerHTML}<style>${reset}</style></head>${source.body.outerHTML}</html>`;
}


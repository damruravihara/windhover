// WCAG contrast guard for every theme and both modes.
// Run with: node scripts/check-contrast.mjs

import { readFileSync } from "node:fs";
import { dirname, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const catalog = JSON.parse(readFileSync(resolve(root, "shared/themes.json"), "utf8"));

function parseColor(input) {
  if (input && typeof input === "object" && "r" in input) {
    return input;
  }
  if (input.startsWith("#")) {
    const hex = input.slice(1);
    return {
      r: parseInt(hex.slice(0, 2), 16),
      g: parseInt(hex.slice(2, 4), 16),
      b: parseInt(hex.slice(4, 6), 16),
      a: 1,
    };
  }
  const match = input.match(
    /^rgba?\(\s*([\d.]+)\s*,\s*([\d.]+)\s*,\s*([\d.]+)(?:\s*,\s*([\d.]+))?\s*\)$/i,
  );
  if (!match) throw new Error(`Cannot parse color: ${input}`);
  return {
    r: Number(match[1]),
    g: Number(match[2]),
    b: Number(match[3]),
    a: match[4] === undefined ? 1 : Number(match[4]),
  };
}

function composite(foreground, background) {
  const fg = parseColor(foreground);
  const bg = parseColor(background);
  if (bg.a < 1) throw new Error(`Base color must be opaque: ${background}`);
  return {
    r: fg.r * fg.a + bg.r * (1 - fg.a),
    g: fg.g * fg.a + bg.g * (1 - fg.a),
    b: fg.b * fg.a + bg.b * (1 - fg.a),
    a: 1,
  };
}

function luminance(color) {
  const values = [color.r, color.g, color.b]
    .map((value) => value / 255)
    .map((value) =>
      value <= 0.03928 ? value / 12.92 : Math.pow((value + 0.055) / 1.055, 2.4),
    );
  return 0.2126 * values[0] + 0.7152 * values[1] + 0.0722 * values[2];
}

function assertOpaque(input, label) {
  const color = parseColor(input);
  if (color.a < 1) throw new Error(`${label} must be opaque: ${input}`);
  return color;
}

function ratio(foreground, background) {
  const fg = assertOpaque(foreground, "foreground");
  const bg = assertOpaque(background, "background");
  const a = luminance(fg);
  const b = luminance(bg);
  const lighter = Math.max(a, b);
  const darker = Math.min(a, b);
  return (lighter + 0.05) / (darker + 0.05);
}

function overlay(color, base) {
  return composite(color, base);
}

const pairs = [
  ["ink on reader", 7, (t) => [t.ink, t.reader]],
  ["ink on list", 7, (t) => [t.ink, t["list-bg"]]],
  ["ink on surface", 7, (t) => [t.ink, t.surface]],
  ["ink-soft on reader", 4.5, (t) => [t["ink-soft"], t.reader]],
  ["ink-soft on list", 4.5, (t) => [t["ink-soft"], t["list-bg"]]],
  ["muted on reader", 4.5, (t) => [t.muted, t.reader]],
  ["muted on list", 4.5, (t) => [t.muted, t["list-bg"]]],
  ["muted on surface", 4.5, (t) => [t.muted, t.surface]],
  ["faint on reader", 4.5, (t) => [t.faint, t.reader]],
  ["faint on list", 4.5, (t) => [t.faint, t["list-bg"]]],
  ["faint on surface", 4.5, (t) => [t.faint, t.surface]],
  ["accent-text on reader", 4.5, (t) => [t["accent-text"], t.reader]],
  ["accent-text on surface", 4.5, (t) => [t["accent-text"], t.surface]],
  [
    "accent-text on accent-soft",
    4.5,
    (t) => [t["accent-text"], overlay(t["accent-soft"], t.reader)],
  ],
  ["accent-ink on accent", 4.5, (t) => [t["accent-ink"], t.accent]],
  ["accent-ink on accent-hover", 4.5, (t) => [t["accent-ink"], t["accent-hover"]]],
  ["sidebar-ink on sidebar", 7, (t) => [t["sidebar-ink"], t.sidebar]],
  ["sidebar-muted on sidebar", 4.5, (t) => [t["sidebar-muted"], t.sidebar]],
  ["sidebar-faint on sidebar", 4.5, (t) => [t["sidebar-faint"], t.sidebar]],
  ["selected ink on selected", 7, (t) => [t.ink, t.selected]],
  ["selected muted on selected", 4.5, (t) => [t.muted, t.selected]],
  ["sidebar-ok on sidebar", 3, (t) => [t["sidebar-ok"], t.sidebar]],
  ["brand accent on sidebar", 3, (t) => [t["brand-accent"], t.sidebar]],
  ["toast ink on toast", 4.5, (t) => [t["toast-ink"], t["toast-bg"]]],
  ["toast ok on toast", 3, (t) => [t["toast-ok"], t["toast-bg"]]],
  ["toast info on toast", 3, (t) => [t["toast-info"], t["toast-bg"]]],
  ["toast error ink on error toast", 4.5, (t) => [t["toast-error-ink"], t["toast-error-bg"]]],
  [
    "danger on danger-soft",
    4.5,
    (t) => [t.danger, overlay(t["danger-soft"], t.reader)],
  ],
  ["ok indicator on reader", 3, (t) => [t.ok, t.reader]],
];

const requiredTokens = [
  "sidebar",
  "sidebar-deep",
  "sidebar-ink",
  "sidebar-muted",
  "sidebar-faint",
  "sidebar-line",
  "sidebar-hover",
  "sidebar-active",
  "sidebar-ok",
  "brand-accent",
  "list-bg",
  "reader",
  "surface",
  "surface-2",
  "ink",
  "ink-soft",
  "muted",
  "faint",
  "line",
  "line-strong",
  "row-hover",
  "selected",
  "selected-strong",
  "chip-bg",
  "accent",
  "accent-hover",
  "accent-ink",
  "accent-text",
  "accent-soft",
  "ok",
  "danger",
  "danger-soft",
  "toast-bg",
  "toast-ink",
  "toast-ok",
  "toast-info",
  "toast-error-bg",
  "toast-error-ink",
];

let total = 0;
let failures = 0;
const ids = new Set();

for (const theme of catalog.themes) {
  if (ids.has(theme.id)) throw new Error(`Duplicate theme id: ${theme.id}`);
  ids.add(theme.id);
  for (const mode of ["light", "dark"]) {
    const tokens = theme.palette?.[mode];
    if (!tokens) throw new Error(`${theme.id} is missing its ${mode} palette`);
    const missing = requiredTokens.filter((token) => !tokens[token]);
    if (missing.length) {
      throw new Error(`${theme.id}/${mode} is missing tokens: ${missing.join(", ")}`);
    }

    let paletteFailures = 0;
    let lowest = { value: Infinity, label: "" };
    for (const [label, minimum, pick] of pairs) {
      total += 1;
      const [foreground, background] = pick(tokens);
      const value = ratio(foreground, background);
      const normalized = Math.min(value / minimum, 1);
      if (normalized < lowest.value) lowest = { value: normalized, label, ratio: value };
      if (value + 0.005 < minimum) {
        paletteFailures += 1;
        failures += 1;
        console.log(
          `FAIL  ${theme.id}/${mode}  ${label}: ${value.toFixed(2)}:1 (need ${minimum}:1; ${foreground} on ${background})`,
        );
      }
    }
    console.log(
      `${paletteFailures === 0 ? "PASS" : "FAIL"}  ${theme.id.padEnd(10)} ${mode.padEnd(5)}  ${pairs.length - paletteFailures}/${pairs.length}  tightest: ${lowest.label} ${lowest.ratio.toFixed(2)}:1`,
    );
  }
}

console.log(
  `\n${total - failures}/${total} contrast checks passed across ${catalog.themes.length} themes and both modes.`,
);
if (failures > 0) process.exit(1);

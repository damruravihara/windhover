import themesJson from "../../shared/themes.json";
import type { ResolvedTheme } from "../types";

export type ThemeId =
  | "liquid-glass"
  | "windhover"
  | "espresso"
  | "ember"
  | "mist";

export type ThemeMaterial = "glass" | "palette";
export type ThemeTokens = Record<string, string>;

export interface ThemeDefinition {
  id: ThemeId;
  name: string;
  tagline: string;
  material: ThemeMaterial;
  palette: Record<ResolvedTheme, ThemeTokens>;
}

export const THEME_STORAGE_KEY = "windhover.colorTheme";
export const DEFAULT_THEME_ID: ThemeId = "liquid-glass";
export const THEME_CATALOG_VERSION = "2";
export const THEME_VERSION_STORAGE_KEY = "windhover.themeCatalogVersion";
export const COLOR_THEMES = (themesJson as unknown as { themes: ThemeDefinition[] }).themes;

const themeIds = new Set<string>(COLOR_THEMES.map((theme) => theme.id));

export function isThemeId(value: unknown): value is ThemeId {
  return typeof value === "string" && themeIds.has(value);
}

export function getTheme(id: ThemeId): ThemeDefinition {
  return COLOR_THEMES.find((theme) => theme.id === id) ?? COLOR_THEMES[0];
}

export function getThemeTokens(id: ThemeId, mode: ResolvedTheme): ThemeTokens {
  return getTheme(id).palette[mode];
}

export function nextThemeId(id: ThemeId): ThemeId {
  const index = COLOR_THEMES.findIndex((theme) => theme.id === id);
  return COLOR_THEMES[(index + 1) % COLOR_THEMES.length].id;
}

/** Write every token for the chosen theme. A theme switch is one style write. */
export function applyThemeTokens(id: ThemeId, mode: ResolvedTheme): void {
  const root = document.documentElement;
  const tokens = getThemeTokens(id, mode);
  for (const [token, value] of Object.entries(tokens)) {
    root.style.setProperty(`--${token}`, value);
  }
  root.dataset.themeId = id;
}

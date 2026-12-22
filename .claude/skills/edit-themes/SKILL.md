---
name: edit-themes
description: Change the colors of a Windhover theme, or add or remove one. Use for theme, palette, contrast and dark or light mode color work.
---

# Edit themes

The colors live in `scripts/generate-themes.mjs`. `shared/themes.json` is generated from it, so do not edit that file.

1. Edit the theme in `scripts/generate-themes.mjs`. Each has a complete light and dark set, and the script stops if a color is missing.
2. Run `npm run themes:data`, then `npm run check:contrast`. If a pair fails, change the color. Do not lower the limit.
3. **For the default colors:** `:root` in `src/styles.css` repeats the Windhover theme for the moment before the app has loaded. Keep it the same.
4. **For the glass itself** (blur, edges, background light): edit the `:root[data-theme-id="liquid-glass"]` rules in `src/styles.css`.
5. **When adding or removing a theme:** also update `ThemeId` in `src/lib/themes.ts` and the number of themes in the tests and the README. Do not reuse the ID of a removed theme.
6. Run the browser tests, and look at the screenshots in light and dark.

Use original colors only. Do not copy a palette from another product.

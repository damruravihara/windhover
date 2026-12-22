---
paths:
  - "src/**/*.{tsx,css}"
  - "src/lib/{liquidGlass,liquidTabs,themes}.ts"
  - "scripts/generate-themes.mjs"
---

# Interface

- Use the theme variables, such as `var(--ink)`, instead of fixed colors. Check light and dark, and at least one theme other than Liquid Glass.
- Keep the dark background a neutral graphite, without a navy or purple tint.
- An element with a `GlassLayer` must not have its own `opacity` or `filter`. Fade or move a parent or the content instead.
- Animate `transform` and `opacity` only, and respect `prefers-reduced-motion`.
- Everything must work with the keyboard and have a visible focus and an accessible name. The tests find elements by role and name.
- Single-key shortcuts must not fire while someone is typing.
- The message list is virtualized. Do not render all rows or load message bodies for the list.
- Check the narrow layout too. Nothing may scroll sideways.
- Write short, plain labels. Say what happened and what to do next.

Look at a screenshot of the result before calling it done.

# openSkydive 品牌素材 · Brand assets

- [Logo SVG](logo.svg): lavender companion face, guidance arc, and a four-point star. The app source is [desktop/icon.svg](../../desktop/icon.svg); keep both copies identical.
- [Banner PNG](banner.png) · [Editable SVG](banner.svg): dark-background lockup for the README and release announcements.
- Keep the name styled **openSkydive**, with a lowercase “open” and uppercase “S”. Allow at least one star-width of clear space around the mark. Use the full mark on both light and dark surfaces; avoid placing it over busy screenshots.

| Color | Value | Use |
| --- | --- | --- |
| Night | `#20182F` | Mark and banner background |
| Violet dusk | `#392D55` | Background gradient |
| Lavender | `#C9B7FF` | Accent and banner text |
| Starlight | `#F4F0FB` | Primary text on dark surfaces |
| Mint | `#A5E9CD` | Ready and success states |

Regenerate Tauri icons from `desktop/` with `npm run tauri -- icon icon.svg --ios-color "#20182F"`. The installer, app, and tray use the generated desktop icons; the webview uses the source SVG.

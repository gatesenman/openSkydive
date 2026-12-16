# Waypoint · openSkydive brand guidelines

Waypoint is a desktop companion: the chat bubble represents conversation, the tail points toward the next step, and the peach spark signals attention. Keep the two eyes and spark legible; don't turn the spark into a separate notification badge.

| Asset | Use |
| --- | --- |
| [Mark](logo.svg) | Standalone full-colour mark on quiet backgrounds |
| [Dark tile](logo-dark.svg) · [Light tile](logo-light.svg) | App icons, favicons and UI avatar placements |
| [Wordmark lockup](wordmark.svg) | Project pages and wide placements |
| [Monochrome](logo-mono.svg) | One-colour print or constrained surfaces |
| [Banner](banner.png) · [Social preview (1280 × 640)](social-preview.png) | README, announcements and repository social preview |

- **Name and typography:** write **openSkydive** (lowercase “open”, uppercase “S”). Use Segoe UI Semibold/Bold or a system sans-serif for the lockup; use normal-weight sans-serif for body text.
- **Clear space:** reserve at least one eye-to-eye gap (roughly one-sixth of the icon tile) around the mark and lockup. Keep the aspect ratio and don't crowd the spark.
- **Minimum size:** 16 px for the tiled icon, 24 px for the untiled mark, 128 px wide for the wordmark lockup. Use the tile rather than adding a third-party border or shadow on busy backgrounds.
- **Contrast:** use plum or white for text on strongly coloured surfaces. Use a deeper violet (`#603D99`) for interactive text on light backgrounds; peach is a highlight, not body text.

| Colour | Value | Role |
| --- | --- | --- |
| Plum night | `#251A30` | Dark surface and tile, light-theme text |
| Companion lilac | `#B394F7` | Bubble, dark-theme primary buttons |
| Peach spark | `#F5A97C` | Spark and warm highlights |
| Cloud | `#F0EEF6` | Light surface and dark-theme text |

The shipped icon source is [desktop/icon.svg](../../desktop/icon.svg); keep it identical to the dark tile. From `desktop/`, regenerate platform icons with `npm run tauri -- icon icon.svg --ios-color "#251A30"`. Regenerate the Windows installer BMPs from the repository root on Windows with `python scripts/render-windows-installer-art.py` (Pillow and Segoe UI required). Banner and social preview can be rendered directly from their matching SVGs.

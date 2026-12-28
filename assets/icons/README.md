# Application icons

NEXUS uses an original vector identity: a rounded indigo tile, a blue-green
download glyph, and connected nodes for the BitTorrent/HTTP download story.
The artwork is intentionally simple enough to remain legible at 32px.

## Files

- `nexus-app-icon.svg` — editable 1024px application-icon source.
- `nexus-app-icon-{1024,256,128,64,32}.png` — raster exports for native windows,
  taskbars, installers, and documentation.
- `nexus-mark-light.svg` — transparent mark for light backgrounds.
- `nexus-mark-dark.svg` — transparent mark for dark backgrounds.

The native X11 window icon is decoded from `nexus-app-icon-256.png` by
`crates/nexus-app/src/app.rs`. Windows and macOS installers should use the
appropriate packaged icon assets; GPUI's `WindowOptions::icon` is X11-only.

These are NEXUS original assets distributed under the repository's
GPL-3.0-or-later license. No third-party icon or logo assets are required.

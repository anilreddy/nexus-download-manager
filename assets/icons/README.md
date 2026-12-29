# NEXUS brand assets

The selected **Option E** identity is the layered N mark: three stacked,
isometric slabs in a cyan-to-blue-to-violet gradient with a white N on the
front face. The rounded midnight tile is the application-icon treatment.

- `nexus-app-icon.svg` — canonical editable app-icon master.
- `nexus-app-icon-1024.png` — 1024px PNG exported from the SVG for macOS icons.
- `nexus-app-icon-256.png` — 256px runtime/window icon loaded by the app.
- `nexus-app-icon-32.png`, `nexus-app-icon-64.png`, and
  `nexus-app-icon-128.png` — smaller exports from the same SVG master.
- `nexus-app-icon.ico` — tracked multi-resolution Windows icon exported from
  the 1024px PNG.
- `nexus-mark-dark.svg` and `nexus-mark-light.svg` — transparent marks for
  dark and light surfaces.
- Windows builds embed the tracked ICO into `NEXUS.exe` and use it for the
  Inno Setup installer.
- macOS release packaging generates `NEXUS.icns` from the tracked 1024px PNG
  and assigns it through `CFBundleIconFile`.
- Linux packages install the SVG and 256px PNG in the hicolor icon theme.

Build and release jobs consume the tracked raster assets directly; they do not
need an SVG rasterizer or Homebrew package installation.

The same source mark is used in the README, desktop app and platform packages
to prevent brand drift. Artwork is original to NEXUS and distributed under
GPL-3.0-or-later.

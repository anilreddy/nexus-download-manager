# NEXUS brand assets

The selected **Option E** identity is the layered N mark: three stacked,
isometric slabs in a cyan-to-blue-to-violet gradient with a white N on the
front face. The rounded midnight tile is the application-icon treatment.

- `nexus-app-icon.svg` — canonical editable 1024px app-icon master.
- `nexus-app-icon-256.png` — 256px runtime/window icon loaded by the app.
- `nexus-mark-dark.svg` and `nexus-mark-light.svg` — transparent marks for
  dark and light surfaces.
- Windows builds generate a multi-resolution ICO from the SVG, embed it into
  `NEXUS.exe`, and use it for the Inno Setup installer.
- macOS release packaging generates `NEXUS.icns` from the 1024px PNG and
  assigns it through `CFBundleIconFile`.
- Linux packages install the SVG and 256px PNG in the hicolor icon theme.

The same source mark is used in the README, desktop app and platform packages
to prevent brand drift. Artwork is original to NEXUS and distributed under
GPL-3.0-or-later.

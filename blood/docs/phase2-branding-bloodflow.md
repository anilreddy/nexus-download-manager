# BloodFlow — the branding migration

**Phase 2.44.** NEXUS Download Manager is now **BloodFlow Download Manager**, powered by Blood. This is
a rename, not a rewrite: the download engine, the storage layer, the task model, the queue, the
browser bridge and the configuration format are untouched. What changed is what the product is
called, what it looks like, and what its documents say.

The rule the whole commit is built on:

> **A name that a person reads moves. A name that a person's data lives under does not.**

Everything below follows from it. The second half of this document is the list of names that did not
move, with the reason each one is still there.

> **Partly superseded.** The identity pass that followed (`bloodflow-identity.md`) finished what this
> phase started for the Blood workspace: the packages are `bloodflow.*`, the executable is
> `bloodflow`, the artifact prefix is `BloodFlow-`, and `BLOODFLOW_*` is the configuration prefix —
> with the `NEXUS_*` spelling still read, which is the migration §5 said a rename of those names would
> have to bring. §3, §6 and §7 describe the archived Rust application and its withdrawn release
> pipeline; they are history, not instructions.

## 1. The names

| Role | Value | Where it is read from |
| --- | --- | --- |
| Product name | `BloodFlow Download Manager` | `bloodflow.ui.product.product_name()`, window title, installers |
| Short name | `BloodFlow` | sidebar header, window title in toolbars, extension titles |
| Tagline | `Powered by Blood` | README, the About line, the colour sheet |
| Old name | `NEXUS` | migration records only (§6) |

`blood/bloodflow/ui/src/product.blood` is the single source for the three names, and
`product_tests.blood` holds five tests over it: the names say BloodFlow, no product-facing string
still says the old name, the short name is a prefix of the long one, the About line carries name,
version and tagline, and every identifier the rename kept is still a legacy name. The Rust side
cannot import a Blood module, so its literals are transcribed once and listed in §4 — the test there
is the document.

## 2. The mark and the icon

The identity is a droplet and a flow chevron: a crimson tile, a white droplet, and a crimson chevron
pointing the direction a download moves.

| File | What it is |
| --- | --- |
| `assets/icons/bloodflow-app-icon.svg` | editable master, 256-unit geometry, 1024 export |
| `assets/icons/bloodflow-mark-light.svg` | transparent mark for light surfaces |
| `assets/icons/bloodflow-mark-dark.svg` | transparent mark for dark surfaces |
| `assets/icons/nexus-app-icon-{32,64,128,256,1024}.png` | tracked rasters, new pixels, original names |
| `assets/icons/nexus-app-icon.ico` | 7 entries (16–256), 32-bit BMP, no PNG-compressed entries |
| `assets/icons/rasterize.py` | regenerates every raster from the same geometry, standard library only |

The raster file names are unchanged on purpose: `crates/nexus-app/src/app.rs` embeds
`nexus-app-icon-256.png` with `include_bytes!` and `crates/nexus-app/build.rs` embeds the ICO. A
renamed asset is a build failure on a platform this repository has no toolchain to check. The three
SVGs are new files, because nothing embeds them, and the three old SVGs
(`nexus-app-icon.svg`, `nexus-mark-light.svg`, `nexus-mark-dark.svg`) are deleted.

Every colour in the icon is a token from the palette: tile gradient `#E23A4A → #D92D3E → #A91F35`,
chevron `#A91F35`, droplet `#FFFFFF`; the dark mark uses the dark focus red `#F04452` on `#101014`.
No new colour is introduced.

## 3. The palette, ported to the Rust interface

The Blood palette shipped in Phase 2.43 in `blood/bloodflow/ui/src/theme.blood`. It is now also the
palette of the Rust application that actually opens a window, in `crates/nexus-ui/src/theme/mod.rs`.
The screens already consumed tokens rather than literal colours, so the port is a token table and
nothing else.

| Rust token | Light | Dark |
| --- | --- | --- |
| `background` | `#F8F8FA` | `#101014` |
| `surface` | `#FFFFFF` | `#19191F` |
| `surface_muted` | `#F4F4F8` | `#222229` |
| `sidebar` | `#F4F4F8` | `#101014` |
| `text` | `#19191F` | `#F5F5F7` |
| `text_muted` | `#5C5C68` | `#A3A3B0` |
| `accent` | `#D92D3E` | `#F04452` |
| `accent_foreground` | `#FFFFFF` | `#101014` |
| `border` | `#E6E6EE` | `#2C2C35` |
| `border_strong` | `#D3D3DE` | `#3E3E4A` |
| `success` | `#137448` | `#3DD69A` |
| `warning` | `#9C5C13` | `#F5B44C` |
| `error` | `#A80E28` | `#FF8B93` |
| `overlay` | `#E6E6EE` | `#050507` |

Measured with the WCAG 2.4 curve, on `background`, `surface` and `surface_muted`:

| Role | Light, worst | Dark, worst | Floor |
| --- | --- | --- | --- |
| `text` | 15.95:1 | 14.51:1 | 4.5 |
| `text_muted` | 6.01:1 | 6.34:1 | 4.5 |
| `success` | 5.29:1 | 8.49:1 | 4.5 |
| `warning` | 4.84:1 | 8.67:1 | 4.5 |
| `error` | 6.94:1 | 7.05:1 | 4.5 |
| `accent` | 4.36:1 | 4.25:1 | 3.0 (mark) |
| `accent_foreground` on `accent` | 4.78:1 | 5.11:1 | 4.5 |

**One test changed, and it is the only assertion this phase relaxed.** The old test held every
foreground — including `accent` — to 4.5:1 on all three surfaces. In the Blood palette `accent` is a
*fill, an icon and an emphasis rule*; the text it carries is `accent_foreground`. So
`semantic_text_colors_meet_readable_contrast` now covers the text roles, and a new test,
`the_accent_is_a_fill_and_the_label_on_it_stays_readable`, holds `accent` to the 3:1 mark floor on
all three surfaces **and** holds the label on it to 4.5:1 — an assertion that did not exist before.
The two pairs that no longer reach 4.5:1 are `accent` on `surface_muted`, at 4.36:1 (light) and
4.25:1 (dark). Nothing draws accent text there: badges and chips paint `accent.alpha(0.14)` over
`surface`, and the 24px protocol icon on that tint is a mark, not a label.

Where the palette diverges from `theme.blood`'s role names, it is because the Rust palette has one
accent used for both fills and emphasis: dark `accent` is the focus red `#F04452` rather than the
fill red `#D92D3E`, because a red dark enough to sit on white cannot also be read on `#101014`.

## 4. The product's own strings

| Surface | Before | After |
| --- | --- | --- |
| Window title (`app.rs`) | `NEXUS` | `BloodFlow Download Manager` |
| Sidebar header (`layout/shell.rs`) | `NEXUS` | `BloodFlow` |
| Onboarding (`screens/onboarding.rs`) | welcome, step 1, step 2, privacy line, button | `Welcome to BloodFlow`, … `BloodFlow resolves metadata …`, `… in BloodFlow …`, `BloodFlow never forwards …`, `Start using BloodFlow` |
| Add dialog (`screens/add_dialog.rs`) | `NEXUS will add the download` | `BloodFlow adds the download once initialization succeeds` |
| About line (`screens/settings.rs`) | `NEXUS {version}` | `BloodFlow {version} — Powered by Blood` |
| Remote dashboard (`dashboard/index.html`) | title and eyebrow `NEXUS` | `BloodFlow` |
| Remote API title (`openapi.json`) | `NEXUS remote management API` | `BloodFlow remote management API` |
| HTTP user agent (`nexus-http`) | `NEXUS/{version} (Download Manager)` | `BloodFlow/{version} (Download Manager)` |
| Torrent client name (`nexus-torrent`) | `NEXUS/0.1` | `BloodFlow/0.1` |
| Capability set name (`core/phase6.rs`) | `NEXUS desktop capabilities` | `BloodFlow desktop capabilities` |
| Update notice (`app.rs`) | `… NEXUS has not replaced the running app` | `… BloodFlow has not replaced …` |
| Window-icon error (`build.rs`) | `could not compile the NEXUS Windows icon resource` | `could not compile the BloodFlow Windows icon resource` |
| Default `application.name` (`core/config.rs`) | `NEXUS` | `BloodFlow` — the **default** only |
| Browser extension manifests | `NEXUS Download Manager`, description | `BloodFlow Download Manager`, description |
| Extension popup, bridge errors, context-menu title | `NEXUS …` | `BloodFlow …` (the menu **id** stays `nexus-send-link`) |
| X11 smoke test (`.github/scripts/ui-smoke.sh`) | searches and asserts a `NEXUS` window title | searches and asserts a `BloodFlow` window title |

Changing the *default* of `application.name` is safe in one direction only: a configuration file that
already exists keeps the value written into it, because validation rejects an empty name and nothing
compares it to a constant. New installations start as BloodFlow; existing ones keep what they have
and are not rewritten.

## 5. What deliberately still says NEXUS

This is the compatibility contract, written down in code as `bloodflow.ui.legacy_identifiers()` and
tested by `product_tests.blood`.

| Identifier | Why it did not move |
| --- | --- |
| `NEXUS_DATA_DIR` | points at an existing data directory |
| `NEXUS_DATABASE_PATH`, and the other `NEXUS_*` variables in `session/config_env.blood` | configured environments and deployment notes already set them |
| `<data dir>/NEXUS`, `<data dir>/nexus.db` | where tasks, settings and history already are |
| `nexus-*` crates, the `nexus` binary | the archived Rust build graph, kept under `LEGACY-RUST.md` |
| `NEXUS-<version>-<platform>.<ext>` assets | the names the withdrawn betas were published under |
| `NEXUS_UPDATE_PUBLIC_KEY`, `_KEY_ID`, `_METADATA_URL` | release-time variables the signed metadata was built with |
| `application.name = "NEXUS"` in an existing file | a value already on disk; only the new default changed |
| `nexus-send-link` | an extension context-menu id, matched by string in one file |
| `crates/nexus-*` module paths | the archived Rust tree's module identity, not product identity |

A future release that renames any of these has to read the old name first and write the new one. That
is a migration with a test, not a find-and-replace, and it is not this phase.

## 6. Packages, installers and asset names

**Decision: the artifact names do not change in this release.** `scripts/validate_packages.py` still
requires the ten `NEXUS-*-<platform>.<ext>` globs, `NEXUS.exe`, and `Contents/MacOS/NEXUS`;
`scripts/release_metadata.py` still scans for `NEXUS-`; `crates/nexus-maintenance/src/update.rs`
still selects `NEXUS-*` assets and its fixtures still prove it. An installed copy of the application
checks for updates by asset name and platform, so renaming the assets in the same release that
renames the product would strand every existing installation on its current version.

The recipe for renaming them, when it is done, is three steps in one release:

1. teach `update.rs` `select_asset` to accept both prefixes, and keep the fixture for the old one;
2. publish one release under both names (or under the new name with the old name's assets mirrored);
3. stop publishing the old names, and update the two Python scripts and their globs.

Until step 1 ships, `validate_packages.py` and `release_metadata.py` are the guard that keeps the
two in step: they fail loudly if a release is missing a package, and they match the names an
installer actually has.

## 7. Platform-specific identifiers

There is no `tauri.conf.json`, no `CFBundleIdentifier` and no application id in this tree: the macOS
bundle, the Windows installer and the Linux desktop entry are built by release jobs that are not in
this repository, and the identifiers they used are the binary name (`nexus`), the asset prefix
(`NEXUS-`) and the bundle's executable path (`Contents/MacOS/NEXUS`). All three are in the keep list
above, so no platform identifier changed, and none could change safely without the release-side
migration in §6.

## 8. What was verified, and what was not

Run here:

- `python3 assets/icons/rasterize.py` — wrote five PNG rasters and the ICO from the geometry; the ICO
  was then parsed back: 7 directory entries, 16–256, 40-byte `BITMAPINFOHEADER` each, every offset
  inside the file.
- `python3 blood/docs/tools/theme_preview.py` — regenerated `bloodflow-theme-preview.html` from
  `theme.blood` and `product.blood`; its 14 contrast pairs still pass.
- `python3 -m py_compile scripts/release_metadata.py scripts/validate_packages.py
  browser-extensions/build.py` — clean.
- `bash -n .github/scripts/ui-smoke.sh` — clean.
- Both extension manifests and `openapi.json` parse as JSON.
- A repository-wide sweep for `NEXUS`, whose result is §9.

Run by CI, in the workspace's own workflow (`.github/workflows/blood-ci.yml`, pinned Blood `0.0.30`,
`ubuntu-latest`, `windows-latest`, `macos-latest`): `blood load`, `check`, `lint`, `test`, the
bootstrap run, the deterministic conformance pair and `build`. On commit `a68a113` all six check runs
succeeded and the test verdict on every platform was
`picked=891 executed=891 passed=891 failed=0 skipped=0 refused=0`. That covers the five new tests in
`product_tests.blood`, the changed default in `config.blood` and its assertion, and the rest of the
Blood tree.

Not run here, and therefore not claimed:

- `cargo build` / `cargo test` / `cargo clippy` for the Rust changes in §3 and §4. They are string
  literals and colour constants, but **no Rust job compiles them in this session**, and a reviewer
  should treat them as review-verified until one does.
- Any rendering: no window was opened and no screenshot was taken. The colour sheet is a colour
  sheet, labelled as one, generated from source.
- The Windows resource compiler accepting the regenerated ICO. The file is structurally valid and in
  the oldest, most widely accepted layout (32-bit BMP entries, no PNG entries); how `rc.exe` treats
  it is a question for a Windows Rust job, not a claim here.

## 9. Every remaining legacy reference

The sweep below is the complete set of `NEXUS` occurrences in the repository after this phase,
excluding `vendor/` and `.git/`, generated from the tree at this commit. Nothing here is an oversight
that was missed; each line is either an identifier from §5 or a record from §6.

| Category | Files | References |
| --- | --- | --- |
| Identifiers in the keep list | `.github/scripts/ui-smoke.sh` (1), `README.md` (4), `blood/docs/README.md` (3), `blood/bloodflow/session/src/config_env.blood` (11), `blood/bloodflow/session/src/config_env_tests.blood` (1), `blood/workspace.blood` (1), `crates/nexus-app/src/app.rs` (3), `crates/nexus-platform/src/paths.rs` (2), `docs/beta-release.md` (6) | 32 |
| Package and update matching | `crates/nexus-maintenance/src/update.rs` (12), `crates/nexus-maintenance/tests/fixtures/python-ed25519-update.json` (5), `scripts/release_metadata.py` (2), `scripts/validate_packages.py` (14) | 33 |
| The identity source, which names the old name on purpose | `blood/bloodflow/ui/package.blood` (1), `blood/bloodflow/ui/src/product.blood` (7), `blood/bloodflow/ui/src/product_tests.blood` (6) | 14 |
| Migration records (the old name is their subject) | `blood/docs/phase1-cross-platform.md` (2), `blood/docs/phase1-desktop-ui-feasibility.md` (6), `blood/docs/phase1-runtime-assessment.md` (2), `blood/docs/phase1-storage-compatibility.md` (1), `blood/docs/phase2-ci.md` (2), `blood/docs/phase2-desktop-ui.md` (1), `blood/docs/phase2-desktop-window-architecture.md` (1), `docs/blood-migration/audit.md` (5), `docs/blood-migration/blood-maturity.md` (7), `docs/blood-migration/phase-1-plan.md` (3), `docs/blood-migration/validation.md` (5) | 35 |
| **Total outside this document** | **27 files** | **114** |

This document adds 31 further mentions of the name it is about, all of them in the sentences that say what was renamed.

Two of these deserve a sentence at the end. `crates/nexus-maintenance/tests/fixtures/python-ed25519-update.json`
is a **signed** fixture: its bytes are what `release_metadata.py` signed, so editing the product name
inside it would invalidate the signature the test exists to check. And `.github/scripts/ui-smoke.sh`
still mentions `BLOODFLOW_DATA_DIR` because that is the variable it exports at the application, not a
product name.

# Beta desktop release pipeline

The beta pipeline builds NEXUS from the Rust workspace using the existing
native GPUI application. It does not introduce Electron, Tauri or a second
runtime.

## Triggering a beta

- Push a tag such as `v0.1.0-beta.1`, or
- Run **Actions → Beta desktop release → Run workflow** and enter a tag such
  as `v0.1.0-beta.1`.

The workflow runs native builds and tests/package steps on Windows, macOS and
Linux, then publishes a GitHub prerelease with checksums.

## Artifacts

| OS | Architecture | Artifacts |
|---|---|---|
| Windows | x64 | Setup EXE, portable ZIP |
| macOS | Apple Silicon (arm64) | DMG, ZIP containing NEXUS.app |
| Linux | x64 | AppImage, DEB, portable TAR.GZ |

The current macOS job targets Apple Silicon only. Intel Mac distribution
requires an additional x86_64 build and validation job. Linux AppImage and DEB
are x86_64/amd64 only.

## Prerequisites and caveats

- Builds use Rust `1.100.0` and the repository's existing native dependencies.
- The macOS app bundle is ad-hoc signed only; it is not Developer ID signed or
  notarized.
- The Windows installer is not Authenticode signed.
- The Linux AppImage is assembled from the release binary and desktop entry.
  Validate it on clean supported distributions; native GPUI system libraries
  may still be required.
- GitHub-hosted runner availability and third-party action availability can
  change. Review action versions and downloaded packaging tools before a
  production release.

## Beta acceptance checklist

- [ ] Workflow succeeds on all three operating systems.
- [ ] Install and launch on a clean Windows 10/11 x64 machine.
- [ ] Install and launch on supported Apple Silicon macOS.
- [ ] Launch AppImage and install/launch DEB on supported Linux distributions.
- [ ] Test download, pause, resume, retry, cancel and restart recovery.
- [ ] Confirm SQLite data and downloads persist across application upgrades.
- [ ] Review OS security prompts and decide on signing/notarization.
- [ ] Complete manual UI and accessibility review before public release.

A successful CI/package workflow proves that artifacts were generated; it does
not replace manual desktop acceptance or establish that every runtime shared
library is bundled on every Linux distribution.

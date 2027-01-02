# Beta desktop release pipeline

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

The beta pipeline builds BloodFlow from the Rust workspace using the native GPUI
application. It does not introduce Electron, Tauri, or a second runtime.

## Build and validation triggers

- Pull requests do not run the multi-platform beta release build. Regular CI
  remains responsible for fast code and workflow checks.
- Pushing a tag such as `v0.5.0-beta.1` runs the same build/package matrix.
- **Actions → Beta desktop release → Run workflow** accepts a version such as
  `v0.5.0-beta.2` and builds the platform packages. This workflow does not
  publish a release; it preserves the successful build artifacts for a separate
  publish-only workflow.

The build workflow runs tests and builds on Windows, macOS, and Linux, downloads
the resulting packages into a validation job, checks their structure, and
generates SHA-256 checksums. Structural checks are not desktop installation
tests.

## Artifacts

| OS | Architecture | Artifacts |
|---|---|---|
| Windows | x64 | Setup EXE, portable ZIP |
| macOS | Apple Silicon (arm64) | Ad-hoc-signed DMG and ZIP containing NEXUS.app |
| macOS | Intel (x64) | Ad-hoc-signed DMG and ZIP containing NEXUS.app |
| Linux | x64 | AppImage, DEB, RPM, portable TAR.GZ |

The arm64 macOS job uses the native `macos-15` runner. The x64 job uses
`macos-15-intel`. Linux packages are x86_64/amd64 only.

## Publish an existing successful build (no rebuild)

After the **Beta desktop release** workflow succeeds, copy its numeric Actions
run ID from the URL and open **Actions → Publish validated beta → Run workflow**.
Provide that build run ID and the exact version used for the build.

The publish-only workflow downloads the four existing `beta-*` artifacts from
that run, verifies that the source run is a successful BloodFlow beta build, checks
the package matrix and SHA-256 checksums again, and creates or updates the
GitHub prerelease. It does not compile Rust or rerun the platform packaging
jobs. If publishing fails, rerun only the publish-only workflow with the same
build run ID; do not start another desktop build.

Publishing package files does **not** require the manual-acceptance repository
variable, update-signing secrets, public-key variables, or a signed
`update.json`. The release contains the installers/archives and
`SHA256SUMS.txt` only. It is clearly marked as a beta for manual testing; CI
validation must not be represented as proof of successful installation.

## Optional in-app update signing

Signed update metadata is a separate capability and is not a prerequisite for
publishing downloadable beta packages. Until update signing is configured and
verified, in-app automatic updates must remain disabled.

When implementing signed updates later, use:
- Repository secret `NEXUS_UPDATE_PRIVATE_KEY`: Ed25519 private key in PEM
  format. Never commit it or print it in logs.
- Repository variable `NEXUS_UPDATE_PUBLIC_KEY`: matching raw 32-byte Ed25519
  public key as 64 lowercase hexadecimal characters.
- Repository variable `NEXUS_UPDATE_KEY_ID`: key identifier embedded in
  `update.json`.
- Repository variable `NEXUS_UPDATE_METADATA_URL`: HTTPS URL of the signed
  metadata for the specific beta release.

Never publish unsigned or unverified metadata as trusted update metadata.

## Packages and security caveats

- Builds use Rust `1.100.0` and the repository's native dependencies.
- The macOS app bundle is ad-hoc signed only; it is not Developer ID signed or
  notarized. Expect appropriate OS security prompts during manual testing.
- The Windows installer is not Authenticode signed.
- The Linux AppImage is assembled from the release binary and desktop entry.
  Validate it on clean supported distributions; native GPUI system libraries
  may still be required. DEB and RPM checks do not prove every runtime library
  is bundled.
- GitHub-hosted runner availability and third-party action availability can
  change. Review action versions and downloaded packaging tools before a
  production release.

## Manual beta acceptance checklist

All boxes are intentionally unchecked until a real installer test is completed.
Publishing a beta does not mark these checks as passed.

- [ ] Workflow succeeds on Windows, native macOS arm64, macOS x64, and Linux.
- [ ] Install and launch the Windows x64 Setup EXE on a clean Windows 10/11
  machine; also launch the portable ZIP executable.
- [ ] Open and install/launch the macOS arm64 DMG and ZIP on Apple Silicon.
- [ ] Open and install/launch the macOS x64 DMG and ZIP on Intel Mac hardware.
- [ ] Launch the Linux x64 AppImage; install and launch the DEB and RPM on
  supported clean distributions; launch the portable TAR.GZ executable.
- [ ] Test HTTP and torrent download, pause, resume, retry, cancel, and restart
  recovery, including an interrupted partial file.
- [ ] Confirm SQLite data, settings, browser authentication state, and downloads
  persist across application upgrades.
- [ ] Create and restore a SQLite backup, verify integrity, and confirm a failed
  restore leaves the original database available.
- [ ] Verify a signed update, reject a tampered signature/asset, and download
  each package offered for the current platform without silent installation.
- [ ] Review OS security prompts and decide on Windows signing, macOS
  Developer ID/notarization, and Linux distribution-specific requirements.
- [ ] Complete the manual UI and accessibility review before public release.

A successful CI/package workflow proves that artifacts were generated and
structurally checked; it does not replace manual desktop acceptance or establish
installer acceptance.

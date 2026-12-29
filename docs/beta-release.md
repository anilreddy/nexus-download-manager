# Beta desktop release pipeline

The beta pipeline builds NEXUS from the Rust workspace using the native GPUI
application. It does not introduce Electron, Tauri, or a second runtime.

## Build and validation triggers

- A pull request that changes the workflow, workspace, crates, scripts, or
  vendored dependencies runs native builds and structural package checks.
- Pushing a tag such as `v0.5.0-beta.1` runs the same build/package matrix. A
  tag push **does not publish a GitHub release**.
- **Actions → Beta desktop release → Run workflow** accepts a version such as
  `v0.5.0-beta.1`. Its `publish` input defaults to `false`; leaving it false
  produces workflow artifacts only.

The workflow runs tests and builds on Windows, macOS, and Linux, downloads the
resulting packages into a validation job, checks their structure, and generates
SHA-256 checksums. Structural checks are not desktop installation tests.

## Artifacts

| OS | Architecture | Artifacts |
|---|---|---|
| Windows | x64 | Setup EXE, portable ZIP |
| macOS | Apple Silicon (arm64) | Ad-hoc-signed DMG and ZIP containing NEXUS.app |
| macOS | Intel (x64) | Ad-hoc-signed DMG and ZIP containing NEXUS.app |
| Linux | x64 | AppImage, DEB, RPM, portable TAR.GZ |

The arm64 macOS job uses the native `macos-15` runner. The x64 job uses
`macos-15-intel`. Linux packages are x86_64/amd64 only.

## Update signing and build configuration

Updates are disabled unless the release binary is built with all of these
settings. They are compile-time settings, so configure them **before** starting
a release build:

- Repository secret `NEXUS_UPDATE_PRIVATE_KEY`: the Ed25519 private key in PEM
  format. Never commit it or print it in logs.
- Repository variable `NEXUS_UPDATE_PUBLIC_KEY`: the corresponding raw
  32-byte Ed25519 public key as 64 lowercase hexadecimal characters.
- Repository variable `NEXUS_UPDATE_KEY_ID`: the key identifier embedded in
  `update.json` (the default is `nexus-release-v1`).
- Repository variable `NEXUS_UPDATE_METADATA_URL`: the HTTPS URL of this
  release's signed `update.json`, for example
  `https://github.com/anilreddy/nexus-download-manager/releases/download/v0.5.0-beta.1/update.json`.
  Do not use `/releases/latest/download/update.json` for a beta prerelease;
  GitHub's latest-release endpoint does not select prereleases.

For a local key-generation example, keep the private key outside the repository:

```sh
openssl genpkey -algorithm ED25519 -out nexus-update-private.pem
openssl pkey -in nexus-update-private.pem -pubout -out nexus-update-public.pem
python3 - <<'PY'
import subprocess

der = subprocess.check_output([
    "openssl", "pkey", "-in", "nexus-update-private.pem",
    "-pubout", "-outform", "DER",
])
print(der[-32:].hex())
PY
```

The printed value is the public-key variable; the PEM private key is the secret.
The release job verifies that the configured public key matches the private key,
signs canonical metadata, verifies the signature again, and checks every asset's
size and SHA-256 before creating a prerelease.

## Explicit publishing gate

Publishing requires a manual `workflow_dispatch` with `publish=true` **and** all
of the following:

1. Every package build and structural validation job succeeds.
2. The repository variable `NEXUS_MANUAL_INSTALL_ACCEPTED` is exactly `true`.
   A maintainer must set it only after every applicable manual install test in
   the checklist below has passed on a real desktop.
3. The update private-key secret, matching public-key variable, key ID, and
   metadata URL are configured as described above.

Only then does the publish job create a GitHub prerelease containing the
packages, `SHA256SUMS.txt`, and signed `update.json`. CI success alone never
sets the acceptance variable and never publishes a beta.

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
installer acceptance. No beta publication or installer-acceptance claim is made
by this documentation.

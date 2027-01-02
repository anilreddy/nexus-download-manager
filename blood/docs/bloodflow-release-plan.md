# The first BloodFlow release — strategy, gates, and why it is not published

**Status: BLOCKED. No BloodFlow release exists, and none will be created by hand.** This document is
the plan and the gate list, not an announcement. The two NEXUS betas were withdrawn on 2026-12-30
([inventory](../../docs/legacy-rust/release-inventory.md)); the Rust application that produced them is
archived ([`LEGACY-RUST.md`](../../LEGACY-RUST.md)); Blood is the active implementation.

## 1. Versioning

SemVer 2.0, on its own line, with no continuity to the retired identity:

| Item | Decision |
| --- | --- |
| Product | **BloodFlow Download Manager** |
| First official version | **`1.0.0`** — a new product's first release, not `0.6.0` continuing NEXUS's `0.5.0-beta.2` |
| Candidate builds | built and kept as CI artifacts while the gates below are open; **not** published as releases |
| Pre-releases | only if a real external test needs one: `1.0.1-rc.1`-style, under the BloodFlow identity, never again as `NEXUS-*` |
| Tag format | `v1.0.0`, annotated, created once and never moved |
| Tag reuse | none. `v0.5.0-beta.2` and `v0.1.0-beta.1` stay as the source anchors of the withdrawn betas |
| Asset names | `BloodFlow-<version>-<platform>.<ext>` plus `SHA256SUMS.txt` |
| Version source | one place, read by the build and the release job; the archived Rust workspace's `0.5.0-beta.2` is frozen and unrelated |

The version bump rule after `1.0.0` is SemVer's: breaking behaviour is a major, a new capability is a
minor, a fix is a patch. The pre-release suffix is reserved for a candidate that an outside tester
has to download; internal iteration does not create tags.

## 2. Platform matrix for `1.0.0`

Every row is a build that must exist and be verified before the release exists:

| Platform | Architecture | Artifacts | Native packaging |
| --- | --- | --- | --- |
| Windows | x64 | portable `.zip`, `setup.exe` | installer, icon resource, no console window |
| macOS | arm64 | `.dmg`, `.zip` | `.app` bundle, `CFBundleIconFile`, ad-hoc or real signature |
| macOS | x64 | `.dmg`, `.zip` | as above, built on an Intel or cross-built runner |
| Linux | x64 | `.AppImage`, `.deb`, `.rpm`, `.tar.gz` | desktop entry, hicolor icons |

`SHA256SUMS.txt` is published beside them, generated from the files, and the checksums are computed
in the same job that uploads them.

**This repository has no packaging pipeline for any of these rows.** `.github/workflows/` contains
one workflow, and it installs Blood and runs checks — it does not package, sign or upload anything.
That pipeline is a gate, not a detail: writing it, and getting a real artifact out of it on three
operating systems, is the work that a release waits on.

## 3. The gates

A gate is closed until a *test or a job* closes it. A phase report saying a feature exists does not
close a gate; the CI verdict does.

| Gate | State | Evidence needed to close it |
| --- | --- | --- |
| Native window: a real window opens on each platform, with the shell, the list and the motion as specified | **CLOSED — not implemented** | A renderer integration (`ui` is a fetched FFI package this workspace cannot adopt today), plus a window test on all three runners, plus an honest screenshot or a statement that none exists |
| Download functionality end to end from the application: add → connect → stream → store → publish → the row shows it | **PARTIAL** | The engine is verified over real sockets and real files (`blood-supported-features.md`), but no application drives it without a window; the queue is proven over loopback with a fixture, not with a user-visible control |
| HTTPS | **CLOSED — refused on purpose** | A TLS stack that passes the audit in Phase 2.33, or an explicit product decision that `1.0.0` ships HTTP-only. Deciding *not* to ship TLS is a decision that must be written down, not a gap that a release notes section hides |
| Windows / macOS / Linux builds produce artifacts | **CLOSED — no packaging pipeline** | §2, on three runners, with the artifacts attached to a workflow run |
| Update metadata: signed `update.json` produced and verified against a public key | **CLOSED — no BloodFlow key or pipeline** | The `NEXUS_UPDATE_*` variables belong to the archived identity; a BloodFlow key, a signing job and a verifier test are needed before any build can update itself |
| Test suite green on three platforms | **OPEN — currently green** | `blood test`: 991/991 on `ubuntu-latest`, `windows-latest`, `macos-latest` at `4e463a1` (run `53267479254`). This gate must be re-read at the release commit, not assumed from this one |
| No Rust in the active build | **OPEN — currently green** | `grep -rn cargo .github/workflows` empty; `blood/workspace.blood` declares no Rust dependency |

Until the closed gates are open, **no release is created** — not a draft, not a pre-release, not
"just for testing". Internal candidates stay as workflow artifacts.

## 4. Release procedure, once the gates are open

1. Confirm the gate table above at the release commit; record each verdict in the release notes.
2. Run the packaging pipeline on all three platforms; keep the run ID.
3. Compute `SHA256SUMS.txt` from the produced files in the same job; verify by re-reading them.
4. Tag `v1.0.0` on that commit; annotated, never moved.
5. Create the release under the BloodFlow identity, with the gate verdicts and the known limitations
   (`blood-known-limitations.md`) quoted, not paraphrased.
6. Verify the published assets by downloading at least one per platform and checking its checksum
   against the manifest. "Uploaded" is not "published correctly".

## 5. What `1.0.0` will say about itself

- It will not claim TLS, HTTPS, BitTorrent, animations, or a screenshot it does not have.
- It will state the local-only data model: no telemetry, downloads stay on the device.
- It will link the compatibility promise: `<data dir>/NEXUS` and `nexus.db` keep their names, and the
  `NEXUS_*` variables are still read beside their `BLOODFLOW_*` spellings, so a person's existing data
  directory and shell profile keep working
  ([identity record](bloodflow-identity.md)).

## 6. People on a NEXUS beta

Their installation checks for updates by asset name, and the releases that carried those assets are
gone. **An installed NEXUS beta will not update itself to BloodFlow.** It has to be replaced by hand,
once a BloodFlow build exists; its data directory and `bloodflow.db` are where BloodFlow will look for
them, so nothing needs to be exported first. This is a consequence of withdrawing the old identity
rather than leaving it downloadable, and it is recorded here because a release note that omits it
would be misleading.

## 7. Naming inside the build

The Blood packages are still `bloodflow.core`, `bloodflow.download`, `bloodflow.app` and so on, and the program
root is `bloodflow.app.main`. Those are *build-graph identifiers*, not product strings: renaming them
touches seventeen package manifests and every import for no user-visible benefit. The product-facing
names are BloodFlow (`bloodflow.ui.product`, and the strings listed in the branding record); the package
prefixes move only if the Blood toolchain gains an aliasing mechanism worth the churn, and that is a
separate decision with its own tests.

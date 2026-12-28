# Phase 2 build, test and outstanding-work report

## Implemented

- Real HTTP/HTTPS engine in `nexus-http`: reqwest/rustls, HEAD probing with
  ranged-GET fallback, redirect limits and HTTPS downgrade refusal.
- Content-Disposition/URL filename derivation, safe filenames and
  non-overwriting atomic finalization.
- Single-stream and segmented transfers, pause/resume/cancel, ETag and
  Last-Modified revalidation, exponential retry with jitter, and token-bucket
  speed limits.
- SQLite-backed transfer/segment metadata and startup recovery through the
  additive `0002_phase2_resume.sql` migration.
- UI integration: Add Download starts a transfer; rows expose live speed/ETA
  and Pause/Resume/Retry/Cancel controls; dashboard throughput and download
  settings are wired to the engine.
- Automated coverage: 14 HTTP unit tests, 18 mock-server integration tests,
  two benchmark tests, storage persistence tests and workspace UI/domain tests.

See [HTTP engine design](http-engine.md), [configuration](configuration.md),
[testing](testing.md) and [performance](performance.md).

## CI validation

Phase 2 PR run
[#58](https://github.com/anilreddy/nexus-download-manager/actions/runs/52225771649)
passed all jobs: locked dependency/security scan, formatting, Clippy,
workspace unit/integration tests and release builds on Windows, Ubuntu and
macOS. Ubuntu's native graphical smoke and zbus security regression steps
also passed.

The post-merge main run
[#59](https://github.com/anilreddy/nexus-download-manager/actions/runs/52232253155)
was still in progress at the time of this update. Its final result must be
checked before main-branch CI is marked green.

## Known limitations and deferred acceptance

The following are explicitly not claimed as complete:

1. Manual desktop interaction has not been validated on Windows, Linux and
   macOS. The Linux CI smoke proves launch/window/close only, not that a person
   can use the download controls correctly.
2. The Linux CI screenshot has not been visually reviewed; Windows/macOS
   screenshots are not yet available.
3. Mock-server benchmarks do not establish real-network throughput, peak RSS,
   frame-time or cross-platform performance baselines.
4. Server-provided `Content-MD5` is recorded but not cryptographically
   verified against the completed file. Byte counts and range validation are
   not a substitute for a cryptographic integrity check.
5. There is no pre-flight free-disk-space estimate; disk-full conditions are
   handled through allocation/write errors.
6. Proxy behavior is limited to reqwest environment-variable support; there
   is no per-download proxy configuration.
7. The global concurrent-download limit is fixed when the engine is created;
   changing it in Settings takes effect after restart.

Items 4–7 are bounded feature limitations, not hidden as completed features.
If checksum verification, disk-space estimation or configurable proxies are
required for the Phase 2 release acceptance, they need explicit implementation
and tests before sign-off.

## Phase 2 sign-off checklist

- [x] HTTP/HTTPS engine and UI wiring merged.
- [x] Single-stream and segmented transfer tests.
- [x] Pause/resume/cancel and restart-recovery tests.
- [x] Windows, Ubuntu and macOS PR CI passed.
- [x] Dependency advisory scan passed.
- [ ] Post-merge main CI run #59 completed successfully.
- [ ] Manual graphical acceptance on supported operating systems.
- [ ] Visual review of desktop screenshots.
- [ ] Real-network and cross-platform performance measurements.
- [ ] Product decision on checksum verification, disk-space preflight and
      per-download proxy settings.

A Phase 2 code merge is not the same as complete release sign-off. BitTorrent,
magnet resolution, DHT, peers, trackers and piece verification remain Phase 3.

# Phase 2.33 — TLS and HTTPS: a measured blocker, and no TLS shipped

Phase 2.33 was asked for real TLS over the verified TCP layer: a client connection, a handshake,
encrypted bytes, certificate verification, structured errors and a local server here. What it found
is that **Blood 0.0.30 cannot supply a TLS implementation this project may safely integrate**, and so
it shipped none: no `bloodflow.tls` member, no HTTPS transport, no certificate check, no test, and — the
part that matters — no placeholder that could later be mistaken for one. The workspace is byte-for-byte
what Phase 2.32 left behind: twelve members, 615 tests, the same green verdict on Linux, Windows and
macOS.

That answer is not a guess. Five controlled probes were pushed to all three runners and read back, and
every claim below is one of their results or a quotation from the pinned release's own sources. Each
probe is reproducible from this document; the run ids are in §9.

The blocker is not "Blood has no TLS". The pinned release ships two of them. The blocker is that one is
self-declared unfit and fails the certificate question this phase exists to answer (§4), and the other
is fit but cannot be reached without a supply-chain and native-code decision this phase is not entitled
to take on its own (§5), and *neither* can be reached at all through the dependency model the pinned
pipeline supports (§3).

## 1. Prerequisites, checked before any code

- **Branch and toolchain.** Working branch `arena/5315ac2b-nexus-download-manager` from `blood` at
  `8f14815` (PR #58 merged). `blood/workspace.blood` pins `toolchain: "0.0.30"`; every runner reported
  `blood 0.0.30` (`#b47e811c` linux, `#29ac5249` windows, `#76630ce8` macos), store vintage
  `#0a10e4f8`. No 0.0.28 or 0.0.29 assumption survives anywhere in this phase.
- **The layer TLS would sit on.** `bloodflow.net` (Phase 2.32) — `Endpoint`, the ten-variant `NetError` and
  the `linear struct Connection` with `open/open_with_timeout/send_all/recv_some/shutdown_write/
  address/close`. It was read, not modified: this phase added no byte to it, and its 23 tests are among
  the 615 that still pass.
- **The audit read first.** `blood/docs/blood-capability-audit.md` (Phase 2.31) §4.2 recorded TLS as
  *"mechanism present, no audited backend"*, and stated blockers B2 (*"No audited TLS backend…
  `pkg/tls`… are vendor-labelled pre-alpha, unaudited, and `tls.awslc` is statically linked C"*) and B4
  (*"Trust-store readers… never exercised"*). This phase set out to test those two sentences with a
  compiler rather than repeat them, and both survive (§3–§5).
- **Sources, not recall.** The v0.0.30 tree (`codeload` tag archive) was read locally for `pkg/tls`,
  `pkg/tls/io`, `pkg/tls/awslc`, `std/sys/tls_roots.blood`, `std/sys/darwin_tls_roots.blood` and the
  Windows root reader. Every API name quoted here exists in that tree.
- **Licensing verified, not assumed** — see §6.

## 2. What 0.0.30 actually provides

| Surface | Shape | Capabilities | Status claimed by the vendor |
| --- | --- | --- | --- |
| `tls` (`pkg/tls`) | sans-I/O TLS 1.3 (RFC 8446) + X.509 path validation (RFC 5280), pure Blood: `TlsHandshake.client(cfg, seed, now)` → `step(mut rx, mut tx)` → `Progress.Established{session, peer}`/`NeedMore`; `session.seal/open/update_keys/close_notify`; `TrustStore.new/from_pem/from_source/insert_der/insert_denied_der/system/fingerprint/len/skipped` | `.Fs` (widened for `std.sys.TlsRoots`) | **"early pre-alpha and unaudited. Do not use it in production."** |
| `tls.io` (`pkg/tls/io`) | non-blocking drive loop over the TCP layer: `Handshake.client/server`, `Handshake.drive` → `Drive.Waiting/Open`, `HandshakeError.Timeout/Io/Protocol`, `Stream.read/read_buffered/write/flush/shutdown_write/close/alpn/borrow_fd`; the socket must already be non-blocking | `.Fs`, `.Net` | same header: pre-alpha, unaudited |
| `tls.awslc` (`pkg/tls/awslc`) | AWS-LC 5.19.0-1 behind a C11 memory-BIO shim: 18 pinned `blood_tls_*` symbols, statically linked, symbol-prefixed `libanomaly_awslc_ssl`/`libanomaly_awslc_crypto` | `.Fs`, `.Random`, `allow_ffi: true` | production backend for `tls.Tls`; native |
| `std.sys.TlsRoots` | machine trust roots behind a capability: `RootSource.Pem{bytes}` or `RootSource.Der{certs, ca_only, denied}`; `TlsRoots` service with `Live` (default), `Empty` and `Test` layers | `.Fs` | implemented per platform |

TLS 1.3 only; all three RFC 8446 §B.4 suites; X25519/P-256/P-384; ALPN; one HelloRetryRequest. The
client checks *chain, trust store, time and SAN DNS/IP*; common names never establish identity. No
resumption, no 0-RTT, no client certificates, no OCSP or CRL.

The trust-store readers are real on all three platforms, which is worth stating because it is the one
acceptance criterion of this phase that the toolchain does satisfy: POSIX bundle paths
(`/etc/ssl/certs/ca-certificates.crt` and six fallbacks), Android CA directories, the macOS Keychain
(User/Admin/System trust settings via `dlopen`/CoreFoundation, failing closed), and the Windows
CryptoAPI `ROOT` store with its `Disallowed` stores carried as `denied` and refused wherever they
appear on a path — leaf and intermediates included, not only as a root. None of it was exercised by
this phase (§7), so "present" is not "verified here", exactly as audit blocker B4 says.

## 3. The dependency model, measured

Everything above is a package outside the workspace. Five probes asked the pinned compiler how such a
package can be reached. All five ran on `ubuntu-latest`, `windows-latest` and `macos-latest`.

| # | What the probe declared | Result on all three runners |
| --- | --- | --- |
| 1 | `Dep { name: "tls", source: .Blood, caps: [.Fs] }` | **refused** — `package.lock: external dependency 'tls' in package 'bloodflow.tls' needs blood pkg lock`; test verdict `listed=0 picked=0 executed=0 granted=0 refused=1` |
| 2 | `Dep { name: "tls", source: .Path { path: "../../vendor/probe-tls" } }` | **refused** — `dependency 'tls' at '../../vendor/probe-tls' does not resolve to a workspace member; declare both packages in a workspace at their common ancestor` |
| 3 | the same `.Path` edge, plus that directory listed in `workspace.blood` | **green** — `picked=616 executed=616 passed=616 failed=0 refused=0`, i.e. the 615 existing tests plus the probe's one |
| 4 | all 64 files of `pkg/tls` (2.4 MB) vendored as a member | **refused at `load`** — `vendor/blood-tls/package.blood: dependency 'verify' is not a workspace member; add it to workspace.blood or specify a source (.Blood, .Git, .Path)` |
| 5 | the same, plus `pkg/verify` (1.3 MB) vendored as a second member | `load` and `check` **green**; `test` **green at 1,448 tests** on all three runners; `lint` **red** |

Three consequences, each from a measurement rather than an expectation.

**A fetched package is gated by a lock file the pipeline cannot produce.** The CLI does have the verb —
its own help lists `pkg  manage dependencies (add, remove, update, lock, fetch, why, info, search, show,
graph)` — but `blood-ci.yml` has no step that runs it, this phase may not add one, and the compiler
exists only inside that workflow, so the file cannot be generated here either. Hand-writing a
`package.lock` whose whole purpose is to pin content hashes is the kind of guess this project has never
accepted. Probe 1 is what a caller sees without it: a fail-closed refusal, not a partial build.

**A `.Path` edge is not an escape from that gate — it is an alias for "workspace member".** Probe 2 is
the rejection, probe 3 the acceptance. The provenance comment in `blood/workspace.blood` already said
so in one sentence: *"Only workspace members are used: there are no fetched packages, so there is no
`package.lock` to pin until the first fetched dependency is added."*

**So the only reachable shape is vendoring third-party code into our own workspace, which imports its
debt into our gates.** Probe 4 shows the tree does not even load alone: `tls` declares
`test_deps: [Dep { name: "verify" }]` — a 1.3 MB model-checking harness — and that has to become a
member too. Probe 5 shows what membership then costs: `blood test` reports 1,448 tests, of which 832
belong to the vendored pair, and `blood lint` goes **red** on the vendored sources
(`advice lint[reverse_pop_drain]`, `lint[manual_for_else]`, `lint[swappable_str_params]` in
`vendor/blood-verify/{linear,liveness,run,space,model_judge}.blood`) while `bloodflow/*` stays clean. The
only ways to green that gate are to fork the vendored code or to weaken the gate — both barred. And a
green verdict that includes 832 tests of somebody else's crypto no longer means what this project's
verdicts have meant for thirty-two phases: *our* code passes.

## 4. The assurance finding — why the pure-Blood backend cannot carry this phase

The vendored candidate (`tls`) is real TLS, not a mock, and this phase does not call it unsafe in the
abstract. It is unsafe *for the guarantee this phase was asked to establish*, and it says so itself:

- `pkg/tls/README.md`, first block: *"**Blood TLS is early pre-alpha and unaudited. Do not use it in
  production.** APIs will change."*
- `pkg/tls/package.blood`, first line: *"EARLY PRE-ALPHA and UNAUDITED. Do not use in production."*
- `pkg/tls/tls-audit-onboarding.md`, security status: *"Early pre-alpha, unaudited pure-Blood TLS 1.3
  and X.509 implementation. **Do not use it in production.** Automated CI checks are not an
  independent audit."*
- The `tls.Tls` layer built on it is named, in the toolchain's own source, `tls.Unaudited`.

The decisive number is the certificate one. From the same README, on the pinned C2SP `x509-limbo`
path-validation suite: 9,810 cases total, 9,762 run, **9,740 passing**, and *"the 22 `xfail.tsv` entries
are 21 `false_accept` cases, where `pkg/tls` accepts a chain the suite rejects, and 1 `false_reject`."*
Twenty-one known cases where a chain that must be rejected is accepted — in the exact code path this
phase exists to guarantee. Phase 2.33's acceptance criteria are that invalid and untrusted chains are
rejected, that hostname mismatch and expiry are caught, and that verification is never silently
weakened. A backend with a documented acceptance list cannot be presented as meeting them, and
presenting it as "certificate validation enforced" would be precisely the misreport the phase forbids.

Two more limits, from the same document, bound what any claim could rest on: the BoringSSL BoGo shim is
*"not in CI"* (200 `DisabledTests`, 20 `XFailTests`), five libFuzzer/ASan harnesses are not public, and
the four crypto gates — `binsec`, `ctgrind`, `wycheproof`, `tls-limbo` — *"are required gates for
`release` and `publish`"* of the compiler, i.e. they run for compiler releases, not for our workspace
and not on our pushes. There is no independent audit behind any of it.

So: vendoring `tls` would mean shipping, as this product's TLS foundation, a stack whose own vendor
says not to, with a known list of chains it wrongly accepts, and 832 foreign tests standing in for our
verdict. That is not "TLS integrated safely", and no amount of local test server would change it.

## 5. The production backend — right crypto, wrong decision for this phase

`tls.awslc` is the backend the vendor designates for production: AWS-LC 5.19.0-1 (BoringSSL's
lineage, FIPS-validated upstream), TLS 1.3 only, statically linked through a C11 shim, with the
certificate path handled by AWS-LC rather than by `pkg/tls`. It is the one route here whose
certificate validation would not be ours to invent. It is also, on three counts, not something this
phase can adopt on its own authority:

1. **It is unsandboxed native code.** Adoption means `Dep { name: "tls.awslc", allow_ffi: true, caps:
   [.Fs, .Random] }` and `provide { tls.awslc.Sys, tls.awslc.Live }` at a root. The vendor's own words:
   *"Native code executes with full host process privileges; Blood does not sandbox foreign
   libraries."* Every other member of this workspace is `.blood` source with a declared capability set;
   this would be the first foreign binary in the trust chain, and enabling FFI is a project decision,
   not a phase step.
2. **It makes a third-party CDN a build dependency.** The archives are pinned by SHA-256 and fetched at
   build time from `https://anoma.ly/release/awslc/files/<sha256>/awslc-5.19.0-1-<target>.tar.gz` for
   eight targets (linux-x64/arm64, macos-arm64/x64, windows-x64, ios-arm64/sim, android-arm64).
   `blood-ci.yml` deliberately downloads nothing but the compiler and keeps no dependency cache
   ("Downloading and verifying it on every run is the safer default"); this would add a second external
   host to every run, on every platform, and the C shim must then compile with each runner's toolchain.
   This sandbox cannot reach `anoma.ly` at all, so **linkage on the runners is unverified here** — an
   honest "unknown", not a pass.
3. **It inherits §3 in full.** `tls.awslc` depends on `tls`, so it still needs `tls` (and `verify`, for
   its tests) to be members before any `.Path` edge resolves; the vendoring and the foreign-test-count
   problem do not go away, they grow by a 304 KB native
   package and a link step on each platform.

The right summary is that `tls.awslc` is a **decision to be taken**, with a supply-chain review and an
FFI policy attached, not a dependency to be slipped in behind a doc change. Phase 2.33 asks for TLS
*only if it can be integrated safely*; this route can plausibly become safe, but not silently, and not
in the same breath as the report that discovers it.

## 6. Licensing and provenance — verified

| Component | Version | License (as published) | Notes |
| --- | --- | --- | --- |
| `pkg/tls`, `pkg/tls/io`, `pkg/tls/awslc` (source) | v0.0.30 | **MIT**, `Copyright (c) 2026 Anomaly` — one repository `LICENSE`; `pkg/tls` carries no separate licence file | vendoring keeps the notice; no copyleft obligation |
| `anomalyco/awslc` prebuilt archives | `v5.19.0-1` | **MIT** wrapper, `Copyright (c) 2026 Anomaly` | upstream AWS-LC is **Apache-2.0** (plus ISC-licensed OpenSSL-derived parts), so redistributing the archives obliges us to carry AWS-LC's `NOTICE`/attribution even though the wrapper is MIT. Recorded as a condition of that route, not resolved by it |
| `anomalyco/awslc` build claims | — | — | *"This is not a fork. Upstream repositories are pinned by exact tag and commit SHA…, compiled with `BORINGSSL_PREFIX=anomaly_awslc`, audited for leaked symbols, and smoke-tested with a C11 program."* Verified as a claim; not verifiable here without reaching the host |
| C2SP `x509-limbo`, Wycheproof corpora | pinned | upstream (Apache-2.0 / MIT respectively) | used by the vendor's gates, not by this workspace |

No licence obstacle was found on any route. The obstacles are assurance (§4) and supply chain (§5),
which is worth saying plainly: this phase did not stop because of licensing, and a future phase will not
be unblocked by revisiting it.

## 7. What this phase deliberately did not do

- **No `bloodflow.tls` member, no TLS code, no HTTPS transport, no test.** Nothing was written that could
  be read as a working TLS layer. There is no `Connection.open_tls`, no `Handshake` wrapper, no
  certificate check, no `Transport` over TLS, and no `tests/` file claiming any of it.
- **No mock, stub, `Unaudited` wiring or "TODO" layer** — the phase's own rule, and the reason its
  report is short on code and long on evidence.
- **No `pkg/tls` or `pkg/verify` in the tree**, no `vendor/` directory, no `package.lock`, no change to
  `blood/workspace.blood` (still twelve members), no new capability anywhere, no FFI enabled.
- **No dependency on a public server, and no test that pretends to be one.** No certificate was
  generated, because no certificate has anything to verify.
- **No weakening of an existing check.** `blood-ci.yml` is unmodified; `load`, `check`, `lint`, `test`,
  both deterministic `run`s, the `diff`, and `build` all still run, still fail closed, and still
  annotate. Nothing was skipped to make room for TLS.
- **No Rust touched.** `crates/` and `ci.yml` are untouched, as in every phase.

## 8. Recommended next step, and the gate it must clear

The blocker is a toolchain and policy gap, not a design gap. Recommended, in order:

- **A — unlock fetched dependencies (preferred).** Pin and commit a `package.lock` produced by
  `blood pkg lock` from a reviewed workspace, so `Dep { name: "tls.awslc", allow_ffi: true }` resolves
  without vendoring, and add exactly one CI step that verifies the workspace against the committed lock.
  This is the only route that keeps third-party crypto *out* of our member list and our test count, and
  it is what the CLI is built for. It needs a decision on CI structure (one additive step) that this
  phase could not take under its own constraints.
- **B — adopt `tls.awslc` under an explicit FFI and supply-chain decision.** Requires: the archives
  fetched and verified on all three runners (unverified here), a written FFI policy, AWS-LC's
  Apache-2.0 notice in the tree, acceptance that `tls`+`verify` also become members, and a documented
  answer to "why is this host a build dependency".
- **C — do not build TLS on `tls.Unaudited`.** Not a fallback: §4 makes it a misreport waiting to
  happen. If a future phase wants it, it must be named unaudited in the product, which is not a TLS
  foundation.

Whichever route is taken, the phase that implements TLS should be held to these, and this one records
them so they cannot be softened later:

1. Invalid, untrusted, expired and hostname-mismatched chains rejected, proved by tests, with a real
   local CA and a local TLS server — no public network in CI.
2. Verification on by default with **no** switch that turns it off; a caller cannot opt out.
3. Platform trust store used where the platform has one, with the per-platform difference documented;
   an unsupported platform is documented, never quietly downgraded.
4. Only TLS 1.3-family configuration accepted; insecure protocol or cipher configuration refused at the
   type level where possible.
5. No certificate or key material in the repository, and no TLS material in logs.
6. Handshake and verification failures surfaced as structured errors, never as a retry that ignores
   them.

## 9. Verification record

| Run | Probe | Result |
| --- | --- | --- |
| `53091371820` | 1 — fetched `.Blood` dependency | failure on all three: `needs blood pkg lock`, `refused=1` |
| `53091596797` | 2 — `.Path` to a non-member directory | failure on all three: `does not resolve to a workspace member` |
| `53091897974` | 3 — `.Path` + member | **success** on all three: `picked=616 executed=616 passed=616 failed=0 refused=0` |
| `53092251799` | 4 — `pkg/tls` vendored as a member | failure on all three at `load`: `dependency 'verify' is not a workspace member` |
| `53092606939` | 5 — plus `pkg/verify` as a member | `load`/`check` green, `test` **1,448 passed** on all three, `lint` red on the vendored tree |

Every probe was scaffolding: `blood/vendor/`, `blood/bloodflow/tls/` and the `workspace.blood` edits that
referenced them were removed before this report was written, and `git diff origin/blood` is empty apart
from this document and its index entry. The delivered tree is Phase 2.32's, unchanged: twelve members,
615 tests, green on Linux, Windows and macOS.

## 10. Conclusion

**TLS cannot be integrated safely into this workspace at Blood 0.0.30, and this phase therefore stops
before it starts — deliberately, with evidence, and without a placeholder.**

Concretely: the dependency model admits only workspace members, so any TLS arrives as vendored
third-party code with its test corpus and its lint debt (§3); the pure-Blood stack is self-declared
unsuitable for production and carries 21 known certificate-path false accepts, which is the one
property this phase was asked to guarantee (§4); and the production backend needs unsandboxed native
code plus prebuilt binaries from a third-party CDN, which is a policy and supply-chain decision that a
report can recommend but must not smuggle in (§5). Nothing about the TCP foundation is in doubt: it is
merged, green on three platforms, and waiting for a TLS layer that can be defended.

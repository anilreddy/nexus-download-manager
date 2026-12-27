# Security and data handling

- NEXUS source crates forbid `unsafe_code`; SQLite's bundled native library is
  a dependency, not NEXUS application code. The vendored upstream zbus library
  is a separate dependency and is not covered by that NEXUS lint.
- SQL values are bound parameters. Migration and schema identifiers are
  static SQL strings.
- Logs use structured fields and exclude configuration contents, file names,
  credentials, tokens, and full local paths where possible. UI errors are
  generic and do not expose host paths or SQL internals.
- Configuration files and SQLite data remain in the user's local application
  directory. `NEXUS_DATA_DIR` is available for explicit test/deployment
  isolation; it does not elevate privileges or create a secret store.
- Add Download accepts metadata, not URLs to be fetched. Phase 1 performs no
  network request, including when a protocol string resembles HTTP or BitTorrent.
- Removing a saved task deletes only its database row. It does not delete user
  files.

## Dependency advisory status

CI run `52149107142` ran `cargo audit --file Cargo.lock` with cargo-audit
0.23.0. It reported no vulnerabilities and five allowed unmaintained warnings:
`paste 1.0.15`, `ttf-parser 0.25.1`, `zbus_names 4.3.5`, `zvariant 5.15.1`, and
`zvariant_derive 5.15.1`. No fixed upgrade was reported for those warnings.

RUSTSEC-2026-0724 affected registry zbus 5.19.0. Since the maintained GPUI and
AccessKit releases still require that zbus line and their zbus 6 migrations were
not released, `vendor/zbus/zbus` contains a focused local backport. It ignores
unknown header field codes and unknown flag bits, while continuing to reject
invalid field code zero. Regression tests exercise received-message decoding;
the dedicated Ubuntu zbus backport step passed in that CI run. The patch and its
provenance are documented in `vendor/zbus/BACKPORT.md`.

`cargo-audit` 0.23.0 queries crates.io registry sources only. The local zbus
path package is therefore not represented as an audited registry release; CI
checks its lockfile source explicitly and runs its tests separately. No advisory
is ignored, and the upstream advisory remains applicable to an unpatched registry
zbus 5.19.0 installation.

Dependency updates still require advisory review when the relevant tools are
available. A passing registry audit does not replace review of local patches or
manual validation of platform integrations.

# Security and data handling

- NEXUS source crates forbid `unsafe_code`; SQLite's bundled native library is
  a dependency, not NEXUS application code.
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
- Dependency updates require `cargo audit`/`cargo deny` review when those tools
  are added; this phase does not claim a completed vulnerability scan.

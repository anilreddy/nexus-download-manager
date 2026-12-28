# Performance and shutdown design

Phase 1 establishes the performance boundaries before adding transfer work.

- GPUI rendering does not execute SQL, migrations, configuration reads or file
  operations.
- SQLite access runs on a single dedicated Tokio worker. Commands use a bounded
  MPSC channel and `try_send`, so a stalled worker cannot grow an unbounded
  queue. Snapshots use a single-slot watch channel, retaining only the latest
  state and never waiting for snapshot capacity.
- The view replaces snapshots instead of spawning a task per update and keeps
  input subscriptions in one vector. Long lists should move to GPUI Kit's
  virtual list when actual saved metadata exceeds the Phase 1 simple-list
  design.
- Statistics use integer byte counts and integer progress values; no transfer
  timing or progress animation is invented.
- SQLite uses WAL and a busy timeout. File-backed databases use a small pool
  (four connections); private in-memory databases use one connection. Writes
  are serialized by the worker rather than competing UI threads.
- Shutdown uses an independent watch signal (with `UiCommand::Shutdown` as a
  queued signal), stops accepting commands, and closes the SQLx pool. The
  application joins the storage thread after the native event loop exits.

These are design foundations, not benchmark claims. Measure frame time,
startup latency, database lock wait and shutdown duration on each supported OS
before optimizing or claiming production performance.

## Limited CI observation

GitHub Actions run [#43](https://github.com/anilreddy/nexus-download-manger/actions/runs/52150149734)
completed Ubuntu's native X11 smoke test with
`startup_to_visible_window_ms = 1050`,
`shutdown_after_window_close_ms = 284`, and application exit code `0`.
The window title was `NEXUS`, and the script confirmed that a screenshot was
created. This is one hosted-runner observation, not a repeatable benchmark or
a Windows/macOS measurement. Frame time, database lock wait, interaction
latency, variance across repeated runs and repeatability remain unmeasured.

The smoke metrics are diagnostic evidence only. Do not use the single run to
set performance targets or make comparative claims.

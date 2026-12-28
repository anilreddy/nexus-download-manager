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

## Phase 2 measured results (local sandbox, 2026-12-28)

Repeatable benchmarks live in `crates/nexus-http/tests/benchmarks.rs`
against the local mock HTTP server on loopback (no external network).
Run with `cargo test -p nexus-http --test benchmarks -- --nocapture`.
Results on this sandbox (Rust 1.100.0, shared 1.5-CPU VM):

| Benchmark | Result |
|---|---|
| Single-stream, 8 MiB | 150 ms, 53.3 MiB/s |
| Segmented (4 segments), 8 MiB | 151 ms, 53.1 MiB/s |
| Pause overhead (flag → Paused state) | 26 ms |
| Startup recovery, 1 incomplete task | 952 µs |

Segmented downloads show no throughput gain on loopback because the
loopback link is not the bottleneck; segmentation helps on
bandwidth-limited or high-latency links, not here. This is a measured
observation, not a claim that segmentation is faster in general.
Memory consumption during the 8 MiB transfers stayed bounded (streaming
64 KiB chunks; no whole-file buffering), but no peak-RSS number was
recorded, so none is claimed. UI responsiveness during active transfers
was not measured on a graphical session and remains unvalidated.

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

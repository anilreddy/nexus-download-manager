# Performance and shutdown

> **Historical Phase 2 evidence:** the measurements below are loopback
> mock-server observations and an earlier graphical smoke run, not Phase 3
> real-network benchmarks. Current Phase 3 CI and acceptance status are in
> [Testing and acceptance](testing.md).

## Runtime boundaries

- Network reads and file writes run asynchronously in the HTTP engine; GPUI
  rendering does not perform blocking transfer I/O.
- HTTP response bodies are streamed in bounded chunks rather than buffered
  as whole files.
- A semaphore bounds concurrent downloads and a per-download semaphore bounds
  segment workers.
- Progress events are throttled; the bounded event channel uses non-blocking
  progress emission so a slow UI consumer cannot stall network transfers.
- SQLite persistence is handled asynchronously. Resume metadata is checkpointed
  periodically and at pause/final state transitions.
- Speed limits use shared token buckets for global and per-download rates.

These are implementation boundaries, not guarantees of a particular throughput
or UI frame rate. Measure real workloads on each supported OS before setting
production performance targets.

## Phase 2 mock-server measurements

Repeatable benchmark tests live in
`crates/nexus-http/tests/benchmarks.rs` and use a local mock HTTP server.
Run:

```sh
cargo test -p nexus-http --test benchmarks -- --nocapture
```

Recorded sandbox observations (Rust 1.100.0, shared 1.5-CPU VM, loopback):

| Benchmark | Observation |
|---|---:|
| Single-stream, 8 MiB | 150 ms, 53.3 MiB/s |
| Segmented (4 segments), 8 MiB | 151 ms, 53.1 MiB/s |
| Pause overhead (flag to Paused state) | 26 ms |
| Startup recovery, 1 incomplete task | 952 µs |

These are environment-specific observations, not external-network throughput
claims. Segmentation did not improve throughput on loopback because the
loopback link was not the bottleneck. No peak-RSS measurement was recorded.

## CI graphical smoke observation

CI run [#58](https://github.com/anilreddy/nexus-download-manager/actions/runs/52225771649)
passed the Linux native graphical smoke step. The smoke test confirms the app
can start, expose its window, capture a screenshot and exit after a close
request. This does not validate interactive download controls or visual
quality. The screenshot still requires human review.

## Outstanding measurements

- Real-network throughput and behavior across high-latency and constrained links.
- Peak memory for large transfers and many concurrent downloads.
- UI frame time and responsiveness during active segmented transfers.
- Startup, shutdown and interaction latency across Windows, Linux and macOS.
- Repeatability and variance across multiple runs and machines.

Do not describe the mock-server numbers or one CI smoke run as a production
performance baseline.

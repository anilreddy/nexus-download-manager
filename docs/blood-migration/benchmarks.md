# Current Rust baseline and benchmark methodology

## Rules for interpreting this document

- A measurement is tied to a commit, runner, fixture, command and sample count.
- Passing an integrity assertion is not a throughput measurement.
- Loopback results are not external-network claims.
- End-to-end transfer throughput is not raw device throughput.
- Missing CPU, RSS or disk counters are written as **not measured**, never inferred.
- Blood has no numbers because no Blood compiler ran in Phase 0.

## Executed baseline

- Baseline commit: `d87da37816ef82ca008f119e5a74776eea1df58c`
- CI run: [52710885853](https://github.com/anilreddy/nexus-download-manager/actions/runs/52710885853)
- Linux job: [163132532741](https://github.com/anilreddy/nexus-download-manager/actions/runs/52710885853/job/163132532741)
- Runner label/toolchain: GitHub-hosted Ubuntu 24.04, Rust 1.100.0
- Benchmark command in workflow: `cargo test -p nexus-http --test benchmarks -- --nocapture`
- Fixture: local Tokio HTTP server on `127.0.0.1`, deterministic bytes, 8 MiB response, temporary output directory and in-memory SQLite
- Samples: one measured run per mode in that job

The GitHub check annotations for that exact baseline reported:

| Scenario | Executed observation |
|---|---:|
| Single stream, 8 MiB | 273.555840 ms; 29.2 MiB/s |
| Adaptive segmented, four configured segments, 8 MiB | 148.369783 ms; 53.9 MiB/s |
| Pause after real segmented progress | 25.866826 ms |
| Startup recovery, one incomplete task | 1.634329 ms |
| Linux app startup to visible window | 2,087 ms |
| Shutdown after native window close | 1,289 ms; exit code 0 |

These are current-Rust baseline observations, not acceptance thresholds. The sample count is too small for variance analysis.

## Correctness evidence executed in the same baseline CI

The workflow's workspace tests passed on Ubuntu 24.04, Windows latest and macOS 15 Intel. The HTTP integration suite includes deterministic byte-equality checks for single and segmented output, three concurrent downloads, pause/resume, validator change, disconnect recovery, shutdown checkpoint/restart recovery and failure paths. Those tests establish scenario coverage for that commit, but their check output does not expose per-scenario timing, CPU, RSS or disk counters.

| Required dimension | Phase 0 evidence | Measurement status |
|---|---|---|
| Single HTTP | 8 MiB loopback benchmark and byte-equality integration test | Wall/throughput measured once |
| Segmented HTTP | 8 MiB four-segment loopback benchmark and byte-equality integration test | Wall/throughput measured once |
| Concurrency | Integration test starts three 256 KiB downloads and verifies completion | Correctness only; performance not measured |
| Large file | 8 MiB deterministic fixture is the largest executed benchmark fixture | Measured for 8 MiB only; no 1+ GiB baseline |
| Interrupted recovery | Pause/recovery benchmark plus restart/shutdown integration tests | Pause and one-task recovery latency measured once |
| CPU | No per-scenario CPU counter in artifact/check annotations | **Not measured** |
| Memory | No peak-RSS counter in artifact/check annotations | **Not measured** |
| Disk throughput | Output is synced/finalized, but no per-process/device I/O counter | **Not measured** |
| Integrity | Deterministic full-byte equality in integration tests; optional server SHA-256 code path exists | Correctness pass, not throughput |
| BitTorrent | Parser/storage/session tests; no controlled swarm performance run | **Not measured** |

Phase 0 explicitly leaves the unmeasured cells open rather than recycling old numbers or estimating them.

## Reproduction of the executed observations

On a machine with the repository's native prerequisites and Rust 1.100.0:

```sh
git checkout d87da37816ef82ca008f119e5a74776eea1df58c
cargo test -p nexus-http --test benchmarks -- --nocapture
```

Expected output has these labels, while values vary by host:

```text
single-stream: ...
segmented (4): ...
pause overhead: ...
startup recovery for 1 task(s): ...
```

The benchmark asserts only a low loopback sanity floor and a two-second recovery bound. Do not turn the observations above into brittle CI thresholds.

## Controlled comparison matrix for Phase 1

Run Rust and any Blood prototype on the same dedicated runner, filesystem and build mode. Avoid shared-host comparisons when claiming relative performance.

| ID | Fixture | Mode | Repetitions after warm-up | Required result |
|---|---|---|---:|---|
| H1 | 256 MiB deterministic local response, fixed 64 KiB server chunks | one stream | 5 | exact SHA-256/full deterministic digest; finalized output |
| H2 | same bytes/server | four segments | 5 | same digest as H1; non-overlapping complete ranges |
| H3 | eight independent 64 MiB fixtures | concurrency cap 1, 4, 8 | 5 each | every digest and task state correct |
| H4 | sparse/generative 1 GiB fixture | one and eight segments | 3 each | bounded RSS; exact digest; no whole-body buffering |
| R1 | 256 MiB slow fixture interrupted at 10–30% | pause, process stop, recover, resume | 10 | no regression/loss beyond last acknowledged checkpoint; exact final digest |
| R2 | validator changes while paused | resume | 5 | old partial rejected/restarted; exact new digest |
| C1 | malformed/overlap/out-of-bounds checkpoint corpus | recovery only | full corpus | fail closed, no path escape/write |
| D1 | preallocated 1 GiB positioned-write fixture on dedicated volume | one/four/eight writers | 5 | record committed bytes and fsync latency separately |

A local fixture server must record request count, byte ranges, concurrent connections and bytes sent. Its generated byte at offset `n` must be deterministic, allowing digest verification without retaining a source file in memory.

## Metrics and collection

For each sample record:

- commit and dirty status;
- OS/kernel, CPU model/count, RAM/swap, filesystem and storage device;
- compiler version, build profile and feature flags;
- scenario ID, fixture size, segment/concurrency limits and rate limits;
- wall time and end-to-end MiB/s;
- user/system CPU time and calculated CPU utilization;
- peak RSS;
- per-process bytes read/written where the OS exposes them;
- final sync/finalization latency;
- pause acknowledgement and recovery latency;
- request/range/retry counts;
- digest and final state;
- all raw samples, median, min/max and a dispersion statistic.

On Linux, run the already-built test/benchmark executable directly under `/usr/bin/time -v` for CPU and peak RSS. Capture `/proc/<pid>/io` at process start/end for process I/O counters, understanding that page cache and filesystem semantics limit what `write_bytes`/`read_bytes` mean. Use a dedicated volume and explicit cache policy for D1; otherwise label it end-to-end committed-file throughput, not hardware throughput.

Example collection shape (the exact test binary path comes from Cargo's JSON build messages):

```sh
cargo test -p nexus-http --test benchmarks --no-run --message-format=json \
  > artifacts/phase1/cargo-build.json
/usr/bin/time -v -o artifacts/phase1/time.txt \
  target/debug/deps/benchmarks-<hash> \
  benchmark_single_stream_and_segmented_throughput --exact --nocapture \
  > artifacts/phase1/stdout.txt 2> artifacts/phase1/stderr.txt
```

Do not compare a debug Rust binary with a release Blood binary. Add release-profile benchmark targets for both before a competitive comparison.

## Integrity methodology

- Use a deterministic offset-based generator and publish its algorithm.
- Verify every final output, not a sample of ranges.
- Check both an independent digest and expected byte count.
- For resume, preserve the original expected digest across restart.
- Deliberately corrupt one checkpoint and one partial file and prove detection.
- Record whether the digest implementation is Rust `sha2`, a system tool, or Blood code. Blood's official cryptography warning means a Blood digest can be a test oracle exercise, not the only production trust anchor.

## Promotion policy

No Blood implementation is promoted because one median is faster. It must first match lifecycle, durability, path safety, integrity, memory bounds and shutdown behavior. Regressions require investigation; there is no fabricated percentage threshold in Phase 0.

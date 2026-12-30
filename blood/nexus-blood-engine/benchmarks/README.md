# Foundation overhead benchmark

Phase 1 measures the real child-process boundary rather than a synthetic Blood loop. The Rust integration test `blood_runtime::tests::process_initialization_and_round_trip_overhead` builds this package in release mode, starts it once, records initialization latency, then records 100 sequential `probe` round trips over the persistent bounded JSON-lines channel.

The test prints all aggregate values as `blood-foundation-overhead:` and asserts protocol correctness and clean shutdown, but deliberately has no machine-specific latency threshold. CI publishes the raw output as an artifact and a job summary. Compare results only on the same runner class and commit.

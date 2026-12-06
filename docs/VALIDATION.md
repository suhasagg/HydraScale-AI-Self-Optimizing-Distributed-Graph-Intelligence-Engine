# Validation protocol

Run the unit suite with cargo test --all-targets and python3 -m unittest discover -s tests -v.

For a running HydraDB, seed a dedicated graph using bench/seed.py; then run python3 bench/smoke.py. It checks four typed query templates against direct upstream reads, verifies fresh reads bypass cache, and fails on missing fixtures or partial pages. The graph must remain stable for the comparison.

Run bench/run.py for the live A/B performance experiment. Publish raw JSON, exact upstream version, machine, storage class and cache state. Repeat randomized trial ordering before comparing production results.

Offline policy research: provide a chronologically sorted JSONL file containing opaque key, timestamp_ms, cost_ms for stale-tolerant reads. Run python3 bench/policy_replay.py trace.jsonl. This selects a frequency admission threshold on the first 70% and compares it with the current policy on the held-out 30%. Cost estimates omit gateway overhead and do not demonstrate live performance. No policy is deployed automatically.

CI status is external to this document. A failed or unavailable build is not evidence of readiness; investigate logs and obtain a successful build and live smoke run before deployment.

## Advanced validation
Run `cargo run --example kernel` and the Python advanced tests. `bash scripts/live-ci.sh` uses the documented HydraDB 0.5.0 Docker release with a disposable fixture. The scale workflow is manual and requires a self-hosted runner and dedicated graph, with explicit authorization; it is not a completed benchmark. Use an exact image digest and publish raw results for reproducible measurements.

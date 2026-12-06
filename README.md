
# HydraScale AI

**Self-optimizing graph workload gateway and performance research platform for HydraDB.**

![System architecture](docs/graphics/01-system-architecture.svg)

**Rust 2021 · HydraDB HTTP API · Adaptive optimization** — [Build and integration workflows](../../actions)

> Independent community project; not affiliated with or endorsed by HydraDB. This release implements an external gateway, not a fork of the database kernel. Live integration and performance targets are unverified until the workflows pass.

## Vision

AI agent memory, GraphRAG, code dependency graphs and knowledge retrieval produce skewed, repetitive and multi-hop graph workloads. Object-store-native databases offer durable storage and elastic compute, but optimizing query locality and cost without changing query semantics requires careful measurement. HydraScale is an experiment in making the workload layer adaptive while HydraDB retains authority over consistency and storage.

The central hypothesis: repeated, explicitly stale-tolerant reads can avoid redundant upstream queries, and workload telemetry can guide future optimizations. This is not a claim of superior throughput or lower object-store cost without measured evidence.

## Contents

- [Architecture](#architecture)
- [Implemented capabilities](#implemented-capabilities)
- [Quick start](#quick-start)
- [API](#api)
- [Benchmarking](#benchmarking)
- [Operations and security](#operations-and-security)
- [Advanced research implementations](#advanced-research-implementations)
- [Animated diagram gallery](#animated-diagram-gallery)
- [Roadmap](#roadmap)

## Architecture

![Query routing and consistency branches](docs/graphics/02-query-routing.svg)

The gateway selects a fixed parameterized Cypher template from a workload enum, preserving the requested hop range, ordering and limit. It does not attempt arbitrary query equivalence or cross-cell snapshot merging. Every miss contacts the configured graph and cell via the documented HTTP API. Typed cells, original bookmark and read epoch remain untouched. Cursor-bearing pages are returned but never cached; the current API does not implement cursor continuation.

See [full system design](docs/DESIGN.md) for capacity, failure model, consistency and architecture decisions.

## Implemented capabilities

| Capability | Status and mechanism |
| --- | --- |
| Real HydraDB API adapter | Implemented against upstream documented HTTP contract; live validation pending |
| Read routing | Fixed one-, two-, three-hop and degree workload templates |
| Adaptive admission | Online shadow trials, opt-in promotion and rollback; bounded key history |
| Graph result cache | FIFO capacity, monotonic TTL, generation-aware invalidation |
| Prefetch | Opt-in hints and learned transitions, at most two concurrent background jobs |
| Write batching | Optional fixed FOLLOWS edge batch, maximum 1024 |
| Safety | Token auth, TLS upstream outside loopback, bounded input/output, no arbitrary Cypher |
| Observability | Workload counters, cache hits, errors, EWMA upstream latency |
| Benchmarking | Live A/B harness and streamed synthetic graph seeding |
| Deployment | Docker build, Kubernetes example, CI and unit tests |
| Learned planner and index advisor | Reference Rust snapshot planner and measured-input Python advisor; HydraDB kernel integration not implemented |
| Parallel snapshot traversal | Rust threads and sharded local worker processes for immutable exports; live multi-cell snapshot execution not implemented |
| KV-cache-aware context packing | Stable prefix, token budget and provider usage extraction; live inference savings not measured |
| Billion-edge validation | Not performed |

## Adaptive policy

![Online shadow policy and rollback](docs/graphics/03-adaptive-policy.svg)

Default admission on second observation reduces pollution from one-off reads. Online shadow policies compare thresholds 1, 2, 3 and 5 every 256 stale-tolerant requests. Opt-in promotion requires a 13-hit margin; a subsequent upstream failure rate above 5% with at least 20 attempts returns to threshold 2. Shadow hits are estimates, not live latency improvements. The key-history table is bounded; each workload tracks request count, upstream latency EWMA, errors and hits. Prefetch uses explicit hints or opt-in learned transition predictions and is disabled by default. The gateway does not train an LLM or rewrite its own code. Future learned policies should be evaluated on held-out traces and promoted only after correctness and cost gates pass.

### Result-cache lifecycle

![Result-cache identity, hit, miss, insertion and expiration](docs/graphics/08-cache-lifecycle.svg)

The cache accepts only complete, bounded responses and preserves their original metadata. An independent local generation guards against caching across gateway-mediated writes.

### Predictive graph prefetch

![Transition learning and bounded prefetch execution](docs/graphics/09-predictive-prefetch.svg)

The predictor uses observed successor keys rather than guessing graph queries; background fetches share the same upstream concurrency budget.

## Consistency and mutation safety

![Mutation safety and cache invalidation](docs/graphics/04-mutation-safety.svg)

Fresh is the default, bypasses the cache and forwards HydraDB strong consistency. Causal reads bypass cache and can carry a singular bookmark; strong reads can also carry a bookmark. Bounded-stale explicitly accepts a previous result within the configured local TTL. This is not a global freshness guarantee for external writers, multiple replicas or time spent executing the original query. The cache age is measured from insertion, not from the graph commit. The gateway invalidates its local cache before and after writes and suppresses insertion during outstanding mutations. HydraDB retains snapshot and writer semantics. No automatic retries; timeout can mean unknown commit outcome.

### Strong, causal and bounded-stale reads

![Three distinct read guarantees and their execution paths](docs/graphics/10-consistency-modes.svg)

A causal bookmark is forwarded to HydraDB; bounded-stale cache responses cannot satisfy a bookmark. Batch requests contain independent reads rather than one distributed snapshot.

## Quick start

1. Start a dedicated HydraDB local instance using its [official Docker instructions](https://github.com/hydra-db/hydradb#run-with-docker). Do not point benchmarks at production.
2. Configure credentials and build with Rust.

```bash
cp .env.example .env
# Edit .env with your HydraDB token and a random gateway token.
set -a; source .env; set +a
cargo test
cargo run --release
```

In a separate terminal load the same environment and seed a dedicated graph:

```bash
set -a; source .env; set +a
python3 bench/seed.py --nodes 1000 --degree 10 --confirm-dedicated-graph
curl -fsS http://127.0.0.1:8080/readyz
curl -fsS http://127.0.0.1:8080/v1/read \
  -H "Authorization: Bearer $GATEWAY_TOKEN" \
  -H 'Content-Type: application/json' \
  -d '{"workload":"neighbors","src":1000000,"limit":100,"consistency":"fresh"}'
```

The direct API uses `POST /v1/graphs/{graph_id}/query`, bearer token, `X-Graph-Namespace` and mandatory `cell_id`. See [HydraDB usage documentation](https://github.com/hydra-db/hydradb/blob/main/USING-HYDRADB.md).

## API

| Endpoint | Purpose | Auth |
| --- | --- | --- |
| GET /healthz | Process liveness | No |
| GET /readyz | Upstream public endpoint connectivity | No |
| POST /v1/read | Typed graph workload | Bearer |
| POST /v1/edges | Bounded edge upsert, disabled by default | Bearer |
| POST /v1/reads | Parallel batch of 1–16 independent reads, not one shared snapshot | Bearer |
| GET /v1/policy | Policy state and EWMA telemetry | Bearer |
| GET /metrics | Prometheus-format counters | Bearer |

Read workload values: `neighbors`, `two_hop`, `three_hop`, `degree`. Source is a nonnegative signed-64-bit-compatible integer. Limit 1–500 (degree ignores limit). Two/three-hop workloads return distinct reachable endpoints including cycles; they are not shortest-path queries. Cache keys include workload, source and limit. Example explicit stale read with hints:

```json
{"workload":"two_hop","src":1000000,"limit":100,"consistency":"bounded_stale","prefetch":[1000001,1000002]}
```

Response envelope: `source` (cache/upstream), `cache_age_ms`, and `data` (original HydraDB response). No claim that a cached query ID is a new upstream execution.

Write body: `{"rows":[{"src":1000000,"dst":1000001}]}`. Only enable writes for authorized graph operators. No client-supplied query strings or arbitrary labels.

## Benchmarking

![Benchmark methodology](docs/graphics/05-benchmark-pipeline.svg)

```bash
python3 bench/run.py --requests 2000 --workers 8 --nodes 1000 --output results/benchmark.json
```

Same seeded, read-only workload across direct strong and causal HydraDB reads, fresh gateway and explicitly stale-tolerant gateway. A semantic precheck compares typed columns and rows before timing. Report p50, p95, p99, throughput, hits and errors. Warmup is explicit; sequential mode order can bias results, so repeat with controlled cold/hot states and independent trials before publication. Inspect upstream admin metrics separately. No fabricated charts or performance numbers.

### Proposed scale ladder (not executed)

![Planned scale verification ladder; no benchmark results implied](docs/graphics/19-scale-ladder.svg)

| Vertices | Degree | Submitted edge upserts |
| ---: | ---: | ---: |
| 1,000 | 10 | 10,000 |
| 100,000 | 10 | 1,000,000 |
| 1,000,000 | 10 | 10,000,000 |
| 10,000,000 | 10 | 100,000,000 |
| 100,000,000 | 10 | 1,000,000,000 |

Only run larger scales with capacity planning, dedicated graph IDs, storage budgets, independent verification of edge counts and explicit operator approval. The generator streams batches, but the benchmark runner is intended for moderate request counts.

### Evaluation gates

1. Exact typed result equivalence on a stable graph.
2. No silent loss of errors, cursor pages or mutation outcomes.
3. Measure p95/p99, successful requests/sec and upstream resource use.
4. Compare equal semantics; stale-cache results must not be marketed as strong-read speedups.
5. Publish commit SHA, HydraDB image digest, hardware, graph distribution and raw JSON.
6. Upstream improvements require reproducible bottlenecks and approved issues.

## Live integration and offline policy research

Run `python3 bench/smoke.py` against a seeded, stable dedicated graph to verify all four typed read templates and fresh-read bypass. Use `python3 bench/policy_replay.py trace.jsonl` to evaluate candidate admission thresholds on a chronological training split and held-out trace. This is offline research, not autonomous deployment or a measured latency improvement. See [validation protocol](docs/VALIDATION.md).

### Live validation workflow

![Disposable HydraDB fixture and live integration smoke tests](docs/graphics/18-live-validation.svg)

The smoke workflow starts a local upstream instance, verifies readiness, launches the gateway, and checks typed results. The workflow is an executable validation path; a successful run has not been established.

## Operations and security

![Kubernetes deployment topology](docs/graphics/06-deployment.svg)

The default server binds loopback. Docker exposes HTTP inside the container; terminate TLS at a trusted ingress, restrict network access, supply secrets externally, and point to an HTTPS HydraDB endpoint. Kubernetes sample disables cache for multi-replica deployment and uses an unprivileged user and read-only filesystem. Replace image and upstream placeholders. It is a starting manifest, not a complete production environment.

| Environment | Default |
| --- | --- |
| HYDRA_URL | http://127.0.0.1:8443 |
| HYDRA_NAMESPACE / GRAPH / CELL | default / default / cell-0 |
| GATEWAY_TOKEN / HYDRA_TOKEN | Required |
| CACHE_ENTRIES | 512 |
| CACHE_TTL_MS | 3000 |
| UPSTREAM_TIMEOUT_MS | 10000 |
| MAX_CONCURRENCY | 32 |
| ENABLE_PREFETCH / ENABLE_WRITES | false / false |
| AUTO_TUNE / PREDICTIVE_PREFETCH | false / false |

Cache max 2048 entries, 32 KiB serialized each; upstream payload max 1 MiB, inbound JSON max 128 KiB. Set memory limits for additional deserialization overhead. See [SECURITY.md](SECURITY.md) for threat boundaries. Metrics are per process and counters reset on restart. No multi-tenant isolation, distributed cache invalidation or full circuit breaker is claimed.

### Backpressure and bounded failure handling

![Authentication, concurrency admission, upstream limits and response validation](docs/graphics/16-backpressure.svg)

### Observability and diagnostics

![Gateway metrics, policy telemetry and separate HydraDB monitoring](docs/graphics/17-observability.svg)

## Repository layout

```text
src/lib.rs                  API, cache, policy, client, unit tests
src/main.rs                 Runtime configuration and graceful shutdown
bench/seed.py               Streaming idempotent edge batches
bench/run.py                Direct/fresh/cached benchmark
tests/                      Benchmark helper tests
docs/DESIGN.md              Design and correctness invariants
docs/images/                Static and animated SVG graphics
deploy/kubernetes.yaml      Sample deployment
.github/workflows/ci.yml    Build, tests and container check
```

The 20 primary diagrams are local static SVG assets with explicit intrinsic dimensions, matching viewBox, accessible titles and descriptions, and no JavaScript, external fonts or Mermaid runtime. Twelve animated SVGs are embedded in the animation gallery; the 20 static diagrams are preserved.

## Advanced research implementations

![Independent research modules](docs/graphics/07-research-map.svg)

- `src/adaptive.rs`: online shadow admission, guarded opt-in policy promotion, rollback and bounded transition prediction.
- `src/kernel.rs`: independent immutable adjacency kernel, serial and parallel plan alternatives, measured EWMA cost model and exact output equivalence checks. Run `cargo run --example kernel`. It is not installed into HydraDB's own query engine.
- `research/snapshot.py`: hash-pinned shard manifests and local worker-process frontier expansion. Requires an operator-provided consistent export; no remote cluster or live cross-cell snapshot claim.
- `research/index_advisor.py`: rank candidate indexes using measured scan/index/write costs under a byte budget; no schema mutations or unsupported DDL.
- `research/object_cache.py`: versioned S3 object loader, SHA256 integrity checks, bounded LRU and learned prefetch for exported objects; not a SlateDB internal cache interceptor. Install boto3 to use the S3 adapter.
- `research/context.py`: deterministic stable system prefix, evidence selection with caller-supplied tokenizer, prompt budget, and provider cached-token reporting. Install tiktoken for supported model tokenizers. This does not manipulate the LLM's internal KV cache.
- `bench/scale.py`: explicit scale data loader with label-first batches, exact anchored count verification and raw JSON output.

### Learned graph execution planner

![Reference learned planner and serial versus parallel execution](docs/graphics/12-learned-planner.svg)

The reference Rust engine compares elapsed execution costs and checks identical output before recording plan observations. This is not a replacement for HydraDB's own planner.

### Parallel immutable snapshot traversal

![Hash-pinned graph shards and parallel local workers](docs/graphics/13-sharded-traversal.svg)

### Predictive versioned object cache

![Versioned S3 object reads, digest verification and prefetch](docs/graphics/14-object-cache.svg)

### Index recommendations

![Index cost model and operator approval boundary](docs/graphics/15-index-advisor.svg)

### LLM KV-cache-aware context engineering

![Stable prompt prefix and dynamic evidence packing](docs/graphics/11-kv-prefix.svg)

A deterministic prefix can enable provider-side prefix caching where supported. The module does not control the provider's internal KV cache, and no inference cost savings have been measured.

### Live integration and scale workflows

[Live HydraDB integration](../../actions/workflows/live-hydradb.yml) starts the upstream Docker image, seeds a dedicated fixture, runs smoke and A/B checks. [Scale workflow](../../actions/workflows/scale.yml) requires an explicitly approved dedicated graph and configured self-hosted runner; no resources are provisioned automatically. Large tests are expensive and not yet run. Example after configuring a dedicated graph:

```bash
python3 bench/scale.py --edges 100000000 --confirm-dedicated-graph
```

## Animated diagram gallery

All 12 animations are embedded directly below. The 20 static architecture diagrams above remain available independently of animation support. SVG motion uses native SMIL and does not require JavaScript or external assets. Some viewers disable SVG animation; in that case the labels and arrows remain visible.

### System architecture

![Animated System architecture](docs/images/architecture.svg)

[Open SVG directly](docs/images/architecture.svg)

### Query execution

![Animated Query execution](docs/images/query-flow.svg)

[Open SVG directly](docs/images/query-flow.svg)

### Adaptive admission

![Animated Adaptive admission](docs/images/learning.svg)

[Open SVG directly](docs/images/learning.svg)

### Benchmark pipeline

![Animated Benchmark pipeline](docs/images/benchmark.svg)

[Open SVG directly](docs/images/benchmark.svg)

### Advanced optimization

![Animated Advanced optimization](docs/images/advanced.svg)

[Open SVG directly](docs/images/advanced.svg)

### Graph cache lifecycle

![Animated Graph cache lifecycle](docs/animations/cache-lifecycle.svg)

[Open SVG directly](docs/animations/cache-lifecycle.svg)

### Predictive prefetch

![Animated Predictive prefetch](docs/animations/predictive-prefetch.svg)

[Open SVG directly](docs/animations/predictive-prefetch.svg)

### Policy promotion and rollback

![Animated Policy promotion and rollback](docs/animations/policy-rollback.svg)

[Open SVG directly](docs/animations/policy-rollback.svg)

### Parallel immutable snapshot traversal

![Animated Parallel immutable snapshot traversal](docs/animations/snapshot-traversal.svg)

[Open SVG directly](docs/animations/snapshot-traversal.svg)

### KV-cache-aware context packing

![Animated KV-cache-aware context packing](docs/animations/kv-prefix.svg)

[Open SVG directly](docs/animations/kv-prefix.svg)

### Versioned object cache

![Animated Versioned object cache](docs/animations/object-cache.svg)

[Open SVG directly](docs/animations/object-cache.svg)

### Mutation safety

![Animated Mutation safety](docs/animations/mutation-safety.svg)

[Open SVG directly](docs/animations/mutation-safety.svg)

The original [mutation safety](docs/images/consistency.svg) and [deployment](docs/images/deployment.svg) illustrations also remain available.

## Roadmap

![Engineering milestones and remaining upstream validation](docs/graphics/20-roadmap.svg)

- **P0:** Validate against a running pinned HydraDB release and add integration and failure tests.
- **P1:** Validate online admission on real workloads and compare with LRU/TinyLFU and size-aware policies.
- **P2:** Object-storage read telemetry, cache-prefetch experiments, index recommendations and maintainer-reviewed Rust kernel changes.
- **P3:** Distributed snapshot-aware scheduling, fault injection, 100M/1B edge tests.
- **P4:** Separate context packing and KV-cache-aware retrieval research for AI workloads.

## Upstream references

- [HydraDB core](https://github.com/hydra-db/hydradb)
- [HydraDB architecture](https://github.com/hydra-db/hydradb/blob/main/architecture.md)
- [HydraDB benchmark](https://github.com/hydra-db/benchmark)

This repository is independent; upstream HydraDB has its own license and contribution rules. No performance claims or upstream endorsements are implied.

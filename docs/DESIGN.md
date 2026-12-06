# System design and invariants

## Scope and trust boundaries
HydraScale is an external, single-scope optimization gateway; HydraDB remains authoritative. The project uses the documented HTTP endpoint and typed response envelope, not internal storage APIs. It never rewrites arbitrary Cypher or fans out a snapshot across cells. Each process has one namespace, graph, cell and bearer-token trust domain.

## Control and data planes
Requests enter a bounded admission semaphore. The read compiler selects a fixed, parameterized template; hop depth and limit are explicit request semantics. Fresh reads always contact HydraDB. Bounded-stale reads may use a process-local cache, with cache age and original snapshot metadata returned. Cache keys include the workload, source and limit; graph scope is immutable per process. Cache admission requires two observations of a key, limiting one-shot pollution. Frequency history is capped and reset under high cardinality. Entries expire by monotonic time and FIFO bounds memory; partial cursor pages and large values are excluded. The two-slot speculative worker pool consumes the same global upstream budget and only uses caller-provided hints.

## Consistency and writes
A fixed UNWIND batch accepts at most 1024 edges. It follows HydraDB's documented idempotent batch form, unlike single CREATE. No retries on mutation failures; unknown outcomes require reconciliation. A write guard increments the local generation and clears cache on entry and exit, including cancellation. In-flight write count blocks cache insertion while writes are outstanding. A cache hit concurrent with a write may still represent an earlier snapshot: this is explicitly bounded-stale. External writes and other replicas cannot invalidate local state; strict users must select fresh mode. Fresh means request forwarded, not a cross-cell serializability guarantee. No claims about object-store reads can be made without HydraDB admin metrics.

## Learning and optimization
The current policy is deterministic online frequency admission with EWMA cost telemetry. No LLM, reinforcement learning, SQL equivalence, or kernel modification is implied. Next experiment: trace replay against candidate TTL/admission policies, compare hit rate, p95 and memory, then use shadow testing before promotion. Index advice requires real kernel telemetry and maintainer-approved APIs; do not deploy an unverified index operation. For parallel execution, scale gateway replicas while preserving per-request HydraDB snapshots. Cache off by default in multi-replica example.

## Failure model
Timeouts, malformed typed responses, oversized payloads and rejected upstream requests become explicit gateway errors. Backpressure returns 429 instead of accumulating an unbounded queue. Upstream redirect is disabled. A dropped request releases its permit. Readiness checks the upstream public health endpoint and is connectivity, not full database readiness; operators should monitor HydraDB admin readyz separately. Restart discards only disposable cache and counters. Client TLS and network restrictions are deployment responsibilities.

## Capacity and tradeoffs
Maximum cache payload is 32 KiB per entry, at most 2048 entries; JSON in-memory overhead is additional. Global concurrency <=512, response body <=1 MiB, incoming body <=128 KiB; tune memory budget for concurrent decoding and serialization. TTL <=60 seconds. Benchmark seeding streams bounded batches and can generate large edge counts, but does not prove billion-edge operation. Run with dedicated storage, graph, cost controls and an explicit node/edge count. Compare workload locality, cold/hot states, request success rate, p50/p95/p99, CPU and upstream object-storage metrics. Do not equate cache-hit percentage with object-store savings.

## Roadmap / upstream opportunities
- Snapshot-aware, bookmark-scoped cache with invalidation feed after API agreement.
- Learned cost-model planner and policy evaluation with held-out traces.
- Query-node cache prefetch based on object key access telemetry.
- Distributed shard scheduling and parallel traversal with pinned snapshots.
- Automated index advice with cost/benefit and rollback, not automatic schema changes.
- KV-cache-aware prompt packing in the agent layer, measured separately from DB cache.
- Chaos experiments: writer handoff, stale lease, index publication, S3 throttling.
- Benchmark 1M, 10M, 100M and 1B edges; publish hardware, data, versions, raw results.

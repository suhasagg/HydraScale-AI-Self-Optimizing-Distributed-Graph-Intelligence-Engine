# Security policy

Report issues privately to the repository owner. Never publish bearer tokens, production graph data or sensitive query traces.

The gateway serves a single configured graph/cell/namespace and one trust domain. It accepts only enumerated read templates and a bounded edge batch, not arbitrary Cypher. Upstream TLS is required outside loopback; terminate client TLS at a trusted ingress. Tokens must be supplied through a secret manager. No upstream redirects or automatic mutation retries. Writes and prefetch are off by default. A timed-out write may have committed; reconcile before retrying. Cache is explicitly bounded-stale and never used for fresh reads. External mutations are not globally invalidated. Disable caching for workloads requiring strict consistency and do not deploy shared access across tenants. Use a dedicated graph for benchmark data. Set resource limits and network policy; the sample manifest is not a complete security perimeter.

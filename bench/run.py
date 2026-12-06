#!/usr/bin/env python3
"""Live A/B benchmark, no synthetic latency claims. Use a dedicated graph."""
import argparse
import concurrent.futures
import json
import os
import random
import statistics
import time
import urllib.request
from pathlib import Path

QUERY = "MATCH (a {id: $src})-[:FOLLOWS]->(b) RETURN b.id AS id ORDER BY id LIMIT $limit"

def request(url, token, body, namespace=None):
    headers = {"Authorization": "Bearer " + token, "Content-Type": "application/json"}
    if namespace:
        headers["X-Graph-Namespace"] = namespace
    req = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(req, timeout=30) as res:
        result = json.load(res)
    if "error" in result:
        raise RuntimeError("upstream rejected request")
    return result

def semantic(payload):
    data = payload.get("data", payload)
    if data.get("next_cursor") is not None:
        raise RuntimeError("incomplete result; reduce limit or configure page size")
    return data["columns"], data["rows"]

def percentile(samples, p):
    v = sorted(samples)
    return v[max(0, min(len(v)-1, int((len(v)*p+0.999999))-1))]

def main():
    p = argparse.ArgumentParser()
    p.add_argument("--requests", type=int, default=1000)
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--nodes", type=int, default=1000)
    p.add_argument("--offset", type=int, default=1000000)
    p.add_argument("--seed", type=int, default=42)
    p.add_argument("--output", default="results/benchmark.json")
    p.add_argument("--warmup", type=int, default=100)
    args = p.parse_args()
    if not (1 <= args.workers <= 128 and 1 <= args.nodes and 1 <= args.requests and args.offset >= 0 and args.warmup >= 0):
        p.error("invalid workload bounds")
    hydra = os.environ.get("HYDRA_URL", "http://127.0.0.1:8443").rstrip("/")
    gateway = os.environ.get("GATEWAY_URL", "http://127.0.0.1:8080").rstrip("/")
    ht, gt = os.environ["HYDRA_TOKEN"], os.environ["GATEWAY_TOKEN"]
    ns = os.getenv("HYDRA_NAMESPACE", "default")
    cell = os.getenv("HYDRA_CELL", "cell-0")
    graph = os.getenv("HYDRA_GRAPH", "default")
    direct = hydra + "/v1/graphs/" + graph + "/query"
    rng = random.Random(args.seed)
    hot = max(1, args.nodes//20)
    ids = [args.offset + rng.randrange(hot if rng.random()<0.8 else args.nodes) for _ in range(args.requests)]
    def call(mode, src):
        begin = time.perf_counter()
        if mode in ("direct_strong","direct_causal"):
            value = request(direct, ht, {"cell_id":cell,"query":QUERY,"parameters":{"src":src,"limit":100},"consistency":"strong" if mode=="direct_strong" else "causal"}, ns)
        else:
            value = request(gateway+"/v1/read",gt,{"workload":"neighbors","src":src,"limit":100,
                "consistency":"fresh" if mode=="fresh" else "bounded_stale"})
        return (time.perf_counter()-begin)*1000, value
    # Stable dataset required. Validate direct vs both gateway modes before timing.
    for src in sorted(set(ids[:min(50,len(ids))])):
        expected = semantic(call("direct_strong",src)[1])
        for mode in ("fresh","cached"):
            if semantic(call(mode,src)[1]) != expected:
                raise RuntimeError("semantic mismatch before benchmark")
    summary = {}
    for mode in ("direct_strong","direct_causal","fresh","cached"):
        for src in ids[:args.warmup]:
            call(mode,src)
        start = time.perf_counter()
        errors, hits, times = 0, 0, []
        with concurrent.futures.ThreadPoolExecutor(max_workers=args.workers) as pool:
            jobs = [pool.submit(call,mode,src) for src in ids]
            for job in concurrent.futures.as_completed(jobs):
                try:
                    ms, result = job.result()
                    times.append(ms)
                    hits += result.get("source") == "cache"
                except Exception:
                    errors += 1
        elapsed = time.perf_counter()-start
        summary[mode] = dict(success=len(times), errors=errors, cache_hits=hits,
            throughput=len(times)/elapsed, p50_ms=percentile(times,.50) if times else None,
            p95_ms=percentile(times,.95) if times else None,
            p99_ms=percentile(times,.99) if times else None,
            mean_ms=statistics.mean(times) if times else None)
    out = {"config":vars(args),"timestamp":time.strftime("%Y-%m-%dT%H:%M:%SZ",time.gmtime()),
        "limitations":"Sequential modes; warm cache effects; no concurrent mutation; precheck sampled; repeat with randomized mode order for publication.",
        "results":summary}
    path=Path(args.output)
    path.parent.mkdir(parents=True,exist_ok=True)
    path.write_text(json.dumps(out,indent=2)+"\n")
    print(json.dumps(out,indent=2))
    if any(x["errors"] for x in summary.values()):
        raise SystemExit(1)

if __name__ == "__main__":
    main()

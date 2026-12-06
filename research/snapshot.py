"""Partitioned immutable graph export traversal across local worker processes.
Each shard is SHA256-pinned by a manifest. Never treats independent HydraDB reads
as one snapshot. Export provenance must be supplied by the operator.
"""
import hashlib
import json
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

def _load(path,digest,shard,shards):
    raw=Path(path).read_bytes()
    if hashlib.sha256(raw).hexdigest()!=digest:raise ValueError("snapshot shard digest mismatch")
    obj=json.loads(raw)
    adj={}
    for src,dst in obj:
        if not isinstance(src,int) or not isinstance(dst,int) or src<0 or dst<0 or src%shards!=shard:
            raise ValueError("invalid shard edge")
        adj.setdefault(src,set()).add(dst)
    return adj

def _expand(path,digest,shard,shards,front,budget):
    adj=_load(path,digest,shard,shards)
    result=set()
    for node in front:
        result.update(adj.get(node,()))
        if len(result)>budget:raise ValueError("frontier budget exceeded")
    return result

def reachable(manifest,source,hops,limit,workers=4,budget=1000000):
    if not 1<=hops<=8 or not 1<=limit<=100000 or not 1<=workers<=32 or not 1<=budget<=1000000:
        raise ValueError("invalid execution bounds")
    shards=manifest["shards"]
    if not manifest.get("snapshot_id") or not 1<=len(shards)<=128:raise ValueError("missing snapshot manifest")
    frontier={source};reached=set()
    with ProcessPoolExecutor(max_workers=workers) as pool:
        for _ in range(hops):
            groups={}
            for node in frontier:groups.setdefault(node%len(shards),[]).append(node)
            jobs=[pool.submit(_expand,shards[i]["path"],shards[i]["sha256"],i,len(shards),nodes,budget) for i,nodes in groups.items()]
            frontier=set()
            for job in jobs:
                frontier.update(job.result())
                if len(frontier)>budget:raise ValueError("frontier budget exceeded")
            reached.update(frontier)
            if len(reached)>budget:raise ValueError("result budget exceeded")
            if not frontier:break
    return sorted(reached)[:limit]

#!/usr/bin/env python3
"""Offline candidate admission replay, never a live benchmark or automatic deployment.

Input JSONL: {"key":"opaque workload key","timestamp_ms":123,"cost_ms":12}
Use pseudonymized trace identifiers; do not include raw queries or secrets.
"""
import argparse
import collections
import json
import math

def replay(rows, capacity, ttl_ms, min_observations):
    cache=collections.OrderedDict()
    seen=collections.OrderedDict()
    hits=0
    saved=0.0
    total=0.0
    for row in rows:
        key,ts,cost=row["key"],row["timestamp_ms"],row["cost_ms"]
        total+=cost
        n=seen.pop(key,0)+1
        seen[key]=n
        if len(seen)>8192:
            seen.popitem(last=False)
        expiry=cache.get(key)
        if expiry is not None and ts<expiry:
            hits+=1
            saved+=cost
            continue
        cache.pop(key,None)
        if n>=min_observations and capacity:
            cache[key]=ts+ttl_ms
            if len(cache)>capacity:
                cache.popitem(last=False)
    return {"requests":len(rows),"hits":hits,"estimated_avoided_cost_ms":saved,
            "recorded_upstream_cost_ms":total,
            "hit_rate":hits/len(rows) if rows else 0.0}

def validate(rows):
    last=-1
    for r in rows:
        if not isinstance(r["key"],str) or not r["key"] or len(r["key"])>256:
            raise ValueError("invalid key")
        for f in ("timestamp_ms","cost_ms"):
            if not isinstance(r[f],(float,int)) or not math.isfinite(r[f]) or r[f]<0:
                raise ValueError("invalid numeric value")
        if r["timestamp_ms"]<last:
            raise ValueError("trace must be sorted chronologically")
        last=r["timestamp_ms"]

def evaluate(rows, capacity, ttl_ms):
    validate(rows)
    if len(rows)<10 or not 1<=capacity<=2048 or not 1<=ttl_ms<=60000:
        raise ValueError("invalid replay size or configuration")
    split=int(len(rows)*.7)
    train,test=rows[:split],rows[split:]
    candidates={str(n):replay(train,capacity,ttl_ms,n) for n in (1,2,3,5)}
    winner=max((1,2,3,5),key=lambda n:(candidates[str(n)]["estimated_avoided_cost_ms"],-n))
    return {"selected_observations":winner,"train":candidates,
        "holdout_candidate":replay(test,capacity,ttl_ms,winner),
        "holdout_current_policy":replay(test,capacity,ttl_ms,2),
        "limitations":"Offline replay estimates only. No network/cache overhead, mutation or concurrency model; fresh reads must be excluded. Never auto-promotes."}

def main():
    p=argparse.ArgumentParser()
    p.add_argument("trace")
    p.add_argument("--capacity",type=int,default=512)
    p.add_argument("--ttl-ms",type=int,default=3000)
    a=p.parse_args()
    with open(a.trace,encoding="utf-8") as f:
        rows=[json.loads(x) for x in f if x.strip()]
    print(json.dumps(evaluate(rows,a.capacity,a.ttl_ms),indent=2,allow_nan=False))

if __name__=="__main__":
    main()

#!/usr/bin/env python3
"""Read-only live integration check on an already seeded dedicated graph."""
import argparse
import os
from run import request, semantic

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--src",type=int,default=1000000)
    args=p.parse_args()
    hydra=os.getenv("HYDRA_URL","http://127.0.0.1:8443").rstrip("/")
    gateway=os.getenv("GATEWAY_URL","http://127.0.0.1:8080").rstrip("/")
    cell=os.getenv("HYDRA_CELL","cell-0")
    ns=os.getenv("HYDRA_NAMESPACE","default")
    graph=os.getenv("HYDRA_GRAPH","default")
    ht,gt=os.environ["HYDRA_TOKEN"],os.environ["GATEWAY_TOKEN"]
    templates={
        "neighbors":"MATCH (a {id: $src})-[:FOLLOWS]->(b) RETURN b.id AS id ORDER BY id LIMIT $limit",
        "two_hop":"MATCH (a {id: $src})-[:FOLLOWS*1..2]->(b) RETURN DISTINCT b.id AS id ORDER BY id LIMIT $limit",
        "three_hop":"MATCH (a {id: $src})-[:FOLLOWS*1..3]->(b) RETURN DISTINCT b.id AS id ORDER BY id LIMIT $limit",
        "degree":"MATCH (a {id: $src})-[:FOLLOWS]->(b) RETURN count(*) AS n",
    }
    for workload,query in templates.items():
        params={"src":args.src}
        if workload!="degree":
            params["limit"]=100
        direct=request(hydra+"/v1/graphs/"+graph+"/query",ht,
            {"cell_id":cell,"query":query,"parameters":params,"consistency":"strong"},ns)
        if not direct["rows"]:
            raise RuntimeError("fixture is missing or empty")
        for mode in ("fresh","bounded_stale"):
            for _ in range(3):
                result=request(gateway+"/v1/read",gt,
                    {"workload":workload,"src":args.src,"limit":100,"consistency":mode})
                if semantic(result)!=semantic(direct):
                    raise RuntimeError("typed row mismatch: "+workload)
                if mode=="fresh" and result["source"]!="upstream":
                    raise RuntimeError("fresh read was cached")
        print("verified",workload)
    print("hydrascale-live-smoke-ok")

if __name__=="__main__":
    main()

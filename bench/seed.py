#!/usr/bin/env python3
"""Idempotent, streaming edge batches; only run on a dedicated benchmark graph."""
import argparse
import os
from run import request

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--nodes",type=int,default=1000)
    p.add_argument("--degree",type=int,default=10)
    p.add_argument("--offset",type=int,default=1000000)
    p.add_argument("--confirm-dedicated-graph",action="store_true",required=True)
    a=p.parse_args()
    if not 1<=a.degree<a.nodes or a.offset<0 or a.offset+a.nodes>=2**63:
        p.error("invalid bounds")
    url=os.getenv("HYDRA_URL","http://127.0.0.1:8443").rstrip("/")+"/v1/graphs/"+os.getenv("HYDRA_GRAPH","default")+"/query"
    token=os.environ["HYDRA_TOKEN"]
    ns=os.getenv("HYDRA_NAMESPACE","default")
    cell=os.getenv("HYDRA_CELL","cell-0")
    query="UNWIND $rows AS row CREATE (a {id: row.src})-[:FOLLOWS]->(b {id: row.dst})"
    rows=[]
    count=0
    for src in range(a.nodes):
        for hop in range(1,a.degree+1):
            rows.append({"src":a.offset+src,"dst":a.offset+(src+hop)%a.nodes})
            if len(rows)==1024:
                request(url,token,{"cell_id":cell,"query":query,"parameters":{"rows":rows}},ns)
                count+=len(rows); rows=[]
    if rows:
        request(url,token,{"cell_id":cell,"query":query,"parameters":{"rows":rows}},ns)
        count+=len(rows)
    # Acknowledged inputs, not independently verified unique stored edges.
    print(f"Submitted {count} edge upserts; verify counts independently.")

if __name__=="__main__":
    main()

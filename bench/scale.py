#!/usr/bin/env python3
"""Expensive 100M/1B edge test on an explicitly dedicated graph."""
import argparse,json,os,time
from pathlib import Path
from run import request

def main():
    p=argparse.ArgumentParser()
    p.add_argument("--edges",type=int,choices=(1000000,10000000,100000000,1000000000),required=True)
    p.add_argument("--degree",type=int,default=100)
    p.add_argument("--offset",type=int,default=1000000)
    p.add_argument("--confirm-dedicated-graph",action="store_true",required=True)
    p.add_argument("--output",default="results/scale.json")
    a=p.parse_args()
    if a.degree<1 or a.edges%a.degree or a.edges//a.degree<=a.degree or a.offset<0 or a.offset+a.edges//a.degree>=2**63:
        p.error("invalid graph shape")
    n=a.edges//a.degree
    url=os.environ["HYDRA_URL"].rstrip("/")+"/v1/graphs/"+os.environ["HYDRA_GRAPH"]+"/query"
    token=os.environ["HYDRA_TOKEN"];ns=os.environ["HYDRA_NAMESPACE"];cell=os.environ["HYDRA_CELL"]
    def q(query,parameters):
        return request(url,token,{"cell_id":cell,"query":query,"parameters":parameters},ns)
    start=time.monotonic()
    for begin in range(0,n,1024):
        rows=[{"id":a.offset+i} for i in range(begin,min(begin+1024,n))]
        q("UNWIND $rows AS row MERGE (n {id: row.id}) SET n:HydraScaleNode",{"rows":rows})
    batch=[];submitted=0
    for i in range(n):
        for delta in range(1,a.degree+1):
            batch.append({"src":a.offset+i,"dst":a.offset+(i+delta)%n})
            if len(batch)==1024:
                q("UNWIND $rows AS row CREATE (a {id: row.src})-[:FOLLOWS]->(b {id: row.dst})",{"rows":batch})
                submitted+=len(batch);batch=[]
                if submitted%1024000==0:print("submitted",submitted,flush=True)
    if batch:
        q("UNWIND $rows AS row CREATE (a {id: row.src})-[:FOLLOWS]->(b {id: row.dst})",{"rows":batch})
        submitted+=len(batch)
    seed_seconds=time.monotonic()-start;t=time.monotonic()
    response=request(url,token,{"cell_id":cell,"query":"MATCH (a:HydraScaleNode)-[:FOLLOWS]->(b) RETURN count(*) AS total","parameters":{},"consistency":"strong"},ns)
    if response.get("next_cursor") is not None:raise RuntimeError("unexpected cursor")
    observed=response["rows"][0][0]["value"]
    result={"target_edges":a.edges,"nodes":n,"submitted":submitted,"observed_edges":observed,
            "seed_seconds":seed_seconds,"verify_seconds":time.monotonic()-t,"verified":observed==a.edges,
            "assumptions":"Dedicated graph, no concurrent writes; count covers all labeled sources."}
    out=Path(a.output);out.parent.mkdir(parents=True,exist_ok=True);out.write_text(json.dumps(result,indent=2)+"\n")
    print(json.dumps(result,indent=2))
    if not result["verified"]:raise SystemExit(1)
if __name__=="__main__":main()

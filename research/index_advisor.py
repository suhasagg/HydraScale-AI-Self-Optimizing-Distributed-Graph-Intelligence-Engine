"""Rank index candidates from measured trace aggregates. Never execute DDL."""
from dataclasses import dataclass
import re
import math

@dataclass(frozen=True)
class Candidate:
    label: str
    property: str
    reads_per_hour: float
    writes_per_hour: float
    measured_scan_ms: float
    measured_index_ms: float
    measured_write_penalty_ms: float
    estimated_bytes: int

def advise(candidates, byte_budget):
    if byte_budget<0:raise ValueError("negative budget")
    ranked=[]
    for c in candidates:
        if not all(re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]{0,63}",x) for x in (c.label,c.property)):
            raise ValueError("invalid identifier")
        values=(c.reads_per_hour,c.writes_per_hour,c.measured_scan_ms,c.measured_index_ms,c.measured_write_penalty_ms)
        if not all(math.isfinite(x) and x>=0 for x in values) or c.estimated_bytes<=0:
            raise ValueError("invalid measured inputs")
        saving=c.reads_per_hour*(c.measured_scan_ms-c.measured_index_ms)-c.writes_per_hour*c.measured_write_penalty_ms
        if saving>0:ranked.append((saving/c.estimated_bytes,saving,c))
    result=[]
    for _,saving,c in sorted(ranked,key=lambda x:(-x[0],x[2].label,x[2].property)):
        if c.estimated_bytes<=byte_budget:
            byte_budget-=c.estimated_bytes
            result.append({"label":c.label,"property":c.property,"estimated_net_ms_per_hour":saving,
                           "estimated_bytes":c.estimated_bytes,"action":"operator review; verify supported HydraDB index API"})
    return result

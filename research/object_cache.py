"""Immutable, digest-verified object cache for exported graph artifacts.
Does not intercept HydraDB's internal SlateDB object requests.
"""
import hashlib
import threading
from collections import OrderedDict
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass

@dataclass(frozen=True)
class ObjectRef:
    bucket:str
    key:str
    version:str
    sha256:str
    size:int

class ObjectCache:
    def __init__(self,load,budget=64*1024*1024,max_object=8*1024*1024):
        if not 0<max_object<=budget:raise ValueError("invalid cache budget")
        self.load=load;self.budget=budget;self.max_object=max_object
        self.cache=OrderedDict();self.size=0;self.lock=threading.Lock()
        self.previous=None;self.transitions={};self.pool=ThreadPoolExecutor(max_workers=2)
        self.slots=threading.BoundedSemaphore(2);self.hits=0;self.loads=0
    def get(self,ref):
        if not ref.version or ref.version=="null" or not 0<=ref.size<=self.max_object:
            raise ValueError("immutable version and bounded size required")
        with self.lock:
            if ref in self.cache:
                self.hits+=1;self.cache.move_to_end(ref);return self.cache[ref]
        data=self.load(ref)
        if len(data)!=ref.size or hashlib.sha256(data).hexdigest()!=ref.sha256:
            raise ValueError("object integrity failure")
        with self.lock:
            self.loads+=1
            if ref not in self.cache:
                while self.cache and self.size+len(data)>self.budget:
                    _,old=self.cache.popitem(last=False);self.size-=len(old)
                self.cache[ref]=data;self.size+=len(data)
            self.cache.move_to_end(ref)
        return data
    def access(self,ref,prefetch=False):
        data=self.get(ref)
        with self.lock:
            if self.previous is not None:
                if len(self.transitions)>=1024 and self.previous not in self.transitions:self.transitions.clear()
                row=self.transitions.setdefault(self.previous,{})
                if len(row)>=8 and ref not in row:row.clear()
                row[ref]=row.get(ref,0)+1
            self.previous=ref
            row=self.transitions.get(ref,{})
            predicted=sorted(row,key=lambda k:row[k],reverse=True)[:2]
            predicted=[r for r in predicted if row[r]>=3 and r not in self.cache and r!=ref]
        if prefetch:
            for r in predicted:
                if self.slots.acquire(blocking=False):
                    try:self.pool.submit(self._background,r)
                    except BaseException:self.slots.release();raise
        return data
    def _background(self,ref):
        try:self.get(ref)
        finally:self.slots.release()
    def close(self):self.pool.shutdown(wait=True)

def s3_loader(client):
    def load(ref):
        res=client.get_object(Bucket=ref.bucket,Key=ref.key,VersionId=ref.version)
        stream=res["Body"]
        try:
            if res.get("VersionId")!=ref.version:raise ValueError("wrong version")
            return stream.read(ref.size+1)
        finally:stream.close()
    return load

import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from research.context import Evidence,pack,cached_tokens
from research.index_advisor import Candidate,advise
from research.object_cache import ObjectCache,ObjectRef
from research.snapshot import reachable

class AdvancedTests(unittest.TestCase):
    def test_context_prefix(self):
        count=lambda s:len(s.encode())
        a=pack("system",{"doc":"fixed"},[Evidence("1","hello",1)],"q",500,count)
        b=pack("system",{"doc":"fixed"},[Evidence("2","different",2)],"q2",500,count)
        self.assertEqual(a["prefix_sha256"],b["prefix_sha256"])
        self.assertIsNone(cached_tokens({}))
    def test_index_advisor(self):
        c=Candidate("Person","name",100,5,10,1,1,100)
        self.assertEqual(advise([c],100)[0]["property"],"name")
        self.assertEqual(advise([c],99),[])
    def test_immutable_cache(self):
        data=b"abc";ref=ObjectRef("bucket","key","v1",hashlib.sha256(data).hexdigest(),3)
        c=ObjectCache(lambda _:data,budget=6,max_object=3)
        try:
            self.assertEqual(c.get(ref),data);self.assertEqual(c.get(ref),data);self.assertEqual(c.hits,1)
            with self.assertRaises(ValueError):
                c.get(ObjectRef("bucket","bad","v1","0"*64,3))
        finally:c.close()
    def test_sharded_snapshot(self):
        with tempfile.TemporaryDirectory() as d:
            shards=[]
            for i,edges in enumerate([[(2,3)],[(1,2),(3,1)]]):
                path=Path(d)/str(i);raw=json.dumps(edges).encode();path.write_bytes(raw)
                shards.append({"path":str(path),"sha256":hashlib.sha256(raw).hexdigest()})
            manifest={"snapshot_id":"test-1","shards":shards}
            self.assertEqual(reachable(manifest,1,3,10,2),[1,2,3])
            shards[0]["sha256"]="0"*64
            with self.assertRaises(ValueError):reachable(manifest,1,3,10,2)

import unittest
from bench.run import percentile, semantic

class BenchTests(unittest.TestCase):
    def test_percentile(self):
        self.assertEqual(percentile([3,1,2],.95),3)
        self.assertEqual(percentile([3,1,2],.50),2)
    def test_typed_result(self):
        v={"columns":["id"],"rows":[[{"type":"vertex_id","value":3}]],"next_cursor":None}
        self.assertEqual(semantic(v),semantic({"source":"cache","data":v}))
    def test_cursor(self):
        with self.assertRaises(RuntimeError):
            semantic({"next_cursor":"more"})

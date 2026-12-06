import unittest
from bench.policy_replay import replay, evaluate

class PolicyReplayTest(unittest.TestCase):
    def test_admission_and_expiry(self):
        rows=[{"key":"x","timestamp_ms":i*10,"cost_ms":5} for i in range(5)]
        self.assertEqual(replay(rows,1,100,2)["hits"],3)
        self.assertEqual(replay(rows,1,1,2)["hits"],0)
    def test_chronological_holdout(self):
        rows=[{"key":str(i%2),"timestamp_ms":i,"cost_ms":2} for i in range(20)]
        result=evaluate(rows,2,100)
        self.assertEqual(result["holdout_candidate"]["requests"],6)
        self.assertIn(result["selected_observations"],(1,2,3,5))
    def test_invalid_order(self):
        rows=[{"key":"x","timestamp_ms":20-i,"cost_ms":1} for i in range(20)]
        with self.assertRaises(ValueError):
            evaluate(rows,2,100)

"""Validate local README diagram references and SVG XML without third-party packages."""
from pathlib import Path
import re
import unittest
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[1]
NS = "{http://www.w3.org/2000/svg}"

class ReadmeGraphicsTests(unittest.TestCase):
    def test_embedded_graphics(self):
        readme = (ROOT / "README.md").read_text(encoding="utf-8")
        refs = re.findall(r"!\[[^\]]+\]\((docs/graphics/[^)]+)\)", readme)
        self.assertGreaterEqual(len(refs), 20)
        self.assertEqual(len(refs), len(set(refs)))
        for ref in refs:
            with self.subTest(ref=ref):
                path = ROOT / ref
                self.assertTrue(path.is_file())
                root = ET.parse(path).getroot()
                self.assertEqual(root.tag, NS + "svg")
                self.assertEqual(root.attrib["viewBox"].split(),
                                 ["0", "0", root.attrib["width"], root.attrib["height"]])
                self.assertIsNotNone(root.find(NS + "title"))
                self.assertIsNotNone(root.find(NS + "desc"))
                for element in root.iter():
                    self.assertNotIn(element.tag, {NS + "script", NS + "foreignObject", NS + "animate"})
                    for key, val in element.attrib.items():
                        self.assertFalse(key.lower().startswith("on"))
                        if key.endswith("href"):
                            self.assertTrue(val.startswith("#"))

    def test_animation_assets(self):
        for name in ("architecture", "query-flow", "learning", "benchmark", "advanced"):
            with self.subTest(name=name):
                root = ET.parse(ROOT / "docs" / "images" / (name + ".svg")).getroot()
                self.assertEqual(root.tag, NS + "svg")
                self.assertIsNotNone(root.find(".//" + NS + "animate"))

if __name__ == "__main__":
    unittest.main()

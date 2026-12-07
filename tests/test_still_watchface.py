"""Structural tests for pixel-watch/watchfaces/still XML, resources, and layout."""

import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

STILL = Path(__file__).resolve().parent.parent / "pixel-watch/watchfaces/still/src/main"


class StillWatchfaceTests(unittest.TestCase):
    def test_watchface_slots_resources_and_manifest_are_consistent(self):
        wf = ET.parse(STILL / "res/raw/watchface.xml").getroot()
        self.assertEqual(wf.attrib["width"], "450")
        self.assertEqual(wf.attrib["height"], "450")

        strings = {
            el.attrib["name"]: el.text
            for el in ET.parse(STILL / "res/values/strings.xml").getroot().findall("string")
        }
        drawables = {p.stem for p in (STILL / "res/drawable-nodpi").glob("*")}

        for color_cfg in wf.findall(".//ColorConfiguration"):
            self.assertIn(color_cfg.attrib["displayName"], strings)
            for opt in color_cfg.findall("ColorOption"):
                self.assertIn(opt.attrib["displayName"], strings)

        slots = wf.findall(".//ComplicationSlot")
        self.assertEqual([s.attrib["slotId"] for s in slots], ["0", "2", "1", "3"])
        for slot in slots:
            self.assertIn(slot.attrib["displayName"], strings)

        for img in wf.findall(".//Image"):
            self.assertIn(img.attrib["resource"], drawables)
        for inline in wf.findall(".//InlineImage"):
            self.assertIn(inline.attrib["resource"], drawables)

        manifest = ET.parse(STILL / "AndroidManifest.xml").getroot()
        ns = "{http://schemas.android.com/apk/res/android}"
        props = {
            el.attrib[f"{ns}name"]: el.attrib[f"{ns}value"]
            for el in manifest.findall(".//property")
        }
        self.assertEqual(props.get("com.google.wear.watchface.format.version"), "4")

        info = ET.parse(STILL / "res/xml/watch_face_info.xml").getroot()
        preview = info.find("Preview")
        self.assertIsNotNone(preview)
        self.assertEqual(preview.attrib["value"], "@drawable/preview")
        self.assertIn("preview", drawables)


if __name__ == "__main__":
    unittest.main()

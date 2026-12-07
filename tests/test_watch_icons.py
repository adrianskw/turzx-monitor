"""Tests for pixel-watch icon generators and checked-in icon assets."""

import importlib.util
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parent.parent
ICONS_DIR = ROOT / "pixel-watch/design/icons"


def load_module(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


class WatchIconsTests(unittest.TestCase):
    def test_still_icons_imports_without_side_effects_and_runs_main(self):
        with mock.patch("subprocess.run") as run:
            still_icons = load_module("still_icons", ICONS_DIR / "still_icons.py")
            run.assert_not_called()
            self.assertIn("alarm", still_icons.ICONS)
            still_icons.main()
            run.assert_called_once()
            cmd = run.call_args.args[0]
            self.assertEqual(cmd[:6], ["rsvg-convert", "-w", "64", "-h", "64", "-o"])
            self.assertIn("ic_alarm.png", str(cmd[6]))

    def test_weather_icons_vectors_and_svgs_are_complete_and_valid(self):
        weather_icons = load_module("weather_icons", ICONS_DIR / "weather_icons.py")
        svg_dir = ICONS_DIR / "weather"
        still_res = ROOT / "pixel-watch/watchfaces/still/src/main/res/drawable-nodpi"
        weather_app_res = ROOT / "pixel-watch/apps/weather/src/main/res/drawable"

        self.assertEqual(len(weather_icons.ICONS), 13)
        for name in weather_icons.ICONS:
            svg_root = ET.fromstring((svg_dir / f"{name}.svg").read_text())
            self.assertEqual(svg_root.tag.split("}")[-1], "svg")
            self.assertTrue((still_res / f"wx_{name}.png").is_file(), f"missing wx_{name}.png")
            vec_root = ET.fromstring((weather_app_res / f"wx_{name}.xml").read_text())
            self.assertEqual(vec_root.tag.split("}")[-1], "vector")

        with tempfile.TemporaryDirectory() as tmp:
            fake_root = Path(tmp) / "design/icons/weather_icons.py"
            fake_root.parent.mkdir(parents=True)
            with mock.patch.object(weather_icons, "__file__", str(fake_root)), \
                    mock.patch.object(sys, "argv", ["weather_icons.py", "--app", "weather"]), \
                    mock.patch("subprocess.run") as run:
                weather_icons.main()
            run.assert_not_called()
            self.assertEqual(len(list((Path(tmp) / "design/icons/weather").glob("*.svg"))), 13)
            self.assertEqual(len(list((Path(tmp) / "apps/weather/src/main/res/drawable").glob("wx_*.xml"))), 13)


if __name__ == "__main__":
    unittest.main()

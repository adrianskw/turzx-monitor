"""Tests for scripts/preview.py: /usr/bin/python3 -m unittest tests/test_preview.py"""

import sys
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

from PIL import Image

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "scripts"))
import preview  # noqa: E402


class PreviewScriptTests(unittest.TestCase):
    def test_crop_zoom_and_atomic_replace(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cfg = root / "layout.toml"
            cfg.write_text("background = [0, 0, 0]\n")
            out = root / "nested/out.png"

            def fake_render(_layout, target, _live):
                Image.new("RGB", (20, 10), (10, 20, 30)).save(target, format="PNG")

            with mock.patch.object(preview, "render", side_effect=fake_render), \
                    mock.patch.object(sys, "argv", [
                        "preview.py", "-c", str(cfg), "-o", str(out),
                        "--crop", "2,1,4,3", "--zoom", "2",
                    ]):
                preview.main()

            with Image.open(out) as rendered:
                self.assertEqual(rendered.size, (8, 6))
            self.assertEqual(list(out.parent.glob(".*.tmp")), [])

    def test_failed_render_cleans_temp_file_and_invalid_args_exit(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cfg = root / "layout.toml"
            cfg.write_text("background = [0, 0, 0]\n")
            out = root / "out.png"
            out.write_bytes(b"keep-me")

            with mock.patch.object(preview, "render", side_effect=RuntimeError("boom")), \
                    mock.patch.object(sys, "argv", ["preview.py", "-c", str(cfg), "-o", str(out)]):
                with self.assertRaises(RuntimeError):
                    preview.main()

            self.assertEqual(out.read_bytes(), b"keep-me")
            self.assertEqual(list(root.glob(".*.tmp")), [])

            for bad in (["--live", "0"], ["--live", "nan"], ["--zoom", "0"], ["--crop", "1,2,0,4"]):
                with mock.patch.object(sys, "argv", ["preview.py", "-c", str(cfg), *bad]):
                    with self.assertRaises(SystemExit):
                        preview.main()

            def fake_render(_layout, target, _live):
                Image.new("RGB", (20, 10), (10, 20, 30)).save(target, format="PNG")

            with mock.patch.object(preview, "render", side_effect=fake_render), \
                    mock.patch.object(sys, "argv", ["preview.py", "-c", str(cfg), "-o", str(out), "--crop", "15,0,10,5"]):
                with self.assertRaisesRegex(SystemExit, "outside image bounds"):
                    preview.main()

    def test_show_escapes_regex_metacharacters_in_path(self):
        path = Path("/tmp/foo.bar[1].png")
        with mock.patch.object(preview.subprocess, "run",
                               return_value=SimpleNamespace(stdout="1234\n")) as run, \
                mock.patch.object(preview.subprocess, "Popen") as popen:
            preview.show(path)
        self.assertIn(r"/tmp/foo\.bar\[1\]\.png$", run.call_args.args[0][2])
        popen.assert_not_called()


if __name__ == "__main__":
    unittest.main()

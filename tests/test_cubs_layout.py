"""The animated preset must compose cleanly over changing dashboard readings."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

from turzx import cubs
from turzx.app import App, LAYOUTS, Slot, load_config
from turzx.widget import Widget


class Solid(Widget):
    def __init__(self, color):
        super().__init__()
        self.color = color

    def draw(self, draw, width, height):
        draw.rectangle((0, 0, width - 1, height - 1), fill=self.color)


class CubsLayoutTests(unittest.TestCase):
    def test_cubs_is_a_separate_layout_with_the_same_readings(self):
        cub_cfg, cub_slots, cub_cards = load_config(LAYOUTS / "cubs.toml", sample=True)
        base_cfg, base_slots, base_cards = load_config(LAYOUTS / "compact5.toml", sample=True)
        self.assertEqual(cub_cfg["animation"], "cubs")
        self.assertNotIn("animation", base_cfg)
        self.assertEqual([(s.widget.kind, s.box) for s in cub_slots],
                         [(s.widget.kind, s.box) for s in base_slots])
        self.assertEqual(cub_cards, base_cards)

    def test_sample_preview_uses_a_repeatable_visible_pose(self):
        with TemporaryDirectory() as directory:
            outputs = []
            for index in range(2):
                cfg, slots, cards = load_config(LAYOUTS / "cubs.toml", sample=True)
                path = Path(directory) / f"cubs-{index}.png"
                app = App(cfg, slots, str(path), cards)
                try:
                    app.run(once=True, sample=True)
                    self.assertIsNotNone(app._cubs_frame)
                    outputs.append(path.read_bytes())
                finally:
                    app.pool.shutdown(wait=True)
            self.assertEqual(outputs[0], outputs[1])

    def test_moving_cubs_restore_changed_pixels_beneath_them(self):
        first = (35, 45, 55)
        second = (55, 85, 95)
        widget = Solid(first)
        slot = Slot(widget, (0, 0, 800, 480), ready=True)
        with TemporaryDirectory() as directory, patch("turzx.app.time.monotonic", return_value=0.0) as clock:
            app = App({"animation": "cubs"}, [slot], str(Path(directory) / "preview.png"))
            try:
                app.connect()  # starts at the same visible pose as a one-shot preview
                covered = (332, 185)
                self.assertNotEqual(app.canvas.getpixel(covered), first)

                widget.color = second
                slot.dirty = True
                app._cubs_next = float("inf")
                app.flush()  # data changes while a cub is in front of it
                self.assertNotEqual(app.canvas.getpixel(covered), second)

                clock.return_value = 1.0
                app._cubs_next = 0.0
                app.flush()  # cub moves away; new data must be visible, with no trail
                self.assertEqual(app.canvas.getpixel(covered), second)
                self.assertEqual(app.display.frame.tobytes(), app.canvas.tobytes())

                app.repaint()  # full resend and theme repaint use the same composition
                self.assertEqual(app.display.frame.tobytes(), app.canvas.tobytes())
            finally:
                app.pool.shutdown(wait=True)

    def test_offscreen_frames_and_invalid_animation(self):
        self.assertIsNone(cubs.frame(0))
        self.assertIsNotNone(cubs.frame(cubs.PREVIEW_TIME))
        self.assertIsNotNone(cubs.frame(8.9))
        with self.assertRaisesRegex(SystemExit, "animation"):
            App({"animation": "unknown"}, [], "/tmp/unused.png")

    def test_resend_contains_every_changed_widget_after_a_dropped_region(self):
        class DropFirstRegion:
            needs_full = False

            def __init__(self):
                self.regions = 0
                self.full = None

            def show_region(self, image, x, y):
                self.regions += 1
                self.needs_full = True

            def show_full(self, image):
                self.full = image.copy()
                self.needs_full = False

        left = Solid((10, 10, 10))
        right = Solid((20, 20, 20))
        slots = [Slot(left, (0, 0, 100, 80), ready=True),
                 Slot(right, (600, 400, 100, 80), ready=True)]
        with TemporaryDirectory() as directory, patch("turzx.app.time.monotonic", return_value=0.0):
            app = App({"animation": "cubs"}, slots, str(Path(directory) / "preview.png"))
            try:
                app.connect()
                dropped = app.display = DropFirstRegion()
                app._cubs_next = float("inf")
                left.color, right.color = (40, 50, 60), (70, 80, 90)
                for slot in slots:
                    slot.dirty = True
                app.flush()
                self.assertEqual(dropped.regions, 1)
                self.assertEqual(dropped.full.getpixel((5, 5)), left.color)
                self.assertEqual(dropped.full.getpixel((605, 405)), right.color)
            finally:
                app.pool.shutdown(wait=True)


if __name__ == "__main__":
    unittest.main()

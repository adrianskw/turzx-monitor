"""Connection failures should release the port and allow a clean shutdown."""

import unittest
from tempfile import TemporaryDirectory
from unittest.mock import Mock, patch

from PIL import Image

from turzx.app import App, Slot
from turzx.driver import TurzxDisplay
from turzx.widget import Widget
from turzx.widgets.clock_weather import ClockWeather


class DisplayConnectionTests(unittest.TestCase):
    @patch("turzx.driver.find_port", return_value=None)
    def test_missing_display_is_retryable(self, find_port):
        with self.assertRaisesRegex(OSError, "not found"):
            TurzxDisplay()

    @patch("turzx.driver.serial.Serial")
    @patch.object(TurzxDisplay, "_hello", side_effect=OSError("no reply"))
    def test_failed_handshake_closes_serial_port(self, hello, serial):
        with self.assertRaisesRegex(OSError, "no reply"):
            TurzxDisplay(port="/dev/test")
        serial.return_value.close.assert_called_once_with()

    def test_partial_update_status_requests_full_frame(self):
        display = TurzxDisplay.__new__(TurzxDisplay)
        display.serial = Mock()
        display.serial.read.return_value = b"needReSend:1|renderCnt:0"
        display.flip = False
        display.rom = 88
        display._count = 0
        display.needs_full = False

        display.show_region(Image.new("RGB", (2, 1)), 0, 0)
        self.assertTrue(display.needs_full)
        display.show_full(Image.new("RGB", display.size))
        self.assertFalse(display.needs_full)

    def test_disconnected_status_read_propagates(self):
        display = TurzxDisplay.__new__(TurzxDisplay)
        display.serial = Mock()
        display.serial.read.side_effect = OSError("device disconnected")
        display.flip = False
        display.rom = 88
        display._count = 0
        display.needs_full = False

        with self.assertRaisesRegex(OSError, "device disconnected"):
            display.show_region(Image.new("RGB", (2, 1)), 0, 0)


class ReconnectTests(unittest.TestCase):
    def test_dropped_partial_update_resends_composed_canvas(self):
        class ColorWidget(Widget):
            def draw(self, draw, width, height):
                draw.rectangle((0, 0, width - 1, height - 1), fill=self.color)

        widget = ColorWidget()
        widget.color = (255, 0, 0)
        slot = Slot(widget, (0, 0, 10, 10), ready=True)
        app = App({}, [slot], None)
        display = app.display = Mock(size=(800, 480), needs_full=False)
        try:
            app.repaint()
            display.reset_mock()
            widget.color = (0, 255, 0)
            slot.dirty = True

            def drop_update(*_):
                display.needs_full = True

            def accept_full(*_):
                display.needs_full = False

            display.show_region.side_effect = drop_update
            display.show_full.side_effect = accept_full
            app.flush()

            display.show_region.assert_called_once()
            display.show_full.assert_called_once()
            self.assertEqual(display.show_full.call_args.args[0].getpixel((5, 5)), (0, 255, 0))
        finally:
            app.pool.shutdown(wait=True)

    def test_shutdown_during_retry_sleep_stops_reconnect(self):
        app = App({}, [], None)
        display = app.display = Mock()

        def stop(_seconds):
            app.running = False

        with patch("turzx.app.time.sleep", side_effect=stop), patch.object(app, "connect") as connect:
            app._reconnect()

        display.close.assert_called_once_with()
        self.assertIsNone(app.display)
        connect.assert_not_called()

    def test_run_stops_after_failed_initial_connection(self):
        app = App({}, [], None)

        def stop():
            app.running = False

        with patch.object(app, "connect", side_effect=OSError("missing")), patch.object(
            app, "_reconnect", side_effect=stop
        ), patch.object(app, "flush") as flush:
            with self.assertLogs("turzx", level="ERROR"):
                app.run(once=True)

        flush.assert_not_called()


class PreviewTests(unittest.TestCase):
    def test_once_draws_updated_widget(self):
        class ColorWidget(Widget):
            def update(self):
                self.color = (255, 0, 0)

            def draw(self, draw, width, height):
                draw.rectangle((0, 0, width - 1, height - 1), fill=self.color)

        with TemporaryDirectory() as directory:
            path = f"{directory}/preview.png"
            app = App({}, [Slot(ColorWidget(), (0, 0, 10, 10))], path)
            try:
                app.run(once=True)
                with Image.open(path) as image:
                    self.assertEqual(image.getpixel((5, 5)), (255, 0, 0))
            finally:
                app.pool.shutdown(wait=True)

    def test_once_waits_for_composite_weather_update(self):
        widget = ClockWeather(latitude=0, longitude=0)
        calls = []

        def fetch():
            calls.append("weather")

        with TemporaryDirectory() as directory, patch.object(widget.weather, "update", side_effect=fetch):
            app = App({}, [Slot(widget, (0, 0, 800, 190))], f"{directory}/preview.png")
            try:
                app.run(once=True)
                self.assertEqual(calls, ["weather"])
            finally:
                app.pool.shutdown(wait=True)


if __name__ == "__main__":
    unittest.main()

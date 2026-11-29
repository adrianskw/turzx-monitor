#!/usr/bin/env python3
"""Alarm and timer glyphs for the Still face (shapes follow Lucide, ISC license).

WFF doesn't tint InlineImage, so the colours are baked in: the alarm in Still's secondary grey,
the timer in its warm white. Writes watchfaces/still/src/main/res/drawable-nodpi/ic_{alarm,timer}.png.
"""
import pathlib, subprocess

CIRCLE = "M{x0} {cy}a8 8 0 1 0 16 0a8 8 0 1 0-16 0"
ICONS = {
    "alarm": ("#9EA294", [CIRCLE.format(x0=4, cy=13), "M12 9v4l2 2", "M5 3L2 6", "M22 6l-3-3",
                          "M6.38 18.7L4 21", "M17.64 18.67L20 21"]),
    "timer": ("#F7F1E8", [CIRCLE.format(x0=4, cy=14), "M10 2h4", "M12 14l3-3"]),
}

root = pathlib.Path(__file__).resolve().parents[2]
out = root / "watchfaces/still/src/main/res/drawable-nodpi"
for name, (color, paths) in ICONS.items():
    body = "".join(f'<path d="{d}"/>' for d in paths)
    svg = (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="{color}" '
           f'stroke-width="2" stroke-linecap="round" stroke-linejoin="round">{body}</svg>')
    subprocess.run(["rsvg-convert", "-w", "64", "-h", "64", "-o", out / f"ic_{name}.png"],
                   input=svg.encode(), check=True)

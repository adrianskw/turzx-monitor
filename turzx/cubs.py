"""Original cub screen pets for the optional animated layout.

This module contains no sticker-pack artwork. Frames are drawn at 4x size and
downsampled so the small characters remain smooth on the 800x480 display.
"""

from __future__ import annotations

import math
from dataclasses import dataclass

from PIL import Image, ImageDraw

from turzx.driver import HEIGHT, WIDTH

SCALE = 4
SPRITE_SIZE = (58, 64)
DURATION = 9.0
FRAMES_PER_SECOND = 12
FRAME_INTERVAL = 1 / FRAMES_PER_SECOND  # Late USB frames are skipped.
PREVIEW_TIME = 3.0


@dataclass(frozen=True)
class CubFrame:
    box: tuple[int, int, int, int]
    image: Image.Image  # RGBA, cropped to the nontransparent bounds


def _cub(fur: str, accent: str, phase: float, *, blink: bool = False,
         wave: bool = False) -> Image.Image:
    width, height = SPRITE_SIZE
    sprite = Image.new("RGBA", (width * SCALE, height * SCALE))
    d = ImageDraw.Draw(sprite)

    def oval(box, fill, outline="#f9f1e9", line=2):
        d.ellipse(tuple(round(v * SCALE) for v in box), fill=fill,
                  outline=outline, width=line * SCALE)

    def line(points, fill, width=2):
        d.line([(round(x * SCALE), round(y * SCALE)) for x, y in points],
               fill=fill, width=width * SCALE, joint="curve")

    foot = math.sin(phase * math.tau)
    oval((43, 42, 56, 54), fur)
    oval((11, 3, 25, 19), fur)
    oval((34, 3, 48, 19), fur)
    oval((15, 8, 21, 15), accent, outline=fur, line=1)
    oval((38, 8, 44, 15), accent, outline=fur, line=1)
    oval((14 + 3 * foot, 53, 31 + 3 * foot, 63), fur)
    oval((30 - 3 * foot, 53, 47 - 3 * foot, 63), fur)
    oval((13, 30, 47, 58), fur)
    oval((19, 37, 41, 55), "#fffaf1", outline=fur, line=1)
    line([(18, 38), (29, 42), (42, 38)], accent, 4)
    oval((27, 40, 34, 47), accent, outline="#f9f1e9", line=1)

    oval((5, 14, 54, 49), fur)
    oval((17, 33, 42, 45), "#fff9f0", outline=fur, line=1)
    if blink:
        line([(17, 29), (22, 29)], "#594d56", 2)
        line([(37, 29), (42, 29)], "#594d56", 2)
    else:
        oval((18, 26, 22, 31), "#514a50", outline="#514a50", line=1)
        oval((38, 26, 42, 31), "#514a50", outline="#514a50", line=1)
    oval((23, 34, 28, 38), "#f3aab7", outline=fur, line=1)
    oval((34, 34, 39, 38), "#f3aab7", outline=fur, line=1)
    oval((28, 32, 33, 36), "#584d54", outline="#584d54", line=1)
    line([(30, 36), (30, 39), (27, 40)], "#584d54", 1)
    line([(30, 39), (33, 40)], "#584d54", 1)

    arm_y = 23 if wave else 41 + 2 * foot
    oval((3, arm_y, 18, arm_y + 12), fur)
    oval((41, 40 - 2 * foot, 55, 52 - 2 * foot), fur)
    return sprite.resize(SPRITE_SIZE, Image.Resampling.LANCZOS)


def _position(t: float) -> tuple[float, float, bool]:
    if t < 5.5:
        return -90 + 143 * t, 219, False
    if t < 6.45:
        return 696.5, 219, True
    if t < 8.35:
        f = (t - 6.45) / 1.9
        return 696.5 + 30 * f, 219 + 202 * f, False
    return 726.5 + 145 * (t - 8.35), 421, False


def frame(t: float) -> CubFrame | None:
    """Return the visible pets at a point in their looping nine-second path."""
    t %= DURATION
    canvas = Image.new("RGBA", (WIDTH, HEIGHT))
    d = ImageDraw.Draw(canvas)
    x, ground, pause = _position(t)
    walk = t * 2.7
    bob = 0 if pause else abs(math.sin(walk * math.tau)) * 3
    for offset, fur, accent, blink_at in (
        (-37, "#ffe3ae", "#58b9ba", 3.3),
        (11, "#c9bcf0", "#f8a15b", 5.9),
    ):
        sx = round(x + offset)
        sy = round(ground - SPRITE_SIZE[1] - bob)
        if sx >= WIDTH or sx + SPRITE_SIZE[0] <= 0 or sy >= HEIGHT:
            continue
        d.ellipse((sx + 12, round(ground) - 4, sx + 49, round(ground) + 2),
                  fill="#12121d")
        blink = abs(t - blink_at) < 0.12 or (pause and int(t * 10) % 13 == 0)
        sprite = _cub(fur, accent, walk + offset / 25, blink=blink, wave=pause)
        # Clip entering and exiting poses before alpha compositing; a masked
        # paste here would apply edge alpha twice and darken the outlines.
        crop = (max(0, -sx), max(0, -sy),
                min(SPRITE_SIZE[0], WIDTH - sx), min(SPRITE_SIZE[1], HEIGHT - sy))
        if crop[0] < crop[2] and crop[1] < crop[3]:
            canvas.alpha_composite(sprite.crop(crop), (sx + crop[0], sy + crop[1]))
    if pause:
        heart_x = round(x + 26)
        heart_y = round(ground - 75 - 6 * math.sin((t - 5.5) * math.pi))
        d.ellipse((heart_x - 6, heart_y - 5, heart_x + 1, heart_y + 2), fill="#ffb5bb")
        d.ellipse((heart_x, heart_y - 5, heart_x + 7, heart_y + 2), fill="#ffb5bb")
        d.polygon(((heart_x - 6, heart_y), (heart_x + 7, heart_y),
                   (heart_x, heart_y + 8)), fill="#ffb5bb")
    box = canvas.getchannel("A").getbbox()
    return CubFrame(box, canvas.crop(box)) if box else None


def compose_region(base: Image.Image, overlay: CubFrame | None,
                   box: tuple[int, int, int, int]) -> Image.Image:
    """Crop a base region and place the current cub pixels above its widgets."""
    region = base.crop(box).convert("RGBA")
    if overlay is not None:
        left = max(box[0], overlay.box[0])
        top = max(box[1], overlay.box[1])
        right = min(box[2], overlay.box[2])
        bottom = min(box[3], overlay.box[3])
        if left < right and top < bottom:
            cropped = overlay.image.crop((left - overlay.box[0], top - overlay.box[1],
                                          right - overlay.box[0], bottom - overlay.box[1]))
            region.alpha_composite(cropped, (left - box[0], top - box[1]))
    return region.convert("RGB")

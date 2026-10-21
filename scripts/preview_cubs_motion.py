"""Export the cubs layout as an animated GIF and four-frame storyboard.

Run with ``.venv/bin/python scripts/preview_cubs_motion.py``. Both artifacts
use sample dashboard readings and the exact pet drawing used on the display.
"""

from __future__ import annotations

import argparse
import tempfile
from pathlib import Path

from PIL import Image

from preview import render
from turzx import cubs

ROOT = Path(__file__).resolve().parent.parent


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, default=Path("/tmp/turzx-cubs-motion.gif"))
    parser.add_argument("--storyboard", type=Path,
                        default=Path("/tmp/turzx-cubs-storyboard.png"))
    args = parser.parse_args()

    with tempfile.TemporaryDirectory() as tmp:
        sample = Path(tmp) / "sample.png"
        render(ROOT / "layouts" / "compact5.toml", sample, live=None)
        with Image.open(sample) as source:
            base = source.convert("RGB")

    frames = [cubs.compose_region(base, cubs.frame(i / cubs.FRAMES_PER_SECOND),
                                  (0, 0, *base.size))
              for i in range(round(cubs.DURATION * cubs.FRAMES_PER_SECOND))]
    palette = frames[0].quantize(colors=192, method=Image.Quantize.MEDIANCUT)
    gif_frames = [frame.quantize(palette=palette, dither=Image.Dither.NONE)
                  for frame in frames]
    args.out.parent.mkdir(parents=True, exist_ok=True)
    gif_frames[0].save(args.out, save_all=True, append_images=gif_frames[1:],
                       duration=round(1000 / cubs.FRAMES_PER_SECOND), loop=0,
                       optimize=True, disposal=2)

    storyboard = Image.new("RGB", (base.width * 2, base.height * 2))
    for i, index in enumerate((10, 38, 70, 91)):
        storyboard.paste(frames[index], ((i % 2) * base.width, (i // 2) * base.height))
    args.storyboard.parent.mkdir(parents=True, exist_ok=True)
    storyboard.save(args.storyboard)
    print(args.out)
    print(args.storyboard)


if __name__ == "__main__":
    main()

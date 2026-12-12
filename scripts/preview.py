"""Render what the screen should show to a PNG, without touching the hardware.

    python3 scripts/preview.py                   # fixed sample data -> preview.png (~0.1 s)
    python3 scripts/preview.py --live 6          # real data, collected for 6 s so graphs fill in
    python3 scripts/preview.py -l compact -z 2   # another layout, 2x nearest-neighbour zoom
    python3 scripts/preview.py --crop 0,190,800,90 -z 3   # zoom into one region
    python3 scripts/preview.py --show            # also keep an imv window open on the PNG

--show opens an imv window on the output once; imv reloads the image whenever it
changes on disk, so every later render shows up in that same window.
"""

import argparse
import math
import os
import re
import subprocess
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LAYOUTS = ROOT / "layouts"


def find_binary() -> Path:
    for candidate in (ROOT / "target/release/turzx", ROOT / "target/debug/turzx"):
        if candidate.exists():
            return candidate
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=ROOT, check=True)
    return ROOT / "target/release/turzx"


def render(layout: Path, out: Path, live: float | None) -> None:
    cmd = [str(find_binary()), "--config", str(layout), "--preview", str(out)]
    if live is None:
        cmd.extend(["--once", "--sample-data"])
    else:
        cmd.extend(["--duration", str(live)])
    subprocess.run(cmd, cwd=ROOT, check=True)


def show(path: Path) -> None:
    """Open an imv window on path unless one is already open; imv reloads on change."""
    running = subprocess.run(
        ["pgrep", "-f", f"imv.* {re.escape(str(path))}$"], capture_output=True, text=True
    ).stdout.strip()
    if running:
        return
    subprocess.Popen(
        ["imv", str(path)],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        start_new_session=True,
        env=os.environ.copy(),
    )


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument(
        "-l", "--layout", default="default", help="preset name in layouts/ (default: default)"
    )
    ap.add_argument("-c", "--config", type=Path, help="layout file path (overrides --layout)")
    ap.add_argument(
        "-o", "--out", type=Path, default=ROOT / "preview.png", help="output PNG (default: preview.png)"
    )
    ap.add_argument(
        "--live", type=float, metavar="SECONDS", help="use real data, collected for SECONDS"
    )
    ap.add_argument(
        "-z", "--zoom", type=int, default=1, help="integer nearest-neighbour upscale for inspection"
    )
    ap.add_argument("--crop", metavar="X,Y,W,H", help="crop to a region before zooming")
    ap.add_argument(
        "--show", action="store_true", help="keep an imv window open on the output (auto-reloads)"
    )
    args = ap.parse_args()

    layout = args.config or LAYOUTS / f"{args.layout}.toml"
    if not layout.exists():
        raise SystemExit(f"layout not found: {layout}")
    if args.live is not None and (not math.isfinite(args.live) or args.live <= 0):
        raise SystemExit("--live needs a positive number of seconds")
    if args.zoom < 1:
        raise SystemExit("--zoom must be >= 1")

    started = time.time()
    out = args.out.resolve()
    crop_box = None
    if args.crop:
        parts = [int(v) for v in args.crop.split(",")]
        if len(parts) != 4 or parts[2] <= 0 or parts[3] <= 0:
            raise SystemExit("--crop needs X,Y,W,H with positive W and H")
        x, y, w, h = parts
        crop_box = (x, y, x + w, y + h)
    # Render to a scratch file, then rename atomically into out so a watching
    # imv never reloads a half-written PNG.
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp_out = out.parent / f".{out.name}.{os.getpid()}.tmp"
    try:
        render(layout, tmp_out, args.live)
        if crop_box or args.zoom > 1:
            from PIL import Image

            with Image.open(tmp_out) as img:
                if crop_box:
                    x0, y0, x1, y1 = crop_box
                    if x0 < 0 or y0 < 0 or x1 > img.width or y1 > img.height:
                        raise SystemExit(
                            f"--crop {args.crop} outside image bounds {img.width}x{img.height}"
                        )
                    img = img.crop(crop_box)
                if args.zoom > 1:
                    img = img.resize(
                        (img.width * args.zoom, img.height * args.zoom), Image.NEAREST
                    )
                img.save(tmp_out, format="PNG")
        os.replace(tmp_out, out)
    finally:
        tmp_out.unlink(missing_ok=True)
    if args.show:
        show(out)
    mode = f"live {args.live:g}s" if args.live is not None else "sample data"
    print(f"{out} ({mode}, {layout.stem}, {time.time() - started:.1f}s)")


if __name__ == "__main__":
    main()

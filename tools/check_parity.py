"""Compare deterministic Python and Rust previews and shared config behavior.

Run from anywhere with ``.venv/bin/python tools/check_parity.py``. This builds
the Rust release binary first, so the comparison cannot silently use stale code.
The animated cubs layout is Python-only and intentionally excluded.
"""

from __future__ import annotations

import os
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

from PIL import Image


ROOT = Path(__file__).resolve().parent.parent
RUST = ROOT / "target/release/turzx"
PYTHON = [sys.executable, "-m", "turzx.app"]

# These inputs cover both accepted and rejected layouts. Keep expected outcomes
# explicit: matching errors alone can hide a regression where both ports accept
# malformed input.
CONFIGS = {
    "clock": (True, '[display]\nfont_scale = "match"\n[[widget]]\ntype = "clock"\nbox = [0, 0, 800, 480]\n'),
    "overflow_box": (False, '[[widget]]\ntype = "clock"\nbox = [9223372036854775807, 0, 1, 1]\n'),
    "overlap": (False, '[[widget]]\ntype = "clock"\nbox = [0, 0, 100, 100]\n[[widget]]\ntype = "clock"\nbox = [50, 0, 100, 100]\n'),
    "missing_card": (False, '[[widget]]\ntype = "clock"\nbox = [0, 0, 100, 100]\nframe = false\n'),
    "bad_font_scale": (False, '[display]\nfont_scale = 0\n'),
    "bad_margin": (False, '[display]\nmargin = 41\n'),
    "bad_widget_section": (False, 'widget = "clock"\n'),
    "unknown_widget": (False, '[[widget]]\ntype = "unknown"\nbox = [0, 0, 100, 100]\n'),
}


def run(binary: list[str], layout: Path, output: Path, agents: int | None = None) -> subprocess.CompletedProcess[str]:
    env = os.environ.copy()
    env.pop("TURZX_LATITUDE", None)
    env.pop("TURZX_LONGITUDE", None)
    env.pop("TURZX_SAMPLE_AGENTS", None)
    if agents is not None:
        env["TURZX_SAMPLE_AGENTS"] = str(agents)
    return subprocess.run(
        [*binary, "--config", str(layout), "--preview", str(output), "--once", "--sample-data"],
        cwd=ROOT,
        env=env,
        text=True,
        capture_output=True,
        timeout=30,
        check=False,
    )


def compare(layout: Path, expected_ok: bool, directory: Path, agents: int | None = None) -> None:
    outputs = [directory / "python.png", directory / "rust.png"]
    results = [run(binary, layout, output, agents) for binary, output in zip((PYTHON, [str(RUST)]), outputs)]
    for name, result in zip(("Python", "Rust"), results):
        if (result.returncode == 0) != expected_ok:
            raise AssertionError(f"{layout.name}: {name} exit {result.returncode}; {result.stderr[-1200:]}")
    if expected_ok:
        with Image.open(outputs[0]) as py, Image.open(outputs[1]) as rs:
            if py.size != rs.size or py.convert("RGB").tobytes() != rs.convert("RGB").tobytes():
                raise AssertionError(f"{layout.name}: Python and Rust pixels differ")


def main() -> int:
    subprocess.run(["cargo", "build", "--release", "--quiet"], cwd=ROOT, check=True)
    layouts = []
    excluded = []
    for layout in sorted((ROOT / "layouts").glob("*.toml")):
        config = tomllib.loads(layout.read_text())
        if config.get("display", {}).get("animation") == "cubs":
            excluded.append(layout.name)
        else:
            layouts.append(layout)
    with tempfile.TemporaryDirectory(prefix="turzx-parity-") as temp:
        directory = Path(temp)
        for layout in layouts:
            compare(layout, True, directory)
            if layout.stem == "compact5":
                for count in range(1, 10):
                    compare(layout, True, directory, agents=count)
        for name, (expected_ok, contents) in CONFIGS.items():
            layout = directory / f"{name}.toml"
            layout.write_text(contents)
            compare(layout, expected_ok, directory)
    print(f"Parity OK: {len(layouts)} layouts, 9 compact5 agent counts, {len(CONFIGS)} config fixtures; excluded Python-only: {', '.join(excluded)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

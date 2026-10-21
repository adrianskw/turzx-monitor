"""Compare Rust text rendering against Pillow on a grid of strings, sizes and offsets."""
import random, subprocess, sys
from PIL import ImageFont


def font_file(family, style):
    result = subprocess.run(
        ["fc-match", "-f", "%{family}\t%{file}", f"{family}:style={style}"],
        capture_output=True, text=True, check=True, timeout=10,
    )
    actual, _, path = result.stdout.partition("\t")
    if family.casefold() not in (name.strip().casefold() for name in actual.split(",")):
        return None  # the optional family is not installed; fontconfig picked a fallback
    return path


fonts_to_probe = [font_file(family, style) for family, style in (
    ("CommitMono Nerd Font", "Regular"),
    ("CommitMono Nerd Font", "Bold"),
    ("JetBrainsMono Nerd Font", "Bold"),
)]
fonts_to_probe = [path for path in fonts_to_probe if path]
if not fonts_to_probe:
    raise SystemExit("No probe fonts installed (need CommitMono or JetBrainsMono Nerd Font)")
texts = ["0", "12:59", "10:08", "AM", "PM", "Wed", "Sep", "23", "71°", "↑78°", "↓63°", "42%",
         "\U000F058E42%", "\U000F059C", "\U000F059B", "6:59", "\U000F0955", "…", "turzx-5in-display",
         "gpt-6.6-astra", "+3 more", "99%", "1.0K", "\U000F08AE", "", "", "a b", "WWW", "fi fl ->"]
rnd = random.Random(1)
cases = []
for path in fonts_to_probe:
    for size in (9, 13, 16, 18, 20, 22, 30, 57, 101):
        for t in texts:
            sx, sy = rnd.choice([0, 0.25, 0.5, 0.75, -0.5, 0.49, 0.51]), rnd.choice([0, 0.3, 0.5, 0.7, -0.25])
            cases.append((path, size, sx, sy, t))
with open(sys.argv[1], "w") as f:
    for c in cases:
        f.write("\t".join(map(str, c)) + "\n")
subprocess.run(["target/release/turzx", "--probe-text", sys.argv[1], sys.argv[2]], check=True)
bad = 0
fonts = {}
for c, line in zip(cases, open(sys.argv[2])):
    path, size, sx, sy, t = c
    fnt = fonts.setdefault((path, size), ImageFont.truetype(path, size))
    mask, off = fnt.getmask2(t, "L", start=(sx, sy))
    exp = [fnt.getlength(t, "L") * 64, *fnt.getbbox(t, "L"), mask.size[0], mask.size[1], off[0], off[1], bytes(mask).hex()]
    got = line.split()
    if len(got) < 10: got.append("")
    vals = [float(got[0]), *map(int, map(float, got[1:9])), got[9]]
    if [float(exp[0]), *exp[1:9], exp[9]] != vals:
        bad += 1
        if bad <= 10:
            print("MISMATCH", path.split("/")[-1], size, sx, sy, repr(t), exp[:9], vals[:9],
                  "mask differs" if exp[9] != vals[9] else "")
print(f"{len(cases) - bad}/{len(cases)} match")

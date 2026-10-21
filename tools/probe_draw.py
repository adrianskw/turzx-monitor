"""Compare the Rust shape rasterizers and resamplers against Pillow."""
import random, subprocess, sys
from PIL import Image, ImageDraw

rnd = random.Random(7)
cases = []
for _ in range(300):
    x0, y0 = rnd.randint(-5, 80), rnd.randint(-5, 60)
    x1, y1 = x0 + rnd.randint(0, 50), y0 + rnd.randint(0, 40)
    cases.append(f"rr {x0} {y0} {x1} {y1} {rnd.choice([0, 1, 2, 3, 4, 7, 20])}")
    cases.append(f"rect {x0} {y0} {x1} {y1}")
    cases.append(f"ellipse {x0} {y0} {x1} {y1}")
    a0 = rnd.choice([-90, 0, 45.5, 180, 270, rnd.uniform(-400, 400)])
    a1 = a0 + rnd.choice([360, 90, 1, 179.9, 180, rnd.uniform(0, 400)])
    cases.append(f"arc {x0} {y0} {x1} {y1} {a0} {a1} {rnd.choice([1, 3, 8, 13, 40])}")
    cases.append(f"pie {x0} {y0} {x1} {y1} {a0} {a1}")
    k = rnd.randint(3, 9)
    pts = [v for _ in range(k) for v in (rnd.uniform(-10, 130), rnd.uniform(-10, 100))]
    cases.append("poly " + " ".join(f"{v:.3f}" for v in pts))
    w = rnd.choice([1, 2, 3, 5, 8, 9, 12])
    cases.append(f"line {w} {rnd.choice([0, 1])} " + " ".join(f"{v:.3f}" for v in pts))
    # sparkline-like: monotone x
    xs = sorted(rnd.uniform(0, 120) for _ in range(k))
    cases.append(f"line 8 1 " + " ".join(f"{x:.4f} {rnd.uniform(5, 85):.4f}" for x in xs))
for _ in range(60):
    sw, sh = rnd.randint(1, 60), rnd.randint(1, 60)
    cases.append(f"box {max(1, sw // 4)} {max(1, sh // 4)} {sw * 4} {sh * 4}")
    cases.append(f"lanczos {rnd.randint(1, 40)} {rnd.randint(1, 40)} {sw} {sh}")
    cases.append(f"lanczos_rgba {rnd.randint(1, 40)} {rnd.randint(1, 40)} {sw} {sh}")
open(sys.argv[1], "w").write("\n".join(cases) + "\n")
subprocess.run(["target/release/turzx", "--probe-draw", sys.argv[1], sys.argv[2]], check=True)
bad = {}
for case, got in zip(cases, open(sys.argv[2])):
    op, *n = case.split()
    n = [float(v) for v in n]
    im = Image.new("L", (120, 90), 0)
    d = ImageDraw.Draw(im)
    try:
        if op == "rr": d.rounded_rectangle(tuple(int(v) for v in n[:4]), radius=int(n[4]), fill=200)
        elif op == "rect": d.rectangle(tuple(int(v) for v in n[:4]), fill=200)
        elif op == "ellipse": d.ellipse(tuple(int(v) for v in n[:4]), fill=200)
        elif op == "arc": d.arc(tuple(int(v) for v in n[:4]), n[4], n[5], fill=200, width=int(n[6]))
        elif op == "pie": d.pieslice(tuple(int(v) for v in n[:4]), n[4], n[5], fill=200)
        elif op == "poly": d.polygon([(int(n[i]), int(n[i + 1])) for i in range(0, len(n), 2)], fill=200)
        elif op == "line": d.line([(n[i], n[i + 1]) for i in range(2, len(n), 2)], fill=200, width=int(n[0]), joint="curve" if n[1] else None)
        else:
            ch = "RGBA" if op == "lanczos_rgba" else "L"
            sw, sh = int(n[2]), int(n[3])
            nb = len(ch)
            src = Image.frombytes(ch, (sw, sh), bytes(((i * 7919 + (i // 13) * 104729) % 256) for i in range(sw * sh * nb)))
            im = src.resize((int(n[0]), int(n[1])), Image.BOX if op == "box" else Image.LANCZOS)
    except ValueError:
        continue  # Pillow rejects it (e.g. zero-size); Rust only has to not crash
    if im.tobytes().hex() != got.strip():
        bad.setdefault(op, []).append(case)
total = len(cases)
print(f"{total - sum(map(len, bad.values()))}/{total} match")
for op, cs in bad.items():
    print(op, len(cs), "e.g.", cs[:2])

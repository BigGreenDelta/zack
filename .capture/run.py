#!/usr/bin/env python3
"""Steps one interaction of the real app per scenario at an exact 60 fps, then cuts frames and sheets with ffmpeg.
usage: run.py scenarios.json [name-part ...]"""
import json, os, subprocess, sys, shutil, tempfile
from concurrent.futures import ThreadPoolExecutor
from PIL import Image, ImageChops, ImageDraw, ImageFont
W = os.environ['W']
OUT = os.environ.get("OUT", f"{W}/out"); BIN = os.environ.get("BIN", f"{W}/zack-app"); FONT = "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf"
FPS = 60
def run(s):
    n = s["name"]; raw = f"{W}/{os.environ.get('RAW','raw')}/{n}"; shutil.rmtree(raw, ignore_errors=True); os.makedirs(raw)
    act = s.get("act", 0.5); start = act - 2 / FPS; frames = s.get("frames", 36)
    json.dump(s["events"], open(f"{raw}.script.json", "w"))
    home = tempfile.mkdtemp(prefix="zm-")
    env = {**os.environ, "HOME": home, "XDG_CONFIG_HOME": home, "XDG_DATA_HOME": home}
    cmd = [BIN, "--mock", "--size", s.get("size", "1440x900"), "--scale", "1", "--fps", str(FPS),
           "--script", f"{raw}.script.json"]
    if s.get("scene"): cmd += ["--scene", s["scene"]]
    cmd += s.get("flags", [])
    p = subprocess.run(cmd + ["--start", f"{start:.6f}", "--frames", str(frames), "--out", raw,
                       "--trace-all", "--trace", f"{raw}.jsonl"], env=env, capture_output=True, text=True, timeout=600)
    shutil.rmtree(home, ignore_errors=True)
    pngs = sorted(f for f in os.listdir(raw) if f.endswith(".png"))
    if p.returncode or not pngs: return f"{n}: FAIL {p.returncode} {p.stderr[-400:]}"
    # changed pixels per frame: 0 is a duplicate
    ims = [Image.open(f"{raw}/{f}").convert("RGB") for f in pngs]; ch = [0]; box = None
    for a, b in zip(ims, ims[1:]):
        d = ImageChops.difference(a, b); m = d.convert("L").point(lambda v: 255 if v > 1 else 0)
        ch.append(m.histogram()[255]); bb = m.getbbox()
        if bb: box = bb if not box else (min(box[0], bb[0]), min(box[1], bb[1]), max(box[2], bb[2]), max(box[3], bb[3]))
    json.dump({"changed": ch, "box": box, "act": act, "start": start}, open(f"{raw}.diff.json", "w"))
    c = s.get("crop"); cols = s.get("cols", 6); dst = f"{OUT}/{n}"; shutil.rmtree(dst, ignore_errors=True); os.makedirs(dst)
    w = s.get("w", 420); font = ImageFont.truetype(FONT, 14)
    for i, im in enumerate(ims):
        os.rename(f"{raw}/{pngs[i]}", f"{raw}/f{i:03}.png")
        if c: im = im.crop((c[0], c[1], c[0] + c[2], c[1] + c[3]))
        im = im.resize((w // 2 * 2, round(im.height * w / im.width) // 2 * 2), Image.LANCZOS); g = ImageDraw.Draw(im)
        t = f"{i-2:+d}  {(i-2)*1000/60:.0f}ms" + ("" if ch[i] else "  ="); g.rectangle((0, 0, 9 * len(t) + 6, 18), fill=(0, 0, 0)); g.text((3, 1), t, font=font, fill=(255, 255, 0))
        im.save(f"{raw}/l{i:03}.png")
    q = lambda p: ["ffmpeg", "-y", "-v", "error", "-threads", "1", "-framerate", "60", "-start_number", "0", "-i", f"{raw}/{p}%03d.png"]
    subprocess.run(q("f") + ["-vf", f"crop={c[2]}:{c[3]}:{c[0]}:{c[1]}" if c else "null", "-start_number", "0", "-q:v", "3", f"{dst}/f%03d.jpg"], check=True)
    rows = -(-len(pngs) // cols)
    subprocess.run(q("l") + ["-vf", f"tile={cols}x{rows}:padding=4:color=0x808080", "-frames:v", "1", "-q:v", "3", f"{OUT}/{n}.jpg"], check=True)
    shutil.rmtree(raw)
    last = max((i for i, v in enumerate(ch) if v), default=0)
    return f"{n}: {len(pngs)}f lastchange f{last-2} ({(last-2)*1000/60:.0f}ms) box {box} ch {' '.join(map(str, ch[:40]))}"
if __name__ == "__main__":
    S = json.load(open(sys.argv[1])); pick = sys.argv[2:]
    S = [s for s in S if not pick or any(p in s["name"] for p in pick)]
    with ThreadPoolExecutor(int(os.environ.get("J", "2"))) as ex:
        for r in ex.map(lambda s: (lambda: run(s))(), S): print(r, flush=True)

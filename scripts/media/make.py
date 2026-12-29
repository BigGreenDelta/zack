#!/usr/bin/env python3
"""Draws every picture of the README from the real app and its sample data.

  cargo build --release -p zack-app
  python3 scripts/media/make.py [name ...]     all pictures, or those whose name contains a word

Needs Python with Pillow, and Chrome or Chromium (set CHROME if it has another name).
ZACK_APP names another app binary. Captures go to target/media, results to docs/media.
"""
import json, os, pathlib, re, shutil, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from PIL import Image, ImageFont

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parents[1]
RAW, OUT = ROOT / "target/media", ROOT / "docs/media"
APP = os.environ.get("ZACK_APP", str(ROOT / "target/release/zack-app"))
CHROME = os.environ.get("CHROME") or next(filter(None, map(shutil.which, (
    "google-chrome", "chromium", "chromium-browser", "chrome-headless-shell"))), None)

# ---- 1. The app. Keys are pressed (or, with =, an element is clicked) at a
# time in seconds, the picture is taken at another. ----
RAIL = (0.05, "[")  # the narrow sidebar, the same in every picture
ASKED = [RAIL, (0.2, "j")]  # the question of codex-mini, with three plain options
# Then somebody presses 1, and j to pass the key request, because keys are released in the browser.
ANSWERED = [*ASKED, (12, "1"), (14, "j")]  # by second 24 the app has put its messages away
PAGE = (212, 66, 664, 462)  # the wiki page in a window of 680 points
SCREEN = "screen-00000000-0000-0000-0000-000000000001"  # the card on which an agent asks for a screen
WIDE = 794  # points the window fills of the 838 a README has, at double size


def captures():
    for theme, scene in (("dark", "inbox-dark"), ("light", "theme-light")):
        # The heights end below the whole card. A phone gets the list and the card cut out of one capture.
        for name, size, scale in (("hero", (980, 550), 2 * WIDE / 980), ("phero", (860, 1000), 3 * 0.88)):
            yield f"{name}0-{theme}", scene, size, scale, ASKED, 11, None
            yield f"{name}1-{theme}", scene, size, scale, ANSWERED, 24, None
        for name, scale in (("card", 2), ("pcard", 957 / 395)):
            yield f"{name}-{theme}", scene, (860, 1000), scale, ASKED, 11, "decision"
        wiki = [RAIL, (0.1, "g"), (0.15, "w"), (0.6, "=page-refunds")]
        # The list with what each agent is doing. These heights end between two rows.
        now = f"now-list-{theme}"
        yield f"issues-{theme}", now, (980, 499), 2 * WIDE / 980, [RAIL], 1, None
        yield f"wiki-{theme}", scene, (830, 448), 2 * WIDE / 830, wiki, 2, None
        # A phone gets the same list without the columns in the middle, and the page without its tree.
        yield f"pissues-{theme}", scene, (860, 499), 3 * 0.82, [RAIL, (0.1, "g"), (0.15, "a")], 1, None
        yield f"pwiki-{theme}", scene, (680, 700), 957 / 452, wiki, 2, PAGE
        # The week of docs/hours.md. A narrow window shows one day.
        week = {"dark": "time-week", "light": "time-light"}[theme]
        yield f"time-{theme}", week, (860, 499), 2 * WIDE / 860, [RAIL], 1, None
        yield f"ptime-{theme}", week, (480, 499), 957 / 420, [RAIL], 1, (52, 8, 472, 491)
        # The list of docs/access.md, which a phone gets without the columns in the middle, and the card of docs/screen.md.
        yield f"access-{theme}", f"access-{theme}", (980, 610), 2 * WIDE / 980, [RAIL], 1, None
        yield f"paccess-{theme}", f"access-{theme}", (980, 610), 3 * 0.88, [RAIL], 1, None
        asks = {"dark": "screen-asks", "light": "screen-asks-light"}[theme]
        yield f"screen-{theme}", asks, (860, 300), 2 * WIDE / 800, [RAIL], 1, SCREEN
        yield f"pscreen-{theme}", asks, (480, 300), 957 / 420, [RAIL], 1, SCREEN


def capture(job):
    name, scene, size, scale, keys, at, crop = job
    with tempfile.TemporaryDirectory() as tmp:
        script, tree = f"{tmp}/keys.json", f"{tmp}/tree.json"
        pathlib.Path(script).write_text(json.dumps([
            {"t": t, "type": "tap", "key": k[1:]} if k[0] == "=" else {"t": t, "type": "key", "name": k} for t, k in keys]))
        env = {**os.environ, "HOME": tmp, "XDG_CONFIG_HOME": tmp, "XDG_DATA_HOME": tmp}
        run([APP, "--mock", "--scene", scene, "--size", "%dx%d" % size, "--scale", str(scale), "--fps", "2",
             "--script", script, "--start", str(at), "--frames", "1", "--out", f"{tmp}/out", "--tree", tree], env)
        image = Image.open(next(pathlib.Path(f"{tmp}/out").glob("*.png"))).convert("RGB")
        if isinstance(crop, str):  # the app says where the element is
            found = [e["rect"] for e in json.loads(pathlib.Path(tree).read_text())["elements"] if e.get("key") == crop]
            if not found:
                sys.exit(f"{name}: the app has no element named {crop}")
            x, y, w, h = found[0]
            crop = (x, y, x + w, y + h)
        if crop:
            image = image.crop([round(v * scale) for v in crop])
        image.save(RAW / f"{name}.png")


# ---- 2. The stage. stage.html puts captures on the ground of the app icon. ----
# Before, option 1 held down, after, and how much of "after" the frames between them show.
FRAMES = [(0, 0, 2600), (1, 0, 180), (1, 0.3, 45), (1, 0.6, 45), (1, 0.85, 45), (2, 0, 3400)]


def stages():
    for theme in ("dark", "light"):
        for phone in ("", "-phone"):
            end = f"&t={theme}" + ("&phone" if phone else "")
            for k in range(3):
                yield f"loop{phone}-{theme}-{k}", f"n=loop&i={k}{end}", (343, 804) if phone else (838, 560), 3 if phone else 2
            for name, wide, tall in (("ask", 520, 900), ("key", 662, 1060)):
                yield f"{name}{phone}-{theme}", f"n=ex&e={name}{end}", (343, tall) if phone else (838, wide), 3 if phone else 2
        for name, wide, tall in (("issues", 448, 383), ("wiki", 473, 303), ("time", 505, 391),
                                 ("access", 538, 238), ("screen", 153, 121)):
            yield f"{name}-{theme}", f"n=win&img={name}&h={wide}&t={theme}", (838, wide), 2
            yield f"{name}-phone-{theme}", f"n=win&img=p{name}&h={tall}&t={theme}&phone", (343, tall), 3
    yield "social-preview", "n=social&t=dark", (1280, 640), 1


def stage(job):
    name, query, (w, h), scale = job
    file = RAW / f"stage-{name}.png"
    with tempfile.TemporaryDirectory() as tmp:
        run([CHROME, "--headless", "--no-sandbox", "--disable-gpu", "--hide-scrollbars", "--allow-file-access-from-files",
             f"--user-data-dir={tmp}", "--default-background-color=00000000", f"--force-device-scale-factor={scale}",
             f"--window-size={max(w, 500)},{h + 200}", "--virtual-time-budget=4000", f"--screenshot={file}",
             (HERE / "stage.html").as_uri() + "?" + query])
    image = Image.open(file).convert("RGBA")
    image = image.crop(image.getbbox())  # outside the rounded stage everything is transparent
    if name == "social-preview":
        return image.convert("RGB").save(OUT / f"{name}.png", optimize=True)
    image.save(file)
    if not name.startswith("loop"):
        image.save(OUT / f"{name}.webp", quality=90, method=5)


def loop(name):
    shots = [Image.open(RAW / f"stage-{name}-{k}.png") for k in range(3)]
    frames = [Image.blend(shots[k], shots[2], part) if part else shots[k] for k, part, _ in FRAMES]
    frames[0].save(OUT / f"{name}-still.webp", quality=90, method=5)
    frames[0].save(OUT / f"{name}.webp", save_all=True, append_images=frames[1:], loop=0,
                   duration=[ms for *_, ms in FRAMES], quality=88, method=4, kmin=0, kmax=1)  # whole frames, or a shadow of the last one stays


# ---- 3. The row of supported agents, dark marks on light tiles and light marks on dark ones. ----
AGENTS = [("claudecode", "Claude Code"), ("codex", "Codex"), ("opencode", "OpenCode"), ("cursor", "Cursor"),
          ("gemini", "Gemini CLI"), ("antigravity", "Antigravity"), ("hermesagent", "Hermes")]


def agents():
    font = ImageFont.truetype(str(ROOT / "crates/zack-app/assets/fonts/Inter-Regular.ttf"), 130)
    wide = lambda text: font.getlength(text) / 10  # at 13 points. Inter is as wide as the fonts of GitHub, or wider
    for theme, tile, edge, mark, soft in (("light", "#ffffff", "#d1d9e0", "#1f2328", "#59636e"),
                                          ("dark", "#161b22", "#3d444d", "#e6edf3", "#b7bdc8")):
        for kind, width, rows in (("", 838, [AGENTS]), ("-phone", 343, [AGENTS[:2], AGENTS[2:5], AGENTS[5:]])):
            body, y = '<text x="0" y="16">Works with</text>', 0
            for row in rows:
                lead = 0 if y else wide("Works with")
                gap = 14 if kind else (width - lead - sum(28 + wide(name) for _, name in row)) / len(row)
                x = lead and lead + gap
                for file, name in row:
                    svg = (HERE / f"marks/{file}.svg").read_text()
                    box = re.search(r'viewBox="([^"]+)"', svg)[1]
                    inner = re.sub(r"<title>.*?</title>", "", re.search(r"<svg[^>]*>(.*)</svg>", svg, re.S)[1])
                    size = 13 if file == "codex" else 15  # it fills its box, so it would shine more than the others
                    body += (f'<rect x="{x + .5:.1f}" y="{y + .5}" width="22" height="22" rx="6" fill="{tile}" stroke="{edge}"/>'
                             f'<svg x="{x + 11.5 - size / 2:.1f}" y="{y + 11.5 - size / 2}" width="{size}" height="{size}" viewBox="{box}" fill="{mark}" '
                             f'fill-rule="evenodd">{inner}</svg><text x="{x + 28:.1f}" y="{y + 16}">{name}</text>')
                    x += 28 + wide(name) + gap
                y += 32
            height = y - 8
            (OUT / f"agents{kind}-{theme}.svg").write_text(
                f'<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">'
                f'<g font-family="-apple-system,BlinkMacSystemFont,\'Segoe UI\',\'Noto Sans\',Helvetica,Arial,sans-serif" '
                f'font-size="13" fill="{soft}">{body}</g></svg>\n')


def run(command, env=None):
    done = subprocess.run(command, env=env, capture_output=True, text=True, timeout=120)
    if done.returncode:
        sys.exit(f"{command[0]} failed:\n{done.stderr[-800:]}")


if __name__ == "__main__":
    wanted = sys.argv[1:]
    pick = lambda name: not wanted or any(w in name for w in wanted)
    if not CHROME:
        sys.exit("Chrome or Chromium is missing. Set CHROME to its path.")
    RAW.mkdir(parents=True, exist_ok=True)
    OUT.mkdir(parents=True, exist_ok=True)
    agents()
    with ThreadPoolExecutor(4) as pool:
        if not os.environ.get("KEEP_CAPTURES"):
            only = os.environ.get("CAPTURES", "").split()  # CAPTURES="hero0 wiki" takes these again, the rest stays
            list(pool.map(capture, [c for c in captures() if not only or c[0].rsplit("-", 1)[0] in only]))
        list(pool.map(stage, [s for s in stages() if pick(s[0])]))
        list(pool.map(loop, [n for n in (f"loop{p}-{t}" for p in ("", "-phone") for t in ("dark", "light")) if pick(n)]))
    for file in sorted(OUT.iterdir()):
        print(f"{file.stat().st_size // 1024:5} KB  {file.name}")

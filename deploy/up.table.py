#!/usr/bin/env python3
"""Runs up.sh against a stand-in for Docker, once for everything that can go wrong, and once stopped after every line.

  docker run --rm --network none -v "$PWD/deploy:/deploy:ro" python:3-slim   python3 /deploy/up.table.py   (dash)
  docker run --rm --network none -v "$PWD/deploy:/deploy:ro" python:3-alpine python3 /deploy/up.table.py   (busybox)

up.test.sh does the same with the real Docker and a real server, for fewer cases.
"""
import base64, json, os, pathlib, re, shutil, stat, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = pathlib.Path(sys.argv[1] if len(sys.argv) > 1 else __file__ + "/..").resolve()
UP = (HERE / "up.sh").read_text()
COMPOSE = (HERE / "compose.yml").read_text()

# The stand-in keeps projects like Docker does: a volume belongs to a name, and its password stays the first one.
DOCKER = f"#!{sys.executable} -IS" + r'''
import json, os, pathlib, sys
args, env = sys.argv[1:], os.environ
state = pathlib.Path(env["FAKE"]); how = env.get("FAKE_MODE", "").split()
db = json.loads(state.read_text()) if state.exists() else {"projects": {}, "calls": [], "n": 0}
def end(code, text="", err=""):
    db["calls"].append(" ".join(args)); state.write_text(json.dumps(db))
    sys.stdout.write(text); sys.stderr.write(err); sys.exit(code)
if args[:2] == ["compose", "version"]:
    end(*((1, "", "docker: 'compose' is not a docker command.\n") if "old" in how else (0, "v5.7.0\n")))
if "down" in how:
    end(1, "", "permission denied while trying to connect to the docker API\n")
if args[0] == "volume":
    names = [n + "_db" for n in db["projects"]]
    if args[1] == "ls": end(0, "".join(n + "\n" for n in names))
    end(0 if args[-1] in names else 1)
if args[0] == "ps":
    mine = [p for n, p in db["projects"].items() if any(a.endswith("compose.project=" + n) for a in args)]
    end(0, "".join((p["folder"] if any("working_dir" in a for a in args) else "abc") + "\n" for p in mine))
if args[:2] == ["image", "inspect"]:
    end(0 if "image" in how else 1)
if args[0] != "compose":
    end(0)
# What the shell exports wins over .env, as in Compose.
file = pathlib.Path(".env")
have = dict(l.split("=", 1) for l in file.read_text().splitlines() if "=" in l and l[0] != "#") if file.exists() else {}
have |= {k: env[k] for k in env if k.startswith(("ZACK_", "DB_", "RESEND_", "COMPOSE_"))}
for name in ("DB_PASSWORD", "ZACK_REQUEST_SECRET_KEY"):
    if not have.get(name): end(1, "", f"required variable {name} is missing a value: run up.sh first\n")
name = have.get("ZACK_NAME") or "zack"; project = db["projects"].get(name)
domain = have.get("ZACK_DOMAIN", ""); port = have.get("ZACK_PORT") or "3000"
origin = "https://" + domain if domain else "http://localhost:" + port
def link():
    db["n"] += 1
    if not project["owned"]: project["link"] = f"/start/token-{db['n']}"
sub = args[1]
if sub == "pull": end(*((1, "", "simulated offline pull\n") if "offline" in how else (0,)))
if sub == "up":
    if project is None:
        project = db["projects"][name] = {"password": have["DB_PASSWORD"], "folder": os.getcwd(), "owned": "owned" in how,
                                          "link": "", "expired": "expired" in how, "same": None, "ok": True}
    same = [have["DB_PASSWORD"], have["ZACK_REQUEST_SECRET_KEY"], port, domain, have.get("ZACK_IMAGE"), have.get("COMPOSE_PROFILES")]
    if project["same"] != same: link(); project.update(same=same, port=port, origin=origin, starts=project.get("starts", 0) + 1)
    if project["password"] != have["DB_PASSWORD"]: project["ok"] = False; end(1, "", "migration database unavailable\n")
    if "taken" in how: end(1, "", "Bind for 127.0.0.1 failed: port is already allocated\n")
    project["ok"] = True; end(0)
if project is None: end(1, "", "no such project\n")
if sub == "restart": link(); project["expired"] = False; end(0)
if sub == "logs": end(0, "[zack] Nobody is here yet.\n[zack] " + origin + project["link"] + "\n" if project["link"] else "ready\n")
if sub == "exec":
    path = args[-1].split(":3000", 1)[-1]
    if path in ("", "/"): end(0, "<h1>Sign in</h1>" if project["owned"] else "<h1>Nobody is here yet</h1>")
    end(0 if path == project["link"] and not project["owned"] and not project["expired"] else 22)
end(0)
'''

failed, count = [], 0


class Box:
    """A folder with up.sh in it, a PATH of its own and the stand-in."""

    def __init__(self, folder="zack/deploy", root=None, script=UP, without=()):
        self.root = root or pathlib.Path(tempfile.mkdtemp())
        self.dir = self.root / folder
        self.dir.mkdir(parents=True)
        self.env, self.fake = self.dir / ".env", self.root / "docker.json"
        self.write(script)
        (self.dir / "compose.yml").write_text(COMPOSE)
        self.bin = self.root / ("bin" + "".join("-" + w for w in without))
        if not self.bin.exists():
            self.bin.mkdir()
            for tool in ("sh cat cd tr sed grep head tail cut od base64 mktemp mv ln ls rm chmod dirname basename pwd printf env id "
                         "openssl stat uname sort awk test expr wc sleep").split():
                if tool not in without and shutil.which(tool):
                    os.symlink(shutil.which(tool), self.bin / tool)
            if "docker" not in without:
                (self.bin / "docker").write_text(DOCKER)
                (self.bin / "docker").chmod(0o755)

    def write(self, script):
        (self.dir / "up.sh").write_text(script)
        (self.dir / "up.sh").chmod(0o755)

    def up(self, *args, mode="", **env):
        done = subprocess.run(["/bin/sh", str(self.dir / "up.sh"), *args], capture_output=True, text=True, timeout=30, cwd="/",
                              env={"PATH": str(self.bin), "HOME": str(self.root), "FAKE": str(self.fake), "FAKE_MODE": mode, **env})
        done.all = done.stdout + done.stderr
        return done

    def values(self):
        return dict(l.split("=", 1) for l in self.env.read_text().splitlines() if "=" in l and l[0] != "#")

    def docker(self):
        return json.loads(self.fake.read_text()) if self.fake.exists() else {"projects": {}, "calls": []}

    def changed(self):
        return [c for c in self.docker()["calls"] if re.match(r"compose (up|restart|down|pull)", c)]


def check(what, ok, more=""):
    global count
    count += 1
    if not ok:
        failed.append(what)
        print(f"FAILED {what} {str(more).strip()[:300]}")


def whole(box, what):
    """A finished .env: private, with secrets that are really there."""
    try:
        have, mode = box.values(), stat.S_IMODE(box.env.stat().st_mode)
        good = mode == 0o600 and re.fullmatch("[0-9a-f]{48}", have.get("DB_PASSWORD", "")) \
            and len(base64.b64decode(have.get("ZACK_REQUEST_SECRET_KEY", ""), validate=True)) == 32
        check(f"{what}: .env is whole and private", good, f"mode {mode:o}")
    except (OSError, ValueError) as error:
        check(f"{what}: .env is whole and private", False, error)


def clean(box, what):
    left = sorted(p.name for p in box.dir.iterdir() if p.name not in ("up.sh", "compose.yml", ".env"))
    check(f"{what}: nothing is left behind", not left, left)


def works(box, what, *args, **env):
    """The next plain run starts Zack, keeps an .env that was there, and the run after that changes nothing."""
    before = box.env.read_bytes() if box.env.is_file() else None
    done = box.up(*args, **env)
    check(f"{what}: the next run works", done.returncode == 0, done.all)
    whole(box, what)
    if before is not None:
        check(f"{what}: the next run keeps .env", box.env.read_bytes() == before)
    kept, project = box.env.read_bytes() if box.env.is_file() else None, box.docker()["projects"]
    again = box.up(*args, **env)
    check(f"{what}: a second run changes nothing", again.returncode == 0 and box.env.is_file() and box.env.read_bytes() == kept
          and box.docker()["projects"] == project, again.all)
    return done


def refused(box, what, *args, say="", mode="", **env):
    """One clear sentence, exit 1, and neither .env nor Docker has changed."""
    before = box.env.read_bytes() if box.env.is_file() else None
    calls = len(box.changed())
    done = box.up(*args, mode=mode, **env)
    check(f"{what}: stops", done.returncode == 1, f"exit {done.returncode} {done.all}")
    check(f"{what}: says why", re.search(say, done.all), done.all)
    check(f"{what}: leaves .env alone", (box.env.read_bytes() if box.env.is_file() else None) == before)
    check(f"{what}: leaves Docker alone", len(box.changed()) == calls, box.changed()[calls:])
    clean(box, what)


# ---- The ordinary way
box = Box("start here/zack/deploy")
done = works(box, "first run")
clean(box, "first run")
check("first run: the last line is the link of the owner",
      re.fullmatch(r"http://localhost:3000/start/token-\d+", (done.stdout.strip().splitlines() or [""])[-1]), done.stdout)
check("first run: the name of the folder is the name of the project", box.values().get("ZACK_NAME") == "zack")
box = Box()
works(box, "another port", ZACK_PORT="3100")
check("another port: it is the one people open", box.docker()["projects"].get("zack", {}).get("origin") == "http://localhost:3100")
check("another port: later runs need no variable", box.up().returncode == 0 and box.docker()["projects"]["zack"]["port"] == "3100")
box = Box()
done = works(box, "a domain", "Zack.Example.com")
check("a domain: the link has it", "https://zack.example.com/start/" in done.stdout, done.stdout)
check("a domain: later runs need no argument", box.up().returncode == 0)
box = Box()
done = box.up(mode="owned")
check("somebody is there: no link", done.returncode == 0 and "/start/" not in done.stdout, done.all)
box = Box()
done = box.up(mode="expired")
check("an expired link: a new one", done.returncode == 0 and done.stdout.strip().endswith("token-2"), done.all)
box = Box()
works(box, "an own image", ZACK_IMAGE="zack")
check("an own image: is not looked for elsewhere", not any("pull" == c.split()[1] for c in box.docker()["calls"]))

# ---- What is missing on the computer
for what, make in {
    "no Docker": dict(without=("docker",)), "an old Compose": dict(mode="old"), "Docker does not answer": dict(mode="down"),
}.items():
    mode = make.pop("mode", "")
    box = Box(**make)
    refused(box, what, say="(?i)docker", mode=mode)
    if mode:
        works(box, what)
for tool in ("openssl", "base64", "od"):
    box = Box(without=(tool,))
    done = box.up()
    what = f"no {tool}"
    if done.returncode == 0:
        works(box, what)
    else:
        check(f"{what}: leaves no .env", not box.env.exists(), done.all)
        clean(box, what)
        shutil.rmtree(box.bin)
        full = Box("other", root=box.root)
        box.bin = full.bin
        works(box, what)
check("no openssl: nobody needs it", Box(without=("openssl",)).up().returncode == 0)
box = Box()
done = box.up(mode="offline")
check("offline: stops", done.returncode == 1, done.all)
works(box, "offline")
check("offline with an image on this computer: starts it", box.up(mode="offline image").returncode == 0)
box = Box()
done = box.up(mode="taken")
check("the port is taken: says where to change it", done.returncode == 1 and "ZACK_PORT" in done.all, done.all)
box.env.is_file() and box.env.write_text(box.env.read_text().replace("ZACK_PORT=3000", "ZACK_PORT=3200"))
works(box, "the port is taken")
check("the port is taken: the new one is the one people open", box.docker()["projects"].get("zack", {}).get("origin") == "http://localhost:3200")

# ---- What is in the way
for name, kind in ((".env.new", "file"), (".env.tmp", "file"), (".env", "folder"), (".env", "dangling link")):
    box, what = Box(), f"{name} is there as a {kind}"
    path = box.dir / name
    if kind == "file":
        path.write_text("sentinel")
        path.chmod(0o644)
        box.up()
        check(f"{what}: keeps it", path.exists() and path.read_text() == "sentinel")
        whole(box, what)
    else:
        path.mkdir() if kind == "folder" else path.symlink_to("nowhere")
        done = box.up()
        check(f"{what}: stops", done.returncode == 1 and not box.changed(), done.all)
        check(f"{what}: keeps it", path.is_dir() if kind == "folder" else path.is_symlink() and not path.exists())
box = Box()
box.up()
box.env.is_file() and box.env.chmod(0o644)
works(box, "an .env that others can read")

# ---- Arguments and settings
for bad in ("https://zack.example.com", "zack.example.com/", "zack.example.com:443", "localhost", "10.0.0.1", "--help", "-h",
            ".example.com", "example.com.", "a..b", "zack example.com", "", "zack.example.com\nX=1", "$(id).example.com"):
    refused(Box(), f"domain {bad!r}", bad, say="like zack.example.com")
refused(Box(), "two domains", "a.example.com", "b.example.com", say="like zack.example.com")
for bad in ("x", "0", "65536", "080", "-1", "3000 ", "3000\nX=1", "99999999999999999999"):
    refused(Box(), f"port {bad!r}", say="ZACK_PORT", ZACK_PORT=bad)
for bad in ("Zack", "a b", "-a", "a/b", "a\nb"):
    refused(Box(), f"name {bad!r}", say="ZACK_NAME", ZACK_NAME=bad)
box = Box()
box.up()
refused(box, "another port later", say=r"ZACK_PORT in .*\.env", ZACK_PORT="3999")
refused(box, "another name later", say=r"ZACK_NAME in .*\.env", ZACK_NAME="other")
refused(box, "another image later", say=r"ZACK_IMAGE in .*\.env", ZACK_IMAGE="other")
refused(box, "a domain later", "zack.example.com", say="another address")
works(box, "the same port later", ZACK_PORT="3000")
box = Box()
box.up("zack.example.com")
refused(box, "another domain later", "zackxexample.com", say="another address")
# Whatever a shell exports, the file counts.
names = sorted(set(re.findall(r"\$\{([A-Z_]+)", COMPOSE)) - {"ZACK_PORT", "ZACK_NAME", "ZACK_IMAGE"})
box = Box()
stray = {n: "stray" for n in names + ["COMPOSE_PROJECT_NAME", "COMPOSE_FILE", "COMPOSE_PROFILES", "COMPOSE_ENV_FILES", "CDPATH"]}
works(box, "stray variables", **stray)
project = next(iter(box.docker()["projects"].values()), {})
check("stray variables: do not count", "stray" not in str(project.get("same")) and project.get("origin") == "http://localhost:3000", project)

# ---- An .env that is not whole
box = Box()
box.up()
lines = box.env.read_text().splitlines() if box.env.is_file() else []
for name in ("ZACK_NAME", "ZACK_DOMAIN", "ZACK_PORT", "DB_PASSWORD", "ZACK_REQUEST_SECRET_KEY"):
    for how in ("missing", "empty", "short"):
        if name == "ZACK_DOMAIN" and how != "missing" or name in ("ZACK_NAME", "ZACK_PORT") and how == "short":
            continue
        new = [l if not l.startswith(name + "=") else {"empty": name + "=", "short": l[:len(name) + 5]}.get(how) for l in lines]
        box.env.write_text("\n".join(l for l in new if l is not None) + "\n")
        refused(box, f"{name} is {how}", say=rf"{name}\b.*\.env|\.env.*\b{name}\b")
box.env.write_text("\n".join(lines) + "\n")
works(box, "an .env that is whole again")

# ---- A second Zack on the same computer
one = Box("one/zack/deploy")
one.up()
two = Box("two/zack/deploy", root=one.root)
refused(two, "the same name in another folder", say=re.escape(str(one.dir)))
check("the same name in another folder: the first one still runs", one.docker()["projects"]["zack"]["ok"])
works(one, "the same name in another folder")
works(two, "a second name", ZACK_NAME="zack2", ZACK_PORT="3100")
check("a second name: later runs need no variable", two.up().returncode == 0 and len(two.docker()["projects"]) == 2)
one.env.is_file() and one.env.rename(one.root / "saved")
refused(one, "a lost .env", say=r"\.env")
(one.root / "saved").exists() and (one.root / "saved").rename(one.env)
works(one, "an .env that is back")
three = Box("Mein Büro!/deploy", root=one.root)
works(three, "a folder with a strange name", ZACK_PORT="3300")

# ---- Stopped after every line
source, inside, cuts = UP.splitlines(), None, []
for n, line in enumerate(source, 1):
    if inside:  # the text of a here-document
        inside = None if line.strip() == inside else inside
        if inside:
            continue
    elif match := re.search(r"<<(\w+)", line):
        inside = match[1]
        continue
    if n > 1:
        cuts += [(n, kind) for kind in ("TERM", "KILL")]


def stopped(cut):
    n, kind = cut
    script = "\n".join(source[:n] + [f"kill -s {kind} $$"] + source[n:]) + "\n"
    if subprocess.run(["/bin/sh", "-n"], input=script, text=True, capture_output=True).returncode:
        return 0
    box, what = Box(script=script), f"{kind} after line {n}"
    reached = box.up().returncode != 0
    if reached:
        if box.env.exists():
            whole(box, what)
        if kind != "KILL":
            clean(box, what)
        for old in box.dir.glob(".env*"):
            check(f"{what}: {old.name} is private", stat.S_IMODE(old.stat().st_mode) == 0o600)
        box.write(UP)
        before = box.env.read_bytes() if box.env.exists() else None
        done = box.up()
        check(f"{what}: the next run works", done.returncode == 0, done.all)
        whole(box, what)
        check(f"{what}: the next run keeps .env", before in (None, box.env.read_bytes()))
    shutil.rmtree(box.root)
    return reached


# up.table.py <folder> 1/4 takes a quarter of them
part, parts = map(int, sys.argv[2].split("/")) if len(sys.argv) > 2 else (1, 1)
with ThreadPoolExecutor(4) as pool:
    print(sum(pool.map(stopped, cuts[part - 1::parts])), "stops tried")
print(f"{count - len(failed)} of {count} checks hold")
sys.exit(1 if failed else 0)

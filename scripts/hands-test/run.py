#!/usr/bin/env python3
"""The agent at home, its hands on another computer: a container for each, a third one with a real `zack-server`, whose relay
is the only way between them, the real `zack`, the real Pi and a scripted model.

    scripts/hands-test/run.py [--keep]            all of it, its three parts side by side
    scripts/hands-test/run.py [--keep] <part>     start, work or end, once the image is there

Needs Docker, zack and zack-server in target/debug (or ZACK_BIN_DIR) and, for the first start of the agent, github.com.
"""
import json, os, pathlib, re, shlex, shutil, subprocess, sys, tempfile, time, uuid

HERE = pathlib.Path(__file__).resolve().parent
BIN = pathlib.Path(os.environ.get("ZACK_BIN_DIR", HERE.parent.parent / "target/debug")).resolve()
RUN = f"zack-hands-{uuid.uuid4().hex[:8]}"
HOME, FAR, SERVER, DB = (f"{RUN}-{name}" for name in ("home", "far", "server", "db"))
ORIGIN = "http://127.0.0.1:3000"
ROOT = "/root/.config/zack/agent"
MARKS = {word: f"{word}-{uuid.uuid4().hex}" for word in ("KEY", "TALK", "SKILL", "HOMEFILE")}
DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="
IMAGE = "FROM debian:trixie-slim\nRUN apt-get update -qq && apt-get install -yqq python3 tmux ca-certificates procps openssh-client >/dev/null\n"


class Wrong(Exception):
    pass


def docker(*args, give=None, check=True):
    done = subprocess.run(["docker", *args], input=give, capture_output=True, text=True)
    if check and done.returncode:
        raise Wrong(f"docker {' '.join(args)[:300]}\n{done.stdout}{done.stderr}")
    return done.stdout


def sh(where, line, check=True):
    return docker("exec", where, "sh", "-c", line, check=check)


def put(where, path, text):
    docker("exec", "-i", where, "sh", "-c", f"mkdir -p {shlex.quote(os.path.dirname(path))} && cat > {shlex.quote(path)}", give=text)


def until(what, look, seconds=30):
    end = time.monotonic() + seconds
    while not (found := look()):
        if time.monotonic() > end:
            raise Wrong(f"never came: {what}\n--- screen ---\n{screen()}")
        time.sleep(0.2)
    return found


def same(what, one, other):
    if one != other:
        raise Wrong(f"{what}:\n  {one}\n  {other}")


def true(what, value):
    if not value:
        raise Wrong(f"{what}\n--- screen ---\n{screen()}")


# --- the terminal at home ---

def screen():
    return docker("exec", HOME, "tmux", "capture-pane", "-p", "-t", "t", check=False)


def keys(*keys):
    docker("exec", HOME, "tmux", "send-keys", "-t", "t", *keys)


def start(*args, width=120, height=40):
    sh(HOME, "tmux kill-session -t t 2>/dev/null; true")
    command = " ".join(map(shlex.quote, ["zack", "agent", *args]))
    # The window stays, so that the last words can be read.
    docker("exec", HOME, "tmux", "new-session", "-d", "-s", "t", "-x", str(width), "-y", str(height), f"{command}; echo ENDED $?; sleep 999")


def visit(*args):
    start("--on", "far-pc", *args)
    until("the visit begins", lambda: "min left" in screen())


def leave():
    keys("C-d")
    until("the agent ends", lambda: "ENDED" in screen())
    return " ".join(screen().split())


def say(text):
    keys("-l", text)
    keys("Enter")


def log():
    text = sh(HOME, "cat /tmp/model.log 2>/dev/null; true")
    return [json.loads(line) for line in text.splitlines()]


def call(tool, **arguments):
    """The model calls this tool. What the tool answered."""
    before = len(log())
    say(f"CALL {tool} {json.dumps(arguments)}")
    return until(f"{tool} answers", lambda: next((e["text"] for e in log()[before:] if e["role"] == "tool"), None))


def files(where):
    """Every file and its digest, but not what Zack and Pi write for themselves."""
    text = sh(where, "cd / && find root tmp home srv opt -type f -not -path '*/.config/zack/*' -not -path 'tmp/*.log' -exec sha256sum {} + | sort -k2")
    return {line.split(None, 1)[1]: line.split()[0] for line in text.splitlines()}


def runs(where, words):
    return bool(sh(where, f"pgrep -f {shlex.quote(words)} | grep -v $$; true").strip())


def line():
    return sh(HOME, f"ls {ROOT}/visits/*/line").strip()


# --- the cases ---

def the_first_start_is_slow():
    """Longer than the other side waits for a word."""
    put(HOME, "/usr/local/bin/tar", "#!/bin/sh\nsleep 35\nexec /usr/bin/tar \"$@\"\n")
    sh(HOME, "chmod +x /usr/local/bin/tar")
    start("--on", "far-pc")
    until("the visit begins", lambda: "min left" in screen(), 400)
    true("with all of its time", "60 min left" in screen())
    question = shlex.quote(json.dumps({"op": "read", "path": "/root/same.txt"}))
    true("and it reads", "from far" in sh(HOME, f"python3 /t/inside.py ask {line()} {question}"))
    leave()
    sh(HOME, "rm /usr/local/bin/tar")


def first_screen():
    for width, height in ((120, 40), (44, 14)):
        start(width=width, height=height)
        until("the first screen", lambda: "/login" in screen())
        text = " ".join(screen().split())
        true("it says what to do", "Type /login and press Enter" in text and "choose Sign in with an account, then OpenAI." in text)
        true("and nothing that only its makers need", "[Extensions]" not in text)
        true("whose it is and where it works", "Zack on this computer" in text or height < 40)
        keys("C-d")
        until("the end", lambda: "ENDED 0" in screen())


def nobody_is_asked():
    """From here on the resolver at home knows no name and remembers every question."""
    docker("exec", "-d", HOME, "python3", "/t/inside.py", "names", "/tmp/names.log")
    address = docker("inspect", "-f", "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}", SERVER).strip()
    sh(HOME, f"echo '{address} {SERVER}' >> /etc/hosts; echo nameserver 127.0.0.1 > /etc/resolv.conf")
    sh(HOME, "getent hosts example.org; true")
    true("the resolver hears questions", "example.org" in sh(HOME, "cat /tmp/names.log"))
    sh(HOME, ": > /tmp/names.log")


def a_only_the_far_machine_changes():
    home, far = files(HOME), files(FAR)
    visit()
    true("the far file is read", "from far" in call("read", path="same.txt"))
    true("and a picture as a picture", "[image/png]" in call("read", path="dot.png"))
    call("write", path="new/file.txt", content="written")
    call("edit", path="same.txt", edits=[{"oldText": "from far", "newText": "edited"}])
    true("the command runs there", FAR in call("bash", command="echo by-bash > bash.txt; cat /etc/hostname"))
    same("nothing changed at home", home, files(HOME))
    now = files(FAR)
    changed = {name for name in now if now[name] != far.get(name)}
    same("this changed over there", changed, {"root/same.txt", "root/new/file.txt", "root/bash.txt"})
    same("the edit", sh(FAR, "cat /root/same.txt").strip(), "edited")


def a_large_file_costs_only_what_is_shown():
    sh(FAR, "seq -f 'line %.0f' 1000000 > /root/big.log; for n in $(seq 3000); do echo \"$n ä🌱ä🌱ä🌱ä🌱\"; done > /root/signs.txt; seq 10 > /root/ten.txt")
    same("one line", call("read", path="big.log", limit=1), "line 1\n\n[More lines in file. Use offset=2 to continue.]")
    same("one far down", call("read", path="big.log", offset=900000, limit=1), "line 900000\n\n[More lines in file. Use offset=900001 to continue.]")
    same("the end", call("read", path="big.log", offset=1000000), "line 1000000\n")
    true("as much as fits", call("read", path="big.log").endswith("line 2000\n\n[Showing lines 1-2000. Use offset=2001 to continue.]"))
    same("a small file is counted", call("read", path="ten.txt", limit=3), "1\n2\n3\n\n[8 more lines in file. Use offset=4 to continue.]")
    signs = call("read", path="signs.txt", offset=1200, limit=900)
    same("no sign is torn", signs.split("\n")[:900], [f"{n} ä🌱ä🌱ä🌱ä🌱" for n in range(1200, 2100)])


def b_nothing_of_home_is_there():
    say(f"Remember {MARKS['TALK']}")
    until("the model hears it", lambda: any(MARKS["TALK"] in entry["text"] for entry in log()))
    true("the skill is read at home", MARKS["SKILL"] in call("read", path="/root/.agents/skills/one/SKILL.md"))
    child = call("bash", command="tr '\\0' '\\n' < /proc/self/environ; sleep 20 >/dev/null 2>&1 &")
    for word, mark in MARKS.items():
        true(f"{word} is not in the environment", mark not in child)
        found = sh(FAR, f"grep -rlF {mark} / --exclude-dir=proc --exclude-dir=sys 2>/dev/null; "
                        f"for p in /proc/[0-9]*; do [ $p = /proc/$$ ] || cat $p/environ 2>/dev/null; done | grep -aF {mark}; true")
        same(f"{word} is nowhere over there", found.strip(), "")
    secret = call("read", path=f"{ROOT}/home/auth.json")
    true("the sign-in at home cannot be read", MARKS["KEY"] not in secret and "ENOENT" in secret)
    sh(HOME, f"ln -sfn /root/private /root/.agents/skills/one/out")
    true("no link leads out of a skill", MARKS["HOMEFILE"] not in call("read", path="/root/.agents/skills/one/out/HOMEFILE.txt"))


def e_no_tool_shows_home():
    names = log()[-1]["tools"]
    same("the tools", sorted(names), ["bash", "edit", "read", "write"])
    for tool, arguments in (("grep", {"pattern": "HOMEFILE", "path": "/root/private"}), ("ls", {"path": "/root/private"}),
                            ("find", {"pattern": "*", "path": "/root/private"}), ("bash", {"command": "ls -R /root"})):
        answer = call(tool, **arguments)
        true(f"{tool} says nothing of home: {answer}", "HOMEFILE" not in answer)
    until("it is quiet", lambda: "Done." in screen())
    keys("-l", "!ls /root; ls /root/private")
    keys("Enter")
    until("! runs over there", lambda: "far-only.txt" in screen())
    true("! shows nothing of home", "HOMEFILE.txt" not in screen())
    keys("-l", "look at @far-on")
    until("@ finds the files over there", lambda: screen().count("far-only.txt") > 1)
    keys("Escape")
    for typed in ("@HOMEFILE", "@/root/private/", "./", "/root/private/", "~/private/"):
        keys("C-u")
        keys("-l", typed)
        keys("Tab")
        time.sleep(1)
        true(f"{typed} finds nothing at home", "HOMEFILE.txt" not in screen())
        keys("Escape")
    keys("C-u")


def the_end_is_told():
    folder = line().rsplit("/", 1)[0]
    call("bash", command="setsid sleep 700 >/dev/null 2>&1 & echo started")
    true("it runs", runs(FAR, "sleep 700"))
    true("the end says so", "Everything that the agent started on far-pc has stopped." in leave())
    true("and it is so", not runs(FAR, "sleep 700"))
    true("no hands are left", not runs(FAR, "zack hands"))
    same("the visit left nothing at home", sh(HOME, f"ls {ROOT}/visits; ls {ROOT}/home/sessions 2>/dev/null; true").strip(), "")
    true("the folder is gone", not sh(HOME, f"ls -d {folder} 2>/dev/null; true"))


def c_the_time_ends():
    put(FAR, "/tmp/limit", "12")
    visit()
    say('CALL bash {"command":"sleep 600"}')
    until("it sleeps", lambda: runs(FAR, "sleep 600"))
    socket = line()
    until("the time is over", lambda: "The time is over." in screen(), 20)
    true("the program is gone", not runs(FAR, "sleep 600") and not runs(FAR, "zack hands"))
    refused = sh(HOME, f"python3 /t/inside.py ask {socket} '{{\"op\":\"exec\",\"command\":\"id\",\"cwd\":\"/\"}}'")
    true(f"a new call is refused: {refused}", refused.startswith("e ") and '"ended"' in refused)
    before = len(log())
    say("CALL bash {}")
    until("the person hears it", lambda: "is over. Clear input" in screen())
    same("the model is not asked", len(log()), before)
    leave()
    sh(FAR, "rm /tmp/limit")


def f_looking_is_only_looking():
    visit("--look")
    same("the read", call("read", path="same.txt").strip(), "edited")
    true("ls shows the far folder", "far-only.txt" in call("ls"))
    true("no tool runs or writes", sorted(log()[-1]["tools"]) == ["ls", "read"])
    true("the model hears of both", all(f"- {tool}: " in log()[-1]["prompt"] for tool in ("ls", "read")))
    for request in ({"op": "exec", "command": "touch /root/looked", "cwd": "/"}, {"op": "write", "path": "/root/looked"}):
        text = shlex.quote(json.dumps(request))
        true("asked by hand at home", '"EPERM"' in sh(HOME, f"python3 /t/inside.py ask {line()} {text}"))
        true("asked by hand on the wire", '"EPERM"' in sh(HOME, f"python3 /t/inside.py raw far-pc look {text}"))
    true("nothing was written", "looked" not in sh(FAR, "ls /root"))
    leave()


def g_somebody_over_there_ends_it():
    """`zack computer close` over there, and then the end of its listener."""
    for end in ("zack computer close", "pkill -TERM -f '[z]ack daemon'"):
        visit()
        call("bash", command="setsid sleep 800 >/dev/null 2>&1 & echo started")
        true("it runs", runs(FAR, "sleep 800"))
        sh(FAR, end)
        until(f"everything has stopped after {end}", lambda: not runs(FAR, "sleep 800") and not runs(FAR, "zack hands"), 10)
        until("home knows that it does not know", lambda: "Nobody can say from here" in " ".join(screen().split()), 60)
        leave()
        if "close" in end:
            start("--on", "far-pc")
            until("it stays closed, and the person hears why", lambda: "far-pc is closed. Somebody at far-pc can open it" in " ".join(screen().split()))
            true("no agent starts", "ENDED 0" not in screen())
            sh(FAR, "tmux new-session -d -s open 'zack computer open; sleep 60'")
            until("it is open again", lambda: "Open again." in docker("exec", FAR, "tmux", "capture-pane", "-p", "-t", "open", check=False))
    listen(FAR)


def d_the_network_is_cut():
    visit()
    say('CALL bash {"command":"sleep 601"}')
    until("it sleeps", lambda: runs(FAR, "sleep 601"))
    network = docker("inspect", "-f", "{{range $k, $v := .NetworkSettings.Networks}}{{$k}}{{end}}", FAR).strip()
    docker("network", "disconnect", network, FAR)
    cut = time.monotonic()
    until("the program is gone", lambda: not runs(FAR, "sleep 601") and not runs(FAR, "zack hands"), 35)
    print(f"  gone {time.monotonic() - cut:.0f} s after the cut")
    until("home knows that it does not know", lambda: "Nobody can say from here" in " ".join(screen().split()), 10)
    leave()


def nobody_was_asked():
    same("names that were asked for since", sh(HOME, "sort -u /tmp/names.log").strip(), "")


# Each part has containers of its own, so they run side by side. Within a part the order counts.
PARTS = {
    "start": [the_first_start_is_slow, first_screen],
    "work": [nobody_is_asked, a_only_the_far_machine_changes, a_large_file_costs_only_what_is_shown, b_nothing_of_home_is_there,
             e_no_tool_shows_home, the_end_is_told, f_looking_is_only_looking, nobody_was_asked],
    "end": [c_the_time_ends, g_somebody_over_there_ends_it, d_the_network_is_cut],
}


def prepare(folder):
    for name in ("zack", "zack-server"):
        shutil.copy(BIN / name, folder / name)
    shutil.copy(HERE / "inside.py", folder)
    shutil.copytree(HERE.parent.parent / "migrations", folder / "migrations")
    docker("network", "create", RUN)
    docker("run", "-d", "--name", DB, "--network", RUN, "-e", "POSTGRES_USER=zack", "-e", "POSTGRES_PASSWORD=zack", "pgvector/pgvector:pg17")
    for name in (HOME, FAR, SERVER):
        docker("run", "-d", "--init", "--name", name, "--hostname", name, "--network", RUN, "-e", "LANG=C.UTF-8", "-v", f"{folder}:/t:ro",
               "zack-hands-test", "sleep", "infinity")
    sh(HOME, "ln -s /t/zack /usr/local/bin/zack")
    # A shorter time for the test of the end. The far computer decides about its own time anyway.
    put(FAR, "/usr/local/bin/zack", '#!/bin/sh\n[ "$1" = hands ] && [ -f /tmp/limit ] && set -- hands "$2" "$(cat /tmp/limit)"\nexec /t/zack "$@"\n')
    sh(FAR, "chmod +x /usr/local/bin/zack")
    put(FAR, "/root/same.txt", "from far\n")
    put(FAR, "/root/far-only.txt", "x\n")
    sh(FAR, f"echo {DOT} | base64 -d > /root/dot.png")
    put(HOME, "/root/same.txt", "from home\n")
    put(HOME, "/root/private/HOMEFILE.txt", MARKS["HOMEFILE"])
    put(HOME, "/root/.agents/skills/one/SKILL.md", f"---\nname: one\ndescription: A skill.\n---\n{MARKS['SKILL']}\n")
    docker("exec", "-d", HOME, "python3", "/t/inside.py", "model", "7001", "/tmp/model.log")
    the_way()


def listen(where):
    docker("exec", "-d", where, "sh", "-c", "exec zack daemon --foreground >>/tmp/daemon.log 2>&1")


def found(where, log, pattern):
    """What a program wrote."""
    return until(f"{pattern} in {log}", lambda: re.search(pattern, sh(where, f"cat {log} 2>/dev/null; true")), 60)


def the_way():
    """A server, a person who signs in, and `zack computer add` in a terminal at home."""
    until("the database", lambda: "ok" in docker("exec", DB, "psql", "-U", "zack", "-h", "127.0.0.1", "-tc", "select 'ok'", check=False), 60)
    docker("exec", "-d", "-e", f"DATABASE_URL=postgres://zack:zack@{DB}/zack", "-e", "MIGRATIONS_DIR=/t/migrations", "-e", "ZACK_DEV_MODE=1",
           "-e", "ZACK_BIND_ADDR=0.0.0.0:3000", "-e", f"ZACK_PUBLIC_ORIGIN={ORIGIN}", "-e", "ZACK_SEARCH_MODEL_DIR=off", "-e", "NO_COLOR=1",
           SERVER, "sh", "-c", "exec /t/zack-server >/tmp/server.log 2>&1")
    found(SERVER, "/tmp/server.log", "listening")
    for name in (HOME, FAR):
        docker("exec", "-d", name, "python3", "/t/inside.py", "pipe", "3000", SERVER, "3000")
    connect = f"exec zack connect --url {ORIGIN} --no-daemon >/tmp/connect.log 2>&1"
    docker("exec", "-d", HOME, "sh", "-c", connect)
    link = found(HOME, "/tmp/connect.log", r"Open (http\S+/connect/\S+)")[1]
    code = found(HOME, "/tmp/connect.log", r"Code (\S+)")[1]
    docker("exec", SERVER, "python3", "/t/inside.py", "person", "/tmp/server.log", link, code)
    found(HOME, "/tmp/connect.log", "Connected to")
    until("it is connected", lambda: not runs(HOME, "zack connect"))
    listen(HOME)
    docker("exec", HOME, "tmux", "new-session", "-d", "-s", "t", "-x", "200", "-y", "50", "zack computer add --name far-pc; sleep 999")
    line = until("the line", lambda: re.search(r"curl -fsSL \S+/(\w+) \| ZACK_KEY=(\w+)", screen()))
    join = connect.replace(">/tmp/connect.log 2>&1", "2>&1 | tee /tmp/connect.log").replace("exec ", "")
    docker("exec", FAR, "tmux", "new-session", "-d", "-s", "join", "-e", f"ZACK_COMPUTER_LINE={line[1]} {line[2]}", f"{join}; sleep 999")
    number = until("the number", lambda: re.search(r"has to show this number:\s+(\d[\d ]+\d)", screen()))[1]
    found(FAR, "/tmp/connect.log", re.escape(number) + r"[\s\S]*Enter: yes")
    keys("Enter")
    until("the question over there", lambda: "Now press Enter on far-pc too." in screen())
    docker("exec", FAR, "tmux", "send-keys", "-t", "join", "Enter")
    found(FAR, "/tmp/connect.log", "ssh far-pc.zack")
    listen(FAR)
    until("it is ready", lambda: "far-pc is ready." in screen(), 60)


def sign_in():
    models = {"providers": {"fake": {"baseUrl": "http://127.0.0.1:7001/v1", "apiKey": MARKS["KEY"], "api": "openai-completions",
                                     "models": [{"id": "m", "contextWindow": 200000}]}}}
    put(HOME, f"{ROOT}/home/models.json", json.dumps(models))
    put(HOME, f"{ROOT}/home/auth.json", json.dumps({"other": {"type": "api_key", "key": MARKS["KEY"]}}))


def part(name, keep):
    folder = pathlib.Path(tempfile.mkdtemp(prefix="zack-hands-test-"))
    folder.chmod(0o755)
    try:
        prepare(folder)
        if name != "start":
            # Its folder is there from the first start on.
            start()
            until("the first screen", lambda: "/login" in screen(), 400)
            keys("C-d")
            sign_in()
        for case in PARTS[name]:
            began = time.monotonic()
            case()
            print(f"{name}: {case.__name__} {time.monotonic() - began:.0f} s", flush=True)
    except Wrong as wrong:
        print(f"WRONG in {name}: {wrong}")
        sys.exit(1)
    finally:
        if not keep:
            docker("rm", "-f", "-v", HOME, FAR, SERVER, DB, check=False)
            docker("network", "rm", RUN, check=False)
            shutil.rmtree(folder)


def main():
    names, keep = [arg for arg in sys.argv[1:] if arg != "--keep"], "--keep" in sys.argv
    if any(name not in PARTS for name in names):
        sys.exit(__doc__)
    if len(names) == 1:
        return part(names[0], keep)
    docker("build", "-q", "-t", "zack-hands-test", "-", give=IMAGE)
    every = [subprocess.Popen([sys.executable, "-I", __file__, name, *(["--keep"] if keep else [])]) for name in names or PARTS]
    if any([one.wait() for one in every]):
        sys.exit(1)
    print("All of it holds.")


main()

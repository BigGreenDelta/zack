#!/usr/bin/env python3
"""The agent at home, its hands on another machine: two containers, the real `zack`, the real Pi, a scripted model.

    scripts/hands-test/run.py [--keep]

Needs Docker, target/debug/zack (or ZACK_BIN_DIR) and, for the first start of the agent, github.com.
"""
import json, os, pathlib, shlex, shutil, subprocess, sys, tempfile, time, uuid

HERE = pathlib.Path(__file__).resolve().parent
BIN = pathlib.Path(os.environ.get("ZACK_BIN_DIR", HERE.parent.parent / "target/debug")).resolve()
RUN = f"zack-hands-{uuid.uuid4().hex[:8]}"
HOME, FAR = f"{RUN}-home", f"{RUN}-far"
ROOT = "/root/.config/zack/agent"
MARKS = {word: f"{word}-{uuid.uuid4().hex}" for word in ("KEY", "TALK", "SKILL", "HOMEFILE")}
DOT = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=="
IMAGE = "FROM debian:trixie-slim\nRUN apt-get update -qq && apt-get install -yqq python3 tmux ca-certificates procps >/dev/null\n"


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
    start("--on", "FAR-PC", *args, "--through", "python3", "/t/inside.py", "line", FAR, "7000")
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
    start("--on", "FAR-PC", "--through", "python3", "/t/inside.py", "line", FAR, "7000")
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
    address = docker("inspect", "-f", "{{range .NetworkSettings.Networks}}{{.IPAddress}}{{end}}", FAR).strip()
    sh(HOME, f"echo '{address} {FAR}' >> /etc/hosts; echo nameserver 127.0.0.1 > /etc/resolv.conf")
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
    true("the end says so", "Everything that the agent started on FAR-PC has stopped." in leave())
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
        true("asked by hand on the wire", '"EPERM"' in sh(HOME, f"python3 /t/inside.py raw {FAR} 7000 look {text}"))
    true("nothing was written", "looked" not in sh(FAR, "ls /root"))
    leave()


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


CASES = [the_first_start_is_slow, first_screen, nobody_is_asked, a_only_the_far_machine_changes, a_large_file_costs_only_what_is_shown,
         b_nothing_of_home_is_there, e_no_tool_shows_home, the_end_is_told, c_the_time_ends, f_looking_is_only_looking, d_the_network_is_cut, nobody_was_asked]


def prepare(folder):
    shutil.copy(BIN / "zack", folder / "zack")
    shutil.copy(HERE / "inside.py", folder)
    docker("build", "-q", "-t", "zack-hands-test", "-", give=IMAGE)
    docker("network", "create", RUN)
    for name in (HOME, FAR):
        docker("run", "-d", "--init", "--name", name, "--hostname", name, "--network", RUN, "-e", "LANG=C.UTF-8", "-v", f"{folder}:/t:ro",
               "zack-hands-test", "sleep", "infinity")
        sh(name, "ln -s /t/zack /usr/local/bin/zack")
    put(FAR, "/root/same.txt", "from far\n")
    put(FAR, "/root/far-only.txt", "x\n")
    sh(FAR, f"echo {DOT} | base64 -d > /root/dot.png")
    put(HOME, "/root/same.txt", "from home\n")
    put(HOME, "/root/private/HOMEFILE.txt", MARKS["HOMEFILE"])
    put(HOME, "/root/.agents/skills/one/SKILL.md", f"---\nname: one\ndescription: A skill.\n---\n{MARKS['SKILL']}\n")
    docker("exec", "-d", FAR, "python3", "/t/inside.py", "far", "7000")
    docker("exec", "-d", HOME, "python3", "/t/inside.py", "model", "7001", "/tmp/model.log")


def sign_in():
    models = {"providers": {"fake": {"baseUrl": "http://127.0.0.1:7001/v1", "apiKey": MARKS["KEY"], "api": "openai-completions",
                                     "models": [{"id": "m", "contextWindow": 200000}]}}}
    put(HOME, f"{ROOT}/home/models.json", json.dumps(models))
    put(HOME, f"{ROOT}/home/auth.json", json.dumps({"other": {"type": "api_key", "key": MARKS["KEY"]}}))


def main():
    if sys.argv[1:] not in ([], ["--keep"]):
        sys.exit(__doc__)
    folder = pathlib.Path(tempfile.mkdtemp(prefix="zack-hands-test-"))
    folder.chmod(0o755)
    try:
        prepare(folder)
        for case in CASES:
            print(case.__name__, flush=True)
            case()
            if case is first_screen:
                sign_in()
        print("All of it holds.")
    except Wrong as wrong:
        print(f"WRONG {wrong}")
        sys.exit(1)
    finally:
        if "--keep" not in sys.argv:
            docker("rm", "-f", HOME, FAR, check=False)
            docker("network", "rm", RUN, check=False)
            shutil.rmtree(folder)


main()

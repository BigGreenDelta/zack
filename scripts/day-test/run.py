#!/usr/bin/env python3
"""The day on which nobody has to look: an agent asks through Zack, a person answers, and exactly
the session that asked goes on, once.

    DATABASE_URL=postgres://... run.py [--keep] [CASE...]

Real server, real Postgres, real `zack`, real Claude Code, Codex and OpenCode in homes of their own.
Only the model is a script (model.py). Needs target/debug, the clients in PATH and a loopback database
of its own, because it migrates that. There is no default. A client that is missing fails its cases, except with DAY_TEST_SKIP=codex,opencode.
"""
import argparse, base64, contextlib, fcntl, json, os, pathlib, pty, random, re, select, shutil, signal, socket, struct, subprocess, sys
import tempfile, termios, threading, time, urllib.parse, http.client, uuid

HERE = pathlib.Path(__file__).resolve().parent
REPO = HERE.parent.parent
BIN = pathlib.Path(os.environ.get("ZACK_BIN_DIR", REPO / "target/debug")).resolve()
WAIT = float(os.environ.get("DAY_TEST_WAIT", "90"))
OFFLINE = {"HTTPS_PROXY": "http://127.0.0.1:9", "HTTP_PROXY": "http://127.0.0.1:9", "NO_PROXY": "127.0.0.1,localhost"}
KEY = "sk-ant-mock-000000000000000000000000"
CASES = {}


def case(needs):
    def add(work):
        CASES[work.__name__] = (needs, work)
        return work
    return add


class Wrong(Exception):
    pass


def until(what, look, seconds=None):
    end = time.monotonic() + (seconds or WAIT)
    while True:
        found = look()
        if found:
            return found
        if time.monotonic() > end:
            raise Wrong(f"never came: {what}")
        time.sleep(0.25)


def lines(path):
    with contextlib.suppress(FileNotFoundError):
        return [json.loads(l) for l in path.read_text().splitlines() if l.endswith("}")]
    return []


class Terminal:
    """A client in a terminal of its own. `close` is what closing the window does."""

    def __init__(self, day, name, command, env, cwd):
        self.log = day.dir / f"{name}.screen"
        self.pid, self.fd = pty.fork()
        if self.pid == 0:
            os.chdir(cwd)
            os.execvpe(command[0], command, env)
        fcntl.ioctl(self.fd, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 140, 0, 0))
        self.over = False
        day.open.append(self)
        threading.Thread(target=self.pump, daemon=True).start()

    def pump(self):
        with open(self.log, "ab", 0) as out:
            while not self.over:
                if not select.select([self.fd], [], [], 0.2)[0]:
                    continue
                try:
                    got = os.read(self.fd, 65536)
                except OSError:
                    return
                out.write(got)
                # Where is the cursor, and what are you?
                if b"\x1b[6n" in got:
                    os.write(self.fd, b"\x1b[1;1R")
                if b"\x1b[c" in got:
                    os.write(self.fd, b"\x1b[?1;2c")

    def text(self):
        raw = self.log.read_bytes().decode("utf8", "ignore")
        return re.sub(r"\x1b\[[0-9;?>=]*[a-zA-Z]|\x1b\][^\x07]*\x07", " ", raw)

    def child(self, word):
        """Whether a program below this one was started with that argument."""
        below = {self.pid}
        for _ in range(4):
            for entry in pathlib.Path("/proc").glob("[0-9]*"):
                with contextlib.suppress(OSError, IndexError):
                    if int((entry / "stat").read_text().rsplit(")", 1)[1].split()[1]) in below:
                        below.add(int(entry.name))
                        if word.encode() in (entry / "cmdline").read_bytes().split(b"\0"):
                            return True
        return False

    def say(self, text):
        os.write(self.fd, text.encode())
        time.sleep(1)
        os.write(self.fd, b"\r")

    def close(self):
        if self.over:
            return
        self.over = True
        with contextlib.suppress(ProcessLookupError):
            os.killpg(self.pid, signal.SIGHUP)
        end = time.monotonic() + 10
        while time.monotonic() < end:
            with contextlib.suppress(ChildProcessError):
                if os.waitpid(self.pid, os.WNOHANG)[0] == 0:
                    time.sleep(0.1)
                    continue
            break
        else:
            os.killpg(self.pid, signal.SIGKILL)
            os.waitpid(self.pid, 0)
        os.close(self.fd)


class Machine:
    """One home with one connection, one listener and its clients."""

    def __init__(self, day, who):
        self.day, self.who = day, who
        self.agent = day.env["agents"][f"agent-{who}"]
        self.home = pathlib.Path(self.agent["home"])
        self.work = pathlib.Path(self.agent["workdir"])
        self.codex_home = day.dir / f"codex-{who}"
        self.listener = None
        self.path = f"{day.tools}:{os.environ['PATH']}"
        # What a service manager hands on: next to nothing. The clients read the rest from their files.
        self.env = {"PATH": self.path, "HOME": str(self.home), "LANG": "C.UTF-8", "TERM": "xterm-256color",
                    "ZACK_HOME": self.agent["zack_home"], **OFFLINE}
        self.zack = {"command": str(BIN / "zack"), "args": ["mcp"], "env": {"ZACK_HOME": self.agent["zack_home"]}}
        self.claude_files()
        self.codex_files()
        self.opencode_files()

    def claude_files(self):
        known = {"hasTrustDialogAccepted": True, "hasCompletedProjectOnboarding": True}
        state = {"hasCompletedOnboarding": True, "theme": "dark", "projects": {str(self.work): known},
                 "customApiKeyResponses": {"approved": [KEY[-20:]], "rejected": []}, "mcpServers": {"zack": self.zack}}
        (self.home / ".claude.json").write_text(json.dumps(state))
        (self.home / ".claude").mkdir(exist_ok=True)
        (self.home / ".claude/settings.json").write_text(json.dumps({
            "permissions": {"allow": ["mcp__zack"], "defaultMode": "default"},
            "env": {"ANTHROPIC_BASE_URL": self.day.model, "ENABLE_TOOL_SEARCH": "false", "ANTHROPIC_API_KEY": KEY, "DISABLE_AUTOUPDATER": "1",
                    "DISABLE_TELEMETRY": "1", "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", **OFFLINE}}))

    def codex_files(self):
        self.codex_home.mkdir(exist_ok=True)
        (self.codex_home / "config.toml").write_text(f'''model = "gpt-5.5"
model_provider = "mock"
approval_policy = "never"
sandbox_mode = "read-only"
[model_providers.mock]
name = "mock"
base_url = "{self.day.model}/v1"
wire_api = "responses"
[projects."{self.work}"]
trust_level = "trusted"
[tui]
screen_reader_detection_done = true
[mcp_servers.zack]
command = "{BIN / 'zack'}"
args = ["mcp"]
env = {{ ZACK_HOME = "{self.agent['zack_home']}" }}
default_tools_approval_mode = "approve"
[notice.model_migrations]
"gpt-5.5" = "gpt-6-sol"
''')

    def opencode_files(self):
        folder = self.home / ".config/opencode"
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "opencode.json").write_text(json.dumps({
            "$schema": "https://opencode.ai/config.json", "model": "fixture/local",
            "provider": {"fixture": {"npm": "@ai-sdk/anthropic", "name": "fixture",
                                     "options": {"baseURL": f"{self.day.model}/v1", "apiKey": "local"},
                                     "models": {"local": {"name": "local"}}}},
            "mcp": {"zack": {"type": "local", "command": [self.zack["command"], "mcp"], "enabled": True,
                             "environment": self.zack["env"]}}}))

    # -- The listener --
    def listen(self):
        log = open(self.day.dir / f"listener-{self.who}.log", "ab")
        self.listener = subprocess.Popen([str(BIN / "zack"), "daemon", "--foreground"], env=self.env, cwd=self.home,
                                         stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
        until("the listener", lambda: self.status().get("online"))

    def status(self):
        path = pathlib.Path(self.agent["zack_home"]) / f"daemon-{self.agent['profile_id']}.sock"
        with contextlib.suppress(OSError, ValueError), socket.socket(socket.AF_UNIX) as line:
            line.settimeout(5)
            line.connect(str(path))
            line.sendall(b'{"type":"status"}\n')
            return json.loads(line.makefile().readline())
        return {}

    def kill(self):
        """As the power supply would do it."""
        self.listener.kill()
        self.listener.wait()

    # -- Clients --
    def claude(self, name, words, *args):
        window = Terminal(self.day, name, ["claude", *args], self.env, self.work)
        # Claude Code takes words before its tools are there.
        until("the tools of Claude Code", lambda: window.child("mcp"))
        time.sleep(3)
        window.say(words)
        return window

    def codex(self, name, *args):
        return Terminal(self.day, name, ["codex", *args], {**self.env, "CODEX_HOME": str(self.codex_home)}, self.work)

    def run(self, *command, **env):
        done = subprocess.run(command, env={**self.env, **env}, cwd=self.work, stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, timeout=WAIT)
        if done.returncode:
            raise Wrong(f"{command[0]} ended with {done.returncode}: {(done.stdout + done.stderr)[-800:]}")
        return done.stdout


class Server:
    """An OpenCode server that somebody started for themselves, without the background service."""

    def __init__(self, day, agent, **env):
        with socket.socket() as free:
            free.bind(("127.0.0.1", 0))
            port = str(free.getsockname()[1])
        self.agent, self.url, self.password = agent, f"http://127.0.0.1:{port}", uuid.uuid4().hex
        log = open(day.dir / f"opencode-{port}.log", "ab")
        self.process = subprocess.Popen(["opencode", "serve", "--hostname", "127.0.0.1", "--port", port],
                                        env={**agent.env, **env, "OPENCODE_PASSWORD": self.password}, cwd=agent.work,
                                        stdin=subprocess.DEVNULL, stdout=log, stderr=log, start_new_session=True)
        day.open.append(self)

        def up():
            with contextlib.suppress(OSError):
                socket.create_connection(("127.0.0.1", int(port)), 1).close()
                return True

        until("the OpenCode server", up)

    def say(self, words, session=None):
        """This session, or a new one, is told this. Returns its id."""
        call = lambda path, body: self.agent.run("opencode", "--server", self.url, "api", "POST", path, "--data",
                                                 json.dumps(body), OPENCODE_PASSWORD=self.password)
        new = {"location": {"directory": str(self.agent.work)}}
        session = session or json.loads(call("/api/session", new))["data"]["id"]
        call(f"/api/session/{session}/prompt", {"text": words})
        return session

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            self.process.wait(10)


def schema():
    """Migrates an empty database, as the first start of a server does."""
    url = os.environ["DATABASE_URL"]
    env = {"PATH": "/usr/bin:/bin", "NO_COLOR": "1", "DATABASE_URL": url, "MIGRATIONS_DIR": str(REPO / "migrations"),
           "ZACK_WORKSPACE_ID": str(uuid.uuid4()), "ZACK_DEV_MODE": "1", "ZACK_BIND_ADDR": "127.0.0.1:0"}
    server = subprocess.Popen([str(BIN / "zack-server")], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    out = []
    timer = threading.Timer(60, server.kill)
    timer.start()
    for line in server.stdout:
        out.append(line)
        if "listening" in line:
            break
    timer.cancel()
    server.terminate()
    server.wait()
    return "".join(out)


class Day:
    def __init__(self, folder):
        self.dir, self.open = folder, []

    def start(self):
        folder = self.dir
        self.log = folder / "model.jsonl"
        port = folder / "model.port"
        self.lab = None
        self.fake = subprocess.Popen([sys.executable, "-I", str(HERE / "model.py"), str(self.log), str(port)],
                                     start_new_session=True)
        until("the model", lambda: port.exists() and port.read_text().strip())
        self.model = f"http://127.0.0.1:{port.read_text().strip()}"
        # The clients by their plain names and nothing else, as in a normal PATH.
        self.tools = folder / "bin"
        self.tools.mkdir()
        self.missing = set()
        for name in ("claude", "codex", "opencode"):
            found = os.environ.get(f"DAY_TEST_{name.upper()}") or shutil.which(name)
            if found:
                (self.tools / name).symlink_to(os.path.realpath(found))
            else:
                self.missing.add(name)
        said = schema()
        lab = folder / "lab"
        started = subprocess.run([str(REPO / "scripts/lab-env.sh"), "start", str(lab)], stdout=subprocess.DEVNULL)
        if started.returncode:
            raise Wrong(f"The server did not start:\n{said[-2000:]}")
        self.lab = lab
        self.env = json.loads((self.lab / "env.json").read_text())
        self.cookie = json.loads((self.lab / ".operator/state.json").read_text())["cookie"]
        self.a, self.b = Machine(self, "a"), Machine(self, "b")

    def close(self):
        for terminal in self.open:
            with contextlib.suppress(Exception):
                terminal.close()
        # Everything that a client left behind has one of our homes in its environment.
        for entry in pathlib.Path("/proc").iterdir():
            if entry.name.isdigit() and int(entry.name) != os.getpid():
                with contextlib.suppress(OSError):
                    if f"={self.dir}/".encode() in (entry / "environ").read_bytes():
                        os.kill(int(entry.name), signal.SIGTERM)
        self.fake.kill()
        if self.lab:
            subprocess.run([str(REPO / "scripts/lab-env.sh"), "stop", str(self.lab)], check=False)

    # -- The owner, in the browser --
    def http(self, method, path, body=None):
        origin = urllib.parse.urlsplit(self.env["origin"])
        link = http.client.HTTPConnection(origin.hostname, origin.port, timeout=40)
        # As the app of this version does it. Whoever does not say so gets only what 0.1.0 knew: calls.rs, ADDITIONS.
        headers = {"Origin": self.env["origin"], "Cookie": self.cookie, "Content-Type": "application/json",
                   "Idempotency-Key": f"owner-{uuid.uuid4()}", "X-Zack-Knows": "key-call,2026-12"}
        link.request(method, path, None if body is None else json.dumps(body), headers)
        reply = link.getresponse()
        data = json.loads(reply.read())
        if reply.status not in (200, 202):
            raise Wrong(f"{path}: HTTP {reply.status} {data}")
        return data

    def browser(self, method, path, fields=None):
        """A page as the owner sees it, or a form that they send."""
        origin = urllib.parse.urlsplit(self.env["origin"])
        link = http.client.HTTPConnection(origin.hostname, origin.port, timeout=40)
        headers = {"Origin": self.env["origin"], "Sec-Fetch-Site": "same-origin", "Cookie": self.cookie,
                   "Content-Type": "application/x-www-form-urlencoded"}
        link.request(method, path, fields and urllib.parse.urlencode(fields), headers)
        reply = link.getresponse()
        page = reply.read().decode()
        if reply.status not in (200, 303):
            raise Wrong(f"{path}: HTTP {reply.status}")
        return page

    def owner(self, op, data):
        return self.http("POST", f"/api/v1/op/{op}", data)["data"]

    def request(self, id):
        return (self.owner("request.list", {"id": id})["items"] or [None])[0]

    def answer(self, id, text="Yes"):
        now = self.request(id)
        self.owner("request.answer", {"id": id, "expected": now["rev"], "reply": {"type": "answer", "text": text}})

    def receipt(self, id):
        """What the card in the app shows, read the way the app reads it."""
        cursor = None
        while True:
            page = self.http("GET", "/api/v1/sync?since=0&limit=500" + (f"&cursor={cursor}" if cursor else ""))
            for row in page["objects"]:
                if row["kind"] == "agent_session":
                    for receipt in row["data"].get("receipts", []):
                        if receipt["request"] == id:
                            return {**receipt, "actor": row["data"]["actor"], "session": row["data"]}
            if not page["more"]:
                return None
            cursor = urllib.parse.quote(page["cursor"])

    # -- What the model saw --
    def wakes(self, id):
        """Turns that began with the line for this request, by session."""
        return [l for l in lines(self.log) if l["call"] and l["call"].get("op") == "request.list"
                and l["call"]["input"].get("id") == id]

    def ask(self, id=None, to=None, key=None):
        """The words that make the model ask the owner."""
        id = id or str(uuid.uuid4())
        soon = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 7200))
        owner = self.owner("directory", {"actor": self.a.agent["actor"]})["items"][0]["owner"]
        call = {"name": "zack_write", "arguments": {
            "op": "request.ask", "idempotency_key": key or f"ask-{uuid.uuid4()}",
            "input": {"id": id, "to": to or owner, "question": "Publish the price page?", "options": ["Yes", "No"],
                      "deadline": soon}}}
        return id, "DO " + json.dumps(call)

    def asked(self, id):
        return until("the question", lambda: self.request(id))

    def once(self, id, state, client):
        """Exactly one turn, and the card tells what happened."""
        until("the wake-up", lambda: self.wakes(id))
        until("the word that it works again", lambda: (self.receipt(id) or {}).get("working_at"))
        # A second one would come within the time the listener needs to look again.
        time.sleep(6)
        count = len(self.wakes(id))
        if count != 1:
            raise Wrong(f"{count} turns for one answer")
        card = self.receipt(id)
        if (card["state"], card["client"]) != (state, client):
            raise Wrong(f"the card says {card['state']} in {card['client']}, expected {state} in {client}")
        return card

    def never(self, id, seconds=12):
        time.sleep(seconds)
        if self.wakes(id):
            raise Wrong("a session was woken that nobody may wake")


@case("claude")
def claude_idle(day):
    """The window is open and quiet."""
    id, words = day.ask()
    day.a.claude("claude-idle", words)
    day.asked(id)
    time.sleep(3)
    day.answer(id)
    day.once(id, "delivered", "claude")


@case("claude")
def claude_busy(day):
    """The answer comes while the session works on something else."""
    id, words = day.ask()
    window = day.a.claude("claude-busy", words)
    day.asked(id)
    time.sleep(3)
    window.say("THINK 12")
    time.sleep(3)
    day.answer(id)
    day.once(id, "delivered", "claude")


@case("claude")
def claude_asks_in_its_window(day):
    """A permission that Claude Code asks for in its window is a card, as long as it stands there."""
    call = {"name": "Bash", "arguments": {"command": "touch /tmp/never", "description": "Touch a file"}}
    window = day.a.claude("claude-window", "DO " + json.dumps(call))

    def card():
        cards = day.owner("inbox.list", {})["items"]
        return next((c for c in cards if "needs a permission" in json.dumps(c)), None)

    found = until("the card", card)
    if "Nothing can be approved here." not in json.dumps(found):
        raise Wrong(f"the card says something else: {found}")
    with contextlib.suppress(Wrong):
        day.answer(found["id"])
        raise SystemError("a notice took an answer")
    os.write(window.fd, b"\x1b")
    until("the end of the card", lambda: not card())


@case("claude")
def claude_closed(day):
    """The window was closed long before the answer."""
    id, words = day.ask()
    window = day.a.claude("claude-closed", words)
    day.asked(id)
    time.sleep(3)
    window.close()
    time.sleep(2)
    day.answer(id)
    day.once(id, "resumed", "claude")


@contextlib.contextmanager
def rewritten(path, change):
    """Another content for a while."""
    old = path.read_text()
    path.write_text(change(old))
    try:
        yield
    finally:
        path.write_text(old)


def limits(day, client, loose, strict, start):
    """A session that may not write a file still may not after the wake, whatever the settings beside it allow. The same
    session without those limits can, so that the test proves something. `start` runs one to its end."""
    with loose:
        for name, args in (("free", None), ("strict", strict)):
            mark, before = day.dir / f"{client}-{name}.touched", len(lines(day.log))
            mark.unlink(missing_ok=True)
            id, words = day.ask()
            start(id, name, words, args)
            day.asked(id)
            day.answer(id, f"THEN touch {mark}")
            day.once(id, "resumed", client)
            if mark.exists() != (name == "free"):
                raise Wrong(f"the {name} session {'wrote' if mark.exists() else 'could not write'} a file")
    # What the strict session heard about its try.
    said = lines(day.log)[before:]
    tried = next((n for n, l in enumerate(said) if l["call"] and str(mark) in json.dumps(l["call"])), None)
    if tried is None:
        return ""  # Its tool was not even there.
    return next((l["heard"] for l in said[tried + 1:] if l["heard"]), "")


@case("claude")
def claude_keeps_its_limits(day):
    settings = day.a.home / ".claude/settings.json"
    free = lambda old: json.dumps({**json.loads(old), "skipDangerousModePermissionPrompt": True, "permissions": {
        "allow": ["mcp__zack"], "defaultMode": "bypassPermissions"}})

    def start(id, name, words, args):
        window = day.a.claude(f"limits-{name}", words, *(args or []))
        day.asked(id)
        time.sleep(3)
        window.close()
        time.sleep(2)

    limits(day, "claude", rewritten(settings, free), ["--permission-mode", "manual"], start)
    # The mode allows everything, and the tool is off.
    limits(day, "claude", rewritten(settings, free), ["--disallowedTools", "Bash"], start)


@case("claude")
def claude_unknown_limits(day):
    """Rules that changed since, or that Zack does not know: nobody is started, and the card says so."""
    rules = day.dir / "rules.json"
    rules.write_text(json.dumps({"permissions": {"deny": ["Bash"]}}))
    id, words = day.ask()
    window = day.a.claude("unknown-limits", words, "--settings", str(rules))
    day.asked(id)
    time.sleep(3)
    window.close()
    rules.write_text("{}")
    day.answer(id)
    until("the card", lambda: (day.receipt(id) or {}).get("state") == "open_session")
    day.never(id)
    # The person opens it, and the answer is there.
    session = next(l["session"] for l in lines(day.log) if id in l["said"])
    window = Terminal(day, "unknown-opened", ["claude", "--resume", session], day.a.env, day.a.work)
    until("the word that it works again", lambda: (day.receipt(id) or {}).get("working_at"))


@case("claude")
def many_answers(day):
    """Eight answers are one start, and the session reads all of them with one command."""
    asked = [day.ask() for _ in range(8)]
    window = day.a.claude("many", asked[0][1])
    day.asked(asked[0][0])
    for id, words in asked[1:]:
        window.say(words)
        day.asked(id)
    time.sleep(3)
    window.close()
    time.sleep(2)
    for id, _ in asked:
        day.answer(id)
    for id, _ in asked:
        until("the word that it works again", lambda: (day.receipt(id) or {}).get("working_at"))


@case("claude")
def asked_again_by_another(day):
    """A second session sends the same question under the same key. The first one still gets the answer, and only once."""
    id, words = day.ask(key=f"same-{uuid.uuid4()}")
    first = day.a.claude("again-first", words)
    day.asked(id)
    second = day.a.claude("again-second", words)
    time.sleep(6)
    first.close()
    time.sleep(2)
    day.answer(id)
    day.once(id, "resumed", "claude")
    third = day.a.claude("again-third", words)
    time.sleep(6)
    third.close()
    second.close()
    time.sleep(8)
    if len(day.wakes(id)) != 1:
        raise Wrong("whoever asked again was started too")


@case("claude")
def claude_withdrawn(day):
    """The owner takes the question back. There is no answer, so nobody goes on."""
    id, words = day.ask()
    window = day.a.claude("claude-withdrawn", words)
    day.asked(id)
    time.sleep(3)
    window.close()
    time.sleep(2)
    day.owner("request.stop", {"id": id, "expected": day.request(id)["rev"], "reason": "Not needed any more"})
    day.never(id)
    if day.receipt(id):
        raise Wrong("the card says something about a session that got no answer")


@case("claude")
def two_sessions(day):
    """Two sessions of one connection. One is closed, and only that one asked."""
    other = day.a.claude("two-other", "Hello")
    id, words = day.ask()
    window = day.a.claude("two-asker", words)
    day.asked(id)
    time.sleep(3)
    window.close()
    time.sleep(2)
    day.answer(id)
    day.once(id, "resumed", "claude")
    if id in other.text():
        raise Wrong("the other window got the answer")


@case("claude")
def after_clear(day):
    """After /clear the window shows another session. The one that asked is closed."""
    id, words = day.ask()
    window = day.a.claude("clear", words)
    day.asked(id)
    time.sleep(3)
    window.say("/clear")
    time.sleep(3)
    window.say("Hello")
    time.sleep(3)
    day.answer(id)
    day.once(id, "resumed", "claude")


@case("claude")
def listener_killed(day):
    """The listener dies on the way, wherever that is. Nothing is lost, and nothing happens twice."""
    seed = os.environ.get("ZACK_SEED") or str(os.getpid())
    print(f"      ZACK_SEED={seed}", flush=True)
    dice = random.Random(seed)
    for delay in (dice.uniform(0.2, 1.4), dice.uniform(1.4, 2.2), dice.uniform(2.2, 5)):
        id, words = day.ask()
        window = day.a.claude(f"killed-{delay:.2f}", words)
        day.asked(id)
        time.sleep(3)
        window.close()
        time.sleep(1)
        day.answer(id)
        time.sleep(delay)
        day.a.kill()
        time.sleep(1)
        day.a.listen()
        day.once(id, "resumed", "claude")


def says_what_it_does(day, agent, start, read, seen, shell):
    """The person sees the step, the program and the issue of a real session, and never what stands behind them."""
    (agent.work / "src").mkdir(exist_ok=True)
    (agent.work / "src/auth.rs").write_text("one\n")
    fields = {"title": "Sign in", "assignee": agent.agent["actor"]}
    issue = day.owner("issue.create", {"id": str(uuid.uuid4()), "mode": "commit", "fields": fields})["value"]
    issue = day.owner("issue.transition", {"id": issue["id"], "expected": issue["rev"], "status": "todo"})
    heard = []

    def line(verb, object):
        def look():
            now = day.http("GET", "/api/v1/now")["sessions"]
            heard.append(json.dumps(now))
            mine = [s for s in now if s["actor"] == agent.agent["actor"]]
            return next((s for s in mine if s["doing"] == {"verb": verb, "object": object}), None)
        return look

    take = {"op": "issue.transition", "idempotency_key": f"take-{uuid.uuid4()}",
            "input": {"id": issue["id"], "expected": issue["rev"], "status": "in_progress"}}
    window = start("DO " + json.dumps({"name": "zack_write", "arguments": take}))
    until("the issue at work", lambda: day.owner("issue.get", {"ref": f"issue:{issue['id']}"})["status"] == "in_progress")
    time.sleep(3)
    window.say("DO " + json.dumps(read))
    first = until("the first step", line(*seen))
    if first["issue"] != issue["id"]:
        raise Wrong(f"it is on {first['issue']}")
    time.sleep(3)
    # Longer than two looks are apart.
    window.say("DO " + json.dumps(shell("TOKEN=hunter2 curl -s -H 'Authorization: Bearer sk-hunter2' http://127.0.0.1:1/; sleep 8")))
    last = until("the program", line("run", "curl"))
    until("the end of the turn", lambda: any(s["session"] == last["session"] and s["state"] == "idle"
                                             for s in day.http("GET", "/api/v1/now")["sessions"]))
    told = "\n".join(heard)
    if "hunter2" in told or "Bearer" in told or str(agent.work) in told:
        raise Wrong(f"it says too much: {told[-600:]}")
    if f"/issues/{issue['id']}" not in day.browser("GET", "/now"):
        raise Wrong("the page does not say it")


@case("claude")
def claude_says_what_it_does(day):
    says_what_it_does(day, day.a, lambda words: day.a.claude("claude-does", words, "--allowedTools", "Read,Bash,mcp__zack"),
                      {"name": "Read", "arguments": {"file_path": f"{day.a.work}/src/auth.rs"}}, ("read", "src/auth.rs"),
                      lambda command: {"name": "Bash", "arguments": {"command": command, "description": "Call"}})


@case("codex")
def codex_says_what_it_does(day):
    # The terminal leaves a background process of Codex there, and other cases need a computer without one.
    says_what_it_does(day, day.a, lambda words: day.a.codex("codex-does", words),
                      {"name": "exec_command", "arguments": {"cmd": "cat src/auth.rs"}}, ("run", "cat"),
                      lambda command: {"name": "exec_command", "arguments": {"cmd": command}})


@case("opencode")
def opencode_says_what_it_does(day):
    """Its own server says it, also that it waits for a permission. That it only does while nobody decided."""
    config = day.b.home / ".config/opencode/opencode.json"
    config.write_text(json.dumps({**json.loads(config.read_text()), "permission": {"edit": "ask"}}))
    server = Server(day, day.b)

    class Window:
        def __init__(self, words):
            self.session = server.say(words)

        def say(self, words):
            server.say(words, self.session)

    windows = []
    says_what_it_does(day, day.b, lambda words: windows.append(Window(words)) or windows[0],
                      {"name": "read", "arguments": {"path": "src/auth.rs"}}, ("read", "src/auth.rs"),
                      lambda command: {"name": "shell", "arguments": {"command": command}})
    windows[0].say("DO " + json.dumps({"name": "write", "arguments": {"path": "src/new.rs", "content": "hunter2"}}))
    mine = lambda: next(s for s in day.http("GET", "/api/v1/now")["sessions"] if s["actor"] == day.b.agent["actor"])
    until("the permission", lambda: mine()["state"] == "waiting_for_human"
          and mine()["doing"] == {"verb": "edit", "object": "src/new.rs"})


@case("codex")
def codex_with_daemon(day):
    """The Codex terminal uses its own background process."""
    id, words = day.ask()
    day.a.codex("codex-daemon", words)
    day.asked(id)
    time.sleep(3)
    day.answer(id)
    day.once(id, "delivered", "codex")


@case("codex")
def codex_without_daemon(day):
    id, words = day.ask()
    day.b.run("codex", "exec", "--skip-git-repo-check", words, CODEX_HOME=str(day.b.codex_home))
    day.asked(id)
    day.answer(id)
    day.once(id, "resumed", "codex")


@case("codex")
def codex_keeps_its_limits(day):
    free = lambda old: old.replace('sandbox_mode = "read-only"', 'sandbox_mode = "danger-full-access"')
    start = lambda id, name, words, args: day.b.run("codex", "exec", "--skip-git-repo-check", *(args or []), words,
                                                CODEX_HOME=str(day.b.codex_home))
    heard = limits(day, "codex", rewritten(day.b.codex_home / "config.toml", free), ["--sandbox", "read-only"], start)
    # A sandbox that does not start writes nothing either, and that proves nothing.
    if "bwrap:" in heard:
        raise Wrong(f"sandbox did not start: {heard}")
    if "Read-only file system" not in heard:
        raise Wrong(f"nobody refused the write: {heard}")


@case("codex")
def codex_unknown_limits(day):
    """Codex notes its sandbox and nothing else. Whoever switched off a tool gets a card, on both ways, and no file."""
    home = day.b.codex_home
    (home / "strict.config.toml").write_text("[features]\nshell_tool = false\n")
    free = lambda old: old.replace('sandbox_mode = "read-only"', 'sandbox_mode = "danger-full-access"')
    ways = {"disable": ["--disable", "shell_tool"], "config": ["-c", "features.shell_tool=false"], "profile": ["-p", "strict"]}
    codex = lambda *words: day.b.run("codex", *words, CODEX_HOME=str(home))
    asked = []

    def ask(name, args):
        id, words = day.ask()
        codex("exec", "--skip-git-repo-check", *args, words)
        day.asked(id)
        asked.append((id, day.dir / f"codex-{name}.touched"))

    with rewritten(home / "config.toml", free):
        for name, args in ways.items():
            ask(name, args)
        for id, mark in asked:
            day.answer(id, f"THEN touch {mark}")
        # The background process would take the next ones over, with its own settings.
        codex("app-server", "daemon", "start")
        try:
            for name, args in ways.items():
                ask(f"queue-{name}", args)
            for id, mark in asked[len(ways):]:
                day.answer(id, f"THEN touch {mark}")
            for id, _ in asked:
                until("the card", lambda: (day.receipt(id) or {}).get("state") == "open_session")
            day.never(asked[-1][0])
        finally:
            codex("app-server", "daemon", "stop")
    for id, mark in asked:
        if day.wakes(id) or mark.exists():
            raise Wrong(f"{mark.stem} was started without its limits")
        if (day.receipt(id) or {}).get("why") != "settings":
            raise Wrong(f"the card does not say why: {day.receipt(id)}")


@case("opencode")
def opencode_keeps_its_limits(day):
    config = day.b.home / ".config/opencode/opencode.json"
    strict = day.dir / "strict-opencode.json"
    rules = {"*": "deny", "zack*": "allow", "execute": "allow"}
    strict.write_text(json.dumps({**json.loads(config.read_text()), "permission": rules}))

    def start(id, name, words, args):
        server = Server(day, day.b, **(args or {}))
        server.say(words)
        day.asked(id)
        time.sleep(3)
        server.close()
        time.sleep(2)

    limits(day, "opencode", contextlib.nullcontext(), {"OPENCODE_CONFIG": str(strict)}, start)


@case("opencode")
def opencode_own_server(day):
    """The session is in a server of its own, with its own port and password."""
    id, words = day.ask()
    Server(day, day.b).say(words)
    day.asked(id)
    time.sleep(3)
    day.answer(id)
    day.once(id, "delivered", "opencode")


@case("opencode")
def opencode_stopped(day):
    """That server ended long before the answer, and there is no background service."""
    id, words = day.ask()
    server = Server(day, day.b)
    server.say(words)
    day.asked(id)
    time.sleep(3)
    server.close()
    time.sleep(2)
    day.answer(id)
    day.once(id, "resumed", "opencode")
    if day.b.run("opencode", "service", "status").strip() != "stopped":
        raise Wrong("Zack started a background service that nobody asked for")


@case("opencode")
def opencode(day):
    """OpenCode's own server holds the session."""
    # The usual port can belong to somebody else on this computer.
    with socket.socket() as free:
        free.bind(("127.0.0.1", 0))
        port = free.getsockname()[1]
    day.a.run("opencode", "service", "set", "port", str(port))
    day.a.run("opencode", "service", "start")
    session = json.loads(day.a.run("opencode", "api", "POST", "/api/session", "--data", "{}"))
    session = (session.get("data") or session)["id"]
    id, words = day.ask()
    body = json.dumps({"text": words})
    day.a.run("opencode", "api", "POST", f"/api/session/{session}/prompt", "--data", body)
    day.asked(id)
    time.sleep(3)
    day.answer(id)
    day.once(id, "delivered", "opencode")


class Shop:
    """A repository on the first computer whose issues start by themselves."""

    def __init__(self, day):
        self.day, self.machine, self.agent = day, day.a, day.a.agent["actor"]
        name = f"till-{uuid.uuid4().hex[:8]}"
        self.repo = day.dir.resolve() / name
        self.repo.mkdir()
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Agent")
        self.git("config", "user.email", "agent@example.test")
        self.git("commit", "-q", "--allow-empty", "-m", "Begin")
        self.project = str(uuid.uuid4())
        day.owner("project.save", {"id": self.project, "expected": "0", "name": name, "slug": name, "tier": "firma",
                                   "health": "unknown", "archived": False})
        self.allow(name)

    def allow(self, project, *client):
        """The words of the command, then the click of the person."""
        said = self.zack("on", "--project", project, *client)
        link = urllib.parse.urlsplit(re.search(r"http\S+", said)[0])
        self.fields = dict(urllib.parse.parse_qsl(link.query))
        if self.fields["folder"] != str(self.repo):
            raise Wrong(f"the page shows {self.fields['folder']}")
        self.path = f"{link.path}?{link.query}"
        self.press("allow")

    def git(self, *args):
        done = subprocess.run(["git", "-C", str(self.repo), *args], capture_output=True, text=True)
        if done.returncode:
            raise Wrong(f"git {args[0]}: {done.stderr}")
        return done.stdout.strip()

    def zack(self, *args):
        done = subprocess.run([str(BIN / "zack"), "runner", *args], env={**self.machine.env, "CODEX_HOME": str(self.machine.codex_home)}, cwd=self.repo, stdin=subprocess.DEVNULL,
                              capture_output=True, text=True, timeout=WAIT)
        if done.returncode:
            raise Wrong(f"zack runner {args[0]}: {done.stderr}")
        return done.stdout

    def press(self, action, *only):
        page = self.day.browser("GET", self.path)
        token = re.search(r'name="csrf" value="([^"]+)"', page)[1]
        self.day.browser("POST", "/runner", {"csrf": token, "action": action,
                                                  **{k: v for k, v in self.fields.items() if not only or k in only}})

    def issue(self, steps):
        """What a person does: write it down, assign it, move it to Todo. `steps` gets its number and folder."""
        id = str(uuid.uuid4())
        fields = {"title": "Round up", "project": self.project, "assignee": self.agent}
        new = self.day.owner("issue.create", {"id": id, "mode": "commit", "fields": fields})["value"]
        return self.give(id, steps(new["number"], self.repo.with_name(f"{self.repo.name}.zack") / f"z-{new['number']}"))

    def give(self, id, steps):
        body = "STEPS " + base64.b64encode(json.dumps(steps).encode()).decode() + " END"
        now = self.get(id)
        self.day.owner("issue.update", {"id": id, "expected": now["rev"], "patch": {"body": body}})
        return self.move(id, "todo")

    def get(self, id):
        return self.day.owner("issue.get", {"ref": f"issue:{id}"})

    def move(self, id, status):
        return self.day.owner("issue.transition", {"id": id, "expected": self.get(id)["rev"], "status": status})

    def sessions(self, number):
        """The sessions that were started for this issue, in order."""
        begun = [l["session"] for l in lines(self.day.log) if f"gave you issue Z-{number} (" in l["said"]]
        return list(dict.fromkeys(begun))

    def clients(self, number):
        """The clients that run for this issue now."""
        found = []
        for entry in pathlib.Path("/proc").glob("[0-9]*"):
            with contextlib.suppress(OSError):
                words = (entry / "cmdline").read_bytes()
                if b"--session-id" in words and f"gave you issue Z-{number} (".encode() in words:
                    found.append(int(entry.name))
        return found

    def commit(self, folder, name):
        return [{"name": "Write", "arguments": {"file_path": f"{folder}/{name}", "content": "9.99\n"}},
                {"name": "Bash", "arguments": {"command": f"git add {name}", "description": "Stage"}},
                {"name": "Bash", "arguments": {"command": f"git commit -m {name}", "description": "Commit"}}]

    def hand_in(self, number):
        """The revision is that after the claim: created, described, given, claimed."""
        proof = {"note": "The commit is on the branch", "source_ref": f"project:{self.project}"}
        return self.zack_step("issue.transition", {"expected": "4", "status": "in_review", "evidence": proof})

    def asks(self, ask):
        """A question on the only issue of this project."""
        data = json.loads(self.day.ask(ask)[1][3:])["arguments"]["input"]
        only, = self.day.owner("issue.list", {"filter": {"project": self.project}})["items"]
        return self.zack_step("request.ask", {**data, "issue": only["id"]})

    def zack_step(self, op, data):
        return {"name": "zack_write", "arguments": {"op": op, "idempotency_key": f"step-{uuid.uuid4()}", "input": data}}


@case("claude")
def runner_works(day):
    """Given, started, asked, answered, handed in, sent back. One session for each time a person said go."""
    shop, ask = Shop(day), str(uuid.uuid4())

    def steps(number, folder):
        return [shop.zack_step("request.ask", {**json.loads(day.ask(ask)[1][3:])["arguments"]["input"], "issue": None}), None,
                *shop.commit(folder, "price"), shop.hand_in(number)]

    def filled(number, folder):
        found = steps(number, folder)
        for step in filter(None, found):
            data = step["arguments"].get("input")
            if data and "issue" in data:
                data["issue"] = found_id()
            elif data:
                data["id"] = found_id()
        return found

    def found_id():
        return next(i["id"] for i in day.owner("issue.list", {"filter": {"project": shop.project}})["items"])

    issue = shop.issue(filled)
    id, number = issue["id"], issue["number"]
    day.asked(ask)
    until("the end of the turn", lambda: not shop.clients(number))
    if shop.get(id)["status"] != "in_progress":
        raise Wrong("it is not in progress while it waits")
    day.answer(ask)
    until("the result", lambda: shop.get(id)["status"] == "in_review")
    cards = [c for c in day.owner("inbox.list", {})["items"] if c["kind"] == "review" and c["id"] == id]
    if len(cards) != 1:
        raise Wrong(f"{len(cards)} result cards")
    folder = shop.repo.with_name(f"{shop.repo.name}.zack") / f"z-{number}"
    until("the end of the worktree", lambda: not folder.exists())
    if shop.git("show", f"zack/z-{number}:price") != "9.99" or shop.git("status", "--porcelain"):
        raise Wrong("the commit is not on the branch, or the person's folder changed")
    if len(shop.sessions(number)) != 1 or len(day.wakes(ask)) != 1:
        raise Wrong(f"sessions {shop.sessions(number)}, wake-ups {len(day.wakes(ask))}")

    # Sent back: the next one finds the commit of the first.
    shop.give(id, [{"name": "Bash", "arguments": {"command": "git log --oneline", "description": "Look"}}])
    until("a card that it ended without a result", lambda: "ended without handing in" in json.dumps(day.owner("inbox.list", {})))
    time.sleep(8)
    if len(shop.sessions(number)) != 2 or shop.get(id)["status"] != "in_progress":
        raise Wrong(f"it did not start exactly once more: {shop.sessions(number)}")
    if not (folder / "price").exists():
        raise Wrong("the earlier commit is not there")


@case("claude")
def runner_stops(day):
    """A person takes the issue back, or stops the computer. The client ends and nothing starts again."""
    shop = Shop(day)
    think = lambda number, folder: [{"think": 120}]
    first = shop.issue(think)
    until("the first client", lambda: shop.sessions(first["number"]))
    second = shop.issue(think)
    time.sleep(8)
    if shop.sessions(second["number"]):
        raise Wrong("two at a time")
    shop.move(first["id"], "backlog")
    until("the end of the first", lambda: not shop.clients(first["number"]))
    until("the second client", lambda: shop.sessions(second["number"]))
    shop.zack("stop")
    if shop.clients(second["number"]):
        raise Wrong("it still runs after zack runner stop")
    third = shop.issue(think)
    time.sleep(8)
    if shop.sessions(third["number"]) or "Off" not in shop.zack("status"):
        raise Wrong("this computer is not off")
    # The switch of the page, and the project's own.
    shop.press("on")
    until("the third client", lambda: shop.sessions(third["number"]))
    shop.press("off")
    until("the end of the third", lambda: not shop.clients(third["number"]))


@case("claude")
def runner_stops_early(day):
    """Stopped while git still fetches. The client never starts, and what a client left behind ends with it."""
    shop = Shop(day)
    slow, asks = shop.repo.with_name(f"{shop.repo.name}-fetch"), [str(uuid.uuid4()) for _ in range(2)]
    marks = [shop.repo.with_name(f"{shop.repo.name}-left-{n}") for n in (1, 2, 3)]
    leaves = [{"name": "Bash", "arguments": {"command": f"(trap '' TERM; while sleep 1; do date +%s%N > {mark}; done) >/dev/null 2>&1 & echo ok",
                                             "description": "Serve"}} for mark in marks]
    # The runner itself allows no more than a commit.
    settings = day.a.home / ".claude/settings.json"
    with rewritten(settings, lambda old: old.replace('"mcp__zack"', '"mcp__zack", "Bash"')):
        # One in its first turn, and one each time an answer has started it again.
        first = shop.issue(lambda number, folder: [leaves[0], shop.asks(asks[0]), None, leaves[1], shop.asks(asks[1]), None,
                                                   leaves[2], {"think": 120}])
        for ask in asks:
            day.asked(ask)
            time.sleep(3)
            day.answer(ask)
        until("what all three turns left", lambda: all(mark.exists() for mark in marks))
    shop.move(first["id"], "backlog")
    time.sleep(12)
    then = [mark.read_text() for mark in marks]
    time.sleep(3)
    if [mark.read_text() for mark in marks] != then:
        raise Wrong("what the client started still runs")

    shop.git("config", "remote.origin.url", "ssh://nowhere.invalid/till")
    shop.git("config", "core.sshCommand", f"sh -c 'touch {slow}; sleep 6; exit 1' #")
    second = shop.issue(lambda number, folder: [{"think": 120}])
    until("the fetch", slow.exists)
    shop.zack("stop")
    time.sleep(8)
    if shop.sessions(second["number"]) or shop.clients(second["number"]):
        raise Wrong("it started after zack runner stop")
    until("the card", lambda: f"Z-{second['number']}: It was stopped" in json.dumps(day.owner("inbox.list", {})))


@case("claude")
def runner_killed(day):
    """The listener dies on the way, wherever that is. Nothing starts twice, and nobody waits for nothing."""
    seed = os.environ.get("ZACK_SEED") or str(os.getpid())
    print(f"      ZACK_SEED={seed}", flush=True)
    dice, shop = random.Random(seed), Shop(day)
    for low, high in ((0, 0.3), (0.3, 0.8), (0.8, 2), (2, 5)):
        ids = {}

        def steps(number, folder):
            ids["id"] = next(i["id"] for i in day.owner("issue.list", {"filter": {"project": shop.project}})["items"] if i["number"] == number)
            last = shop.hand_in(number)
            last["arguments"]["input"]["id"] = ids["id"]
            return [*shop.commit(folder, f"price-{number}"), last]

        issue = shop.issue(steps)
        time.sleep(dice.uniform(low, high))
        day.a.kill()
        time.sleep(1)
        day.a.listen()
        said = lambda: f"Z-{issue['number']}: It ended without handing in" in json.dumps(day.owner("inbox.list", {}))
        until("a result or a card", lambda: shop.get(issue["id"])["status"] == "in_review" or said())
        time.sleep(6)
        if len(shop.sessions(issue["number"])) > 1:
            raise Wrong(f"started twice: {shop.sessions(issue['number'])}")
    shop.zack("stop")


class Side(Shop):
    """The same project on one of two computers, each with a clone of its own."""

    def __init__(self, day, machine, project, origin, name, client="claude"):
        self.day, self.machine, self.agent, self.project, self.name = day, machine, machine.agent["actor"], project, name
        self.repo = origin.with_name(f"{name}-{machine.who}")
        subprocess.run(["git", "clone", "-q", str(origin), str(self.repo)], check=True)
        self.git("config", "user.name", "Agent")
        self.git("config", "user.email", "agent@example.test")
        self.allow(name, "--client", client)

    def folder(self, number):
        """The newest one. Work that comes back never goes into a folder that holds something else."""
        folders = self.repo.with_name(f"{self.repo.name}.zack")
        more = [int(one.name.rpartition("-")[2]) for one in folders.glob(f"z-{number}-*")]
        return folders / (f"z-{number}-{max(more)}" if more else f"z-{number}")

    def works(self, number, told=False):
        """The mark of the client that this computer has at work for the issue now. `told`: and the server knows that."""
        with contextlib.suppress(OSError, ValueError):
            run = json.loads((pathlib.Path(self.machine.agent["zack_home"]) / "runner/run.json").read_text())
            return run["number"] == number and run["client"] and (run["told"] or not told) and run["mark"]


class Relay:
    """An issue that goes from one computer to the other."""

    def __init__(self, day, first="claude", second="claude", steps=None):
        """`steps` says what the first client does, once both sides and the number are known."""
        self.day = day
        name = f"relay-{uuid.uuid4().hex[:8]}"
        self.origin = day.dir.resolve() / name
        project = str(uuid.uuid4())
        day.owner("project.save", {"id": project, "expected": "0", "name": name, "slug": name, "tier": "firma",
                                   "health": "unknown", "archived": False})
        subprocess.run(["git", "init", "-q", "--bare", "-b", "main", str(self.origin)], check=True)
        seed = self.origin.with_name(f"{name}-seed")
        subprocess.run(["git", "clone", "-q", str(self.origin), str(seed)], check=True, stderr=subprocess.DEVNULL)
        (seed / "price").write_text("1.00\n")
        (seed / "old").write_text("x\n")
        for words in ("add .", "-c user.name=A -c user.email=a@example.test commit -q -m Begin", "push -q origin HEAD:main"):
            subprocess.run(["git", "-C", str(seed), *words.split()], check=True)
        self.a = Side(day, day.a, project, self.origin, name, first)
        self.b = Side(day, day.b, project, self.origin, name, second)
        issue = self.a.issue(lambda number, folder: steps(self, number) if steps else [{"think": 300}])
        self.id, self.number = issue["id"], issue["number"]
        self.begins(self.a)

    def begins(self, side, seconds=None):
        return until(f"the client on {side.machine.who}", lambda: side.works(self.number, True), seconds)

    def pick(self, side):
        """All that a person does."""
        self.day.owner("issue.update", {"id": self.id, "expected": self.a.get(self.id)["rev"], "patch": {"assignee": side.agent}})

    def files(self, side, folder=None):
        folder = folder or side.folder(self.number)
        found = (p for p in folder.rglob("*") if p.is_file() and ".git" not in p.relative_to(folder).parts)
        return {str(p.relative_to(folder)): p.read_bytes() for p in found}

    def notes(self):
        return [n["body"] for n in self.a.get(self.id)["comments"]["items"]]

    def says(self, words, count):
        """The newest line about where the work comes from. It is there once the client is at work."""
        until(f"line {count} on the issue", lambda: len(self.notes()) >= count)
        if len(self.notes()) != count or words not in self.notes()[-1]:
            raise Wrong(f"the issue says {self.notes()}, and not {words!r} as number {count}")

    def talks(self, clients):
        """What each client did so far can be read by whoever goes on, whatever wrote it down."""
        if "The conversation goes along: " not in self.notes()[-1]:
            raise Wrong(f"the issue does not say that the conversation went along: {self.notes()[-1]}")
        said = self.day.owner("talk.read", {"issue": self.id})
        words = [step["text"] for step in said["steps"] if step["kind"] == "agent"]
        if len(words) < len(clients) or any("Zack: " in text for text in words):
            raise Wrong(f"{clients} said {said}")

    def came(self, side):
        """The new folder stands exactly on a commit that went through the remote."""
        head = subprocess.run(["git", "-C", str(side.folder(self.number)), "rev-parse", "HEAD"],
                              check=True, capture_output=True, text=True).stdout.strip()
        there = subprocess.run(["git", "-C", str(self.origin), "for-each-ref", "--format=%(refname)", f"--points-at={head}",
                                "refs/heads/zack"], check=True, capture_output=True, text=True).stdout
        if not there.strip():
            raise Wrong(f"{side.machine.who} works on {head}, and nobody handed that over")

    def once(self, side):
        """Its client is the only one for this issue, and stays the only one."""
        mark = self.begins(side)
        time.sleep(7)
        other = self.b if side is self.a else self.a
        if side.works(self.number) != mark or other.works(self.number):
            raise Wrong("another client started, or the old one goes on")

    def close(self):
        self.a.move(self.id, "done")
        until("the end", lambda: not self.a.works(self.number) and not self.b.works(self.number))
        for side in (self.a, self.b):
            side.press("off")


def relays(day, clients):
    """Each one hands over to the next in this list, always on the other computer."""
    relay = Relay(day, *clients[:2])
    here, there = relay.a, relay.b
    for n, client in enumerate(clients[1:], 1):
        there.allow(there.name, "--client", client)
        time.sleep(3)
        folder = here.folder(relay.number)
        (folder / f"new {n}.bin").write_bytes(os.urandom(3000))
        (folder / "price").write_text(f"{n}.99\r\n")
        (folder / "old").unlink(missing_ok=True)
        dirty, stand = relay.files(here), relay.a.get(relay.id).get("stand")
        relay.pick(there)
        relay.begins(there)
        if relay.files(there) != dirty or relay.files(here, folder) != dirty:
            raise Wrong(f"hop {n} to {client}: the files are not the same")
        relay.came(there)
        now = relay.a.get(relay.id).get("stand")
        if not now or not now["open"].startswith("Mind the cents") or stand and now["open"] == stand["open"]:
            raise Wrong(f"hop {n}: {clients[n - 1]} wrote no Stand")
        relay.says("with the files of the handover at", n)
        relay.talks(clients[:n])
        relay.once(there)
        here, there = there, here
    relay.close()


@case("claude")
def handover_claude(day):
    relays(day, ["claude", "claude", "codex", "claude"])


@case("codex")
def handover_codex(day):
    relays(day, ["codex", "codex", "opencode", "codex"])


@case("opencode")
def handover_opencode(day):
    relays(day, ["opencode", "opencode", "claude", "opencode"])


@case("claude")
def handover_goes_wrong(day):
    """No way to the remote, the power fails after the push, a second pick, and a computer that may not start."""
    relay = Relay(day)
    cards = lambda: json.dumps(day.owner("inbox.list", {}))
    # The files cannot go. The work goes on with the notes, and the person reads where the files are.
    relay.a.git("remote", "set-url", "origin", str(relay.origin) + "-gone")
    old = relay.a.folder(relay.number)
    (old / "new").write_text("x")
    relay.pick(relay.b)
    relay.once(relay.b)
    relay.says("from the notes only, no files", 1)
    if str(old) not in cards():
        raise Wrong("nobody says that the files stayed")
    if (relay.b.folder(relay.number) / "new").exists() or not (old / "new").exists():
        raise Wrong("the files are not where the card says")
    relay.close()

    relay = Relay(day)
    old = relay.a.folder(relay.number)
    (old / "new").write_text("x")
    relay.pick(relay.b)
    branch = relay.origin / f"refs/heads/zack/z-{relay.number}"
    until("the push", branch.exists)
    day.a.kill()
    time.sleep(1)
    day.a.listen()
    relay.once(relay.b)
    if relay.files(relay.b) != relay.files(relay.a, old):
        raise Wrong("the files are not the same after a crash")
    # Back, and once more, before the first one is through.
    for side in (relay.a, relay.b, relay.a):
        relay.pick(side)
        time.sleep(1)
    relay.once(relay.a)
    if relay.files(relay.a) != relay.files(relay.b):
        raise Wrong("the files are not the same after three picks")
    # Without the consent of the person nothing starts there.
    relay.b.press("off", "connection")
    relay.pick(relay.b)
    until("the end of the first", lambda: relay.a.get(relay.id)["status"] == "todo")
    time.sleep(8)
    if relay.b.works(relay.number) or relay.a.works(relay.number):
        raise Wrong("it started on a computer that is off")
    relay.b.press("on", "connection")
    relay.once(relay.b)
    # One that ended without handing in still gives its files away.
    folder = relay.b.folder(relay.number)
    (folder / "late").write_text("x")
    relay.b.press("off", "project")
    until("the end of the client", lambda: not relay.b.works(relay.number))
    relay.b.press("on", "project")
    relay.pick(relay.a)
    relay.once(relay.a)
    if relay.files(relay.a) != relay.files(relay.b, folder) or not (relay.a.folder(relay.number) / "late").exists():
        raise Wrong("the files of a stopped client stayed behind")
    relay.close()


@case("claude")
def handover_by_its_own_wish(day):
    """An agent asks to give its work away. It goes on with it until its person says yes, and then it goes like after a pick."""
    card = str(uuid.uuid4())

    def asks(relay, number):
        issue, = [i["id"] for i in day.owner("issue.list", {"filter": {"project": relay.a.project}})["items"] if i["number"] == number]
        soon = time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(time.time() + 7200))
        return [relay.a.zack_step("request.handoff", {
            "id": card, "issue": issue, "gives_issue": True, "target": relay.b.agent, "domain": "code", "need": "Go on",
            "reason": "Nothing left here", "success": "It is handed in", "form": "text", "deadline": soon}), {"think": 300}]

    relay = Relay(day, steps=asks)
    old = relay.a.folder(relay.number)
    until("the card", lambda: (day.request(card) or {}).get("state") == "pending_release")
    (old / "new").write_text("x")
    relay.once(relay.a)
    if relay.a.get(relay.id)["assignee"] != relay.a.agent or (relay.origin / f"refs/heads/zack/z-{relay.number}").exists():
        raise Wrong("it went away before anybody said yes")
    day.owner("request.answer", {"id": card, "expected": day.request(card)["rev"], "reply": {"type": "approve"}})
    relay.once(relay.b)
    if relay.files(relay.b) != relay.files(relay.a, old):
        raise Wrong("the files are not the same")
    relay.came(relay.b)
    relay.close()


@case("claude")
def handover_keeps_what_is_there(day):
    """Whoever gets work back finds the own folder as it was, and the work in a new one. A person can have it too."""
    relay = Relay(day)
    first = relay.a.folder(relay.number)
    (first / "price").write_text("2.00\n")
    relay.pick(relay.b)
    relay.once(relay.b)
    # Somebody goes on in the old folder, and so does the other agent in the new one.
    (first / "price").write_text("mine\n")
    (first / "own").write_text("mine\n")
    mine = relay.files(relay.a, first)
    (relay.b.folder(relay.number) / "price").write_text("3.00\n")
    relay.pick(relay.a)
    relay.once(relay.a)
    second = relay.a.folder(relay.number)
    if second == first or relay.files(relay.a, first) != mine:
        raise Wrong(f"the folder with work of its own is not as it was: {first}")
    if (second / "price").read_text() != "3.00\n" or (second / "own").exists():
        raise Wrong("the work did not come back as it was")
    relay.came(relay.a)
    # To a person. Nothing starts, the files are on the remote, and the issue has a Stand of this hour.
    (second / "last").write_text("x")
    stand = relay.a.get(relay.id).get("stand")
    owner = day.owner("directory", {"actor": day.a.agent["actor"]})["items"][0]["owner"]
    day.owner("issue.update", {"id": relay.id, "expected": relay.a.get(relay.id)["rev"],
                               "patch": {"assignee": owner}})
    until("the end of the client", lambda: not relay.a.works(relay.number))
    until("the Stand", lambda: relay.a.get(relay.id).get("stand") != stand)
    pushed = lambda: subprocess.run(["git", "-C", str(relay.origin), "log", "--all", "--format=%h", "--", "last"],
                                    capture_output=True, text=True).stdout.strip()
    until("the files on the remote", pushed)
    time.sleep(6)
    if relay.a.works(relay.number) or relay.b.works(relay.number):
        raise Wrong("an agent goes on with the work of a person")
    relay.close()


@case("claude")
def handover_from_a_closed_laptop(day):
    """The old computer says nothing any more. When it comes back it hears that the work is elsewhere."""
    relay = Relay(day)
    old = relay.a.folder(relay.number)
    (old / "new").write_text("x")
    clients = relay.a.clients(relay.number)
    day.a.kill()
    time.sleep(5)
    if not set(clients) & set(relay.a.clients(relay.number)):
        raise Wrong("this proves nothing, the old client ended with its listener")
    relay.pick(relay.b)
    # Never both at once, although nobody is left on the old computer who could end it.
    while set(clients) & set(relay.a.clients(relay.number)):
        if relay.b.works(relay.number):
            raise Wrong("two clients are at work on one issue")
        time.sleep(0.5)
    relay.begins(relay.b, 420)
    relay.says("from the notes only, no files", 1)
    day.a.listen()
    relay.once(relay.b)
    if not (old / "new").exists():
        raise Wrong("a file of the old computer is gone")
    relay.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--keep", action="store_true", help="keep the folder with all logs")
    parser.add_argument("cases", nargs="*", metavar="CASE", help=", ".join(CASES))
    options = parser.parse_args()
    if unknown := set(options.cases) - set(CASES):
        parser.error(f"unknown: {', '.join(sorted(unknown))}")
    if not os.environ.get("DATABASE_URL"):
        parser.error("DATABASE_URL must name a database of its own. This migrates it.")
    args = options.cases
    skip = set(filter(None, os.environ.get("DAY_TEST_SKIP", "").split(",")))
    folder = pathlib.Path(tempfile.mkdtemp(prefix="zack-day-"))
    day, failed = None, []
    # Whoever stops this early leaves nothing running either.
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    try:
        day = Day(folder)
        day.start()
        day.a.listen()
        day.b.listen()
        for name, (needs, work) in CASES.items():
            if args and name not in args or needs in skip:
                continue
            began = time.monotonic()
            try:
                if needs in day.missing:
                    raise Wrong(f"{needs} is not installed")
                work(day)
                print(f"pass  {name}  {time.monotonic() - began:.0f} s", flush=True)
            except Exception as why:
                # One broken case must not hide the others.
                failed.append(name)
                print(f"FAIL  {name}  {why if isinstance(why, Wrong) else repr(why)}", flush=True)
            finally:
                for window in day.open:
                    window.close()
                day.open.clear()
    finally:
        if day:
            day.close()
        if failed or options.keep:
            print(f"Everything about it is in {folder}")
        else:
            shutil.rmtree(folder, ignore_errors=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()

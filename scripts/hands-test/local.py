#!/usr/bin/env python3
"""The agent on a real Windows, macOS or Linux: the real `zack`, the real Pi, a scripted model and no account. run.py proves
what stays at home and the way to the other computer. This proves that it starts and works on this system, on this
computer and with its hands on another one, which here is the same one.

    local.py <zack> <empty folder>

Needs github.com for the first start and on Windows the module `winpty` (pywinpty).
"""
import contextlib, json, os, pathlib, re, shutil, socket, subprocess, sys, threading, time

HERE = pathlib.Path(__file__).resolve().parent
ZACK, OUT = (pathlib.Path(a).resolve() for a in sys.argv[1:3])
WINDOWS = os.name == "nt"
# Many a person has a space and an umlaut in their name.
HOME = OUT / "Jörg Test"
WORK, ROOT, LOG = HOME / "my work", HOME / "zack", OUT / "model.jsonl"
ESCAPES = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|[\]_P^].*?(?:\x07|\x1b\\)|[@-Z\\-_=>])", re.S)


class Wrong(Exception):
    pass


class Terminal:
    """A program in a terminal, and all that it ever wrote, without colors and spaces."""

    def __init__(self, *args, more={}):
        env = {k: v for k, v in os.environ.items() if not k.startswith(("ZACK_", "PI_"))}
        env |= {"ZACK_HOME": str(ROOT), "HOME": str(HOME), "USERPROFILE": str(HOME), "TERM": "xterm-256color"} | more
        argv, self.said = [str(ZACK), "agent", *args], ""
        if WINDOWS:
            from winpty import PtyProcess
            self.pty = PtyProcess.spawn(argv, cwd=str(WORK), env=env, dimensions=(40, 120))
            self.read, self.write = lambda: self.pty.read(65536), self.pty.write
        else:
            import fcntl, pty, struct, termios
            self.pid, fd = pty.fork()
            if self.pid == 0:
                fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))
                os.chdir(WORK)
                os.execve(argv[0], argv, env)
            self.read = lambda: os.read(fd, 65536).decode("utf8", "replace")
            self.write = lambda text: os.write(fd, text.encode())
        threading.Thread(target=self.hear, daemon=True).start()

    def hear(self):
        try:
            while text := self.read():
                self.said += text
        except (EOFError, OSError):
            pass

    def shows(self, words):
        return "".join(words.split()) in "".join(ESCAPES.sub("", self.said).split())

    def until(self, what, look, seconds=60):
        end = time.monotonic() + seconds
        while not (found := look()):
            if time.monotonic() > end:
                raise Wrong(f"never came: {what}\n--- all it said ---\n{ESCAPES.sub('', self.said)[-6000:]}")
            time.sleep(0.2)
        return found

    def sees(self, words, seconds=60):
        self.until(words, lambda: self.shows(words), seconds)

    def ended(self):
        """Its exit code, or None while it runs."""
        if WINDOWS:
            return None if self.pty.isalive() else self.pty.exitstatus
        pid, status = os.waitpid(self.pid, os.WNOHANG)
        return os.waitstatus_to_exitcode(status) if pid else None

    def leave(self, code=0):
        self.write("\x04")
        found = self.until("it ends", lambda: (now := self.ended()) is not None and [now])
        if found != [code]:
            raise Wrong(f"it ended with {found}, not {code}\n{ESCAPES.sub('', self.said)[-3000:]}")

    def call(self, tool, **arguments):
        """The model calls this tool. What the tool answered."""
        before = len(log())
        self.write(f"CALL {tool} {json.dumps(arguments)}")
        time.sleep(0.3)
        self.write("\r")
        answers = lambda: [entry["text"] for entry in log()[before:] if entry["role"] == "tool"]
        return self.until(f"{tool} answers", answers)[0]


def log():
    return [json.loads(line) for line in LOG.read_text("utf8").splitlines()] if LOG.exists() else []


def true(what, value):
    if not value:
        raise Wrong(what)


def works(terminal, shell, file):
    """It writes, reads, edits and runs."""
    folder = file.parent
    terminal.call("write", path=str(file), content="Grüße from here\n")
    true("the file is written", file.read_text("utf8") == "Grüße from here\n")
    terminal.call("edit", path=str(file), edits=[{"oldText": "here", "newText": "there"}])
    true("the file is read", "Grüße from there" in terminal.call("read", path=str(file)))
    answer = terminal.call(shell, command="echo $PWD.Path; exit 3" if shell == "powershell" else "pwd; exit 3")
    true(f"a command runs and tells its code: {answer}", "code 3" in answer)
    tools, prompt = log()[-1]["tools"], log()[-1]["prompt"]
    true(f"one shell: {tools}", [tool for tool in tools if tool in ("bash", "powershell")] == [shell])
    true("the model hears of its tools", f"- {shell}: " in prompt and "- read: " in prompt)
    return answer, folder


def first_start():
    terminal = Terminal()
    terminal.sees("Type /login and press Enter", 400)
    terminal.sees("Zack on this computer")
    terminal.leave()


def on_this_computer():
    terminal = Terminal()
    terminal.sees("changes the model")
    answer, folder = works(terminal, "bash", WORK / "file.txt")
    true(f"in the folder of the person: {answer}", folder.name in answer)
    terminal.leave()


def without_bash():
    """A Windows as it comes, without Git."""
    system = pathlib.Path(os.environ["SYSTEMROOT"]) / "System32"
    bare = {"ProgramFiles": str(OUT), "ProgramFiles(x86)": str(OUT), "PATH": str(system / "WindowsPowerShell" / "v1.0")}
    bare = {k: v for k, v in os.environ.items() if k.upper() not in {name.upper() for name in bare}} | bare
    terminal = Terminal(more=bare)
    terminal.sees("run in PowerShell")
    answer, folder = works(terminal, "powershell", WORK / "file.txt")
    true(f"in the folder of the person: {answer}", folder.name in answer)
    terminal.write("!echo by-$(1+1)-hand\r")
    terminal.sees("by-2-hand")
    terminal.leave()


def there():
    """The way of run.py needs a server. Here `ssh` runs on this computer what it should run over there."""
    folder = OUT / "bin"
    folder.mkdir(exist_ok=True)
    line = f'"{sys.executable}" "{HERE / "inside.py"}" ssh "{ZACK}"'
    if WINDOWS:
        (folder / "ssh.cmd").write_text(f"@{line} %*\n")
    else:
        (folder / "ssh").write_text(f'#!/bin/sh\nexec {line} "$@"\n')
        (folder / "ssh").chmod(0o700)
    return {"PATH": f"{folder}{os.pathsep}{os.environ['PATH']}"}


@contextlib.contextmanager
def signed_in():
    """Only somebody with Zack has other computers. Nothing here asks a server."""
    profile = ROOT / "profiles" / "one-01234567"
    profile.mkdir(parents=True)
    (profile / "profile.json").write_text("{}")
    yield
    shutil.rmtree(profile)


def on_another_computer():
    terminal = Terminal("--on", "far-pc", more=there())
    terminal.sees("min left")
    works(terminal, "powershell" if WINDOWS else "bash", HOME / "far.txt")
    terminal.leave()
    terminal.sees("Everything that the agent started on far-pc has stopped.")
    true("the visit left nothing", not any((ROOT / "agent" / "visits").iterdir()))


def only_looking():
    terminal = Terminal("--on", "far-pc", "--look", more=there())
    terminal.sees("only looking")
    true("it reads", "Grüße" in terminal.call("read", path=str(HOME / "far.txt")))
    true("it lists", "far.txt" in terminal.call("ls"))
    true("and nothing else", sorted(log()[-1]["tools"]) == ["ls", "read"] and "- ls: " in log()[-1]["prompt"])
    terminal.leave()


def a_changed_agent_does_not_start():
    with next((ROOT / "agent").glob("pi-*/pi/README.md")).open("a") as readme:
        readme.write("x")
    terminal = Terminal()
    code = terminal.until("it ends", lambda: (now := terminal.ended()) is not None and [now])
    true("it says so", code != [0] and terminal.shows("Somebody changed the agent"))


def main():
    if len(sys.argv) != 3 or any(OUT.iterdir()):
        sys.exit(__doc__)
    # Zack wants no folder that others may write to.
    os.umask(0o077)
    OUT.chmod(0o700)
    WORK.mkdir(parents=True)
    with socket.create_server(("127.0.0.1", 0)) as free:
        port = free.getsockname()[1]
    model = subprocess.Popen([sys.executable, str(HERE / "inside.py"), "model", str(port), str(LOG)])
    try:
        print("first_start", flush=True)
        first_start()
        fake = {"baseUrl": f"http://127.0.0.1:{port}/v1", "apiKey": "x", "api": "openai-completions", "models": [{"id": "m", "contextWindow": 200000}]}
        (ROOT / "agent" / "home" / "models.json").write_text(json.dumps({"providers": {"fake": fake}}))
        for case in [on_this_computer, *([without_bash] if WINDOWS else []), on_another_computer, only_looking, a_changed_agent_does_not_start]:
            print(case.__name__, flush=True)
            with signed_in() if case in (on_another_computer, only_looking) else contextlib.nullcontext():
                case()
        print("All of it holds.")
    except Wrong as wrong:
        print(f"WRONG {wrong}".encode("ascii", "backslashreplace").decode())
        sys.exit(1)
    finally:
        model.kill()


main()

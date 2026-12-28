#!/usr/bin/env python3
"""A customer shows us their screen: a real server and real browsers, and everything that can go wrong.

    DATABASE_URL=postgres://... run.py [--shots DIR] [CASE...]

Needs target/debug (or ZACK_BIN_DIR), `pip install playwright` with its Chromium, or a Chrome of this
machine with HELP_TEST_CHANNEL=chrome. The screen that is shown is a tab with a pattern, so the test
can read on our side whether the picture is right. The cases run side by side, in about a minute.
"""
import argparse, asyncio, base64, contextlib, functools, json, os, pathlib, re, shutil, signal, socket, subprocess, sys, tempfile, time, traceback, urllib.parse, uuid
from playwright.async_api import async_playwright

REPO = pathlib.Path(__file__).resolve().parents[2]
LAB = REPO / "scripts/lab-env.sh"
os.environ["ZACK_REPO"] = str(REPO)
# The lab is a program inside a shell script. Its helpers are wanted here, not its command line.
lab_env = {"__name__": "lab_env"}
exec(compile(LAB.read_text().split("<<'PY'\n", 1)[1].split("\n\ntry:\n    code = main", 1)[0], str(LAB), "exec"), lab_env)
Lab, rows, tables, running = (lab_env[n] for n in ("Lab", "rows", "lab_tables", "running"))

CUSTOMER = "Praxis am Markt"
SCREEN = """<!doctype html><title>Practice software</title><style>
body{margin:0;background:#fff;font:16px/1.5 sans-serif;color:#111}canvas{display:block}table{margin:24px;border-collapse:collapse;width:90%}
td,th{border:1px solid #ccc;padding:8px;text-align:left}h1{margin:24px}</style>
<canvas id=c width=512 height=32></canvas><h1>Appointments, Tuesday</h1><table><tr><th>Time<th>Name<th>Reason<th>Room</tr>
<tr><td>08:00<td>A. Example<td>Blood test, fasting<td>2</tr><tr><td>08:15<td>B. Sample<td>Follow-up after surgery<td>1</tr>
<tr><td>08:30<td>C. Specimen<td>Vaccination, second dose<td>3</tr><tr><td>08:45<td>D. Placeholder<td>Prescription, eleven items<td>1</tr></table>
<script>const show=n=>{const d=c.getContext("2d");for(let i=0;i<16;i++){d.fillStyle=n>>i&1?"#000":"#fff";d.fillRect(i*32,0,32,32)}};show(0xA5C3)</script>"""
READ = """() => { const c = document.querySelector("canvas"); if (c.hidden || c.width < 520) return null;
  const d = c.getContext("2d").getImageData(0, 16, 512, 1).data; let n = 0;
  for (let i = 0; i < 16; i++) if (d[(i * 32 + 16) * 4] < 128) n |= 1 << i; return n }"""
PHONES = {"iphone": "Mozilla/5.0 (iPhone; CPU iPhone OS 26_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Mobile/15E148 Safari/604.1",
          "android": "Mozilla/5.0 (Linux; Android 16; Pixel 10) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Mobile Safari/537.36"}
SAFARI = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15"
CASES, PICTURES = {}, {}


def case(work):
    CASES[work.__name__] = work
    return work


class Wrong(Exception):
    pass


def check(what, fine, detail=""):
    if not fine:
        raise Wrong(f"{what} {detail}")


async def until(what, look, seconds=15):
    end = time.monotonic() + seconds
    while True:
        found = look()
        found = await found if asyncio.iscoroutine(found) else found
        if found:
            return found
        if time.monotonic() > end:
            raise Wrong(f"never came: {what}")
        await asyncio.sleep(0.1)


async def shows(page, view, seconds=15):
    await page.wait_for_selector(f"[data-view={view}]:not([hidden])", timeout=seconds * 1000)


class Line:
    """The network between the customer and the server, which can break without a goodbye."""

    def __init__(self, port):
        self.server, self.there, self.open, self.whole = None, port, [], True

    async def lay(self):
        self.server = await asyncio.start_server(self.carry, "127.0.0.1", 0)
        return self.server.sockets[0].getsockname()[1]

    async def carry(self, read, write):
        if not self.whole:
            return write.transport.abort()
        far_read, far_write = await asyncio.open_connection("127.0.0.1", self.there)
        self.open += [write, far_write]

        async def pump(source, sink):
            with contextlib.suppress(OSError):
                while data := await source.read(65536):
                    sink.write(data)
                    await sink.drain()
            sink.transport.abort()
        await asyncio.gather(pump(read, far_write), pump(far_read, write))

    def cut(self):
        self.whole = False
        for end in self.open:
            end.transport.abort()

    def mend(self):
        self.whole = True


class World:
    """One lab, one browser of ours, and a browser for every customer."""

    def __init__(self, play, lab, shots):
        self.play, self.lab, self.shots, self.browsers = play, lab, shots, []
        self.said = []
        self.origin = lab["origin"]
        self.channel = os.environ.get("HELP_TEST_CHANNEL", "chromium")

    async def browser(self, shares=True):
        args = ["--auto-select-tab-capture-source-by-title=Practice software"] if shares else []
        # What stands in for the choice in the window of the browser. Without it nobody can press "Share".
        mark = f"--help-test={uuid.uuid4()}"
        line = Line(self.lab["port"])
        args += [mark, f"--host-resolver-rules=MAP 127.0.0.1:{self.lab['port']} 127.0.0.1:{await line.lay()}"]
        found = await self.play.chromium.launch(channel=self.channel, args=args)
        found.mark, found.line = mark, line
        self.browsers.append(found)
        return found

    async def ours(self, browser, **options):
        """Our side, signed in like the app opens it."""
        context = await browser.new_context(**{"viewport": {"width": 1280, "height": 800}, **options})
        name, value = self.lab["cookie"].split("=", 1)
        await context.add_cookies([{"name": name, "value": value, "url": self.origin}])
        return context

    async def link(self, context, agents=False, contact=""):
        page = await context.new_page()
        await page.goto(f"{self.origin}/help{contact}")
        field = page.locator("input[name=name]")
        if await field.is_visible():
            await field.fill("Example Software GmbH")
        if agents:
            await page.check("input[name=told]")
        await page.click("button[value=make]")
        await shows(page, "invited")
        return page, await page.inner_text("[data-link]")

    async def customer(self, link, browser=None, language="de-DE", script="", **options):
        browser = browser or await self.browser()
        context = await browser.new_context(locale=language, **{"viewport": {"width": 1100, "height": 760}, "screen": {"width": 1280, "height": 860}, **options})
        # A window of its own, always as large as that of a computer.
        screen = await browser.new_page(viewport={"width": 1280, "height": 800})
        await screen.set_content(SCREEN)
        page = await context.new_page()
        page.on("console", lambda message: self.said.append(message.text))
        page.on("worker", lambda worker: worker.on("console", lambda message: self.said.append(message.text)))
        page.on("requestfailed", lambda request: self.said.append(f"{request.url} {request.failure}"))
        page.on("pageerror", lambda error: self.said.append(str(error)))
        await page.add_init_script(script)
        await page.goto(link)
        return page, screen

    async def both(self, agents=False, **options):
        ours, theirs = await asyncio.gather(self.browser(False), self.browser())
        context = await self.ours(ours)
        look, link = await self.link(context, agents, options.pop("contact", ""))
        page, screen = await self.customer(link, theirs, **options)
        return look, link, page, screen

    async def picture(self, page, name):
        if self.shots:
            await page.bring_to_front()
            await page.wait_for_timeout(300)  # a page that just changed is drawn wrong at twice the size
            await page.screenshot(path=self.shots / f"{name}.png")

    async def failed(self, name):
        """What every page showed, for whoever looks into it."""
        for n, page in enumerate(p for b in self.browsers for c in b.contexts for p in c.pages):
            with contextlib.suppress(Exception):
                await asyncio.wait_for(self.picture(page, f"FAIL-{name}-{n}"), 5)

    def visit(self, page):
        found = rows("SELECT * FROM visits WHERE id=:'id'", id=page.url.rsplit("/", 1)[1])
        return found[0] if found else {}


async def begin(page, minutes=30):
    await page.click(f"[data-minutes='{minutes}']")
    await shows(page, "live")


async def sees(look, value=0xA5C3, seconds=15):
    try:
        await until(f"the picture {value:x}", lambda: look.evaluate(f"(n) => ({READ})() === n", value), seconds)
    except Wrong as why:
        size = await look.evaluate("(({ hidden, width, height }) => ({ hidden, width, height }))(document.querySelector('canvas'))")
        raise Wrong(f"{why} but {await look.evaluate(f'({READ})()')} in {size}") from None


# What a visit is


@case
async def a_visit_from_the_link_to_the_note(world):
    lab = world.lab
    contact = lab_env["new"]()
    lab.owner("contact.save", {"id": contact, "expected": "0", "name": CUSTOMER, "project": lab["project"]})
    look, link, page, screen = await world.both(contact=f"?contact={contact}")
    words = await page.inner_text("main")
    for word in ("möchte Ihren Bildschirm sehen", "Example Software GmbH", urllib.parse.urlsplit(world.origin).netloc, "Dann schließen Sie diese Seite"):
        check("their page says", word in words, word)
    check("nobody asked for an agent", "KI" not in words)
    sizes = []
    look.on("websocket", lambda socket: socket.on("framereceived", lambda data: sizes.append(len(data)) if isinstance(data, bytes) else None))
    await look.reload()
    await begin(page)
    await sees(look)
    row = world.visit(look)
    check("the start is written down", row["contact_id"] == contact and row["ended_at"] is None, row)
    whole = max(sizes)
    sizes.clear()
    await screen.evaluate("show(0x1234)")
    await sees(look, 0x1234)
    check("only what changed is sent", sizes and max(sizes) < whole / 3, f"{sizes} of {whole}")
    # The picture is as sharp as the screen: a page as wide as theirs, not a small copy.
    width, there = await look.evaluate("document.querySelector('canvas').width"), await screen.evaluate("innerWidth * devicePixelRatio")
    check("the real size", width >= there, f"{width} of {there}")
    await page.click("[data-end]")
    await asyncio.gather(shows(page, "ended"), shows(look, "ended"))
    check("our page keeps no picture", await look.evaluate("document.querySelector('canvas').width") == 1)
    row = await until("the end", lambda: (r := world.visit(look))["ended_at"] and r)
    check("who ended it", row["ended_by"] == "customer" and not row["agents"], row)
    note = await until("the note", lambda: rows("SELECT * FROM contact_notes WHERE contact_id=:'id'", id=contact))
    check("the note", "They ended it." in json.dumps(note), note)
    check("the link is used up", (await page.context.request.get(link)).status == 404)


@case
async def only_the_customer_prolongs_it(world):
    look, _, page, _ = await world.both(language="en-US")
    await begin(page)
    check("our page has no such button", await look.locator("button", has_text="onger").count() == 0)
    await until("30 min", lambda: page.inner_text("[data-left]"))
    # Our socket understands one word.
    await look.evaluate("socket.send(JSON.stringify({ say: 'longer' })); socket.send('longer')")
    await asyncio.sleep(1)
    check("still 30", "30" in await look.locator("[data-view=live] [data-left]").inner_text())
    await page.click("[data-longer]")
    await until("60 on their page", lambda: page.evaluate("document.querySelector('[data-left]').textContent.startsWith('60')"))
    await until("60 on ours", lambda: look.evaluate("document.querySelector('[data-view=live] [data-left]').textContent.startsWith('60')"))
    for _ in range(6):
        await page.click("[data-longer]")
        await asyncio.sleep(0.4)
    check("four hours are the most", not await page.is_visible("[data-longer]"))
    await look.click("[data-end]")
    await asyncio.gather(shows(page, "ended"), shows(look, "ended"))
    check("their page says who", "ended it" in await page.inner_text("main"))
    await until("written down", lambda: world.visit(look)["ended_by"] == "helper")


@case
async def closing_the_page_ends_it(world):
    look, _, page, _ = await world.both()
    await begin(page)
    await sees(look)
    await page.close()
    await shows(look, "ended", 5)
    await until("written down", lambda: world.visit(look)["ended_by"] == "customer")
    # The same when they leave the page or load it again.
    look, link, page, _ = await world.both()
    await begin(page)
    await page.reload()
    await shows(look, "ended", 5)


@case
async def the_browser_bar_ends_it_too(world):
    look, _, page, screen = await world.both()
    await begin(page)
    await sees(look)
    await screen.close()  # what "Stop sharing" does to the track
    await asyncio.gather(shows(page, "ended"), shows(look, "ended"))


# What goes wrong


@case
async def a_scanner_and_a_second_browser(world):
    look, link, page, _ = await world.both()
    asked = page.context.request
    for _ in range(5):
        check("a scanner uses nothing up", (await asked.get(link)).status == 200)
        await asked.head(link)
        await asked.post(link, data={"action": "allow"})
    second, _ = await world.customer(link)
    await begin(page)
    await sees(look)
    # The second one had the page open already and presses the button now.
    await second.click("[data-minutes='30']")
    await shows(second, "gone")
    check("the first one is not disturbed", await page.is_visible("[data-view=live]"))
    await page.click("[data-end]")


@case
async def a_guessed_code(world):
    context = await (await world.browser()).new_context(locale="en-US")
    ask = context.request
    pages = [await (await ask.get(f"{world.origin}/{code}")).text() for code in ("BCDF-1234", "bcdf1234", "ZZZZ-0000")]
    check("all the same", len(set(pages)) == 1 and "no longer works" in pages[0], [p[-300:] for p in pages])
    # The socket behind the page says the same. Four hours at once, or somebody else's visit, do not exist either.
    page = await context.new_page()
    await page.goto(f"{world.origin}/BCDF-1234")
    look, link = await world.link(await world.ours(await world.browser(False)))
    code = link.rsplit("/", 1)[1]
    hellos = [{"code": "BCDF-1234", "minutes": 30}, {"code": code, "minutes": 9999}, {"code": code}, {"anything": 1},
              {"visit": look.url.rsplit("/", 1)[1], "token": "x"}]
    answers = await asyncio.to_thread(raw_hellos, world.lab, hellos)
    check("no way in", answers == [{"end": "gone"}] * len(hellos), answers)
    check("the link still works", (await ask.get(link)).status == 200)


def raw_hellos(lab, hellos):
    """What a program says that is no browser: it can send any Origin."""
    answers = []
    for hello in hellos:
        with socket.create_connection(("127.0.0.1", lab["port"]), 10) as line:
            line.sendall(f"GET /api/v1/help/show HTTP/1.1\r\nHost: 127.0.0.1:{lab['port']}\r\nOrigin: {lab['origin']}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\n"
                         "Sec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n".encode())
            read = line.makefile("rb")
            while read.readline() not in (b"\r\n", b""):
                pass
            text = json.dumps(hello).encode()  # shorter than 126 bytes, with a mask of zeros
            line.sendall(bytes([0x81, 0x80 | len(text), 0, 0, 0, 0]) + text)
            head = read.read(2)
            answers.append(json.loads(read.read(head[1])))
    return answers


@case
async def the_line_breaks_and_comes_back(world):
    look, _, page, screen = await world.both()
    await begin(page)
    await sees(look)
    line = page.context.browser.line
    line.cut()
    await page.wait_for_selector("[data-away]:not([hidden])")
    await asyncio.sleep(5)
    check("nobody is told that somebody looks", await page.is_visible("[data-unseen]") and await page.is_hidden("[data-looks]"))
    line.mend()
    await screen.evaluate("show(0x0FF0)")
    await sees(look, 0x0FF0)
    await page.wait_for_selector("[data-away]", state="hidden")
    check("still one visit", world.visit(look)["ended_at"] is None)
    # Not for ever. Both sides end it on their own, although neither hears of the other.
    line.cut()
    await asyncio.gather(shows(page, "ended", 30), shows(look, "ended", 30))
    check("the reason", world.visit(look)["ended_by"] == "lost", world.visit(look))


@case
async def a_browser_without_a_stream_of_pictures(world):
    """Firefox has none, and in Chrome a screen on which nothing moves may give nothing."""
    for script in ("delete window.MediaStreamTrackProcessor",
                   "window.MediaStreamTrackProcessor = class { readable = new ReadableStream() }"):
        look, _, page, screen = await world.both(script=script)
        await begin(page)
        await sees(look)
        await screen.evaluate("show(0x3C5A)")
        if script.startswith("delete"):
            await sees(look, 0x3C5A)
        await page.click("[data-end]")
        await shows(look, "ended")


@case
async def a_laptop_sleeps(world):
    look, _, page, _ = await world.both()
    await begin(page)
    await sees(look)
    pids = family(page.context.browser)
    send_all(pids, signal.SIGSTOP)
    try:
        await shows(look, "ended", 30)
    finally:
        send_all(pids, signal.SIGCONT)
    await shows(page, "ended")
    check("who ended it", world.visit(look)["ended_by"] == "lost")


def send_all(pids, what):
    for pid in pids:
        with contextlib.suppress(ProcessLookupError):
            os.kill(pid, what)


def family(browser):
    """The processes of one browser. Its folder is in the command line of the first one."""
    table = [line.split(None, 2) for line in subprocess.run(["ps", "-eo", "pid,ppid,args"], capture_output=True, text=True).stdout.splitlines()[1:]]
    found = [pid for pid, _, args in table if browser.mark in args and "--type=" not in args]
    for pid in found:
        found += [child for child, parent, _ in table if parent == pid]
    check("the browser is found", found)
    return [int(pid) for pid in found]


@case
async def the_time_runs_out(world):
    look, _, page, _ = await world.both()
    await begin(page)
    await sees(look)
    # Their page ends it on its own, whatever the server says. Its clock is moved to the last second.
    await page.workers[0].evaluate("wall = Date.now() + 1000")
    await until("a minute left", lambda: page.evaluate("document.querySelector('[data-left]').textContent === 'noch 1 Minute'"))
    await asyncio.gather(shows(page, "ended"), shows(look, "ended"))
    check("the reason", "Zeit ist abgelaufen" in await page.inner_text("main"))


def on_the_computer(lab, params):
    """One tool call through `zack mcp`, as a client of the agent starts it."""
    said = [{"id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "help-test", "version": "1"}}},
            {"method": "notifications/initialized"}, {"id": 2, "method": "tools/call", "params": params}]
    child = subprocess.Popen([str(lab_env["BIN"] / "zack"), "mcp", "--profile", lab["agents"]["a"]["profile_id"]], text=True,
                             stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=lab.cli_env("a"), cwd=lab.dir / "work-a")
    try:
        for one in said:
            child.stdin.write(json.dumps({"jsonrpc": "2.0", **one}) + "\n")
        child.stdin.flush()
        for line in child.stdout:
            if (reply := json.loads(line)).get("id") == 2:
                return reply["result"]
    finally:
        child.kill()
        child.wait()
    raise Wrong("zack mcp gave no answer")


@case
async def an_agent_looks_only_when_allowed(world):
    look, link, page, _ = await world.both(agents=True)
    check("it is asked", "geht an einen KI-Anbieter" in await page.inner_text("main"))
    asked = {"name": "zack_read", "arguments": {"op": "help.look", "input": {"visit": look.url.rsplit("/", 1)[1]}}}
    ask = lambda: asyncio.to_thread(world.lab.rpc, "a", "tools/call", asked)
    mine = world.visit
    await begin(page)
    await sees(look)
    reply = (await ask())["result"]
    check("no without a tick", reply["isError"] and len(reply["content"]) == 1, str(reply)[:300])
    await page.check("[data-still]")
    await until("our page shows it", lambda: look.is_visible("[data-agents]"))
    reply = (await ask())["result"]
    check("a picture", not reply["isError"] and [c["type"] for c in reply["content"]] == ["text", "image"], str(reply)[:300])
    picture = reply["content"][1]
    raw = base64.b64decode(picture["data"])
    check("a jpeg", picture["mimeType"] == "image/jpeg" and raw[:3] == b"\xff\xd8\xff" and len(raw) > 8000, len(raw))
    check("the text has no picture", "base64" not in reply["content"][0]["text"], reply["content"][0]["text"][:200])
    if world.shots:
        (world.shots / "agent-sees.jpg").write_bytes(raw)
    check("their page says so", await page.is_visible("[data-looks]"))
    # The MCP server on the computer of the agent gives the same.
    kept = {p for p in pathlib.Path(world.lab.dir).rglob("*")}
    reply = await asyncio.to_thread(on_the_computer, world.lab, asked)
    check("the same picture over stdio", [c["type"] for c in reply["content"]] == ["text", "image"] and reply["content"][1]["mimeType"] == "image/jpeg", str(reply)[:300])
    new = [p for p in pathlib.Path(world.lab.dir).rglob("*") if p not in kept and p.is_file()]
    check("no file for it", not [p for p in new if p.stat().st_size > 4000], new)
    await page.uncheck("[data-still]")
    await until("our page shows that, too", lambda: look.is_hidden("[data-agents]"))
    check("no longer", (await ask())["result"]["isError"])
    await page.click("[data-end]")
    await until("written down", lambda: mine(look)["ended_by"] and mine(look)["agents"])
    check("nothing after the end", (await ask())["result"]["isError"])
    # The picture is nowhere: no table, no file, no log.
    middle = picture["data"][4000:4060]
    ws = world.lab["workspace"]
    for table in tables():
        found = rows(f"SELECT count(*) AS n FROM {table} t WHERE workspace_id=:'ws' AND (strpos(t::text,:'a')>0 OR strpos(t::text,:'b')>0 OR strpos(t::text,'\\xffd8ff')>0)",
                     ws=ws, a=middle, b=raw[3000:3040].hex())
        check("no picture in a table", found[0]["n"] == 0, table)
    for path in pathlib.Path(world.lab.dir).rglob("*"):
        if path.is_file():
            data = path.read_bytes()
            check("no picture in a file", raw[3000:3040] not in data and middle.encode() not in data, path)
    for path in pathlib.Path(f"/proc/{world.lab['pid']}/fd").iterdir():
        try:
            name = os.readlink(path)
        except OSError:
            continue
        check("the server has no file open for it", not name.startswith("/tmp") or str(world.lab.dir) in name, name)


@case
async def not_every_browser_can(world):
    ours, theirs = await asyncio.gather(world.browser(False), world.browser())
    look, link = await world.link(await world.ours(ours))
    for agent, view in [(PHONES["iphone"], "phone"), (PHONES["android"], "phone"), (SAFARI, "browser")]:
        page, _ = await world.customer(link, theirs, user_agent=agent)
        await shows(page, view)
        check("the address to type", re.search(r"\w{4}-\w{4}", await page.inner_text("main")))
        check("no button that cannot work", not await page.locator("button:visible").count())
    await look.context.close()


@case
async def others_do_not_get_in(world):
    look, link, page, _ = await world.both()
    await begin(page)
    id = look.url.rsplit("/", 1)[1]
    profile = world.lab.profile("a")[1]["access_token"]
    stranger = await (await world.browser(False)).new_context()
    check("our page needs a sign-in", "Sign in" in await (await stranger.request.get(look.url)).text())
    bearer = {"Authorization": f"Bearer {profile}", "Connection": "Upgrade", "Upgrade": "websocket", "Origin": world.origin,
              "Sec-WebSocket-Version": "13", "Sec-WebSocket-Key": "dGhlIHNhbXBsZSBub25jZQ=="}
    cookie = {**bearer, "Cookie": world.lab["cookie"], "Origin": "https://elsewhere.example"}
    cookie.pop("Authorization")
    for path, headers, what in [(f"/api/v1/help/{id}/watch", bearer, "an agent does not watch"),
                                (f"/api/v1/help/{id}/watch", cookie, "a foreign page does not watch"),
                                ("/api/v1/help/show", cookie, "a foreign page does not show")]:
        status, _, body = await asyncio.to_thread(world.lab.http, "GET", path, None, headers)
        check(what, status in (401, 403), f"{status} {body[:200]}")
    await page.click("[data-end]")


# This one ends the server, so it runs last and alone.


async def the_server_stops(world):
    look, _, page, _ = await world.both()
    await begin(page)
    await sees(look)
    pid = running(world.lab)
    same = dict(line.split("=", 1) for line in pathlib.Path(f"/proc/{pid}/environ").read_text().split("\0") if line)
    os.kill(pid, signal.SIGTERM)
    began = time.monotonic()
    await shows(page, "ended", 25)
    print(f"     over after {time.monotonic() - began:.1f} s")
    await until("the process is gone", lambda: not running(world.lab))
    check("written down before it left", world.visit(look)["ended_by"] == "server", world.visit(look))
    # After a crash nobody was there to write it down. The next start does.
    lab_env["sql"]("UPDATE visits SET ended_at=NULL,ended_by=NULL WHERE id=:'id';", id=look.url.rsplit("/", 1)[1])
    again = subprocess.Popen([str(lab_env["BIN"] / "zack-server")], env=same, cwd=world.lab.dir, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        await until("a crash is written down, too", lambda: world.visit(look)["ended_by"] == "server")
    finally:
        again.terminate()
        again.wait(15)


async def pictures(world, language, size, name):
    """Every state of both sides, for whoever judges how it looks."""
    options = {"viewport": size, "device_scale_factor": 2, "screen": {"width": 1280, "height": 860}}
    lab = world.lab
    contact = lab_env["new"]()
    await asyncio.to_thread(lab.owner, "contact.save", {"id": contact, "expected": "0", "name": CUSTOMER, "project": lab["project"]})
    ours, theirs = await asyncio.gather(world.browser(False), world.browser())
    context = await world.ours(ours, **options)
    shot = lambda page, state: world.picture(page, f"{state}-{name}-{language[:2]}")
    guest = lambda link, **more: world.customer(link, theirs, language=language, **{**options, **more})
    start = await context.new_page()
    await start.goto(f"{world.origin}/help?contact={contact}")
    await shot(start, "ours-1-start")
    look, link = await world.link(context, True, f"?contact={contact}")
    await shot(look, "ours-2-link")
    for agent, state in [(PHONES["iphone"], "phone"), (SAFARI, "safari")]:
        page, _ = await guest(link, user_agent=agent)
        await shot(page, f"theirs-7-{state}")
    refused = "navigator.mediaDevices.getDisplayMedia = () => Promise.reject(new Error('Permission denied by system'))"
    mac = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36"
    for agent, state in [(mac, "mac-permission"), (mac.replace("Macintosh; Intel Mac OS X 10_15_7", "X11; Linux x86_64"), "nothing-shown")]:
        page, _ = await guest(link, script=refused, user_agent=agent)
        await page.click("[data-minutes='30']")
        await page.wait_for_selector("[data-hint]:not([hidden])")
        await shot(page, f"theirs-2-{state}")
    page, _ = await guest(link, script="navigator.mediaDevices.getDisplayMedia = () => new Promise(() => {})")
    await page.click("[data-minutes='30']")
    await shot(page, "theirs-3-choose")
    late, _ = await guest(link)
    page, screen = await guest(link)
    await shot(page, "theirs-1-ask")
    await page.check("[data-agents]")
    await begin(page, 60)
    await sees(look)
    await page.wait_for_selector("[data-seen]:not([hidden])")
    await shot(page, "theirs-4-seen")
    await shot(look, "ours-3-live")
    await start.reload()
    await shot(start, "ours-1-open-now")
    await asyncio.to_thread(lab.tool, "a", "zack_read", "help.look", {"visit": look.url.rsplit("/", 1)[1]})
    await page.wait_for_selector("[data-looks]:not([hidden])")
    await shot(page, "theirs-4-agent-looks")
    await late.click("[data-minutes='30']")
    await shows(late, "gone")
    await shot(late, "theirs-6-link-used")
    await look.goto("about:blank")
    await page.wait_for_selector("[data-unseen]:not([hidden])")
    await shot(page, "theirs-4-unseen")
    await look.go_back()
    await sees(look)
    page.context.browser.line.cut()
    await page.wait_for_selector("[data-away]:not([hidden])", timeout=10_000)
    await shot(page, "theirs-5-line-broken")
    page.context.browser.line.mend()
    await page.wait_for_selector("[data-away]", state="hidden", timeout=10_000)
    await look.click("[data-end]")
    await asyncio.gather(shows(page, "ended"), shows(look, "ended"))
    await shot(page, "theirs-6-ended")
    await shot(look, "ours-4-ended")
    await until("the record", lambda: world.visit(look)["ended_by"])
    await start.reload()
    await shot(start, "ours-5-before")


for _language in ("de-DE", "en-US"):
    for _name, _size in (("desktop", {"width": 1280, "height": 860}), ("phone", {"width": 390, "height": 844})):
        PICTURES[f"pictures {_name} {_language}"] = functools.partial(pictures, language=_language, size=_size, name=_name)


async def main():
    ask = argparse.ArgumentParser()
    ask.add_argument("--shots", type=pathlib.Path)
    ask.add_argument("cases", nargs="*")
    ask = ask.parse_args()
    if ask.shots:
        ask.shots = ask.shots.resolve()
        ask.shots.mkdir(parents=True, exist_ok=True)
    wanted = {n: w for n, w in {**CASES, **(PICTURES if ask.shots else {})}.items() if not ask.cases or n in ask.cases}
    folder = tempfile.mkdtemp(prefix="zack-help-test-")
    path, failed = f"{folder}/lab", 0
    await asyncio.to_thread(lab_env["start"], path, False)
    try:
        lab = Lab(path)
        async with async_playwright() as play:
            gate = asyncio.Semaphore(int(os.environ.get("HELP_TEST_AT_ONCE", "4")))

            async def one(name, work):
                async with gate:
                    world, began = World(play, lab, ask.shots), time.monotonic()
                    try:
                        await asyncio.wait_for(work(world), 90)
                        print(f"ok   {name} ({time.monotonic() - began:.0f} s)", flush=True)
                        return 0
                    except Exception as why:
                        await world.failed(name)
                        print(f"FAIL {name}: {why!r}\n{traceback.format_exc(limit=-3)}{world.said}", flush=True)
                        return 1
                    finally:
                        for browser in world.browsers:
                            await browser.close()

            failed = sum(await asyncio.gather(*(one(n, w) for n, w in wanted.items())))
            if not ask.cases or "the_server_stops" in ask.cases:
                failed += await one("the_server_stops", the_server_stops)
        if failed:
            print((pathlib.Path(path) / ".operator/server.log").read_text()[-4000:])
    finally:
        lab_env["stop"](path)
        shutil.rmtree(folder)
    return 1 if failed else 0


sys.exit(asyncio.run(main()))

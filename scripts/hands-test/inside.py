"""What runs inside the containers of run.py, and what local.py uses of it.

    inside.py pipe <port> <host> <port>  whatever connects to this port of this machine gets to that one
    inside.py person <log> <link> <code> the first person of a new server: signs in and approves a computer
    inside.py ssh <zack> …               in the place of `ssh`: what it should run over there runs here
    inside.py model <port> <log>         a model that does what the last message says: CALL <tool> <json>
    inside.py names <log>                a resolver that knows no name and writes down who was asked for
    inside.py ask <socket> <json>        one question to `zack agent`, by hand
    inside.py raw <name> <level> <json>  one request to the hands on another computer, by hand
"""
import http.server, json, os, re, socket, struct, subprocess, sys, threading, time, urllib.parse, urllib.request

WHO = "mara@example.test"


def pump(one, other):
    try:
        while data := one.recv(65536):
            other.sendall(data)
        other.shutdown(socket.SHUT_WR)
    except OSError:
        one.close(), other.close()


def pipe(port, host, to):
    server = socket.create_server(("127.0.0.1", int(port)))
    while True:
        line, _ = server.accept()
        try:
            there = socket.create_connection((host, int(to)), 10)
        except OSError:
            line.close()
            continue
        there.settimeout(None)
        for pair in ((line, there), (there, line)):
            threading.Thread(target=pump, args=pair, daemon=True).start()


def person(log, link, code):
    class Stay(urllib.request.HTTPRedirectHandler):
        def redirect_request(self, *_):
            return None

    browser = urllib.request.build_opener(Stay)
    where = urllib.parse.urlsplit(link)
    origin, cookies = f"{where.scheme}://{where.netloc}", []

    def send(path, body=None, kind="application/json"):
        head = {"Origin": origin, "Content-Type": kind, "Cookie": "; ".join(cookies)}
        try:
            with browser.open(urllib.request.Request(origin + path, body and body.encode(), head), timeout=30) as answer:
                cookies.extend(line.split(";")[0] for line in answer.headers.get_all("Set-Cookie", []))
                return answer.read().decode()
        except urllib.error.HTTPError as answer:
            if answer.code != 303:
                sys.exit(f"{path}: {answer.code} {answer.read().decode()}")

    asked = json.loads(send("/api/auth/email", json.dumps({"email": WHO})))
    for _ in range(100):
        if found := re.search(rf"Sign-in code for {re.escape(WHO)}: (\w+)", open(log).read()):
            break
        time.sleep(0.05)
    send("/api/auth/verify", json.dumps({"challenge_id": asked["challenge_id"], "code": found[1]}))
    page = send(where.path)
    csrf = re.search(r'name="csrf" value="([^"]+)"', page)
    send(where.path, urllib.parse.urlencode({"csrf": csrf[1], "action": "approve", "code": code}), "application/x-www-form-urlencoded")


def ssh(zack, *args):
    program, *rest = json.loads(args[-1].removeprefix("zack-words "))
    assert program == "zack" and args[-2] == "--" and any("road to --agent" in arg for arg in args), args
    sys.exit(subprocess.run([zack, *rest], env=os.environ | {"ZACK_ROAD_VISIT": "1"}).returncode)


def model(port, log):
    class Model(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def log_message(self, *_):
            pass

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers["content-length"])))
            last = body["messages"][-1]
            text = last["content"]
            if isinstance(text, list):
                text = "".join(part.get("text", "") for part in text)
            with open(log, "a") as out:
                out.write(json.dumps({"role": last["role"], "text": text, "tools": [t["function"]["name"] for t in body.get("tools", [])],
                                      "prompt": json.dumps(body["messages"][0])}) + "\n")
            delta = {"role": "assistant", "content": "Done."}
            why = "stop"
            if last["role"] == "user" and "CALL " in text:
                name, arguments = text.split("CALL ", 1)[1].split(" ", 1)
                delta = {"role": "assistant", "tool_calls": [{"index": 0, "id": f"call_{len(body['messages'])}", "type": "function",
                                                              "function": {"name": name, "arguments": arguments}}]}
                why = "tool_calls"
            chunk = lambda delta, why: {"id": "1", "object": "chat.completion.chunk", "created": 1, "model": "m",
                                        "choices": [{"index": 0, "delta": delta, "finish_reason": why}]}
            out = "".join(f"data: {json.dumps(c)}\n\n" for c in (chunk(delta, None), chunk({}, why))) + "data: [DONE]\n\n"
            self.send_response(200)
            self.send_header("content-type", "text/event-stream")
            self.send_header("content-length", str(len(out)))
            self.end_headers()
            self.wfile.write(out.encode())

    http.server.ThreadingHTTPServer(("127.0.0.1", int(port)), Model).serve_forever()


def names(log):
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind(("127.0.0.1", 53))
    while True:
        question, who = server.recvfrom(4096)
        at, parts = 12, []
        while question[at]:
            parts.append(question[at + 1:at + 1 + question[at]].decode())
            at += 1 + question[at]
        with open(log, "a") as out:
            out.write(".".join(parts) + "\n")
        # No such name.
        server.sendto(question[:2] + b"\x81\x83" + question[4:6] + b"\0\0\0\0\0\0" + question[12:at + 5], who)


def exactly(read, count):
    data = b""
    while len(data) < count:
        more = read(count - len(data))
        if not more:
            sys.exit("the line closed")
        data += more
    return data


def ask(path, question):
    line = socket.socket(socket.AF_UNIX)
    line.connect(path)
    for letter, data in ((b"q", question.encode()), (b"d", b"")):
        line.sendall(struct.pack(">I", len(data) + 1) + letter + data)
    while True:
        length = struct.unpack(">I", exactly(line.recv, 4))[0]
        letter, data = exactly(line.recv, 1), exactly(line.recv, length - 1)
        print(letter.decode(), data.decode())
        if letter != b"o":
            return


def raw(name, level, request):
    hands = subprocess.Popen(["zack", "on", name, "--", "zack", "hands", level, "60"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
    data, read = request.encode(), hands.stdout.read
    hands.stdin.write(struct.pack(">IBII", len(data) + 9, 1, 7, len(data)) + data)
    while True:
        length = struct.unpack(">I", exactly(read, 4))[0]
        kind, number, size = struct.unpack(">BII", exactly(read, 9))
        rest = exactly(read, length - 9)
        if number == 7:
            print(kind, rest[:size].decode())
            hands.stdin.close()
            hands.wait(10)
            return


if __name__ == "__main__":
    globals()[sys.argv[1]](*sys.argv[2:])

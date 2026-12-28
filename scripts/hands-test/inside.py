"""What runs inside the two containers of run.py.

    inside.py far <port>            hands on this machine for whoever connects, `zack hands` per connection
    inside.py line <host> <port> …  the other end: stdin and stdout
    inside.py model <port> <log>    a model that does what the last message says: CALL <tool> <json>
    inside.py names <log>           a resolver that knows no name and writes down who was asked for
    inside.py ask <socket> <json>   one question to `zack agent`, by hand
    inside.py raw <host> <port> <level> <json>  one request to the hands, by hand
"""
import http.server, json, os, pathlib, socket, struct, subprocess, sys, threading


def pump(read, write, done):
    while data := read():
        write(data)
    done()


def far(port):
    server = socket.create_server(("0.0.0.0", int(port)))
    while True:
        line, _ = server.accept()
        threading.Thread(target=hands, args=(line,), daemon=True).start()


def hands(line):
    with line.makefile("rb") as read:
        level, seconds = read.readline().decode().split()
        # A shorter time for the test of the end. The far machine decides about its own time anyway.
        limit = pathlib.Path("/tmp/limit")
        if limit.exists():
            seconds = limit.read_text().strip()
        child = subprocess.Popen(["zack", "hands", level, seconds], stdin=subprocess.PIPE, stdout=subprocess.PIPE, bufsize=0)
        threading.Thread(target=pump, args=(lambda: read.read1(65536), child.stdin.write, child.stdin.close), daemon=True).start()
        pump(lambda: child.stdout.read(65536), line.sendall, lambda: line.shutdown(socket.SHUT_RDWR))


def connected(host, port, level, seconds):
    line = socket.create_connection((host, int(port)))
    line.sendall(f"{level} {seconds}\n".encode())
    return line


def line(host, port, level, seconds):
    to = connected(host, port, level, seconds)
    out = lambda data: (sys.stdout.buffer.write(data), sys.stdout.buffer.flush())
    threading.Thread(target=pump, args=(lambda: os.read(0, 65536), to.sendall, lambda: to.shutdown(socket.SHUT_WR)), daemon=True).start()
    pump(lambda: to.recv(65536), out, lambda: None)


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


def exactly(line, count):
    data = b""
    while len(data) < count:
        more = line.recv(count - len(data))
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
        length = struct.unpack(">I", exactly(line, 4))[0]
        letter, data = exactly(line, 1), exactly(line, length - 1)
        print(letter.decode(), data.decode())
        if letter != b"o":
            return


def raw(host, port, level, request):
    line = connected(host, port, level, 60)
    data = request.encode()
    line.sendall(struct.pack(">IBII", len(data) + 9, 1, 7, len(data)) + data)
    while True:
        length = struct.unpack(">I", exactly(line, 4))[0]
        kind, number, size = struct.unpack(">BII", exactly(line, 9))
        rest = exactly(line, length - 9)
        if number == 7:
            print(kind, rest[:size].decode())
            return


if __name__ == "__main__":
    globals()[sys.argv[1]](*sys.argv[2:])

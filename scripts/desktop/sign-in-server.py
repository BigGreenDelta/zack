#!/usr/bin/env python3
"""A server that takes a sign-in and never approves it, on this machine only. For capture-macos.sh.

  scripts/desktop/sign-in-server.py <port> <log>

Every request goes into <log> as one line: "asked app", "asked zack-cli", "page". So the log says how
far a sign-in got, and whether a browser opened the page.
"""
import http.server
import json
import sys
import urllib.parse

PORT, LOG = int(sys.argv[1]), sys.argv[2]
ORIGIN = f"http://127.0.0.1:{PORT}"


class Server(http.server.BaseHTTPRequestHandler):
    def answer(self, status, kind, body):
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def json(self, status, value):
        self.answer(status, "application/json", json.dumps(value).encode())

    def do_POST(self):
        form = self.rfile.read(int(self.headers.get("Content-Length", 0))).decode()
        form = dict(urllib.parse.parse_qsl(form))
        if self.path == "/oauth/device/code":
            note(f"asked {form.get('client_id')}")
            self.json(200, {
                "device_code": f"device-{form.get('client_id')}",
                "user_code": "K7Q4-M2XD",
                "verification_uri": f"{ORIGIN}/connect",
                "verification_uri_complete": f"{ORIGIN}/connect/K7Q4-M2XD",
                "expires_in": 600,
                "interval": 5,
                "linked": "with" in form,
            })
        else:
            self.json(400, {"error": "authorization_pending"})

    def do_GET(self):
        if not self.path.startswith("/connect/"):
            return self.json(404, {"error": "not_found"})
        note("page")
        self.answer(200, "text/html", b"<title>Zack sign-in</title><h1>The sign-in page</h1>")

    def log_message(self, *_):
        pass


def note(line):
    with open(LOG, "a", encoding="utf-8") as log:
        print(line, file=log)


http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Server).serve_forever()

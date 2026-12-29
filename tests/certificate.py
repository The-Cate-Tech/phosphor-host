#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
"""Gets real certificates from a practice copy of Let's Encrypt (Pebble), with stand-ins
for deSEC and DuckDNS that follow their published rules.

    python3 tests/certificate.py target/debug/phosphor-hostd FOLDER_WITH_PEBBLE
"""
import atexit, http.client, http.server, json, os, shutil, socket, ssl, subprocess, sys, tempfile, threading, time, urllib.parse, urllib.request

EXE, PEBBLE = sys.argv[1:3]
DIR = tempfile.mkdtemp(prefix="phosphor-host-cert-")
SOCK = DIR + "/admin.sock"
KEY = "desec-key-123"
seen, txt = [], {}


def dns(what, **body):
    urllib.request.urlopen(urllib.request.Request("http://127.0.0.1:8055/" + what, json.dumps(body).encode()), timeout=5)


class Names(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def say(self, code, text):
        self.send_response(code)
        self.send_header("Content-Length", str(len(text)))
        self.end_headers()
        self.wfile.write(text.encode())

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query, keep_blank_values=True).items()}
        seen.append((u.path, q))
        if u.path == "/duck":
            if q.get("token") != "duck-key" or q.get("domains") != "smith":
                return self.say(200, "KO")
            if q.get("clear") == "true":
                dns("clear-txt", host="_acme-challenge.smith.duckdns.org.")
            elif "txt" in q:
                dns("set-txt", host="_acme-challenge.smith.duckdns.org.", value=q["txt"])
            return self.say(200, "OK")
        if self.headers.get("Authorization") != "Token " + KEY:
            return self.say(401, "{}")
        if u.path == "/update":
            return self.say(200, "good")
        if u.path == "/api/domains/":
            return self.say(200, json.dumps([{"name": "smith.dedyn.io"}] if q["owns_qname"].endswith("smith.dedyn.io") else []))
        self.say(404, "{}")

    def do_PATCH(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        good = self.headers.get("Authorization") == "Token " + KEY and self.path == "/api/domains/smith.dedyn.io/rrsets/" and body[0]["type"] == "TXT" and body[0]["ttl"] >= 3600
        if not good:
            return self.say(400, "{}")
        host = body[0]["subname"] + ".smith.dedyn.io."
        if body[0]["records"]:
            assert body[0]["records"][0][0] == body[0]["records"][0][-1] == '"'
            dns("set-txt", host=host, value=body[0]["records"][0].strip('"'))
        else:
            dns("clear-txt", host=host)
        seen.append(("txt", body[0]))
        self.say(200, "[]")


web = http.server.ThreadingHTTPServer(("127.0.0.1", 8099), Names)
threading.Thread(target=web.serve_forever, daemon=True).start()
running = []
atexit.register(lambda: [p.kill() for p in running])
run = lambda *a, **k: running.append(subprocess.Popen(a, **k)) or running[-1]
quiet = dict(stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
json.dump({"pebble": {"listenAddress": "127.0.0.1:14000", "managementListenAddress": "127.0.0.1:15000", "certificate": PEBBLE + "/localhost.pem", "privateKey": PEBBLE + "/localhost.key", "httpPort": 18080, "tlsPort": 5001, "ocspResponderURL": "", "externalAccountBindingRequired": False}}, open(DIR + "/pebble.json", "w"))
run(PEBBLE + "/pebble-challtestsrv", "-defaultIPv4", "127.0.0.1", "-defaultIPv6", "", "-http01", "", "-https01", "", "-tlsalpn01", "", "-doh", "", **quiet)
run(PEBBLE + "/pebble", "-config", DIR + "/pebble.json", "-dnsserver", "127.0.0.1:8053", env=dict(os.environ, PEBBLE_VA_NOSLEEP="1", PEBBLE_WFE_NONCEREJECT="5"), **quiet)
open(DIR + "/owner", "w").write(str(os.getuid()))
env = dict(os.environ, PHOSPHOR_HOST_OWNERS=DIR + "/owner", SSL_CERT_FILE=PEBBLE + "/pebble.minica.pem", PHOSPHOR_HOST_ACME="https://localhost:14000/dir",
           PHOSPHOR_HOST_DESEC_API="http://127.0.0.1:8099/api", PHOSPHOR_HOST_DESEC_UPDATE="http://127.0.0.1:8099/update", PHOSPHOR_HOST_DUCKDNS="http://127.0.0.1:8099/duck", PHOSPHOR_HOST_DNS_WAIT="1")
for k in list(env):
    if k.lower().endswith("_proxy"):
        del env[k]


def admin(op, **more):
    s = socket.socket(socket.AF_UNIX)
    s.connect(SOCK)
    s.sendall(json.dumps(dict(more, op=op)).encode() + b"\n")
    b = b""
    while c := s.recv(1 << 16):
        b += c
    return json.loads(b)


def start():
    p = run(EXE, "--data", DIR + "/data", "--socket", SOCK, env=env)
    for _ in range(100):
        try:
            admin("status")
            return p
        except OSError:
            time.sleep(0.05)


def ok(what, good, more=""):
    print("ok  " if good else "FAILED:", what, "" if good else more)
    if not good:
        sys.exit(1)


server = start()


def try_name(what, understood=False, **a):
    global server
    r = admin("address", understood=understood, address=dict(a, http_port=18080, https_port=18443))
    ok(f"{what}: saved", r == {"ok": True}, r)
    server.wait(20)
    server = start()
    for _ in range(300):
        if server.poll() is not None:
            server = start()  # what systemd does
        s = admin("status")["ok"]
        if s["ready"] or (s["address_state"]["problem"] and a.get("token") == "wrong"):
            time.sleep(0.5)
            if server.poll() is not None:
                server = start()
            return admin("status")["ok"]
        time.sleep(0.2)
    ok(what, False, s)


def visit(name):
    c = ssl.create_default_context()
    c.load_verify_locations(cadata=urllib.request.urlopen("https://localhost:15000/roots/0", context=ssl._create_unverified_context()).read().decode())
    s = c.wrap_socket(socket.create_connection(("127.0.0.1", 18443)), server_hostname=name)
    s.sendall(f"GET /login HTTP/1.1\r\nHost: {name}:18443\r\nConnection: close\r\n\r\n".encode())
    b = b""
    while x := s.recv(9999):
        b += x
    return b.decode(), s.version()


s = try_name("a wrong key", reach="home", dns="desec", name="smith.dedyn.io", token="wrong")
ok("a wrong key is explained", "doesn't accept the key" in s["address_state"]["message"] and not s["ready"], s)
s = try_name("a free deSEC name, home only", reach="home", dns="desec", name="smith.dedyn.io", token=KEY)
up = [q for p, q in seen if p == "/update"][-1]
ok("the name points to the home address", up["hostname"] == "smith.dedyn.io" and up["myipv4"] == s["home"] and up["myipv6"] == "", up)
page, tls = visit("smith.dedyn.io")
ok(f"a trusted HTTPS page answers ({tls})", "200 OK" in page and "Strict-Transport-Security" in page.title() , page[:300])
ok("the proof was taken away again", [b for p, b in seen if p == "txt"][-1]["records"] == [])
c = http.client.HTTPConnection("127.0.0.1", 18080)
c.request("GET", "/join?x=1", headers={"Host": "evil.example"})
r = c.getresponse()
ok("plain HTTP is sent to HTTPS, always under our own name", r.status == 308 and r.getheader("Location") == "https://smith.dedyn.io:18443/join?x=1", r.getheader("Location"))
for f in ["key.pem", "account.json"]:
    ok(f"{f} is private", os.stat(f"{DIR}/data/certs/{f}").st_mode & 0o77 == 0)
s = try_name("a name below it", reach="home", dns="desec", name="photos.smith.dedyn.io", token=KEY)
ok("works too", "200 OK" in visit("photos.smith.dedyn.io")[0])
s = try_name("a free DuckDNS name", reach="home", dns="duckdns", name="smith.duckdns.org", token="duck-key")
ok("works", "200 OK" in visit("smith.duckdns.org")[0])
s = try_name("a domain of one's own, public", understood=True, reach="public", dns="manual", name="smith.example")
ok("proven over port 80", "200 OK" in visit("smith.example")[0])
server.terminate()
shutil.rmtree(DIR)
print("all certificate checks passed")

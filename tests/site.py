#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
"""Runs a real site in a temporary folder and treats it badly.

    python3 tests/site.py target/debug/phosphor-hostd

Needs only Python. With ffmpeg installed it also uploads real videos.
"""
import atexit, concurrent.futures, http.client, io, json, os, re, shutil, socket, struct, subprocess, sys, tempfile, time, urllib.parse, zipfile, zlib

EXE = sys.argv[1]
PORT = int(os.environ.get("PORT", "18080"))
DIR = tempfile.mkdtemp(prefix="phosphor-host-test-")
SOCK = DIR + "/admin.sock"
ORIGIN = f"http://127.0.0.1:{PORT}"
PASS = "green candle river boat"
done = 0


def ok(what, good, seen=""):
    global done
    if not good:
        print("FAILED:", what, str(seen)[:600])
        server.kill()
        sys.exit(1)
    done += 1
    print("ok  ", what)


def start():
    env = dict(os.environ, PHOSPHOR_HOST_OWNERS=DIR + "/owner")
    p = subprocess.Popen([EXE, "--data", DIR + "/data", "--socket", SOCK], env=env)
    for _ in range(100):
        try:
            admin("status")
            return p
        except OSError:
            time.sleep(0.05)
    raise SystemExit("the service didn't start")


def admin(op, raw=None, want_raw=False, **more):
    s = socket.socket(socket.AF_UNIX)
    s.connect(SOCK)
    s.sendall(json.dumps(dict(more, op=op)).encode() + b"\n")
    if raw is not None:
        try:
            s.sendall(raw)
            s.shutdown(socket.SHUT_WR)
        except OSError:
            pass
    b = b""
    while c := s.recv(1 << 16):
        b += c
    line, _, rest = b.partition(b"\n")
    return rest if want_raw else json.loads(line)


class Person:
    """A browser: keeps its cookie, sends the headers browsers send."""

    def __init__(self):
        self.cookie = ""

    def ask(self, method, path, body=None, headers=None, origin=ORIGIN, host=None):
        c = http.client.HTTPConnection("127.0.0.1", PORT, timeout=60)
        h = {"Host": host or f"127.0.0.1:{PORT}"}
        if self.cookie:
            h["Cookie"] = self.cookie
        if method == "POST" and origin:
            h["Origin"] = origin
        if isinstance(body, dict):
            body = urllib.parse.urlencode(body)
            h["Content-Type"] = "application/x-www-form-urlencoded"
        h.update(headers or {})
        c.request(method, path, body, h)
        r = c.getresponse()
        r.data = r.read()
        r.text = r.data.decode("utf-8", "replace")
        if x := r.getheader("Set-Cookie"):
            self.cookie = x.split(";")[0]
        return r

    def get(self, path, **k):
        return self.ask("GET", path, **k)

    def post(self, path, body, **k):
        return self.ask("POST", path, body, **k)

    def send(self, kind, data, **fields):
        b = "XxBOUNDARYxX"
        parts = [("kind", kind.encode())] + [(k, v.encode()) for k, v in fields.items()]
        out = b"".join(f'--{b}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n'.encode() + v + b"\r\n" for k, v in parts)
        if data is not None:
            out += f'--{b}\r\nContent-Disposition: form-data; name="file"; filename="../../x.php"\r\nContent-Type: text/html\r\n\r\n'.encode() + data + b"\r\n"
        out += f"--{b}--\r\n".encode()
        return self.ask("POST", "/upload", out, headers={"Content-Type": f"multipart/form-data; boundary={b}"})


def join(name, host=False, display=None):
    code = admin("invite", note=name, host=host)["ok"]["code"]
    p = Person()
    r = p.post("/join", dict(invite=code, username=name, display=display or name.title(), password=PASS, again=PASS))
    ok(f"{name} joins with an invite", r.status == 200 and "Keep this code" in r.text, r.text)
    p.recovery = re.search(r'class="code">([^<]+)<', r.text)[1]
    p.name, p.code = name, code
    return p


def png(w=40, h=30):
    raw = b"".join(b"\0" + bytes([x * 5 % 256, y * 7 % 256, 90]) [0:3] * 1 + bytes(3 * (w - 1)) for y in range(h) for x in [y])
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"tEXt", b"Comment\0SECRET-PLACE") + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")


open(DIR + "/owner", "w").write(str(os.getuid()))
server = start()
atexit.register(lambda: server.kill())
ok("nothing is served before it's set up", admin("status")["ok"]["configured"] is False)
try:
    Person().get("/")
    ok("no port is open yet", False)
except OSError:
    ok("no port is open yet", True)

r = admin("address", address=dict(reach="public", dns="none"))
ok("a public site without a name is refused", "error" in r)
r = admin("address", address=dict(reach="public", dns="manual", name="smith.example"))
ok("going public has to be confirmed", "confirmed" in r.get("error", ""), r)
r = admin("address", address=dict(reach="home", dns="none", http_port=PORT, https_port=PORT + 1))
ok("home address saved", r == {"ok": True}, r)
ok("the service leaves to start over", server.wait(10) == 0)
server = start()
time.sleep(0.3)
admin("change", name="Our <b>Place</b>", limits=dict(photos=3, videos=2, video_minutes=1, video_mb=5, total_mb=20))

# --- the door
anyone = Person()
for path in ["/", "/people", "/u/ann", "/edit", "/account", "/reports", "/export", "/photo/" + "0" * 32, "/m/" + "0" * 32 + "/full"]:
    r = anyone.get(path)
    ok(f"signed out, {path} leads to the door", r.status == 303 and r.getheader("Location") == "/login", r.status)
r = anyone.get("/login")
ok("strict page rules are sent", "default-src 'none'" in r.getheader("Content-Security-Policy") and "unsafe" not in r.getheader("Content-Security-Policy"))
ok("the site's name can't carry HTML", "<b>Place" not in r.text and "&lt;b&gt;Place" in r.text)
ok("another name for this server is refused", anyone.get("/login", host="evil.example").status == 421)
ok("no one can sign up without an invite", anyone.get("/signup").status == 404)

ann = join("ann", host=True)
bob = join("bob", display="<script>alert(1)</script>")
eve = join("eve")
r = Person().post("/join", dict(invite=bob.code, username="mallory", display="M", password=PASS, again=PASS))
ok("a used invite doesn't work again", r.status == 400 and "doesn&#39;t work" in r.text.replace("'", "&#39;"), r.text)
code = admin("invite", note="race")["ok"]["code"]
with concurrent.futures.ThreadPoolExecutor(16) as pool:
    got = list(pool.map(lambda i: Person().post("/join", dict(invite=code, username=f"racer{i}", display="R", password=PASS, again=PASS)).status, range(16)))
ok("16 people use one invite at once: exactly one gets in", got.count(200) == 1, got)
i = admin("invite", note="gone")["ok"]
admin("invite_revoke", id=i["id"])
ok("a withdrawn invite doesn't work", Person().post("/join", dict(invite=i["code"], username="late", display="L", password=PASS, again=PASS)).status == 400)
c = http.client.HTTPConnection("127.0.0.1", PORT)
c.request("POST", "/login", urllib.parse.urlencode(dict(login="bob", password=PASS)), {"Host": f"127.0.0.1:{PORT}", "Origin": ORIGIN, "Content-Type": "application/x-www-form-urlencoded"})
sc = c.getresponse().getheader("Set-Cookie")
ok("cookie flags", "HttpOnly" in sc and "SameSite=Lax" in sc, sc)

# --- forged requests
ok("a form from another website is ignored", bob.post("/logout", {}, origin="https://evil.example").status == 403)
ok("a form without an origin is ignored", bob.post("/logout", {}, origin=None).status == 403)
ok("bob is still signed in", bob.get("/").status == 200)

# --- pages can't carry code
evil = "<img src=x onerror=alert(1)>"
r = bob.post("/edit/page", dict(display=evil, mood=evil, about=evil + "\n\nhttps://example.com/a", music_title_0="Song", music_by_0=evil, music_link_0="javascript:alert(1)", music_title_1="Two", music_link_1="example.com/x", order_music="2", order_photos="1", order_videos="3", comments="approve"))
ok("page saved", r.status == 303, r.text)
r = ann.get("/u/bob")
ok("text is shown as text", evil not in r.text and "&lt;img src=x" in r.text)
ok("script links are dropped, web links kept", "javascript:" not in r.text and 'href="https://example.com/x"' in r.text)
bob.post("/edit/look", dict(background="red;}x{", panel="#112233", text="url(//evil)", accent="#ff0000", font="</style>", columns="1", fit="tile", solid="255", round="5"))
css = ann.get("/u/bob/look.css").text
ok("a design can't carry CSS", "evil" not in css and "red;" not in css and "#112233" not in css and "rgba(17,34,51,1)" in css, css)

# --- comments and who may do what
ann.post("/comment", dict(kind="page", id=2, body="hello bob"))
ok("a comment waits for approval", "hello bob" not in eve.get("/u/bob").text and "hello bob" in bob.get("/u/bob").text)
cid = re.search(r'/comment/(\d+)/approve', bob.get("/u/bob").text)[1]
ok("only the page's owner approves", eve.post(f"/comment/{cid}/approve", {}).status == 404)
bob.post(f"/comment/{cid}/approve", {})
ok("approved comments are shown", "hello bob" in eve.get("/u/bob").text)
ok("others can't delete it", eve.post(f"/comment/{cid}/delete", {}).status == 404)
bob.send("post", None, body="my first post")
pid = re.search(r"/post/(\d+)", bob.get("/").text)[1]
ok("a post appears", "my first post" in ann.get("/").text)
ok("others can't delete a post", eve.post(f"/post/{pid}/delete", {}).status == 404)
ok("members don't see reports", eve.get("/reports").status == 404)
eve.post("/report", dict(link=f"/post/{pid}", reason="rude"))
ok("the host sees a report", "rude" in ann.get("/reports").text)
ok("a report can't lead outside", eve.get("/report?link=//evil.example/u/").status == 404)

# --- pictures
r = bob.send("photo", png(), caption="hi")
ok("a photo is accepted", r.status == 303, r.text)
mid = re.search(r"/photo/([0-9a-f]{32})", ann.get("/u/bob").text)[1]
r = ann.get(f"/m/{mid}/full")
ok("it's served as a new JPEG without the hidden text", r.data[:3] == b"\xff\xd8\xff" and b"SECRET" not in r.data and r.getheader("Content-Type") == "image/jpeg" and "sandbox" in r.getheader("Content-Security-Policy"))
ok("signed out, the photo can't be opened", Person().get(f"/m/{mid}/full").status == 303)
ok("others can't delete a photo", eve.post(f"/photo/{mid}/delete", {}).status == 404)
ok("HTML dressed up as a photo is refused", bob.send("photo", b"<html><script>alert(1)</script>").status == 400)
ok("made-up file names lead nowhere", ann.get("/m/..%2f..%2fhost.db/full").status == 404 and ann.get(f"/m/{mid}/..%2f..%2fhost.db").status == 404)
bob.send("photo", png())
bob.send("post", png(), body="with photo")
r = bob.send("photo", png())
ok("the photo limit holds", r.status == 400 and "limit" in r.text, r.text)
eves = [eve, *[Person() for _ in range(7)]]
for e in eves:
    e.cookie = eve.cookie
with concurrent.futures.ThreadPoolExecutor(8) as pool:
    list(pool.map(lambda e: [e.send("photo", png()).status for _ in range(3)], eves))
n = [m for m in admin("members")["ok"] if m["username"] == "eve"][0]["photos"]
# Those that come while another is still running are turned away, so it may be fewer.
ok("the limit holds with many uploads at once", 1 <= n <= 3, n)
last = [eve.send("photo", png()).status for _ in range(4)]
n = [m for m in admin("members")["ok"] if m["username"] == "eve"][0]["photos"]
ok("and one after another they fill it exactly", n == 3 and last[-1] == 400, (n, last))
bob.send("background", png())
ok("a background is used", "/m/" in ann.get("/u/bob/look.css").text)
bob.send("avatar", png())
big = Person()
big.cookie = ann.cookie
ok("a file over the size limit is refused", eve.send("video", b"\0\0\0\x10ftypisom" + bytes(6_000_000)).status == 413)
ok("nothing half-finished is left behind", os.listdir(DIR + "/data/tmp") == [])

# --- videos
if shutil.which("ffmpeg"):
    def film(args, name="v.mp4"):
        p = f"{DIR}/{name}"
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "testsrc=size=320x240:rate=15", "-f", "lavfi", "-i", "sine", *args, p], check=True)
        return open(p, "rb").read()
    v = film(["-t", "3", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-metadata", "location=+36.1234-078.6543/", "-metadata", "title=SECRETTITLE", "-movflags", "+use_metadata_tags"])
    ok("the test video does hold a position", b"+36.1234" in v and b"SECRETTITLE" in v)
    r = bob.send("video", v, caption="film")
    ok("a phone-style video is accepted", r.status == 303, r.text)
    vid = re.search(r"/m/([0-9a-f]{32})/mp4", ann.get("/u/bob").text)[1]
    r = ann.get(f"/m/{vid}/mp4")
    ok("the position is gone from it", b"+36.12" not in r.data and b"SECRETTITLE" not in r.data and len(r.data) == len(v))
    open(DIR + "/back.mp4", "wb").write(r.data)
    x = subprocess.run(["ffmpeg", "-v", "error", "-i", DIR + "/back.mp4", "-f", "null", "-"], capture_output=True, text=True)
    ok("and it still plays without errors", x.returncode == 0 and not x.stderr, x.stderr)
    r = ann.get(f"/m/{vid}/mp4", headers={"Range": "bytes=100-199"})
    ok("players can skip around in it", r.status == 206 and r.data == open(DIR + "/back.mp4", "rb").read()[100:200])
    ok("silly ranges are refused", ann.get(f"/m/{vid}/mp4", headers={"Range": "bytes=999999999-"}).status == 416)
    r = bob.send("video", film(["-t", "61", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"]))
    ok("a video that's too long is refused", r.status == 400 and "longer than 1 minutes" in r.text, r.text)
    r = bob.send("video", film(["-t", "2", "-c:v", "mpeg4", "-c:a", "aac"]))
    ok("a format browsers can't play is refused", r.status == 400, r.text)
else:
    print("--   no ffmpeg: real videos not tested")

# --- the host's side door
ok("members can be suspended", admin("member", id=3, do="suspend") == {"ok": True})
ok("and are out at once", eve.get("/").status == 303)
r = Person().post("/login", dict(login="eve", password=PASS))
ok("and can't sign in", "suspended" in r.text)
ok("the only host account can't be removed", "error" in admin("member", id=1, do="remove"))
admin("member", id=3, do="approve")
if os.getuid() == 0:
    who = "import socket,os,json;os.setuid(12345);s=socket.socket(socket.AF_UNIX);s.connect('%s');s.sendall(b'{\"op\":\"members\"}\\n');print(s.recv(9999).decode())" % SOCK
    os.chmod(DIR, 0o755)
    r = subprocess.run([sys.executable, "-c", who], capture_output=True, text=True)
    ok("another account on this computer gets nothing", "owner" in r.stdout and "bob" not in r.stdout, r.stdout + r.stderr)
admin("address_retry")
t = admin("settings")["ok"]
ok("the name service's key never comes back out", t["address"]["token"] == "" and "has_token" in t["address"])

# --- forgotten passwords
link = admin("member", id=2, do="reset")["ok"]["code"]
new = "seven quiet lantern hills"
r = Person().post("/reset", dict(username="bob", code=link, password=new, again=new))
ok("a new-password link works", "Keep this code" in r.text, r.text)
ok("once", "don't match" in Person().post("/reset", dict(username="bob", code=link, password=new, again=new)).text)
ok("the old session is over", bob.get("/").status == 303)
bob.post("/login", dict(login="bob", password=new))
ok("the new password works", bob.get("/").status == 200)

# --- taking everything along, and leaving
r = bob.get("/export")
z = zipfile.ZipFile(io.BytesIO(r.data))
ok("everything can be downloaded", z.testzip() is None and "my first post" in z.read("everything.json").decode() and any(n.startswith("photos/") for n in z.namelist()), z.namelist())

# --- backup
b = admin("backup", want_raw=True)
ok("a backup has the pictures", mid.encode() in b and len(b) > 10_000)
r = admin("check_backup", raw=b)
ok("the backup checks out", r["ok"]["members"] == 4 and r["ok"]["lost"] == 0, r)
ok("half a backup doesn't", "error" in admin("check_backup", raw=b[: len(b) // 2]))
ok("a changed one doesn't", "error" in admin("check_backup", raw=b[:3000] + os.urandom(60000) + b[63000:]))
eve.post("/login", dict(login="eve", password=PASS))
r = eve.post("/account/delete", dict(old="wrong"))
ok("deleting needs the password", "your password." in r.text and eve.get("/").status == 200, r.text)
r = eve.post("/account/delete", dict(old=PASS))
ok("a member can leave", "Goodbye" in r.text, r.text)
kept = b"".join(open(f"{DIR}/data/{f}", "rb").read() for f in os.listdir(DIR + "/data") if f.startswith("host.db"))
ok("nothing of theirs stays in the database", not re.search(rb"(?<![A-Za-z])eve(?![A-Za-z])", kept, re.I))
r = admin("restore", raw=b)
ok("a backup can be put back", "ok" in r, r)
server.wait(10)
server = start()
time.sleep(0.3)
ok("everyone has to sign in again afterwards", bob.get("/").status == 303)
ok("the restored site has its members", len(admin("members")["ok"]) == 4)
bob.post("/login", dict(login="bob", password=new))
ok("and its pictures", bob.get(f"/m/{mid}/full").status == 200)

# --- email sign-up, off unless wanted
admin("change", signup="email")
r = Person().post("/signup", dict(email="dan@example.com", username="dan", display="Dan", password=PASS, again=PASS))
ok("with the switch on, people can ask", "with the host" in r.text, r.text)
ok("but wait for the host", "hasn't let you in" in Person().post("/login", dict(login="dan@example.com", password=PASS)).text)
d = [m for m in admin("members")["ok"] if m["username"] == "dan"][0]
admin("member", id=d["id"], do="approve")
dan = Person()
dan.post("/login", dict(login="dan@example.com", password=PASS))
ok("then they're in", dan.get("/").status == 200)
ok("members don't see each other's email", "dan@example.com" not in bob.get("/u/dan").text + bob.get("/people").text)

admin("pause")
ok("a paused site is closed", bob.get("/").status == 503)
admin("resume")
ok("and opens again", bob.get("/").status == 200)

# --- guessing (last: it locks this address out)
got = [Person().post("/login", dict(login="ann", password=f"wrong guess number {i}")).status for i in range(10)]
ok("guessing a password is slowed down", got[-1] == 429 and got[0] == 400, got)
ok("the right password doesn't get through either", Person().post("/login", dict(login="ann", password=PASS)).status == 429)
got = [Person().post("/join", dict(invite=f"AAAAA-{i:05}", username="x", display="x", password=PASS, again=PASS)).status for i in range(22)]
ok("guessing invites is slowed down", got[-1] == 429, got)
s = socket.create_connection(("127.0.0.1", PORT))
s.sendall(b"GET / HTTP/1.1\r\n")
s.settimeout(30)
t0 = time.time()
try:
    while s.recv(1000):
        pass
except OSError:
    pass
ok("someone who dawdles is cut off", time.time() - t0 < 29, time.time() - t0)

server.terminate()
ok("the service stops cleanly", server.wait(10) == 0)
shutil.rmtree(DIR)
print(f"\n{done} checks passed")

#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
"""Fills a site with made-up people and drawn pictures, for screenshots. Needs Pillow.

    python3 scripts/demo.py /path/to/admin.sock http://127.0.0.1:8080
"""
import http.cookiejar, io, json, math, random, socket, sys, urllib.parse, urllib.request
from PIL import Image, ImageDraw

SOCK, URL = sys.argv[1:3]
PASS = "green candle river boat"


def admin(op, **more):
    s = socket.socket(socket.AF_UNIX)
    s.connect(SOCK)
    s.sendall(json.dumps(dict(more, op=op)).encode() + b"\n")
    b = b""
    while c := s.recv(1 << 16):
        b += c
    return json.loads(b)["ok"]


def hills(seed, top, bottom, moon=True, size=(1600, 1067)):
    r, (w, h) = random.Random(seed), size
    im = Image.new("RGB", size)
    d = ImageDraw.Draw(im)
    for y in range(h):
        t = y / h
        d.line([(0, y), (w, y)], tuple(int(a + (b - a) * t) for a, b in zip(top, bottom)))
    if moon:
        x, y = r.randint(w // 5, 4 * w // 5), r.randint(h // 8, h // 3)
        d.ellipse([x - 60, y - 60, x + 60, y + 60], fill=(250, 240, 215))
    for layer in range(5):
        base, amp, ph = h * (0.45 + layer * 0.12), 90 - layer * 12, r.random() * 9
        c = tuple(int(v * (0.62 - layer * 0.12)) for v in bottom)
        pts = [(x, base + amp * math.sin(x / (170 + layer * 40) + ph) + amp / 3 * math.sin(x / 47 + ph)) for x in range(0, w + 9, 8)]
        ImageDraw.Draw(im).polygon(pts + [(w, h), (0, h)], fill=c)
    b = io.BytesIO()
    im.save(b, "JPEG", quality=90)
    return b.getvalue()


class Person:
    def __init__(self, name, display, host=False):
        self.o = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
        code = admin("invite", note=display, host=host)["code"]
        self.post("/join", dict(invite=code, username=name, display=display, password=PASS, again=PASS))

    def post(self, path, d, kind="application/x-www-form-urlencoded"):
        b = urllib.parse.urlencode(d).encode() if isinstance(d, dict) else d
        return self.o.open(urllib.request.Request(URL + path, b, {"Origin": URL, "Content-Type": kind})).read()

    def send(self, kind, data=None, **f):
        x = "XbX"
        o = b"".join(f'--{x}\r\nContent-Disposition: form-data; name="{k}"\r\n\r\n{v}\r\n'.encode() for k, v in [("kind", kind), *f.items()])
        if data:
            o += f'--{x}\r\nContent-Disposition: form-data; name="file"; filename="a"\r\n\r\n'.encode() + data + b"\r\n"
        self.post("/upload", o + f"--{x}--\r\n".encode(), "multipart/form-data; boundary=" + x)

    def page(self, display, mood, about, look, **lists):
        d = dict(display=display, mood=mood, about=about, comments="open", **{f"order_{s}": i + 1 for i, s in enumerate(["music", "photos", "movies", "creators", "videos", "posts"])})
        for k, l in lists.items():
            for i, (t, by) in enumerate(l):
                d[f"{k}_title_{i}"], d[f"{k}_by_{i}"] = t, by
        self.post("/edit/page", d)
        self.post("/edit/look", dict(columns=2, fit="cover", solid=88, round=14, font="inter", **look))


admin("change", name="Maple Street", tagline="The family table, online")
rose = Person("rose", "Rose Whitlock", True)
sam = Person("sam", "Sam Whitlock")
nana = Person("nana_jo", "Nana Jo")
theo = Person("theo", "Theo")
rose.send("background", hills(4, (18, 12, 40), (120, 60, 90)))
rose.send("avatar", hills(9, (40, 20, 60), (240, 150, 90), size=(800, 800)))
rose.page("Rose Whitlock", "Slow mornings, loud guitars", "Potter, night owl, keeper of the good biscuit recipe. I fix old radios and collect fog.\n\nThis page is mine, so there are no ads on it. Ever.", {"ready": "Rose window"},
          music=[("Songs for an Empty Barn", "The Lantern Keepers"), ("Low Tide Waltz", "Marrow & Pine"), ("Static Hymns", "Radio Elm"), ("Kitchen Light", "June Harrow")],
          movies=[("The Clockmaker's Daughter", "1974"), ("North of the Orchard", "1988"), ("A Quiet Signal", "2003")],
          creators=[("Hollow Oak Woodshop", "joinery"), ("Mudlark Mara", "pottery"), ("Two Lens Tim", "film cameras")])
for i, (a, b, c) in enumerate([((20, 30, 70), (230, 120, 80), "Ridge at dusk"), ((90, 140, 190), (220, 220, 190), "First frost"), ((10, 10, 30), (60, 80, 130), "Fog night"), ((70, 30, 60), (250, 170, 100), "After the storm"), ((40, 90, 100), (170, 210, 160), "Garden wall"), ((30, 20, 50), (180, 90, 130), "Last light")]):
    rose.send("photo", hills(20 + i, a, b, i != 1), caption=c)
sam.page("Sam Whitlock", "Out in the garage", "If it has an engine, I've taken it apart.", {"ready": "Deep water"}, music=[("Gravel Road", "Ten Mile")])
sam.send("avatar", hills(30, (10, 60, 90), (120, 200, 220), size=(800, 800)))
nana.page("Nana Jo", "Kettle's on", "Mother of three, grandmother of seven.", {"ready": "Paper"})
nana.send("avatar", hills(31, (200, 180, 150), (250, 230, 190), False, size=(800, 800)))
theo.send("avatar", hills(33, (20, 60, 30), (140, 220, 120), size=(800, 800)))
nana.send("post", hills(50, (120, 160, 210), (240, 220, 180), False), body="The view from the porch this morning. Who's coming Sunday?")
sam.send("post", body="Got the old tractor running. Third time's the charm.")
rose.send("post", body="New glaze came out of the kiln today. It's the exact color of rain.")
for p, t in [(nana, "Your page is beautiful, sweetheart."), (sam, "That fog picture is going on my wall.")]:
    p.post("/comment", dict(kind="page", id=1, body=t))
print("ready: sign in as rose /", PASS)

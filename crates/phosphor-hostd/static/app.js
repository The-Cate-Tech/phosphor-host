// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
// The site works without this file, apart from invite links filling in their own code.
"use strict";

// The code sits after the # so browsers never send it anywhere: not to logs, and not to
// the chat app that makes a preview of the link.
const code = document.getElementById("invite");
if (code && location.hash.length > 1) {
  code.value = decodeURIComponent(location.hash.slice(1));
  history.replaceState(null, "", location.pathname);
}

for (const f of document.querySelectorAll("form[data-ask]"))
  f.addEventListener("submit", (e) => { if (!confirm(f.dataset.ask)) e.preventDefault(); });

for (const f of document.querySelectorAll("form[data-upload]"))
  f.addEventListener("submit", async (e) => {
    e.preventDefault();
    const say = f.querySelector(".say"), bar = f.querySelector("progress"), button = f.querySelector("button");
    const input = f.querySelector("input[type=file]");
    const files = input.files.length ? [...input.files] : [null];
    button.disabled = true;
    let next = "";
    for (const [i, file] of files.entries()) {
      const d = new FormData();
      for (const x of f.elements) if (x.name && x.type !== "file") d.append(x.name, x.value);
      if (file) d.append("file", file);
      say.textContent = file ? `Uploading ${files.length > 1 ? `${i + 1} of ${files.length}` : ""}…` : "Sending…";
      if (bar) { bar.hidden = false; bar.value = 0; }
      const r = await new Promise((done) => {
        const x = new XMLHttpRequest();
        x.upload.onprogress = (p) => {
          if (bar && p.lengthComputable) bar.value = (100 * p.loaded) / p.total;
          if (p.loaded === p.total && file) say.textContent = "Checking and saving…";
        };
        x.onload = () => done({ ok: x.status < 400, url: x.responseURL, text: x.responseText });
        x.onerror = () => done({ ok: false, text: "" });
        x.open("POST", f.action);
        x.send(d);
      });
      if (!r.ok) {
        const page = new DOMParser().parseFromString(r.text, "text/html").querySelector(".panel p");
        say.textContent = page ? page.textContent : "The upload didn't get through. If the file is large, it may be over the limit.";
        if (bar) bar.hidden = true;
        button.disabled = false;
        return;
      }
      next = r.url;
    }
    location.href = next || "/";
  });

const look = document.getElementById("look");
if (look) {
  const box = document.getElementById("preview"), fonts = { inter: "Inter", lora: "Lora", caveat: "Caveat", mono: "JetBrains Mono", gothic: "Pirata One" };
  const show = () => {
    const v = look.elements, n = parseInt(v.panel.value.slice(1), 16), s = box.style;
    s.setProperty("--panel", `rgba(${n >> 16},${(n >> 8) & 255},${n & 255},${v.solid.value / 100})`);
    s.setProperty("--accent", v.accent.value);
    s.setProperty("--round", v.round.value + "px");
    s.background = v.background.value;
    s.color = v.text.value;
    s.fontFamily = `"${fonts[v.font.value]}"`;
  };
  look.addEventListener("input", show);
  for (const b of look.querySelectorAll(".swatch"))
    b.addEventListener("click", (e) => {
      e.preventDefault();
      const c = b.dataset.colors.split(",");
      ["background", "panel", "text", "accent"].forEach((k, i) => (look.elements[k].value = c[i]));
      show();
    });
  show();
}

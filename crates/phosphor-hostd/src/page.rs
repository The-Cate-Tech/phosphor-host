// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! A member's own page: what's on it and how it looks. Looks are choices from this list,
//! turned into a stylesheet here. Members never write CSS or HTML, so one member's page
//! can't harm the people who look at it.

use serde::{Deserialize, Serialize};
use std::fmt::Write;

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Favorite {
    pub title: String,
    pub by: String,
    pub link: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Page {
    pub mood: String,
    pub about: String,
    pub music: Vec<Favorite>,
    pub movies: Vec<Favorite>,
    pub creators: Vec<Favorite>,
    pub links: Vec<Favorite>,
    pub order: Vec<String>,
    /// "open", "approve" or "off"
    pub comments: String,
    pub look: Look,
}

impl Default for Page {
    fn default() -> Self {
        Page {
            mood: String::new(),
            about: String::new(),
            music: vec![],
            movies: vec![],
            creators: vec![],
            links: vec![],
            order: SECTIONS.iter().map(|s| s.0.to_string()).collect(),
            comments: "open".into(),
            look: Look::default(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Look {
    pub background: String,
    pub panel: String,
    pub text: String,
    pub accent: String,
    pub font: String,
    pub columns: u8,
    pub image: Option<String>,
    /// "cover" or "tile"
    pub fit: String,
    /// How solid the panels are, 40 to 100.
    pub solid: u8,
    pub round: u8,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            background: "#111318".into(),
            panel: "#171a21".into(),
            text: "#e3e6ec".into(),
            accent: "#4ade80".into(),
            font: "inter".into(),
            columns: 2,
            image: None,
            fit: "cover".into(),
            solid: 92,
            round: 14,
        }
    }
}

pub const SECTIONS: [(&str, &str); 7] = [
    ("music", "Top music"),
    ("movies", "Top movies"),
    ("creators", "Top creators"),
    ("photos", "Photos"),
    ("videos", "Videos"),
    ("links", "Links"),
    ("posts", "Posts"),
];

pub const FONTS: [(&str, &str, &str); 5] = [
    ("inter", "Inter (clean)", r#""Inter",sans-serif"#),
    ("lora", "Lora (bookish)", r#""Lora",serif"#),
    ("caveat", "Caveat (handwritten)", r#""Caveat",cursive"#),
    ("mono", "JetBrains Mono (terminal)", r#""JetBrains Mono",monospace"#),
    ("gothic", "Pirata One (gothic)", r#""Pirata One",serif"#),
];

pub const READY: [(&str, [&str; 4]); 6] = [
    ("Phosphor", ["#111318", "#171a21", "#e3e6ec", "#4ade80"]),
    ("Candlelight", ["#1a120b", "#261a10", "#f3e6d3", "#f2b25c"]),
    ("Rose window", ["#140d1a", "#20152a", "#eee3f5", "#e879b9"]),
    ("Deep water", ["#0a1420", "#101f30", "#dbe9f5", "#5cc8f2"]),
    ("Paper", ["#ece7dc", "#fbf8f1", "#2b2a27", "#8a3b12"]),
    ("Morning", ["#e4eef5", "#ffffff", "#1f2a33", "#0b6b8a"]),
];

pub fn is_color(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn rgb(s: &str) -> [f64; 3] {
    if !is_color(s) {
        return [0.0; 3];
    }
    [1, 3, 5].map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0) as f64)
}

/// WCAG contrast, 1 to 21. Ordinary text needs 4.5.
pub fn contrast(a: &str, b: &str) -> f64 {
    let l = |c: &str| {
        let [r, g, b] = rgb(c).map(|v| {
            let v = v / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (x, y) = (l(a), l(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

impl Look {
    /// Anything that isn't on the list becomes the default. This is what keeps the
    /// stylesheet safe, so it runs again every time a page is shown.
    pub fn tidy(mut self) -> Look {
        let d = Look::default();
        for (v, d) in [(&mut self.background, d.background), (&mut self.panel, d.panel), (&mut self.text, d.text), (&mut self.accent, d.accent)] {
            if !is_color(v) {
                *v = d;
            }
        }
        if !FONTS.iter().any(|f| f.0 == self.font) {
            self.font = d.font;
        }
        if self.fit != "tile" {
            self.fit = "cover".into();
        }
        if self.image.as_ref().is_some_and(|i| i.len() != 32 || !i.bytes().all(|b| b.is_ascii_hexdigit())) {
            self.image = None;
        }
        self.columns = self.columns.clamp(1, 2);
        self.solid = self.solid.clamp(40, 100);
        self.round = self.round.min(28);
        self
    }

    pub fn hard_to_read(&self) -> bool {
        contrast(&self.text, &self.panel) < 4.5 || contrast(&self.accent, &self.panel) < 3.0
    }

    pub fn css(&self) -> String {
        let l = self.clone().tidy();
        let [r, g, b] = rgb(&l.panel);
        let [tr, tg, tb] = rgb(&l.text);
        let font = FONTS.iter().find(|f| f.0 == l.font).map(|f| f.2).unwrap_or("sans-serif");
        let button = if contrast(&l.accent, "#0b0d10") >= contrast(&l.accent, "#ffffff") { "#0b0d10" } else { "#ffffff" };
        let mut c = format!(
            ":root{{--bg:{};--panel:rgba({r},{g},{b},{});--text:{};--dim:rgba({tr},{tg},{tb},.72);--line:rgba({tr},{tg},{tb},.2);--accent:{};--on-accent:{button};--round:{}px;--font:{font}}}\n",
            l.background,
            l.solid as f64 / 100.0,
            l.text,
            l.accent,
            l.round
        );
        if let Some(i) = &l.image {
            let how = if l.fit == "tile" { "background-repeat:repeat" } else { "background-size:cover;background-position:center" };
            let _ = writeln!(c, ".backdrop{{background-image:url(/m/{i}/full);{how}}}");
        }
        if l.columns == 1 {
            c.push_str(".sections{columns:1}\n");
        }
        c
    }
}

fn cut(s: &str, max: usize) -> String {
    s.trim().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect()
}

pub fn line(s: &str, max: usize) -> String {
    cut(&s.replace(['\n', '\r'], " "), max)
}

pub fn text(s: &str, max: usize) -> String {
    cut(&s.replace("\r\n", "\n"), max)
}

/// Only ordinary web links. "javascript:" and friends come back empty.
pub fn web_link(s: &str) -> String {
    let s = line(s, 500);
    if s.is_empty() {
        return s;
    }
    let low = s.to_ascii_lowercase();
    let s = if low.starts_with("https://") || low.starts_with("http://") {
        s
    } else if low.contains(':') || !low.contains('.') {
        return String::new();
    } else {
        format!("https://{s}")
    };
    if s.chars().any(|c| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\\')) {
        String::new()
    } else {
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_cannot_carry_code() {
        let bad = "red;}body{background:url(https://evil.example/x)}";
        let l = Look {
            background: bad.into(),
            panel: "#12345;".into(),
            text: "</style>".into(),
            accent: "#zzzzzz".into(),
            font: bad.into(),
            fit: bad.into(),
            image: Some("../../host.db)}x{".into()),
            ..Look::default()
        };
        let css = l.css();
        assert!(!css.contains("evil") && !css.contains("</") && !css.contains("host.db"), "{css}");
        assert_eq!(css.matches('}').count(), 1);
    }

    #[test]
    fn links() {
        assert_eq!(web_link("javascript:alert(1)"), "");
        assert_eq!(web_link(" JaVaScript:alert(1)//.com"), "");
        assert_eq!(web_link("data:text/html,x.y"), "");
        assert_eq!(web_link("example.com/a"), "https://example.com/a");
        assert_eq!(web_link("https://e.com/\"onclick"), "");
    }

    #[test]
    fn ready_looks_are_readable() {
        for (n, [bg, panel, text, accent]) in READY {
            let l = Look { background: bg.into(), panel: panel.into(), text: text.into(), accent: accent.into(), ..Look::default() };
            assert!(!l.hard_to_read(), "{n}");
            assert_eq!(l.clone().tidy(), l);
        }
    }
}

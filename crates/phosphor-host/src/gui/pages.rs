// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The pages. Each one is built from what the service just said.

use crate::window::Win;
use adw::prelude::*;
use gtk::glib;
use phosphor_host::*;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn num(v: &Value, k: &str) -> u64 {
    v[k].as_u64().unwrap_or(0)
}
fn yes(v: &Value, k: &str) -> bool {
    v[k] == json!(true)
}
fn esc(s: &str) -> glib::GString {
    glib::markup_escape_text(s)
}
/// The same address with the computer's number in place of its name, port included.
fn ip_url(url: &str, ip: &str) -> String {
    match url.trim_start_matches("http://").split_once(':') {
        Some((_, port)) => format!("http://{ip}:{port}"),
        None => format!("http://{ip}"),
    }
}
fn when(v: &Value) -> String {
    glib::DateTime::from_unix_local(v.as_i64().unwrap_or(0)).and_then(|d| d.format("%b %-d, %-I:%M %p")).map(|s| s.to_string()).unwrap_or_default()
}
fn group(title: &str, about: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder().title(esc(title)).description(esc(about)).build()
}
fn row(title: &str, sub: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(esc(title)).subtitle(esc(sub)).build()
}
fn button(label: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::builder().label(label).valign(gtk::Align::Center).build();
    if !class.is_empty() {
        b.add_css_class(class);
    }
    b
}
fn dot(class: &str) -> gtk::Box {
    gtk::Box::builder().css_classes(["dot", class]).valign(gtk::Align::Center).build()
}
/// A wide button under a group of settings.
fn main_button(label: &str) -> gtk::Button {
    gtk::Button::builder().label(label).halign(gtk::Align::Center).margin_top(18).css_classes(["pill", "suggested-action"]).build()
}

/// Setup in one press, then the host's own account. Returns None when the right page is
/// already on screen, so half-typed text isn't lost.
pub fn welcome(w: &Rc<Win>, r: &Result<(Value, Value, Value), String>) -> Option<gtk::Widget> {
    let set_up = matches!(r, Ok((s, _, _)) if yes(s, "configured"));
    let refused = matches!(r, Err(e) if e.contains("owner"));
    let name = if set_up { "account" } else { "setup" };
    if w.holder_name() == name {
        return None;
    }
    w.name_holder(name);
    let page = adw::PreferencesPage::new();
    if set_up {
        let g = group(
            "One more thing: your own account",
            "Your site is running. Make your account the same way everyone else does, with an invite. This one makes you the host.",
        );
        let b = main_button("Make my account");
        let w2 = w.clone();
        b.connect_clicked(move |b| {
            w2.act(Some(b), || ask("invite", json!({"note": "You, the host", "host": true})), |w, v| {
                w.show_link("Your own invite", "Open it here, or scan it with your phone while it's on your Wi-Fi. It works once. Don't give this one away: it makes a host account.", &v, true)
            })
        });
        g.add(&b);
        page.add(&g);
        return Some(page.upcast());
    }
    let head = gtk::Box::new(gtk::Orientation::Vertical, 8);
    head.append(&gtk::Image::builder().icon_name(APP_ID).pixel_size(96).build());
    head.append(&gtk::Label::builder().label("Your own social site").css_classes(["title-1"]).wrap(true).build());
    head.append(
        &gtk::Label::builder()
            .label("For the people you choose, on this computer. No company in between.")
            .justify(gtk::Justification::Center)
            .wrap(true)
            .build(),
    );
    let g0 = adw::PreferencesGroup::new();
    g0.add(&head);
    page.add(&g0);
    let g = group("What's it called?", "You can change everything later.");
    let title = adw::EntryRow::builder().title("Name of the site").text("Our Place").build();
    let tag = adw::EntryRow::builder().title("One line about it").text("A small corner of the web for people we know").build();
    g.add(&title);
    g.add(&tag);
    page.add(&g);
    let g = group("Who can reach it?", "A name of its own, and family far away, come later under Address.");
    let home = gtk::CheckButton::builder().active(true).valign(gtk::Align::Center).build();
    let tail = gtk::CheckButton::builder().group(&home).valign(gtk::Align::Center).build();
    let a = row("Everyone on my home network", "The safest start. Try it out with the people in the house.");
    a.add_prefix(&home);
    a.set_activatable_widget(Some(&home));
    let b = row("People on my Tailscale network", "Works from anywhere, for devices you've added to your Tailscale.");
    b.add_prefix(&tail);
    b.set_activatable_widget(Some(&tail));
    g.add(&a);
    g.add(&b);
    page.add(&g);
    let g = group(
        "",
        if refused {
            "The service is running, but another account on this computer set it up. Setting it up here adds you as an owner too."
        } else {
            "You're asked for your password once. This starts the service, now and after every restart, and opens ports 80 and 443 in this computer's firewall for the network you chose."
        },
    );
    let go = main_button("Set up my site");
    let w2 = w.clone();
    go.connect_clicked(move |b| {
        let (n, t, reach) = (title.text().to_string(), tag.text().to_string(), if tail.is_active() { "tailscale" } else { "home" });
        if n.trim().is_empty() {
            return w2.say("Please give the site a name");
        }
        w2.say("Setting up. This takes a few seconds.");
        w2.act(
            Some(b),
            move || {
                // Someone else's running site is joined, not renamed.
                if refused {
                    helper(&["setup", reach, "80", "443"])?;
                    return wait_ready(|_| true);
                }
                first_setup(&n, &t, reach)
            },
            |w, _| w.refresh(),
        );
    });
    g.add(&go);
    page.add(&g);
    Some(page.upcast())
}

pub fn overview(w: &Rc<Win>, s: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let a = &s["address_state"];
    let (class, state) = if yes(s, "paused") {
        ("problem", "Closed for now")
    } else if yes(a, "problem") {
        ("serious", "Needs attention")
    } else if !yes(s, "ready") {
        ("unknown", "Getting ready")
    } else {
        ("fine", "Open")
    };
    let g = group("", "");
    let r = row(state, if text(a, "message").is_empty() { "Your people can use the site." } else { text(a, "message") });
    if yes(s, "paused") {
        r.set_subtitle("Nobody can see anything until you open it again.");
    }
    r.add_prefix(&dot(class));
    let b = button(if yes(s, "paused") { "Open again" } else { "Close for now" }, "");
    let (w2, op) = (w.clone(), if yes(s, "paused") { "resume" } else { "pause" });
    b.connect_clicked(move |b| w2.act(Some(b), move || ask(op, json!({})), |w, _| w.refresh()));
    r.add_suffix(&b);
    g.add(&r);
    let url = text(s, "url").to_string();
    let r = row("Address", &url);
    r.add_css_class("property");
    let (c, o) = (button("Copy", "flat"), button("Open", ""));
    let (w2, u) = (w.clone(), url.clone());
    c.connect_clicked(move |_| w2.copy(&u));
    let (w2, u) = (w.clone(), url);
    o.connect_clicked(move |_| w2.browse(&u));
    r.add_suffix(&c);
    r.add_suffix(&o);
    g.add(&r);
    if let (Some(ip), true) = (a["ip"].as_str(), text(s, "url").contains(".local")) {
        g.add(&row(
            "If that name doesn't work on a device",
            &format!("Use {} instead. Some older phones don't know .local names.", ip_url(text(s, "url"), ip)),
        ));
    }
    page.add(&g);
    let g = group("People", "");
    let r = row("Members", &format!("{} {}", num(s, "members"), if num(s, "members") == 1 { "person" } else { "people" }));
    let b = button("Invite someone", "suggested-action");
    let w2 = w.clone();
    b.connect_clicked(move |_| new_invite(&w2));
    r.add_suffix(&b);
    g.add(&r);
    if num(s, "pending") > 0 {
        let r = row(&format!("{} waiting to be let in", num(s, "pending")), "Look under Members.");
        r.add_prefix(&dot("problem"));
        g.add(&r);
    }
    let n = num(s, "reports");
    let r = row("Reports", &if n == 0 { "Nothing to look at".into() } else { format!("{n} to look at. Sign in on the site and open Reports.") });
    if n > 0 {
        r.add_prefix(&dot("problem"));
    }
    g.add(&r);
    page.add(&g);
    let g = group("Space", "");
    let (used, free, total) = (num(s, "bytes"), num(s, "free"), num(s, "total").max(1));
    let r = row(
        &format!("{} used by {} photos and {} videos", size(used), num(s, "photos"), num(s, "videos")),
        &format!("{} free on this computer", size(free)),
    );
    let bar = gtk::ProgressBar::builder()
        .fraction((total - free) as f64 / total as f64)
        .valign(gtk::Align::Center)
        .width_request(140)
        .tooltip_text("How full this computer's drive is")
        .build();
    r.add_suffix(&bar);
    g.add(&r);
    page.add(&g);
    page.upcast()
}

fn new_invite(w: &Rc<Win>) {
    let d = adw::AlertDialog::new(
        Some("Invite someone"),
        Some("An invite is for one person. It works once, and ends after 24 hours even if nobody used it."),
    );
    let g = adw::PreferencesGroup::new();
    let note = adw::EntryRow::builder().title("Who is it for? Only you see this").activates_default(true).build();
    g.add(&note);
    d.set_extra_child(Some(&g));
    d.add_responses(&[("no", "Cancel"), ("yes", "Make the invite")]);
    d.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("yes"));
    d.set_close_response("no");
    let w2 = w.clone();
    d.connect_response(Some("yes"), move |_, _| {
        let n = note.text().to_string();
        w2.act(
            None,
            move || ask("invite", json!({"note": n})),
            |w, v| {
                w.show_link(
                    "Your invite",
                    "Send this link to one person, or let them scan it with their phone's camera. It isn't shown again.",
                    &v,
                    false,
                )
            },
        );
    });
    d.present(Some(&w.win));
}

pub fn invites(w: &Rc<Win>, list: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group("Invites", "The only way in, unless you switch email sign-up on under Safety.");
    let b = button("New invite", "suggested-action");
    let w2 = w.clone();
    b.connect_clicked(move |_| new_invite(&w2));
    g.set_header_suffix(Some(&b));
    let all = list.as_array().cloned().unwrap_or_default();
    if all.is_empty() {
        g.add(&row("None yet", ""));
    }
    for v in &all {
        let title = if text(v, "note").is_empty() { format!("Invite {}", v["id"]) } else { text(v, "note").to_string() };
        let (class, sub) = match text(v, "state") {
            "open" => ("fine", format!("Works until {}", when(&v["expires"]))),
            "used" => ("absent", format!("Used by {}", v["used_by"].as_str().unwrap_or("a former member"))),
            "revoked" => ("absent", "Withdrawn".into()),
            _ => ("absent", "Ended without being used".into()),
        };
        let r = row(&title, &format!("{sub}{}", if yes(v, "host") { " · host account" } else { "" }));
        r.add_prefix(&dot(class));
        if text(v, "state") == "open" {
            let b = button("Withdraw", "flat");
            let (w2, id) = (w.clone(), v["id"].clone());
            b.connect_clicked(move |b| {
                let id = id.clone();
                w2.act(Some(b), move || ask("invite_revoke", json!({"id": id})), |w, _| w.refresh())
            });
            r.add_suffix(&b);
        }
        g.add(&r);
    }
    page.add(&g);
    page.upcast()
}

const LIMITS: [(&str, &str, &str, f64, f64, f64); 5] = [
    ("photos", "Photos", "How many each person can have here", 20_000.0, 10.0, 100.0),
    ("videos", "Videos", "How many each person can have here", 1000.0, 1.0, 5.0),
    ("video_minutes", "Longest video", "In minutes", 600.0, 1.0, 10.0),
    ("video_mb", "Biggest video", "In MB. A minute from a phone is often 100 to 200", 20_000.0, 50.0, 500.0),
    ("total_mb", "Everything together", "In MB, for each person", 2_000_000.0, 100.0, 3000.0),
];

type Reader = Rc<dyn Fn() -> Value>;

/// Five number rows with a "no limit" switch each. Returns a function that reads them.
fn limit_rows(g: &adw::PreferencesGroup, now: &Value, changed: Rc<dyn Fn()>) -> Reader {
    let mut rows = vec![];
    for (key, title, sub, max, step, usual) in LIMITS {
        let v = now[key].as_f64();
        let r = adw::SpinRow::builder()
            .title(title)
            .subtitle(sub)
            .adjustment(&gtk::Adjustment::new(v.unwrap_or(usual), 0.0, max, step, step * 10.0, 0.0))
            .build();
        let none = gtk::CheckButton::builder().label("No limit").active(v.is_none()).valign(gtk::Align::Center).build();
        r.add_prefix(&none);
        let f = changed.clone();
        r.connect_value_notify(move |_| f());
        let f = changed.clone();
        none.connect_toggled(move |_| f());
        g.add(&r);
        rows.push((key, r, none));
    }
    Rc::new(move || {
        let mut v = json!({});
        for (key, r, none) in &rows {
            v[*key] = if none.is_active() { Value::Null } else { json!(r.value() as u64) };
        }
        v
    })
}

pub fn members(w: &Rc<Win>, list: &Value, set: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let all = list.as_array().cloned().unwrap_or_default();
    let g = group("Members", "You can't see anyone's password, and never need to.");
    for m in &all {
        let state = text(m, "state");
        let mut sub = format!("@{} · {} photos, {} videos, {}", text(m, "username"), num(m, "photos"), num(m, "videos"), size(num(m, "bytes")));
        if let Some(e) = m["email"].as_str() {
            sub.push_str(&format!(" · {e}"));
        }
        let e = adw::ExpanderRow::builder().title(esc(text(m, "display"))).subtitle(esc(&sub)).build();
        e.add_prefix(&dot(match state {
            "active" => "fine",
            "pending" => "problem",
            _ => "serious",
        }));
        let id = m["id"].clone();
        let act = |what: &'static str| {
            let (w, id) = (w.clone(), id.clone());
            move |b: &gtk::Button| {
                let id = id.clone();
                w.act(Some(b), move || ask("member", json!({"id": id, "do": what})), |w, _| w.refresh())
            }
        };
        if yes(m, "host") {
            e.add_suffix(&gtk::Label::builder().label("host").css_classes(["dim-label"]).build());
        }
        if state == "active" {
            let r = row("Forgot their password?", "Makes a link that lets them choose a new one. It works once, for 24 hours.");
            let b = button("Make the link", "");
            let (w2, id2) = (w.clone(), id.clone());
            b.connect_clicked(move |b| {
                let id = id2.clone();
                w2.act(
                    Some(b),
                    move || ask("member", json!({"id": id, "do": "reset"})),
                    |w, v| w.show_link("New password", "Give this link to that person only. Whoever opens it can get into the account.", &v, false),
                )
            });
            r.add_suffix(&b);
            e.add_row(&r);
            let r = row(
                "Limits",
                if yes(m, "own_limits") {
                    "This person has limits of their own"
                } else if yes(m, "host") {
                    "Hosts have no limits"
                } else {
                    "The same as everyone"
                },
            );
            let b = button("Change", "");
            let (w2, m2, everyone) = (w.clone(), m.clone(), set["limits"].clone());
            b.connect_clicked(move |_| own_limits(&w2, &m2, &everyone));
            r.add_suffix(&b);
            e.add_row(&r);
            let r = row("Suspend", "They're signed out at once and can't come back until you say so. Nothing is deleted, but nobody sees it.");
            let b = button("Suspend", "");
            b.connect_clicked(act("suspend"));
            r.add_suffix(&b);
            e.add_row(&r);
        } else {
            let r = if state == "pending" {
                row("Wants to join", "Only let in people you know. Anyone can type any email address.")
            } else {
                row("Suspended", "Letting them back in shows their page again.")
            };
            let b = button("Let in", "suggested-action");
            b.connect_clicked(act("approve"));
            r.add_suffix(&b);
            e.add_row(&r);
            e.set_expanded(state == "pending");
        }
        let r = row("Remove", "Deletes the account and everything they posted.");
        let b = button("Remove", "destructive-action");
        let (w2, id2, who) = (w.clone(), id.clone(), text(m, "display").to_string());
        b.connect_clicked(move |_| {
            let id = id2.clone();
            w2.ask_first(
                &format!("Remove {who}?"),
                "Their page, posts, photos, videos and comments are deleted. This can't be undone, except by restoring a whole backup.",
                "Remove",
                true,
                move |w| w.act(None, move || ask("member", json!({"id": id, "do": "remove"})), |w, _| w.refresh()),
            )
        });
        r.add_suffix(&b);
        e.add_row(&r);
        g.add(&e);
    }
    page.add(&g);
    page.upcast()
}

fn own_limits(w: &Rc<Win>, m: &Value, everyone: &Value) {
    let d = adw::AlertDialog::new(Some(&format!("Limits for {}", text(m, "display"))), None);
    let g = adw::PreferencesGroup::new();
    let same = adw::SwitchRow::builder()
        .title(if yes(m, "host") { "No limits, as host" } else { "The same as everyone" })
        .active(!yes(m, "own_limits"))
        .build();
    g.add(&same);
    let g2 = adw::PreferencesGroup::new();
    let read = limit_rows(&g2, if yes(m, "own_limits") { &m["limits"] } else { everyone }, Rc::new(|| {}));
    same.bind_property("active", &g2, "sensitive").sync_create().invert_boolean().build();
    let b = gtk::Box::new(gtk::Orientation::Vertical, 14);
    b.append(&g);
    b.append(&g2);
    d.set_extra_child(Some(&b));
    d.add_responses(&[("no", "Cancel"), ("yes", "Save")]);
    d.set_response_appearance("yes", adw::ResponseAppearance::Suggested);
    let (w2, id) = (w.clone(), m["id"].clone());
    d.connect_response(Some("yes"), move |_, _| {
        let (id, l) = (id.clone(), if same.is_active() { Value::Null } else { read() });
        w2.act(None, move || ask("member", json!({"id": id, "do": "limits", "limits": l})), |w, _| w.refresh())
    });
    d.present(Some(&w.win));
}

pub fn space(w: &Rc<Win>, s: &Value, set: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let (people, free) = (num(s, "members").max(1), num(s, "free") + num(s, "bytes"));
    let g = group("What each person can store", "Someone who is over a new limit keeps what they have, but can't add more.");
    let sum = gtk::Label::builder().wrap(true).xalign(0.0).margin_top(10).build();
    let read: Rc<RefCell<Option<Reader>>> = Rc::default();
    let (r2, s2) = (read.clone(), sum.clone());
    let show: Rc<dyn Fn()> = Rc::new(move || {
        let Some(read) = r2.borrow().clone() else { return };
        s2.remove_css_class("poor");
        s2.set_label(&match worst_case(people, read()["total_mb"].as_u64()) {
            Some(n) => {
                if n > free {
                    s2.add_css_class("poor");
                }
                format!("If all {people} members fill their space, that's {} of the {} available on this computer.", size(n), size(free))
            }
            None => format!(
                "Without a limit, one person can fill the {} available on this computer. Host stops uploads before the drive is full.",
                size(free)
            ),
        });
    });
    *read.borrow_mut() = Some(limit_rows(&g, &set["limits"], show.clone()));
    show();
    g.add(&sum);
    page.add(&g);
    let g = group(
        "Kinds of video",
        "Videos are kept as they are, so only kinds that browsers can play make sense. Where a photo or video was made is always removed.",
    );
    let have: Vec<&str> = set["video_types"].as_array().into_iter().flatten().filter_map(|x| x.as_str()).collect();
    let mut kinds = vec![];
    for (k, t, sub) in [
        ("h264", "H.264", "Most phones and cameras. Plays everywhere"),
        ("hevc", "H.265 (HEVC)", "Newer phones set to \"high efficiency\". Many computers can't play it"),
        ("av1", "AV1", "Newest and smallest. Older iPhones can't play it"),
        ("vp9", "VP9", "Rare in MP4 files"),
    ] {
        let r = adw::SwitchRow::builder().title(t).subtitle(sub).active(have.contains(&k)).build();
        g.add(&r);
        kinds.push((k, r));
    }
    page.add(&g);
    let g = adw::PreferencesGroup::new();
    let b = main_button("Save");
    let w2 = w.clone();
    b.connect_clicked(move |b| {
        let l = read.borrow().as_ref().map(|r| r()).unwrap_or_default();
        let k: Vec<&str> = kinds.iter().filter(|k| k.1.is_active()).map(|k| k.0).collect();
        let v = json!({"limits": l, "video_types": k});
        w2.act(Some(b), move || ask("change", v), |w, _| w.say("Saved"))
    });
    g.add(&b);
    page.add(&g);
    page.upcast()
}

fn text_box(t: &str, height: i32) -> (gtk::Frame, gtk::TextView) {
    let v = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .height_request(height)
        .build();
    v.buffer().set_text(t);
    (gtk::Frame::builder().child(&v).build(), v)
}

pub fn look(w: &Rc<Win>, set: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group("The site", "Members design their own pages. This is the front door and everything around them.");
    let name = adw::EntryRow::builder().title("Name").text(text(set, "name")).build();
    let tag = adw::EntryRow::builder().title("One line about it").text(text(set, "tagline")).build();
    let color = gtk::ColorDialogButton::new(Some(gtk::ColorDialog::builder().with_alpha(false).build()));
    color.set_valign(gtk::Align::Center);
    if let Ok(c) = gtk::gdk::RGBA::parse(text(set, "accent")) {
        color.set_rgba(&c);
    }
    let r = row("Highlight color", "Phosphor green unless you pick another");
    r.add_suffix(&color);
    g.add(&name);
    g.add(&tag);
    g.add(&r);
    page.add(&g);
    let g = group("House rules", "Everyone sees these before joining, and at the bottom of every page.");
    let (f, rules) = text_box(text(set, "rules"), 150);
    g.add(&f);
    let b = main_button("Save");
    let w2 = w.clone();
    b.connect_clicked(move |b| {
        let (t, c) = (rules.buffer(), color.rgba());
        let hex = |f: f32| (f * 255.0).round() as u8;
        let v = json!({"name": name.text().as_str(), "tagline": tag.text().as_str(), "rules": t.text(&t.start_iter(), &t.end_iter(), false).as_str(),
            "accent": format!("#{:02x}{:02x}{:02x}", hex(c.red()), hex(c.green()), hex(c.blue()))});
        w2.act(Some(b), move || ask("change", v), |w, _| w.say("Saved"))
    });
    g.add(&b);
    page.add(&g);
    page.upcast()
}

pub fn address(w: &Rc<Win>, s: &Value, set: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let (now, a) = (&set["address"], &s["address_state"]);
    let g = group("Now", "");
    let r = row(text(s, "url"), if text(a, "message").is_empty() { "Working" } else { text(a, "message") });
    r.add_prefix(&dot(if yes(a, "problem") {
        "serious"
    } else if yes(s, "ready") {
        "fine"
    } else {
        "unknown"
    }));
    if a["cert_until"].is_i64() {
        r.set_subtitle(&esc(&format!("Padlock valid until {}. It renews by itself. {}", when(&a["cert_until"]), text(a, "message"))));
    }
    if yes(a, "problem") {
        let b = button("Try again", "");
        let w2 = w.clone();
        b.connect_clicked(move |b| w2.act(Some(b), || ask("address_retry", json!({})), |w, _| w.say("Trying again. This can take two minutes.")));
        r.add_suffix(&b);
    }
    g.add(&r);
    page.add(&g);

    let g = group("Name", "");
    let kinds = ["No name of its own", "A free name from deSEC", "A free name from DuckDNS", "A domain I look after myself"];
    let keys = ["none", "desec", "duckdns", "manual"];
    let kind = adw::ComboRow::builder()
        .title("Kind")
        .model(&gtk::StringList::new(&kinds))
        .selected(keys.iter().position(|k| *k == text(now, "dns")).unwrap_or(0) as u32)
        .build();
    let about = gtk::Label::builder().wrap(true).xalign(0.0).margin_top(12).margin_bottom(12).build();
    let name = adw::EntryRow::builder().title("Name").text(text(now, "name")).build();
    let key = adw::PasswordEntryRow::builder()
        .title(if yes(now, "has_token") { "Key (saved; leave empty to keep it)" } else { "Key from your account there" })
        .build();
    let site = button("Open their website", "");
    site.set_halign(gtk::Align::Start);
    g.add(&kind);
    g.add(&name);
    g.add(&key);
    g.add(&about);
    g.add(&site);
    page.add(&g);

    let g = group("Who can reach it?", "");
    let reaches = ["home", "tailscale", "public"];
    let first = gtk::CheckButton::new();
    let mut checks = vec![];
    for (i, (t, sub)) in [
        ("My home network", "Nothing is open to the internet."),
        ("My Tailscale network", "From anywhere, for devices in your Tailscale. Nothing is open to the internet."),
        ("Anyone who knows the address", "Family only taps a link. Needs a name, ports 80 and 443 passed on by your router, and more care: this computer can be found by strangers. People still can't join without an invite."),
    ]
    .iter()
    .enumerate()
    {
        let c = if i == 0 { first.clone() } else { gtk::CheckButton::builder().group(&first).build() };
        c.set_valign(gtk::Align::Center);
        c.set_active(text(now, "reach") == reaches[i]);
        let r = row(t, sub);
        r.add_prefix(&c);
        r.set_activatable_widget(Some(&c));
        g.add(&r);
        checks.push(c);
    }
    page.add(&g);

    let ports = group("Ports", "Only change these when another program on this computer already uses 80 or 443.");
    let port = |t: &str, k: &str| {
        adw::SpinRow::builder().title(t).adjustment(&gtk::Adjustment::new(num(now, k) as f64, 1.0, 65535.0, 1.0, 10.0, 0.0)).build()
    };
    let (http, https) = (port("HTTP", "http_port"), port("HTTPS", "https_port"));
    ports.add(&http);
    ports.add(&https);

    let (n2, k2, a2, s2) = (name.clone(), key.clone(), about.clone(), site.clone());
    let update = move |i: u32| {
        n2.set_visible(i > 0);
        k2.set_visible(i == 1 || i == 2);
        s2.set_visible(i == 1 || i == 2);
        a2.set_label(match i {
            1 => "deSEC is a nonprofit in Berlin. Names look like smith-family.dedyn.io and are free. Make an account on their website, create the name, and copy the key (\"token\") they show you. A domain of your own can be kept there too. Host does the rest: it points the name here, keeps it pointed here, and gets the padlock (HTTPS), even for a site that only works at home.",
            2 => "DuckDNS gives free names like smith-family.duckdns.org. You sign in there with an account from another company, such as GitHub or Google. Copy the \"token\" from the top of their page. Host does the rest.",
            3 => "For a domain you've registered anywhere. Make an A record there that points to your internet address. Host gets the padlock through port 80, so this works only for a public site.",
            _ => "The site uses this computer's own name, which works at home. There's no padlock, so use it only on a network you trust.",
        });
    };
    update(kind.selected());
    kind.connect_selected_notify(move |k| update(k.selected()));
    let (w2, k2) = (w.clone(), kind.clone());
    site.connect_clicked(move |_| w2.browse(if k2.selected() == 1 { "https://desec.io" } else { "https://www.duckdns.org" }));

    let b = main_button("Use this address");
    let (w2, old) = (w.clone(), text(s, "url").to_string());
    b.connect_clicked(move |b| {
        let i = kind.selected() as usize;
        let reach = checks.iter().position(|c| c.is_active()).map(|i| reaches[i]).unwrap_or("home");
        let v = json!({"reach": reach, "dns": keys[i], "name": if i == 0 { String::new() } else { name.text().to_string() }, "token": key.text().as_str(), "http_port": http.value() as u16, "https_port": https.value() as u16});
        let (b2, old) = (b.clone(), old.clone());
        let save = move |w: &Rc<Win>, sure: bool| {
            w.act(Some(&b2), move || set_address(v, sure).and_then(|_| status()), move |w, s| {
                if text(&s, "url") != old {
                    w.say("The address changed. Invites that are still open need the new link: make them again.");
                }
                w.go("overview")
            })
        };
        if reach == "public" && i > 0 {
            w2.ask_first(
                "Open this computer to the internet?",
                "Phosphor Host is a beta. It has been tested against common attacks, but nobody outside the project has reviewed its security yet.\n\nIf you go on: keep this computer updated, make backups, and don't use the PC that holds your private files. A spare computer or a rented server is better.",
                "Open it",
                true,
                move |w| save(w, true),
            );
        } else {
            save(&w2, false);
        }
    });
    ports.add(&b);
    page.add(&ports);
    page.upcast()
}

pub fn safety(w: &Rc<Win>, s: &Value, set: &Value, journal: &Value) -> gtk::Widget {
    let page = adw::PreferencesPage::new();
    let g = group("Joining", "");
    let mail = adw::SwitchRow::builder()
        .title("Let people ask to join with an email address")
        .subtitle("Off by default. Host then stores email addresses, and strangers can send you requests. Nobody gets in until you let them. No emails are sent, so the addresses aren't checked.")
        .active(text(set, "signup") == "email")
        .build();
    let (w2, busy) = (w.clone(), Rc::new(Cell::new(false)));
    mail.connect_active_notify(move |r| {
        if busy.replace(false) {
            return;
        }
        let (on, r, busy) = (r.is_active(), r.clone(), busy.clone());
        crate::work(move || ask("change", json!({"signup": if on { "email" } else { "invite" }})), {
            let w = w2.clone();
            move |x: Result<Value, String>| match x {
                Ok(_) => w.say(if on { "People can ask to join now" } else { "Only invites now" }),
                Err(e) => {
                    busy.set(true);
                    r.set_active(!on);
                    w.tell("That didn't work", &e)
                }
            }
        });
    });
    g.add(&mail);
    page.add(&g);

    let g = group("Backup", "One encrypted file with everything: accounts, pages, photos, videos. Host reads it back after saving to be sure it's whole. Keep a copy on another device.");
    for (t, sub, label, op) in [
        ("Make a backup", "Choose where, and a passphrase", "Back up", 0),
        ("Check a backup", "Unpacks it on the side and looks at everything. Changes nothing", "Check", 1),
        ("Restore a backup", "Puts it in place of the site as it is now", "Restore", 2),
    ] {
        let r = row(t, sub);
        let b = button(label, "");
        let w2 = w.clone();
        b.connect_clicked(move |_| backup_dialog(&w2, op));
        r.add_suffix(&b);
        g.add(&r);
    }
    page.add(&g);

    let g = group("If something is wrong", "");
    let r = row("Sign everyone out", "On every device, you included");
    let b = button("Sign out", "");
    let w2 = w.clone();
    b.connect_clicked(move |_| {
        w2.ask_first("Sign everyone out?", "Nothing is lost. People sign in again with their password.", "Sign out", false, |w| {
            w.act(None, || ask("signout_all", json!({})), |w, _| w.say("Everyone was signed out"))
        })
    });
    r.add_suffix(&b);
    g.add(&r);
    let r = row("Stop the service", "Closes the site and the firewall doors Host opened, also after a restart. Nothing is deleted");
    let b = button("Stop", "destructive-action");
    let w2 = w.clone();
    b.connect_clicked(move |_| {
        w2.ask_first("Stop the service?", "The site is gone until you set it up again here. Your data stays.", "Stop", true, |w| {
            w.act(
                None,
                || {
                    helper(&["firewall", "close"])?;
                    helper(&["service", "stop"])
                },
                |w, _| w.refresh(),
            )
        })
    });
    r.add_suffix(&b);
    g.add(&r);
    page.add(&g);

    let g = group("What's protecting it", "");
    let public = text(&set["address"], "reach") == "public";
    let https = text(s, "url").starts_with("https");
    for (good, t, sub) in [
        (
            !public,
            if public { "Open to the internet" } else { "Not open to the internet" },
            if public { "Strangers can find the front door. They can't get in without an invite" } else { "Only the network you chose can reach it" },
        ),
        (
            https,
            if https { "Encrypted (HTTPS)" } else { "Not encrypted" },
            if https { "Nobody in between can read along" } else { "Fine at home. Get a free name under Address for the padlock" },
        ),
        (
            text(set, "signup") == "invite",
            if text(set, "signup") == "invite" { "Invite only" } else { "Email sign-up is on" },
            "Every invite works once, for 24 hours",
        ),
    ] {
        let r = row(t, sub);
        r.add_prefix(&dot(if good { "fine" } else { "problem" }));
        g.add(&r);
    }
    page.add(&g);

    let g = group("Journal", "What was done here. It doesn't record who looks at what.");
    let e = adw::ExpanderRow::builder().title("Latest").build();
    for v in journal.as_array().into_iter().flatten().take(50) {
        e.add_row(&row(text(v, "what"), &when(&v["at"])));
    }
    g.add(&e);
    page.add(&g);
    page.upcast()
}

fn backup_dialog(w: &Rc<Win>, op: u8) {
    let w2 = w.clone();
    let chosen = move |r: Result<gtk::gio::File, glib::Error>| {
        let Some(path) = r.ok().and_then(|f| f.path()) else { return };
        let d = adw::AlertDialog::new(
            Some("Passphrase"),
            Some(match op {
                0 => "At least 12 characters. Without it nobody can open the backup, you included. Write it down.",
                1 => "The passphrase this backup was made with.",
                _ => "The passphrase this backup was made with. The site is replaced by the backup, and everyone has to sign in again.",
            }),
        );
        let g = adw::PreferencesGroup::new();
        let (p, q) = (
            adw::PasswordEntryRow::builder().title("Passphrase").build(),
            adw::PasswordEntryRow::builder().title("Once more").visible(op == 0).build(),
        );
        g.add(&p);
        g.add(&q);
        d.set_extra_child(Some(&g));
        d.add_responses(&[("no", "Cancel"), ("yes", ["Back up", "Check", "Restore"][op as usize])]);
        d.set_response_appearance("yes", if op == 2 { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
        d.set_response_enabled("yes", false);
        let (d2, p2, q2) = (d.clone(), p.clone(), q.clone());
        let check = move || {
            d2.set_response_enabled("yes", if op == 0 { p2.text().chars().count() >= 12 && p2.text() == q2.text() } else { !p2.text().is_empty() })
        };
        let c = check.clone();
        p.connect_changed(move |_| c());
        q.connect_changed(move |_| check());
        let w = w2.clone();
        d.connect_response(Some("yes"), move |_, _| {
            let (path, pass) = (path.clone(), p.text().to_string());
            w.say("Working. Large sites take a while; you can keep using the window.");
            if op == 0 {
                w.act(
                    None,
                    move || backup(&path, &pass),
                    |w, n| w.tell("Backup saved", &format!("{}, read back and found whole. Keep a copy on another device.", size(n))),
                );
            } else {
                w.act(
                    None,
                    move || {
                        let v = check_backup(&path, &pass, false)?;
                        if op == 2 {
                            check_backup(&path, &pass, true)?;
                        }
                        Ok(v)
                    },
                    move |w, v| {
                        let what = format!("{}: {} members, {} photos and videos.", text(&v, "name"), v["members"], v["files"]);
                        w.tell(if op == 2 { "Restored" } else { "This backup is whole" }, &what);
                        w.refresh();
                    },
                );
            }
        });
        d.present(Some(&w2.win));
    };
    let date = glib::DateTime::now_local().and_then(|d| d.format("%Y-%m-%d")).map(|s| s.to_string()).unwrap_or_default();
    let f = gtk::FileDialog::builder().title(if op == 0 { "Save the backup" } else { "Choose a backup" }).build();
    if op == 0 {
        f.set_initial_name(Some(&format!("phosphor-host-{date}.age")));
        f.save(Some(&w.win), gtk::gio::Cancellable::NONE, chosen);
    } else {
        f.open(Some(&w.win), gtk::gio::Cancellable::NONE, chosen);
    }
}

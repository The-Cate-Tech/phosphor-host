// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! phosphor-host in a terminal: everything the window does, also over SSH on a server
//! without a desktop. Without a command it opens the window.

use phosphor_host::*;
use serde_json::{json, Value};
use std::io::{IsTerminal, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;

const HELP: &str = "phosphor-host: run your own small social site (beta)

  phosphor-host                      open the window
  phosphor-host setup [NAME]         first start: service, firewall, name
  phosphor-host status               is it running, and where

  phosphor-host invite [NOTE]        an invite: one person, one use, 24 hours
      --host                         ... for a second host account
      --hours N                      ... that ends sooner (1 to 24)
  phosphor-host invites              list them
  phosphor-host revoke NUMBER        withdraw one

  phosphor-host members              list everyone
  phosphor-host approve NAME         let someone in who asked by email, or was suspended
  phosphor-host suspend NAME
  phosphor-host remove NAME          delete a member and everything they posted
  phosphor-host reset NAME           a one-use link to choose a new password
  phosphor-host limits [NAME] [photos=N] [videos=N] [minutes=N] [video-mb=N] [total-mb=N]
                                     N can be \"none\" for no limit

  phosphor-host address home | tailscale
  phosphor-host address NAME desec|duckdns|own home|tailscale|public

  phosphor-host backup FILE          encrypted with a passphrase
  phosphor-host check-backup FILE    unpack it on the side and see if it's whole
  phosphor-host restore FILE
  phosphor-host pause | resume       close the site for a while, open it again
  phosphor-host sign-out-all
  phosphor-host journal              what was done here
  phosphor-host start | stop         the service itself";

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

fn say_yes(q: &str) -> Result<(), String> {
    print!("{q} Type yes to go on: ");
    let _ = std::io::stdout().flush();
    let mut l = String::new();
    std::io::stdin().read_line(&mut l).map_err(|e| e.to_string())?;
    if l.trim().eq_ignore_ascii_case("yes") {
        Ok(())
    } else {
        Err("Nothing was changed.".into())
    }
}

fn hidden(q: &str) -> Result<String, String> {
    // For scripts, such as a nightly backup from a systemd timer.
    if let Ok(p) = std::env::var("PHOSPHOR_HOST_PASSPHRASE") {
        return Ok(p);
    }
    rpassword::prompt_password(q).map_err(|e| e.to_string())
}

fn qr(link: &str) {
    if !std::io::stdout().is_terminal() {
        return;
    }
    let Ok(q) = qrcodegen::QrCode::encode_text(link, qrcodegen::QrCodeEcc::Low) else { return };
    let n = q.size();
    for y in (-2..n + 2).step_by(2) {
        let l: String = (-2..n + 2)
            .map(|x| match (q.get_module(x, y), q.get_module(x, y + 1)) {
                (true, true) => ' ',
                (true, false) => '\u{2584}',
                (false, true) => '\u{2580}',
                (false, false) => '\u{2588}',
            })
            .collect();
        println!("  {l}");
    }
}

fn member(name: &str) -> Result<Value, String> {
    let all = ask("members", json!({}))?;
    all.as_array()
        .and_then(|a| a.iter().find(|m| text(m, "username").eq_ignore_ascii_case(name)))
        .cloned()
        .ok_or(format!("There's no member called {name}."))
}

fn lim(v: &Value) -> String {
    v.as_u64().map(|n| n.to_string()).unwrap_or("no limit".into())
}

fn when(t: &Value) -> String {
    let t = t.as_i64().unwrap_or(0) as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe { libc::localtime_r(&t, &mut tm) };
    format!("{:02}/{:02}/{} {:02}:{:02}", tm.tm_mon + 1, tm.tm_mday, tm.tm_year + 1900, tm.tm_hour, tm.tm_min)
}

fn show_invite(v: &Value, host: bool) {
    println!("\n  {}\n", text(v, "link"));
    qr(text(v, "link"));
    println!("\n  Or typed by hand: {}\n\n  It works once{}.", text(v, "code"), if host { ", and makes a HOST account" } else { "" });
}

fn go(a: &[String]) -> Result<(), String> {
    let arg = |i: usize| a.get(i).map(|s| s.as_str());
    let need = |i: usize, what: &str| arg(i).ok_or(format!("{what} is missing. See: phosphor-host --help"));
    match a[0].as_str() {
        "setup" => {
            if status().is_ok_and(|s| s["configured"] == json!(true)) {
                return Err("The site is already set up. See: phosphor-host status".into());
            }
            let tail = a[1..].join(" ");
            let name = if tail.is_empty() { "Our Place" } else { &tail };
            let s = first_setup(name, "A small corner of the web for people we know", "home")?;
            println!("{name} is running at {}\nNow make your own account with this invite:", text(&s, "url"));
            show_invite(&ask("invite", json!({"note": "You, the host", "host": true}))?, true);
        }
        "status" => {
            let s = status()?;
            let a = &s["address_state"];
            println!("Phosphor Host {} (beta)", text(&s, "version"));
            let state = if s["configured"] != json!(true) {
                "not set up yet"
            } else if s["paused"] == json!(true) {
                "paused"
            } else if s["ready"] == json!(true) {
                "open"
            } else {
                "not ready"
            };
            println!("Site:     {state}\nAddress:  {}", text(&s, "url"));
            if !text(a, "message").is_empty() {
                println!("          {}", text(a, "message"));
            }
            if a["cert_until"].is_i64() {
                println!("Padlock:  valid until {}, renews by itself", when(&a["cert_until"]));
            }
            println!("Members:  {} ({} waiting), {} open reports", s["members"], s["pending"], s["reports"]);
            println!("Space:    {} used, {} free", size(s["bytes"].as_u64().unwrap_or(0)), size(s["free"].as_u64().unwrap_or(0)));
        }
        "invite" => {
            let (mut host, mut hours, mut note, mut i) = (false, 24, vec![], 1);
            while let Some(x) = arg(i) {
                match x {
                    "--host" => host = true,
                    "--hours" => {
                        i += 1;
                        hours = arg(i).and_then(|h| h.parse().ok()).filter(|h| (1..=24).contains(h)).ok_or("--hours takes a number from 1 to 24")?;
                    }
                    x => note.push(x),
                }
                i += 1;
            }
            show_invite(&ask("invite", json!({"note": note.join(" "), "host": host, "hours": hours}))?, host);
        }
        "invites" => {
            for v in ask("invites", json!({}))?.as_array().into_iter().flatten() {
                println!("{:>4}  {:<8} until {}  {} {}", v["id"], text(v, "state"), when(&v["expires"]), text(v, "note"), text(v, "used_by"));
            }
        }
        "revoke" => {
            let id: i64 = need(1, "The invite's number")?.parse().map_err(|_| "That isn't a number.")?;
            ask("invite_revoke", json!({"id": id}))?;
            println!("Withdrawn.");
        }
        "members" => {
            for m in ask("members", json!({}))?.as_array().into_iter().flatten() {
                println!(
                    "{:<20} {:<10} {:>4} photos {:>3} videos {:>8}  {}{}",
                    text(m, "username"),
                    text(m, "state"),
                    m["photos"],
                    m["videos"],
                    size(m["bytes"].as_u64().unwrap_or(0)),
                    text(m, "display"),
                    if m["host"] == json!(true) { " (host)" } else { "" }
                );
            }
        }
        x @ ("approve" | "suspend" | "remove" | "reset") => {
            let m = member(need(1, "The member's name")?)?;
            if x == "remove" {
                say_yes(&format!("This deletes {} and everything they posted. It can't be undone.", text(&m, "username")))?;
            }
            let r = ask("member", json!({"id": m["id"], "do": x}))?;
            match x {
                "reset" => println!("Give this link to {}. It works once, for 24 hours:\n\n  {}\n", text(&m, "display"), text(&r, "link")),
                _ => println!("Done."),
            }
        }
        "limits" => {
            let named = arg(1).filter(|x| !x.contains('='));
            let m = named.map(member).transpose()?;
            let mut l = match &m {
                Some(m) => m["limits"].clone(),
                None => ask("settings", json!({}))?["limits"].clone(),
            };
            let mut changed = false;
            for p in a[1..].iter().filter(|x| x.contains('=')) {
                let (k, v) = p.split_once('=').unwrap_or_default();
                let k = match k {
                    "photos" | "videos" => k,
                    "minutes" => "video_minutes",
                    "video-mb" => "video_mb",
                    "total-mb" => "total_mb",
                    _ => return Err(format!("{k} isn't a limit. See: phosphor-host --help")),
                };
                l[k] = if v == "none" { Value::Null } else { json!(v.parse::<u32>().map_err(|_| format!("{v} isn't a number"))?) };
                changed = true;
            }
            if changed {
                match &m {
                    Some(m) => ask("member", json!({"id": m["id"], "do": "limits", "limits": l}))?,
                    None => ask("change", json!({"limits": l}))?,
                };
            }
            println!(
                "{}: {} photos, {} videos, {} minutes and {} MB each, {} MB in all",
                named.unwrap_or("Everyone"),
                lim(&l["photos"]),
                lim(&l["videos"]),
                lim(&l["video_minutes"]),
                lim(&l["video_mb"]),
                lim(&l["total_mb"])
            );
        }
        "address" => {
            let old = ask("settings", json!({}))?["address"].clone();
            let mut v = json!({"http_port": old["http_port"], "https_port": old["https_port"], "dns": "none"});
            let mut sure = false;
            match need(1, "home, tailscale or a name")? {
                r @ ("home" | "tailscale") => v["reach"] = json!(r),
                name => {
                    v["name"] = json!(name);
                    v["dns"] = json!(match need(2, "The name service (desec, duckdns or own)")? {
                        "own" => "manual",
                        s @ ("desec" | "duckdns") => s,
                        _ => return Err("The name service is desec, duckdns or own.".into()),
                    });
                    v["reach"] = json!(need(3, "Who can reach it (home, tailscale or public)")?);
                    if v["dns"] != json!("manual") {
                        v["token"] = json!(rpassword::prompt_password("Key from your account there (it isn't shown; empty keeps the old one): ")
                            .map_err(|e| e.to_string())?);
                    }
                    if v["reach"] == json!("public") {
                        say_yes("Anyone on the internet will be able to knock on this computer's door. Phosphor Host is a beta and hasn't had an outside security review.")?;
                        sure = true;
                    }
                }
            }
            set_address(v, sure)?;
            println!("Saved. The site is at {}\nphosphor-host status shows how far it is.", text(&status()?, "url"));
        }
        "backup" => {
            let f = need(1, "The file to save to")?;
            let p = hidden("Passphrase for this backup (without it nobody can open it, you included): ")?;
            if p.chars().count() < 12 {
                return Err("Please use at least 12 characters.".into());
            }
            if std::env::var("PHOSPHOR_HOST_PASSPHRASE").is_err() && hidden("Once more: ")? != p {
                return Err("Those weren't the same.".into());
            }
            let n = backup(Path::new(f), &p)?;
            println!("Saved and checked: {f} ({}). Keep a copy on another device.", size(n));
        }
        x @ ("check-backup" | "restore") => {
            let f = need(1, "The backup file")?;
            let p = hidden("Passphrase: ")?;
            let v = check_backup(Path::new(f), &p, false)?;
            println!("This backup is whole: {}, {} members, {} photos and videos.", text(&v, "name"), v["members"], v["files"]);
            if v["lost"].as_u64().unwrap_or(0) > 0 {
                println!("{} files were being deleted while it was made and aren't in it.", v["lost"]);
            }
            if x == "restore" {
                say_yes("This replaces the whole site with the backup. Everyone has to sign in again.")?;
                check_backup(Path::new(f), &p, true)?;
                println!("Restored. The site from before is kept in /var/lib/phosphor-host/before-restore until the next restore.");
            }
        }
        x @ ("pause" | "resume") => {
            ask(x, json!({}))?;
            println!(
                "{}",
                if x == "pause" { "The site is closed. Nobody can see anything until: phosphor-host resume" } else { "The site is open again." }
            );
        }
        "sign-out-all" => {
            ask("signout_all", json!({}))?;
            println!("Everyone has to sign in again.");
        }
        "journal" => {
            for v in ask("journal", json!({}))?.as_array().into_iter().flatten().rev() {
                println!("{}  {}", when(&v["at"]), text(v, "what"));
            }
        }
        x @ ("start" | "stop") => {
            helper(&["service", x])?;
            println!("Done.");
        }
        x => return Err(format!("{x}? See: phosphor-host --help")),
    }
    Ok(())
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    match a.first().map(|s| s.as_str()) {
        None => {
            let screen = std::env::var_os("WAYLAND_DISPLAY").is_some() || std::env::var_os("DISPLAY").is_some();
            let window = "/usr/libexec/phosphor-host-window";
            if screen && Path::new(window).exists() {
                let e = std::process::Command::new(window).exec();
                eprintln!("The window can't be opened: {e}");
                std::process::exit(1);
            }
            println!("{HELP}");
        }
        Some("--help" | "-h" | "help") => println!("{HELP}"),
        Some("--version") => println!("phosphor-host {VERSION}"),
        _ => {
            if let Err(e) = go(&a) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
    }
}

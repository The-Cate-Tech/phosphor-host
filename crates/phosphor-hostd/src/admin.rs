// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The dashboard's side door: a socket on this computer, never on the network. One JSON
//! line in, one JSON line out. Only root and the people named in the owner file may use
//! it; the kernel tells us who is asking.

use crate::state::*;
use crate::{address, auth, backup, page, web};
use rusqlite::params;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

pub const OWNERS: &str = "/etc/phosphor-host/owner";

fn allowed(uid: u32) -> bool {
    let file = std::env::var("PHOSPHOR_HOST_OWNERS").unwrap_or(OWNERS.into());
    uid == 0 || std::fs::read_to_string(file).is_ok_and(|s| s.lines().any(|l| l.trim().parse() == Ok(uid)))
}

/// Serve the socket. A message on `again` means the service should start over with its new settings.
pub async fn serve(app: Arc<App>, l: tokio::net::UnixListener, again: UnboundedSender<()>) {
    loop {
        let Ok((s, _)) = l.accept().await else { continue };
        let ok = s.peer_cred().is_ok_and(|c| allowed(c.uid()));
        let (app, again) = (app.clone(), again.clone());
        let Ok(mut s) = s.into_std() else { continue };
        tokio::task::spawn_blocking(move || {
            let _ = s.set_nonblocking(false);
            let _ = s.set_read_timeout(Some(Duration::from_secs(60)));
            let _ = s.set_write_timeout(Some(Duration::from_secs(60)));
            if !ok {
                let _ = writeln!(s, "{}", json!({"error": "You aren't this site's owner on this computer."}));
                return;
            }
            let Ok(copy) = s.try_clone() else { return };
            let mut r = BufReader::new(copy);
            let mut line = String::new();
            if (&mut r).take(256 << 10).read_line(&mut line).is_err() {
                return;
            }
            let q: Value = serde_json::from_str(&line).unwrap_or_default();
            let (a, restart) = match answer(&app, &q, &mut r, &mut s) {
                Ok(Some((v, restart))) => (json!({"ok": v}), restart),
                Ok(None) => return,
                Err(e) => (json!({"error": e}), false),
            };
            let _ = writeln!(s, "{a}");
            if restart {
                std::thread::sleep(Duration::from_millis(300));
                let _ = again.send(());
            }
        });
    }
}

pub fn site_url(s: &Settings) -> String {
    let a = &s.address;
    let port = |p: u16, usual: u16| if p == usual { String::new() } else { format!(":{p}") };
    if !a.name.is_empty() {
        return format!("https://{}{}", a.name, port(a.https_port, 443));
    }
    let host = match a.reach {
        Reach::Tailscale => address::tailscale_ip().map(|i| i.to_string()).unwrap_or_else(web::hostname),
        _ => format!("{}.local", web::hostname().split('.').next().unwrap_or_default()),
    };
    format!("http://{host}{}", port(a.http_port, 80))
}

fn text<'a>(q: &'a Value, k: &str) -> &'a str {
    q[k].as_str().unwrap_or_default()
}

type Reply = Result<Option<(Value, bool)>, String>;

fn answer(app: &Arc<App>, q: &Value, r: &mut impl Read, s: &mut UnixStream) -> Reply {
    let db = |e: rusqlite::Error| format!("The database said: {e}");
    let fine = |v: Value| Ok(Some((v, false)));
    match text(q, "op") {
        "status" => {
            let set = app.settings();
            let (free, total) = app.disk();
            let a = app.address_state.lock().unwrap_or_else(|e| e.into_inner()).clone();
            let (members, pending, reports, bytes, photos, videos): (i64, i64, i64, i64, i64, i64) = app
                .db()
                .query_row(
                    "SELECT (SELECT count(*) FROM members WHERE state='active'),(SELECT count(*) FROM members WHERE state='pending'),
                     (SELECT count(*) FROM reports WHERE done=0),(SELECT coalesce(sum(bytes),0) FROM media),
                     (SELECT count(*) FROM media WHERE kind='photo'),(SELECT count(*) FROM media WHERE kind='video')",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .map_err(db)?;
            let hosts: i64 = app.db().query_row("SELECT count(*) FROM members WHERE host=1 AND state='active'", [], |r| r.get(0)).map_err(db)?;
            let needs_cert = !set.address.name.is_empty() && address::cert_until(app).is_none();
            fine(json!({"version": env!("CARGO_PKG_VERSION"), "configured": set.configured, "paused": set.paused, "url": site_url(&set),
                "ready": set.configured && !set.paused && !needs_cert, "address_state": a, "members": members, "pending": pending, "hosts": hosts, "reports": reports,
                "bytes": bytes, "photos": photos, "videos": videos, "free": free, "total": total,
                "tailscale": address::tailscale_ip().map(|i| i.to_string()), "home": address::home_ip().map(|i| i.to_string())}))
        }
        "settings" => {
            let mut v = serde_json::to_value(app.settings()).map_err(|e| e.to_string())?;
            // The key for the name service goes in, never out.
            let has = !text(&v["address"], "token").is_empty();
            v["address"]["token"] = json!("");
            v["address"]["has_token"] = json!(has);
            fine(v)
        }
        "change" => {
            let fresh = app.change(|n| {
                let was = n.configured;
                if let Some(v) = q["name"].as_str() {
                    n.name = page::line(v, 40);
                    if n.name.is_empty() {
                        return Err("The site needs a name.".into());
                    }
                }
                if let Some(v) = q["tagline"].as_str() {
                    n.tagline = page::line(v, 120);
                }
                if let Some(v) = q["rules"].as_str() {
                    n.rules = page::text(v, 4000);
                }
                if let Some(v) = q["accent"].as_str() {
                    if !page::is_color(v) {
                        return Err("That isn't a color.".into());
                    }
                    n.accent = v.to_lowercase();
                }
                if let Some(v) = q["signup"].as_str() {
                    if v != "invite" && v != "email" {
                        return Err("Sign-up is by invite or by email.".into());
                    }
                    n.signup = v.into();
                }
                if let Some(v) = q.get("limits") {
                    n.limits = serde_json::from_value(v.clone()).map_err(|_| "Those limits don't make sense.")?;
                }
                if let Some(v) = q["video_types"].as_array() {
                    n.video_types = ["h264", "hevc", "av1", "vp9"].iter().filter(|t| v.iter().any(|x| x == *t)).map(|t| t.to_string()).collect();
                    if n.video_types.is_empty() {
                        return Err("Pick at least one kind of video, or set the number of videos to 0.".into());
                    }
                }
                n.configured = true;
                Ok(!was)
            })?;
            app.journal("Settings changed");
            Ok(Some((json!(true), fresh)))
        }
        "address" => {
            let old = app.settings().address;
            let mut a: Address = serde_json::from_value(q["address"].clone()).map_err(|_| "That address isn't complete.")?;
            a.token = a.token.trim().to_string();
            if a.token.is_empty() && a.dns == old.dns {
                a.token = old.token.clone();
            }
            if a.token.len() > 200 || !a.token.bytes().all(|b| b.is_ascii_graphic()) {
                return Err("That key has characters in it that don't belong there. Copy it again.".into());
            }
            if a.dns == Dns::None {
                (a.name, a.token) = (String::new(), String::new());
                if a.reach == Reach::Public {
                    return Err("A public site needs a name, so that it can have a certificate.".into());
                }
            } else {
                a.name = address::check_name(&a.name, a.dns)?;
                if a.dns == Dns::Manual {
                    a.token = String::new();
                    if a.reach != Reach::Public {
                        return Err("With records you manage yourself, Let's Encrypt has to reach this computer, so the site must be public. For a private site use a deSEC name.".into());
                    }
                } else if a.token.is_empty() {
                    return Err("The key from your account with the name service is missing.".into());
                }
            }
            if a.reach == Reach::Public && q["understood"] != json!(true) {
                return Err("Making the site public has to be confirmed.".into());
            }
            if a.http_port == a.https_port || a.http_port == 0 || a.https_port == 0 {
                return Err("The two ports have to be different.".into());
            }
            if a.reach == Reach::Tailscale && address::tailscale_ip().is_none() {
                return Err("Tailscale isn't connected on this computer. Connect it first, then try again.".into());
            }
            app.change(|n| {
                n.address = a;
                n.configured = true;
                Ok(())
            })?;
            app.journal("The site's address changed");
            Ok(Some((json!(true), true)))
        }
        "address_retry" => {
            app.address_kick.notify_one();
            fine(json!(true))
        }
        "invite" => {
            let note = page::line(text(q, "note"), 60);
            let host = q["host"] == json!(true);
            let (id, code) = auth::new_invite(&app.db(), &note, q["hours"].as_i64().unwrap_or(24), host).map_err(db)?;
            app.journal(&format!("Invite {id} made{}", if host { " for a host account" } else { "" }));
            let url = site_url(&app.settings());
            fine(json!({"id": id, "code": code, "link": format!("{url}/join#{code}")}))
        }
        "invites" => {
            let d = app.db();
            let mut p = d.prepare("SELECT id,note,host,created,expires,used,used_by,revoked FROM invites ORDER BY id DESC LIMIT 100").map_err(db)?;
            let v: Vec<Value> = p
                .query_map([], |r| {
                    let (expires, used, revoked): (i64, Option<i64>, bool) = (r.get(4)?, r.get(5)?, r.get(7)?);
                    let state = if used.is_some() { "used" } else if revoked { "revoked" } else if expires <= now() { "expired" } else { "open" };
                    Ok(json!({"id": r.get::<_, i64>(0)?, "note": r.get::<_, String>(1)?, "host": r.get::<_, bool>(2)?, "created": r.get::<_, i64>(3)?, "expires": expires, "used_by": r.get::<_, Option<String>>(6)?, "state": state}))
                })
                .map_err(db)?
                .flatten()
                .collect();
            fine(json!(v))
        }
        "invite_revoke" => {
            let id = q["id"].as_i64().unwrap_or(0);
            app.db().execute("UPDATE invites SET revoked=1 WHERE id=?1 AND used IS NULL", [id]).map_err(db)?;
            app.journal(&format!("Invite {id} withdrawn"));
            fine(json!(true))
        }
        "members" => {
            let all = members(&app.db(), "ORDER BY state='pending' DESC, display COLLATE NOCASE");
            let v: Vec<Value> = all
                .iter()
                .map(|m| {
                    let (photos, videos, bytes) = crate::site::used(app, m.id);
                    json!({"id": m.id, "username": m.username, "display": m.display, "host": m.host, "state": m.state, "email": m.email, "created": m.created,
                        "photos": photos, "videos": videos, "bytes": bytes, "limits": app.limits_of(m), "own_limits": m.limits.is_some()})
                })
                .collect();
            fine(json!(v))
        }
        "member" => {
            let id = q["id"].as_i64().unwrap_or(0);
            let m = member_by(&app.db(), "id=?1", &id).ok_or("That member is gone.")?;
            let last = |what: &str| -> Result<(), String> {
                let n: i64 = app.db().query_row("SELECT count(*) FROM members WHERE host=1 AND state='active'", [], |r| r.get(0)).map_err(db)?;
                if m.host && m.state == "active" && n <= 1 {
                    Err(format!("This is the only host account, so it can't be {what}."))
                } else {
                    Ok(())
                }
            };
            let mut out = json!(true);
            match text(q, "do") {
                "approve" => {
                    app.db().execute("UPDATE members SET state='active' WHERE id=?1", [id]).map_err(db)?;
                    app.journal_of(&m.username, "{} was let in");
                }
                "suspend" => {
                    last("suspended")?;
                    let d = app.db();
                    d.execute("UPDATE members SET state='suspended' WHERE id=?1", [id]).map_err(db)?;
                    d.execute("DELETE FROM sessions WHERE member=?1", [id]).map_err(db)?;
                    drop(d);
                    app.journal_of(&m.username, "{} was suspended");
                }
                "remove" => {
                    last("removed")?;
                    remove_member(app, id)?;
                    app.journal("A member was removed");
                }
                "limits" => {
                    let l: Option<Limits> = serde_json::from_value(q["limits"].clone()).map_err(|_| "Those limits don't make sense.")?;
                    let l = l.map(|l| serde_json::to_string(&l)).transpose().map_err(|e| e.to_string())?;
                    app.db().execute("UPDATE members SET limits=?2 WHERE id=?1", params![id, l]).map_err(db)?;
                    app.journal_of(&m.username, "Limits of {} changed");
                }
                "reset" => {
                    let code = auth::new_reset(&app.db(), id).map_err(db)?;
                    app.journal_of(&m.username, "New-password link made for {}");
                    out = json!({"code": code, "link": format!("{}/reset#{code}", site_url(&app.settings()))});
                }
                _ => return Err("Unknown request.".into()),
            }
            fine(out)
        }
        "pause" | "resume" => {
            let on = text(q, "op") == "pause";
            app.change(|n| {
                n.paused = on;
                Ok(())
            })?;
            app.journal(if on { "The site was paused" } else { "The site is open again" });
            fine(json!(true))
        }
        "signout_all" => {
            app.db().execute("DELETE FROM sessions", []).map_err(db)?;
            app.journal("Everyone was signed out");
            fine(json!(true))
        }
        "journal" => {
            let d = app.db();
            let mut p = d.prepare("SELECT at,replace(what,'{}',coalesce(who,'')) FROM journal ORDER BY id DESC LIMIT 200").map_err(db)?;
            let v: Vec<Value> =
                p.query_map([], |r| Ok(json!({"at": r.get::<_, i64>(0)?, "what": r.get::<_, String>(1)?}))).map_err(db)?.flatten().collect();
            fine(json!(v))
        }
        "backup" => {
            writeln!(s, "{}", json!({"ok": true})).map_err(|e| e.to_string())?;
            if let Err(e) = backup::write(app, std::io::BufWriter::with_capacity(1 << 20, &mut *s)) {
                eprintln!("backup: {e}"); // the missing end tells the other side
            } else {
                app.journal("A backup was made");
            }
            Ok(None)
        }
        "check_backup" | "restore" => {
            let real = text(q, "op") == "restore";
            let f = if real { backup::restore(app, r)? } else { backup::verify(app, r)? };
            Ok(Some((json!({"name": f.name, "members": f.members, "files": f.files, "lost": f.lost}), real)))
        }
        _ => Err("Unknown request. The dashboard and the service may be different versions; restarting the service helps.".into()),
    }
}

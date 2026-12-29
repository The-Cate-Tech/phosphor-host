// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Backups: the database, consistent as of one moment, and every photo and video, as a
//! plain tar stream over the local socket. The dashboard encrypts it before it's saved.

use crate::auth::{hex, random};
use crate::state::*;
use rusqlite::Connection;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp(app: &App) -> Result<Temp, String> {
    let t = Temp(app.data.join("tmp").join(hex(&random::<16>())));
    std::fs::create_dir_all(t.0.join("media")).map_err(|e| e.to_string())?;
    Ok(t)
}

pub fn write(app: &App, out: impl Write) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    let t = temp(app)?;
    let copy = t.0.join("host.db");
    app.db().execute("VACUUM INTO ?1", [copy.to_string_lossy()]).map_err(|e| e.to_string())?;
    let mut tar = tar::Builder::new(out);
    tar.append_path_with_name(&copy, "host.db").map_err(e)?;
    let ids: Vec<String> = {
        let c = Connection::open(&copy).map_err(|e| e.to_string())?;
        let mut q = c.prepare("SELECT id FROM media").map_err(|e| e.to_string())?;
        let v = q.query_map([], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
        v
    };
    for id in ids {
        for v in ["full", "thumb", "mp4"] {
            // A file a member deletes meanwhile is simply left out.
            if let Ok(mut f) = std::fs::File::open(app.media_path(&id, v)) {
                tar.append_file(format!("media/{id}.{v}"), &mut f).map_err(e)?;
            }
        }
    }
    let mut h = tar::Header::new_gnu();
    h.set_size(0);
    h.set_mode(0o600);
    h.set_cksum();
    tar.append_data(&mut h, "complete", std::io::empty()).map_err(e)?;
    tar.into_inner().map_err(e)?.flush().map_err(e)
}

pub struct Found {
    pub members: i64,
    pub files: usize,
    pub name: String,
    pub lost: usize,
}

fn media_name(n: &str) -> bool {
    n.strip_prefix("media/").and_then(|n| n.split_once('.')).is_some_and(|(id, v)| {
        id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) && ["full", "thumb", "mp4"].contains(&v)
    })
}

/// Unpack into a folder of its own and look at everything before trusting any of it.
fn unpack(app: &App, from: impl Read, to: &Path) -> Result<Found, String> {
    const BAD: &str = "This backup is damaged or not complete.";
    let (mut done, mut have) = (false, HashSet::new());
    let mut tar = tar::Archive::new(from);
    for f in tar.entries().map_err(|_| BAD)? {
        let mut f = f.map_err(|_| BAD)?;
        let name = f.path().map_err(|_| BAD)?.to_string_lossy().to_string();
        if name == "complete" {
            done = true;
            break;
        }
        if !f.header().entry_type().is_file() || !(name == "host.db" || media_name(&name)) {
            return Err("This isn't a Phosphor Host backup.".into());
        }
        if !app.room_for(f.size()) {
            return Err("There isn't enough free space to unpack this backup.".into());
        }
        let mut out = std::fs::File::create_new(to.join(&name)).map_err(|_| BAD)?;
        std::io::copy(&mut f, &mut out).map_err(|_| BAD)?;
        have.insert(name);
    }
    if !done || !have.contains("host.db") {
        return Err(BAD.into());
    }
    let c = open_db(&to.join("host.db")).map_err(|e| format!("The backup's database can't be used: {e}"))?;
    let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).map_err(|_| BAD)?;
    if ok != "ok" {
        return Err(BAD.into());
    }
    let rows: Vec<(String, String)> = {
        let mut q = c.prepare("SELECT id,kind FROM media").map_err(|_| BAD)?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).map_err(|_| BAD)?.flatten().collect();
        v
    };
    let mut lost = 0;
    for (id, kind) in &rows {
        if !have.contains(&format!("media/{id}.{}", if kind == "video" { "mp4" } else { "full" })) {
            lost += 1;
            c.execute("DELETE FROM media WHERE id=?1", [id]).map_err(|_| BAD)?;
        }
    }
    let members = c.query_row("SELECT count(*) FROM members", [], |r| r.get(0)).map_err(|_| BAD)?;
    let body: String = c.query_row("SELECT body FROM settings", [], |r| r.get(0)).map_err(|_| BAD)?;
    let name = serde_json::from_str::<Settings>(&body).map_err(|_| BAD)?.name;
    // Old sign-ins and unused invites don't come back to life.
    c.execute_batch("DELETE FROM sessions; DELETE FROM resets; UPDATE invites SET revoked=1 WHERE used IS NULL; PRAGMA wal_checkpoint(TRUNCATE);")
        .map_err(|_| BAD)?;
    drop(c);
    Ok(Found { members, files: rows.len() - lost, name, lost })
}

pub fn verify(app: &App, from: impl Read) -> Result<Found, String> {
    let t = temp(app)?;
    unpack(app, from, &t.0)
}

/// Put a backup in place of the site. What was there before is kept in "before-restore"
/// until the next restore. The service has to start again afterwards.
pub fn restore(app: &App, from: impl Read) -> Result<Found, String> {
    let t = temp(app)?;
    let found = unpack(app, from, &t.0)?;
    let e = |e: std::io::Error| format!("The backup is fine, but putting it in place failed: {e}");
    let old = app.data.join("before-restore");
    let db = app.db(); // nobody writes from here on
    let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
    let _ = std::fs::remove_dir_all(&old);
    std::fs::create_dir_all(&old).map_err(e)?;
    std::fs::rename(app.data.join("host.db"), old.join("host.db")).map_err(e)?;
    std::fs::rename(app.data.join("media"), old.join("media")).map_err(e)?;
    for f in ["host.db-wal", "host.db-shm"] {
        let _ = std::fs::remove_file(app.data.join(f));
    }
    std::fs::rename(t.0.join("host.db"), app.data.join("host.db")).map_err(e)?;
    std::fs::rename(t.0.join("media"), app.data.join("media")).map_err(e)?;
    Ok(found)
}

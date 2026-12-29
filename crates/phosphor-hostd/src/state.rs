// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Settings, the database, and everything shared between requests.

use crate::throttle::Throttle;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use tokio::sync::{Notify, Semaphore};

pub const DAY: i64 = 86_400;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Limits {
    /// None means no limit.
    pub photos: Option<u32>,
    pub videos: Option<u32>,
    pub video_minutes: Option<u32>,
    pub video_mb: Option<u32>,
    pub total_mb: Option<u32>,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { photos: Some(100), videos: Some(5), video_minutes: Some(10), video_mb: Some(500), total_mb: Some(3000) }
    }
}

impl Limits {
    pub const NONE: Limits = Limits { photos: None, videos: None, video_minutes: None, video_mb: None, total_mb: None };
}

/// Who can reach the site.
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Reach {
    /// Devices on the same network.
    #[default]
    Home,
    /// Devices on the host's Tailscale network.
    Tailscale,
    /// Anyone who knows the address.
    Public,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Dns {
    #[default]
    None,
    /// desec.io: free names under dedyn.io, or a domain of your own kept there.
    Desec,
    /// duckdns.org: free names under duckdns.org.
    Duckdns,
    /// The host looks after the records themselves.
    Manual,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Address {
    pub reach: Reach,
    /// Empty: no name of its own, only this computer's name on the network.
    pub name: String,
    pub dns: Dns,
    pub token: String,
    pub http_port: u16,
    pub https_port: u16,
}

impl Default for Address {
    fn default() -> Self {
        Address { reach: Reach::Home, name: String::new(), dns: Dns::None, token: String::new(), http_port: 80, https_port: 443 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub configured: bool,
    pub name: String,
    pub tagline: String,
    pub accent: String,
    pub rules: String,
    /// "invite" or "email". Email sign-ups always wait for the host's approval.
    pub signup: String,
    pub video_types: Vec<String>,
    pub limits: Limits,
    pub address: Address,
    pub paused: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            configured: false,
            name: "Our Place".into(),
            tagline: "A small corner of the web for people we know".into(),
            accent: "#4ade80".into(),
            rules: "Be kind. Ask before you post a photo of someone else. What's shared here stays here.".into(),
            signup: "invite".into(),
            video_types: vec!["h264".into(), "av1".into(), "vp9".into()],
            limits: Limits::default(),
            address: Address::default(),
            paused: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Member {
    pub id: i64,
    pub username: String,
    pub display: String,
    pub host: bool,
    pub state: String,
    pub created: i64,
    pub email: Option<String>,
    pub limits: Option<Limits>,
    pub avatar: Option<String>,
    pub page: String,
}

pub struct App {
    pub data: PathBuf,
    db: Mutex<Connection>,
    settings: RwLock<Settings>,
    pub throttle: Throttle,
    /// Password hashing uses a lot of memory on purpose, so only a few at a time.
    pub hashing: Semaphore,
    /// One picture is decoded at a time, for the same reason.
    pub pictures: Semaphore,
    pub address_state: Mutex<AddressState>,
    pub address_kick: Notify,
    /// Answers for Let's Encrypt's web check: token -> answer.
    pub acme_answers: Mutex<HashMap<String, String>>,
    pub dummy_hash: String,
    /// Uploads being received, so parallel ones can't slip past the limits: member -> bytes.
    pub incoming: Mutex<HashMap<i64, u64>>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AddressState {
    pub ip: Option<String>,
    pub cert_until: Option<i64>,
    pub message: String,
    pub problem: bool,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS settings(id INTEGER PRIMARY KEY CHECK(id=1), body TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS members(
  id INTEGER PRIMARY KEY AUTOINCREMENT, username TEXT NOT NULL UNIQUE COLLATE NOCASE, display TEXT NOT NULL,
  email TEXT UNIQUE COLLATE NOCASE, pass TEXT NOT NULL, recovery TEXT, host INTEGER NOT NULL DEFAULT 0,
  state TEXT NOT NULL DEFAULT 'active', created INTEGER NOT NULL, limits TEXT, avatar TEXT, page TEXT NOT NULL DEFAULT '{}');
CREATE TABLE IF NOT EXISTS sessions(
  hash TEXT PRIMARY KEY, member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
  created INTEGER NOT NULL, seen INTEGER NOT NULL, device TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS invites(
  id INTEGER PRIMARY KEY AUTOINCREMENT, hash TEXT NOT NULL UNIQUE, note TEXT NOT NULL, host INTEGER NOT NULL DEFAULT 0,
  created INTEGER NOT NULL, expires INTEGER NOT NULL, used INTEGER, used_by TEXT, revoked INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS resets(
  hash TEXT PRIMARY KEY, member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE, expires INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS media(
  id TEXT PRIMARY KEY, member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE, kind TEXT NOT NULL,
  bytes INTEGER NOT NULL, caption TEXT NOT NULL DEFAULT '', seconds INTEGER, created INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS media_member ON media(member, kind, created);
CREATE TABLE IF NOT EXISTS posts(
  id INTEGER PRIMARY KEY AUTOINCREMENT, member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
  body TEXT NOT NULL, media TEXT REFERENCES media(id) ON DELETE SET NULL, created INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS comments(
  id INTEGER PRIMARY KEY AUTOINCREMENT, member INTEGER NOT NULL REFERENCES members(id) ON DELETE CASCADE,
  page INTEGER REFERENCES members(id) ON DELETE CASCADE, post INTEGER REFERENCES posts(id) ON DELETE CASCADE,
  body TEXT NOT NULL, approved INTEGER NOT NULL DEFAULT 1, created INTEGER NOT NULL);
CREATE INDEX IF NOT EXISTS comments_post ON comments(post);
CREATE INDEX IF NOT EXISTS comments_page ON comments(page);
CREATE TABLE IF NOT EXISTS reports(
  id INTEGER PRIMARY KEY AUTOINCREMENT, reporter INTEGER REFERENCES members(id) ON DELETE SET NULL,
  link TEXT NOT NULL, reason TEXT NOT NULL, created INTEGER NOT NULL, done INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS journal(id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, what TEXT NOT NULL, who TEXT);
"#;

pub fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000; PRAGMA secure_delete=ON;",
    )?;
    let version: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    if version > 1 {
        return Err(rusqlite::Error::InvalidParameterName("this site was last used with a newer Phosphor Host".into()));
    }
    c.execute_batch(SCHEMA)?;
    c.execute_batch("PRAGMA user_version=1;")?;
    Ok(c)
}

impl App {
    pub fn open(data: &Path) -> Result<Arc<App>, String> {
        for d in ["media", "tmp", "certs"] {
            std::fs::create_dir_all(data.join(d)).map_err(|e| format!("can't make {}: {e}", data.join(d).display()))?;
        }
        // Uploads that were cut off by a restart.
        if let Ok(rd) = std::fs::read_dir(data.join("tmp")) {
            for f in rd.flatten() {
                let _ = if f.path().is_dir() { std::fs::remove_dir_all(f.path()) } else { std::fs::remove_file(f.path()) };
            }
        }
        let db = open_db(&data.join("host.db")).map_err(|e| format!("can't open the site's database: {e}"))?;
        let body: Option<String> = db.query_row("SELECT body FROM settings WHERE id=1", [], |r| r.get(0)).optional().map_err(|e| e.to_string())?;
        let settings = match body {
            Some(b) => serde_json::from_str(&b).map_err(|e| format!("the settings can't be read: {e}"))?,
            None => Settings::default(),
        };
        Ok(Arc::new(App {
            data: data.to_path_buf(),
            db: Mutex::new(db),
            settings: RwLock::new(settings),
            throttle: Throttle::default(),
            hashing: Semaphore::new(2),
            pictures: Semaphore::new(1),
            address_state: Mutex::default(),
            address_kick: Notify::new(),
            acme_answers: Mutex::default(),
            dummy_hash: crate::auth::hash_password("nobody has this password"),
            incoming: Mutex::default(),
        }))
    }

    pub fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn change<T>(&self, f: impl FnOnce(&mut Settings) -> Result<T, String>) -> Result<T, String> {
        let mut s = self.settings.write().unwrap_or_else(|e| e.into_inner());
        let mut next = s.clone();
        let out = f(&mut next)?;
        let body = serde_json::to_string(&next).map_err(|e| e.to_string())?;
        self.db()
            .execute("INSERT INTO settings(id,body) VALUES(1,?1) ON CONFLICT(id) DO UPDATE SET body=?1", [body])
            .map_err(|e| format!("couldn't save the settings: {e}"))?;
        *s = next;
        Ok(out)
    }

    pub fn journal(&self, what: &str) {
        let _ = self.db().execute("INSERT INTO journal(at,what) VALUES(?1,?2)", params![now(), what]);
    }

    /// "{}" stands for the member's name, which is kept apart so it can go when they do.
    pub fn journal_of(&self, who: &str, what: &str) {
        let _ = self.db().execute("INSERT INTO journal(at,what,who) VALUES(?1,?2,?3)", params![now(), what, who]);
    }

    pub fn media_path(&self, id: &str, variant: &str) -> PathBuf {
        self.data.join("media").join(format!("{id}.{variant}"))
    }

    pub fn delete_media(&self, id: &str) {
        let _ = self.db().execute("DELETE FROM media WHERE id=?1", [id]);
        for v in ["full", "thumb", "mp4"] {
            let _ = std::fs::remove_file(self.media_path(id, v));
        }
    }

    pub fn limits_of(&self, m: &Member) -> Limits {
        match (&m.limits, m.host) {
            (Some(l), _) => l.clone(),
            (None, true) => Limits::NONE,
            (None, false) => self.settings().limits,
        }
    }

    /// Free and total bytes where the site's files are.
    pub fn disk(&self) -> (u64, u64) {
        use std::os::unix::ffi::OsStrExt;
        let Ok(p) = std::ffi::CString::new(self.data.as_os_str().as_bytes()) else { return (0, 0) };
        let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(p.as_ptr(), &mut s) } != 0 {
            return (0, 0);
        }
        (s.f_bavail * s.f_frsize, s.f_blocks * s.f_frsize)
    }

    /// Always leave the computer room to breathe: 2 GB or 5 percent, whichever is more.
    pub fn room_for(&self, bytes: u64) -> bool {
        let (free, total) = self.disk();
        free > bytes + (2u64 << 30).max(total / 20)
    }
}

const MEMBER: &str = "SELECT id,username,display,host,state,created,email,limits,avatar,page FROM members";

fn member_row(r: &rusqlite::Row) -> rusqlite::Result<Member> {
    let limits: Option<String> = r.get(7)?;
    Ok(Member {
        id: r.get(0)?,
        username: r.get(1)?,
        display: r.get(2)?,
        host: r.get(3)?,
        state: r.get(4)?,
        created: r.get(5)?,
        email: r.get(6)?,
        limits: limits.and_then(|l| serde_json::from_str(&l).ok()),
        avatar: r.get(8)?,
        page: r.get(9)?,
    })
}

pub fn member_by(c: &Connection, clause: &str, key: &dyn rusqlite::ToSql) -> Option<Member> {
    c.query_row(&format!("{MEMBER} WHERE {clause}"), [key], member_row).optional().ok().flatten()
}

pub fn members(c: &Connection, clause: &str) -> Vec<Member> {
    let Ok(mut q) = c.prepare(&format!("{MEMBER} {clause}")) else { return vec![] };
    q.query_map([], member_row).map(|rows| rows.flatten().collect()).unwrap_or_default()
}

/// Remove a member and every file they put here.
pub fn remove_member(app: &App, id: i64) -> Result<(), String> {
    let files: Vec<String> = {
        let mut db = app.db();
        let tx = db.transaction().map_err(|e| e.to_string())?;
        let ids = {
            let mut q = tx.prepare("SELECT id FROM media WHERE member=?1").map_err(|e| e.to_string())?;
            let v = q.query_map([id], |r| r.get(0)).map_err(|e| e.to_string())?.flatten().collect();
            v
        };
        tx.execute("UPDATE journal SET who='A former member' WHERE who=(SELECT username FROM members WHERE id=?1)", [id])
            .map_err(|e| e.to_string())?;
        tx.execute("UPDATE invites SET used_by=NULL, note='' WHERE used_by=(SELECT username FROM members WHERE id=?1)", [id])
            .map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM members WHERE id=?1", [id]).map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        // Deleted text also has to leave the write-ahead log.
        let _ = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
        ids
    };
    for f in files {
        app.delete_media(&f);
    }
    Ok(())
}

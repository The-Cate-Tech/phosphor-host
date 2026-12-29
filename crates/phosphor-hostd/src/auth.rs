// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! Invites, passwords and sessions. Codes and session keys are stored only as hashes:
//! a stolen database can't be used to sign in.

use crate::state::{member_by, now, App, Member, DAY};
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};
use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system has no random numbers");
    b
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn digest(s: &str) -> String {
    hex(&Sha256::digest(s.as_bytes()))
}

/// 125 random bits as five groups of five, without letters that look alike (no I, L, O, U).
pub fn new_code() -> String {
    const ABC: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
    let b = random::<25>();
    let s: Vec<char> = b.iter().map(|x| ABC[(x & 31) as usize] as char).collect();
    s.chunks(5).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join("-")
}

/// Forgive spaces, dashes, small letters and look-alikes when a code is typed by hand.
pub fn tidy_code(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() {
            'I' | 'L' => '1',
            'O' => '0',
            c => c,
        })
        .take(64)
        .collect()
}

fn argon() -> Argon2<'static> {
    // OWASP's recommendation for Argon2id: 19 MiB, 2 passes.
    Argon2::new(Algorithm::Argon2id, Version::V0x13, Params::new(19 * 1024, 2, 1, None).expect("fixed parameters"))
}

pub fn hash_password(p: &str) -> String {
    argon().hash_password_with_salt(p.as_bytes(), &random::<16>()).expect("hashing").to_string()
}

fn verify(p: &str, hash: &str) -> bool {
    argon2::PasswordHash::new(hash).is_ok_and(|h| argon().verify_password(p.as_bytes(), &h).is_ok())
}

pub async fn hash_slowly(app: &App, p: String) -> String {
    let _turn = app.hashing.acquire().await;
    tokio::task::spawn_blocking(move || hash_password(&p)).await.expect("hashing")
}

pub fn username_problem(u: &str) -> Option<&'static str> {
    if !(3..=20).contains(&u.len()) || !u.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_') {
        return Some("A username has 3 to 20 small letters, numbers or underscores.");
    }
    // A number alone is how pages refer to a member's id.
    if !u.starts_with(|c: char| c.is_ascii_lowercase()) {
        return Some("A username starts with a letter.");
    }
    if ["admin", "administrator", "host", "root", "system", "phosphor", "support", "moderator"].contains(&u) {
        return Some("That username is reserved. Please pick another.");
    }
    None
}

pub fn password_problem(p: &str, username: &str, site: &str) -> Option<&'static str> {
    if p.chars().count() < 12 {
        return Some("Please use at least 12 characters. Three or four unrelated words work well.");
    }
    if p.len() > 256 {
        return Some("That password is too long.");
    }
    let low = p.to_lowercase();
    let mut letters: Vec<char> = low.chars().collect();
    letters.sort_unstable();
    letters.dedup();
    if letters.len() < 5 {
        return Some("That password repeats itself too much.");
    }
    let mut rest = low.clone();
    for w in [username, &site.to_lowercase(), "password", "letmein", "welcome", "qwertyuiop", "qwerty", "iloveyou", "123456789", "12345", "admin"] {
        if w.len() > 2 {
            rest = rest.replace(w, "");
        }
    }
    if rest.chars().count() < 6 {
        return Some("That password is easy to guess: it's mostly your name, the site's name or a very common password.");
    }
    None
}

pub fn new_invite(c: &Connection, note: &str, hours: i64, host: bool) -> rusqlite::Result<(i64, String)> {
    let code = new_code();
    let t = now();
    c.execute(
        "INSERT INTO invites(hash,note,host,created,expires) VALUES(?1,?2,?3,?4,?5)",
        params![digest(&tidy_code(&code)), note, host, t, t + hours.clamp(1, 24) * 3600],
    )?;
    Ok((c.last_insert_rowid(), code))
}

pub fn invite_ok(c: &Connection, code: &str) -> bool {
    c.query_row("SELECT 1 FROM invites WHERE hash=?1 AND used IS NULL AND revoked=0 AND expires>?2", params![digest(&tidy_code(code)), now()], |_| {
        Ok(())
    })
    .optional()
    .ok()
    .flatten()
    .is_some()
}

pub enum JoinError {
    Invite,
    Taken,
    Broken,
}

/// Using up the invite and making the account are one step: either both happen or
/// neither does, so one code can never make two accounts.
pub fn join(c: &mut Connection, code: &str, username: &str, display: &str, pass: &str, recovery: &str) -> Result<i64, JoinError> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(|_| JoinError::Broken)?;
    let hash = digest(&tidy_code(code));
    let used = tx
        .execute("UPDATE invites SET used=?2, used_by=?3 WHERE hash=?1 AND used IS NULL AND revoked=0 AND expires>?2", params![hash, now(), username])
        .map_err(|_| JoinError::Broken)?;
    if used != 1 {
        return Err(JoinError::Invite);
    }
    let host: bool = tx.query_row("SELECT host FROM invites WHERE hash=?1", [&hash], |r| r.get(0)).map_err(|_| JoinError::Broken)?;
    tx.execute(
        "INSERT INTO members(username,display,pass,recovery,host,created) VALUES(?1,?2,?3,?4,?5,?6)",
        params![username, display, pass, digest(&tidy_code(recovery)), host, now()],
    )
    .map_err(|_| JoinError::Taken)?;
    let id = tx.last_insert_rowid();
    tx.commit().map_err(|_| JoinError::Broken)?;
    Ok(id)
}

/// Check a password. Takes as long for a name that doesn't exist, so names can't be probed.
pub async fn check(app: &App, login: &str, password: String) -> Option<Member> {
    let found: Option<(i64, String)> = app
        .db()
        .query_row("SELECT id,pass FROM members WHERE username=?1 OR email=?1", [login], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .ok()
        .flatten();
    let hash = found.as_ref().map(|f| f.1.clone()).unwrap_or_else(|| app.dummy_hash.clone());
    let _turn = app.hashing.acquire().await;
    let good = tokio::task::spawn_blocking(move || verify(&password, &hash)).await.unwrap_or(false);
    match (good, found) {
        (true, Some((id, _))) => member_by(&app.db(), "id=?1", &id),
        _ => None,
    }
}

const SESSION: i64 = 30 * DAY;

pub fn new_session(c: &Connection, member: i64, device: &str) -> rusqlite::Result<String> {
    let key = hex(&random::<32>());
    c.execute("DELETE FROM sessions WHERE seen<?1", [now() - SESSION])?;
    c.execute("INSERT INTO sessions(hash,member,created,seen,device) VALUES(?1,?2,?3,?3,?4)", params![digest(&key), member, now(), device])?;
    Ok(key)
}

pub fn session(c: &Connection, key: &str) -> Option<Member> {
    let hash = digest(key);
    let (id, seen): (i64, i64) = c
        .query_row("SELECT member,seen FROM sessions WHERE hash=?1 AND seen>?2", params![hash, now() - SESSION], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
        .ok()??;
    if now() - seen > DAY {
        let _ = c.execute("UPDATE sessions SET seen=?2 WHERE hash=?1", params![hash, now()]);
    }
    member_by(c, "id=?1", &id).filter(|m| m.state == "active")
}

/// One-use link the host can hand to a member who forgot both password and recovery code.
pub fn new_reset(c: &Connection, member: i64) -> rusqlite::Result<String> {
    let code = new_code();
    c.execute("DELETE FROM resets WHERE member=?1", [member])?;
    c.execute("INSERT INTO resets(hash,member,expires) VALUES(?1,?2,?3)", params![digest(&tidy_code(&code)), member, now() + DAY])?;
    Ok(code)
}

/// `code` is a recovery code or a reset code. Works once; the member gets a new recovery code.
pub fn reset(c: &mut Connection, username: &str, code: &str, pass: &str, recovery: &str) -> rusqlite::Result<bool> {
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let hash = digest(&tidy_code(code));
    let id: Option<i64> = tx
        .query_row(
            "SELECT id FROM members m WHERE username=?1 AND state='active' AND (recovery=?2 OR EXISTS(SELECT 1 FROM resets r WHERE r.member=m.id AND r.hash=?2 AND r.expires>?3))",
            params![username, hash, now()],
            |r| r.get(0),
        )
        .optional()?;
    let Some(id) = id else { return Ok(false) };
    tx.execute("UPDATE members SET pass=?2, recovery=?3 WHERE id=?1", params![id, pass, digest(&tidy_code(recovery))])?;
    tx.execute("DELETE FROM resets WHERE member=?1", [id])?;
    tx.execute("DELETE FROM sessions WHERE member=?1", [id])?;
    tx.commit()?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::open_db;

    fn db() -> Connection {
        open_db(std::path::Path::new(":memory:")).unwrap()
    }

    #[test]
    fn an_invite_works_once() {
        let mut c = db();
        let (_, code) = new_invite(&c, "Aunt May", 24, false).unwrap();
        assert!(invite_ok(&c, &code.to_lowercase().replace('-', " ")));
        assert!(join(&mut c, &code, "may", "May", "x", "R").is_ok());
        assert!(!invite_ok(&c, &code));
        assert!(matches!(join(&mut c, &code, "ben", "Ben", "x", "R"), Err(JoinError::Invite)));
    }

    #[test]
    fn a_taken_name_does_not_use_up_the_invite() {
        let mut c = db();
        let (_, a) = new_invite(&c, "", 24, false).unwrap();
        let (_, b) = new_invite(&c, "", 24, false).unwrap();
        assert!(join(&mut c, &a, "may", "May", "x", "R").is_ok());
        assert!(matches!(join(&mut c, &b, "MAY", "May", "x", "R"), Err(JoinError::Taken)));
        assert!(invite_ok(&c, &b));
    }

    #[test]
    fn an_invite_ends_after_a_day_or_when_revoked() {
        let mut c = db();
        let (id, code) = new_invite(&c, "", 9999, false).unwrap();
        let left: i64 = c.query_row("SELECT expires-created FROM invites WHERE id=?1", [id], |r| r.get(0)).unwrap();
        assert_eq!(left, DAY);
        c.execute("UPDATE invites SET expires=?1", [now() - 1]).unwrap();
        assert!(matches!(join(&mut c, &code, "may", "May", "x", "R"), Err(JoinError::Invite)));
        let (id, code) = new_invite(&c, "", 1, false).unwrap();
        c.execute("UPDATE invites SET revoked=1 WHERE id=?1", [id]).unwrap();
        assert!(!invite_ok(&c, &code));
    }

    #[test]
    fn two_people_with_one_code_at_the_same_moment() {
        let dir = std::env::temp_dir().join(format!("phosphor-host-race-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("host.db");
        let (_, code) = new_invite(&open_db(&path).unwrap(), "", 24, false).unwrap();
        let won: usize = std::thread::scope(|s| {
            let all: Vec<_> = (0..12)
                .map(|i| {
                    let (path, code) = (&path, &code);
                    s.spawn(move || join(&mut open_db(path).unwrap(), code, &format!("person{i}"), "P", "x", "R").is_ok() as usize)
                })
                .collect();
            all.into_iter().map(|t| t.join().unwrap()).sum()
        });
        let count: i64 = open_db(&path).unwrap().query_row("SELECT count(*) FROM members", [], |r| r.get(0)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!((won, count), (1, 1));
    }

    #[test]
    fn codes_are_not_kept() {
        let c = db();
        let (_, code) = new_invite(&c, "", 24, false).unwrap();
        let kept: String = c.query_row("SELECT hash FROM invites", [], |r| r.get(0)).unwrap();
        assert!(!kept.contains(&tidy_code(&code)) && kept.len() == 64);
        assert_eq!(tidy_code(&code).len(), 25);
    }

    #[test]
    fn recovery_works_once() {
        let mut c = db();
        let (_, code) = new_invite(&c, "", 24, false).unwrap();
        let id = join(&mut c, &code, "may", "May", "x", "AAAAA-BBBBB").ok().unwrap();
        new_session(&c, id, "d").unwrap();
        assert!(!reset(&mut c, "may", "wrong", "y", "N").unwrap());
        assert!(!reset(&mut c, "may", "", "y", "N").unwrap());
        assert!(reset(&mut c, "may", "aaaaabbbbb", "y", "CCCCC").unwrap());
        assert!(!reset(&mut c, "may", "AAAAA-BBBBB", "z", "N").unwrap());
        let open: i64 = c.query_row("SELECT count(*) FROM sessions", [], |r| r.get(0)).unwrap();
        assert_eq!(open, 0);
        let link = new_reset(&c, id).unwrap();
        assert!(reset(&mut c, "may", &link, "y", "N").unwrap());
        assert!(!reset(&mut c, "may", &link, "y", "N").unwrap());
    }

    #[test]
    fn a_suspended_member_is_signed_out() {
        let mut c = db();
        let (_, code) = new_invite(&c, "", 24, false).unwrap();
        let id = join(&mut c, &code, "may", "May", "x", "R").ok().unwrap();
        let key = new_session(&c, id, "d").unwrap();
        assert!(session(&c, &key).is_some());
        c.execute("UPDATE members SET state='suspended'", []).unwrap();
        assert!(session(&c, &key).is_none());
    }

    #[test]
    fn passwords() {
        assert!(password_problem("short", "may", "Our Place").is_some());
        assert!(password_problem("passwordpassword", "may", "Our Place").is_some());
        assert!(password_problem("aaaaaaaaaaaaaaaa", "may", "Our Place").is_some());
        assert!(password_problem("our place 12345", "may", "Our Place").is_some());
        assert!(password_problem("green candle river boat", "may", "Our Place").is_none());
        let h = hash_password("green candle river boat");
        assert!(h.starts_with("$argon2id$") && verify("green candle river boat", &h) && !verify("green candle river boa", &h));
    }
}

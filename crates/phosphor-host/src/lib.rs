// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! What the window and the terminal command share: talking to the service over its local
//! socket, asking the root helper for its few jobs, and encrypted backups.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

pub const APP_ID: &str = "io.github.the_cate_tech.PhosphorHost";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
const HELPER: &str = "/usr/libexec/phosphor-host-helper";

pub fn socket() -> String {
    std::env::var("PHOSPHOR_HOST_SOCKET").unwrap_or("/run/phosphor-host/admin.sock".into())
}

fn knock(q: &Value) -> Result<UnixStream, String> {
    let mut s = UnixStream::connect(socket()).map_err(|_| "The site's service isn't running.".to_string())?;
    s.write_all(format!("{q}\n").as_bytes()).map_err(|e| e.to_string())?;
    Ok(s)
}

fn read_answer(r: &mut impl BufRead) -> Result<Value, String> {
    let mut l = String::new();
    r.read_line(&mut l).map_err(|e| e.to_string())?;
    let v: Value = serde_json::from_str(&l).map_err(|_| "The service hung up. Its log may say why: journalctl -u phosphor-hostd".to_string())?;
    match v.get("error").and_then(|e| e.as_str()) {
        Some(e) => Err(e.to_string()),
        None => Ok(v["ok"].clone()),
    }
}

/// Ask the service something: `ask("status", json!({}))`.
pub fn ask(op: &str, mut more: Value) -> Result<Value, String> {
    more["op"] = json!(op);
    read_answer(&mut BufReader::new(knock(&more)?))
}

pub fn status() -> Result<Value, String> {
    ask("status", json!({}))
}

/// The service starts over after some changes; wait until it answers again.
pub fn wait_ready(what: impl Fn(&Value) -> bool) -> Result<Value, String> {
    let t = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(400));
        match status() {
            Ok(s) if what(&s) => return Ok(s),
            r if t.elapsed() > Duration::from_secs(25) => return r,
            _ => {}
        }
    }
}

pub fn helper(args: &[&str]) -> Result<(), String> {
    let mut c = if unsafe { libc::geteuid() } == 0 { Command::new(HELPER) } else { Command::new("pkexec") };
    if unsafe { libc::geteuid() } != 0 {
        c.arg(HELPER);
    }
    let o = c.args(args).stdin(std::process::Stdio::inherit()).output().map_err(|e| format!("couldn't ask for permission: {e}"))?;
    match o.status.code() {
        Some(0) => Ok(()),
        Some(126) => Err("You didn't give permission, so nothing was changed.".into()),
        Some(127) => Err("Permission was refused, or this account isn't an administrator.".into()),
        _ => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
    }
}

fn port(a: &Value, k: &str, d: u64) -> String {
    a[k].as_u64().unwrap_or(d).to_string()
}

/// Everything for a first start: service on, firewall open, name and address saved.
pub fn first_setup(name: &str, tagline: &str, reach: &str) -> Result<Value, String> {
    let a = json!({"reach": reach, "dns": "none", "http_port": 80, "https_port": 443});
    helper(&["setup", reach, "80", "443"])?;
    wait_ready(|_| true)?;
    ask("change", json!({"name": name, "tagline": tagline}))?;
    wait_ready(|s| s["configured"] == json!(true))?;
    ask("address", json!({"address": a}))?;
    let s = wait_ready(|s| s["ready"] == json!(true) && !s["address_state"]["ip"].is_null())?;
    if s["address_state"]["problem"] == json!(true) {
        return Err(s["address_state"]["message"].as_str().unwrap_or_default().to_string());
    }
    Ok(s)
}

/// Change where the site can be found, and the firewall with it.
pub fn set_address(a: Value, understood: bool) -> Result<(), String> {
    let old = ask("settings", json!({}))?["address"].clone();
    ask("address", json!({"address": a, "understood": understood}))?;
    let same = ["reach", "http_port", "https_port"].iter().all(|k| old[*k] == a[*k]);
    if !same {
        helper(&["firewall", a["reach"].as_str().unwrap_or("home"), &port(&a, "http_port", 80), &port(&a, "https_port", 443)])?;
    }
    wait_ready(|s| s["configured"] == json!(true)).map(|_| ())
}

fn secret(p: &str) -> age::secrecy::SecretString {
    age::secrecy::SecretString::from(p.to_string())
}

/// Save an encrypted backup. Written under another name first, so a file with the right
/// name is always a whole one.
pub fn backup(to: &Path, passphrase: &str) -> Result<u64, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let e = |e: std::io::Error| format!("The backup couldn't be saved: {e}");
    let mut r = BufReader::with_capacity(1 << 20, knock(&json!({"op": "backup"}))?);
    read_answer(&mut r)?;
    let part = to.with_file_name(format!(".{}.part", to.file_name().unwrap_or_default().to_string_lossy()));
    let result = (|| {
        let f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&part).map_err(e)?;
        let enc = age::Encryptor::with_user_passphrase(secret(passphrase));
        let mut w = enc.wrap_output(std::io::BufWriter::new(f)).map_err(e)?;
        std::io::copy(&mut r, &mut w).map_err(e)?;
        let f = w.finish().map_err(e)?.into_inner().map_err(|x| e(x.into_error()))?;
        f.sync_all().map_err(e)?;
        // The service only finishes the archive when everything went well; look before claiming so.
        check_backup(&part, passphrase, false)?;
        std::fs::rename(&part, to).map_err(e)?;
        Ok(std::fs::metadata(to).map_err(e)?.len())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Unpack a backup completely and compare it with its own list. With `restore`, put it in place.
pub fn check_backup(from: &Path, passphrase: &str, restore: bool) -> Result<Value, String> {
    let f = std::fs::File::open(from).map_err(|e| format!("That file can't be opened: {e}"))?;
    let d = age::Decryptor::new(BufReader::new(f)).map_err(|_| "This isn't a Phosphor Host backup.")?;
    let id = age::scrypt::Identity::new(secret(passphrase));
    let mut plain = d.decrypt(std::iter::once(&id as &dyn age::Identity)).map_err(|_| "That isn't the passphrase of this backup.")?;
    let mut s = knock(&json!({"op": if restore { "restore" } else { "check_backup" }}))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        // A changed or shortened file is noticed here, and the service never sees its end.
        let n = plain.read(&mut buf).map_err(|_| "This backup is damaged.")?;
        if n == 0 || s.write_all(&buf[..n]).is_err() {
            break; // the service may have said no already; its answer says why
        }
    }
    let _ = s.shutdown(std::net::Shutdown::Write);
    let v = read_answer(&mut BufReader::new(s))?;
    if restore {
        wait_ready(|_| true)?;
    }
    Ok(v)
}

pub fn size(b: u64) -> String {
    match b {
        0..1_000_000 => format!("{} KB", b / 1000),
        1_000_000..1_000_000_000 => format!("{} MB", b / 1_000_000),
        _ => format!("{:.1} GB", b as f64 / 1e9),
    }
}

/// How much disk everyone together could fill with these limits. None: no limit.
pub fn worst_case(members: u64, total_mb: Option<u64>) -> Option<u64> {
    total_mb.map(|t| t * 1_000_000 * members)
}

pub enum Update {
    Newest,
    Ready(String),
}

/// PackageKit's answer. It is the service behind GNOME Software and KDE Discover and holds the
/// repository's key, so an ordinary account gets a real answer from it (the suite's rule:
/// SOFTWARE-MANAGERS.md in The-Cate-Tech/phosphor-packages). `pkcon -p get-updates` exits with 5
/// when nothing is waiting and lists "Kind  name-version-release.arch (repository)" otherwise.
/// `None`: it couldn't be asked, so dnf gets the question.
pub fn read_packagekit(code: Option<i32>, out: &str) -> Option<Update> {
    match code {
        Some(5) => Some(Update::Newest),
        Some(0) => Some(
            out.split_whitespace()
                .find_map(|t| {
                    let v = t.strip_prefix("phosphor-host-")?;
                    if !v.starts_with(|c: char| c.is_ascii_digit()) {
                        return None;
                    }
                    let v = v.rsplit(':').next().unwrap_or(v);
                    Some(Update::Ready(v.split('-').next().unwrap_or(v).to_string()))
                })
                .unwrap_or(Update::Newest),
        ),
        _ => None,
    }
}

/// dnf run by an ordinary account skips a signed repository whose key isn't in that account's
/// cache, and still exits with 0. That must never read as "the newest".
pub fn dnf_skipped(err: &str) -> bool {
    err.contains("GPG") || err.contains("Ignoring repositories")
}

/// The software manager's updates page: Discover on KDE, GNOME Software elsewhere, whichever
/// of the two is installed.
pub fn open_software() -> bool {
    let gnome: (&str, &[&str]) = ("gnome-software", &["--mode=updates"]);
    let kde: (&str, &[&str]) = ("plasma-discover", &["--mode", "update"]);
    let on_kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.to_uppercase().contains("KDE"));
    let order = if on_kde { [kde, gnome] } else { [gnome, kde] };
    order.iter().any(|(app, args)| std::process::Command::new(app).args(*args).spawn().is_ok())
}

/// Ask the system's package service, then dnf, only when someone clicks. Installing is the
/// software manager's job.
pub fn check_update() -> Result<Update, String> {
    let pk = Command::new("pkcon").args(["-p", "get-updates"]).env("LC_ALL", "C").stdin(std::process::Stdio::null()).output();
    if let Some(u) = pk.ok().and_then(|o| read_packagekit(o.status.code(), &String::from_utf8_lossy(&o.stdout))) {
        return Ok(u);
    }
    let try_repo = |only: &[&str]| {
        Command::new("dnf")
            .args(["-q", "--assumeno", "check-update", "--refresh"])
            .args(only)
            .arg("phosphor-host")
            .env("LC_ALL", "C.UTF-8")
            .output()
            .map_err(|e| e.to_string())
    };
    let mut o = try_repo(&["--disablerepo=*", "--enablerepo=phosphor"])?;
    if !matches!(o.status.code(), Some(0 | 100)) {
        o = try_repo(&[])?;
    }
    if dnf_skipped(&String::from_utf8_lossy(&o.stderr)) {
        return Err("couldn\u{2019}t check from this account. Your software app shows any update".into());
    }
    match o.status.code() {
        Some(0) => Ok(Update::Newest),
        Some(100) => {
            let t = String::from_utf8_lossy(&o.stdout).to_string();
            let v = t.lines().find(|l| l.starts_with("phosphor-host")).and_then(|l| l.split_whitespace().nth(1)).unwrap_or("a newer version");
            Ok(Update::Ready(v.split('-').next().unwrap_or(v).to_string()))
        }
        _ => Err(String::from_utf8_lossy(&o.stderr).lines().next().unwrap_or("dnf couldn't look").to_string()),
    }
}

#[cfg(test)]
mod update_check_tests {
    use super::*;

    #[test]
    fn packagekits_answers_are_understood() {
        assert!(matches!(read_packagekit(Some(5), "There are no updates available at this time.\n"), Some(Update::Newest)));
        assert!(matches!(
            read_packagekit(Some(0), "Results:\nAvailable    phosphor-host-1:0.9.1-1.el10.x86_64 (phosphor)\n"),
            Some(Update::Ready(v)) if v == "0.9.1"
        ));
        assert!(matches!(read_packagekit(Some(0), "Security bash-5.2-1.el10.x86_64 (baseos)\n"), Some(Update::Newest)));
        assert!(read_packagekit(Some(7), "").is_none());
    }

    #[test]
    fn a_repository_dnf_skipped_is_never_the_newest() {
        assert!(dnf_skipped("Importing GPG key 0xA53D7305:\n"));
        assert!(dnf_skipped("Ignoring repositories: phosphor"));
        assert!(!dnf_skipped(""));
    }
}

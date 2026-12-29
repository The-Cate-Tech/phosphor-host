// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The only part of Phosphor Host that runs as root. Three jobs, each with its own
//! polkit permission, no shell, and nothing taken from the caller but checked words and
//! port numbers.

use std::process::{exit, Command};

const DIR: &str = "/etc/phosphor-host";
const SERVICE: &str = "phosphor-hostd.service";

fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new(cmd)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin")
        .env("LC_ALL", "C.UTF-8")
        .output()
        .map_err(|e| format!("{cmd}: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
    } else {
        Err(format!("{cmd} {}: {}", args.join(" "), String::from_utf8_lossy(&o.stderr).trim()))
    }
}

/// The person who asked: named by pkexec or sudo, never by the caller.
fn caller() -> Option<u32> {
    ["PKEXEC_UID", "SUDO_UID"].iter().find_map(|k| std::env::var(k).ok()?.parse().ok()).filter(|u| *u != 0)
}

fn write(name: &str, text: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let (path, new) = (format!("{DIR}/{name}"), format!("{DIR}/.{name}.new"));
    std::fs::create_dir_all(DIR).map_err(|e| e.to_string())?;
    std::fs::write(&new, text).map_err(|e| e.to_string())?;
    std::fs::set_permissions(&new, std::fs::Permissions::from_mode(0o644)).map_err(|e| e.to_string())?;
    std::fs::rename(&new, &path).map_err(|e| e.to_string())?;
    let _ = run("restorecon", &[&path]);
    Ok(())
}

fn add_owner() -> Result<(), String> {
    let Some(uid) = caller() else { return Ok(()) }; // root itself is always allowed
    let old = std::fs::read_to_string(format!("{DIR}/owner")).unwrap_or_default();
    if old.lines().any(|l| l.trim() == uid.to_string()) {
        return Ok(());
    }
    write("owner", &format!("{}{uid}\n", if old.is_empty() || old.ends_with('\n') { old.clone() } else { format!("{old}\n") }))
}

/// The firewall zone of the card the visitors come in through.
fn zone(reach: &str) -> Result<String, String> {
    let card = if reach == "tailscale" {
        "tailscale0".to_string()
    } else {
        let r = run("ip", &["-4", "route", "show", "default"]).unwrap_or_default();
        r.split_whitespace().skip_while(|w| *w != "dev").nth(1).unwrap_or_default().to_string()
    };
    if !card.is_empty() {
        if let Ok(z) = run("firewall-cmd", &[&format!("--get-zone-of-interface={card}")]) {
            return Ok(z);
        }
    }
    run("firewall-cmd", &["--get-default-zone"])
}

fn firewall_runs() -> bool {
    run("firewall-cmd", &["--state"]).is_ok()
}

/// Close what we opened before. The list says exactly what that was, so doors someone
/// else opened are left alone.
fn close() -> Result<(), String> {
    let list = std::fs::read_to_string(format!("{DIR}/firewall")).unwrap_or_default();
    for l in list.lines() {
        let Some((z, p)) = l.split_once(' ') else { continue };
        let (z, p) = (format!("--zone={z}"), format!("--remove-port={p}/tcp"));
        let _ = run("firewall-cmd", &[&z, &p]);
        run("firewall-cmd", &["--permanent", &z, &p])?;
    }
    write("firewall", "")
}

fn open(reach: &str, ports: &[u16]) -> Result<(), String> {
    if !firewall_runs() {
        println!("The firewall (firewalld) isn't running, so there was nothing to open.");
        return Ok(());
    }
    close()?;
    let z = zone(reach)?;
    let mut list = String::new();
    for p in ports {
        let (za, port) = (format!("--zone={z}"), format!("{p}/tcp"));
        if run("firewall-cmd", &["--permanent", &za, &format!("--query-port={port}")]).is_ok() {
            continue; // already open, and not by us
        }
        run("firewall-cmd", &["--permanent", &za, &format!("--add-port={port}")])?;
        list.push_str(&format!("{z} {p}\n"));
        write("firewall", &list)?;
        run("firewall-cmd", &[&za, &format!("--add-port={port}")])?;
    }
    Ok(())
}

fn ports(a: &[String]) -> Result<(&str, Vec<u16>), String> {
    let reach = a.first().map(|s| s.as_str()).filter(|r| ["home", "tailscale", "public"].contains(r)).ok_or("who can reach the site?")?;
    let ports: Vec<u16> = a[1..].iter().filter_map(|p| p.parse().ok()).filter(|p| *p > 0).collect();
    if ports.is_empty() || ports.len() > 2 || ports.len() != a.len() - 1 {
        Err("one or two port numbers, please".into())
    } else {
        Ok((reach, ports))
    }
}

fn main() {
    if unsafe { libc::geteuid() } != 0 {
        eprintln!("Phosphor Host starts this by itself when it's needed.");
        exit(2);
    }
    unsafe { libc::umask(0o022) };
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = match a.first().map(|s| s.as_str()) {
        Some("setup") => ports(&a[1..]).and_then(|(reach, p)| {
            add_owner()?;
            run("systemctl", &["enable", SERVICE])?;
            run("systemctl", &["restart", SERVICE])?;
            open(reach, &p)
        }),
        Some("firewall") if a.get(1).is_some_and(|x| x == "close") && a.len() == 2 => {
            if firewall_runs() {
                close()
            } else {
                Ok(())
            }
        }
        Some("firewall") => ports(&a[1..]).and_then(|(reach, p)| open(reach, &p)),
        Some("service") => match a.get(1).map(|s| s.as_str()) {
            Some("start") => run("systemctl", &["enable", "--now", SERVICE]).map(|_| ()),
            Some("stop") => run("systemctl", &["disable", "--now", SERVICE]).map(|_| ()),
            Some("restart") => run("systemctl", &["restart", SERVICE]).map(|_| ()),
            _ => Err("start, stop or restart".into()),
        },
        _ => Err("setup, firewall or service".into()),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_checked_words() {
        let v = |s: &str| s.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(ports(&v("home 80 443")).unwrap(), ("home", vec![80, 443]));
        for bad in ["home", "evil 80", "home 80 443 22", "home 0", "home 80;reboot", "home 99999", "home --zone=trusted"] {
            assert!(ports(&v(bad)).is_err(), "{bad}");
        }
    }
}

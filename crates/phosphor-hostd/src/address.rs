// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The site's name on the internet, and its certificate (the padlock).
//!
//! A free name comes from deSEC or DuckDNS, with an account the host makes there. Both
//! let a program set the records, so Host can point the name at this computer, keep it
//! pointed there, and prove to Let's Encrypt that the name is ours. That proof works
//! through the name service, so no port has to be open to the internet for it.

use crate::state::*;
use instant_acme::{Account, AccountCredentials, AuthorizationStatus, ChallengeType, Identifier, NewAccount, NewOrder, OrderStatus, RetryPolicy};
use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::sync::Arc;
use std::time::Duration;

fn env(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

/// This computer's address on the home network. "Connecting" UDP sends nothing.
pub fn home_ip() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(v) if !v.is_loopback() && !v.is_unspecified() => Some(v),
        _ => None,
    }
}

/// This computer's Tailscale address (they are all in 100.64.0.0/10), on a tailscale card.
pub fn tailscale_ip() -> Option<Ipv4Addr> {
    let mut list = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let (mut at, mut found) = (list, None);
    while let Some(i) = unsafe { at.as_ref() } {
        if let Some(a) = unsafe { i.ifa_addr.as_ref() } {
            if a.sa_family as i32 == libc::AF_INET {
                let ip = Ipv4Addr::from(u32::from_be(unsafe { *(i.ifa_addr as *const libc::sockaddr_in) }.sin_addr.s_addr));
                let card = unsafe { std::ffi::CStr::from_ptr(i.ifa_name) }.to_string_lossy();
                if ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]) && card.starts_with("tailscale") {
                    found = Some(ip);
                }
            }
        }
        at = i.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Tidy and check a name typed by the host.
pub fn check_name(name: &str, dns: Dns) -> Result<String, String> {
    let n = name.trim().trim_end_matches('.').trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_ascii_lowercase();
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && l.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    if n.len() > 200 || !n.contains('.') || !n.split('.').all(label) || n.parse::<IpAddr>().is_ok() {
        return Err("That isn't a complete name. It should look like smith-family.dedyn.io".into());
    }
    if dns == Dns::Duckdns && (!n.ends_with(".duckdns.org") || n.split('.').count() != 3) {
        return Err("A DuckDNS name ends in .duckdns.org, like smith-family.duckdns.org".into());
    }
    if n.ends_with(".duckdns.org") && dns == Dns::Desec || n.ends_with(".dedyn.io") && dns == Dns::Duckdns {
        return Err("That name belongs to the other service.".into());
    }
    if n.ends_with(".local") {
        return Err("Names ending in .local only work at home, and this computer already has one.".into());
    }
    Ok(n)
}

fn agent() -> ureq::Agent {
    // IPv4 only: the services read our public address from where the request came from.
    ureq::Agent::config_builder()
        .tls_config(ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build())
        .ip_family(ureq::config::IpFamily::Ipv4Only)
        .timeout_global(Some(Duration::from_secs(30)))
        .http_status_as_error(false)
        .user_agent(concat!("phosphor-host/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn explain(service: &str, status: u16) -> String {
    match status {
        401 | 403 => format!("{service} doesn't accept the key. Copy it again from your account there."),
        404 => format!("{service} doesn't know that name. Create it in your account there first."),
        429 => format!("{service} asks us to slow down. Host tries again by itself."),
        s => format!("{service} answered with an error ({s}). Host tries again by itself."),
    }
}

/// Point the name at an address. `None` means "wherever this request comes from".
fn point(a: &Address, ip: Option<Ipv4Addr>) -> Result<(), String> {
    match a.dns {
        Dns::Desec => {
            let mut r = agent()
                .get(env("PHOSPHOR_HOST_DESEC_UPDATE", "https://update.dedyn.io/"))
                .query("hostname", &a.name)
                .header("Authorization", format!("Token {}", a.token));
            if let Some(ip) = ip {
                r = r.query("myipv4", ip.to_string());
            }
            // Empty on purpose: removes an old IPv6 record that would lead somewhere else.
            let mut r = r.query("myipv6", "").call().map_err(|e| format!("Couldn't reach deSEC: {e}"))?;
            let ok = r.status().is_success() && r.body_mut().read_to_string().is_ok_and(|b| b.trim().starts_with("good"));
            if ok {
                Ok(())
            } else {
                Err(explain("deSEC", r.status().as_u16()))
            }
        }
        Dns::Duckdns => duck(a, &[("ip", &ip.map(|i| i.to_string()).unwrap_or_default())]),
        Dns::Manual | Dns::None => Ok(()),
    }
}

fn duck(a: &Address, more: &[(&str, &str)]) -> Result<(), String> {
    let sub = a.name.trim_end_matches(".duckdns.org");
    let mut r = agent().get(env("PHOSPHOR_HOST_DUCKDNS", "https://www.duckdns.org/update")).query("domains", sub).query("token", &a.token);
    for (k, v) in more {
        r = r.query(k, v);
    }
    // The address of this request holds the key, so the error text isn't passed on.
    let mut r = r.call().map_err(|_| "Couldn't reach DuckDNS.".to_string())?;
    let said = r.body_mut().read_to_string().unwrap_or_default();
    if said.trim() == "OK" {
        Ok(())
    } else {
        Err("DuckDNS doesn't accept that name and key together. Check both in your account there.".into())
    }
}

/// Put Let's Encrypt's question under the name, or take it away again (empty text).
fn answer_dns(a: &Address, text: &str) -> Result<(), String> {
    match a.dns {
        Dns::Desec => {
            let api = env("PHOSPHOR_HOST_DESEC_API", "https://desec.io/api/v1");
            let key = format!("Token {}", a.token);
            let mut r = agent()
                .get(format!("{api}/domains/"))
                .query("owns_qname", &a.name)
                .header("Authorization", &key)
                .call()
                .map_err(|e| format!("Couldn't reach deSEC: {e}"))?;
            if !r.status().is_success() {
                return Err(explain("deSEC", r.status().as_u16()));
            }
            let list: serde_json::Value = serde_json::from_str(&r.body_mut().read_to_string().unwrap_or_default()).unwrap_or_default();
            let zone = list[0]["name"].as_str().ok_or_else(|| explain("deSEC", 404))?.to_string();
            let sub = a.name.strip_suffix(&zone).map(|s| s.trim_end_matches('.')).filter(|s| !s.is_empty());
            let sub = sub.map(|s| format!("_acme-challenge.{s}")).unwrap_or("_acme-challenge".into());
            let records: Vec<String> = if text.is_empty() { vec![] } else { vec![format!("\"{text}\"")] };
            let body = serde_json::json!([{"subname": sub, "type": "TXT", "ttl": 3600, "records": records}]).to_string();
            let r = agent()
                .patch(format!("{api}/domains/{zone}/rrsets/"))
                .header("Authorization", &key)
                .header("Content-Type", "application/json")
                .send(body)
                .map_err(|e| format!("Couldn't reach deSEC: {e}"))?;
            if r.status().is_success() {
                Ok(())
            } else {
                Err(explain("deSEC", r.status().as_u16()))
            }
        }
        Dns::Duckdns if text.is_empty() => duck(a, &[("txt", ""), ("clear", "true")]),
        Dns::Duckdns => duck(a, &[("txt", text)]),
        _ => Err("no name service".into()),
    }
}

pub fn cert_until(app: &App) -> Option<i64> {
    let pem = std::fs::read(app.data.join("certs/cert.pem")).ok()?;
    let name = std::fs::read_to_string(app.data.join("certs/name")).ok()?;
    if name != app.settings().address.name {
        return None;
    }
    let (_, p) = x509_parser::pem::parse_x509_pem(&pem).ok()?;
    let until = p.parse_x509().ok()?.validity().not_after.timestamp();
    (until > now()).then_some(until)
}

async fn get_cert(app: &Arc<App>, a: &Address) -> Result<(), String> {
    let say = |e: instant_acme::Error| format!("Let's Encrypt: {e}");
    let keep = app.data.join("certs/account.json");
    let account = match std::fs::read(&keep).ok().and_then(|b| serde_json::from_slice::<AccountCredentials>(&b).ok()) {
        Some(c) => Account::builder().map_err(say)?.from_credentials(c).await.map_err(say)?,
        None => {
            let dir = env("PHOSPHOR_HOST_ACME", "https://acme-v02.api.letsencrypt.org/directory");
            // No contact address: Let's Encrypt doesn't need one, and we don't have one.
            let new = NewAccount { contact: &[], terms_of_service_agreed: true, only_return_existing: false };
            let (account, c) = Account::builder().map_err(say)?.create(&new, dir, None).await.map_err(say)?;
            secret(&keep, &serde_json::to_vec(&c).map_err(|e| e.to_string())?)?;
            account
        }
    };
    let ids = [Identifier::Dns(a.name.clone())];
    let mut order = account.new_order(&NewOrder::new(&ids)).await.map_err(say)?;
    let by_dns = matches!(a.dns, Dns::Desec | Dns::Duckdns);
    let mut asked = false;
    {
        let mut all = order.authorizations();
        while let Some(one) = all.next().await {
            let mut one = one.map_err(say)?;
            if one.status == AuthorizationStatus::Valid {
                continue;
            }
            let kind = if by_dns { ChallengeType::Dns01 } else { ChallengeType::Http01 };
            let mut c = one.challenge(kind).ok_or("Let's Encrypt offered no way to prove the name.")?;
            asked = true;
            if by_dns {
                let (a2, text) = (a.clone(), c.key_authorization().dns_value());
                tokio::task::spawn_blocking(move || answer_dns(&a2, &text)).await.map_err(|e| e.to_string())??;
                // Time for the record to reach all of the service's own servers.
                tokio::time::sleep(Duration::from_secs(env("PHOSPHOR_HOST_DNS_WAIT", "90").parse().unwrap_or(90))).await;
            } else {
                app.acme_answers.lock().unwrap_or_else(|e| e.into_inner()).insert(c.token.clone(), c.key_authorization().as_str().to_string());
            }
            c.set_ready().await.map_err(say)?;
        }
    }
    let status = order.poll_ready(&RetryPolicy::default().timeout(Duration::from_secs(120))).await;
    if asked && by_dns {
        let a2 = a.clone();
        let _ = tokio::task::spawn_blocking(move || answer_dns(&a2, "")).await;
    }
    app.acme_answers.lock().unwrap_or_else(|e| e.into_inner()).clear();
    match status.map_err(say)? {
        OrderStatus::Ready | OrderStatus::Valid => {}
        _ if by_dns => return Err("Let's Encrypt couldn't confirm the name yet. Host tries again by itself.".into()),
        _ => return Err(format!("Let's Encrypt couldn't open http://{}. Check that the name points to your internet address and that your router passes ports 80 and 443 to this computer.", a.name)),
    }
    let key = order.finalize().await.map_err(say)?;
    let chain = order.poll_certificate(&RetryPolicy::default().timeout(Duration::from_secs(120))).await.map_err(say)?;
    let d = app.data.join("certs");
    secret(&d.join("key.pem"), key.as_bytes())?;
    secret(&d.join("cert.pem"), chain.as_bytes())?;
    secret(&d.join("name"), a.name.as_bytes())
}

/// Written beside the old file and swapped in, readable only by the service.
fn secret(path: &std::path::Path, b: &[u8]) -> Result<(), String> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let new = path.with_extension("new");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new).map_err(|e| e.to_string())?;
    f.write_all(b).and_then(|_| f.sync_all()).map_err(|e| e.to_string())?;
    std::fs::rename(&new, path).map_err(|e| e.to_string())
}

fn say(app: &App, f: impl FnOnce(&mut AddressState)) {
    f(&mut app.address_state.lock().unwrap_or_else(|e| e.into_inner()));
}

/// Runs as long as the site does. `renewed` is called after a new certificate arrived.
pub async fn keeper(app: Arc<App>, renewed: impl Fn()) {
    let (mut pointed, mut pointed_at, mut next_cert, mut fails) = (None::<Ipv4Addr>, 0i64, 0i64, 0u32);
    loop {
        let a = app.settings().address;
        if a.name.is_empty() {
            let ip = if a.reach == Reach::Tailscale { tailscale_ip() } else { home_ip() };
            say(&app, |s| *s = AddressState { ip: ip.map(|i| i.to_string()), ..Default::default() });
        } else {
            let want = match a.reach {
                Reach::Home => home_ip(),
                Reach::Tailscale => tailscale_ip(),
                Reach::Public => None,
            };
            let mut ready = true;
            if a.reach != Reach::Public && want.is_none() {
                ready = false;
                let what = if a.reach == Reach::Tailscale {
                    "Tailscale isn't connected on this computer."
                } else {
                    "This computer isn't connected to a network."
                };
                say(&app, |s| (s.problem, s.message) = (true, what.into()));
            } else if a.reach == Reach::Public || want != pointed || now() - pointed_at > DAY {
                let a2 = a.clone();
                let r = tokio::task::spawn_blocking(move || point(&a2, want)).await.unwrap_or_else(|e| Err(e.to_string()));
                match r {
                    Ok(()) => {
                        (pointed, pointed_at) = (want, now());
                        say(&app, |s| (s.ip, s.problem, s.message) = (want.map(|i| i.to_string()), false, String::new()));
                    }
                    Err(e) => {
                        ready = false;
                        say(&app, |s| (s.problem, s.message) = (true, e));
                    }
                }
            }
            let until = cert_until(&app);
            say(&app, |s| s.cert_until = until);
            if ready && until.is_none_or(|u| u - now() < 30 * DAY) && now() >= next_cert {
                if until.is_none() {
                    say(&app, |s| (s.problem, s.message) = (false, "Getting the certificate. This takes a minute or two.".into()));
                }
                match get_cert(&app, &a).await {
                    Ok(()) => {
                        (fails, next_cert) = (0, 0);
                        let until = cert_until(&app);
                        say(&app, |s| (s.cert_until, s.problem, s.message) = (until, false, String::new()));
                        app.journal("A new certificate arrived");
                        renewed();
                    }
                    Err(e) => {
                        // Let's Encrypt locks out those who keep failing, so wait longer each time.
                        fails += 1;
                        next_cert = now() + (900i64 << fails.min(6)).min(DAY);
                        eprintln!("certificate: {e}");
                        say(&app, |s| (s.problem, s.message) = (true, e));
                    }
                }
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(900)) => {}
            _ = app.address_kick.notified() => next_cert = 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(check_name(" https://Smith.dedyn.io/ ", Dns::Desec).unwrap(), "smith.dedyn.io");
        for (n, d) in [
            ("smith", Dns::Desec),
            ("a b.dedyn.io", Dns::Desec),
            ("1.2.3.4", Dns::Manual),
            ("x.duckdns.org", Dns::Desec),
            ("a.b.duckdns.org", Dns::Duckdns),
            ("-a.org", Dns::Manual),
            ("pc.local", Dns::Manual),
            ("x.org/y", Dns::Manual),
        ] {
            assert!(check_name(n, d).is_err(), "{n}");
        }
    }
}

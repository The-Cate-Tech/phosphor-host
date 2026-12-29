// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! phosphor-hostd: the site itself. Runs as its own user under systemd.

mod address;
mod admin;
mod auth;
mod backup;
mod page;
mod picture;
mod site;
mod state;
mod throttle;
mod video;
mod web;

use axum::extract::{Path as UrlPath, State};
use axum::http::{header, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use axum_server::tls_rustls::RustlsConfig;
use socket2::{Domain, Protocol, Socket, Type};
use state::{App, Reach};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn listen(ip: IpAddr, port: u16) -> std::io::Result<TcpListener> {
    let v6 = ip.is_ipv6();
    let s = Socket::new(if v6 { Domain::IPV6 } else { Domain::IPV4 }, Type::STREAM, Some(Protocol::TCP))?;
    if v6 {
        s.set_only_v6(false)?;
    }
    s.set_reuse_address(true)?;
    s.set_nonblocking(true)?;
    s.bind(&SocketAddr::new(ip, port).into())?;
    s.listen(256)?;
    Ok(s.into())
}

/// Where the site listens: only where the chosen people are.
async fn addresses(reach: Reach) -> Vec<IpAddr> {
    match reach {
        Reach::Home => vec![Ipv4Addr::UNSPECIFIED.into()],
        Reach::Public => vec![Ipv6Addr::UNSPECIFIED.into(), Ipv4Addr::UNSPECIFIED.into()],
        Reach::Tailscale => loop {
            if let Some(ip) = address::tailscale_ip() {
                break vec![ip.into()];
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        },
    }
}

fn open_port(ips: &[IpAddr], port: u16) -> Result<TcpListener, String> {
    let mut last = String::new();
    for ip in ips {
        match listen(*ip, port) {
            Ok(l) => return Ok(l),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("Port {port} can't be used: {last}. Another program may be using it."))
}

macro_rules! patient {
    ($server:expr) => {{
        let mut s = $server;
        // Someone who connects and says nothing doesn't get to keep the line.
        s.http_builder().http1().timer(hyper_util::rt::TokioTimer::new()).header_read_timeout(Duration::from_secs(20));
        s.http_builder().http2().timer(hyper_util::rt::TokioTimer::new()).keep_alive_interval(Duration::from_secs(60)).max_concurrent_streams(64);
        s
    }};
}

async fn acme_answer(State(app): State<Arc<App>>, UrlPath(token): UrlPath<String>) -> Response {
    match app.acme_answers.lock().unwrap_or_else(|e| e.into_inner()).get(&token) {
        Some(a) => a.clone().into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Port 80 of a named site: answers Let's Encrypt, and sends everyone else to HTTPS.
fn doorman(app: Arc<App>, open: bool) -> Router {
    Router::new()
        .route("/.well-known/acme-challenge/{token}", get(acme_answer))
        .fallback(move |State(app): State<Arc<App>>, u: Uri| async move {
            if !open {
                return (StatusCode::SERVICE_UNAVAILABLE, "This site is still getting its certificate. Please try again in a few minutes.\n")
                    .into_response();
            }
            let to = format!(
                "{}{}",
                admin::site_url(&app.settings()),
                u.path_and_query().map(|p| p.as_str()).filter(|p| p.starts_with('/')).unwrap_or("/")
            );
            (StatusCode::PERMANENT_REDIRECT, [(header::LOCATION, to)]).into_response()
        })
        .with_state(app)
}

async fn run(data: PathBuf, socket: PathBuf) -> Result<(), String> {
    let app = App::open(&data)?;
    let _ = std::fs::remove_file(&socket);
    let l = tokio::net::UnixListener::bind(&socket).map_err(|e| format!("can't open {}: {e}", socket.display()))?;
    {
        // Anyone may knock; admin.rs asks the kernel who it is.
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o666)).map_err(|e| e.to_string())?;
    }
    let (again, mut start_over) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(admin::serve(app.clone(), l, again.clone()));

    let set = app.settings();
    let tls = if set.address.name.is_empty() || address::cert_until(&app).is_none() {
        None
    } else {
        Some(
            RustlsConfig::from_pem_file(data.join("certs/cert.pem"), data.join("certs/key.pem"))
                .await
                .map_err(|e| format!("the certificate can't be used: {e}"))?,
        )
    };
    let mut servers = tokio::task::JoinSet::new();
    if set.configured {
        let a = &set.address;
        let ips = tokio::select! {
            i = addresses(a.reach) => i,
            _ = start_over.recv() => return Ok(()),
        };
        let result = (|| -> Result<(), String> {
            let plain = patient!(axum_server::from_tcp(open_port(&ips, a.http_port)?).map_err(|e| e.to_string())?);
            if a.name.is_empty() {
                let site = web::router(web::Web { app: app.clone(), https: false });
                servers.spawn(async move { plain.serve(site.into_make_service_with_connect_info::<SocketAddr>()).await });
            } else {
                let d = doorman(app.clone(), tls.is_some());
                servers.spawn(async move { plain.serve(d.into_make_service()).await });
            }
            if let Some(t) = &tls {
                let s = patient!(axum_server::from_tcp_rustls(open_port(&ips, a.https_port)?, t.clone()).map_err(|e| e.to_string())?);
                let site = web::router(web::Web { app: app.clone(), https: true });
                servers.spawn(async move { s.serve(site.into_make_service_with_connect_info::<SocketAddr>()).await });
            }
            Ok(())
        })();
        if let Err(e) = result {
            // Stay up, so the dashboard can show what's wrong and offer another port.
            eprintln!("{e}");
            let mut s = app.address_state.lock().unwrap_or_else(|e| e.into_inner());
            (s.problem, s.message) = (true, e);
        } else {
            let (d, t) = (data.clone(), tls.clone());
            tokio::spawn(address::keeper(app.clone(), move || {
                let (d, t, again) = (d.clone(), t.clone(), again.clone());
                tokio::spawn(async move {
                    match t {
                        Some(t) if t.reload_from_pem_file(d.join("certs/cert.pem"), d.join("certs/key.pem")).await.is_ok() => {}
                        _ => drop(again.send(())),
                    }
                });
            }));
        }
        println!("{} is at {}", set.name, admin::site_url(&set));
    } else {
        println!("Waiting to be set up. Open Phosphor Host, or run: phosphor-host setup");
    }
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).map_err(|e| e.to_string())?;
    let watch = async {
        match servers.join_next().await {
            Some(r) => Err(format!("the web server stopped: {r:?}")),
            None => std::future::pending().await,
        }
    };
    // Starting over means leaving; systemd starts the service again with the new settings.
    tokio::select! {
        r = watch => r,
        _ = start_over.recv() => Ok(()),
        _ = term.recv() => Ok(()),
        _ = tokio::signal::ctrl_c() => Ok(()),
    }
}

/// Proves the parts work, without a network and without touching the real site.
fn selftest() -> Result<(), String> {
    let dir = std::env::temp_dir().join(format!("phosphor-host-selftest-{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let r = (|| {
        let app = App::open(&dir)?;
        app.change(|s| {
            s.configured = true;
            Ok(())
        })?;
        let (_, code) = auth::new_invite(&app.db(), "test", 24, true).map_err(|e| e.to_string())?;
        let hash = auth::hash_password("green candle river boat");
        auth::join(&mut app.db(), &code, "tester", "Tester", &hash, "X").map_err(|_| "an invite didn't work")?;
        if auth::invite_ok(&app.db(), &code) {
            return Err("an invite worked twice".to_string());
        }
        let mut b = vec![];
        backup::write(&app, &mut b)?;
        let f = backup::verify(&app, &b[..])?;
        if f.members != 1 || backup::verify(&app, &b[..b.len() / 2]).is_ok() {
            return Err("backups don't check out".to_string());
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

fn main() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    unsafe { libc::umask(0o077) };
    let mut data = std::env::var("STATE_DIRECTORY").map(PathBuf::from).unwrap_or(PathBuf::from("/var/lib/phosphor-host"));
    let mut socket = Path::new("/run/phosphor-host/admin.sock").to_path_buf();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--version" => return println!("phosphor-hostd {}", env!("CARGO_PKG_VERSION")),
            "--selftest" => match selftest() {
                Ok(()) => return println!("selftest: ok"),
                Err(e) => {
                    eprintln!("selftest: {e}");
                    std::process::exit(1)
                }
            },
            "--data" => data = args.next().map(PathBuf::from).unwrap_or(data),
            "--socket" => socket = args.next().map(PathBuf::from).unwrap_or(socket),
            _ => {
                eprintln!("The service behind Phosphor Host. Use the phosphor-host command instead.");
                std::process::exit(2)
            }
        }
    }
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("runtime");
    let r = rt.block_on(run(data, socket));
    rt.shutdown_timeout(Duration::from_secs(5));
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

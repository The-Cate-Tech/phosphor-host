// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The website: the guard at the door, signing in and out, and shared page parts.

use crate::auth;
use crate::page;
use crate::state::*;
use axum::body::Body;
use axum::extract::{ConnectInfo, DefaultBodyLimit, FromRequestParts, Request, State};
use axum::http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use maud::{html, DOCTYPE};
use rusqlite::params;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::ops::Deref;
use std::sync::Arc;
use std::time::Duration;

pub type Html = maud::Html;
pub type Fields = Form<HashMap<String, String>>;

#[derive(Clone)]
pub struct Web {
    pub app: Arc<App>,
    pub https: bool,
}

impl Deref for Web {
    type Target = App;
    fn deref(&self) -> &App {
        &self.app
    }
}

/// Something a person should read, as a page with the right status.
#[derive(Debug)]
pub struct Sorry(pub StatusCode, pub String);
pub type Answer = Result<Response, Sorry>;

impl IntoResponse for Sorry {
    fn into_response(self) -> Response {
        let body = html! { (DOCTYPE) html lang="en" { head { (head("Sorry")) } body { main.narrow { section.panel {
            h1 { "Sorry" } p { (self.1) } p { a href="/" { "Back to the front page" } }
        } } } } };
        (self.0, page_response(body)).into_response()
    }
}

pub fn no(why: &str) -> Sorry {
    Sorry(StatusCode::BAD_REQUEST, why.into())
}
pub fn missing() -> Sorry {
    Sorry(StatusCode::NOT_FOUND, "That isn't here. It may have been removed.".into())
}
pub fn broken<E: std::fmt::Display>(e: E) -> Sorry {
    eprintln!("error: {e}");
    Sorry(StatusCode::INTERNAL_SERVER_ERROR, "Something went wrong on this site. Please try again.".into())
}

pub fn page_response(h: Html) -> Response {
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], h.into_string()).into_response()
}

pub fn go(to: &str) -> Response {
    Redirect::to(to).into_response()
}

/// The signed-in member. Every page except the doors asks for this.
pub struct Me(pub Member);

impl FromRequestParts<Web> for Me {
    type Rejection = Response;
    async fn from_request_parts(p: &mut Parts, web: &Web) -> Result<Me, Response> {
        cookie(&p.headers, web.https).and_then(|k| auth::session(&web.db(), &k)).map(Me).ok_or_else(|| go("/login"))
    }
}

/// Only the person who runs the site.
pub struct Host(pub Member);

impl FromRequestParts<Web> for Host {
    type Rejection = Response;
    async fn from_request_parts(p: &mut Parts, web: &Web) -> Result<Host, Response> {
        let Me(m) = Me::from_request_parts(p, web).await?;
        if m.host {
            Ok(Host(m))
        } else {
            Err(missing().into_response())
        }
    }
}

fn cookie_name(https: bool) -> &'static str {
    // "__Host-" makes browsers refuse the cookie unless it came over HTTPS from this very site.
    if https {
        "__Host-phosphor"
    } else {
        "phosphor"
    }
}

pub fn cookie(h: &HeaderMap, https: bool) -> Option<String> {
    let want = cookie_name(https);
    h.get_all(header::COOKIE).iter().filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(';')).find_map(|c| {
        let (k, v) = c.trim().split_once('=')?;
        (k == want && v.len() == 64).then(|| v.to_string())
    })
}

pub fn with_cookie(mut r: Response, key: &str, https: bool) -> Response {
    let age = if key.is_empty() { 0 } else { 30 * DAY };
    let v = format!("{}={key}; Path=/; HttpOnly; SameSite=Lax; Max-Age={age}{}", cookie_name(https), if https { "; Secure" } else { "" });
    r.headers_mut().append(header::SET_COOKIE, HeaderValue::from_str(&v).expect("plain text"));
    r
}

pub fn hostname() -> String {
    let mut b = [0u8; 256];
    unsafe { libc::gethostname(b.as_mut_ptr().cast(), 255) };
    String::from_utf8_lossy(b.split(|c| *c == 0).next().unwrap_or_default()).to_ascii_lowercase()
}

/// The name in the address bar must be one of ours. Stops other websites from reaching
/// in through a visitor's browser under a made-up name (DNS rebinding).
fn known_name(asked: &str, site: &str) -> bool {
    let bare = match asked.strip_prefix('[') {
        Some(v6) => return v6.split_once(']').is_some_and(|(ip, _)| ip.parse::<IpAddr>().is_ok()),
        None => asked.rsplit_once(':').filter(|(_, p)| p.bytes().all(|b| b.is_ascii_digit())).map(|x| x.0).unwrap_or(asked).to_ascii_lowercase(),
    };
    if !site.is_empty() {
        return bare == site || bare == "localhost" || bare == "127.0.0.1";
    }
    let me = hostname();
    let short = me.split('.').next().unwrap_or_default();
    // A bare address can't be a rebinding trick; that needs a name.
    bare.parse::<IpAddr>().is_ok() || bare == "localhost" || bare == me || (!short.is_empty() && (bare == short || bare == format!("{short}.local")))
}

/// Everything passes through here first.
pub async fn guard(State(web): State<Web>, req: Request, next: Next) -> Response {
    let set = web.settings();
    // "Only at home" means it, even if a router passes the port on.
    let from = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip().to_canonical());
    if set.address.reach == Reach::Home && !from.is_some_and(|ip| at_home(&ip)) {
        return (StatusCode::FORBIDDEN, "This site is only for its own network.\n").into_response();
    }
    let asked = req
        .uri()
        .authority()
        .map(|a| a.to_string())
        .or_else(|| req.headers().get(header::HOST).and_then(|h| h.to_str().ok()).map(String::from))
        .unwrap_or_default();
    if !known_name(&asked, &set.address.name) {
        return (StatusCode::MISDIRECTED_REQUEST, "This server doesn't know that name.\n").into_response();
    }
    if set.paused && !req.uri().path().starts_with("/static/") {
        return harden(
            Sorry(StatusCode::SERVICE_UNAVAILABLE, "This site is taking a break. Please come back later.".into()).into_response(),
            web.https,
        );
    }
    // Forms only count when they were sent from this site's own pages.
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        let from = req.headers().get(header::ORIGIN).and_then(|o| o.to_str().ok());
        let ours = format!("{}://{asked}", if web.https { "https" } else { "http" });
        if from != Some(ours.as_str()) {
            return harden(
                Sorry(StatusCode::FORBIDDEN, "That didn't come from a page of this site, so it was ignored.".into()).into_response(),
                web.https,
            );
        }
    }
    // Uploads and downloads may take long; nothing else should.
    if req.uri().path() == "/upload" {
        return harden(next.run(req).await, web.https);
    }
    let r = tokio::time::timeout(Duration::from_secs(120), next.run(req)).await;
    harden(r.unwrap_or_else(|_| (StatusCode::REQUEST_TIMEOUT, "That took too long.\n").into_response()), web.https)
}

fn at_home(ip: &IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local(),
        IpAddr::V6(v) => v.is_loopback() || v.is_unique_local() || v.is_unicast_link_local(),
    }
}

fn harden(mut r: Response, https: bool) -> Response {
    let h = r.headers_mut();
    let mut put = |k: header::HeaderName, v: &'static str| {
        h.entry(k).or_insert(HeaderValue::from_static(v));
    };
    put(
        header::CONTENT_SECURITY_POLICY,
        "default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'self'; script-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
    );
    put(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    put(header::X_FRAME_OPTIONS, "DENY");
    put(header::REFERRER_POLICY, "same-origin");
    put(header::CACHE_CONTROL, "private, no-store");
    put(header::HeaderName::from_static("x-robots-tag"), "noindex, nofollow, noarchive");
    put(header::HeaderName::from_static("cross-origin-opener-policy"), "same-origin");
    put(header::HeaderName::from_static("cross-origin-resource-policy"), "same-origin");
    put(header::HeaderName::from_static("permissions-policy"), "camera=(), microphone=(), geolocation=(), payment=()");
    if https {
        put(header::STRICT_TRANSPORT_SECURITY, "max-age=2592000");
    }
    r
}

/// One visitor, for slowing down guesses. A whole IPv6 home counts as one.
pub fn visitor(a: &SocketAddr) -> String {
    match a.ip().to_canonical() {
        IpAddr::V4(v) => v.to_string(),
        IpAddr::V6(v) => v.segments()[..4].iter().map(|s| format!("{s:x}:")).collect(),
    }
}

fn device(h: &HeaderMap) -> String {
    let ua = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or_default();
    let has = |s: &str| ua.contains(s);
    let what = if has("iPhone") {
        "iPhone"
    } else if has("iPad") {
        "iPad"
    } else if has("Android") {
        "Android"
    } else if has("Windows") {
        "Windows PC"
    } else if has("Mac OS") {
        "Mac"
    } else if has("Linux") {
        "Linux PC"
    } else {
        "Unknown device"
    };
    let with = if has("Firefox") {
        "Firefox"
    } else if has("Edg") {
        "Edge"
    } else if has("Chrome") {
        "Chrome"
    } else if has("Safari") {
        "Safari"
    } else {
        "a browser"
    };
    format!("{what}, {with}")
}

pub fn head(title: &str) -> Html {
    html! {
        meta charset="utf-8";
        meta name="viewport" content="width=device-width,initial-scale=1";
        meta name="robots" content="noindex";
        title { (title) }
        link rel="stylesheet" href=(concat!("/static/app.css?v=", env!("CARGO_PKG_VERSION")));
        link rel="icon" href="/static/icon.svg" type="image/svg+xml";
        link rel="manifest" href="/manifest.webmanifest";
        script defer src=(concat!("/static/app.js?v=", env!("CARGO_PKG_VERSION"))) {}
    }
}

/// `style` is the address of a page's own stylesheet.
pub fn shell(web: &Web, me: Option<&Member>, title: &str, style: Option<&str>, body: Html) -> Response {
    let s = web.settings();
    let waiting: i64 = match me {
        Some(m) if m.host => web.db().query_row("SELECT count(*) FROM reports WHERE done=0", [], |r| r.get(0)).unwrap_or(0),
        _ => 0,
    };
    page_response(html! {
        (DOCTYPE)
        html lang="en" {
            head {
                (head(&format!("{title} · {}", s.name)))
                link rel="stylesheet" href=(format!("/static/site.css?v={}", &s.accent[1..]));
                @if let Some(x) = style { link rel="stylesheet" href=(x); }
            }
            body {
                div.backdrop {}
                header.top {
                    a.brand href="/" { (s.name) }
                    @if let Some(m) = me {
                        nav {
                            a href="/" { "Home" }
                            a href="/people" { "People" }
                            a href=(format!("/u/{}", m.username)) { "My page" }
                            @if m.host { a href="/reports" { "Reports" @if waiting > 0 { " (" (waiting) ")" } } }
                            a href="/account" { "Account" }
                        }
                    }
                }
                main { (body) }
                footer {
                    @if me.is_some() { a href="/rules" { "House rules" } " · " }
                    "Runs on Phosphor Host " (env!("CARGO_PKG_VERSION")) " (beta), " a href="https://github.com/The-Cate-Tech/phosphor-host" rel="noopener noreferrer" { "free software" }
                }
            }
        }
    })
}

fn door(web: &Web, title: &str, problem: Option<&str>, body: Html) -> Response {
    let s = web.settings();
    let r = shell(
        web,
        None,
        title,
        None,
        html! { div.narrow {
            div.welcome { h1 { (s.name) } p.dim { (s.tagline) } }
            section.panel { h2 { (title) } @if let Some(p) = problem { p.problem role="alert" { (p) } } (body) }
        } },
    );
    if problem.is_some() {
        (StatusCode::BAD_REQUEST, r).into_response()
    } else {
        r
    }
}

fn field<'a>(f: &'a HashMap<String, String>, k: &str) -> &'a str {
    f.get(k).map(|s| s.as_str()).unwrap_or_default()
}

const QUARTER: Duration = Duration::from_secs(900);
const HOUR: Duration = Duration::from_secs(3600);

fn login_page(web: &Web, problem: Option<&str>) -> Response {
    let open = web.settings().signup == "email";
    door(
        web,
        "Sign in",
        problem,
        html! {
            form method="post" action="/login" {
                label { @if open { "Username or email" } @else { "Username" } input name="login" autocomplete="username" autocapitalize="none" required autofocus; }
                label { "Password" input type="password" name="password" autocomplete="current-password" required; }
                button { "Sign in" }
            }
            p.dim {
                a href="/join" { "I have an invite" } @if open { " · " a href="/signup" { "Ask to join" } }
                " · " a href="/reset" { "I forgot my password" }
            }
        },
    )
}

async fn login_form(State(web): State<Web>, h: HeaderMap) -> Response {
    if cookie(&h, web.https).is_some_and(|k| auth::session(&web.db(), &k).is_some()) {
        return go("/");
    }
    login_page(&web, None)
}

async fn login(State(web): State<Web>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap, Form(f): Fields) -> Answer {
    let login = page::line(field(&f, "login"), 200).to_lowercase();
    let v = visitor(&a);
    let (from, pair, name) = (format!("in {v}"), format!("in {v} {login}"), format!("in * {login}"));
    if web.throttle.blocked(&from, 30, QUARTER) || web.throttle.blocked(&pair, 8, QUARTER) || web.throttle.blocked(&name, 100, HOUR) {
        return Ok((StatusCode::TOO_MANY_REQUESTS, login_page(&web, Some("Too many tries. Please wait 15 minutes."))).into_response());
    }
    // Counted before the slow check, so many guesses at once can't slip through together.
    web.throttle.miss(&from, QUARTER);
    web.throttle.miss(&pair, QUARTER);
    web.throttle.miss(&name, HOUR);
    let password: String = field(&f, "password").chars().take(300).collect();
    let Some(m) = auth::check(&web, &login, password).await else {
        return Ok(login_page(&web, Some("That name and password don't match.")));
    };
    web.throttle.clear(&pair);
    match m.state.as_str() {
        "active" => {
            let key = auth::new_session(&web.db(), m.id, &device(&h)).map_err(broken)?;
            Ok(with_cookie(go("/"), &key, web.https))
        }
        "pending" => Ok(login_page(&web, Some("The host hasn't let you in yet. Please check back later."))),
        _ => Ok(login_page(&web, Some("This account is suspended. Please talk to the host."))),
    }
}

async fn logout(State(web): State<Web>, h: HeaderMap) -> Response {
    if let Some(k) = cookie(&h, web.https) {
        let _ = web.db().execute("DELETE FROM sessions WHERE hash=?1", [auth::digest(&k)]);
    }
    with_cookie(go("/login"), "", web.https)
}

fn new_account_fields(f: &HashMap<String, String>) -> Html {
    html! {
        label { "Username" input name="username" value=(field(f, "username")) autocomplete="username" autocapitalize="none" pattern="[A-Za-z0-9_]{3,20}" title="3 to 20 letters, numbers or underscores" required; }
        label { "Name people see" input name="display" value=(field(f, "display")) maxlength="40" required; }
        label { "Password" input type="password" name="password" autocomplete="new-password" minlength="12" required; }
        p.dim { "At least 12 characters. Three or four unrelated words work well." }
        label { "Password again" input type="password" name="again" autocomplete="new-password" minlength="12" required; }
    }
}

fn honest(web: &Web) -> Html {
    html! {
        details { summary { "What this site keeps, and who can see it" }
            p { "Your username, your name, a scrambled copy of your password, and what you post. No tracking and no ads, and nothing goes to any company. The place where a photo or video was taken is removed when you upload it." }
            p { "This site runs on someone's own computer. That person, the host, could read everything stored here. Only join if you trust them." }
            p { (web.settings().rules) }
        }
    }
}

fn join_page(web: &Web, problem: Option<&str>, f: &HashMap<String, String>) -> Response {
    door(
        web,
        "Join with an invite",
        problem,
        html! {
            form method="post" action="/join" {
                label { "Invite code" input #invite name="invite" value=(field(f, "invite")) autocomplete="off" autocapitalize="characters" placeholder="XXXXX-XXXXX-XXXXX-XXXXX-XXXXX" required; }
                (new_account_fields(f))
                (honest(web))
                button { "Create my account" }
            }
            p.dim { "An invite works once, for one person, and for 24 hours at most. " a href="/login" { "I already have an account" } }
        },
    )
}

async fn join_form(State(web): State<Web>) -> Response {
    join_page(&web, None, &HashMap::new())
}

struct Fresh {
    username: String,
    display: String,
    password: String,
}

fn read_fresh(web: &Web, f: &HashMap<String, String>) -> Result<Fresh, &'static str> {
    let username = page::line(field(f, "username"), 40).to_lowercase();
    if let Some(p) = auth::username_problem(&username) {
        return Err(p);
    }
    let display = page::line(field(f, "display"), 40);
    if display.is_empty() {
        return Err("Please fill in the name people will see.");
    }
    Ok(Fresh { password: read_password(web, f, &username)?, username, display })
}

fn read_password(web: &Web, f: &HashMap<String, String>, username: &str) -> Result<String, &'static str> {
    let p = field(f, "password");
    if let Some(x) = auth::password_problem(p, username, &web.settings().name) {
        return Err(x);
    }
    if p != field(f, "again") {
        return Err("The two passwords aren't the same.");
    }
    Ok(p.to_string())
}

fn keep_this(web: &Web, code: &str, next: Html) -> Response {
    door(
        web,
        "Keep this code",
        None,
        html! {
            p { "If you ever forget your password, this recovery code lets you choose a new one. It's shown only now. Write it down, or save it in a password manager." }
            p.code { (code) }
            (next)
        },
    )
}

async fn join(State(web): State<Web>, ConnectInfo(a): ConnectInfo<SocketAddr>, h: HeaderMap, Form(f): Fields) -> Answer {
    let key = format!("invite {}", visitor(&a));
    if web.throttle.blocked(&key, 20, QUARTER) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Please wait 15 minutes.".into()));
    }
    const BAD: &str = "That invite doesn't work. It may have been used, or be more than 24 hours old. Ask the host for a new one.";
    let code = field(&f, "invite").to_string();
    if !auth::invite_ok(&web.db(), &code) {
        web.throttle.miss(&key, QUARTER);
        return Ok(join_page(&web, Some(BAD), &f));
    }
    let n = match read_fresh(&web, &f) {
        Ok(n) => n,
        Err(p) => return Ok(join_page(&web, Some(p), &f)),
    };
    let pass = auth::hash_slowly(&web, n.password).await;
    let recovery = auth::new_code();
    let made = auth::join(&mut web.db(), &code, &n.username, &n.display, &pass, &recovery);
    match made {
        Ok(id) => {
            web.journal_of(&n.username, "{} joined");
            let key = auth::new_session(&web.db(), id, &device(&h)).map_err(broken)?;
            let next = html! { p { a.button href="/edit" { "I've saved it. Set up my page" } } };
            Ok(with_cookie(keep_this(&web, &recovery, next), &key, web.https))
        }
        Err(auth::JoinError::Taken) => {
            Ok(join_page(&web, Some("Someone here already has that username. Your invite still works; just pick another name."), &f))
        }
        Err(auth::JoinError::Invite) => Ok(join_page(&web, Some(BAD), &f)),
        Err(auth::JoinError::Broken) => Err(broken("joining failed")),
    }
}

fn signup_page(web: &Web, problem: Option<&str>, f: &HashMap<String, String>) -> Response {
    door(
        web,
        "Ask to join",
        problem,
        html! {
            form method="post" action="/signup" {
                label { "Email" input type="email" name="email" value=(field(f, "email")) autocomplete="email" required; }
                (new_account_fields(f))
                (honest(web))
                p.dim { "Your email address is also stored. The host can see it; other members can't." }
                button { "Ask to join" }
            }
            p.dim { "The host looks at every request before you can sign in." }
        },
    )
}

async fn signup_form(State(web): State<Web>) -> Answer {
    if web.settings().signup != "email" {
        return Err(missing());
    }
    Ok(signup_page(&web, None, &HashMap::new()))
}

async fn signup(State(web): State<Web>, ConnectInfo(a): ConnectInfo<SocketAddr>, Form(f): Fields) -> Answer {
    if web.settings().signup != "email" {
        return Err(missing());
    }
    let email = page::line(field(&f, "email"), 200).to_lowercase();
    let good =
        email.split_once('@').is_some_and(|(a, b)| !a.is_empty() && b.contains('.') && !b.contains('@')) && !email.contains(char::is_whitespace);
    if !good {
        return Ok(signup_page(&web, Some("That doesn't look like an email address."), &f));
    }
    let n = match read_fresh(&web, &f) {
        Ok(n) => n,
        Err(p) => return Ok(signup_page(&web, Some(p), &f)),
    };
    let waiting: i64 = web.db().query_row("SELECT count(*) FROM members WHERE state='pending'", [], |r| r.get(0)).map_err(broken)?;
    if waiting >= 50 || !web.throttle.take(&format!("signup {}", visitor(&a)), 5, HOUR) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "There are too many requests waiting right now. Please try again later.".into()));
    }
    let pass = auth::hash_slowly(&web, n.password).await;
    let recovery = auth::new_code();
    let made = web.db().execute(
        "INSERT INTO members(username,display,email,pass,recovery,state,created) VALUES(?1,?2,?3,?4,?5,'pending',?6)",
        params![n.username, n.display, email, pass, auth::digest(&auth::tidy_code(&recovery)), now()],
    );
    if made.is_err() {
        return Ok(signup_page(&web, Some("That username or email can't be used. Please try another."), &f));
    }
    web.journal_of(&n.username, "{} asked to join");
    Ok(keep_this(
        &web,
        &recovery,
        html! { p { "Your request is with the host. You can sign in as soon as they let you in." } p { a.button href="/login" { "Done" } } },
    ))
}

fn reset_page(web: &Web, problem: Option<&str>, f: &HashMap<String, String>) -> Response {
    door(
        web,
        "Choose a new password",
        problem,
        html! {
            form method="post" action="/reset" {
                label { "Username" input name="username" value=(field(f, "username")) autocomplete="username" autocapitalize="none" required; }
                label { "Recovery code, or the code from the host" input #invite name="code" value=(field(f, "code")) autocomplete="off" autocapitalize="characters" required; }
                label { "New password" input type="password" name="password" autocomplete="new-password" minlength="12" required; }
                label { "New password again" input type="password" name="again" autocomplete="new-password" minlength="12" required; }
                button { "Save" }
            }
            p.dim { "No code? The host can give you one." }
        },
    )
}

async fn reset_form(State(web): State<Web>) -> Response {
    reset_page(&web, None, &HashMap::new())
}

async fn reset(State(web): State<Web>, ConnectInfo(a): ConnectInfo<SocketAddr>, Form(f): Fields) -> Answer {
    if !web.throttle.take(&format!("reset {}", visitor(&a)), 15, QUARTER) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "Too many tries. Please wait 15 minutes.".into()));
    }
    let username = page::line(field(&f, "username"), 40).to_lowercase();
    let p = match read_password(&web, &f, &username) {
        Ok(p) => p,
        Err(e) => return Ok(reset_page(&web, Some(e), &f)),
    };
    let pass = auth::hash_slowly(&web, p).await;
    let recovery = auth::new_code();
    let done = auth::reset(&mut web.db(), &username, field(&f, "code"), &pass, &recovery).map_err(broken)?;
    if !done {
        return Ok(reset_page(&web, Some("That username and code don't match, or the code was already used."), &f));
    }
    Ok(keep_this(
        &web,
        &recovery,
        html! { p { "Your new password works now, and every other device was signed out. The old code no longer works." } p { a.button href="/login" { "Sign in" } } },
    ))
}

async fn account(State(web): State<Web>, Me(me): Me, h: HeaderMap) -> Answer {
    account_page(&web, &me, &h, None)
}

fn account_page(web: &Web, me: &Member, h: &HeaderMap, say: Option<(&str, bool)>) -> Answer {
    let this = cookie(h, web.https).map(|k| auth::digest(&k)).unwrap_or_default();
    let devices: Vec<(String, String, i64)> = {
        let db = web.db();
        let mut q = db.prepare("SELECT hash,device,seen FROM sessions WHERE member=?1 ORDER BY seen DESC").map_err(broken)?;
        let v = q.query_map([me.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).map_err(broken)?.flatten().collect();
        v
    };
    let (photos, videos, bytes) = crate::site::used(web, me.id);
    let l = web.limits_of(me);
    let of = |n: Option<u32>| n.map(|n| format!(" of {n}")).unwrap_or_default();
    Ok(shell(
        web,
        Some(me),
        "Account",
        None,
        html! { div.narrow {
            h1 { "Account" }
            @if let Some((t, bad)) = say { p.problem[bad].good[!bad] role="status" { (t) } }
            section.panel { h2 { "Your space" }
                p { "Photos: " (photos) (of(l.photos)) " · Videos: " (videos) (of(l.videos)) " · " (crate::site::size(bytes)) @if let Some(t) = l.total_mb { " of " (crate::site::size(t as u64 * 1_000_000)) } }
                p { a.button.quiet href="/export" { "Download everything I posted" } }
            }
            section.panel { h2 { "Where you're signed in" }
                ul { @for (hash, d, seen) in &devices { li { (d) span.dim { " · " @if *hash == this { "this device" } @else { "last used " (crate::site::when(*seen)) } } } } }
                form method="post" action="/account/signout" { button.quiet { "Sign out everywhere else" } }
            }
            section.panel { h2 { "Change password" }
                form method="post" action="/account/password" {
                    input type="hidden" name="username" autocomplete="username" value=(me.username);
                    label { "Password now" input type="password" name="old" autocomplete="current-password" required; }
                    label { "New password" input type="password" name="password" autocomplete="new-password" minlength="12" required; }
                    label { "New password again" input type="password" name="again" autocomplete="new-password" minlength="12" required; }
                    button { "Change password" }
                }
            }
            section.panel { h2 { "Sign out" } form method="post" action="/logout" { button.quiet { "Sign out" } } }
            details.panel { summary { "Delete my account" }
                p { "Your page, posts, photos, videos and comments are deleted from this site at once. Copies in the host's older backups stay until the host deletes those. Reports you sent to the host stay, without your name." }
                form method="post" action="/account/delete" {
                    label { "Password" input type="password" name="old" autocomplete="current-password" required; }
                    button.danger { "Delete everything" }
                }
            }
        } },
    ))
}

async fn signout_others(State(web): State<Web>, Me(me): Me, h: HeaderMap) -> Answer {
    let this = cookie(&h, web.https).map(|k| auth::digest(&k)).unwrap_or_default();
    web.db().execute("DELETE FROM sessions WHERE member=?1 AND hash<>?2", params![me.id, this]).map_err(broken)?;
    account_page(&web, &me, &h, Some(("Signed out everywhere else.", false)))
}

async fn confirm(web: &Web, me: &Member, f: &HashMap<String, String>) -> bool {
    web.throttle.take(&format!("confirm {}", me.id), 10, QUARTER)
        && auth::check(web, &me.username, field(f, "old").chars().take(300).collect()).await.is_some()
}

async fn new_password(State(web): State<Web>, Me(me): Me, h: HeaderMap, Form(f): Fields) -> Answer {
    if !confirm(&web, &me, &f).await {
        return account_page(&web, &me, &h, Some(("That isn't your password.", true)));
    }
    let p = match read_password(&web, &f, &me.username) {
        Ok(p) => p,
        Err(e) => return account_page(&web, &me, &h, Some((e, true))),
    };
    let pass = auth::hash_slowly(&web, p).await;
    let this = cookie(&h, web.https).map(|k| auth::digest(&k)).unwrap_or_default();
    {
        let db = web.db();
        db.execute("UPDATE members SET pass=?2 WHERE id=?1", params![me.id, pass]).map_err(broken)?;
        db.execute("DELETE FROM sessions WHERE member=?1 AND hash<>?2", params![me.id, this]).map_err(broken)?;
    }
    account_page(&web, &me, &h, Some(("Password changed. Other devices were signed out.", false)))
}

async fn delete_account(State(web): State<Web>, Me(me): Me, h: HeaderMap, Form(f): Fields) -> Answer {
    if !confirm(&web, &me, &f).await {
        return account_page(&web, &me, &h, Some(("That isn't your password.", true)));
    }
    remove_member(&web, me.id).map_err(broken)?;
    web.journal("A member deleted their account");
    Ok(with_cookie(door(&web, "Goodbye", None, html! { p { "Your account and everything you posted are gone from this site." } }), "", web.https))
}

macro_rules! asset {
    ($type:literal, $path:literal) => {
        get(|| async {
            (
                [(header::CONTENT_TYPE, $type), (header::CACHE_CONTROL, "public, max-age=86400")],
                Body::from(&include_bytes!(concat!("../static/", $path))[..]),
            )
        })
    };
}

async fn site_css(State(web): State<Web>) -> Response {
    let look = page::Look { accent: web.settings().accent, ..Default::default() };
    ([(header::CONTENT_TYPE, "text/css"), (header::CACHE_CONTROL, "public, max-age=86400")], look.css()).into_response()
}

async fn manifest(State(web): State<Web>) -> Response {
    let s = web.settings();
    let m = serde_json::json!({"name": s.name, "short_name": s.name, "start_url": "/", "display": "standalone", "background_color": "#111318", "theme_color": "#0d0f13",
        "icons": [{"src": "/static/icon.svg", "sizes": "any", "type": "image/svg+xml"}, {"src": "/static/icon-512.png", "sizes": "512x512", "type": "image/png"}]});
    ([(header::CONTENT_TYPE, "application/manifest+json")], m.to_string()).into_response()
}

async fn rules(State(web): State<Web>, Me(me): Me) -> Response {
    let r = web.settings().rules;
    shell(&web, Some(&me), "House rules", None, html! { div.narrow { section.panel { h1 { "House rules" } (crate::site::prose(&r)) } } })
}

pub fn router(web: Web) -> Router {
    Router::new()
        .route("/login", get(login_form).post(login))
        .route("/logout", post(logout))
        .route("/join", get(join_form).post(join))
        .route("/signup", get(signup_form).post(signup))
        .route("/reset", get(reset_form).post(reset))
        .route("/account", get(account))
        .route("/account/signout", post(signout_others))
        .route("/account/password", post(new_password))
        .route("/account/delete", post(delete_account))
        .route("/rules", get(rules))
        .route("/manifest.webmanifest", get(manifest))
        .route("/static/site.css", get(site_css))
        .route("/robots.txt", get(|| async { "User-agent: *\nDisallow: /\n" }))
        .route("/static/app.css", asset!("text/css", "app.css"))
        .route("/static/app.js", asset!("text/javascript", "app.js"))
        .route("/static/icon.svg", asset!("image/svg+xml", "icon.svg"))
        .route("/static/icon-512.png", asset!("image/png", "icon-512.png"))
        .route("/static/fonts/inter-400.woff2", asset!("font/woff2", "fonts/inter-latin-400-normal.woff2"))
        .route("/static/fonts/inter-700.woff2", asset!("font/woff2", "fonts/inter-latin-700-normal.woff2"))
        .route("/static/fonts/lora-400.woff2", asset!("font/woff2", "fonts/lora-latin-400-normal.woff2"))
        .route("/static/fonts/lora-700.woff2", asset!("font/woff2", "fonts/lora-latin-700-normal.woff2"))
        .route("/static/fonts/caveat-400.woff2", asset!("font/woff2", "fonts/caveat-latin-400-normal.woff2"))
        .route("/static/fonts/caveat-700.woff2", asset!("font/woff2", "fonts/caveat-latin-700-normal.woff2"))
        .route("/static/fonts/mono-400.woff2", asset!("font/woff2", "fonts/jetbrains-mono-latin-400-normal.woff2"))
        .route("/static/fonts/mono-700.woff2", asset!("font/woff2", "fonts/jetbrains-mono-latin-700-normal.woff2"))
        .route("/static/fonts/pirata-400.woff2", asset!("font/woff2", "fonts/pirata-one-latin-400-normal.woff2"))
        .merge(crate::site::routes())
        .fallback(|_: Uri| async { missing() })
        .layer(DefaultBodyLimit::max(256 << 10))
        .layer(axum::middleware::from_fn_with_state(web.clone(), guard))
        .with_state(web)
}

/// Plain text with its web addresses made clickable. Everything else is escaped by maud.
pub fn linked(s: &str) -> Html {
    html! { @for (i, w) in s.split(' ').enumerate() {
        @if i > 0 { " " }
        @let l = if w.starts_with("http://") || w.starts_with("https://") { page::web_link(w) } else { String::new() };
        @if l.is_empty() { (w) } @else { a href=(l) rel="noopener noreferrer nofollow" target="_blank" { (w) } }
    } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(known_name("smith.dedyn.io", "smith.dedyn.io") && known_name("smith.dedyn.io:8443", "smith.dedyn.io"));
        assert!(!known_name("evil.example", "smith.dedyn.io") && !known_name("evil.example", ""));
        assert!(!known_name("192.168.1.5.evil.example", "") && !known_name("", ""));
        assert!(known_name("192.168.1.5:8080", "") && known_name("[fe80::1]:80", "") && known_name("localhost", ""));
    }
}

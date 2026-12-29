// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! What members see: the front page, people, their own pages, photos, videos, comments.

use crate::auth;
use crate::page::{self, Favorite, Look, Page, FONTS, READY, SECTIONS};
use crate::state::*;
use crate::web::*;
use crate::{picture, video};
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, Multipart, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Form, Router};
use maud::html;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio_util::io::ReaderStream;

const HOUR: Duration = Duration::from_secs(3600);
type Q = Query<HashMap<String, String>>;

pub fn routes() -> Router<Web> {
    Router::new()
        .route("/", get(home))
        .route("/people", get(people))
        .route("/u/{name}", get(profile))
        .route("/u/{name}/look.css", get(look_css))
        .route("/edit", get(edit))
        .route("/edit/page", post(save_page))
        .route("/edit/look", post(save_look))
        .route("/upload", post(upload).layer(DefaultBodyLimit::disable()))
        .route("/m/{id}/{variant}", get(media))
        .route("/photo/{id}", get(photo))
        .route("/photo/{id}/delete", post(delete_photo))
        .route("/post/{id}", get(one_post))
        .route("/post/{id}/delete", post(delete_post))
        .route("/comment", post(comment))
        .route("/comment/{id}/delete", post(delete_comment))
        .route("/comment/{id}/approve", post(approve_comment))
        .route("/report", get(report_form).post(report))
        .route("/reports", get(reports))
        .route("/reports/{id}/done", post(report_done))
        .route("/export", get(export))
}

pub fn when(t: i64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_opt(t, 0).single().map(|d| d.format("%b %-d, %Y, %-I:%M %p").to_string()).unwrap_or_default()
}

pub fn size(b: u64) -> String {
    match b {
        0..1_000_000 => format!("{} KB", b / 1000),
        1_000_000..1_000_000_000 => format!("{} MB", b / 1_000_000),
        _ => format!("{:.1} GB", b as f64 / 1e9),
    }
}

pub fn prose(s: &str) -> Html {
    html! { @for p in s.split("\n\n") { p { @for (i, l) in p.lines().enumerate() { @if i > 0 { br; } (linked(l)) } } } }
}

/// Photos, videos and bytes a member has here.
pub fn used(app: &App, id: i64) -> (u32, u32, u64) {
    app.db()
        .query_row(
            "SELECT coalesce(sum(kind='photo'),0), coalesce(sum(kind='video'),0), coalesce(sum(bytes),0) FROM media WHERE member=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as u64)),
        )
        .unwrap_or_default()
}

fn face(m: &Member, class: &str) -> Html {
    html! { @match &m.avatar {
        Some(a) => img class=(class) src=(format!("/m/{a}/thumb")) alt="";
        None => span.letter class=(class) aria-hidden="true" { (m.display.chars().next().unwrap_or('?').to_uppercase()) }
    } }
}

struct Post {
    id: i64,
    who: Member,
    body: String,
    media: Option<String>,
    created: i64,
    talk: i64,
}

fn posts(web: &Web, clause: &str, key: i64) -> Result<Vec<Post>, Sorry> {
    let db = web.db();
    let mut q = db
        .prepare(&format!(
            "SELECT p.id,p.member,p.body,p.media,p.created,(SELECT count(*) FROM comments c WHERE c.post=p.id) FROM posts p JOIN members m ON m.id=p.member WHERE m.state='active' AND {clause} ORDER BY p.id DESC LIMIT 20"
        ))
        .map_err(broken)?;
    let rows: Vec<(i64, i64, String, Option<String>, i64, i64)> =
        q.query_map([key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))).map_err(broken)?.flatten().collect();
    Ok(rows
        .into_iter()
        .filter_map(|(id, m, body, media, created, talk)| Some(Post { id, who: member_by(&db, "id=?1", &m)?, body, media, created, talk }))
        .collect())
}

fn post_card(me: &Member, p: &Post) -> Html {
    html! { article.panel.post {
        div.who { a href=(format!("/u/{}", p.who.username)) { (face(&p.who, "face small")) strong { (p.who.display) } } a.dim href=(format!("/post/{}", p.id)) { (when(p.created)) } }
        (prose(&p.body))
        @if let Some(m) = &p.media { a href=(format!("/photo/{m}")) { img.wide src=(format!("/m/{m}/full")) alt=(format!("Photo posted by {}", p.who.display)) loading="lazy"; } }
        div.row {
            a.dim href=(format!("/post/{}", p.id)) { @if p.talk == 0 { "Reply" } @else if p.talk == 1 { "1 reply" } @else { (p.talk) " replies" } }
            (tools(me, p.who.id, &format!("/post/{}", p.id), "post"))
        }
    } }
}

/// "Delete" for those who may, "Report" for everyone else.
fn tools(me: &Member, owner: i64, link: &str, what: &str) -> Html {
    html! {
        @if me.id == owner || me.host {
            form.inline method="post" action=(format!("{link}/delete")) data-ask=(format!("Delete this {what}?")) { button.plain { "Delete" } }
        }
        @if me.id != owner { a.plain href=(format!("/report?link={link}")) { "Report" } }
    }
}

async fn home(State(web): State<Web>, Me(me): Me, Query(q): Q) -> Answer {
    let before = q.get("before").and_then(|b| b.parse().ok()).unwrap_or(i64::MAX);
    let list = posts(&web, "p.id<?1", before)?;
    let last = (list.len() == 20).then(|| list[19].id);
    Ok(shell(
        &web,
        Some(&me),
        "Home",
        None,
        html! { div.narrow {
            @if before == i64::MAX {
                form.panel method="post" action="/upload" enctype="multipart/form-data" data-upload {
                    input type="hidden" name="kind" value="post";
                    label { span.sr { "Write something" } textarea name="body" rows="3" maxlength="4000" placeholder=(format!("What's new, {}?", me.display)) {} }
                    div.row { label.file { "Add a photo" input type="file" name="file" accept="image/jpeg,image/png,image/webp,image/gif"; } button { "Post" } }
                    p.say role="status" {}
                }
            }
            @if list.is_empty() { section.panel { p { "Nothing here yet. Say hello!" } } }
            @for p in &list { (post_card(&me, p)) }
            @if let Some(l) = last { p { a.button.quiet href=(format!("/?before={l}")) { "Older posts" } } }
        } },
    ))
}

async fn people(State(web): State<Web>, Me(me): Me) -> Response {
    let all = members(&web.db(), "WHERE state='active' ORDER BY display COLLATE NOCASE");
    shell(
        &web,
        Some(&me),
        "People",
        None,
        html! {
            h1 { "People" }
            div.people { @for m in &all { a.panel href=(format!("/u/{}", m.username)) {
                (face(m, "face")) strong { (m.display) } span.dim { "@" (m.username) @if m.host { " · host" } }
            } } }
        },
    )
}

fn read_page(m: &Member) -> Page {
    let mut p: Page = serde_json::from_str(&m.page).unwrap_or_default();
    p.look = p.look.tidy();
    p.order.retain(|o| SECTIONS.iter().any(|s| s.0 == o));
    p
}

fn favorites(title: &str, list: &[Favorite]) -> Html {
    html! { @if !list.is_empty() { section.panel { h2 { (title) } ol.top { @for f in list { li {
        @if f.link.is_empty() { strong { (f.title) } } @else { a href=(f.link) rel="noopener noreferrer nofollow" target="_blank" { strong { (f.title) } } }
        @if !f.by.is_empty() { span.dim { " " (f.by) } }
    } } } } } }
}

fn gallery(web: &Web, id: i64, kind: &str) -> Result<Vec<(String, String)>, Sorry> {
    let db = web.db();
    let mut q = db.prepare("SELECT id,caption FROM media WHERE member=?1 AND kind=?2 ORDER BY created DESC, rowid DESC").map_err(broken)?;
    let v = q.query_map(params![id, kind], |r| Ok((r.get(0)?, r.get(1)?))).map_err(broken)?.flatten().collect();
    Ok(v)
}

async fn look_css(State(web): State<Web>, Me(_): Me, Path(name): Path<String>) -> Answer {
    let m = member_by(&web.db(), "username=?1", &name).ok_or_else(missing)?;
    Ok(([(header::CONTENT_TYPE, "text/css")], read_page(&m).look.css()).into_response())
}

struct Comment {
    id: i64,
    who: Member,
    body: String,
    approved: bool,
    created: i64,
}

fn comments(web: &Web, column: &str, id: i64) -> Result<Vec<Comment>, Sorry> {
    let db = web.db();
    let mut q = db.prepare(&format!("SELECT id,member,body,approved,created FROM comments WHERE {column}=?1 ORDER BY id")).map_err(broken)?;
    let rows: Vec<(i64, i64, String, bool, i64)> =
        q.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(broken)?.flatten().collect();
    Ok(rows
        .into_iter()
        .filter_map(|(id, m, body, approved, created)| Some(Comment { id, who: member_by(&db, "id=?1", &m)?, body, approved, created }))
        .filter(|c| c.who.state == "active")
        .collect())
}

fn talk(me: &Member, owner: i64, list: &[Comment], kind: &str, id: i64) -> Html {
    html! {
        @for c in list { @if c.approved || me.id == owner || me.id == c.who.id || me.host { div.comment id=(format!("c{}", c.id)) {
            div.who { a href=(format!("/u/{}", c.who.username)) { (face(&c.who, "face small")) strong { (c.who.display) } } span.dim { (when(c.created)) } }
            (prose(&c.body))
            div.row {
                @if !c.approved {
                    span.dim { "Waiting for approval" }
                    @if me.id == owner { form.inline method="post" action=(format!("/comment/{}/approve", c.id)) { button.plain { "Approve" } } }
                }
                @if me.id == owner || me.id == c.who.id || me.host { form.inline method="post" action=(format!("/comment/{}/delete", c.id)) data-ask="Delete this comment?" { button.plain { "Delete" } } }
                @if me.id != c.who.id { a.plain href=(format!("/report?link={}{id}%23c{}", if kind == "page" { "/u/" } else { "/post/" }, c.id)) { "Report" } }
            }
        } } }
        form method="post" action="/comment" {
            input type="hidden" name="kind" value=(kind); input type="hidden" name="id" value=(id);
            label { span.sr { "Your comment" } textarea name="body" rows="2" maxlength="2000" required placeholder="Write a comment" {} }
            button { "Send" }
        }
    }
}

async fn profile(State(web): State<Web>, Me(me): Me, Path(name): Path<String>, Query(q): Q) -> Answer {
    // Reports link to a page by its number, because names can change hands.
    let m = match name.parse::<i64>() {
        Ok(id) => member_by(&web.db(), "id=?1", &id).or_else(|| member_by(&web.db(), "username=?1", &name)),
        Err(_) => member_by(&web.db(), "username=?1", &name),
    };
    let m = m.filter(|m| m.state == "active" || me.host).ok_or_else(missing)?;
    let p = read_page(&m);
    let plain = q.contains_key("plain");
    let here = format!("/u/{}", m.username);
    let style = format!("{here}/look.css?v={}", &auth::digest(&m.page)[..12]);
    let mine = m.id == me.id;
    let mut blocks = vec![];
    for s in &p.order {
        blocks.push(match s.as_str() {
            "music" => favorites("Top music", &p.music),
            "movies" => favorites("Top movies", &p.movies),
            "creators" => favorites("Top creators", &p.creators),
            "links" => favorites("Links", &p.links),
            "photos" => {
                let g = gallery(&web, m.id, "photo")?;
                html! { @if !g.is_empty() { section.panel { h2 { "Photos" } div.grid { @for (id, c) in &g { a href=(format!("/photo/{id}")) { img src=(format!("/m/{id}/thumb")) alt=(if c.is_empty() { "Photo" } else { c }) loading="lazy"; } } } } } }
            }
            "videos" => {
                let g = gallery(&web, m.id, "video")?;
                html! { @if !g.is_empty() { section.panel { h2 { "Videos" } @for (id, c) in &g { figure {
                    video controls preload="metadata" playsinline src=(format!("/m/{id}/mp4#t=0.5")) {}
                    figcaption { @if c.is_empty() { a href=(format!("/photo/{id}")) { "Open" } } @else { a href=(format!("/photo/{id}")) { (c) } } }
                } } } } }
            }
            "posts" => {
                let l = posts(&web, "p.member=?1", m.id)?;
                html! { @if !l.is_empty() { section.panel { h2 { "Latest posts" } @for x in l.iter().take(5) { div.comment { a.dim href=(format!("/post/{}", x.id)) { (when(x.created)) } (prose(&x.body)) } } } } }
            }
            _ => html! {},
        });
    }
    let list = if p.comments == "off" { vec![] } else { comments(&web, "page", m.id)? };
    let shown = list.iter().filter(|c| c.approved || mine || me.host).count();
    let waiting = list.iter().filter(|c| !c.approved).count();
    Ok(shell(
        &web,
        Some(&me),
        &m.display,
        (!plain).then_some(style.as_str()),
        html! { div.profile {
            section.panel.about {
                (face(&m, "face big"))
                div {
                    h1 { (m.display) }
                    p.dim { "@" (m.username) @if m.host { " · host" } @if m.state != "active" { " · " (m.state) } }
                    @if !p.mood.is_empty() { p.mood { (p.mood) } }
                }
                div.story { @if p.about.is_empty() { @if mine { p { "Tell people who you are. " a href="/edit" { "Write your About Me" } } } @else { p.dim { (m.display) " hasn't written anything here yet." } } } @else { (prose(&p.about)) } }
                div.row {
                    @if mine { a.button href="/edit" { "Edit my page" } }
                    @if plain { a.plain href=(here) { "Show their design" } } @else { a.plain href=(format!("{here}?plain=1")) { "Plain view" } }
                    @if !mine { a.plain href=(format!("/report?link=/u/{}", m.id)) { "Report" } }
                }
            }
            div.sections { @for b in &blocks { (b) } }
            @if p.comments != "off" {
                details.panel open[mine && waiting > 0] { summary { "Comments (" (shown) ")" }
                    @if p.comments == "approve" && !mine { p.dim { (m.display) " looks at comments before others see them." } }
                    (talk(&me, m.id, &list, "page", m.id))
                }
            }
        } },
    ))
}

fn rows(kind: &str, title: &str, by: &str, list: &[Favorite], hint: &str) -> Html {
    let n = (list.len() + 3).clamp(5, 10);
    html! { details.panel { summary { (title) } p.dim { (hint) }
        @for i in 0..n { @let f = list.get(i).cloned().unwrap_or_default(); div.triple {
            input name=(format!("{kind}_title_{i}")) value=(f.title) maxlength="100" placeholder=(format!("{}.", i + 1)) aria-label=(format!("{title} {}, title", i + 1));
            input name=(format!("{kind}_by_{i}")) value=(f.by) maxlength="100" placeholder=(by) aria-label=(format!("{title} {}, {by}", i + 1));
            input name=(format!("{kind}_link_{i}")) value=(f.link) maxlength="500" placeholder="Link (optional)" aria-label=(format!("{title} {}, link", i + 1));
        } }
    } }
}

async fn edit(State(web): State<Web>, Me(me): Me, Query(q): Q) -> Answer {
    let p = read_page(&me);
    let l = &p.look;
    let set = web.settings();
    let lim = web.limits_of(&me);
    let (photos, videos, _) = used(&web, me.id);
    let left = |max: Option<u32>, n: u32| max.map(|m| format!("{} of {m} left", m.saturating_sub(n))).unwrap_or("No limit".into());
    let color = |name: &str, label: &str, v: &str| html! { label.color { input type="color" name=(name) value=(v); (label) } };
    let mut order: Vec<&str> = p.order.iter().map(|s| s.as_str()).collect();
    for s in SECTIONS {
        if !order.contains(&s.0) {
            order.push(s.0);
        }
    }
    Ok(shell(
        &web,
        Some(&me),
        "Edit my page",
        None,
        html! { div.narrow {
            h1 { "Edit my page" }
            @if q.contains_key("saved") { p.good role="status" { "Saved. " a href=(format!("/u/{}", me.username)) { "Look at my page" } } }
            @if l.hard_to_read() { p.problem { "Your colors are hard to read together. Visitors can choose the plain view, but a lighter or darker text color would help." } }
            form method="post" action="/edit/page" {
                section.panel { h2 { "About me" }
                    label { "Name people see" input name="display" value=(me.display) maxlength="40" required; }
                    label { "Mood or motto" input name="mood" value=(p.mood) maxlength="100"; }
                    label { "About me" textarea name="about" rows="8" maxlength="6000" { (p.about) } }
                }
                (rows("music", "Top music", "Artist", &p.music, "Songs, albums or bands, best first."))
                (rows("movies", "Top movies", "Year or director", &p.movies, "Films and shows, best first."))
                (rows("creators", "Top creators", "What they make", &p.creators, "People whose work you follow."))
                (rows("links", "Links", "What it is", &p.links, "Your own places on the web."))
                section.panel { h2 { "Order" }
                    p.dim { "The number says where a block comes. Leave it empty to hide the block." }
                    div.order { @for (i, s) in order.iter().enumerate() { @let name = SECTIONS.iter().find(|x| x.0 == *s).map(|x| x.1).unwrap_or_default();
                        label { input type="number" min="1" max="9" name=(format!("order_{s}")) value=[p.order.iter().any(|o| o == s).then_some(i + 1)]; (name) }
                    } }
                    label { "Comments on my page" select name="comments" {
                        option value="open" selected[p.comments == "open"] { "Everyone here can comment" }
                        option value="approve" selected[p.comments == "approve"] { "I approve each one first" }
                        option value="off" selected[p.comments == "off"] { "Off" }
                    } }
                    button { "Save" }
                }
            }
            form.panel #look method="post" action="/edit/look" { h2 { "Design" }
                p { "Start from a ready-made look:" }
                div.row { @for (name, c) in READY { button.quiet.swatch type="submit" name="ready" value=(name) data-colors=(c.join(",")) { (name) } } }
                div.row { (color("background", "Background", &l.background)) (color("panel", "Panels", &l.panel)) (color("text", "Text", &l.text)) (color("accent", "Highlights", &l.accent)) }
                label { "Letters" select name="font" { @for f in FONTS { option value=(f.0) selected[f.0 == l.font] { (f.1) } } } }
                label { "Layout" select name="columns" { option value="2" selected[l.columns == 2] { "Two columns on big screens" } option value="1" selected[l.columns == 1] { "One column" } } }
                label { "How solid the panels are" input type="range" name="solid" min="40" max="100" value=(l.solid); }
                label { "How round the corners are" input type="range" name="round" min="0" max="28" value=(l.round); }
                label { "Background picture" select name="fit" { option value="cover" selected[l.fit == "cover"] { "Fills the screen" } option value="tile" selected[l.fit == "tile"] { "Repeats like wallpaper" } } }
                @if l.image.is_some() { label.check { input type="checkbox" name="noimage" value="1"; "Remove my background picture" } }
                div #preview { div.panel { strong { "This is how it looks" } p { "Ordinary text, and " a { "a highlight" } "." } } }
                button { "Save design" }
            }
            (sender("avatar", "Photo of you", "It's cut to a square.", false, false))
            (sender("background", "Background picture", "Shown behind your page.", false, false))
            (sender("photo", "Add photos", &format!("{}. Where a photo was taken is removed.", left(lim.photos, photos)), true, true))
            (sender("video", "Add a video", &format!(
                "{}{}{}. MP4 straight from a phone's camera works ({}). Where it was filmed is removed.",
                left(lim.videos, videos),
                lim.video_minutes.map(|m| format!(", up to {m} minutes")).unwrap_or_default(),
                lim.video_mb.map(|m| format!(", up to {m} MB")).unwrap_or_default(),
                set.video_types.iter().map(|t| nice(t)).collect::<Vec<_>>().join(", ")), false, true))
        } },
    ))
}

pub fn nice(codec: &str) -> &'static str {
    match codec {
        "h264" => "H.264",
        "hevc" => "H.265",
        "av1" => "AV1",
        "vp9" => "VP9",
        _ => "?",
    }
}

fn sender(kind: &str, title: &str, hint: &str, many: bool, caption: bool) -> Html {
    let accept = if kind == "video" { "video/mp4,video/quicktime" } else { "image/jpeg,image/png,image/webp,image/gif" };
    html! { form.panel method="post" action="/upload" enctype="multipart/form-data" data-upload {
        h2 { (title) } p.dim { (hint) }
        input type="hidden" name="kind" value=(kind);
        @if caption { label { "Caption" input name="caption" maxlength="200"; } }
        input type="file" name="file" accept=(accept) multiple[many] required aria-label=(title);
        button { "Upload" }
        progress max="100" value="0" hidden {}
        p.say role="status" {}
    } }
}

fn get_line(f: &HashMap<String, String>, k: &str, max: usize) -> String {
    page::line(f.get(k).map(|s| s.as_str()).unwrap_or_default(), max)
}

async fn save_page(State(web): State<Web>, Me(me): Me, Form(f): Fields) -> Answer {
    let mut p = read_page(&me);
    let list = |kind: &str| -> Vec<Favorite> {
        (0..10)
            .map(|i| Favorite {
                title: get_line(&f, &format!("{kind}_title_{i}"), 100),
                by: get_line(&f, &format!("{kind}_by_{i}"), 100),
                link: page::web_link(&get_line(&f, &format!("{kind}_link_{i}"), 500)),
            })
            .map(|mut x| {
                if x.title.is_empty() {
                    x.title = x.link.trim_start_matches("https://").trim_start_matches("http://").to_string();
                }
                x
            })
            .filter(|x| !x.title.is_empty())
            .collect()
    };
    p.mood = get_line(&f, "mood", 100);
    p.about = page::text(f.get("about").map(|s| s.as_str()).unwrap_or_default(), 6000);
    (p.music, p.movies, p.creators, p.links) = (list("music"), list("movies"), list("creators"), list("links"));
    let mut order: Vec<(u32, &str)> = SECTIONS.iter().filter_map(|s| Some((get_line(&f, &format!("order_{}", s.0), 3).parse().ok()?, s.0))).collect();
    order.sort_by_key(|o| o.0);
    p.order = order.into_iter().map(|o| o.1.to_string()).collect();
    p.comments = match f.get("comments").map(|s| s.as_str()) {
        Some("approve") => "approve",
        Some("off") => "off",
        _ => "open",
    }
    .into();
    let display = get_line(&f, "display", 40);
    let display = if display.is_empty() { me.display.clone() } else { display };
    web.db()
        .execute("UPDATE members SET display=?2, page=?3 WHERE id=?1", params![me.id, display, serde_json::to_string(&p).map_err(broken)?])
        .map_err(broken)?;
    Ok(go("/edit?saved"))
}

async fn save_look(State(web): State<Web>, Me(me): Me, Form(f): Fields) -> Answer {
    let mut p = read_page(&me);
    let s = |k: &str| get_line(&f, k, 20);
    let old = p.look.image.clone();
    let mut look = Look {
        background: s("background"),
        panel: s("panel"),
        text: s("text"),
        accent: s("accent"),
        font: s("font"),
        columns: s("columns").parse().unwrap_or(2),
        image: old.clone(),
        fit: s("fit"),
        solid: s("solid").parse().unwrap_or(92),
        round: s("round").parse().unwrap_or(14),
    };
    if let Some((_, c)) = READY.iter().find(|r| r.0 == s("ready")) {
        [look.background, look.panel, look.text, look.accent] = c.map(String::from);
    }
    if f.contains_key("noimage") {
        look.image = None;
    }
    p.look = look.tidy();
    web.db().execute("UPDATE members SET page=?2 WHERE id=?1", params![me.id, serde_json::to_string(&p).map_err(broken)?]).map_err(broken)?;
    if let (Some(o), None) = (old, &p.look.image) {
        web.delete_media(&o);
    }
    Ok(go("/edit?saved#look"))
}

/// The file being received. Deleted by itself unless it's moved into place, and while it
/// exists the member can't start another, so two uploads can't both take the last free spot.
struct Incoming<'a> {
    app: &'a App,
    member: i64,
    path: PathBuf,
}

impl<'a> Incoming<'a> {
    fn new(app: &'a App, member: i64) -> Result<Self, Sorry> {
        let mut m = app.incoming.lock().unwrap_or_else(|e| e.into_inner());
        if m.contains_key(&member) {
            return Err(Sorry(StatusCode::CONFLICT, "You're already uploading something. Please wait until that's done.".into()));
        }
        m.insert(member, 0);
        Ok(Incoming { app, member, path: app.data.join("tmp").join(auth::hex(&auth::random::<16>())) })
    }
}

impl Drop for Incoming<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
        self.app.incoming.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.member);
    }
}

async fn upload(State(web): State<Web>, Me(me): Me, mut form: Multipart) -> Answer {
    if !web.throttle.take(&format!("upload {}", me.id), 300, HOUR) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "That's a lot of uploads. Please wait an hour.".into()));
    }
    let lim = web.limits_of(&me);
    let inc = Incoming::new(&web, me.id)?;
    let (photos, videos, bytes) = used(&web, me.id);
    let left = lim.total_mb.map(|t| (t as u64 * 1_000_000).saturating_sub(bytes));
    let (mut kind, mut body, mut caption, mut got) = (String::new(), String::new(), String::new(), 0u64);
    // "kind" comes first in our own forms, so it's known before the file starts.
    while let Some(mut part) = form.next_field().await.map_err(|_| no("The upload was cut off. Please try again."))? {
        let name = part.name().unwrap_or_default().to_string();
        if name == "file" {
            let max = if kind == "video" { lim.video_mb.map(|m| m as u64 * 1_000_000).unwrap_or(u64::MAX) } else { picture::MAX_PICTURE };
            let mut out = tokio::fs::File::create(&inc.path).await.map_err(broken)?;
            got = 0;
            while let Some(c) = part.chunk().await.map_err(|_| no("The upload was cut off. Please try again."))? {
                got += c.len() as u64;
                if got > max {
                    return Err(Sorry(StatusCode::PAYLOAD_TOO_LARGE, format!("That file is too big. The limit is {}.", size(max))));
                }
                if kind == "video" && left.is_some_and(|l| got > l) {
                    return Err(Sorry(
                        StatusCode::PAYLOAD_TOO_LARGE,
                        "That doesn't fit in your space here. Delete something first, or ask the host for more.".into(),
                    ));
                }
                if got % (16 << 20) < c.len() as u64 && !web.room_for(64 << 20) {
                    return Err(Sorry(StatusCode::INSUFFICIENT_STORAGE, "The host's computer is almost full. Please tell the host.".into()));
                }
                out.write_all(&c).await.map_err(broken)?;
            }
            out.flush().await.map_err(broken)?;
        } else {
            let mut t = Vec::new();
            while let Some(c) = part.chunk().await.map_err(|_| no("The upload was cut off."))? {
                if t.len() + c.len() > 20_000 {
                    return Err(no("That text is too long."));
                }
                t.extend_from_slice(&c);
            }
            let t = String::from_utf8_lossy(&t).to_string();
            match name.as_str() {
                "kind" => kind = t,
                "body" => body = page::text(&t, 4000),
                "caption" => caption = page::line(&t, 200),
                _ => {}
            }
        }
    }
    if !["post", "photo", "video", "avatar", "background"].contains(&kind.as_str()) {
        return Err(no("The site didn't understand that upload."));
    }
    if kind == "post" && got == 0 {
        if body.is_empty() {
            return Err(no("Write something or add a photo first."));
        }
        new_post(&web, &me, &body, None)?;
        return Ok(go("/"));
    }
    if got == 0 {
        return Err(no("Please choose a file first."));
    }
    let full = |n: Option<u32>, have: u32| n.is_some_and(|n| have >= n);
    if (matches!(kind.as_str(), "photo" | "post") && full(lim.photos, photos)) || (kind == "video" && full(lim.videos, videos)) {
        return Err(no("You've reached your limit here. Delete one first, or ask the host for more."));
    }
    let id = auth::hex(&auth::random::<16>());
    let (stored, seconds) = if kind == "video" {
        let path = inc.path.clone();
        let v = tokio::task::spawn_blocking(move || video::clean(&path)).await.map_err(broken)?.map_err(|e| no(&e))?;
        let types = web.settings().video_types;
        if !types.iter().any(|t| t == v.codec) {
            let ok: Vec<_> = types.iter().map(|t| nice(t)).collect();
            return Err(no(&format!(
                "This site doesn't take {} videos. It takes: {}. Phones have a camera setting for this, often called \"most compatible\".",
                nice(v.codec),
                ok.join(", ")
            )));
        }
        if lim.video_minutes.is_some_and(|m| v.seconds > m as u64 * 60) {
            return Err(no(&format!("That video is longer than {} minutes, the limit here.", lim.video_minutes.unwrap_or(0))));
        }
        tokio::fs::rename(&inc.path, web.media_path(&id, "mp4")).await.map_err(broken)?;
        (got, Some(v.seconds as i64))
    } else {
        let _turn = web.pictures.acquire().await;
        let path = inc.path.clone();
        let (side, square) = if kind == "avatar" { (1024, true) } else { (2560, false) };
        let pic = tokio::task::spawn_blocking(move || picture::remake(&path, side, square)).await.map_err(broken)?.map_err(|e| no(&e))?;
        let n = (pic.full.len() + pic.thumb.len()) as u64;
        if left.is_some_and(|l| n > l) {
            return Err(no("That doesn't fit in your space here. Delete something first, or ask the host for more."));
        }
        if !web.room_for(n) {
            return Err(Sorry(StatusCode::INSUFFICIENT_STORAGE, "The host's computer is almost full. Please tell the host.".into()));
        }
        std::fs::write(web.media_path(&id, "full"), &pic.full).map_err(broken)?;
        std::fs::write(web.media_path(&id, "thumb"), &pic.thumb).map_err(broken)?;
        (n, None)
    };
    let store = if kind == "post" { "photo" } else { kind.as_str() };
    let saved = web.db().execute(
        "INSERT INTO media(id,member,kind,bytes,caption,seconds,created) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![id, me.id, store, stored as i64, caption, seconds, now()],
    );
    if let Err(e) = saved {
        web.delete_media(&id);
        return Err(broken(e));
    }
    let here = format!("/u/{}", me.username);
    match kind.as_str() {
        "post" => {
            new_post(&web, &me, &body, Some(&id))?;
            Ok(go("/"))
        }
        "avatar" => {
            web.db().execute("UPDATE members SET avatar=?2 WHERE id=?1", params![me.id, id]).map_err(broken)?;
            if let Some(o) = &me.avatar {
                web.delete_media(o);
            }
            Ok(go(&here))
        }
        "background" => {
            let fresh = member_by(&web.db(), "id=?1", &me.id).ok_or_else(missing)?;
            let mut p = read_page(&fresh);
            let old = p.look.image.replace(id);
            web.db().execute("UPDATE members SET page=?2 WHERE id=?1", params![me.id, serde_json::to_string(&p).map_err(broken)?]).map_err(broken)?;
            if let Some(o) = old {
                web.delete_media(&o);
            }
            Ok(go(&here))
        }
        _ => Ok(go(&here)),
    }
}

fn new_post(web: &Web, me: &Member, body: &str, media: Option<&str>) -> Result<(), Sorry> {
    if !web.throttle.take(&format!("post {}", me.id), 60, HOUR) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "That's a lot of posts. Please wait a while.".into()));
    }
    web.db().execute("INSERT INTO posts(member,body,media,created) VALUES(?1,?2,?3,?4)", params![me.id, body, media, now()]).map_err(broken)?;
    Ok(())
}

async fn media(State(web): State<Web>, Me(me): Me, Path((id, variant)): Path<(String, String)>, h: HeaderMap) -> Answer {
    let kind = match variant.as_str() {
        "full" | "thumb" => "image/jpeg",
        "mp4" => "video/mp4",
        _ => return Err(missing()),
    };
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(missing());
    }
    let state: Option<String> = web
        .db()
        .query_row("SELECT m.state FROM media x JOIN members m ON m.id=x.member WHERE x.id=?1", [&id], |r| r.get(0))
        .optional()
        .map_err(broken)?;
    if state.is_none_or(|s| s != "active" && !me.host) {
        return Err(missing());
    }
    let mut f = tokio::fs::File::open(web.media_path(&id, &variant)).await.map_err(|_| missing())?;
    let len = f.metadata().await.map_err(broken)?.len();
    let base = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=86400"),
        (header::ACCEPT_RANGES, "bytes"),
        (header::CONTENT_SECURITY_POLICY, "default-src 'none'; sandbox"),
    ];
    // Players ask for pieces of a video: "bytes=from-to".
    let range = h
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("bytes="))
        .and_then(|v| v.split_once('-'))
        .filter(|(_, b)| !b.contains(','));
    if let Some((a, b)) = range {
        let (from, to) = match (a.parse::<u64>(), b.parse::<u64>()) {
            (Ok(a), Ok(b)) => (a, b.min(len.saturating_sub(1))),
            (Ok(a), Err(_)) => (a, len.saturating_sub(1)),
            (Err(_), Ok(n)) => (len.saturating_sub(n), len.saturating_sub(1)),
            _ => (1, 0),
        };
        if from > to || from >= len {
            return Ok((StatusCode::RANGE_NOT_SATISFIABLE, [(header::CONTENT_RANGE, format!("bytes */{len}"))]).into_response());
        }
        f.seek(std::io::SeekFrom::Start(from)).await.map_err(broken)?;
        let n = to - from + 1;
        let body = Body::from_stream(ReaderStream::with_capacity(f.take(n), 64 << 10));
        return Ok((
            StatusCode::PARTIAL_CONTENT,
            base,
            [(header::CONTENT_LENGTH, n.to_string()), (header::CONTENT_RANGE, format!("bytes {from}-{to}/{len}"))],
            body,
        )
            .into_response());
    }
    Ok((base, [(header::CONTENT_LENGTH, len.to_string())], Body::from_stream(ReaderStream::with_capacity(f, 64 << 10))).into_response())
}

async fn photo(State(web): State<Web>, Me(me): Me, Path(id): Path<String>) -> Answer {
    let row: Option<(i64, String, String, i64)> = web
        .db()
        .query_row("SELECT member,kind,caption,created FROM media WHERE id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .optional()
        .map_err(broken)?;
    let (owner, kind, caption, created) = row.ok_or_else(missing)?;
    let who = member_by(&web.db(), "id=?1", &owner).filter(|m| m.state == "active" || me.host).ok_or_else(missing)?;
    Ok(shell(
        &web,
        Some(&me),
        if caption.is_empty() { "Photo" } else { &caption },
        None,
        html! { section.panel.one {
            @if kind == "video" { video controls autoplay playsinline src=(format!("/m/{id}/mp4")) {} } @else { img src=(format!("/m/{id}/full")) alt=(if caption.is_empty() { "Photo" } else { &caption }); }
            @if !caption.is_empty() { p { (linked(&caption)) } }
            div.row { a href=(format!("/u/{}", who.username)) { (who.display) } span.dim { (when(created)) } (tools(&me, owner, &format!("/photo/{id}"), if kind == "video" { "video" } else { "photo" })) }
        } },
    ))
}

async fn delete_photo(State(web): State<Web>, Me(me): Me, Path(id): Path<String>) -> Answer {
    let row: Option<(i64, String)> =
        web.db().query_row("SELECT member,kind FROM media WHERE id=?1", [&id], |r| Ok((r.get(0)?, r.get(1)?))).optional().map_err(broken)?;
    let (owner, kind) = row.filter(|r| r.0 == me.id || me.host).ok_or_else(missing)?;
    if kind == "avatar" {
        web.db().execute("UPDATE members SET avatar=NULL WHERE id=?1", [owner]).map_err(broken)?;
    }
    web.delete_media(&id);
    if owner != me.id {
        web.journal_of(&me.username, &format!("{{}} removed a {kind} of another member"));
    }
    let name = member_by(&web.db(), "id=?1", &owner).map(|m| m.username).unwrap_or_default();
    Ok(go(&format!("/u/{name}")))
}

async fn one_post(State(web): State<Web>, Me(me): Me, Path(id): Path<i64>) -> Answer {
    let p = posts(&web, "p.id=?1", id)?.pop().ok_or_else(missing)?;
    let list = comments(&web, "post", id)?;
    Ok(shell(
        &web,
        Some(&me),
        "Post",
        None,
        html! { div.narrow { (post_card(&me, &p)) section.panel { h2 { "Replies" } (talk(&me, p.who.id, &list, "post", id)) } } },
    ))
}

async fn delete_post(State(web): State<Web>, Me(me): Me, Path(id): Path<i64>) -> Answer {
    let owner: Option<i64> = web.db().query_row("SELECT member FROM posts WHERE id=?1", [id], |r| r.get(0)).optional().map_err(broken)?;
    let owner = owner.filter(|o| *o == me.id || me.host).ok_or_else(missing)?;
    web.db().execute("DELETE FROM posts WHERE id=?1", [id]).map_err(broken)?;
    if owner != me.id {
        web.journal_of(&me.username, "{} removed a post of another member");
    }
    Ok(go("/"))
}

async fn comment(State(web): State<Web>, Me(me): Me, Form(f): Fields) -> Answer {
    let body = page::text(f.get("body").map(|s| s.as_str()).unwrap_or_default(), 2000);
    if body.is_empty() {
        return Err(no("There's nothing in that comment."));
    }
    if !web.throttle.take(&format!("comment {}", me.id), 120, HOUR) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "That's a lot of comments. Please wait a while.".into()));
    }
    let id: i64 = f.get("id").and_then(|i| i.parse().ok()).ok_or_else(missing)?;
    if f.get("kind").is_some_and(|k| k == "page") {
        let owner = member_by(&web.db(), "id=?1", &id).filter(|m| m.state == "active").ok_or_else(missing)?;
        let p = read_page(&owner);
        if p.comments == "off" {
            return Err(no("Comments are off on that page."));
        }
        let ok = p.comments == "open" || owner.id == me.id;
        web.db()
            .execute("INSERT INTO comments(member,page,body,approved,created) VALUES(?1,?2,?3,?4,?5)", params![me.id, id, body, ok, now()])
            .map_err(broken)?;
        return Ok(go(&format!("/u/{}", owner.username)));
    }
    posts(&web, "p.id=?1", id)?.pop().ok_or_else(missing)?;
    web.db().execute("INSERT INTO comments(member,post,body,created) VALUES(?1,?2,?3,?4)", params![me.id, id, body, now()]).map_err(broken)?;
    Ok(go(&format!("/post/{id}")))
}

/// (writer, owner of the page or post, where it is)
fn comment_place(web: &Web, id: i64) -> Result<(i64, i64, String), Sorry> {
    web.db()
        .query_row(
            "SELECT c.member, coalesce(c.page,p.member), CASE WHEN c.page IS NULL THEN '/post/'||c.post ELSE '/u/'||m.username END
             FROM comments c LEFT JOIN posts p ON p.id=c.post LEFT JOIN members m ON m.id=c.page WHERE c.id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .map_err(|_| missing())
}

async fn delete_comment(State(web): State<Web>, Me(me): Me, Path(id): Path<i64>) -> Answer {
    let (writer, owner, place) = comment_place(&web, id)?;
    if me.id != writer && me.id != owner && !me.host {
        return Err(missing());
    }
    web.db().execute("DELETE FROM comments WHERE id=?1", [id]).map_err(broken)?;
    Ok(go(&place))
}

async fn approve_comment(State(web): State<Web>, Me(me): Me, Path(id): Path<i64>) -> Answer {
    let (_, owner, place) = comment_place(&web, id)?;
    if me.id != owner {
        return Err(missing());
    }
    web.db().execute("UPDATE comments SET approved=1 WHERE id=?1", [id]).map_err(broken)?;
    Ok(go(&place))
}

fn local_link(s: &str) -> Option<String> {
    let s = page::line(s, 200);
    let ok = ["/u/", "/post/", "/photo/"].iter().any(|p| s.starts_with(p))
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"/_#".contains(&b))
        && !s.contains("//");
    ok.then_some(s)
}

async fn report_form(State(web): State<Web>, Me(me): Me, Query(q): Q) -> Answer {
    let link = q.get("link").and_then(|l| local_link(l)).ok_or_else(missing)?;
    Ok(shell(
        &web,
        Some(&me),
        "Report",
        None,
        html! { div.narrow { section.panel { h1 { "Tell the host" }
            p { "Only the host sees this, with your name. The person you're reporting isn't told." }
            form method="post" action="/report" { input type="hidden" name="link" value=(link); label { "What's wrong?" textarea name="reason" rows="4" maxlength="1000" required {} } button { "Send" } }
            p.dim { "If someone is in danger, call the emergency number where you live. The host may not see this right away." }
        } } },
    ))
}

async fn report(State(web): State<Web>, Me(me): Me, Form(f): Fields) -> Answer {
    let link = f.get("link").and_then(|l| local_link(l)).ok_or_else(missing)?;
    if !web.throttle.take(&format!("report {}", me.id), 20, HOUR * 24) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "You've sent many reports today. Please talk to the host directly.".into()));
    }
    let reason = page::text(f.get("reason").map(|s| s.as_str()).unwrap_or_default(), 1000);
    web.db().execute("INSERT INTO reports(reporter,link,reason,created) VALUES(?1,?2,?3,?4)", params![me.id, link, reason, now()]).map_err(broken)?;
    Ok(shell(
        &web,
        Some(&me),
        "Thank you",
        None,
        html! { div.narrow { section.panel { h1 { "Thank you" } p { "The host will look at it." } p { a href="/" { "Home" } } } } },
    ))
}

async fn reports(State(web): State<Web>, Host(me): Host) -> Answer {
    let list: Vec<(i64, Option<String>, String, String, i64)> = {
        let db = web.db();
        let mut q = db
            .prepare(
                "SELECT r.id,m.display,r.link,r.reason,r.created FROM reports r LEFT JOIN members m ON m.id=r.reporter WHERE done=0 ORDER BY r.id",
            )
            .map_err(broken)?;
        let v = q.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).map_err(broken)?.flatten().collect();
        v
    };
    Ok(shell(
        &web,
        Some(&me),
        "Reports",
        None,
        html! { div.narrow { h1 { "Reports" }
            @if list.is_empty() { section.panel { p { "Nothing to look at." } } }
            @for (id, who, link, why, t) in &list { section.panel {
                p.dim { (who.as_deref().unwrap_or("A former member")) " · " (when(*t)) }
                (prose(why))
                div.row { a.button.quiet href=(link) { "Look at it" } form.inline method="post" action=(format!("/reports/{id}/done")) { button { "Done" } } }
            } }
            p.dim { "Suspending someone is done in Phosphor Host on the server." }
        } },
    ))
}

async fn report_done(State(web): State<Web>, Host(_): Host, Path(id): Path<i64>) -> Answer {
    web.db().execute("UPDATE reports SET done=1 WHERE id=?1", [id]).map_err(broken)?;
    Ok(go("/reports"))
}

/// Everything a member put here, as one ZIP file.
async fn export(State(web): State<Web>, Me(me): Me) -> Answer {
    if !web.throttle.take(&format!("export {}", me.id), 5, HOUR) {
        return Err(Sorry(StatusCode::TOO_MANY_REQUESTS, "Please wait an hour before downloading everything again.".into()));
    }
    let (_, _, bytes) = used(&web, me.id);
    if !web.room_for(bytes) {
        return Err(Sorry(StatusCode::INSUFFICIENT_STORAGE, "The host's computer doesn't have room to pack this. Please tell the host.".into()));
    }
    let inc = Incoming::new(&web, me.id)?;
    let (path, app, who) = (inc.path.clone(), web.app.clone(), me.clone());
    tokio::task::spawn_blocking(move || pack(&app, &who, &path)).await.map_err(broken)?.map_err(broken)?;
    let f = tokio::fs::File::open(&inc.path).await.map_err(broken)?;
    let len = f.metadata().await.map_err(broken)?.len();
    drop(inc); // the open file stays readable; the name is gone, so nothing is left behind
    let name = format!("attachment; filename=\"{}.zip\"", me.username);
    Ok((
        [(header::CONTENT_TYPE, "application/zip".to_string()), (header::CONTENT_DISPOSITION, name), (header::CONTENT_LENGTH, len.to_string())],
        Body::from_stream(ReaderStream::new(f)),
    )
        .into_response())
}

fn pack(app: &App, me: &Member, path: &std::path::Path) -> Result<(), String> {
    use std::io::Write;
    let e = |e: &dyn std::fmt::Display| e.to_string();
    let (posts, comments, files) = {
        let db = app.db();
        let grab = |sql: &str| -> Result<Vec<serde_json::Value>, String> {
            let mut q = db.prepare(sql).map_err(|x| e(&x))?;
            let v = q
                .query_map([me.id], |r| {
                    Ok(serde_json::json!({"text": r.get::<_, String>(0)?, "written": when(r.get(1)?), "file": r.get::<_, Option<String>>(2)?}))
                })
                .map_err(|x| e(&x))?
                .flatten()
                .collect();
            Ok(v)
        };
        let posts = grab("SELECT body,created,media FROM posts WHERE member=?1 ORDER BY id")?;
        let comments = grab("SELECT body,created,NULL FROM comments WHERE member=?1 ORDER BY id")?;
        let mut q = db.prepare("SELECT id,kind,caption,created FROM media WHERE member=?1 ORDER BY created").map_err(|x| e(&x))?;
        let files: Vec<(String, String, String, i64)> =
            q.query_map([me.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(|x| e(&x))?.flatten().collect();
        (posts, comments, files)
    };
    let mut z = zip::ZipWriter::new(std::fs::File::create(path).map_err(|x| e(&x))?);
    let opt = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored).large_file(true);
    let list: Vec<_> = files.iter().map(|f| serde_json::json!({"file": f.0, "kind": f.1, "caption": f.2, "added": when(f.3)})).collect();
    let page: serde_json::Value = serde_json::from_str(&me.page).unwrap_or_default();
    let all = serde_json::json!({"username": me.username, "name": me.display, "email": me.email, "joined": when(me.created), "page": page, "posts": posts, "comments": comments, "files": list});
    z.start_file("everything.json", opt).map_err(|x| e(&x))?;
    z.write_all(&serde_json::to_vec_pretty(&all).map_err(|x| e(&x))?).map_err(|x| e(&x))?;
    for (id, kind, _, _) in &files {
        let (variant, ext) = if kind == "video" { ("mp4", "mp4") } else { ("full", "jpg") };
        z.start_file(format!("{kind}s/{id}.{ext}"), opt).map_err(|x| e(&x))?;
        let mut f = std::fs::File::open(app.media_path(id, variant)).map_err(|x| e(&x))?;
        std::io::copy(&mut f, &mut z).map_err(|x| e(&x))?;
    }
    z.finish().map_err(|x| e(&x))?;
    Ok(())
}

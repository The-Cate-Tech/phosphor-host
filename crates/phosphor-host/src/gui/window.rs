// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The frame: a list of places on the left, one page on the right.

use crate::{pages, theme, work};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use phosphor_host::{ask, Update, VERSION};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

pub const PLACES: [(&str, &str, &str); 7] = [
    ("overview", "Overview", "go-home-symbolic"),
    ("invites", "Invites", "mail-send-symbolic"),
    ("members", "Members", "system-users-symbolic"),
    ("space", "Photos & video", "drive-harddisk-symbolic"),
    ("look", "Name & rules", "document-edit-symbolic"),
    ("address", "Address", "network-workgroup-symbolic"),
    ("safety", "Safety & backup", "security-high-symbolic"),
];

pub struct Win {
    pub win: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    split: adw::NavigationSplitView,
    side: adw::NavigationPage,
    page: adw::NavigationPage,
    bar: adw::HeaderBar,
    holder: adw::Bin,
    pub place: RefCell<&'static str>,
    /// Counts page loads, so a slow answer for an old page is dropped.
    turn: Cell<u32>,
    _theme: theme::Themer,
}

fn text<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}

impl Win {
    pub fn open(app: &adw::Application) {
        let themer = theme::Themer::install();
        themer.apply("modern");
        let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
        for (_, title, icon) in PLACES {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            b.append(&gtk::Image::from_icon_name(icon));
            b.append(&gtk::Label::builder().label(title).xalign(0.0).build());
            list.append(&gtk::ListBoxRow::builder().child(&b).build());
        }
        let update = gtk::Button::builder()
            .label(format!("Version {VERSION} beta"))
            .tooltip_text("Look for an update")
            .css_classes(["flat", "by-line"])
            .build();
        let by = gtk::Label::builder().label("By Dennis Godowsky, a.k.a. Cate-Tech").css_classes(["by-line"]).build();
        let foot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_bottom(10).margin_top(6).build();
        foot.append(&update);
        foot.append(&by);
        let sv = adw::ToolbarView::new();
        sv.add_top_bar(&adw::HeaderBar::new());
        sv.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
        sv.add_bottom_bar(&foot);
        let side = adw::NavigationPage::builder().title("Phosphor Host").child(&sv).build();

        let bar = adw::HeaderBar::new();
        let again = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text("Look again").build();
        bar.pack_start(&again);
        let holder = adw::Bin::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&holder));
        let cv = adw::ToolbarView::new();
        cv.add_top_bar(&bar);
        cv.set_content(Some(&toasts));
        let page = adw::NavigationPage::builder().title("Overview").child(&cv).build();
        let split = adw::NavigationSplitView::builder().sidebar(&side).content(&page).min_sidebar_width(210.0).max_sidebar_width(250.0).build();
        let win = adw::ApplicationWindow::builder()
            .application(app)
            .title("Phosphor Host")
            .default_width(1060)
            .default_height(740)
            .width_request(360)
            .height_request(420)
            .content(&split)
            .build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 720sp").expect("fixed"));
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        win.add_breakpoint(narrow);

        let w = Rc::new(Win { win, toasts, split, side, page, bar, holder, place: RefCell::new("overview"), turn: Cell::new(0), _theme: themer });
        let x = w.clone();
        list.connect_row_activated(move |_, r| {
            x.split.set_show_content(true);
            x.go(PLACES[r.index() as usize].0);
        });
        list.select_row(list.row_at_index(0).as_ref());
        let x = w.clone();
        again.connect_clicked(move |_| x.refresh());
        let (x, ready) = (w.clone(), Rc::new(Cell::new(false)));
        update.connect_clicked(move |b| x.look_for_update(b, &ready));
        w.split.set_show_content(true);
        w.refresh();
        // The overview keeps itself up to date while it's on screen.
        let weak = Rc::downgrade(&w);
        glib::timeout_add_local(Duration::from_secs(5), move || {
            let Some(w) = weak.upgrade() else { return glib::ControlFlow::Break };
            if !w.win.is_visible() {
                return glib::ControlFlow::Break;
            }
            if *w.place.borrow() == "overview" && w.win.is_active() && w.win.visible_dialog().is_none() {
                w.refresh();
            }
            glib::ControlFlow::Continue
        });
        w.win.present();
        // The window holds on to its own state until it closes.
        let keep = RefCell::new(Some(w.clone()));
        w.win.connect_destroy(move |_| drop(keep.borrow_mut().take()));
    }

    fn look_for_update(self: &Rc<Self>, b: &gtk::Button, ready: &Rc<Cell<bool>>) {
        if ready.get() {
            if gio::AppInfo::create_from_commandline("gnome-software --mode=updates", None, gio::AppInfoCreateFlags::NONE)
                .and_then(|a| a.launch(&[], gio::AppLaunchContext::NONE))
                .is_err()
            {
                self.say("Install it in a terminal with: sudo dnf upgrade phosphor-host");
            }
            return;
        }
        b.set_sensitive(false);
        b.set_label("Looking…");
        let (b, ready, w) = (b.clone(), ready.clone(), self.clone());
        work(phosphor_host::check_update, move |r| {
            b.set_sensitive(true);
            match r {
                Ok(Update::Newest) => b.set_label(&format!("Version {VERSION} beta is the newest")),
                Ok(Update::Ready(v)) => {
                    ready.set(true);
                    b.set_label(&format!("Version {v} is ready. Open Software"));
                }
                Err(e) => {
                    b.set_label(&format!("Version {VERSION} beta"));
                    w.say(&format!("Couldn't look for updates: {e}"));
                }
            }
        });
    }

    pub fn go(self: &Rc<Self>, place: &'static str) {
        *self.place.borrow_mut() = place;
        self.refresh();
    }

    /// Fetch what the current page needs, then draw it.
    pub fn refresh(self: &Rc<Self>) {
        let place = *self.place.borrow();
        let turn = self.turn.get() + 1;
        self.turn.set(turn);
        let w = self.clone();
        work(
            move || -> Result<(Value, Value, Value), String> {
                let s = ask("status", json!({}))?;
                let set = ask("settings", json!({}))?;
                let list = match place {
                    "invites" => ask("invites", json!({}))?,
                    "members" => ask("members", json!({}))?,
                    "safety" => ask("journal", json!({}))?,
                    _ => Value::Null,
                };
                Ok((s, set, list))
            },
            move |r| {
                if w.turn.get() != turn {
                    return;
                }
                let fresh = match &r {
                    Err(_) => true,
                    Ok((s, _, _)) => s["configured"] != json!(true) || s["hosts"] == json!(0),
                };
                if fresh {
                    // Before setup there's one thing to do; the other places come after.
                    w.page.set_title("Welcome");
                    w.side.set_sensitive(false);
                    if let Some(p) = pages::welcome(&w, &r) {
                        w.holder.set_child(Some(&p));
                    }
                    return;
                }
                w.side.set_sensitive(true);
                w.holder.set_widget_name("");
                let Ok((s, set, list)) = r else { return };
                w.page.set_title(PLACES.iter().find(|p| p.0 == place).map(|p| p.1).unwrap_or_default());
                let child = match place {
                    "invites" => pages::invites(&w, &list),
                    "members" => pages::members(&w, &list, &set),
                    "space" => pages::space(&w, &s, &set),
                    "look" => pages::look(&w, &set),
                    "address" => pages::address(&w, &s, &set),
                    "safety" => pages::safety(&w, &s, &set, &list),
                    _ => pages::overview(&w, &s),
                };
                w.holder.set_child(Some(&child));
            },
        );
    }

    pub fn holder_name(&self) -> String {
        self.holder.widget_name().to_string()
    }

    pub fn name_holder(&self, n: &str) {
        self.holder.set_widget_name(n);
    }

    pub fn say(&self, t: &str) {
        self.toasts.add_toast(adw::Toast::builder().title(glib::markup_escape_text(t)).timeout(6).build());
    }

    /// Do something slow with a button switched off meanwhile; errors are shown in full.
    pub fn act<T: Send + 'static>(
        self: &Rc<Self>,
        b: Option<&gtk::Button>,
        job: impl FnOnce() -> Result<T, String> + Send + 'static,
        done: impl FnOnce(&Rc<Win>, T) + 'static,
    ) {
        let old = b.map(|b| (b.clone(), b.label()));
        if let Some((b, _)) = &old {
            b.set_sensitive(false);
        }
        self.bar.set_sensitive(false);
        let w = self.clone();
        work(job, move |r| {
            w.bar.set_sensitive(true);
            if let Some((b, _)) = old {
                b.set_sensitive(true);
            }
            match r {
                Ok(v) => done(&w, v),
                Err(e) => w.tell("That didn't work", &e),
            }
        });
    }

    pub fn tell(&self, title: &str, body: &str) {
        let d = adw::AlertDialog::new(Some(title), Some(body));
        d.add_response("ok", "OK");
        d.present(Some(&self.win));
    }

    pub fn ask_first(self: &Rc<Self>, title: &str, body: &str, yes: &str, danger: bool, f: impl FnOnce(&Rc<Win>) + 'static) {
        let d = adw::AlertDialog::new(Some(title), Some(body));
        d.add_responses(&[("no", "Cancel"), ("yes", yes)]);
        d.set_response_appearance("yes", if danger { adw::ResponseAppearance::Destructive } else { adw::ResponseAppearance::Suggested });
        d.set_default_response(Some("no"));
        d.set_close_response("no");
        let (w, f) = (self.clone(), RefCell::new(Some(f)));
        d.connect_response(Some("yes"), move |_, _| {
            if let Some(f) = f.borrow_mut().take() {
                f(&w);
            }
        });
        d.present(Some(&self.win));
    }

    pub fn copy(&self, t: &str) {
        if let Some(d) = gdk::Display::default() {
            d.clipboard().set_text(t);
        }
        self.say("Copied");
    }

    pub fn browse(&self, url: &str) {
        gtk::UriLauncher::new(url).launch(Some(&self.win), gio::Cancellable::NONE, |_| {});
    }

    /// A link to hand to someone: as text, as a picture for a phone's camera, and typed.
    pub fn show_link(self: &Rc<Self>, title: &str, hint: &str, v: &Value, open: bool) {
        let (link, code) = (text(v, "link").to_string(), text(v, "code").to_string());
        let b = gtk::Box::builder()
            .orientation(gtk::Orientation::Vertical)
            .spacing(14)
            .margin_top(6)
            .margin_bottom(24)
            .margin_start(24)
            .margin_end(24)
            .build();
        b.append(&gtk::Label::builder().label(hint).wrap(true).xalign(0.0).build());
        if let Ok(q) = qrcodegen::QrCode::encode_text(&link, qrcodegen::QrCodeEcc::Low) {
            let a = gtk::DrawingArea::builder().content_width(230).content_height(230).halign(gtk::Align::Center).build();
            a.update_property(&[gtk::accessible::Property::Label("The link as a QR code")]);
            a.set_draw_func(move |_, c, w, h| {
                let n = q.size() + 8;
                let s = (w.min(h) as f64 / n as f64).floor();
                let off = ((w as f64 - s * n as f64) / 2.0).floor();
                c.set_source_rgb(1.0, 1.0, 1.0);
                c.rectangle(off, 0.0, s * n as f64, s * n as f64);
                let _ = c.fill();
                c.set_source_rgb(0.0, 0.0, 0.0);
                for y in 0..q.size() {
                    for x in 0..q.size() {
                        if q.get_module(x, y) {
                            c.rectangle(off + (x + 4) as f64 * s, (y + 4) as f64 * s, s, s);
                        }
                    }
                }
                let _ = c.fill();
            });
            b.append(&a);
        }
        b.append(
            &gtk::Label::builder()
                .label(&link)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::Char)
                .selectable(true)
                .css_classes(["code", "block"])
                .build(),
        );
        b.append(&gtk::Label::builder().label(format!("Or typed by hand: {code}")).wrap(true).selectable(true).css_classes(["dim-label"]).build());
        let row = gtk::Box::builder().spacing(10).halign(gtk::Align::Center).build();
        let copy = gtk::Button::builder().label("Copy the link").css_classes(["pill"]).build();
        let (w, l) = (self.clone(), link.clone());
        copy.connect_clicked(move |_| w.copy(&l));
        row.append(&copy);
        if open {
            let o = gtk::Button::builder().label("Open it here").css_classes(["pill", "suggested-action"]).build();
            let w = self.clone();
            o.connect_clicked(move |_| w.browse(&link));
            row.append(&o);
        }
        b.append(&row);
        let v = adw::ToolbarView::new();
        v.add_top_bar(&adw::HeaderBar::new());
        v.set_content(Some(
            &gtk::ScrolledWindow::builder().child(&b).propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).build(),
        ));
        let d = adw::Dialog::builder().title(title).child(&v).content_width(460).build();
        let w = self.clone();
        d.connect_closed(move |_| w.refresh());
        d.present(Some(&self.win));
    }
}

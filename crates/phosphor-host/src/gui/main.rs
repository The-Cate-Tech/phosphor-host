// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Dennis Walter Godowsky
//! The dashboard window. It never runs as root and never sees anyone's password.

mod pages;
#[allow(dead_code)]
mod theme;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use phosphor_host::APP_ID;

/// Slow work off the window's thread, the result back on it.
pub fn work<T: Send + 'static>(job: impl FnOnce() -> T + Send + 'static, done: impl FnOnce(T) + 'static) {
    glib::spawn_future_local(async move {
        if let Ok(v) = gio::spawn_blocking(job).await {
            done(v)
        }
    });
}

fn main() -> glib::ExitCode {
    if unsafe { libc::geteuid() } == 0 {
        eprintln!("The window doesn't run as root, and doesn't need to. Start it as yourself; it asks for permission when it needs it.");
        return glib::ExitCode::from(2);
    }
    // Window class = app ID, so the window, launcher and icon match.
    glib::set_prgname(Some(APP_ID));
    glib::set_application_name("Phosphor Host");
    let app = adw::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|_| gtk::Window::set_default_icon_name(APP_ID));
    app.connect_activate(|a| match a.active_window() {
        Some(w) => w.present(),
        None => window::Win::open(a),
    });
    app.run_with_args::<&str>(&[])
}

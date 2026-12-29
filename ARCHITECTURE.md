# Architecture

- `crates/phosphor-hostd` (AGPL): the site. axum, SQLite, its own HTTPS. Runs as `phosphor-host` under systemd.
  - `web.rs` the guard every request passes, signing in and out. `site.rs` what members see. `page.rs` designs. `auth.rs` invites, passwords, sessions. `picture.rs`, `video.rs` cleaning uploads. `address.rs` names and certificates. `backup.rs`. `admin.rs` the local socket.
- `crates/phosphor-host` (GPL): `lib.rs` talks to the socket and does backups; `main.rs` the terminal command; `gui/` the window.
- `crates/phosphor-host-helper` (GPL): root, three jobs: setup, firewall, service. One polkit action each.

The socket `/run/phosphor-host/admin.sock` takes one JSON line and answers with one. The kernel says which user is asking; only root and the user IDs in `/etc/phosphor-host/owner` are answered. Settings that change where the site listens make the service leave, and systemd starts it again.

Data is in `/var/lib/phosphor-host`: `host.db`, `media/`, `certs/`. A backup is a tar stream of a consistent copy of both (not the certificates), encrypted by the dashboard with age.

Never hold the database lock while asking for the settings: `App::change` takes them the other way round.

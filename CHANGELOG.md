# Changelog

## Unreleased

- **Check for updates gives a real answer.** It asked `dnf`, which silently skips the signed Phosphor repository when an ordinary account runs it, and then said "the newest". It now asks the system's package service (PackageKit, the one behind GNOME Software and KDE Discover) first and dnf only where that isn't running, and it never calls a skipped repository "the newest". With an update waiting it opens Discover on KDE and GNOME Software elsewhere.

## 0.1.0 (beta) — 2026-12-29

First beta. Download: the RPM.

- One-button setup in the window, or `phosphor-host setup` in a terminal.
- Invites that work once, for 24 hours at most, as a link, QR code or typed.
- Member pages: About Me, top music, movies and creators, links, photos, videos, posts; own colors, letters, layout, background; comments open, approved first or off.
- Limits on photos and videos for everyone or one person, and on the kinds of video.
- Free names (deSEC, DuckDNS) or your own domain, with HTTPS that renews itself.
- Encrypted backups, checked after saving.
- Suspend, remove, new-password links, reports, a journal, and a switch that closes the site.
- Its own user, systemd sandbox and SELinux policy.

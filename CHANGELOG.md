# Changelog

## 0.1.1 (beta) — 2027-01-01

- **Check for updates gives a real answer.** It could say "the newest" when nobody had been able to look: `dnf`, run by an ordinary account, leaves the signed Phosphor repository out and still ends as if all were well. It now asks the system's package service first (PackageKit, the one behind GNOME Software and KDE Discover) and `dnf` only where that can't be asked. It reads what they say, not only how they end, and says "couldn't check" when a software source couldn't be read. With an update waiting it opens Discover on KDE and GNOME Software elsewhere.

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

# Decisions

Dennis's, 2026-12-29:

- **D1.** A tool that deploys and manages a social site for a small circle, on any Rocky/RHEL 10+ computer. Name: Phosphor Host.
- **D2.** Invite only by default: a random code from the host, one use, 24 hours. No email address. Sign-up by email is a switch, off by default.
- **D3.** Members design their own pages. About Me is the main thing; comments are there but in the background.
- **D4.** The host sets how many photos each member gets, and how much and what kind of video.
- **D5.** Hosting on your own computer comes first. A rented server is the second way, with the same package.
- **D6.** RPM first, in the Phosphor repository, marked as beta in GNOME Software until 1.0 and its security checks.
- **D7.** Viveire isn't part of this.
- **D8.** AGPL-3.0-or-later for the service, GPL-3.0-or-later for the rest (proposed by Claude, agreed).

Made while building, open to change:

- **D9.** No HTML or CSS from members. See SECURITY.md. Full HTML pages can come later, on a separate address that can't touch sign-ins.
- **D10.** The dashboard is never on the web.
- **D11.** One Rust program with SQLite and its own HTTPS. Caddy would need EPEL, and an app must install from BaseOS, AppStream and the Phosphor repository alone.
- **D12.** Free names through deSEC (nonprofit, recommended) or DuckDNS, proven to Let's Encrypt through DNS. So HTTPS works for sites that aren't on the internet. Nobody can hand out a free name without some service behind it, because the world's name system has to know it.
- **D13.** Videos aren't converted. Rocky's own repositories have no full H.264 encoder, and a home server would be busy for hours. MP4 files that browsers can play are kept as they are, minus hidden details.
- **D14.** aws-lc for encryption instead of ring: it protects connections against future quantum computers, and its licences fit.
- **D15.** Members get in with a username. Email sign-ups wait for the host and send no mail.
- **D16.** Two-column pages and 5 fonts, all bundled (OFL). Nothing is loaded from other companies.
- **D17.** Icon: a black house with a lit open door, "Host" in green. Vault already has the server box.
- **D18.** Starting limits: 100 photos, 5 videos, 10 minutes and 500 MB each, 3 GB a person.
- **D19. Check for updates asks PackageKit first** (2026-12-30). The suite's rule since 2026-12-30; the evidence and the options that were turned down are in SOFTWARE-MANAGERS.md in The-Cate-Tech/phosphor-packages. Found with Phosphor Mic on Rocky 10.3: `dnf check-update` run by an ordinary account skips a signed repository (the key isn't in that account's dnf cache and `--assumeno` declines it) and still exits with 0, so the button said "the newest" with an update waiting. PackageKit, the service behind GNOME Software and KDE Discover, holds the key and answers correctly for any account, whichever repository the package came from. So: `pkcon -p get-updates` first; dnf only where that can't be asked, and a repository dnf skipped is reported as "couldn't check". Never `-y`, never a key accepted, nothing installed, no forced refresh (it can ask for a password). The answer is as fresh as PackageKit's cache. To install, the button opens Discover on KDE and GNOME Software elsewhere. Known gap: Fedora Workstation 44 and later, where GNOME Software no longer uses PackageKit; nothing was tested on Fedora.
- **D20. Check for updates reads the words, not the exit code** (2027-01-01). The suite's rule as first written believed PackageKit's exit code. Phosphor Local AI 0.21.0 measured both programs on Rocky 10.3 and Fedora 45: `pkcon` ends with 0 when its service is gone, and with 5 both for "no updates" and for a repository it couldn't read; `dnf -q` doesn't print "Ignoring repositories"; dnf 5 marks trouble with `>>>` and names no repository. So the words are read too, `-q` is gone, and anything that isn't a clear answer is "couldn't check". The recorded answers are in the tests.

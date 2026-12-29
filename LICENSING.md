# Licensing

| Part | Licence |
|---|---|
| `crates/phosphor-hostd` | AGPL-3.0-or-later (`LICENSE.AGPL`) |
| everything else | GPL-3.0-or-later (`LICENSE`) |
| fonts in `static/fonts` | OFL-1.1, unmodified Latin subsets from Fontsource; each has its licence beside it |
| store listing | CC0-1.0 |

GPL-3.0 and AGPL-3.0 are made to be combined (section 13 of both). The two parts are separate programs that talk over a socket.

Rust crates are listed in THIRD-PARTY.md; `build-aux/gen-third-party.sh` stops on any licence nobody has checked. aws-lc, the encryption library, contains no OpenSSL-licensed code anymore. GTK and libadwaita (LGPL) are linked dynamically. systemctl, firewall-cmd, ip and dnf are called as separate programs.

deSEC, DuckDNS, Let's Encrypt and Tailscale are named only to say what Host works with. Host isn't connected to any of them.

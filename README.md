# Phosphor Host (beta)

Run your own small social site, for the people you choose, on your own Rocky or RHEL 10 computer or server. One button sets it up. Nobody gets in without an invite from you.

![The dashboard](docs/screenshots/overview.png)
![A member's page](docs/screenshots/profile.png)

**This is a beta, and stays one until version 1.0, after an outside security review.** Start with the people in your home. Read [SECURITY.md](SECURITY.md) before opening it to the internet.

## Install

```
sudo dnf install https://the-cate-tech.github.io/phosphor-packages/phosphor-repo.rpm
sudo dnf install phosphor-host
```

Then open **Phosphor Host** and press *Set up my site*. On a server without a desktop:

```
phosphor-host setup "Our Place"
```

## What people get

- A page of their own. About Me comes first, then top music, movies and creators, photos, videos and links, in the order they like. They pick colors, letters, a layout and a background picture.
- Comments on pages: open, approved first, or off.
- A front page with everyone's posts, newest first. No algorithm.
- It works in any browser, on phones too. "Add to Home Screen" makes it look like an app.
- Everything they posted as one download, and an account they can really delete.

## What the host gets

- Invites that work once, for 24 hours at most. As a link, a QR code or typed by hand. No email address is asked for.
- Limits for everyone or for one person: photos, videos, length, size, total space, and which kinds of video.
- Members can be suspended, removed, or given a one-use link for a new password. The host never sees a password.
- Encrypted backups that are read back after saving.
- The dashboard is a program on the server, not a web page, so there's no admin login to attack.
- If wanted, a switch for sign-up by email address. It's off by default, and the host lets in each person.

## A name of its own

| | Cost | Who can reach it |
|---|---|---|
| This computer's name (`http://mypc.local`) | free | home |
| Tailscale address | free to start | your Tailscale network |
| A free name: `smith.dedyn.io` (deSEC) or `smith.duckdns.org` (DuckDNS) | free, with an account there | home, Tailscale or everyone |
| Your own domain | about the price of a lunch per year | everyone (or any of the three, when the domain is kept at deSEC) |

With a name, Host gets a certificate from Let's Encrypt and renews it. With a deSEC or DuckDNS name that needs no open port, so even a site that only works at home has the padlock. Some home routers refuse names that point to a home address ("DNS rebind protection"); add your name as an exception there.

For family far away the site has to be public: your router has to pass ports 80 and 443 to the computer. If your provider doesn't give you an address of your own (CGNAT), or you'd rather not open your home, rent a small server with Rocky 10 and install the same package there.

## AI assistance

The code, tests and documents of 0.1.0 were written by Claude Opus 5.6 (Anthropic) from Dennis Godowsky's idea and decisions (DECISIONS.md says which are whose). What was tested, by the AI and on what, and what nobody has tested yet, is in [TESTING.md](TESTING.md). No person has reviewed the code line by line yet. The app itself contains no AI and talks to none.

The policy for the whole suite: [AI-POLICY.md](AI-POLICY.md).

## Licence

The service is AGPL-3.0-or-later: someone who runs a changed version for others has to share the changes. The dashboard is GPL-3.0-or-later. See [LICENSING.md](LICENSING.md). Copyright (C) 2026 Dennis Walter Godowsky.

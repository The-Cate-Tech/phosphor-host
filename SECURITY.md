# Security

Beta. Tested against the attacks below by the project's own tests; **not yet reviewed by anyone outside it**. Please report problems privately through GitHub ("Report a vulnerability"), not in a public issue.

## What it protects against

| Attack | Answer |
|---|---|
| Strangers signing up | Only with an invite: 125 random bits, one use, 24 hours. Using it and making the account are one database step, so two people can't share one |
| Guessing passwords, invites, codes | Slowed down per visitor, per name and per pair, in memory. Argon2id. Names that don't exist take as long as wrong passwords |
| A stolen database | Invites, sessions, recovery and reset codes are stored as hashes, passwords as Argon2id |
| Code in a member's page or name (the 2005 MySpace worm) | Nobody can write HTML or CSS. Text is always escaped, designs are choices from a list, and the page rules (CSP) allow no inline code |
| Another website acting as you | Every form must come from the site's own pages (Origin check), and cookies are SameSite |
| Another website reaching a home site through a browser (DNS rebinding) | Only the site's own names are answered |
| Files pretending to be pictures | Pictures are decoded and saved again as JPEG. What a file is comes from its content |
| Where a photo or video was made | Gone from pictures; wiped inside videos, including hidden position tracks |
| An invite read by a chat app's link preview | The code is after the `#`, which is never sent |
| Attacking the admin page | There is none. The dashboard uses a local socket, and the kernel says who is asking |
| Breaking out of the service | Own user, no privileges except ports 80 and 443, systemd sandbox, own SELinux domain that can't read home folders |
| Filling the drive | Limits per person, one upload at a time, and 2 GB or 5% always stays free |

## What it doesn't protect against

- **The host.** Whoever runs the computer can read everything on the site.
- A member who saves or photographs what they see.
- Someone with root on the server.
- A flood of traffic aimed at a public site.
- Plain HTTP at home: others on the same Wi-Fi could read along. Use a free name for HTTPS.
- Weaknesses in image decoding libraries. They are written in Rust and run inside the sandbox, but not yet in a process of their own.

## Before you make a site public

1. Use a computer that doesn't hold your private files, or a rented server.
2. Keep Rocky updated: `sudo dnf install dnf-automatic`.
3. Make a backup, check it, and keep a copy elsewhere.
4. In your router, pass on only ports 80 and 443.

## The way to 1.0

Gate 1, done in 0.1: everything in the first table.

Gate 2, for 0.2:
- two-step sign-in and passkeys, required for host accounts
- a check from outside that shows what's visible
- picture decoding in a separate process without network or files
- scheduled backups with a reminder

Gate 3, for 1.0:
- fuzzing of uploads, codes and forms, running continuously
- an outside review of sign-in, invites and uploads
- a written answer to the legal questions in OPEN-QUESTIONS.md

The beta label goes when gate 3 is passed, not before.

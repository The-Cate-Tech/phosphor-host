# Privacy

**The makers get nothing.** No telemetry, no crash reports, no accounts with us.

**The host has everything** that members put on the site, and can read it. The sign-up page says so.

What the site stores: username, shown name, hashed password, page, posts, comments, photos, videos, reports, and for each signed-in device its kind ("Android, Firefox") and when it was last used. With the email switch on, also the email address. It doesn't store IP addresses, and has no log of who looked at what. Addresses used to slow down guessing are kept in memory for up to an hour or so.

Connections the service makes, only after you choose a name:
- **deSEC or DuckDNS**: the name, your key, and this computer's address.
- **Let's Encrypt**: the name. Certificates are listed publicly, so **the site's name becomes public knowledge**, also for a site that only works at home. Pick a name without your address in it.

The dashboard asks the Phosphor package repository for updates only when you click the version.

Deleting an account deletes its files and database rows at once. Older backups keep them until the host deletes those. Reports the person sent stay, without their name.

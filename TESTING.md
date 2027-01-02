# Testing

```
make test
python3 tests/site.py target/debug/phosphor-hostd
python3 tests/certificate.py target/debug/phosphor-hostd FOLDER_WITH_PEBBLE
```

`site.py` runs a real site and attacks it: reused and raced invites, forged forms, code in names and pages, other people's things, limits with many uploads at once, damaged backups, guessing. `certificate.py` gets certificates from Pebble, Let's Encrypt's practice server, with stand-ins for deSEC and DuckDNS.

## Done for 0.1.0 (2026-12-29)

- Unit tests and 95 checks of `site.py`, on the release build.
- `certificate.py`: a home-only deSEC name, a name below it, DuckDNS, and a public domain of one's own. All got a certificate and answered over TLS 1.3.
- The RPM, built without a network on Rocky 10.3, installed with only BaseOS, AppStream and Extras.
- A Rocky 10.3 virtual machine with SELinux enforcing and firewalld: `phosphor-host setup` with a real polkit password, invite, account, photo, backup, wrong passphrase, restore, and the service coming back by itself after a restart. The service runs as `phosphor_host_t`, without denials. Removing the package closes the firewall ports and keeps the data.
- The website in Chrome at desktop and phone size: no errors, no sideways scrolling. The window on a virtual display.

## Not tested yet

- [ ] The window on a real GNOME desktop on Rocky, including GNOME's password dialog and the file dialogs for backups
- [ ] Real deSEC and DuckDNS accounts and the real Let's Encrypt
- [ ] A public site through a real router
- [ ] Tailscale
- [ ] `.local` names from real phones
- [ ] Videos from real phones (an iPhone, a Pixel), and photos above 50 megapixels
- [ ] A drive running full
- [ ] Safari and Firefox

## 0.1.1: the update check (2027-01-01)

By Claude, in a Rocky 10.3 container. Dennis has not tested this version.

- Tested: all 22 unit tests and the lint on Rocky 10.3.
- The check is tested against what PackageKit and dnf really said on Rocky 10.3 and Fedora 45, recorded with Phosphor Local AI 0.21.0: an update waiting, nothing waiting, the service gone, the signing key missing, the repository out of reach.
- The RPM was built without internet, then tested on a clean Rocky 10.3 (2027-01-02): the public version installed from the live repository, updated to this one through PackageKit, started, and removed. The same check code, run there as an ordinary account, said newest, then named this version when it was offered, then newest again. With PackageKit missing it said it couldn't check.
- Not tested: the button clicked in Phosphor Host's window, on GNOME or on KDE.

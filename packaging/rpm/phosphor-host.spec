# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
#
# RPM for RHEL 10 / Rocky 10 / AlmaLinux 10. Built offline from the vendored
# tarball, which carries this spec:
#   rpmbuild -ta phosphor-host-0.1.1-vendored.tar.gz
# A package names the computer that built it; this says none.
%global _buildhost localhost
%global debug_package %{nil}
%global app_id io.github.the_cate_tech.PhosphorHost
# The window's libraries are recommended, not required: a server without a desktop
# installs and runs everything else.
%global __requires_exclude_from ^%{_libexecdir}/phosphor-host-window$

Name:           phosphor-host
Version:        0.1.1
Release:        1%{?dist}
Summary:        Run your own small social site for friends and family (beta)
# The service is AGPL-3.0-or-later, everything else GPL-3.0-or-later. The programs also
# contain Rust crates under these licences (see THIRD-PARTY.md), and fonts (OFL-1.1).
License:        GPL-3.0-or-later AND AGPL-3.0-or-later AND OFL-1.1 AND MIT AND (MIT OR Apache-2.0) AND Apache-2.0 AND ISC AND BSD-3-Clause AND (Unlicense OR MIT) AND Unicode-3.0 AND Zlib
URL:            https://github.com/The-Cate-Tech/phosphor-host
Source0:        %{url}/releases/download/v%{version}/%{name}-%{version}-vendored.tar.gz

BuildRequires:  rust >= 1.92
BuildRequires:  cargo
BuildRequires:  gcc
BuildRequires:  cmake
BuildRequires:  make
BuildRequires:  bzip2
BuildRequires:  pkgconfig(gtk4) >= 4.14
BuildRequires:  pkgconfig(libadwaita-1) >= 1.5
BuildRequires:  desktop-file-utils
BuildRequires:  libappstream-glib
BuildRequires:  systemd-rpm-macros
BuildRequires:  selinux-policy-devel

Requires:       hicolor-icon-theme
Requires:       systemd
Requires:       polkit
Requires:       iproute
Requires:       ca-certificates
Requires(post): policycoreutils
Requires(post): selinux-policy-targeted
Requires(postun): policycoreutils
Recommends:     firewalld
Recommends:     gtk4 >= 4.14
Recommends:     libadwaita >= 1.5
# GTK stops at start without it and doesn't ask for it.
Recommends:     libglvnd-gles
# So phones at home find the site by the computer's name
Recommends:     avahi
Recommends:     nss-mdns

%description
BETA until version 1.0. A small social site for friends and family that runs on
your own computer or server. Invite only, without email addresses. Members
design their own pages and share photos, videos and posts; you decide how much
everyone can store. Free names with HTTPS, encrypted backups, a dashboard
window, and the same in the terminal for servers. The service runs under its own
user with its own SELinux policy. No telemetry.

%prep
%autosetup

%build
make CARGO_FLAGS="--frozen --offline"
make selinux

%install
%make_install PREFIX=%{_prefix}
install -Dm644 packaging/selinux/phosphor_host.pp.bz2 %{buildroot}%{_datadir}/selinux/packages/targeted/phosphor_host.pp.bz2
install -dm755 %{buildroot}%{_sysconfdir}/phosphor-host

%check
cargo test --release --frozen --offline --workspace
%{buildroot}%{_libexecdir}/phosphor-hostd --selftest
desktop-file-validate %{buildroot}%{_datadir}/applications/%{app_id}.desktop
appstream-util validate-relax --nonet %{buildroot}%{_metainfodir}/%{app_id}.metainfo.xml

%post
semodule -n -s targeted -X 200 -i %{_datadir}/selinux/packages/targeted/phosphor_host.pp.bz2 || :
if selinuxenabled 2>/dev/null; then
    load_policy || :
    restorecon -R %{_libexecdir}/phosphor-hostd %{_sharedstatedir}/phosphor-host /run/phosphor-host 2>/dev/null || :
fi
%systemd_post phosphor-hostd.service

%preun
%systemd_preun phosphor-hostd.service
if [ $1 -eq 0 ] && [ -x %{_libexecdir}/phosphor-host-helper ]; then
    %{_libexecdir}/phosphor-host-helper firewall close >/dev/null 2>&1 || :
fi

%postun
%systemd_postun_with_restart phosphor-hostd.service
if [ $1 -eq 0 ]; then
    semodule -n -s targeted -X 200 -r phosphor_host >/dev/null 2>&1 || :
    if selinuxenabled 2>/dev/null; then load_policy || :; fi
fi

%files
%license LICENSE crates/phosphor-hostd/LICENSE.AGPL THIRD-PARTY.md TRADEMARKS.md
%license crates/phosphor-hostd/static/fonts/OFL-*.txt
%doc README.md CHANGELOG.md DECISIONS.md PRIVACY.md SECURITY.md
%{_bindir}/phosphor-host
%{_libexecdir}/phosphor-host-window
%{_libexecdir}/phosphor-host-helper
%{_libexecdir}/phosphor-hostd
%{_unitdir}/phosphor-hostd.service
%{_sysusersdir}/phosphor-host.conf
%{_datadir}/selinux/packages/targeted/phosphor_host.pp.bz2
%dir %{_sysconfdir}/phosphor-host
%{_datadir}/polkit-1/actions/%{app_id}.policy
%{_datadir}/applications/%{app_id}.desktop
%{_metainfodir}/%{app_id}.metainfo.xml
%{_mandir}/man1/phosphor-host.1*
%{_datadir}/icons/hicolor/*/apps/%{app_id}.*

%changelog
* Fri Jan 01 2027 Dennis Walter Godowsky - 0.1.1-1
- Check for updates gives a real answer

* Tue Dec 29 2026 Dennis Walter Godowsky - 0.1.0-1
- First beta

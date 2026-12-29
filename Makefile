# SPDX-License-Identifier: GPL-3.0-or-later
# Copyright (C) 2026 Dennis Walter Godowsky
#   make                  build
#   make test             unit tests
#   make selftest         does it work on this PC? (touches nothing)
#   sudo make install     install (the RPM uses this too; it also loads the SELinux policy)
#   sudo make uninstall
#
# The helper and its polkit policy name each other by full path, so libexec is fixed:
# there is no "just for me" install.

PREFIX  ?= /usr
LIBEXEC := /usr/libexec
ID      := io.github.the_cate_tech.PhosphorHost
OUT     := target/release
SIZES   := 16 24 32 48 64 128 256 512
CARGO_FLAGS ?= --locked

.PHONY: all test selftest selinux licenses install uninstall tarballs clean

all:
	cargo build --release $(CARGO_FLAGS)

test:
	cargo test --workspace $(CARGO_FLAGS)

selftest: all
	$(OUT)/phosphor-hostd --selftest

selinux:
	make -C packaging/selinux -f /usr/share/selinux/devel/Makefile phosphor_host.pp
	bzip2 -9 -k -f packaging/selinux/phosphor_host.pp

licenses:
	bash build-aux/gen-third-party.sh

install:
	install -Dm755 $(OUT)/phosphor-host $(DESTDIR)$(PREFIX)/bin/phosphor-host
	install -Dm755 $(OUT)/phosphor-host-window $(DESTDIR)$(LIBEXEC)/phosphor-host-window
	install -Dm755 $(OUT)/phosphor-host-helper $(DESTDIR)$(LIBEXEC)/phosphor-host-helper
	install -Dm644 data/$(ID).policy $(DESTDIR)/usr/share/polkit-1/actions/$(ID).policy
	install -Dm644 data/$(ID).desktop $(DESTDIR)$(PREFIX)/share/applications/$(ID).desktop
	install -Dm644 data/$(ID).metainfo.xml $(DESTDIR)$(PREFIX)/share/metainfo/$(ID).metainfo.xml
	install -Dm755 $(OUT)/phosphor-hostd $(DESTDIR)$(LIBEXEC)/phosphor-hostd
	install -Dm644 data/phosphor-hostd.service $(DESTDIR)/usr/lib/systemd/system/phosphor-hostd.service
	install -Dm644 data/phosphor-host.sysusers $(DESTDIR)/usr/lib/sysusers.d/phosphor-host.conf
	install -Dm644 docs/phosphor-host.1 $(DESTDIR)$(PREFIX)/share/man/man1/phosphor-host.1
	install -Dm644 data/icons/hicolor/scalable/apps/$(ID).svg $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(ID).svg
	for z in $(SIZES); do \
		install -Dm644 data/icons/hicolor/$${z}x$${z}/apps/$(ID).png \
			$(DESTDIR)$(PREFIX)/share/icons/hicolor/$${z}x$${z}/apps/$(ID).png; \
	done

uninstall:
	rm -f $(DESTDIR)$(PREFIX)/bin/phosphor-host $(DESTDIR)$(LIBEXEC)/phosphor-host-window $(DESTDIR)$(LIBEXEC)/phosphor-host-helper \
	      $(DESTDIR)/usr/share/polkit-1/actions/$(ID).policy $(DESTDIR)$(PREFIX)/share/applications/$(ID).desktop \
	      $(DESTDIR)$(PREFIX)/share/metainfo/$(ID).metainfo.xml $(DESTDIR)$(PREFIX)/share/man/man1/phosphor-host.1 \
	      $(DESTDIR)$(LIBEXEC)/phosphor-hostd $(DESTDIR)/usr/lib/systemd/system/phosphor-hostd.service $(DESTDIR)/usr/lib/sysusers.d/phosphor-host.conf \
	      $(DESTDIR)$(PREFIX)/share/icons/hicolor/scalable/apps/$(ID).svg
	for z in $(SIZES); do rm -f $(DESTDIR)$(PREFIX)/share/icons/hicolor/$${z}x$${z}/apps/$(ID).png; done

tarballs:
	bash build-aux/make-tarballs.sh

clean:
	cargo clean

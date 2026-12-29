set -e
cp -r /src /tmp/s && cd /tmp/s && git config --global --add safe.directory '*' && bash build-aux/make-tarballs.sh >/dev/null && cd dist && unset https_proxy HTTPS_PROXY
rm -rf /root/.cargo; unshare -rn rpmbuild -ta --define "_topdir /tmp/rb" phosphor-host-*-vendored.tar.gz > /tmp/log 2>&1 || { tail -40 /tmp/log; exit 1; }
mkdir -p /src/dist; cp /tmp/rb/RPMS/x86_64/*.rpm /src/dist/; cp *.tar.gz /src/dist/; grep -E "test result|selftest" /tmp/log

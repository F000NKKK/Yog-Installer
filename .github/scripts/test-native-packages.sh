#!/usr/bin/env bash
# Test both package channels in an isolated Installer home, using supplied
# native CI .deb files when provided. With no arguments this is a synthetic
# package-format regression (not a test of the actual editor application).
set -euo pipefail
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/packages" "$tmp/data"
if [[ $# == 2 ]]; then
  ln -s "$(realpath "$1")" "$tmp/packages/stable.deb"
  ln -s "$(realpath "$2")" "$tmp/packages/nightly.deb"
  echo "Testing supplied Debian package artifacts"
elif [[ $# == 0 ]]; then
  echo "Testing synthetic Debian package fixtures"
  for channel in stable nightly; do
    program=yog-idle
    if [[ "$channel" == nightly ]]; then program=yog-idle-nightly; fi
    root="$tmp/$channel"
    mkdir -p "$root/DEBIAN" "$root/usr/bin"
    printf 'Package: %s\nVersion: 2.8.0\nArchitecture: amd64\nMaintainer: Test <test@example.invalid>\nDescription: Synthetic engine test fixture\n' "$program" >"$root/DEBIAN/control"
    printf '#!/bin/sh\necho %s\n' "$channel" >"$root/usr/bin/$program"
    chmod +x "$root/usr/bin/$program"
    codec=zstd
    if [[ "$channel" == nightly ]]; then codec=xz; fi
    dpkg-deb "-Z$codec" --build --root-owner-group "$root" "$tmp/packages/$channel.deb"
  done
else
  echo "Usage: $0 [stable.deb nightly.deb]" >&2
  exit 2
fi
# Also isolate desktop cache commands; none of these paths are the user's.
mkdir -p "$tmp/config" "$tmp/cache"
export XDG_DATA_HOME="$tmp/data" XDG_CONFIG_HOME="$tmp/config" XDG_CACHE_HOME="$tmp/cache"
export YOG_NATIVE_PACKAGE_DIR="$tmp/packages"
cargo test --locked -p yog-installer-core native_editor_packages_install_and_remove_independently -- --ignored

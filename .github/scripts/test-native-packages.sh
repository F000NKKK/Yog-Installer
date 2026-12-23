#!/usr/bin/env bash
# Test both package channels in an isolated Installer home, using supplied
# native CI .deb files when provided. With no arguments this is a synthetic
# package-format regression (not a test of the actual editor application).
# For native transport: YOG_NATIVE_CLI. New standalone releases additionally
# require YOG_NATIVE_ANALYZER, YOG_NATIVE_MANIFEST and exact owner fragments
# YOG_NATIVE_IDLE_CATALOG / YOG_NATIVE_LOADER_CATALOG.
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
    version=2.8.0
    if [[ "$channel" == nightly ]]; then
      program=yog-idle-nightly
      version=2.8.0-nightly.20261223.1
    fi
    root="$tmp/$channel"
    mkdir -p "$root/DEBIAN" "$root/usr/bin"
    printf 'Package: %s\nVersion: %s\nArchitecture: amd64\nMaintainer: Test <test@example.invalid>\nDescription: Synthetic engine test fixture\n' "$program" "$version" >"$root/DEBIAN/control"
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
# Cargo runs the test in its crate directory; preserve the caller's exact
# fixture identities even when a sibling checkout was supplied relatively.
for variable in YOG_NATIVE_CLI YOG_NATIVE_ANALYZER YOG_NATIVE_MANIFEST YOG_NATIVE_IDLE_CATALOG YOG_NATIVE_LOADER_CATALOG; do
  if [[ -n "${!variable:-}" ]]; then export "$variable=$(realpath "${!variable}")"; fi
done
cargo test --locked -p yog-installer-core native_editor_packages_install_and_remove_independently -- --ignored

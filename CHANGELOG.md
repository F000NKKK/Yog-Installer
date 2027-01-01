# Changelog

## [2.2.0]

- Update Substrate Data and its schema derive to 0.4.3, retaining the existing modular platform and APT lock-wait behavior.

[Release notes](docs/releases/2.2.0.md).

## [2.1.5]

- Wait up to five minutes for the Linux APT package database to become available instead of immediately failing during automatic updates.
- Show the bounded wait in the upgrade progress message. Never remove lock files or interrupt another package manager.
- Verify timeout and successful lock acquisition with a disposable APT database.

[Release notes](docs/releases/2.1.5.md).

## [2.1.4]

- Recognize existing securely stored GitHub CLI accounts across supported older and current CLI versions.
- Find the host GitHub CLI outside the AppImage mount and common desktop executable locations.
- Distinguish missing/unsupported CLI, reauthentication, connection and locked credential-store failures without exposing credentials.

[Release notes](docs/releases/2.1.4.md).

## [2.1.3]

- Preserve executable permissions when extracting ZIP packages on Unix.
- Distinguish GitHub authentication, rate limiting, HTTP failures and connection errors.
- Reconnect an existing verified GitHub CLI account or explicitly configured environment token without restarting the Installer. Public downloads remain available without authentication.

[Release notes](docs/releases/2.1.3.md).

## [2.1.2]

- Offer the latest supported minor and patch in each major; retain installed and exact selected versions.
- Retire unused managed tool versions only after successful installation, profile commit and service readiness.
- Track automatically selected versions independently of explicit pins, and validate catalog-declared required archive files.
- Finish hashing and downloading archive trailers after extraction reaches its format end marker, rather than reporting an interrupted installation.

[Release notes](docs/releases/2.1.2.md).

## [2.1.1]

- Upgrade the editor with its automatic base requirements and preserve shared or explicitly retained components.
- Bootstrap Rustup on a fresh machine before installing Cargo tools.
- Ship the redesigned Crystal installer icon on Linux, Windows and macOS.

[Release notes](docs/releases/2.1.1.md).

## [2.0.1]

- Resolve historical product release constraints without silently changing pinned tool versions.
- Treat exact release requirements as mandatory components and choose compatible defaults.
- Stage and verify APT upgrade dependencies before committing the new product profile; retain the old profile on failure.

[Release notes](docs/releases/2.0.1.md).

## [2.0.0]

- Repository-owned catalog fragments, localized display names and exact release compatibility descriptors.
- Independent Stable and Nightly product identities; separate selectable development component versions and per-product ownership.
- Version-specific archive, Cargo, JDK and Rustup backends; legacy receipts and verified external tools remain intact.
- Exact APT upgrade candidates, scoped compatibility, coherent catalog snapshots, operation reservation and stale-preview protection.
- Substrate Platform 0.7.0 UI.
- Profile integration and native Linux Stable/Nightly package migration, including real CLI and LSP exchanges.

[Release notes](docs/releases/2.0.0.md).

## [1.8.1]

- Require Yog CLI 0.59.0 and publish catalog revision 6.
- Probe actual rust-analyzer and rust-src readiness.
- Use Substrate Platform 0.6.0 and patched serde_json 1.0.157.

[Release notes](docs/releases/1.8.1.md).

## [1.8.0]

- Install Rust language intelligence and standard library sources as independent components of the required Rust 1.100.0 toolchain.
- Offer an upgrade of an incompatible installed Yog CLI, including versions installed outside Installer; show the required version in the component list.
- Verify the actual CLI executable and version after installation; honor the configured Cargo install root.
- Use Substrate Platform 0.5.2 shared themed controls and context menus; fix localization and test dependency security advisories.

[Release notes](docs/releases/1.8.0.md).

## [1.7.0]

### Changed

- Use Substrate Platform 0.5.1 and released Yog SDK crates with Rust 1.100.0.
- Detect and install the required Rust toolchain explicitly without replacing the user's default toolchain.
- Negotiate regional language variants using Substrate's shared locale registry.

### Fixed

- Translate Rust catalog channel mismatches and nested installation errors in English, Russian and Simplified Chinese.

See the [1.7.0 release notes](docs/releases/1.7.0.md).

## [1.6.2]

### Fixed

- Use a compact translation icon and the shared Substrate language menu in the title bar.
- Clean up Windows compiler warnings and unused Rust manifest entries.

## [1.6.1]

### Fixed

- Keep the language selector compact and centered in the title bar without changing keyboard navigation or the saved language.

## [1.6.0]

### Added

- Detect and launch the system-installed `yog-idle` Debian package without installing a second copy.
- Upgrade that package through APT with Polkit authorization. If no configured APT source offers a newer version, verify the official stable GitHub amd64 package before passing it to APT.
- Switch between English, Russian and Simplified Chinese from the title bar, or follow the system language.

### Fixed

- Reopening the Linux AppImage repairs a missing or invalid application-menu icon without reinstalling the AppImage.

### Changed

- Build against Substrate Platform 0.4.1 and Rust 1.100.0.

See the [1.6.0 release notes](docs/releases/1.6.0.md) for details.

## [1.5.0] and earlier

See the [GitHub release archive][releases] for previous releases and downloads.

[1.7.0]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v1.7.0
[1.6.2]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v1.6.2
[1.6.1]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v1.6.1
[1.6.0]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v1.6.0
[1.5.0]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v1.5.0
[releases]: https://github.com/F000NKKK/Yog-Installer/releases

[2.0.0]: https://github.com/F000NKKK/Yog-Installer/releases/tag/v2.0.0

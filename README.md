<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**Set up your Yog development environment on Linux, Windows and macOS.**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

**English** · [Русский](README.ru.md) · [简体中文](README.zh-CN.md)

[Quick start](#quick-start) · [Components](#what-you-can-install) · [1.6.0 preview](#whats-coming-in-160) · [Build](#build-from-source)

</div>

---

## Quick start

1. Open [GitHub Releases][releases] and download the installer for your system. The latest published version is **v1.5.0**; **1.6.0** is the development version described below.
2. Run the package:
   - **Linux (x86-64):** `chmod +x ./Yog.Installer_1.5.0_amd64.AppImage && ./Yog.Installer_1.5.0_amd64.AppImage`
   - **Windows (x64):** run `Yog.Installer_1.5.0_x64-setup.exe`.
   - **macOS (Intel and Apple Silicon):** extract `Yog.Installer_universal.app.tar.gz` and open the extracted app.
3. Choose **Yog IDLE**, the **Mod development** workload, or individual tools. Install what you selected, then launch Yog IDLE from the Installer.

## What you can install

| Selection | What it contains |
| --- | --- |
| [Yog IDLE][idle] | The editor, launcher and debugger for Yog mods |
| Mod development | Yog CLI, Rust toolchain and cross-compilation targets, Zig, cargo-zigbuild, a JDK and the loader SDK |
| Loader development | [Yog Mod Loader][loader] source and the JDKs needed by its Minecraft versions |
| Individual components | JDK 17, 21 or 25, SDKs, runtime debug symbols and other catalog entries |

Installer checks compatibility before installing. If a download is interrupted, it can resume it. Installer-managed files normally live in `~/.yog` (or `$YOG_HOME`); `components.ydata` records installed components, and the Installer leaves `local.toml` overrides alone. System packages are managed separately.

## What's coming in 1.6.0

- **Linux: system-managed Yog IDLE.** If the `yog-idle` Debian package is already installed, you can launch it without a second copy. Installer prefers a newer candidate from configured APT sources. If there is none, it can download the official stable GitHub `.deb` for amd64, verify its SHA-256 digest and package name, version and architecture, and then hand the upgrade to APT. Either update requires system authorization through Polkit. Repair and removal of the system package remain with APT. Installing a local `.deb` does not add an APT source.
- **Linux: AppImage launcher repair.** Open the new Installer AppImage to refresh an existing Yog Installer menu launcher and its icon without reinstalling the AppImage or changing unrelated launchers.
- **Installer languages:** English, Russian and Simplified Chinese. This applies to Yog Installer, not to the separate Yog IDLE application.

See the [1.6.0 release notes](docs/releases/1.6.0.md).

## Build from source

Use Node.js 22, Rust 1.100.0 and your platform's Tauri system dependencies. Use the same checkout layout and dependency revisions as the [release workflow](.github/workflows/release.yml).

<details>
<summary>Checkout layout and commands</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    ├── Yog-Installer/
    └── Yog-Mod-Loader/
```

From `yog/Yog-Installer`:

```sh
npm ci --prefix ../../Substrate-Platform/ui
npm ci
npm test
cargo test --workspace --locked
npm run tauri dev
```

</details>

The [catalog](catalog/catalog.toml) defines installable products, workloads and components. The [core crate](crates/yog-installer-core/) runs installation plans; the [Tauri app](src-tauri/) connects it to the [React UI](src/). See the [design notes](docs/design.md) for details.

## License

[AGPL-3.0-only](LICENSE).

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

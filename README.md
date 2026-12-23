<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**Set up your Yog development environment on Linux, Windows and macOS.**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

**English** · [Русский](README.ru.md) · [简体中文](README.zh-CN.md)

[Quick start](#quick-start) · [Components](#what-you-can-install) · [Build](#build-from-source) · [Changelog](CHANGELOG.md)

</div>

---

See the [1.8.1 release notes](docs/releases/1.8.1.md) for Yog CLI 0.59.0, runtime checks of Rust language components and Substrate Platform 0.6.0.

## Quick start

1. Open [GitHub Releases][releases] and download the installer for your system.
2. Run the downloaded package:
   - **Linux (x86-64):** `chmod +x ./Yog.Installer_VERSION_amd64.AppImage && ./Yog.Installer_VERSION_amd64.AppImage` Use the downloaded AppImage filename in the command.
   - **Windows (x64):** run the downloaded `*_x64-setup.exe`.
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

## Installer 2.0 (in development)

The catalog, not the Installer binary, defines products, workloads, components,
versions, dependencies and localized names. Stable and Nightly editor channels
have separate identities and follow their newest eligible release; this is not
an old-editor-version picker. Independently versioned SDKs and tools can coexist
when their owning catalog and runtime support parallel installation.

The Installer verifies exact release compatibility against each product's
selected profile. Existing receipts and system-managed packages remain valid;
shared tools are not removed when one product changes its selection. A stale
installation plan must be reviewed again before files are changed.

The 2.0 integration is not released yet. See the [catalog contract](catalog/README.md)
and [release readiness checklist](docs/2.0-readiness.md) for what is implemented
and what still needs end-to-end verification.

## Build from source

Use Node.js 22, Rust 1.100.0 and your platform's Tauri system dependencies. Use the same checkout layout and dependency revisions as the [release workflow](.github/workflows/release.yml).

Rust crates are resolved from crates.io; the Substrate Platform 0.7.0 UI checkout remains a local source dependency.

<details>
<summary>Checkout layout and commands</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    └── Yog-Installer/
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

The [catalog registry](catalog/registry.toml) discovers repository-owned manifests for products, workloads and components. The [core crate](crates/yog-installer-core/) runs installation plans; the [Tauri app](src-tauri/) connects it to the [React UI](src/). See the [design notes](docs/design.md) for details.

## License

[AGPL-3.0-only](LICENSE).

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**在 Linux、Windows 和 macOS 上搭建 Yog 开发环境。**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

[English](README.md) · [Русский](README.ru.md) · **简体中文**

[快速开始](#快速开始) · [组件](#可安装内容) · [1.6.0 预览](#160-的新增功能) · [构建](#从源码构建)

</div>

---

## 快速开始

1. 打开 [GitHub Releases][releases]，下载适合你系统的安装程序。最新已发布版本为 **v1.5.0**；**1.6.0** 仍在开发中。
2. 运行安装包：
   - **Linux（x86-64）：** `chmod +x ./Yog.Installer_1.5.0_amd64.AppImage && ./Yog.Installer_1.5.0_amd64.AppImage`
   - **Windows（x64）：** 运行 `Yog.Installer_1.5.0_x64-setup.exe`。
   - **macOS（Intel 和 Apple Silicon）：** 解压 `Yog.Installer_universal.app.tar.gz` 后打开应用。
3. 选择 **Yog IDLE**、**模组开发**工具组，或所需的单独组件。安装完成后，可在安装程序中启动 Yog IDLE。

## 可安装内容

| 选项 | 内容 |
| --- | --- |
| [Yog IDLE][idle] | Yog 模组的编辑器、启动器和调试器 |
| 模组开发 | Yog CLI、Rust 工具链及交叉编译目标、Zig、cargo-zigbuild、JDK 和加载器 SDK |
| 加载器开发 | [Yog Mod Loader][loader] 源代码及其支持的 Minecraft 版本所需的 JDK |
| 单独组件 | JDK 17、21 或 25、SDK、运行时调试符号和目录中的其他组件 |

安装程序会在安装前检查兼容性，并支持续传中断的下载。由安装程序管理的文件通常保存在 `~/.yog`（或 `$YOG_HOME`）。`components.ydata` 记录已安装组件；安装程序不会修改 `local.toml` 中的本机配置。系统软件包单独管理。

## 1.6.0 的新增功能

- **Linux：系统管理的 Yog IDLE。** 若已安装 `yog-idle` Debian 软件包，可直接启动，不会安装第二份。安装程序优先使用已配置的 APT 源提供的更新。如果没有较新版本，可以从官方 GitHub Releases 下载适用于 amd64 的稳定版 `.deb`，验证 SHA-256、软件包名称、版本和架构，再交给 APT 升级。两种升级方式都需要通过 Polkit 获得系统授权。修复和卸载系统软件包仍由 APT 负责。安装本地 `.deb` 不会添加 APT 软件源。
- **Linux：修复 AppImage 菜单快捷方式。** 打开新版 AppImage 即可刷新已有的 Yog Installer 菜单快捷方式和图标，无需重新安装 AppImage，也不会修改其他快捷方式。
- **安装程序语言：** 英语、俄语和简体中文。此说明仅适用于 Yog Installer，不代表独立应用 Yog IDLE 的语言支持。

详见 [1.6.0 发行说明](docs/releases/1.6.0.md)。

## 从源码构建

需要 Node.js 22、Rust 1.100.0 以及对应平台的 Tauri 系统依赖。仓库布局和依赖版本请参照[发布工作流](.github/workflows/release.yml)。

<details>
<summary>目录结构和命令</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    ├── Yog-Installer/
    └── Yog-Mod-Loader/
```

在 `yog/Yog-Installer` 目录中运行：

```sh
npm ci --prefix ../../Substrate-Platform/ui
npm ci
npm test
cargo test --workspace --locked
npm run tauri dev
```

</details>

[目录配置](catalog/catalog.toml)定义可安装的产品、工具组和组件。[核心 crate](crates/yog-installer-core/)执行安装计划；[Tauri 应用](src-tauri/)将其与 [React 界面](src/)连接起来。详见[设计文档](docs/design.md)。

## 许可证

[AGPL-3.0-only](LICENSE)。

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

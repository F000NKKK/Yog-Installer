<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**在 Linux、Windows 和 macOS 上搭建 Yog 开发环境。**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

[English](README.md) · [Русский](README.ru.md) · **简体中文**

[快速开始](#快速开始) · [组件](#可安装内容) · [构建](#从源码构建) · [更新日志](CHANGELOG.md)

</div>

---

[1.8.1 发布说明](docs/zh-CN/releases/1.8.1.md)介绍了 Yog CLI 0.59.0、Rust 语言组件的实际可用性检查和 Substrate Platform 0.6.0。

## 快速开始

1. 打开 [GitHub Releases][releases]，下载适合你系统的安装程序。
2. 运行下载的软件包：
   - **Linux（x86-64）：** `chmod +x ./Yog.Installer_VERSION_amd64.AppImage && ./Yog.Installer_VERSION_amd64.AppImage` 请用实际下载的 AppImage 文件名替换下面的示例。
   - **Windows（x64）：** 运行下载的 `*_x64-setup.exe`。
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

## Installer 2.0（开发中）

产品、工作负载、组件、版本、依赖关系和本地化名称均由所属仓库的目录定义，
而不是硬编码在安装程序中。Stable 与 Nightly 编辑器渠道具有独立标识，
各自跟踪符合条件的最新发行版，而不是任意选择旧版编辑器。
如果所属目录和运行时支持并行安装，不同版本的 SDK 和工具可以共存。

安装程序按照每个产品选定的配置检查具体发行版的兼容性。
现有安装记录和系统管理的软件包仍然有效；修改一个产品的配置不会删除
其他产品仍需要的共享工具。安装计划过期时，必须在修改文件前重新确认。

2.0 集成尚未发布。请参阅[目录协议](catalog/README.md)和
[发行准备清单](docs/2.0-readiness.md)，了解已实现的功能和待完成的端到端验证。

## 从源码构建

需要 Node.js 22、Rust 1.100.0 以及对应平台的 Tauri 系统依赖。仓库布局和依赖版本请参照[发布工作流](.github/workflows/release.yml)。

Rust crate 通过 crates.io 获取；Substrate Platform 0.7.0 的 UI 使用本地源码依赖。

<details>
<summary>目录结构和命令</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    └── Yog-Installer/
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

[目录注册表](catalog/registry.toml)发现各仓库维护的产品、工具组和组件清单。[核心 crate](crates/yog-installer-core/)执行安装计划；[Tauri 应用](src-tauri/)将其与 [React 界面](src/)连接起来。详见[设计文档](docs/design.md)。

## 许可证

[AGPL-3.0-only](LICENSE)。

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

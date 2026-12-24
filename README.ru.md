<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**Установка среды разработки Yog для Linux, Windows и macOS.**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

[English](README.md) · **Русский** · [简体中文](README.zh-CN.md)

[Быстрый старт](#быстрый-старт) · [Компоненты](#что-можно-установить) · [Сборка](#сборка-из-исходников) · [История изменений](CHANGELOG.md)

</div>

---

## Быстрый старт

1. Откройте [релизы на GitHub][releases] и скачайте установщик для своей системы.
2. Запустите скачанный пакет:
   - **Linux (x86-64):** `chmod +x ./Yog.Installer_VERSION_amd64.AppImage && ./Yog.Installer_VERSION_amd64.AppImage` Подставьте имя скачанного AppImage.
   - **Windows (x64):** запустите скачанный `*_x64-setup.exe`.
   - **macOS (Intel и Apple Silicon):** распакуйте `Yog.Installer_universal.app.tar.gz` и откройте приложение.
3. Выберите **Yog IDLE**, набор **«Разработка модов»** или отдельные инструменты. Установите выбранное, затем запустите Yog IDLE из Installer.

## Что можно установить

| Набор | Содержимое |
| --- | --- |
| [Yog IDLE][idle] | Редактор, лаунчер и отладчик модов Yog |
| Разработка модов | Yog CLI, Rust и цели кросс-компиляции, Zig, cargo-zigbuild, JDK и SDK загрузчика |
| Разработка загрузчика | Исходники [Yog Mod Loader][loader] и JDK для его версий Minecraft |
| Отдельные компоненты | JDK 17, 21 или 25, SDK, отладочные символы рантайма и другие позиции каталога |

Installer проверяет совместимость до установки и умеет возобновлять прерванные загрузки. Управляемые им файлы обычно хранятся в `~/.yog` (или `$YOG_HOME`). Список установленных компонентов записывается в `components.ydata`, а локальные настройки в `local.toml` не меняются. Системные пакеты обслуживаются отдельно.

## Архитектура и участие в разработке

Формат каталогов компонентов, правила описания совместимости и требования к установке приведены в [руководстве по каталогам](catalog/README.md) и [документации архитектуры](docs/design.md).

## Сборка из исходников

Понадобятся Node.js 22, Rust 1.100.0 и системные зависимости Tauri для вашей ОС. Расположите репозитории и выберите версии зависимостей как в [сценарии сборки релизов](.github/workflows/release.yml).

Rust-крейты берутся из crates.io; интерфейс Substrate Platform 0.7.0 подключается из исходного репозитория.

Универсальный пакет macOS и резервная нативная сборка описаны в [документации по сборке macOS](docs/ru/macos-packaging.md).

<details>
<summary>Структура каталогов и команды</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    └── Yog-Installer/
```

Из каталога `yog/Yog-Installer`:

```sh
npm ci --prefix ../../Substrate-Platform/ui
npm ci
npm test
cargo test --workspace --locked
npm run tauri dev
```

</details>

[Реестр каталогов](catalog/registry.toml) указывает репозитории, которые определяют продукты, наборы и компоненты. [Ядро](crates/yog-installer-core/) выполняет планы установки, а [приложение Tauri](src-tauri/) связывает его с [интерфейсом React](src/). Подробнее в [описании архитектуры](docs/design.md).

## Лицензия

[AGPL-3.0-only](LICENSE).

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

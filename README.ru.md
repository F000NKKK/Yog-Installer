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

В [заметках о версии 1.8.1](docs/ru/releases/1.8.1.md) описаны Yog CLI 0.59.0, проверка работоспособности языковых компонентов Rust и Substrate Platform 0.6.0.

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

## Installer 2.0 (в разработке)

Продукты, рабочие нагрузки, компоненты, версии, зависимости и локализованные
названия определяются каталогами их репозиториев, а не бинарным файлом Installer.
Stable и Nightly имеют отдельные идентификаторы и получают последние подходящие
выпуски своих каналов. Это не выбор произвольной старой версии редактора.
Разные версии SDK и инструментов могут сосуществовать, если каталог владельца
и потребитель инструментов поддерживают параллельную установку.

Installer проверяет совместимость конкретного релиза с выбранным профилем
продукта. Существующие записи установок и системные пакеты сохраняются;
общие инструменты не удаляются при изменении одного профиля. Устаревший план
установки необходимо перепроверить до изменения файлов.

Интеграция 2.0 ещё не выпущена. Реализация и оставшиеся сквозные проверки
описаны в [контракте каталогов](catalog/README.md) и
[чек-листе готовности релиза](docs/2.0-readiness.md).

## Сборка из исходников

Понадобятся Node.js 22, Rust 1.100.0 и системные зависимости Tauri для вашей ОС. Расположите репозитории и выберите версии зависимостей как в [сценарии сборки релизов](.github/workflows/release.yml).

Rust-крейты берутся из crates.io; интерфейс Substrate Platform 0.7.0 подключается из исходного репозитория.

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

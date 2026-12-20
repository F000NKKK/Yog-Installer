<div align="center">

<img src="src-tauri/icons/128x128.png" width="96" height="96" alt="Yog Installer">

# Yog Installer

**Установка среды разработки Yog для Linux, Windows и macOS.**

[![Release](https://img.shields.io/github/v/release/F000NKKK/Yog-Installer)](https://github.com/F000NKKK/Yog-Installer/releases/latest)
[![Downloads](https://img.shields.io/github/downloads/F000NKKK/Yog-Installer/total)](https://github.com/F000NKKK/Yog-Installer/releases)
[![Verify](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml/badge.svg?branch=master)](https://github.com/F000NKKK/Yog-Installer/actions/workflows/verify.yml)
[![License: AGPL-3.0-only](https://img.shields.io/badge/license-AGPL--3.0--only-blue)](LICENSE)

[English](README.md) · **Русский** · [简体中文](README.zh-CN.md)

[Быстрый старт](#быстрый-старт) · [Компоненты](#что-можно-установить) · [Планы на 1.6.0](#что-появится-в-160) · [Сборка](#сборка-из-исходников)

</div>

---

## Быстрый старт

1. Откройте [релизы на GitHub][releases] и скачайте установщик для своей системы. Последняя опубликованная версия — **v1.5.0**; **1.6.0** пока в разработке.
2. Запустите пакет:
   - **Linux (x86-64):** `chmod +x ./Yog.Installer_1.5.0_amd64.AppImage && ./Yog.Installer_1.5.0_amd64.AppImage`
   - **Windows (x64):** запустите `Yog.Installer_1.5.0_x64-setup.exe`.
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

## Что появится в 1.6.0

- **Linux: системный Yog IDLE.** Уже установленный пакет `yog-idle` можно запустить без второй копии. Installer в первую очередь ищет более новую версию в настроенных источниках APT. Если её там нет, он может скачать официальный стабильный `.deb` для amd64 из GitHub Releases, проверить SHA-256, имя, версию и архитектуру пакета и передать обновление APT. В обоих случаях требуется системное подтверждение через Polkit. Восстановление и удаление системного пакета остаются в APT. Установка локального `.deb` не добавляет источник обновлений.
- **Linux: восстановление ярлыка AppImage.** Запуск нового AppImage обновляет существующий ярлык Yog Installer и его иконку, не переустанавливая AppImage и не меняя чужие ярлыки.
- **Языки Installer:** русский, английский и упрощённый китайский. Это относится к самому установщику, а не к отдельному приложению Yog IDLE.

Подробнее в [заметках к 1.6.0](docs/releases/1.6.0.md).

## Сборка из исходников

Понадобятся Node.js 22, Rust 1.100.0 и системные зависимости Tauri для вашей ОС. Расположите репозитории и выберите версии зависимостей как в [сценарии сборки релизов](.github/workflows/release.yml).

<details>
<summary>Структура каталогов и команды</summary>

```text
workspace/
├── Substrate-Platform/
└── yog/
    ├── Yog-Installer/
    └── Yog-Mod-Loader/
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

[Каталог](catalog/catalog.toml) определяет продукты, наборы и компоненты. [Ядро](crates/yog-installer-core/) выполняет планы установки, а [приложение Tauri](src-tauri/) связывает его с [интерфейсом React](src/). Подробнее в [описании архитектуры](docs/design.md).

## Лицензия

[AGPL-3.0-only](LICENSE).

[releases]: https://github.com/F000NKKK/Yog-Installer/releases/latest
[idle]: https://github.com/F000NKKK/Yog-IDLE
[loader]: https://github.com/F000NKKK/Yog-Mod-Loader

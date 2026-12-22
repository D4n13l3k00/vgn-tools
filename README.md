<p align="center">
  <img src="assets/vgn.svg" alt="VGN" width="96">
</p>

<h1 align="center">VGN Tools</h1>

<p align="center">
  Неофициальное приложение для настройки мышей VGN под Windows 10/11 и Linux x64.
</p>

<p align="center">
  <a href="Cargo.toml"><img src="https://img.shields.io/badge/version-1.3.2-blue" alt="Версия 1.3.2"></a>
  <a href="https://github.com/D4n13l3k00/vgn-tools/actions/workflows/ci.yml"><img src="https://github.com/D4n13l3k00/vgn-tools/actions/workflows/ci.yml/badge.svg" alt="CI"></a>
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D4" alt="Windows 10/11 x64">
  <img src="https://img.shields.io/badge/Linux-x86__64-FCC624" alt="Linux x86_64">
  <a href="https://rust-lang.org/"><img src="https://img.shields.io/badge/Rust-2024-CE422B" alt="Rust 2024"></a>
  <a href="https://www.gpui.rs/"><img src="https://img.shields.io/badge/UI-GPUI-009485" alt="UI: GPUI"></a>
  <a href="https://github.com/D4n13l3k00/vgn-tools/releases"><img src="https://img.shields.io/github/downloads/D4n13l3k00/vgn-tools/total" alt="Загрузки"></a>
</p>

<p align="center">
  <a href="https://github.com/D4n13l3k00/vgn-tools/releases/latest">Скачать для Windows и Linux</a>
</p>

<p align="center">
  <img src="docs/screenshots/main-window.png" alt="VGN Tools: настройка уровней DPI на VGN F2 Ultra+" width="1000">
</p>

## Возможности

### Настройка мыши

- Уровни DPI с отдельными значениями по осям X и Y, сортировкой и цветовым градиентом.
- Частота опроса, высота отрыва, подавление дребезга, Motion Sync и таймер сна.
- Подсветка мыши и приёмника.
- Переназначение кнопок, сочетания клавиш и запись макросов с задержками и повторами.
- Импорт и экспорт профилей в формате JSON.

### Заряд и уведомления

- Процент заряда на значке в трее.
- Настраиваемые пороги низкого заряда и уведомление о полной зарядке.
- Графики заряда за сутки, неделю и месяц.
- Расход заряда за час активной работы и прогноз оставшегося времени.
- Расчёт заряда по алгоритму VGN VHUB или по показаниям мыши.

### Быстрые настройки

- Переключение DPI, профилей и частоты опроса из трея.
- Выбор параметров для быстрого доступа.
- Переключение между подключёнными мышами.
- Экранный индикатор DPI и профиля с отдельными настройками для каждого монитора.

### Персонализация

- Светлая, тёмная и системная темы.
- Акцентный цвет на выбор или под цвет активного уровня DPI.
- Масштаб интерфейса и отключение анимаций.
- Русский и английский языки.
- Автозапуск, сворачивание в трей и обновления через GitHub Releases.

## Поддержка устройств

Подключение по USB или через приёмник 2,4 ГГц. Набор настроек зависит от модели и прошивки.

<details>
<summary>Список моделей</summary>

| Серия | Модели |
| --- | --- |
| Dragonfly F1 | F1, S, SE, Pro, Pro Max, MOBA |
| Dragonfly F1 V2 | SE, SE+, Pro, Pro+, Pro Max, Extreme |
| Dragonfly F1 V5 | Turbo, Turbo+, Air Turbo, Air Turbo+, Ultra |
| Dragonfly F2 | Pro Max, Ultra+, Master, Master+, MasterGT, Turbo, Turbo+ |
| Dragonfly F2 V2 | Ultra |
| Dragonfly Y2 | Pro, Pro+, Pro Max, Ultra, Ultra+, Master, Master+ |
| Dragonfly Y2 V2 | Plus, Pro, Pro Max, MasterGT |
| Dragonfly 3 | SE, Plus, Pro, Pro Max, Ultra, Master, Master+, MasterGT, Turbo, Turbo+, RT+ |
| Dragonfly 3 MINI | SE+, Turbo, Turbo+ |
| Dragonfly M3 | SE+ |
| Dragonfly King | King |
| Falcon3 | Extreme, Extreme+ |
| Приёмники UFO | Pro, Ultra |

Чтение настроек и заряда проверено на VGN F2 Ultra+ через приёмник 2,4 ГГц. Для остальных моделей в таблице указано только распознавание устройства.

</details>

Для прошивки мыши и приёмника нужен [VGN Hub](https://hub.vgnlab.com/#/). Перед запуском VGN Tools закройте его вкладку.

## Установка

[Скачать последнюю версию](https://github.com/D4n13l3k00/vgn-tools/releases/latest)

| Система | Установка | Portable |
| --- | --- | --- |
| Windows 10/11 x64 | `-setup.exe` для текущего пользователя | `-portable.zip` |
| Linux x86_64 | `.deb` или `.rpm` | `.tar.xz` |

Папка `data` рядом с программой включает режим Portable. В ней хранятся настройки, профили и макросы. В архивах она уже есть.

<details>
<summary>Linux: доступ к мыши без запуска от root</summary>

DEB и RPM уже содержат правило udev. Для Portable выполните из папки с программой:

```sh
sudo install -Dm644 70-vgn-tools.rules /etc/udev/rules.d/70-vgn-tools.rules
sudo udevadm control --reload-rules
```

Переподключите мышь или приёмник.

</details>

## Сборка

Нужен Rust stable. Для Windows также установите Visual Studio Build Tools с компонентами C++ для x64 и Windows SDK.

<details>
<summary>Зависимости для Ubuntu 24.04</summary>

```sh
sudo apt install build-essential pkg-config libfontconfig1-dev libfreetype-dev \
  libudev-dev libwayland-dev libx11-dev libx11-xcb-dev libxcb1-dev \
  libxcb-shm0-dev libxkbcommon-dev libxkbcommon-x11-dev
```

</details>

```sh
cargo build --release --locked
```

## Лицензия

[MIT](LICENSE).

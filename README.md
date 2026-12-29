# zapret-lite

> [!NOTE]
> **AI-Assisted / Vibe-Coded Project:** Этот форк разработан при активном участии ИИ-ассистентов. Если вы принципиально не используете или не доверяете коду, написанному с помощью ИИ — имейте это в виду перед установкой и используйте оригинальный [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) или [bol-van/zapret2](https://github.com/bol-van/zapret2).

Лёгкий нативный форк [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) на Rust для обхода DPI на Windows.

## Архитектура

Проект разделён на два нативных бинарника без тяжёлого рантайма:
- **`zapret-lite-svc.exe`** — легковесный фоновый Win32-демон (иконка в трее, управление `winws.exe` / `winws2.exe` через Windows Job Object, watchdog и IPC по Named Pipe).
- **`zapret-lite.exe`** — on-demand GUI на `eframe` / `egui` (`glow`), запускается только когда нужно изменить настройки или переключить стратегию.

## Установка

Скачайте `zapret-lite-setup.exe` из раздела [Releases](https://github.com/TheNoise223/zapret-lite/releases) и запустите установщик.

## Нашли баг/ошибку?

Создайте [Issue](https://github.com/TheNoise223/zapret-lite/issues/new?template=bug_report.yml) или для тех кому лень создавать аккаунт в Github:[Написать Разработчику](https://t.me/The_Noise223)

## Сборка из исходников

```powershell
cargo test --lib
cargo build --release
.\scripts\build_dist.ps1
```

## Лицензия и благодарности

- Движок: [bol-van/zapret](https://github.com/bol-van/zapret) / [bol-van/zapret2](https://github.com/bol-van/zapret2)
- Оригинальный GUI-проект: [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui)
- Семикратный тестировщик: [Телескопище](https://t.me/TelescopeMustD1eSafeplace)
- Лицензия: MIT

# zapret-lite

**Русский** | [English](README.en.md)

> [!NOTE]
> **AI-Assisted / Vibe-Coded Project.** Этот форк активно развивается при постоянном участии ИИ-ассистентов. Если вы принципиально избегаете кода, написанного ИИ, используйте оригинальный [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) или [bol-van/zapret2](https://github.com/bol-van/zapret2).

`zapret-lite` (текущая версия — **1.9.0-beta.3**) — лёгкий форк [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) для обхода DPI на Windows, написанный на Rust. Работает на движках [bol-van/zapret](https://github.com/bol-van/zapret) / [bol-van/zapret2](https://github.com/bol-van/zapret2).

## Философия: «поставил и забыл»

- **Настроил один раз — дальше работает сам.** Компактный лёгкий инструмент для Windows, который после первичной настройки ненавязчиво живёт в трее.
- **Минимальный след в фоне.** `zapret-lite-svc.exe` тихо работает в фоне: без WebView/Electron/браузерных рантаймов, без лишних опросных потоков и always-on-хуков. У отключённых функций — нулевые накладные расходы во время выполнения.
- **GUI только по запросу.** `zapret-lite.exe` — нативный интерфейс на Rust (`eframe` / `egui`, `glow`), открывается лишь когда нужно. Простой режим («Простой» / Simple): запуск и остановка в один клик, быстрый `AutoTune` и проверки здоровья. Расширенный режим («Расширенный» / Advanced): полный контроль над настройками.
- **Безопасные значения по умолчанию.** Режим фильтрации `DomainsOnly` включён из коробки; встроенные пресеты исключений (Spotify, Steam, игровые лаунчеры, российские сервисы и банки, работа/звонки) не дают обходу ломать посторонние приложения. В `AutoTune` есть canary-проверки, отбраковывающие стратегии, которые ломают обычный HTTPS. `list-auto.txt` очищается автоматически.
- **Никакой раздутости.** Тяжёлые опциональные интеграции (например, `Spotify RPC`) исключены из базовой сборки и предлагаются как опциональные дополнения в установщике.

## Архитектура

Два нативных Rust-бинарника, никаких тяжёлых рантаймов; релизный установщик использует статический CRT:

- **`zapret-lite-svc.exe`** — легковесный фоновый Win32-демон: иконка в трее, управление `bin/winws.exe` / `bin/winws2.exe` через Windows Job Object (`KILL_ON_JOB_CLOSE`), watchdog и IPC по Named Pipe `\\.\pipe\zapret-lite-svc`.
- **`zapret-lite.exe`** — GUI по требованию на `eframe` / `egui` (`glow`) с простым и расширенным режимами, темами Light/Dark/System и переключателем языка интерфейса (русский/английский).

## Основные возможности

- **105 стратегий** — 6 встроенных + 99, синхронизируемых в `strategies/registry.json` из Flowseal (v1/v2), kinlay0 и Lua-скриптов zapret2, плюс быстрый `AutoTune` с canary-проверками регрессий.
- **Многоуровневая защита от побочных эффектов** — 4 режима фильтрации (`Strict`, `DomainsOnly` (по умолчанию), `Full`, `GameMode`), пресеты исключений, автоматическая гигиена `list-auto.txt` и опциональная фильтрация по приложениям (`AppSplitMode`: все / исключить выбранные / только выбранные через двухприоритетный шлюз WinDivert; нулевые накладные расходы в режиме «все»).
- **`YouTubeThrottle`** (опция, включена по умолчанию) — блокирует известные замедленные CDN-узлы `googlevideo.com` через управляемую секцию `hosts`.
- **`SmartHosts`** (опция, включена по умолчанию) — синхронизирует внешние маршрутные списки (`MALW.link`, резервно `GeoHide`) в управляемую секцию `hosts` с исключениями и автоотключением при устаревании через 3 дня; предупреждает о конфликтах внешнего `hosts` и обходе системного прокси.
- **Встроенный апдейтер** с каналами `Stable` / `Beta` и форматированными примечаниями к релизам.
- **Каталог опциональных дополнений** (`packaging/addons/catalog.json`): в установщике можно включить `YouTubeThrottle` и `SmartHosts`, а также при желании установить бинарное дополнение `Spotify RPC` (исключено из сборки по умолчанию).

## Установка

Скачайте `zapret-lite-setup.exe` из [Releases](https://github.com/TheNoise223/zapret-lite/releases) и запустите его. Установщик корректно работает с занятыми файлами и драйвером WinDivert, а во время установки позволяет выбрать опциональные дополнения.

## Сообщить о баге

- [Шаблон баг-репорта](https://github.com/TheNoise223/zapret-lite/issues/new?template=bug_report.yml)
- [Телеграм разработчика](https://t.me/The_Noise223)

## Сборка из исходного кода

```powershell
cargo test --lib
cargo build --release
.\scripts\build_dist.ps1
```

Для сборки с опциональным дополнением `Spotify RPC` передайте `--features spotify-rpc`.

## Лицензия и благодарности

- `zapret-lite` — [MIT License](LICENSE).
- Полные уведомления третьих сторон: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
- Движки и Lua-скрипты: [bol-van/zapret](https://github.com/bol-van/zapret) / [bol-van/zapret2](https://github.com/bol-van/zapret2) (MIT).
- Оригинальный GUI-форк: [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) (MIT).
- Определения стратегий и списки: [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) (MIT), [kinlay0/zapret2-discord-youtube-strats](https://github.com/kinlay0/zapret2-discord-youtube-strats) (MIT).
- Встроенные бинарные файлы драйвера и рантайма (без изменений): [WinDivert](https://github.com/basil00/WinDivert) (LGPLv3 или GPLv2), рантайм Cygwin [`cygwin1.dll`](https://cygwin.com/licensing.html) (LGPLv3+ с Cygwin Linking Exception).
- Внешний источник для SmartHosts: [ImMALWARE/dns.malw.link](https://github.com/ImMALWARE/dns.malw.link) (MIT).
- Rust-крейты: разрешительные лицензии (MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0 и др.), обобщены в `THIRD_PARTY_NOTICES.md`.
- Семикратный тестировщик: [Телескопище](https://t.me/TelescopeMustD1eSafeplace).

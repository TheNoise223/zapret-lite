# AGENTS.md — zapret-lite

## Архитектура

Проект использует двухбинарную нативную архитектуру на Rust (подробное обоснование см. в [docs/adr/0001-two-binary-native-egui-architecture.md](docs/adr/0001-two-binary-native-egui-architecture.md)):

- **`zapret-lite-svc.exe`** (`src/bin/svc.rs`) — легковесный фоновый Win32-демон: иконка в системном трее, управление дочерним движком (`bin/winws.exe` / `bin/winws2.exe`) через Windows Job Object (`KILL_ON_JOB_CLOSE`), watchdog и IPC-сервер на Named Pipe `\\.\pipe\zapret-lite-svc`.
- **`zapret-lite.exe`** (`src/main.rs`) — on-demand GUI на `eframe` / `egui` (бэкенд `glow`), запускаемый только по запросу пользователя и общающийся с демоном по Named Pipe.
- Общая библиотека (`src/lib.rs`, `config.rs`, `ipc.rs`, `lists.rs`, `probes.rs`, `strategies.rs`, `strategy_sync.rs`, `supervisor.rs`, `win32.rs`) разделяется между обоими бинарниками. Корень приложения определяется относительно через `resolve_app_root()` без хардкода проектных путей.

## Структура каталогов

- `src/` — исходники библиотеки, GUI (`main.rs`) и фонового демона (`bin/svc.rs`).
- `bin/` — единая каноническая папка с движками (`winws.exe`, `winws2.exe`), драйверами (`WinDivert.dll`, `WinDivert64.sys`, `cygwin1.dll`), `*.bin`, `*.lua` и подпапкой списков `bin/lists/`.
  - В `bin/lists/` хранятся системные списки (`list-general.txt`, `list-exclude.txt`, `list-google.txt`, `ipset-all.txt`, `ipset-exclude.txt`) и пользовательские (`list-general-user.txt`, `list-exclude-user.txt`, `ipset-exclude-user.txt`, `list-auto.txt`).
- `configs/settings.json` — пользовательские настройки.
- `strategies/registry.json` — синхронизированный реестр стратегий (99 из репозиториев + 6 встроенных).
- `packaging/setup/` — отдельный Rust-упаковщик установщика (`zapret-lite-setup.exe`).
- `scripts/build_dist.ps1` — скрипт сборки переносимого дистрибутива в `dist/`.
- `docs/adr/` — Architecture Decision Records.

## Навигация по коду (`graphify`)

- Перед поиском по коду и чтением исходников начинать с графа знаний `graphify-out/graph.json`: использовать `graphify query "<вопрос>"`, `graphify path "<A>" "<B>"`, `graphify explain "<концепт>"`, `graphify affected "<узел>"`.
- Читать исходный код точечно по файлам и строкам, найденным через граф.
- После любых изменений в коде обязательно обновлять граф командой `graphify update .` (при удалении файлов — с флагом `--force`).

## Сборка, тесты и упаковка

- Юнит- и интеграционные тесты:
  ```powershell
  cargo test --lib
  ```
- Релизная сборка и обновление рабочих бинарников в корне:
  ```powershell
  cargo build --release
  Copy-Item target\release\zapret-lite.exe .\zapret-lite.exe -Force
  Copy-Item target\release\zapret-lite-svc.exe .\zapret-lite-svc.exe -Force
  ```
- Переносимая сборка дистрибутива (со статическим CRT `RUSTFLAGS="-C target-feature=+crt-static"`, без зависимости от `VCRUNTIME140.dll`):
  ```powershell
  .\scripts\build_dist.ps1
  ```
- **Запрещено включать в `dist/` и коммитить в чистый релиз** личные файлы и бэкапы: `bin/lists/*-user.txt`, `bin/lists/list-auto.txt`, `bin/lists/*.bak-roblox`, `configs/settings.json`.

## Внешние привязки Windows

- **Планировщик заданий**: задача `ZapretLite` запускает `<корень>\zapret-lite-svc.exe --autostart` с `WorkingDirectory = <корень>`, `Priority = 1` (`High`), `RunLevel = Highest`. Управляется через IPC-команду `{"cmd":"set_autostart","enabled":true}`.
- **Приоритеты процессов**: `zapret-lite-svc.exe` работает с `High`, дочерний `winws.exe` / `winws2.exe` — с `AboveNormal`.
- **Named Pipe**: `\\.\pipe\zapret-lite-svc` с DACL `BA` (Built-in Administrators) + `SY` (SYSTEM). Проверка состояния: `{"cmd":"status"}`; корректная остановка: `{"cmd":"shutdown"}`.
- **Ярлык меню Пуск**: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\zapret-lite.lnk` (`TargetPath`, `WorkingDirectory`, `IconLocation = <корень>\app.ico,0`).
- **Иконка трея**: `HKCU\Control Panel\NotifyIconSettings\<id>` — для актуального пути `zapret-lite-svc.exe` должно быть выставлено `IsPromoted = 1`.

## Инженерные правила

- **Проверка гипотез фактами**: любые предположения и диагнозы проверять по логам, IPC-ответам, системным процессам/событиям и воспроизведению, а не принимать на веру.
- **Реальные тесты без заглушек**: писать тесты, проверяющие реальную логику и контракты, без фиктивных заглушек с безусловным `pass`.
- **Актуализация `GEMINI.md`**: после значимых изменений в коде, архитектуре, UI, сборке или релизном цикле обязательно обновлять `GEMINI.md` — удалять устаревшую и потерявшую актуальность информацию и добавлять свежую, чтобы файл оставался кратким и точным источником текущего состояния проекта.
- **Описания релизов GitHub**: не добавлять в release notes секции и пункты про тесты (только пользовательские изменения, фиксы, установку и примечание об ИИ-авторстве).
- **Границы ответственности**: не перезаписывать и не изменять родительский файл правил `D:\Projects\AI_Projects\ProgramsMods\AGENTS.md`.

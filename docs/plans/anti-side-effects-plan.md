# План устранения побочек стратегий (Фазы 1–3)

> Подготовлено по итогам `/grill-with-docs` (2026-12-27) для передачи в разработку (T3 Code).
> Словарь терминов: [GLOSSARY.md](../../GLOSSARY.md). Архитектурное решение: [docs/adr/0002-app-split-and-exclusion-layers.md](../adr/0002-app-split-and-exclusion-layers.md).

## 0. Подготовка и база

Перед началом Фазы 1–2 синхронизировать рабочую базу с мелким коммитом из worktree T3:

- Ветка: `t3/update-channel-selection-main-tab` (коммит `b710966` — `feat(updater): add update channel selector and Home updates block`).
- Затронутые в ней файлы: `GEMINI.md`, `src/config.rs`, `src/main.rs`, `src/updater.rs`.
- Сначала влить/перебазировать `b710966` в рабочую ветку разработки (либо вести разработку поверх неё), чтобы избежать конфликтов при правке `src/config.rs`, `src/main.rs` и `GEMINI.md`.
- Не трогать не относящиеся к задаче локальные правки (`AGENTS.md`, `docs/release_notes_template.md`) без явного запроса.
- Навигацию по коду начинать с `graphify query/path/explain`, после изменений запускать `graphify update .`.

### Найденные в коде причины побочек (точки приложения)

- `bin/lists/ipset-all.txt` (33 048 подсетей) включает крупные CDN: Fastly (`151.101.0.0/16`), Cloudflare (`104.16.0.0/12`), CloudFront (`13.32.0.0/11`), а `cloudfront.net` явно есть в `bin/lists/list-general.txt:26`.
- `bin/lists/ipset-exclude.txt` содержит только 11 приватных/локальных/link-local/multicast подсетей; доменов Spotify в `bin/lists/list-exclude.txt` нет.
- `SplitTunnelMode` (`src/config.rs:7-12`) склеивает `list-general.txt` и `ipset-all.txt`: `Full` включает оба, `Strict` вырезает оба.
- `build_ru_ultimate_args` (`src/strategies.rs:914-998`) не передаёт `ipset-exclude*.txt`, а `list-exclude-user.txt` попадает только в `general_https`/`general_http` и только при `auto_hostlist_enabled == true`.
- `discord_udp_block()` (`src/strategies.rs:457-468`) и 9 из 99 стратегий в `strategies/registry.json` (`zapret2:antidpi`, `zapret2:yt4k`, `zapret2:discord-light`, `zapret2:extsplit`, `zapret2:firstbyte` и ещё 4) фильтруют UDP `19294-19344,50000-65535` без `--filter-l7=discord,stun`.
- Игровые блоки в `build_flowseal_args` (`src/strategies.rs:785-821`) работают на `1024-65535` TCP/UDP с `--dpi-desync-any-protocol=1` и без `--hostlist-exclude` (например, Spotify AP может использовать `4070/tcp`).
- `bin/lists/list-auto.txt` накапливает случайные домены посторонних приложений (пример: `clientconfig.akamai.steamstatic.com`).
- `SmartHosts` (`src/smart_hosts.rs`) сейчас не имеет ручного тогла (`smart_hosts_enabled`) и списка исключений доменов; на тестовом ПК в системном `hosts` обнаружены записи Spotify как внутри секции `SmartHosts` (12 шт.), так и вне её (15 шт.) на `217.60.179.6`.

---

## Фаза 1 — Гигиена исключений, нормализация в `build_command` и `list-auto.txt`

Цель: гарантировать, что пользовательские и базовые исключения **никогда** молча не игнорируются ни встроенными стратегиями, ни стратегиями из `strategies/registry.json`, и убрать слепой UDP-захват.

### 1.1 Единая нормализация аргументов в `src/strategies.rs`

Не мутировать сохранённые аргументы в `strategies/registry.json` (он остаётся честным снимком upstream). Выполнять нормализацию в `build_command()` (после сборки встроенных аргументов или `resolve_template_args()`):

- Разбирать аргументы на глобальный префикс и блоки по `--new` / `--new=...`.
- Учитывать шаблоны `winws2` (`--template=i`, `--template=h`, `--import=i`, `--import=h`):
  - Если в стратегии есть `--template=i` / `--template=h`, добавлять недостающие `ipset-exclude`/`hostlist-exclude` (включая сгенерированный файл пресетов) в сами шаблоны `i`/`h`, не дублируя в блоки, где уже есть `--import=i` / `--import=h`.
  - Для `winws` и `winws2` без шаблонов добавлять в каждый профильный блок с `--hostlist=`, `--ipset=`, `--filter-tcp=` (кроме `discord_media` и `list-google`?) — уточнение:
    - В каждый блок с `list-general.txt` или `ipset-all.txt` (включая `quic_youtube` и `ipset_fallback` в `zapret2-ru-ultimate` и `GameMode` TCP-блок): гарантировать наличие:
      - `--hostlist-exclude=lists/list-exclude.txt`
      - `--hostlist-exclude=lists/list-exclude-user.txt`
      - `--hostlist-exclude=lists/presets-exclude-generated.txt` (если файл создан/не пуст)
      - `--ipset-exclude=lists/ipset-exclude.txt`
      - `--ipset-exclude=lists/ipset-exclude-user.txt`
      - `--ipset-exclude=lists/presets-ipset-exclude-generated.txt` (если файл создан/не пуст)
    - В `GameMode` UDP-блок (`--filter-udp={{GAME_UDP}}` + `--ipset=lists/ipset-all.txt`): гарантировать оба `ipset-exclude` и `presets-ipset-exclude-generated.txt` (доменный `--hostlist-exclude` там не применим к произвольному UDP без SNI).
- Исправить `build_ru_ultimate_args()` напрямую: добавить `list-exclude-user.txt`, `ipset-exclude.txt`, `ipset-exclude-user.txt` во все релевантные секции независимо от `auto_hostlist_enabled`.
- Исправить `discord_udp_block()` и нормализатор для всех стратегий, где есть блок `--filter-udp=...19294...`:
  - Для `winws`: добавить `--filter-l7=discord,stun` и убрать `--dpi-desync-any-protocol=1` (как уже сделано в `flowseal-v1:alt`), если `--filter-l7=` отсутствует.
  - Для `winws2`: добавить `--filter-l7=discord,stun` и заменить `--payload=all` на `--payload=discord_ip_discovery,stun` (как в `flowseal-v2:alt`), если `--filter-l7=` отсутствует.

### 1.2 Автоочистка пересечений в `bin/lists/list-auto.txt`

В `src/lists.rs` добавить функцию `prune_auto_hostlist(root, excluded_domains)`:

- Нормализовать домены в lowercase без лидирующей точки/`^`.
- Считать совпадением точное равенство (`a == b`) либо поддомен (`a.ends_with(&format!(".{b}"))`).
- Сохранять пустые строки и `#`-комментарии; писать атомарно через `.txt.tmp` + `rename`.
- Вызывать:
  - после `WriteList` для `list-exclude-user.txt`;
  - после включения/выключения любого пресета исключений (`exclude_winws`);
  - при старте `Supervisor` (если есть включённые пресеты или непустой `list-exclude-user.txt`).
- В `src/main.rs` (вкладка «Списки»): при просмотре `list-auto.txt` добавить кнопку «Очистить авто-список» (с подтверждением или в один клик с уведомлением о числе удалённых строк) и кнопку «Вычистить исключения».

### 1.3 Критерии готовности и проверки Фазы 1

- Реальный тест в `src/strategies.rs` прогоняет `build_command()` по **всем** 6 встроенным стратегиям и **всем** 99 стратегиям из `strategies/registry.json` в режимах `Full` и `GameMode` и проверяет инварианты:
  - ни один блок с `list-general.txt` или `ipset-all.txt` не теряет `list-exclude-user.txt` / `ipset-exclude-user.txt` (с учётом `--import=h`/`--import=i`);
  - ни один блок `--filter-udp` с `19294` не остаётся без `--filter-l7=discord,stun`;
  - `zapret2-ru-ultimate` содержит исключения даже при `auto_hostlist_enabled = false`.
- Реальный тест `prune_auto_hostlist()` проверяет удаление точных совпадений и поддоменов (`scdn.co` убирает `encore.scdn.co`, не трогая `notscdn.co` и `#`-комментарии).
- `git status` и `scripts/build_dist.ps1`: убедиться, что генерируемые файлы `bin/lists/presets-*-generated.txt` добавлены в `.gitignore` и не попадают в `dist/`.

---

## Фаза 2 — Режим `DomainsOnly`, пресеты исключений, контроль `SmartHosts` и канарейки в `AutoTune`

Цель: убрать главную причину побочек (`ipset-all.txt` на 33 тыс. подсетей), дать готовые раздельные исключения для `winws` и `SmartHosts`, и отсеивать стратегии, ломающие обычные сервисы.

### 2.1 Четвёртый режим `SplitTunnelMode::DomainsOnly`

Файлы: `src/config.rs`, `src/strategies.rs`, `src/main.rs`.

- Расширить `SplitTunnelMode`:
  - `Strict` — «Строгий (YouTube + Discord)»
  - `DomainsOnly` — «Только домены (без ipset-all, рекомендуется)» — **`#[default]` для новых установок**
  - `Full` — «Полный (домены + ipset-all)»
  - `GameMode` — «Игровой (Full + порты игр)»
- Миграция: существующие `configs/settings.json` с явно сохранённым `"split_tunnel_mode": "full"` (или `"strict"`, `"game_mode"`) не сбрасываются. Для новых установок (нет файла настроек) по умолчанию ставится `DomainsOnly`.
- Поведение `build_flowseal_args()`, `build_ru_ultimate_args()` и `resolve_template_args()`:
  - `DomainsOnly`: оставляет `list-general.txt`, `list-general-user.txt`, `list-google.txt`, `discord_media`, `discord_voice`; **вырезает** все блоки с `--ipset=lists/ipset-all.txt` (и `GameMode`-блоки с `{{GAME_TCP}}`/`{{GAME_UDP}}`).
  - `Strict` / `Full` / `GameMode`: прежнее поведение (плюс нормализация из Фазы 1).
- В `src/main.rs`: обновить переключатель режимов (подсказка, почему `DomainsOnly` безопаснее для программ вроде Spotify).

### 2.2 Пресеты исключений (`src/exclusions.rs`)

Новый модуль `src/exclusions.rs` (не мутирует `bin/lists/list-exclude.txt`, который обновляется из upstream).

Структуры:

- `ExclusionPresetDef`: `id`, `name`, `description`, `domains: &'static [&'static str]`, `ip_cidrs: &'static [&'static str]`, `exe_names: &'static [&'static str]`, `default_exclude_winws: bool`, `default_exclude_smart_hosts: bool`.
- `PresetOverride` (в `Settings.exclusion_presets: BTreeMap<String, PresetOverride>`): `{ exclude_winws: bool, exclude_smart_hosts: bool }`. Неизвестные ID игнорируются; для новых пресетов применяются дефолты из `ExclusionPresetDef`.

Стартовый набор пресетов:

| `id` | Название | `default_exclude_winws` | `default_exclude_smart_hosts` | Домены / программы (стартовые, проверить при реализации) |
|---|---|---|---|---|
| `spotify` | Spotify | `true` | `false` | `spotify.com`, `scdn.co`, `spotifycdn.com`, `pscdn.co`, `spotify.link`, `spoti.fi`; exe: `Spotify.exe` |
| `steam` | Steam | `false` | `false` | `steampowered.com`, `steamcommunity.com`, `steamstatic.com`, `steamcontent.com`, `steamserver.net`, `steamgames.com`, `steamusercontent.com`; exe: `steam.exe`, `steamwebhelper.exe` |
| `game_launchers` | Игровые лаунчеры | `false` | `false` | Epic Games, Battle.net, Riot, EA, Ubisoft Connect; exe: соответствующие лаунчеры |
| `ru_services` | RU-сервисы и банки | `false` | `false` | дополнения сверх `list-exclude.txt` (сверить, чтобы не дублировать лишнее) |
| `office_calls` | Работа и звонки | `false` | `false` | Zoom, Microsoft Teams (сверить актуальность блокировок перед включением) |

Генерация списков:

- `sync_preset_files(root, settings)`: атомарно записывает `bin/lists/presets-exclude-generated.txt` и `bin/lists/presets-ipset-exclude-generated.txt` на основе пресетов с `exclude_winws == true`.
- Добавить оба файла в `.gitignore` и убедиться, что `scripts/build_dist.ps1` их не упаковывает.
- Вызывать `sync_preset_files` в `Supervisor::new`, `Supervisor::update_settings` (учитывать изменение `exclusion_presets` в `Settings::engine_affecting_diff`!) и перед запуском `winws`.

### 2.3 Контроль `SmartHosts` и детектор внешних записей в `hosts`

Файлы: `src/config.rs`, `src/lists.rs`, `src/smart_hosts.rs`, `src/ipc.rs`, `src/supervisor.rs`, `src/main.rs`.

- В `Settings`: добавить `smart_hosts_enabled: bool` (`#[serde(default = "default_true")]`).
- В `src/lists.rs`: добавить редактируемый список `smarthosts-exclude-user.txt` («Исключения для SmartHosts») — работает на существующей вкладке «Списки» и через IPC `ReadList`/`WriteList`.
- В `src/smart_hosts.rs`:
  - `refresh_all(root, smart_hosts_enabled, youtube_throttle_enabled, excluded_domains)`:
    - Если `smart_hosts_enabled == false`: удалить только секцию `# >>> zapret-lite SmartHosts >>>`, не трогая `YouTubeThrottle` и пользовательские строки вне маркеров; статус: `"Отключён пользователем"`.
    - Если включён: фильтровать объединённые `(ip, domain)` из `MALW.link` / `GeoHide` через `excluded_domains` (объединение пресетов с `exclude_smart_hosts == true` + `smarthosts-exclude-user.txt`, с учётом поддоменов).
    - При смене `smart_hosts_enabled` или сохранении `smarthosts-exclude-user.txt` / `exclusion_presets` запускать фоновый `refresh_all` без перезапуска `winws`.
  - Добавить `detect_external_hosts_conflicts(hosts_text, watched_domains) -> Vec<String>`: ищет активные (не закомментированные) записи вне секций `zapret-lite SmartHosts` и `zapret-lite YouTubeThrottle`, совпадающие с доменами включённых пресетов (напр., `spotify`). Ничего **не** удаляет и **не** переписывает — только возвращает список конфликтов в `StatusPayload.external_hosts_warnings` и показывает предупреждение в UI/диагностике.
- В `src/main.rs`:
  - Во вкладке «Настройки» добавить чекбокс `SmartHosts` рядом с `YouTubeThrottle`.
  - Добавить блок «Пресеты исключений» (таблица с двумя чекбоксами на каждый пресет: «Мимо `winws`» и «Мимо `SmartHosts`»).
  - На вкладке «Главное» (плашка `SmartHosts` и предупреждения) отражать выключенное состояние и внешние конфликты `hosts`.

### 2.4 Канареечные проверки в `AutoTune` (не в `watchdog`)

Файлы: `src/probes.rs`, `src/supervisor.rs`, `src/ipc.rs`, `src/main.rs`.

- Добавить набор канареек (`CANARY_TARGETS`):
  - `Cloudflare` (`https://cp.cloudflare.com/generate_204`)
  - `Steam Store` (`https://store.steampowered.com/`)
  - `Spotify` (`https://open.spotify.com/`)
  - Один стабильный Fastly/CloudFront HTTPS-эндпоинт (проверить живым запросом при реализации).
- Семантика пробы для канарейки:
  - `transport_ok = http_status.is_some()` — любой HTTP-ответ (включая `403`/`451` от регионального геоблока Spotify) считается успехом транспорта.
  - Регрессия = только ошибка TCP/TLS/timeout/обрыв чтения.
- В `Supervisor::run_auto_tune()`:
  1. Перед перебором стратегий выполнить один baseline-замер канареек **при остановленном `winws`** (если пользователь запустил подбор — движок и так будет перезапущен на каждом кандидате). Запомнить `active_canaries`: те канарейки, у которых `transport_ok == true` без обхода.
  2. На каждом кандидате запускать `run_strategy_probe()` + пробы `active_canaries` параллельно.
  3. Записать `canary_regressions: u32` и `canaries: Vec<ProbeMetric>` в `StrategyProbeResult` (с `#[serde(default)]` для совместимости IPC).
  4. Обновить `StrategyProbeResult::rank_key()`:
     ```rust
     (
         std::cmp::Reverse(self.canary_regressions),
         self.core_score(),
         self.score,
         self.operational_count(),
         std::cmp::Reverse(self.average_ms.unwrap_or(u64::MAX)),
     )
     ```
     Если все стратегии ломают канарейку, победит стратегия с наименьшим числом регрессий.
- `watchdog` **не** использует канарейки для автоперезапуска.
- В UI таблицы результатов `AutoTune` и в `DiagnosticsReport` добавить отображение канареек (`OK`, `HTTP 403 (TLS OK)`, `Регрессия`, `Пропущена (baseline)`).

### 2.5 Критерии готовности и проверки Фазы 2

- Тесты `src/config.rs`: новый дефолт `DomainsOnly`, сохранение существующего `"full"`, сериализация/десериализация `smart_hosts_enabled` и `exclusion_presets`.
- Тесты `src/strategies.rs`: в `DomainsOnly` отсутствуют `ipset-all.txt` и `{{GAME_*}}`, но сохраняются `list-general.txt`, `list-google.txt` и Discord-блоки.
- Тесты `src/smart_hosts.rs`: фильтрация поддоменов исключениями, отключение удаляет только секцию `SmartHosts` (сохраняя `YouTubeThrottle` и пользовательские строки), детектор находит внешние записи Spotify и игнорирует внутренние маркеры и комментарии.
- Реальные тесты `src/probes.rs`: канареечные URL реально отвечают по HTTPS (проверка `http_status.is_some()`), а `pick_winner()` предпочитает кандидата с `0` регрессий даже при чуть более высокой задержке.
- Обновление `src/main.rs` поверх `b710966` (сохраняя блок обновлений и выбор канала).
- Обновление `GEMINI.md` и `graphify update .`.

---

## Фаза 3 — Фильтрация по программам (`AppSplitMode`, user-mode поверх `WinDivert.dll`)

> **Обязательный Stop-Gate:** сначала выполняется только PoC (шаг 3.1). Интеграция в демон/UI (шаги 3.2–3.4) начинается только если PoC подтвердит стабильную работу с обоими движками `winws.exe` и `winws2.exe`.

### Модель данных (ортогональна `SplitTunnelMode`)

- `AppSplitMode` в `src/config.rs`:
  - `All` — **«Все программы»** (по умолчанию; обход DPI применяется ко всему трафику)
  - `ExcludeSelected` — **«Кроме выбранных»** (blacklist: выбранные `.exe` идут напрямую мимо `winws`)
  - `OnlySelected` — **«Только выбранные»** (whitelist: обход DPI применяется только к выбранным `.exe`)
- `Settings.app_split_apps: Vec<String>` — имена или полные пути `.exe` (нормализация: trim, lowercase, без дублей).
- При `AppSplitMode::ExcludeSelected` автоматически объединять `app_split_apps` с `exe_names` всех пресетов, у которых `exclude_winws == true` (например, `Spotify.exe`).

### 3.1 PoC Stop-Gate (изолированный эксперимент до правок продакшн-кода)

Перед изменением `svc.rs` / `supervisor.rs` / `main.rs` проверить в небольшом отдельном harness-скрипте/примере (`examples/poc_app_split.rs` или временной ветке) на реальных `bin/WinDivert.dll`, `bin/WinDivert64.sys`, `bin/winws.exe` и `bin/winws2.exe`:

1. **Захват `ProcessId` без гонки:** открыть `WINDIVERT_LAYER_SOCKET` (`event == CONNECT || event == BIND || event == CLOSE`) и при старте заполнить уже открытые сокеты через `GetExtendedTcpTable` / `GetExtendedUdpTable` → таблица `5-tuple -> (pid, exe_name)`.
2. **Взаимодействие `priority` и `Impostor` с `winws.exe` и `winws2.exe`:**
   - В WinDivert меньший численный `priority` означает более высокий приоритет (напр. `-1000` перехватывает раньше `0`).
   - Проверить экспериментально: когда наш гейт на `-1000` вызывает `WinDivertSend` с `addr.Impostor = 1` (для трафика, который должен пройти **мимо** `winws`), оба движка пропускают его; когда гейт должен **пропустить трафик дальше в `winws`**, не помечает ли WinDivert/система пакет как `Impostor = 1` при `WinDivertSend` с `addr.Impostor = 0`.
   - Если WinDivert принудительно выставляет `Impostor = 1`, дополнительно проверить, как реализован `app_split` в upstream `mqclass/zapret2-gui` (как допускается в ADR-0002), прежде чем решать об отказе.
3. **Симметрия и накладные расходы:**
   - Проверить входящие/исходящие пакеты, TCP/UDP, IPv4/IPv6.
   - Убедиться, что `Spotify.exe` (при `ExcludeSelected`) действительно не получает `fake`/`multisplit`, а параллельный `curl`/браузер продолжает получать обход.
   - Проверить отсутствие утечек памяти, петель TTL=0 (`ERROR_HOST_UNREACHABLE`), и нагрузку CPU/RAM в простое и при скачивании потока.
   - Проверить чистую остановку handle при завершении процесса (`Drop` / Ctrl+C), чтобы не блокировать `WinDivert64.sys` при обновлении.

**Критерий перехода к 3.2:** все пункты выше проходят для обоих движков (`winws.exe` и `winws2.exe`), иначе останавливаемся на Фазах 1–2 и обновляем статус в `docs/adr/0002-app-split-and-exclusion-layers.md`.

### 3.2 Реализация `src/app_split.rs` (только после зелёного PoC)

- Добавить в `Cargo.toml` (`windows` 0.58) только нужные features: `Win32_NetworkManagement_IpHelper`, `Win32_Networking_WinSock`.
- Загружать `bin/WinDivert.dll` динамически (через `LoadLibraryW`/`GetProcAddress`), чтобы не ломать запуск без драйвера и не требовать статических `.lib`.
- Поток 1: `WINDIVERT_LAYER_SOCKET` обновляет `RwLock`/sharded карту `5-tuple -> bool (is_selected)` с LRU/TTL очисткой закрытых сокетов; кэш `pid -> exe_name` инвалидируется на закрытии процесса/сокета.
- Поток 2: `WINDIVERT_LAYER_NETWORK` (приоритет выше `winws`) маршрутизирует пакеты по `AppSplitMode`:
  - `All`: гейт вообще не запускается (нулевой оверхед!).
  - `ExcludeSelected`: совпавшие пакеты идут мимо `winws`.
  - `OnlySelected`: несовпавшие пакеты идут мимо `winws`.
- При `Stop`/`Shutdown`/переключении в `All`: атомарный сигнал остановки + закрытие обоих WinDivert handle до остановки `winws`.

### 3.3 IPC и интеграция в `Supervisor` / GUI

- `src/ipc.rs`:
  - Запрос `Request::ListRunningApps` → `Response::RunningApps { items: Vec<RunningAppInfo> }` (`exe_name`, `full_path`, `pid_count`).
  - В `StatusPayload`: `app_split_active: bool`, `app_split_status: String`.
- `src/supervisor.rs`:
  - Управляет жизненным циклом `AppSplitController` согласованно с `winws` (гейт запускается **до** `winws`, останавливается **после** `winws` или по единому порядку, исключающему окно без фильтра).
  - Учитывает `app_split_mode` и `app_split_apps` (и `exclusion_presets` в `ExcludeSelected`) в `engine_affecting_diff`.
  - При `Stop` / `Shutdown` / `RepairDriver` гарантированно освобождает WinDivert handle.
- `src/main.rs` (вкладка «Настройки» или новая подсекция «Программы»):
  - Переключатель 3 режимов (`Все программы` / `Кроме выбранных` / `Только выбранные`).
  - Список выбранных `.exe` (кнопка удаления, ручное добавление по имени `.exe`, чтобы можно было добавить `Spotify.exe` даже в закрытом виде) + кнопка «Выбрать из запущенных».
  - Подпись, какие `.exe` подтянуты автоматически из включённых пресетов исключений.

### 3.4 Критерии готовности и проверки Фазы 3

- Живой тест переключения режимов на реальных процессах: в `ExcludeSelected` трафик выбранного тестового процесса не попадает под `winws`, трафик второго процесса продолжает обрабатываться.
- В `OnlySelected` обрабатывается только выбранный процесс, остальной трафик идёт напрямую.
- При `All` WinDivert-гейт не открывается (проверка статуса и ресурсов).
- `scripts/verify_release.ps1` и обновление установщика: убедиться, что `zapret-lite-setup.exe` корректно завершает `zapret-lite-svc.exe` и выгружает `WinDivert`/`WinDivert14` без `os error 32`.
- Обновить `docs/adr/0002-app-split-and-exclusion-layers.md`, `GEMINI.md` и `graphify update .`.

---

## Что нельзя коммитить и включать в `dist/`

- `bin/lists/*-user.txt` (включая новый `smarthosts-exclude-user.txt`)
- `bin/lists/presets-exclude-generated.txt`
- `bin/lists/presets-ipset-exclude-generated.txt`
- `bin/lists/list-auto.txt`
- `configs/settings.json`
- `configs/smart_hosts_state.json`

# GEMINI.md — Память и актуальный контекст проекта `zapret-lite`

> Этот файл автоматически загружается Antigravity при работе в проекте [D:\Projects\AI_Projects\Zapret lite](file:///D:/Projects/AI_Projects/Zapret%20lite) и фиксирует ключевые решения, модули и инфраструктуру, настроенные в сессии 26.12.2026.

## 1. GitHub и релизный цикл

- **Репозиторий:** `TheNoise223/zapret-lite` (форк `mqclass/zapret2-gui`, remote `mqclass` указывает на `https://github.com/mqclass/zapret2-gui.git` — переименован из `upstream`, чтобы вкладка PR в T3 Code работала с `origin`).
- **Версия:** `1.9.0` (`Cargo.toml`, подготовка стабильного релиза `v1.9.0-lite` к 1 января; прошлый стабильный: `v1.8.1-lite`, предыдущая бета: `v1.9.0-beta.3-lite`; приложен статический установщик `dist/zapret-lite-setup.exe`; установщик останавливает и выгружает драйвер `WinDivert`/`WinDivert14` и пропускает побайтно идентичные файлы, чтобы не падать с `os error 32` на `WinDivert64.sys`).
- **Авторство ИИ и release notes:** в [README.md](README.md) и описаниях релизов обязательно сохранять явное примечание `AI-Assisted / Vibe-Coded Project` со ссылками на `mqclass/zapret2-gui` и `bol-van/zapret2`. **Не добавлять** в описания релизов секцию/пункты про тесты.
- **Защита репозитория (Rulesets):**
  - `Protect main branch` — запрещает удаление и `force push` в `main` (прямой пуш владельца и автоматизации разрешён).
  - `Protect release tags` — запрещает удаление и `force push` для тегов `v*`.
- **Шаблоны GitHub:** настроены в `.github/ISSUE_TEMPLATE/` (`bug_report.yml`, `feature_request.yml`, `config.yml`) и `.github/pull_request_template.md`.
- **Синхронизация с upstream:** состояние хранится в `.upstream-sync-state.json` (текущий тег: `v1.7.0` — перенесены `bin/winws2.exe`, `bin/WinDivert.dll`, 9 обновлённых + 4 новых `bin/zapret-*.lua`, `bin/lists/list-general.txt`, `bin/lists/youtube-bad-nodes.txt`).

## 2. Новые модули и архитектура

### `src/updater.rs` — проверка и автоустановка обновлений
- Поддерживает выбор канала обновлений (`Settings.update_channel: UpdateChannel` — `Stable` и `Beta`, по умолчанию `Stable`, сохраняется мгновенно без перезапуска движка):
  - `Stable` проверяет `https://api.github.com/repos/TheNoise223/zapret-lite/releases/latest`.
  - `Beta` проверяет `https://api.github.com/repos/TheNoise223/zapret-lite/releases?per_page=20` и выбирает самый свежий не-черновой релиз (включая `prerelease`) с учётом SemVer и пререлиз-суффиксов (`-beta.N`, `-rc.N`, игнорируя `-lite`).
- Поддерживает системный прокси (`HTTPS_PROXY` / `HTTP_PROXY`).
- При установке скачивает `zapret-lite-setup.exe` в `%TEMP%\zapret-lite-update-setup.exe`, проверяет размер (>512 КБ) и PE-заголовок `MZ`, отправляет `Request::Shutdown` текущей службе и запускает установщик.
- В GUI (`src/main.rs`): тихая проверка при получении первого статуса службы (учитывает сохранённый канал), общий блок обновлений с выбором канала, индикацией статуса/ошибки, ссылкой на релиз и форматированным просмотром `release_notes` (`parse_release_notes` / `render_release_notes`: заголовки, списки, код, жирный текст, цитаты и кликабельные ссылки без новых крейтов) — доступен и на вкладке «Главное», и во вкладке «Настройки».

### `src/smart_hosts.rs` — SmartHosts, YouTubeThrottle и детектор внешних конфликтов `hosts`
- **YouTubeThrottle:** включён по умолчанию (`Settings.youtube_throttle_enabled = true`), переключатель в «Настройках». Берёт список замедленных CDN-нод `googlevideo.com` из `bin/lists/youtube-bad-nodes.txt` и записывает их на `127.0.0.2` в помеченную секцию `# >>> zapret-lite YouTubeThrottle >>>` системного `hosts`.
- **SmartHosts:** управляется переключателем `Settings.smart_hosts_enabled` (по умолчанию `true`) и поддерживает исключения доменов из пресетов (`exclude_smart_hosts`) и пользовательского файла `bin/lists/smarthosts-exclude-user.txt` (редактируется на вкладке «Списки»). При отключении удаляется только секция `# >>> zapret-lite SmartHosts >>>`, без перезапуска `winws` и без затрагивания `YouTubeThrottle` и пользовательских строк. Если оба источника (`MALW.link` и `GeoHide`) не отвечают более 3 дней (`SMART_HOSTS_STALE_SECS`), секция автоматически удаляется.
- **Детектор внешних конфликтов `hosts`:** `detect_external_hosts_conflicts()` проверяет активные записи вне секций `zapret-lite`, пересекающиеся с доменами включённых пресетов исключений, и выводит предупреждение через `StatusPayload.external_hosts_warnings` (ничего не удаляет автоматически).
- **Предупреждение о системном прокси:** `detect_system_proxy_youtube_warning()` читает `HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings` (`ProxyEnable`/`ProxyServer`) через `RegGetValueW` (только когда `youtube_throttle_enabled = true`, при выключенном — нулевой оверхед) и выводит баннер через `StatusPayload.system_proxy_warning`, если системный прокси может обходить `hosts`-блокировку `YouTubeThrottle` (`127.0.0.2`).
- `scripts/build_dist.ps1` и `scripts/verify_release.ps1` включают `bin/lists/youtube-bad-nodes.txt` в базовые списки и запрещают утечку пользовательских и генерируемых (`presets-*-generated.txt`) списков в `dist/`.
- Состояние сохраняется в `configs/smart_hosts_state.json`, передаётся в GUI через `StatusPayload` (`smart_hosts_active`, `smart_hosts_status`, `youtube_throttle_status`, `external_hosts_warnings`).

### `src/exclusions.rs`, `src/strategies.rs`, `src/lists.rs` и `src/probes.rs` — защита от побочек (Фазы 1–2)
- **Нормализация аргументов (`normalize_engine_args` в `build_command`):** гарантирует для всех 6 встроенных и 99 реестровых стратегий наличие `--hostlist-exclude` и `--ipset-exclude` (включая `presets-*-generated.txt` и шаблоны `winws2` `--template=i`/`--template=h` без дублирования), а также жёсткий `--filter-l7=discord,stun` на всех Discord UDP-блоках (`19294`) без слепого `--dpi-desync-any-protocol=1`/`--payload=all`.
- **Режим фильтрации (`SplitTunnelMode`):** 4 режима — `Strict`, `DomainsOnly` (`#[default]` для новых установок, вырезает `ipset-all.txt` и игровые порты, сохраняя доменные списки и Discord), `Full` и `GameMode`. Существующие `settings.json` с сохранённым `full` не сбрасываются.
- **Пресеты исключений (`src/exclusions.rs`):** `spotify` (по умолчанию `exclude_winws = true`, `exclude_smart_hosts = false`), `steam`, `game_launchers`, `ru_services`, `office_calls`. Синхронизируются атомарно в `bin/lists/presets-exclude-generated.txt` и `bin/lists/presets-ipset-exclude-generated.txt` (оба в `.gitignore`).
- **Гигиена авто-списка (`src/lists.rs`):** `prune_auto_hostlist()` и `clear_auto_hostlist()` очищают `bin/lists/list-auto.txt` от доменов/поддоменов из исключений при сохранении `list-exclude-user.txt`, переключении пресетов, старте службы и по кнопкам в «Списках» (`Request::PruneAutoList` / `Request::ClearAutoList`).
- **Канареечные проверки в `AutoTune` (`src/probes.rs`):** baseline-замер `Cloudflare`, `Steam Store`, `Spotify`, `Fastly` при остановленном движке, параллельный прогон активных канареек на каждом кандидате (`http_status.is_some()` = транспорт OK) и приоритет минимального числа `canary_regressions` в `StrategyProbeResult::rank_key()`. `watchdog` канарейки не использует.

### `src/app_split.rs` — user-mode фильтрация по программам (`AppSplitMode`, Фаза 3)
- **Модель данных (`Settings.app_split_mode`, `Settings.app_split_apps`):** ортогональна `SplitTunnelMode`. Три режима: `All` (по умолчанию; WinDivert-гейт не открывается, нулевой оверхед), `ExcludeSelected` (выбранные `.exe` + `exe_names` включённых пресетов исключений идут напрямую мимо `winws`), `OnlySelected` (обход применяется только к выбранным `.exe`).
- **Механизм (Dual-Priority Gate поверх `bin/WinDivert.dll`):** динамическая загрузка `WinDivert.dll` и `iphlpapi.dll`; отслеживание сокетов через `GetExtendedTcpTable`/`GetExtendedUdpTable` + `WINDIVERT_LAYER_SOCKET` + `WINDIVERT_LAYER_FLOW` (с защитой от перезаписи `PID > 4` системным `PID <= 4`); перехват только портов активной стратегии на `priority = +1000`, отвод мимо `winws`/`winws2` (`priority = 0`) через `WINDIVERT_FLAG_SEND_ONLY` на `priority = -1000` без хака `Impostor` и декремента TTL.
- **IPC и GUI:** `Request::ListRunningApps` → `Response::RunningApps`, поля `StatusPayload.app_split_active` / `app_split_status`, карточка «Фильтрация по программам» на вкладке «Настройки» (ручной ввод `.exe` и выбор из запущенных процессов). Жизненный цикл привязан к `Supervisor::start()` (старт гейта до `winws`) и `Supervisor::stop()` (гарантированное освобождение handle до `RepairDriver`/`Shutdown`).

### `src/ui_text.rs`, `src/config.rs` (`UiMode`) и адаптация интерфейса для новичков (`v1.9.0`)
- **Два режима интерфейса (`Settings.ui_mode: UiMode`):**
  - `Simple` (`Простой`) — по умолчанию для **новых** установок (`Settings::default()`).
  - `Advanced` (`Расширенный`) — по умолчанию для **существующих** `settings.json` без поля `ui_mode` (через `default_legacy_ui_mode()`), чтобы обновление не прятало привычные инструменты.
  - Переключатель `Простой` / `Расширенный` в верхней панели работает мгновенно (`engine_affecting_diff()` не включает `ui_mode`). При переходе в `Simple` со скрытых вкладок автоматически открывается `Главное` и отключается опрос логов.
- **Простой режим:** только 2 вкладки (`Главное` и `Настройки`). На `Главное` — крупная карточка статуса (`Включить`/`Выключить`, `Подобрать автоматически`, `Проверить сайты`, `Перезапустить`), понятные предупреждения (кнопка `Исправить` прямо в плашке, технические детали под `Подробнее`), упрощённая проверка 3 сервисов (`YouTube (видео)` с учётом `googlevideo`, `Discord (чат и звонки)`, `Telegram`) и компактные обновления без выбора канала `Beta`. В `Настройках` — автосохранение переключателей, понятные описания пресетов исключений и кнопка `Скопировать отчёт для помощи`.
- **Общий раздел «Особые настройки»** (`render_special_settings_card` в обоих режимах, свёрнут по умолчанию, если ничего из него не включено): `Музыка из Spotify в статусе Discord` и `Автоматическое запоминание проблемных сайтов` (`auto_hostlist_enabled`), каждая с описанием, в каких случаях нужна. `Фильтрация по программам` (`AppSplitMode`) оставлена отдельной карточкой в расширенном режиме.
- **Чистка формулировок:** `render_lists` показывает человекочитаемые `ListMeta.label` (путь файла в тултипе); `render_logs` получил пустое состояние и `Скопировать для поддержки`; `src/bin/svc.rs` и `src/supervisor.rs` используют дружелюбные подсказки трея и уведомления (`ProbeStatus::simple_label()`).
- **`src/ui_text.rs`:** чистые функции (`human_youtube_status`, `human_smart_hosts_status`, `human_warning_lines`, `human_toast`, `build_support_report`), покрытые юнит-тестами в `cargo test --lib` (так как бинарные тесты `zapret-lite` требуют UAC из-за `app.manifest`).

### `src/main.rs` и `src/config.rs` — расширенный режим, вкладка «Главное» и конструктор макета
- Вкладка «Обзор» переименована в **«Главное»**.
- Все карточки `Self::card` растягиваются на 100% ширины окна (`min_width` + `max_width` с учётом `ScrollStyle::solid()` и фиксации `content_w` в `CentralPanel`, чтобы скроллбар никогда не перекрывал кнопки и рамки).
- На вкладке «Стратегии» поле поиска вынесено на отдельную строку на всю ширину карточки; на вкладке «Списки» правая панель привязана к точной оставшейся ширине; длинные сообщения диагностики в `draw_probe_row`, телеметрии и мини-логах переносятся (`.wrap()`).
- **Конструктор вкладки «Главное»** (`Settings.home_layout: Vec<HomeBlockConfig>`):
  - Открывается кнопкой **«Настроить»** в правом верхнем углу вкладки «Главное» (отдельная панель сверху).
  - 6 настраиваемых блоков (`HomeBlockId`): `Status`, `QuickStrategy`, `Probes`, `Updates`, `Telemetry`, `MiniLogs` (`Updates` включён по умолчанию в компактном режиме и автоматически добавляется в сохранённые старые макеты).
  - Для каждого блока настраиваются: видимость, порядок (`↑`/`↓`), режим (**Компактный** / **Подробный**) + кнопка «Сбросить по умолчанию». Изменения сохраняются в `configs/settings.json` мгновенно без перезапуска движка.
- **Визуальная иерархия:** критичные предупреждения (нет UAC, неактивный WinDivert, ошибка службы) выносятся красной плашкой сверху; статус защиты — крупный hero-блок; активные модули (`Стратегия`, `Режим`, `YouTubeThrottle`, `SmartHosts`) — ровная 2×2 сетка статус-плашек по 50% ширины с `.truncate()` и тултипами; техническая телеметрия — приглушённо.
- **Проверка доступности:** таблица сразу показывает скелет всех 8 хостов (`YouTube`, `YouTube GGC (googlevideo)`, `Discord Gateway`, `Discord Voice`, `Telegram Web`, `Cloudflare`, `MALW.link`, `GeoHide`; `X (Twitter)` убран из проверок и автоподбора) с заглушками `Ожидание` / `Проверка...` до завершения пробы. `probe_googlevideo_cdn()` опрашивает `https://redirector.googlevideo.com/report_mapping` (читает только первые 512 байт), показывая активный GGC-кластер и IP выхода.

## 3. Тестирование и автоматизация

- **E2E-проверка релиза:** `scripts/verify_release.ps1` — прогоняет `cargo test --lib` (38 тестов, включая проверку инвариантов всех 105 стратегий, `UiMode`, `src/ui_text.rs`, `AppSplitController`, реальные запросы к GitHub API, Cloudflare и канареечным HTTPS-целям), `cargo build --release`, валидацию движков/Lua/реестра/списков, сборку и чистоту `dist/zapret-lite-setup.exe`, живой IPC-статус службы и реальные HTTPS-пробы.
- **Автоматизация Antigravity:** `Zapret-Lite Upstream Sync` (`CRON_TZ=Asia/Vladivostok 0 17 * * 1`, понедельник 17:00) — проверяет новые релизы `mqclass/zapret2-gui`, портирует релевантное, гоняет `verify_release.ps1` (до 2 авто-фиксов; при провале — Draft PR), делает скриншоты новых UI-элементов в `docs/screenshots/<tag>/`, публикует релиз `v<tag>-lite` и обновляет рабочую службу на ПК.
- **Сетевое окружение ПК:** автозапуск `ProxiFyre` (`ProxiFyreService` переведён в `Manual`, `ProxiFyreUI` убран из автозагрузки) отключён 27.12.2026 из-за конфликта его NDIS-фильтра с входящим ре-инжектом `winws.exe`.

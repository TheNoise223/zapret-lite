# GEMINI.md — Память и актуальный контекст проекта `zapret-lite`

> Этот файл автоматически загружается Antigravity при работе в проекте [D:\Projects\AI_Projects\Zapret lite](file:///D:/Projects/AI_Projects/Zapret%20lite) и фиксирует ключевые решения, модули и инфраструктуру, настроенные в сессии 26.12.2026.

## 1. GitHub и релизный цикл

- **Репозиторий:** `TheNoise223/zapret-lite` (форк `mqclass/zapret2-gui`, `upstream` указывает на `https://github.com/mqclass/zapret2-gui.git`).
- **Версия:** `1.8.1` (`Cargo.toml`), текущий релиз: `v1.8.1-lite` (приложен статический установщик `dist/zapret-lite-setup.exe`; установщик останавливает и выгружает драйвер `WinDivert`/`WinDivert14` и пропускает побайтно идентичные файлы, чтобы не падать с `os error 32` на `WinDivert64.sys`).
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
- В GUI (`src/main.rs`): тихая проверка при получении первого статуса службы (учитывает сохранённый канал), общий блок обновлений с выбором канала, индикацией статуса/ошибки, ссылкой на релиз и предпросмотром `release_notes` — доступен и на вкладке «Главное», и во вкладке «Настройки».

### `src/smart_hosts.rs` — SmartHosts (авто) и YouTubeThrottle
- **YouTubeThrottle:** включён по умолчанию (`Settings.youtube_throttle_enabled = true`), переключатель в «Настройках». Берёт список замедленных CDN-нод `googlevideo.com` из `bin/lists/youtube-bad-nodes.txt` и записывает их на `127.0.0.2` в помеченную секцию `# >>> zapret-lite YouTubeThrottle >>>` системного `hosts`.
- **SmartHosts:** работает **только в авто-режиме** (без ручного тогла, с индикацией статуса в UI). Параллельно опрашивает `MALW.link` и `GeoHide` (таймаут 5 с), объединяет валидные записи в помеченную секцию `# >>> zapret-lite SmartHosts >>>` (делает одноразовый бэкап `hosts.zapret-lite.bak`, личные записи пользователя не трогает). Если оба источника не отвечают более 3 дней (`SMART_HOSTS_STALE_SECS`), секция автоматически удаляется.
- `scripts/build_dist.ps1` и `scripts/verify_release.ps1` включают `bin/lists/youtube-bad-nodes.txt` в базовые списки дистрибутива (`$baseLists`).
- Состояние сохраняется в `configs/smart_hosts_state.json`, передаётся в GUI через `StatusPayload` (`smart_hosts_active`, `smart_hosts_status`, `youtube_throttle_status`).

### `src/main.rs` и `src/config.rs` — вкладка «Главное» и конструктор макета
- Вкладка «Обзор» переименована в **«Главное»**.
- Все карточки `Self::card` растягиваются на 100% ширины окна (`min_width` + `max_width` с учётом `ScrollStyle::solid()` и фиксации `content_w` в `CentralPanel`, чтобы скроллбар никогда не перекрывал кнопки и рамки).
- На вкладке «Стратегии» поле поиска вынесено на отдельную строку на всю ширину карточки; на вкладке «Списки» правая панель привязана к точной оставшейся ширине; длинные сообщения диагностики в `draw_probe_row`, телеметрии и мини-логах переносятся (`.wrap()`).
- **Конструктор вкладки «Главное»** (`Settings.home_layout: Vec<HomeBlockConfig>`):
  - Открывается кнопкой **«Настроить»** в правом верхнем углу вкладки «Главное» (отдельная панель сверху).
  - 6 настраиваемых блоков (`HomeBlockId`): `Status`, `QuickStrategy`, `Probes`, `Updates`, `Telemetry`, `MiniLogs` (`Updates` включён по умолчанию в компактном режиме и автоматически добавляется в сохранённые старые макеты).
  - Для каждого блока настраиваются: видимость, порядок (`↑`/`↓`), режим (**Компактный** / **Подробный**) + кнопка «Сбросить по умолчанию». Изменения сохраняются в `configs/settings.json` мгновенно без перезапуска движка.
- **Визуальная иерархия:** критичные предупреждения (нет UAC, неактивный WinDivert, ошибка службы) выносятся красной плашкой сверху; статус защиты — крупный hero-блок; активные модули (`Стратегия`, `Режим`, `YouTubeThrottle`, `SmartHosts`) — ровная 2×2 сетка статус-плашек по 50% ширины с `.truncate()` и тултипами; техническая телеметрия — приглушённо.
- **Проверка доступности:** таблица сразу показывает скелет всех 8 хостов (`YouTube`, `Discord Gateway`, `Discord Voice`, `Telegram Web`, `X`, `Cloudflare`, `MALW.link`, `GeoHide`) с заглушками `Ожидание` / `Проверка...` до завершения пробы.

## 3. Тестирование и автоматизация

- **E2E-проверка релиза:** `scripts/verify_release.ps1` — прогоняет `cargo test --lib` (18 тестов, включая реальные запросы к GitHub API и Cloudflare), `cargo build --release`, валидацию движков/Lua/реестра/списков, сборку и чистоту `dist/zapret-lite-setup.exe`, живой IPC-статус службы и реальные HTTPS-пробы.
- **Автоматизация Antigravity:** `Zapret-Lite Upstream Sync` (`CRON_TZ=Asia/Vladivostok 0 17 * * 1`, понедельник 17:00) — проверяет новые релизы `mqclass/zapret2-gui`, портирует релевантное, гоняет `verify_release.ps1` (до 2 авто-фиксов; при провале — Draft PR), делает скриншоты новых UI-элементов в `docs/screenshots/<tag>/`, публикует релиз `v<tag>-lite` и обновляет рабочую службу на ПК.
- **Сетевое окружение ПК:** для работы плагина `gh` в Antigravity используется `ProxiFyre` (автостарт `ProxiFyreService` и `ProxiFyreUI.exe` настроен).

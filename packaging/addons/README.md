# Особые настройки и дополнения (`packaging/addons/`)

`catalog.json` — единый источник истины для:
- нативного Win32-диалога установщика (`packaging/setup/build.rs` читает каталог на этапе компиляции);
- скрипта сборки опциональных архивов `scripts/build_addons.ps1`;
- манифеста `dist/zapret-lite-addons-manifest.json`, публикуемого в каждом GitHub Release (`v<tag>-lite`).

## Типы записей

1. **`config_toggle`** — лёгкая настройка, уже встроенная в базовый бинарник (нулевой вес и оверхед при выключении).
   - Чтобы добавить новую: добавьте поле в `Settings` (`src/config.rs`) и одну запись в `catalog.json` с `setting_key`.
   - Установщик автоматически покажет чекбокс и запишет выбранное значение в `configs/settings.json` при первичной установке (не затирая остальные поля).

2. **`binary_addon`** — опциональный тяжёлый модуль с дополнительными зависимостями.
   - Публикуется отдельным архивом `zapret-lite-addon-<id>.tar.gz` и описывается в `zapret-lite-addons-manifest.json` (`size_bytes`, `sha256`).
   - Предпочтительный режим для **новых** дополнений: `install_mode: "sidecar"` (отдельный бинарник в `addons/<id>/`, распаковывается в `bin/addons/<id>/`), чтобы не множить комбинации Cargo-фич на ядре (`2^N`).
   - `spotify-rpc` использует `install_mode: "replace_core"` для совместимости с существующим модулем.

## Артефакты в GitHub Release

- `zapret-lite-setup.exe` — чистая базовая установка (без опциональных `binary_addon`).
- `zapret-lite-addons-manifest.json` — тег релиза и SHA-256 всех `binary_addon`.
- `zapret-lite-addon-*.tar.gz` — архивы опциональных модулей.

На ПК пользователя список установленных `binary_addon` хранится в `configs/addons_installed.json` (не затирается при обновлении). При запуске `zapret-lite-setup.exe --update` установщик пропускает диалог, сохраняет `configs/settings.json` и автоматически обновляет установленные дополнения с проверкой SHA-256.

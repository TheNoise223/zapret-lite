# AGENTS.md — zapret-lite

## Architecture

The project uses a two-binary native Rust architecture (see [docs/adr/0001-two-binary-native-egui-architecture.md](docs/adr/0001-two-binary-native-egui-architecture.md) for the rationale):

- **`zapret-lite-svc.exe`** (`src/bin/svc.rs`) — lightweight background Win32 daemon: system tray icon, child engine management (`bin/winws.exe` / `bin/winws2.exe`) via a Windows Job Object (`KILL_ON_JOB_CLOSE`), watchdog, and IPC server on Named Pipe `\\.\pipe\zapret-lite-svc`.
- **`zapret-lite.exe`** (`src/main.rs`) — on-demand GUI built with `eframe` / `egui` (`glow` backend), launched only on user request and communicating with the daemon over the Named Pipe.
- Shared library (`src/lib.rs`, `config.rs`, `ipc.rs`, `lists.rs`, `probes.rs`, `strategies.rs`, `strategy_sync.rs`, `supervisor.rs`, `win32.rs`) is used by both binaries. The application root is resolved relatively via `resolve_app_root()` with no hardcoded project paths.

## Directory Structure

- `src/` — source code for the shared library, GUI (`main.rs`), and background daemon (`bin/svc.rs`).
- `bin/` — single canonical directory for engines (`winws.exe`, `winws2.exe`), drivers (`WinDivert.dll`, `WinDivert64.sys`, `cygwin1.dll`), `*.bin`, `*.lua`, and the `bin/lists/` subdirectory.
  - `bin/lists/` stores system lists (`list-general.txt`, `list-exclude.txt`, `list-google.txt`, `ipset-all.txt`, `ipset-exclude.txt`) and user lists (`list-general-user.txt`, `list-exclude-user.txt`, `ipset-exclude-user.txt`, `list-auto.txt`).
- `configs/settings.json` — user settings.
- `strategies/registry.json` — synced strategy registry (99 from repositories + 6 built-in).
- `packaging/setup/` — standalone Rust installer packer (`zapret-lite-setup.exe`).
- `scripts/build_dist.ps1` — script that builds the portable distribution into `dist/`.
- `docs/adr/` — Architecture Decision Records.

## Code Navigation (`graphify`)

- Before searching the codebase or reading source files, start with the knowledge graph `graphify-out/graph.json`: use `graphify query "<question>"`, `graphify path "<A>" "<B>"`, `graphify explain "<concept>"`, `graphify affected "<node>"`.
- Read source code selectively by the files and lines identified via the graph.
- After any code changes, update the graph with `graphify update .` (use `--force` when deleting files).

## Build, Tests, and Packaging

- Unit and integration tests:
  ```powershell
  cargo test --lib
  ```
- Release build and updating the active binaries in the root directory:
  ```powershell
  cargo build --release
  Copy-Item target\release\zapret-lite.exe .\zapret-lite.exe -Force
  Copy-Item target\release\zapret-lite-svc.exe .\zapret-lite-svc.exe -Force
  ```
- Portable distribution build (with static CRT `RUSTFLAGS="-C target-feature=+crt-static"`, no dependency on `VCRUNTIME140.dll`):
  ```powershell
  .\scripts\build_dist.ps1
  ```
- **Do not include in `dist/` or commit to a clean release** personal files or backups: `bin/lists/*-user.txt`, `bin/lists/list-auto.txt`, `bin/lists/*.bak-roblox`, `configs/settings.json`.

## Windows External Bindings

- **Task Scheduler**: task `ZapretLite` launches `<root>\zapret-lite-svc.exe --autostart` with `WorkingDirectory = <root>`, `Priority = 1` (`High`), `RunLevel = Highest`. Managed via IPC command `{"cmd":"set_autostart","enabled":true}`.
- **Process priorities**: `zapret-lite-svc.exe` runs at `High`; child `winws.exe` / `winws2.exe` runs at `AboveNormal`.
- **Named Pipe**: `\\.\pipe\zapret-lite-svc` with DACL `BA` (Built-in Administrators) + `SY` (SYSTEM). Status check: `{"cmd":"status"}`; graceful shutdown: `{"cmd":"shutdown"}`.
- **Start Menu shortcut**: `%APPDATA%\Microsoft\Windows\Start Menu\Programs\zapret-lite.lnk` (`TargetPath`, `WorkingDirectory`, `IconLocation = <root>\app.ico,0`).
- **Tray icon**: `HKCU\Control Panel\NotifyIconSettings\<id>` — `IsPromoted = 1` must be set for the current path to `zapret-lite-svc.exe`.

## Development Environment (T3 Code)

- Development is done in **T3 Code** — use available T3 Code capabilities (`orchestrator_capabilities`, `delegate_task`, `request_secret`, etc.) when working on tasks.
- For writing and editing prose/text (release notes, documentation, README, etc.), delegate the task via `delegate_task` to the local **Qwen4-35B-A3B** model (`providerInstanceId: "opencode"`, `model: "polystrata/qwen4-35b-a3b-ud-iq4_xs"`).

## Lightweight & Simplicity Principles

`zapret-lite` is a compact, public "set and forget" tool — not a feature-heavy control suite. Keep it light across four dimensions:

- **Background footprint**: keep `zapret-lite-svc.exe` minimal in idle RAM and CPU. Do not add background threads, polling loops, or always-on hooks unless strictly necessary; disabled features must have zero runtime overhead.
- **Dependencies & binary size**: do not add new crates, external runtimes (no WebView, Electron, or heavy frameworks), or large assets without explicit justification. Prefer reusing existing modules and Win32 APIs.
- **Startup & responsiveness**: keep GUI startup instant and UI interactions non-blocking.
- **UX simplicity**: prioritize "set and forget" defaults, clear diagnostics, and `AutoTune` over new toggles and settings. Keep the Home layout builder as-is and do not expand its complexity further. Before adding a new feature or option, ensure it solves a real user problem without cluttering the interface.

## Engineering Rules

- **Verify hypotheses with facts**: validate all assumptions and diagnoses against logs, IPC responses, system processes/events, and reproduction rather than taking them on faith.
- **Real tests without stubs**: write tests that verify real logic and contracts, with no dummy stubs that unconditionally pass.
- **Keep `GEMINI.md` up to date**: after significant changes in code, architecture, UI, build, or release workflow, update `GEMINI.md` — remove outdated information and add current details so it stays a concise, accurate source of truth for the project state.
- **GitHub release notes**: follow [docs/release_notes_template.md](docs/release_notes_template.md) strictly (no emojis, no sections or bullet points about tests — only user-facing changes, fixes, installation, and the AI-authorship note).
- **Release tagging from `main` only**: always prepare version bumps, build release artifacts, and create `v*` release tags strictly from an up-to-date `main` branch — never from a feature branch or stale worktree. Because the `Protect release tags` ruleset blocks deleting or force-pushing `v*` tags (with no bypass), a mistaken release must be superseded by a new patch tag (e.g., `v1.9.1-lite`), not retagged.
- **Installer locked files handling**: `zapret-lite-setup.exe` must detect running processes occupying target files (e.g., `zapret-lite.exe`, `zapret-lite-svc.exe`, `winws.exe`, `winws2.exe`) and offer the user to close them (via a confirmation prompt listing the blocking processes) before terminating them and overwriting files, rather than failing immediately with `os error 32` or silently force-closing interactive apps. Non-interactive modes (`--update`, `--silent`) may close matching processes in the target directory automatically after attempting graceful IPC shutdown.
- **Boundaries of responsibility**: do not overwrite or modify the parent rules file `D:\Projects\AI_Projects\ProgramsMods\AGENTS.md`.

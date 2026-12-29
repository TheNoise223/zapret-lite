# zapret-lite

[Русский](README.md) | **English**

> [!NOTE]
> **AI-Assisted / Vibe-Coded Project.** This fork is actively developed with the help of AI assistants. If you avoid AI-written code, use the original [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) or [bol-van/zapret2](https://github.com/bol-van/zapret2) instead.

`zapret-lite` (current version — **1.9.0-beta.3**) is a lightweight Rust fork of [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) for DPI bypass on Windows. It is powered by the [bol-van/zapret](https://github.com/bol-van/zapret) / [bol-van/zapret2](https://github.com/bol-van/zapret2) engines.

## Philosophy: "Set and Forget"

- **Configure once, run quietly.** A compact, lightweight Windows tool that, after the initial setup, lives unobtrusively in the tray.
- **Minimal idle footprint.** `zapret-lite-svc.exe` runs quietly in the background: no WebView/Electron/browser runtimes, no extra polling threads, no always-on hooks. Disabled features have zero runtime overhead.
- **On-demand GUI.** `zapret-lite.exe` is a native Rust UI (`eframe` / `egui`, `glow`) opened only when needed. Simple mode («Простой» / Simple): one-click start/stop, fast `AutoTune`, and health checks. Advanced mode («Расширенный» / Advanced): full control over settings.
- **Safe defaults.** `DomainsOnly` filtering is on out of the box; built-in exclusion presets (Spotify, Steam, game launchers, Russian services and banks, work/calls) keep the bypass from breaking unrelated apps. `AutoTune` uses canary checks to reject strategies that break normal HTTPS services. `list-auto.txt` is cleaned up automatically.
- **No bloat.** Optional heavy integrations (such as `Spotify RPC`) are excluded from the base build and offered as optional add-ons in the installer.

## Architecture

Two native Rust binaries, no heavy runtimes; the release installer uses a static CRT:

- **`zapret-lite-svc.exe`** — lightweight Win32 background daemon: tray icon, manages `bin/winws.exe` / `bin/winws2.exe` via a Windows Job Object (`KILL_ON_JOB_CLOSE`), watchdog, and IPC over the Named Pipe `\\.\pipe\zapret-lite-svc`.
- **`zapret-lite.exe`** — on-demand `eframe` / `egui` (`glow`) GUI with Simple and Advanced modes, Light/Dark/System themes, and a Russian/English interface language switcher.

## Key Features

- **105 strategies** — 6 built-in + 99 synced into `strategies/registry.json` from Flowseal (v1/v2), kinlay0, and zapret2 Lua scripts, plus a fast `AutoTune` with canary regression checks.
- **Layered protection against side effects** — 4 filtering modes (`Strict`, `DomainsOnly` (default), `Full`, `GameMode`), exclusion presets, automatic `list-auto.txt` hygiene, and optional per-app filtering (`AppSplitMode`: All / Exclude selected / Only selected via a WinDivert dual-priority gate; zero overhead when set to All).
- **`YouTubeThrottle`** (optional, on by default) — blocks known throttled `googlevideo.com` CDN nodes via a managed `hosts` section.
- **`SmartHosts`** (optional, on by default) — syncs external routing lists (`MALW.link`, GeoHide fallback) into a managed `hosts` section with exclusions and 3-day stale auto-disable; warns on external `hosts` conflicts and system proxy bypasses.
- **Built-in updater** with `Stable` / `Beta` channels and formatted release notes.
- **Optional add-ons catalog** (`packaging/addons/catalog.json`): the installer dialog lets you toggle `YouTubeThrottle` and `SmartHosts`, and optionally install the `Spotify RPC` binary add-on (excluded from the default build).

## Installation

Download `zapret-lite-setup.exe` from [Releases](https://github.com/TheNoise223/zapret-lite/releases) and run it. The installer handles locked files and the WinDivert driver cleanly, and lets you choose optional add-ons during setup.

## Bug Reports

- [Bug report template](https://github.com/TheNoise223/zapret-lite/issues/new?template=bug_report.yml)
- [Developer on Telegram](https://t.me/The_Noise223)

## Build from Source

```powershell
cargo test --lib
cargo build --release
.\scripts\build_dist.ps1
```

To build with the optional `Spotify RPC` add-on, pass `--features spotify-rpc`.

## License and Acknowledgments

- `zapret-lite` is released under the [MIT License](LICENSE).
- Full third-party notices: [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
- Engines & Lua scripts: [bol-van/zapret](https://github.com/bol-van/zapret) / [bol-van/zapret2](https://github.com/bol-van/zapret2) (MIT).
- Original GUI fork: [mqclass/zapret2-gui](https://github.com/mqclass/zapret2-gui) (MIT).
- Strategy definitions & lists: [Flowseal/zapret-discord-youtube](https://github.com/Flowseal/zapret-discord-youtube) (MIT), [kinlay0/zapret2-discord-youtube-strats](https://github.com/kinlay0/zapret2-discord-youtube-strats) (MIT).
- Bundled driver/runtime binaries (unmodified): [WinDivert](https://github.com/basil00/WinDivert) (LGPLv3 or GPLv2), Cygwin runtime [`cygwin1.dll`](https://cygwin.com/licensing.html) (LGPLv3+ with Cygwin Linking Exception).
- External SmartHosts source: [ImMALWARE/dns.malw.link](https://github.com/ImMALWARE/dns.malw.link) (MIT).
- Rust crates: permissive licenses (MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode-3.0 / etc.), summarized in `THIRD_PARTY_NOTICES.md`.
- Seven-time tester: [Телескопище](https://t.me/TelescopeMustD1eSafeplace).

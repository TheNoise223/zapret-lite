# Third-Party Notices and Licenses

`zapret-lite` itself is licensed under the **MIT License** (see [LICENSE](LICENSE)).
This repository and its release distributions also include or rely on third-party projects, binaries, strategy definitions, and open-source Rust crates under their own respective licenses.

---

## 1. Upstream Projects & Bundled Binaries

### `bol-van/zapret` & `bol-van/zapret2`
- **Included components:** `bin/winws.exe`, `bin/winws2.exe`, `bin/zapret-*.lua` and accompanying Lua scripts/payload blobs.
- **License:** MIT License
- **Copyright:** Copyright (c) 2016–2026 bol-van
- **Source:** https://github.com/bol-van/zapret · https://github.com/bol-van/zapret2
- **Note:** Bundled as pre-built binaries/scripts without modification to the upstream engine source code.

### `mqclass/zapret2-gui`
- **Relationship:** Original GUI project from which `zapret-lite` is forked; periodic upstream syncs bring updated engine binaries, Lua scripts, and lists.
- **License:** MIT License
- **Copyright:** Copyright (c) 2026 zapret2-gui Contributors
- **Source:** https://github.com/mqclass/zapret2-gui

### `Flowseal/zapret-discord-youtube`
- **Included components:** Strategy definitions (`flowseal_v1`, `flowseal_v2` in `strategies/registry.json`), base domain/IP lists (`bin/lists/`), and payload blobs (`bin/*.bin`).
- **License:** MIT License
- **Copyright:** Copyright (c) 2024–2026 Flowseal (and Copyright (c) 2016–2026 bol-van)
- **Source:** https://github.com/Flowseal/zapret-discord-youtube

### `kinlay0/zapret2-discord-youtube-strats`
- **Included components:** Strategy definitions (`kinlay0` in `strategies/registry.json`).
- **License:** MIT License
- **Copyright:** Copyright (c) 2026 kinlay0
- **Source:** https://github.com/kinlay0/zapret2-discord-youtube-strats

---

## 2. Copyleft Runtime / Driver Binaries (Included Unmodified)

### `WinDivert` (`basil00/WinDivert`)
- **Included components:** `bin/WinDivert.dll`, `bin/WinDivert64.sys`
- **License:** Dual-licensed under your choice of:
  1. **GNU Lesser General Public License (LGPL) Version 3** (or any later version), OR
  2. **GNU General Public License (GPL) Version 2** (or any later version).
- **Source & Full License Text:** https://github.com/basil00/WinDivert · https://github.com/basil00/WinDivert/blob/master/LICENSE
- **Note:** Official binary distributions are included as-is, without modification. `zapret-lite` loads `WinDivert.dll` dynamically at runtime (only when `AppSplitMode` is set to `ExcludeSelected` or `OnlySelected`).

### `Cygwin` Runtime (`cygwin1.dll`)
- **Included components:** `bin/cygwin1.dll` (runtime dependency of `winws.exe` / `winws2.exe`).
- **License:** **GNU Lesser General Public License (LGPL) Version 3 or later**, with the **Cygwin™ Linking Exception** (permitting independent modules to link without complying with LGPLv3 Section 4).
- **Source & Full License Text:** https://cygwin.com/licensing.html · https://cygwin.com/git.html
- **Note:** Distributed unmodified as required to run `winws.exe` / `winws2.exe`.

---

## 3. External Data Sources (Fetched at Runtime)

### `ImMALWARE/dns.malw.link` (SmartHosts source)
- **Usage:** Fetched dynamically at runtime when SmartHosts is enabled (not bundled statically into the installer).
- **License:** MIT License
- **Source:** https://github.com/ImMALWARE/dns.malw.link

### `GeoHide` (SmartHosts fallback source)
- **Usage:** Optional fallback hosts list (`https://dns.geohide.ru:8443/hosts`) fetched at runtime when SmartHosts is enabled (not bundled statically into the installer).

---

## 4. Rust Crate Dependencies

`zapret-lite` and `zapret-lite-setup` are compiled with open-source Rust crates from crates.io under permissive licenses (`cargo tree --edges normal --format '{p} [{l}]'`). The license families in the current dependency tree are:

- **MIT OR Apache-2.0** (e.g., `eframe`, `egui`, `serde`, `serde_json`, `ureq`, `windows`, `image`, `rustls`, `flate2`, `parking_lot`, `url`, `idna`, `arboard`, `webbrowser`)
- **Apache-2.0** (e.g., `winit`, `glutin`, `ab_glyph`, `owned_ttf_parser`)
- **MIT** (e.g., `glutin-winit`, `memoffset`, `tracing`, `simd-adler32`, `zmij`)
- **ISC / Apache-2.0 AND ISC** (e.g., `libloading`, `ring`, `rustls-webpki`, `untrusted`)
- **BSD-2-Clause / BSD-3-Clause** (e.g., `subtle`, `moxcms`, `pxfm`, `zerocopy`)
- **Zlib / 0BSD / Unlicense / BSL-1.0** (e.g., `bytemuck`, `glow`, `adler2`, `memchr`, `byteorder-lite`, `clipboard-win`, `error-code`)
- **Unicode-3.0** (e.g., `icu_*`, `litemap`, `tinystr`, `yoke`, `zerovec`, `unicode-ident`)
- **CDLA-Permissive-2.0** (`webpki-roots`)

Full license texts for individual Rust crates can be viewed via their respective crates.io pages or locally with `cargo metadata`.

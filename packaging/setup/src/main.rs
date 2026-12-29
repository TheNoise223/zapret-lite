#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PIPE_NAME: &str = r"\\.\pipe\zapret-lite-svc";
const MB_OK: u32 = 0x0000_0000;
const MB_ICONERROR: u32 = 0x0000_0010;

static PAYLOAD: &[u8] = include_bytes!("../payload.tar.gz");

const PRESERVED_REL_PATHS: &[&str] = &[
    r"configs\settings.json",
    r"bin\lists\list-general-user.txt",
    r"bin\lists\list-exclude-user.txt",
    r"bin\lists\ipset-exclude-user.txt",
    r"bin\lists\smarthosts-exclude-user.txt",
    r"bin\lists\youtube-bad-nodes.txt",
    r"bin\lists\list-auto.txt",
];

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_error(msg: &str) {
    let t = wide(msg);
    let c = wide("zapret-lite — ошибка установки");
    unsafe {
        let _ = MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | MB_ICONERROR);
    }
}

fn system32(name: &str) -> PathBuf {
    let root = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
    root.join("System32").join(name)
}

fn default_install_dir() -> PathBuf {
    let pf = std::env::var_os("ProgramW6432")
        .or_else(|| std::env::var_os("ProgramFiles"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    pf.join("zapret-lite")
}

struct Options {
    target_dir: PathBuf,
    launch: bool,
    shortcut: bool,
}

fn parse_args() -> Result<Options, String> {
    let mut target_dir = default_install_dir();
    let mut launch = true;
    let mut shortcut = true;

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--extract-to" => {
                let p = it
                    .next()
                    .ok_or_else(|| "Для --extract-to требуется путь".to_string())?;
                target_dir = PathBuf::from(p);
            }
            "--no-launch" => launch = false,
            "--no-shortcut" => shortcut = false,
            other => return Err(format!("Неизвестный параметр: {other}")),
        }
    }
    Ok(Options {
        target_dir,
        launch,
        shortcut,
    })
}

fn pipe_exchange(req: &str) -> Option<String> {
    let mut file = OpenOptions::new().read(true).write(true).open(PIPE_NAME).ok()?;
    file.write_all(req.as_bytes()).ok()?;
    file.write_all(b"\n").ok()?;
    file.flush().ok()?;
    let mut line = String::new();
    BufReader::new(file).read_line(&mut line).ok()?;
    Some(line)
}

/// Shuts down an existing daemon ONLY if it is running from `target_dir`.
fn stop_existing_if_matching(target_dir: &Path) {
    let Some(status) = pipe_exchange(r#"{"cmd":"status"}"#) else {
        return;
    };
    let escaped = target_dir
        .to_string_lossy()
        .replace('\\', "\\\\")
        .to_lowercase();
    let needle = format!("\"app_root\":\"{escaped}\"");
    if !status.to_lowercase().contains(&needle) {
        return;
    }
    let _ = pipe_exchange(r#"{"cmd":"shutdown"}"#);
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if OpenOptions::new().read(true).write(true).open(PIPE_NAME).is_err() {
            break;
        }
        std::thread::sleep(Duration::from_millis(120));
    }
    std::thread::sleep(Duration::from_millis(350));
}

fn is_preserved_user_file(rel: &Path) -> bool {
    let rel_norm = rel.to_string_lossy().replace('/', "\\").to_lowercase();
    PRESERVED_REL_PATHS
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&rel_norm))
}

/// Stops and removes WinDivert kernel driver services so `WinDivert64.sys` can be replaced.
fn stop_windivert_drivers() {
    let sc = system32("sc.exe");
    for svc in ["WinDivert", "WinDivert14"] {
        let _ = Command::new(&sc)
            .args(["stop", svc])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    std::thread::sleep(Duration::from_millis(350));
    for svc in ["WinDivert", "WinDivert14"] {
        let _ = Command::new(&sc)
            .args(["delete", svc])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
}

fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    match (fs::read(a), fs::read(b)) {
        (Ok(ba), Ok(bb)) => ba == bb,
        _ => false,
    }
}

fn copy_file_retry(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.exists() && files_identical(src, dst) {
        return Ok(());
    }
    let is_windivert = dst
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.eq_ignore_ascii_case("WinDivert64.sys") || n.eq_ignore_ascii_case("WinDivert.dll"))
        .unwrap_or(false);
    let mut last_err = String::new();
    for attempt in 0..10 {
        match fs::copy(src, dst) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = format!("{} -> {}: {e}", src.display(), dst.display());
                if is_windivert && attempt == 2 {
                    stop_windivert_drivers();
                }
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
    Err(format!("Не удалось записать файл ({last_err})"))
}

fn copy_tree(stage_root: &Path, cur: &Path, dst_root: &Path) -> Result<(), String> {
    let entries = fs::read_dir(cur).map_err(|e| format!("read_dir {}: {e}", cur.display()))?;
    for entry in entries {
        let entry = entry.map_err(|e| format!("dir entry: {e}"))?;
        let src = entry.path();
        let rel = src
            .strip_prefix(stage_root)
            .map_err(|e| format!("strip_prefix: {e}"))?;
        let dst = dst_root.join(rel);

        if src.is_dir() {
            fs::create_dir_all(&dst).map_err(|e| format!("mkdir {}: {e}", dst.display()))?;
            copy_tree(stage_root, &src, dst_root)?;
        } else if src.is_file() {
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
            }
            // Keep existing user settings and lists intact when updating.
            if dst.exists() && is_preserved_user_file(rel) {
                continue;
            }
            copy_file_retry(&src, &dst)?;
        }
    }
    Ok(())
}

fn create_start_menu_shortcut(target_dir: &Path) -> Result<(), String> {
    let program_data = std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"));
    let lnk = program_data
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("zapret-lite.lnk");
    let ps = system32(r"WindowsPowerShell\v1.0\powershell.exe");
    let script = "$ws=New-Object -ComObject WScript.Shell; $sc=$ws.CreateShortcut($env:ZL_LNK); $sc.TargetPath=Join-Path $env:ZL_DIR 'zapret-lite.exe'; $sc.WorkingDirectory=$env:ZL_DIR; $sc.IconLocation=(Join-Path $env:ZL_DIR 'app.ico')+',0'; $sc.Description='zapret-lite'; $sc.Save()";
    let out = Command::new(ps)
        .args(["-NoProfile", "-NonInteractive", "-WindowStyle", "Hidden", "-Command", script])
        .env("ZL_DIR", target_dir)
        .env("ZL_LNK", &lnk)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("shortcut powershell: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "Не удалось создать ярлык в меню Пуск: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(())
}

fn run() -> Result<(), String> {
    let opts = parse_args()?;
    let tmp_base = std::env::temp_dir().join(format!("zapret_lite_setup_{}", std::process::id()));
    let _ = fs::remove_dir_all(&tmp_base);
    fs::create_dir_all(&tmp_base).map_err(|e| format!("mkdir temp: {e}"))?;

    let archive = tmp_base.join("payload.tar.gz");
    let stage = tmp_base.join("stage");
    fs::create_dir_all(&stage).map_err(|e| format!("mkdir stage: {e}"))?;

    let res = (|| -> Result<(), String> {
        fs::write(&archive, PAYLOAD).map_err(|e| format!("write payload: {e}"))?;

        let out = Command::new(system32("tar.exe"))
            .args([
                "-xzf",
                &archive.to_string_lossy(),
                "-C",
                &stage.to_string_lossy(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map_err(|e| format!("Не удалось запустить tar.exe: {e}"))?;
        if !out.status.success() {
            return Err(format!(
                "Ошибка распаковки архива: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ));
        }

        stop_existing_if_matching(&opts.target_dir);
        stop_windivert_drivers();
        fs::create_dir_all(&opts.target_dir)
            .map_err(|e| format!("Не удалось создать {}: {e}", opts.target_dir.display()))?;
        copy_tree(&stage, &stage, &opts.target_dir)?;

        if opts.shortcut {
            // Shortcut failure should not abort an otherwise working installation.
            let _ = create_start_menu_shortcut(&opts.target_dir);
        }

        if opts.launch {
            let exe = opts.target_dir.join("zapret-lite.exe");
            Command::new(&exe)
                .current_dir(&opts.target_dir)
                .spawn()
                .map_err(|e| format!("Не удалось запустить {}: {e}", exe.display()))?;
        }
        Ok(())
    })();

    let _ = fs::remove_dir_all(&tmp_base);
    res
}

fn main() {
    if let Err(err) = run() {
        show_error(&err);
        std::process::exit(1);
    }
}

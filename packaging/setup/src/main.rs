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
const MB_YESNO: u32 = 0x0000_0004;
const MB_ICONERROR: u32 = 0x0000_0010;
const MB_ICONQUESTION: u32 = 0x0000_0020;
const MB_ICONWARNING: u32 = 0x0000_0030;
const MB_TOPMOST: u32 = 0x0004_0000;
const IDYES: i32 = 6;
const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;
const ZAPRET_PROCESSES: &[&str] = &[
    "zapret-lite.exe",
    "zapret-lite-svc.exe",
    "winws.exe",
    "winws2.exe",
];

#[repr(C)]
struct PROCESSENTRY32W {
    dw_size: u32,
    cnt_usage: u32,
    th32_process_id: u32,
    th32_default_heap_id: usize,
    th32_module_id: u32,
    cnt_threads: u32,
    th32_parent_process_id: u32,
    pc_pri_class_base: i32,
    dw_flags: u32,
    sz_exe_file: [u16; 260],
}

#[cfg(not(test))]
static PAYLOAD: &[u8] = include_bytes!("../payload.tar.gz");
#[cfg(test)]
static PAYLOAD: &[u8] = &[];

const PRESERVED_REL_PATHS: &[&str] = &[
    r"configs\settings.json",
    r"configs\whats_new_state.json",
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

#[link(name = "kernel32")]
extern "system" {
    fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
    fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut PROCESSENTRY32W) -> i32;
    fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut PROCESSENTRY32W) -> i32;
    fn CloseHandle(h_object: *mut c_void) -> i32;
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

fn confirm_close_zapret() -> bool {
    let text = wide("Для установки обновления нужно закрыть zapret, закрывать zapret с завершением всех служб?");
    let caption = wide("zapret-lite — установка обновления");
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_TOPMOST,
        ) == IDYES
    }
}

fn format_force_kill_prompt(left: &[String]) -> String {
    format!(
        "Не удалось закрыть процессы: {}.\n\nЗавершить их принудительно и продолжить обновление?",
        left.join(", ")
    )
}

fn confirm_force_kill_zapret(left: &[String]) -> bool {
    let text = wide(&format_force_kill_prompt(left));
    let caption = wide("zapret-lite — принудительное завершение");
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_TOPMOST,
        ) == IDYES
    }
}

fn matches_zapret_process(name: &str) -> bool {
    ZAPRET_PROCESSES.iter().any(|p| p.eq_ignore_ascii_case(name))
}

fn running_zapret_processes() -> Vec<String> {
    let mut found = Vec::new();
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if snap.is_null() || snap == INVALID_HANDLE_VALUE {
        return found;
    }
    let mut entry = PROCESSENTRY32W {
        dw_size: std::mem::size_of::<PROCESSENTRY32W>() as u32,
        cnt_usage: 0,
        th32_process_id: 0,
        th32_default_heap_id: 0,
        th32_module_id: 0,
        cnt_threads: 0,
        th32_parent_process_id: 0,
        pc_pri_class_base: 0,
        dw_flags: 0,
        sz_exe_file: [0; 260],
    };
    let mut ok = unsafe { Process32FirstW(snap, &mut entry) };
    while ok != 0 {
        let len = entry
            .sz_exe_file
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(entry.sz_exe_file.len());
        let exe = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
        if matches_zapret_process(&exe) && !found.iter().any(|x: &String| x.eq_ignore_ascii_case(&exe)) {
            found.push(exe);
        }
        ok = unsafe { Process32NextW(snap, &mut entry) };
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    found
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

/// Prompts user if any zapret process is running, tries graceful shutdown first,
/// and shows a second confirmation dialog before force-killing stubborn processes.
/// Returns `Ok(false)` when user cancels.
fn prompt_and_stop_running_zapret() -> Result<bool, String> {
    let pipe_alive = OpenOptions::new().read(true).write(true).open(PIPE_NAME).is_ok();
    let procs = running_zapret_processes();
    if !pipe_alive && procs.is_empty() {
        return Ok(true);
    }
    if !confirm_close_zapret() {
        return Ok(false);
    }

    let taskkill = system32("taskkill.exe");

    // 1. Try graceful close first (pipe shutdown + gentle WM_CLOSE for GUI).
    if pipe_alive {
        let _ = pipe_exchange(r#"{"cmd":"shutdown"}"#);
    }
    let _ = Command::new(&taskkill)
        .args(["/IM", "zapret-lite.exe"])
        .creation_flags(CREATE_NO_WINDOW)
        .output();

    let wait_until = |timeout: Duration| -> Vec<String> {
        let deadline = Instant::now() + timeout;
        loop {
            let left = running_zapret_processes();
            if left.is_empty() || Instant::now() >= deadline {
                return left;
            }
            std::thread::sleep(Duration::from_millis(150));
        }
    };

    let left = wait_until(Duration::from_secs(3));
    if left.is_empty() {
        stop_windivert_drivers();
        std::thread::sleep(Duration::from_millis(250));
        return Ok(true);
    }

    // 2. Ask before force-killing processes that didn't exit gracefully.
    if !confirm_force_kill_zapret(&left) {
        return Ok(false);
    }

    for exe in ZAPRET_PROCESSES {
        let _ = Command::new(&taskkill)
            .args(["/F", "/T", "/IM", exe])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }
    stop_windivert_drivers();

    let still_left = wait_until(Duration::from_secs(3));
    if still_left.is_empty() {
        std::thread::sleep(Duration::from_millis(250));
        Ok(true)
    } else {
        Err(format!(
            "Не удалось завершить процессы даже принудительно: {}. Закройте их вручную и повторите установку.",
            still_left.join(", ")
        ))
    }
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
    let script = concat!(
        "$ws=New-Object -ComObject WScript.Shell; ",
        "$dirFull=[IO.Path]::GetFullPath($env:ZL_DIR).TrimEnd('\\'); ",
        "$targetExe=Join-Path $dirFull 'zapret-lite.exe'; ",
        "$sc=$ws.CreateShortcut($env:ZL_LNK); ",
        "$sc.TargetPath=$targetExe; ",
        "$sc.WorkingDirectory=$dirFull; ",
        "$sc.IconLocation=(Join-Path $dirFull 'app.ico')+',0'; ",
        "$sc.Description='zapret-lite'; ",
        "$sc.Save(); ",
        // Remove duplicate per-user Start Menu shortcut that shadows ProgramData.
        "$userMenuLnk=if($env:APPDATA){Join-Path $env:APPDATA 'Microsoft\\Windows\\Start Menu\\Programs\\zapret-lite.lnk'}else{$null}; ",
        "if($userMenuLnk -and (Test-Path -LiteralPath $userMenuLnk) -and ($userMenuLnk -ine $env:ZL_LNK)){",
        "$old=$ws.CreateShortcut($userMenuLnk).TargetPath; ",
        "$fn=if($old){[IO.Path]::GetFileName($old)}else{''}; ",
        "if($fn -ieq 'zapret-lite.exe' -or $fn -ieq 'zapret-lite-svc.exe'){Remove-Item -LiteralPath $userMenuLnk -Force -ErrorAction SilentlyContinue}",
        "}; ",
        // Remove stale Startup folder shortcuts pointing at a different install directory.
        "foreach($r in @($env:APPDATA,$env:ProgramData)){",
        "if(-not $r){continue}; ",
        "$stLnk=Join-Path $r 'Microsoft\\Windows\\Start Menu\\Programs\\Startup\\zapret-lite.lnk'; ",
        "if(Test-Path -LiteralPath $stLnk){",
        "$old=$ws.CreateShortcut($stLnk).TargetPath; ",
        "$fn=if($old){[IO.Path]::GetFileName($old)}else{''}; ",
        "if($fn -ieq 'zapret-lite.exe' -or $fn -ieq 'zapret-lite-svc.exe'){",
        "$oldDir=[IO.Path]::GetDirectoryName([IO.Path]::GetFullPath($old)).TrimEnd('\\'); ",
        "if($oldDir -ine $dirFull){Remove-Item -LiteralPath $stLnk -Force -ErrorAction SilentlyContinue}",
        "}}}"
    );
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
    if !prompt_and_stop_running_zapret()? {
        return Ok(());
    }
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

        stop_windivert_drivers();
        let is_update = opts.target_dir.join("zapret-lite.exe").exists();
        fs::create_dir_all(&opts.target_dir)
            .map_err(|e| format!("Не удалось создать {}: {e}", opts.target_dir.display()))?;
        copy_tree(&stage, &stage, &opts.target_dir)?;

        if opts.shortcut {
            // Shortcut failure should not abort an otherwise working installation.
            let _ = create_start_menu_shortcut(&opts.target_dir);
        }

        if opts.launch {
            let exe = opts.target_dir.join("zapret-lite.exe");
            let mut cmd = Command::new(&exe);
            cmd.current_dir(&opts.target_dir);
            if is_update {
                cmd.arg("--updated");
            }
            cmd.spawn()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_entry_layout_matches_windows_abi() {
        #[cfg(target_arch = "x86_64")]
        assert_eq!(std::mem::size_of::<PROCESSENTRY32W>(), 568);
        #[cfg(target_arch = "x86")]
        assert_eq!(std::mem::size_of::<PROCESSENTRY32W>(), 556);
    }

    #[test]
    fn matches_only_zapret_runtime_processes() {
        assert!(matches_zapret_process("zapret-lite.exe"));
        assert!(matches_zapret_process("ZAPRET-LITE-SVC.EXE"));
        assert!(matches_zapret_process("winws.exe"));
        assert!(matches_zapret_process("Winws2.exe"));
        assert!(!matches_zapret_process("zapret-lite-setup.exe"));
        assert!(!matches_zapret_process("explorer.exe"));
    }

    #[test]
    fn force_kill_prompt_lists_remaining_processes() {
        let msg = format_force_kill_prompt(&["winws.exe".into(), "zapret-lite-svc.exe".into()]);
        assert!(msg.contains("winws.exe, zapret-lite-svc.exe"));
        assert!(msg.contains("принудительно"));
        assert!(msg.contains("продолжить обновление"));
    }
}

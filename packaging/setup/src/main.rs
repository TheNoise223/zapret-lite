#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod sha256;

include!(concat!(env!("OUT_DIR"), "/addons_catalog.rs"));

use std::collections::BTreeSet;
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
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
const ZAPRET_PROCESSES: &[&str] = &[
    "zapret-lite.exe",
    "zapret-lite-svc.exe",
    "winws.exe",
    "winws2.exe",
];

const WS_OVERLAPPED: u32 = 0x0000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CHILD: u32 = 0x4000_0000;
const WS_TABSTOP: u32 = 0x0001_0000;
const BS_AUTOCHECKBOX: u32 = 0x0000_0003;
const BS_DEFPUSHBUTTON: u32 = 0x0000_0001;
const BM_GETCHECK: u32 = 0x00F0;
const BM_SETCHECK: u32 = 0x00F1;
const BST_CHECKED: usize = 1;
const WM_COMMAND: u32 = 0x0111;
const WM_CLOSE: u32 = 0x0010;
const WM_DESTROY: u32 = 0x0002;
const WM_SETFONT: u32 = 0x0030;
const SW_SHOW: i32 = 5;
const COLOR_BTNFACE: isize = 16;
const DEFAULT_GUI_FONT: i32 = 17;
const ID_BTN_INSTALL: usize = 1001;
const ID_BTN_CANCEL: usize = 1002;
const ID_CHK_BASE: usize = 2000;

#[cfg(not(test))]
static PAYLOAD: &[u8] = include_bytes!("../payload.tar.gz");
#[cfg(test)]
static PAYLOAD: &[u8] = &[];

const PRESERVED_REL_PATHS: &[&str] = &[
    r"configs\settings.json",
    r"configs\addons_installed.json",
    r"configs\ui_state.json",
    r"configs\whats_new_state.json",
    r"bin\lists\list-general-user.txt",
    r"bin\lists\list-exclude-user.txt",
    r"bin\lists\ipset-exclude-user.txt",
    r"bin\lists\smarthosts-exclude-user.txt",
    r"bin\lists\youtube-bad-nodes.txt",
    r"bin\lists\list-auto.txt",
];

#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn DefWindowProcW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
    fn UpdateWindow(hwnd: *mut c_void) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> *mut c_void;
    fn Process32FirstW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn Process32NextW(snapshot: *mut c_void, entry: *mut ProcessEntry32W) -> i32;
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut c_void;
    fn QueryFullProcessImageNameW(
        proc_handle: *mut c_void,
        flags: u32,
        exe_name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn TerminateProcess(proc_handle: *mut c_void, exit_code: u32) -> i32;
    fn WaitForSingleObject(handle: *mut c_void, ms: u32) -> u32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
const PROCESS_TERMINATE: u32 = 0x0001;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
const INVALID_HANDLE_VALUE: *mut c_void = -1isize as *mut c_void;

#[repr(C)]
struct ProcessEntry32W {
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

#[link(name = "gdi32")]
extern "system" {
    fn GetStockObject(i: i32) -> *mut c_void;
}

extern "system" {
    fn GetUserDefaultUILanguage() -> u16;
}

const ID_BTN_LANG: usize = 3;

static LANG_EN: AtomicBool = AtomicBool::new(false);
static LANG_INIT: std::sync::Once = std::sync::Once::new();
static DIALOG_HWND_HEADER: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static DIALOG_HWND_OK: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static DIALOG_HWND_CANCEL: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static DIALOG_HWND_LANG: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
static DIALOG_DESC_HWNDS: std::sync::Mutex<Vec<(usize, isize)>> = std::sync::Mutex::new(Vec::new());

fn init_default_lang() {
    LANG_INIT.call_once(|| {
        let langid = unsafe { GetUserDefaultUILanguage() };
        LANG_EN.store((langid & 0x03FF) != 0x19, Ordering::Relaxed);
    });
}

fn set_en(en: bool) {
    LANG_INIT.call_once(|| {});
    LANG_EN.store(en, Ordering::Relaxed);
}

#[inline]
fn is_en() -> bool {
    init_default_lang();
    LANG_EN.load(Ordering::Relaxed)
}

#[inline]
fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_en() {
        en
    } else {
        ru
    }
}

fn apply_dialog_lang(hwnd: *mut c_void) {
    unsafe {
        let title = wide(tr("Установка zapret-lite", "zapret-lite Setup"));
        let _ = SetWindowTextW(hwnd, title.as_ptr());
        let h = DIALOG_HWND_HEADER.load(Ordering::Relaxed) as *mut c_void;
        if !h.is_null() {
            let t = wide(tr(
                "Выберите дополнительные настройки и модули:",
                "Choose optional settings and modules:",
            ));
            let _ = SetWindowTextW(h, t.as_ptr());
        }
        let ok = DIALOG_HWND_OK.load(Ordering::Relaxed) as *mut c_void;
        if !ok.is_null() {
            let t = wide(tr("Установить", "Install"));
            let _ = SetWindowTextW(ok, t.as_ptr());
        }
        let cancel = DIALOG_HWND_CANCEL.load(Ordering::Relaxed) as *mut c_void;
        if !cancel.is_null() {
            let t = wide(tr("Отмена", "Cancel"));
            let _ = SetWindowTextW(cancel, t.as_ptr());
        }
        let lang = DIALOG_HWND_LANG.load(Ordering::Relaxed) as *mut c_void;
        if !lang.is_null() {
            let t = wide(if is_en() { "RU" } else { "EN" });
            let _ = SetWindowTextW(lang, t.as_ptr());
        }
        if let Ok(chks) = DIALOG_CHECKBOXES.lock() {
            for &(idx, chk_hwnd) in chks.iter() {
                if let Some(addon) = CATALOG_ADDONS.get(idx) {
                    let t = wide(if is_en() { addon.title_en } else { addon.title });
                    let _ = SetWindowTextW(chk_hwnd as *mut c_void, t.as_ptr());
                }
            }
        }
        if let Ok(descs) = DIALOG_DESC_HWNDS.lock() {
            for &(idx, desc_hwnd) in descs.iter() {
                if let Some(addon) = CATALOG_ADDONS.get(idx) {
                    let t = wide(if is_en() {
                        addon.description_en
                    } else {
                        addon.description
                    });
                    let _ = SetWindowTextW(desc_hwnd as *mut c_void, t.as_ptr());
                }
            }
        }
    }
}

extern "system" {
    fn SetWindowTextW(hwnd: *mut c_void, lpstring: *const u16) -> i32;
}

static DIALOG_ACCEPTED: AtomicBool = AtomicBool::new(false);
static DIALOG_CHECKBOXES: std::sync::Mutex<Vec<(usize, isize)>> = std::sync::Mutex::new(Vec::new());
static DIALOG_SELECTED: std::sync::Mutex<Vec<usize>> = std::sync::Mutex::new(Vec::new());

unsafe extern "system" fn dialog_wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    wp: usize,
    lp: isize,
) -> isize {
    match msg {
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            if id == ID_BTN_INSTALL {
                if let Ok(chks) = DIALOG_CHECKBOXES.lock() {
                    let mut picked = Vec::new();
                    for &(idx, chk_hwnd) in chks.iter() {
                        if SendMessageW(chk_hwnd as *mut c_void, BM_GETCHECK, 0, 0)
                            == BST_CHECKED as isize
                        {
                            picked.push(idx);
                        }
                    }
                    if let Ok(mut sel) = DIALOG_SELECTED.lock() {
                        *sel = picked;
                    }
                }
                DIALOG_ACCEPTED.store(true, Ordering::SeqCst);
                let _ = DestroyWindow(hwnd);
                return 0;
            } else if id == ID_BTN_CANCEL {
                DIALOG_ACCEPTED.store(false, Ordering::SeqCst);
                let _ = DestroyWindow(hwnd);
                return 0;
            } else if id == ID_BTN_LANG {
                set_en(!is_en());
                apply_dialog_lang(hwnd);
                return 0;
            }
        }
        WM_CLOSE => {
            DIALOG_ACCEPTED.store(false, Ordering::SeqCst);
            let _ = DestroyWindow(hwnd);
            return 0;
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn show_msg(title: &str, msg: &str, flags: u32) {
    let t = wide(msg);
    let c = wide(title);
    unsafe {
        let _ = MessageBoxW(std::ptr::null_mut(), t.as_ptr(), c.as_ptr(), MB_OK | flags);
    }
}

fn show_error(msg: &str) {
    show_msg(
        tr("zapret-lite — ошибка установки", "zapret-lite — Setup error"),
        msg,
        MB_ICONERROR,
    );
}

fn show_warning(msg: &str) {
    show_msg(
        tr("zapret-lite — дополнения", "zapret-lite — Add-ons"),
        msg,
        MB_ICONWARNING,
    );
}

/// Shows a minimal native Win32 dialog generated directly from `CATALOG_ADDONS`.
/// Returns `Some(selected_ids)` on Install, `None` on Cancel.
fn show_options_dialog(initial: &BTreeSet<String>) -> Option<BTreeSet<String>> {
    DIALOG_ACCEPTED.store(false, Ordering::SeqCst);
    if let Ok(mut sel) = DIALOG_SELECTED.lock() {
        sel.clear();
    }

    let hinst = unsafe { GetModuleHandleW(std::ptr::null()) };
    let cls_name = wide("ZapretLiteSetupOptions");
    let wc = WndClassW {
        style: 0,
        lpfn_wnd_proc: Some(dialog_wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinst,
        h_icon: std::ptr::null_mut(),
        h_cursor: unsafe { LoadCursorW(std::ptr::null_mut(), 32512 as *const u16) },
        hbr_background: COLOR_BTNFACE as *mut c_void,
        lpsz_menu_name: std::ptr::null(),
        lpsz_class_name: cls_name.as_ptr(),
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let width = 460;
    let row_h = 44;
    let height = 132 + (CATALOG_ADDONS.len() as i32 * row_h);
    let screen_w = unsafe { GetSystemMetrics(0) };
    let screen_h = unsafe { GetSystemMetrics(1) };
    let x = (screen_w - width) / 2;
    let y = (screen_h - height) / 2;

    let title = wide(tr("Установка zapret-lite", "zapret-lite Setup"));
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE,
            x,
            y,
            width,
            height,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        )
    };
    if hwnd.is_null() {
        return Some(initial.clone());
    }

    let font = unsafe { GetStockObject(DEFAULT_GUI_FONT) };
    let static_cls = wide("STATIC");
    let button_cls = wide("BUTTON");

    let header_txt = wide(tr(
        "Выберите дополнительные настройки и модули:",
        "Choose optional settings and modules:",
    ));
    let h_header = unsafe {
        CreateWindowExW(
            0,
            static_cls.as_ptr(),
            header_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE,
            18,
            14,
            width - 44,
            22,
            hwnd,
            std::ptr::null_mut(),
            hinst,
            std::ptr::null_mut(),
        )
    };
    DIALOG_HWND_HEADER.store(h_header as isize, Ordering::Relaxed);
    unsafe {
        let _ = SendMessageW(h_header, WM_SETFONT, font as usize, 1);
    }

    let mut checkboxes = Vec::with_capacity(CATALOG_ADDONS.len());
    let mut desc_hwnds = Vec::with_capacity(CATALOG_ADDONS.len());
    for (idx, addon) in CATALOG_ADDONS.iter().enumerate() {
        let top = 44 + (idx as i32 * row_h);
        let label = wide(if is_en() { addon.title_en } else { addon.title });
        let chk = unsafe {
            CreateWindowExW(
                0,
                button_cls.as_ptr(),
                label.as_ptr(),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX,
                18,
                top,
                width - 44,
                20,
                hwnd,
                (ID_CHK_BASE + idx) as *mut c_void,
                hinst,
                std::ptr::null_mut(),
            )
        };
        let desc = wide(if is_en() {
            addon.description_en
        } else {
            addon.description
        });
        let h_desc = unsafe {
            CreateWindowExW(
                0,
                static_cls.as_ptr(),
                desc.as_ptr(),
                WS_CHILD | WS_VISIBLE,
                38,
                top + 20,
                width - 66,
                18,
                hwnd,
                std::ptr::null_mut(),
                hinst,
                std::ptr::null_mut(),
            )
        };
        unsafe {
            let _ = SendMessageW(chk, WM_SETFONT, font as usize, 1);
            let _ = SendMessageW(h_desc, WM_SETFONT, font as usize, 1);
            if initial.contains(addon.id) {
                let _ = SendMessageW(chk, BM_SETCHECK, BST_CHECKED, 0);
            }
        }
        checkboxes.push((idx, chk as isize));
        desc_hwnds.push((idx, h_desc as isize));
    }
    if let Ok(mut chks) = DIALOG_CHECKBOXES.lock() {
        *chks = checkboxes;
    }
    if let Ok(mut descs) = DIALOG_DESC_HWNDS.lock() {
        *descs = desc_hwnds;
    }

    let btn_y = height - 76;
    let lang_txt = wide(if is_en() { "RU" } else { "EN" });
    let btn_lang = unsafe {
        CreateWindowExW(
            0,
            button_cls.as_ptr(),
            lang_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            18,
            btn_y,
            46,
            28,
            hwnd,
            ID_BTN_LANG as *mut c_void,
            hinst,
            std::ptr::null_mut(),
        )
    };
    let ok_txt = wide(tr("Установить", "Install"));
    let cancel_txt = wide(tr("Отмена", "Cancel"));
    let btn_ok = unsafe {
        CreateWindowExW(
            0,
            button_cls.as_ptr(),
            ok_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_DEFPUSHBUTTON,
            width - 216,
            btn_y,
            96,
            28,
            hwnd,
            ID_BTN_INSTALL as *mut c_void,
            hinst,
            std::ptr::null_mut(),
        )
    };
    let btn_cancel = unsafe {
        CreateWindowExW(
            0,
            button_cls.as_ptr(),
            cancel_txt.as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP,
            width - 112,
            btn_y,
            84,
            28,
            hwnd,
            ID_BTN_CANCEL as *mut c_void,
            hinst,
            std::ptr::null_mut(),
        )
    };
    DIALOG_HWND_OK.store(btn_ok as isize, Ordering::Relaxed);
    DIALOG_HWND_CANCEL.store(btn_cancel as isize, Ordering::Relaxed);
    DIALOG_HWND_LANG.store(btn_lang as isize, Ordering::Relaxed);
    unsafe {
        let _ = SendMessageW(btn_lang, WM_SETFONT, font as usize, 1);
        let _ = SendMessageW(btn_ok, WM_SETFONT, font as usize, 1);
        let _ = SendMessageW(btn_cancel, WM_SETFONT, font as usize, 1);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
    }

    let mut msg = Msg::default();
    while unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }
    if let Ok(mut chks) = DIALOG_CHECKBOXES.lock() {
        chks.clear();
    }
    if let Ok(mut descs) = DIALOG_DESC_HWNDS.lock() {
        descs.clear();
    }

    if DIALOG_ACCEPTED.load(Ordering::SeqCst) {
        let mut selected = BTreeSet::new();
        if let Ok(picked) = DIALOG_SELECTED.lock() {
            for &idx in picked.iter() {
                if let Some(addon) = CATALOG_ADDONS.get(idx) {
                    selected.insert(addon.id.to_string());
                }
            }
        }
        Some(selected)
    } else {
        None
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
    update_mode: bool,
    silent: bool,
    force_enable: BTreeSet<String>,
    force_disable: BTreeSet<String>,
}

fn parse_args() -> Result<Options, String> {
    let mut target_dir = default_install_dir();
    let mut launch = true;
    let mut shortcut = true;
    let mut update_mode = false;
    let mut silent = false;
    let mut force_enable = BTreeSet::new();
    let mut force_disable = BTreeSet::new();

    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--extract-to" => {
                let p = it
                    .next()
                    .ok_or_else(|| {
                        tr(
                            "Для --extract-to требуется путь",
                            "--extract-to requires a path",
                        )
                        .to_string()
                    })?;
                target_dir = PathBuf::from(p);
            }
            "--no-launch" => launch = false,
            "--no-shortcut" => shortcut = false,
            "--update" => update_mode = true,
            "--silent" => silent = true,
            "--lang=en" | "--lang=EN" => set_en(true),
            "--lang=ru" | "--lang=RU" => set_en(false),
            "--with-spotify-rpc" => {
                force_enable.insert("spotify-rpc".to_string());
            }
            "--with-addon" => {
                let id = it
                    .next()
                    .ok_or_else(|| {
                        tr(
                            "Для --with-addon требуется идентификатор",
                            "--with-addon requires an ID",
                        )
                        .to_string()
                    })?;
                force_enable.insert(id);
            }
            other if other.starts_with("--no-") => {
                let id = &other["--no-".len()..];
                if CATALOG_ADDONS.iter().any(|a| a.id == id) {
                    force_disable.insert(id.to_string());
                } else {
                    return Err(if is_en() {
                        format!("Unknown argument: {other}")
                    } else {
                        format!("Неизвестный параметр: {other}")
                    });
                }
            }
            other => {
                return Err(if is_en() {
                    format!("Unknown argument: {other}")
                } else {
                    format!("Неизвестный параметр: {other}")
                });
            }
        }
    }
    Ok(Options {
        target_dir,
        launch,
        shortcut,
        update_mode,
        silent,
        force_enable,
        force_disable,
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

/// Returns `(pid, exe_name)` for target executables running out of `target_dir`.
fn find_processes_in_dir(target_dir: &Path) -> Vec<(u32, String)> {
    let target_prefix = format!(
        "{}\\",
        target_dir
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .replace('/', "\\")
            .to_lowercase()
    );
    let me = std::process::id();
    let targets = [
        "zapret-lite.exe",
        "zapret-lite-svc.exe",
        "winws.exe",
        "winws2.exe",
    ];
    let mut found = Vec::new();

    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return found;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            let pid = entry.th32_process_id;
            if pid != 0 && pid != me {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let raw_name = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
                let exe_low = raw_name.to_lowercase();
                if targets.contains(&exe_low.as_str()) {
                    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
                    if !h.is_null() {
                        let mut buf = [0u16; 1024];
                        let mut sz = buf.len() as u32;
                        let same_dir = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut sz)
                            != 0
                            && String::from_utf16_lossy(&buf[..sz as usize])
                                .replace('/', "\\")
                                .to_lowercase()
                                .starts_with(&target_prefix);
                        let _ = CloseHandle(h);
                        if same_dir {
                            found.push((pid, raw_name));
                        }
                    }
                }
            }
            ok = Process32NextW(snap, &mut entry);
        }
        let _ = CloseHandle(snap);
    }
    found
}

fn matches_zapret_process(name: &str) -> bool {
    ZAPRET_PROCESSES.iter().any(|p| p.eq_ignore_ascii_case(name))
}

fn running_zapret_processes() -> Vec<String> {
    let me = std::process::id();
    let mut found = BTreeSet::new();
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap.is_null() || snap == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut ok = Process32FirstW(snap, &mut entry);
        while ok != 0 {
            if entry.th32_process_id != 0 && entry.th32_process_id != me {
                let len = entry
                    .sz_exe_file
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.sz_exe_file.len());
                let raw_name = String::from_utf16_lossy(&entry.sz_exe_file[..len]);
                if matches_zapret_process(&raw_name) {
                    found.insert(raw_name.to_ascii_lowercase());
                }
            }
            ok = Process32NextW(snap, &mut entry);
        }
        let _ = CloseHandle(snap);
    }
    found.into_iter().collect()
}

fn confirm_close_zapret() -> bool {
    let text = wide(tr(
        "Для установки обновления нужно закрыть zapret, закрывать zapret с завершением всех служб?",
        "zapret must be closed to install the update. Close zapret and stop all services?",
    ));
    let caption = wide(tr("zapret-lite — установка", "zapret-lite — Setup"));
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
    if is_en() {
        format!(
            "Failed to close processes: {}.\n\nForce terminate them and continue updating?",
            left.join(", ")
        )
    } else {
        format!(
            "Не удалось закрыть процессы: {}.\n\nЗавершить их принудительно и продолжить обновление?",
            left.join(", ")
        )
    }
}

fn confirm_force_kill_zapret(left: &[String]) -> bool {
    let text = wide(&format_force_kill_prompt(left));
    let caption = wide(tr(
        "zapret-lite — принудительное завершение",
        "zapret-lite — Force close",
    ));
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            caption.as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_TOPMOST,
        ) == IDYES
    }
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
        Err(if is_en() {
            format!(
                "Failed to close processes: {}. Close them manually and retry installation.",
                still_left.join(", ")
            )
        } else {
            format!(
                "Не удалось завершить процессы: {}. Закройте их вручную и повторите установку.",
                still_left.join(", ")
            )
        })
    }
}

/// Terminates target executables running out of `target_dir` so they don't block replacement (`os error 32`).
fn stop_processes_in_dir(target_dir: &Path) {
    for (pid, _) in find_processes_in_dir(target_dir) {
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if !h.is_null() {
                let _ = TerminateProcess(h, 0);
                let _ = WaitForSingleObject(h, 3000);
                let _ = CloseHandle(h);
            }
        }
    }
}

fn stop_existing_if_matching(target_dir: &Path) {
    if let Some(status) = pipe_exchange(r#"{"cmd":"status"}"#) {
        let escaped = target_dir
            .to_string_lossy()
            .replace('\\', "\\\\")
            .to_lowercase();
        let needle = format!("\"app_root\":\"{escaped}\"");
        if status.to_lowercase().contains(&needle) {
            let _ = pipe_exchange(r#"{"cmd":"shutdown"}"#);
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if OpenOptions::new().read(true).write(true).open(PIPE_NAME).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(120));
            }
        }
    }
    // Always close GUI / lingering engine processes running from `target_dir`
    // (stopping the daemon over IPC does not close an already-open `zapret-lite.exe`).
    stop_processes_in_dir(target_dir);
    std::thread::sleep(Duration::from_millis(250));
}

fn is_preserved_user_file(rel: &Path) -> bool {
    let rel_norm = rel.to_string_lossy().replace('/', "\\").to_lowercase();
    PRESERVED_REL_PATHS
        .iter()
        .any(|p| p.eq_ignore_ascii_case(&rel_norm))
}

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

/// Streaming byte comparison (64 KB chunks) to avoid loading large files like `cygwin1.dll` into RAM.
fn files_identical(a: &Path, b: &Path) -> bool {
    let (Ok(ma), Ok(mb)) = (fs::metadata(a), fs::metadata(b)) else {
        return false;
    };
    if ma.len() != mb.len() {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (File::open(a), File::open(b)) else {
        return false;
    };
    let mut ba = [0u8; 65_536];
    let mut bb = [0u8; 65_536];
    loop {
        let Ok(na) = fa.read(&mut ba) else {
            return false;
        };
        if na == 0 {
            return true;
        }
        let mut read_b = 0usize;
        while read_b < na {
            match fb.read(&mut bb[read_b..na]) {
                Ok(0) | Err(_) => return false,
                Ok(n) => read_b += n,
            }
        }
        if ba[..na] != bb[..na] {
            return false;
        }
    }
}

fn copy_file_retry(src: &Path, dst: &Path, dst_root: &Path) -> Result<(), String> {
    if dst.exists() && files_identical(src, dst) {
        return Ok(());
    }
    let fname = dst
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .unwrap_or_default();
    let is_windivert = fname == "windivert64.sys" || fname == "windivert.dll";
    let is_app_bin = matches!(
        fname.as_str(),
        "zapret-lite.exe" | "zapret-lite-svc.exe" | "winws.exe" | "winws2.exe" | "cygwin1.dll"
    );
    let mut last_err = String::new();
    for attempt in 0..10 {
        match fs::copy(src, dst) {
            Ok(_) => return Ok(()),
            Err(e) => {
                last_err = format!("{} -> {}: {e}", src.display(), dst.display());
                if attempt == 2 {
                    if is_windivert {
                        stop_windivert_drivers();
                    } else if is_app_bin {
                        stop_processes_in_dir(dst_root);
                    }
                }
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
    }
    Err(if is_en() {
        format!("Failed to write file ({last_err})")
    } else {
        format!("Не удалось записать файл ({last_err})")
    })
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
            if dst.exists() && is_preserved_user_file(rel) {
                continue;
            }
            copy_file_retry(&src, &dst, dst_root)?;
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
        return Err(if is_en() {
            format!(
                "Failed to create Start Menu shortcut: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )
        } else {
            format!(
                "Не удалось создать ярлык в меню Пуск: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )
        });
    }
    Ok(())
}

fn load_installed_addons(target_dir: &Path) -> BTreeSet<String> {
    let path = target_dir.join("configs").join("addons_installed.json");
    let Ok(raw) = fs::read_to_string(path) else {
        return BTreeSet::new();
    };
    let mut set = BTreeSet::new();
    for addon in CATALOG_ADDONS {
        if addon.kind == AddonKind::BinaryAddon && raw.contains(&format!("\"{}\"", addon.id)) {
            set.insert(addon.id.to_string());
        }
    }
    set
}

fn save_installed_addons(target_dir: &Path, release_tag: &str, installed: &BTreeSet<String>) {
    let cfg_dir = target_dir.join("configs");
    let _ = fs::create_dir_all(&cfg_dir);
    let ids: Vec<String> = installed.iter().map(|id| format!("    \"{id}\"")).collect();
    let json = format!(
        "{{\n  \"release_tag\": \"{release_tag}\",\n  \"installed\": [\n{}\n  ]\n}}\n",
        ids.join(",\n")
    );
    let _ = fs::write(cfg_dir.join("addons_installed.json"), json);
}

fn read_json_bool(raw: &str, key: &str) -> Option<bool> {
    let needle = format!("\"{key}\"");
    let pos = raw.find(&needle)?;
    let rest = raw[pos + needle.len()..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("true") {
        Some(true)
    } else if rest.starts_with("false") {
        Some(false)
    } else {
        None
    }
}

/// Patches only `config_toggle` boolean keys in `configs/settings.json` without disturbing other user settings.
fn patch_settings_toggles(target_dir: &Path, selected: &BTreeSet<String>) {
    let path = target_dir.join("configs").join("settings.json");
    let Ok(mut raw) = fs::read_to_string(&path) else {
        return;
    };
    for addon in CATALOG_ADDONS {
        if addon.kind != AddonKind::ConfigToggle || addon.setting_key.is_empty() {
            continue;
        }
        let val = if selected.contains(addon.id) { "true" } else { "false" };
        let needle = format!("\"{}\"", addon.setting_key);
        if let Some(pos) = raw.find(&needle) {
            let after_key = pos + needle.len();
            if let Some(colon_rel) = raw[after_key..].find(':') {
                let val_start_rel = raw[after_key + colon_rel + 1..]
                    .find(|c: char| !c.is_whitespace())
                    .unwrap_or(0);
                let vs = after_key + colon_rel + 1 + val_start_rel;
                if raw[vs..].starts_with("true") {
                    raw.replace_range(vs..vs + 4, val);
                } else if raw[vs..].starts_with("false") {
                    raw.replace_range(vs..vs + 5, val);
                }
            }
        } else if let Some(close) = raw.rfind('}') {
            let prefix = if raw[..close].trim_end().ends_with('{') {
                ""
            } else {
                ",\n"
            };
            raw.insert_str(close, &format!("{prefix}  \"{}\": {val}\n", addon.setting_key));
        }
    }
    let _ = fs::write(path, raw);
}

fn find_manifest_sha256(manifest: &str, addon_id: &str) -> Option<(String, String)> {
    let needle = format!("\"id\"");
    let mut offset = 0;
    while let Some(rel) = manifest[offset..].find(&needle) {
        let pos = offset + rel;
        let obj_start = manifest[..pos].rfind('{')?;
        let obj_end = manifest[pos..].find('}')? + pos + 1;
        let obj = &manifest[obj_start..obj_end];
        if obj.contains(&format!("\"{addon_id}\"")) {
            let extract = |k: &str| -> Option<String> {
                let p = obj.find(&format!("\"{k}\""))?;
                let r = obj[p + k.len() + 2..].trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
                let e = r.find('"')?;
                Some(r[..e].to_string())
            };
            let asset = extract("asset")?;
            let sha = extract("sha256")?;
            return Some((asset, sha.to_ascii_lowercase()));
        }
        offset = obj_end;
    }
    None
}

fn download_file(url: &str, dst: &Path) -> Result<(), String> {
    let out = Command::new(system32("curl.exe"))
        .args(["-fSL", "--retry", "2", "--max-time", "90", "-o"])
        .arg(dst)
        .arg(url)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("curl.exe: {e}"))?;
    if !out.status.success() {
        return Err(if is_en() {
            format!(
                "Download failed for {url}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )
        } else {
            format!(
                "Ошибка скачивания {url}: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )
        });
    }
    Ok(())
}

fn install_selected_binary_addons(
    tmp_base: &Path,
    target_dir: &Path,
    release_tag: &str,
    selected: &BTreeSet<String>,
) -> (BTreeSet<String>, Vec<String>) {
    let wanted: Vec<&CatalogAddon> = CATALOG_ADDONS
        .iter()
        .filter(|a| a.kind == AddonKind::BinaryAddon && selected.contains(a.id))
        .collect();
    if wanted.is_empty() {
        return (BTreeSet::new(), Vec::new());
    }

    let base_url = format!("https://github.com/{GITHUB_REPO}/releases/download/{release_tag}");
    let manifest_path = tmp_base.join("zapret-lite-addons-manifest.json");
    if let Err(e) = download_file(
        &format!("{base_url}/zapret-lite-addons-manifest.json"),
        &manifest_path,
    ) {
        return (
            BTreeSet::new(),
            vec![if is_en() {
                format!("Failed to download add-ons manifest: {e}")
            } else {
                format!("Не удалось загрузить манифест дополнений: {e}")
            }],
        );
    }
    let Ok(manifest_raw) = fs::read_to_string(&manifest_path) else {
        return (
            BTreeSet::new(),
            vec![tr(
                "Не удалось прочитать манифест дополнений",
                "Failed to read add-ons manifest",
            )
            .to_string()],
        );
    };

    let mut installed = BTreeSet::new();
    let mut warnings = Vec::new();
    for addon in wanted {
        let Some((asset, expected_sha)) = find_manifest_sha256(&manifest_raw, addon.id) else {
            warnings.push(if is_en() {
                format!("Add-on {} not found in manifest {release_tag}", addon.id)
            } else {
                format!("Дополнение {} не найдено в манифесте {release_tag}", addon.id)
            });
            continue;
        };
        let archive_path = tmp_base.join(&asset);
        if let Err(e) = download_file(&format!("{base_url}/{asset}"), &archive_path) {
            warnings.push(format!("{}: {e}", addon.id));
            continue;
        }
        match sha256::sha256_file_hex(&archive_path) {
            Ok(actual) if actual == expected_sha => {}
            Ok(actual) => {
                warnings.push(if is_en() {
                    format!(
                        "{}: SHA-256 mismatch (expected {expected_sha}, got {actual})",
                        addon.id
                    )
                } else {
                    format!(
                        "{}: несовпадение SHA-256 (ожидался {expected_sha}, получен {actual})",
                        addon.id
                    )
                });
                continue;
            }
            Err(e) => {
                warnings.push(if is_en() {
                    format!("{}: SHA-256 error: {e}", addon.id)
                } else {
                    format!("{}: ошибка SHA-256: {e}", addon.id)
                });
                continue;
            }
        }
        let addon_stage = tmp_base.join(format!("addon_stage_{}", addon.id));
        let _ = fs::remove_dir_all(&addon_stage);
        if fs::create_dir_all(&addon_stage).is_err() {
            warnings.push(if is_en() {
                format!("{}: failed to create temp folder", addon.id)
            } else {
                format!("{}: не удалось создать временную папку", addon.id)
            });
            continue;
        }
        let out = Command::new(system32("tar.exe"))
            .args([
                "-xzf",
                &archive_path.to_string_lossy(),
                "-C",
                &addon_stage.to_string_lossy(),
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if !matches!(out, Ok(o) if o.status.success()) {
            warnings.push(if is_en() {
                format!("{}: archive extraction failed", addon.id)
            } else {
                format!("{}: ошибка распаковки архива", addon.id)
            });
            continue;
        }
        let dst_dir = match addon.install_mode {
            InstallMode::ReplaceCore => target_dir.to_path_buf(),
            InstallMode::Sidecar => target_dir.join("bin").join("addons").join(addon.id),
            InstallMode::None => continue,
        };
        if let Err(e) = copy_tree(&addon_stage, &addon_stage, &dst_dir) {
            warnings.push(if is_en() {
                format!("{}: copy failed: {e}", addon.id)
            } else {
                format!("{}: ошибка копирования: {e}", addon.id)
            });
            continue;
        }
        installed.insert(addon.id.to_string());
    }
    (installed, warnings)
}

fn build_initial_selection(target_dir: &Path, opts: &Options) -> BTreeSet<String> {
    let mut set = BTreeSet::new();
    let existing_settings = fs::read_to_string(target_dir.join("configs").join("settings.json")).ok();
    let existing_addons = load_installed_addons(target_dir);

    for addon in CATALOG_ADDONS {
        let on = match addon.kind {
            AddonKind::BinaryAddon => existing_addons.contains(addon.id) || addon.default_enabled,
            AddonKind::ConfigToggle => existing_settings
                .as_deref()
                .and_then(|raw| read_json_bool(raw, addon.setting_key))
                .unwrap_or(addon.default_enabled),
        };
        if on {
            set.insert(addon.id.to_string());
        }
    }
    for id in &opts.force_enable {
        set.insert(id.clone());
    }
    for id in &opts.force_disable {
        set.remove(id);
    }
    set
}

fn run() -> Result<(), String> {
    let opts = parse_args()?;
    let initial = build_initial_selection(&opts.target_dir, &opts);
    let selected = if opts.update_mode || opts.silent {
        initial
    } else {
        match show_options_dialog(&initial) {
            Some(s) => s,
            None => return Ok(()), // User cancelled
        }
    };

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
            .map_err(|e| {
                if is_en() {
                    format!("Failed to run tar.exe: {e}")
                } else {
                    format!("Не удалось запустить tar.exe: {e}")
                }
            })?;
        if !out.status.success() {
            return Err(if is_en() {
                format!(
                    "Archive extraction failed: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )
            } else {
                format!(
                    "Ошибка распаковки архива: {}",
                    String::from_utf8_lossy(&out.stderr).trim()
                )
            });
        }

        let release_tag = fs::read_to_string(stage.join("version.txt"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default();

        let is_update = opts.update_mode || opts.target_dir.join("zapret-lite.exe").is_file();

        if !opts.silent {
            if !prompt_and_stop_running_zapret()? {
                return Ok(());
            }
        } else {
            stop_existing_if_matching(&opts.target_dir);
            stop_windivert_drivers();
        }
        fs::create_dir_all(&opts.target_dir).map_err(|e| {
            if is_en() {
                format!("Failed to create {}: {e}", opts.target_dir.display())
            } else {
                format!("Не удалось создать {}: {e}", opts.target_dir.display())
            }
        })?;
        copy_tree(&stage, &stage, &opts.target_dir)?;

        if !opts.update_mode {
            patch_settings_toggles(&opts.target_dir, &selected);
        }

        let (installed_bin_addons, addon_warnings) = if !release_tag.is_empty() {
            install_selected_binary_addons(&tmp_base, &opts.target_dir, &release_tag, &selected)
        } else {
            (BTreeSet::new(), Vec::new())
        };
        if !installed_bin_addons.is_empty() || !opts.update_mode {
            save_installed_addons(&opts.target_dir, &release_tag, &installed_bin_addons);
        }
        if !addon_warnings.is_empty() && !opts.silent {
            show_warning(&if is_en() {
                format!(
                    "Core installation completed, but some add-ons failed to install:\n\n{}",
                    addon_warnings.join("\n")
                )
            } else {
                format!(
                    "Базовая установка выполнена, но часть дополнений не установилась:\n\n{}",
                    addon_warnings.join("\n")
                )
            });
        }

        if opts.shortcut {
            let _ = create_start_menu_shortcut(&opts.target_dir);
        }

        if opts.launch {
            let exe = opts.target_dir.join("zapret-lite.exe");
            let mut cmd = Command::new(&exe);
            cmd.current_dir(&opts.target_dir);
            if is_update {
                cmd.arg("--updated");
            }
            cmd.spawn().map_err(|e| {
                if is_en() {
                    format!("Failed to launch {}: {e}", exe.display())
                } else {
                    format!("Не удалось запустить {}: {e}", exe.display())
                }
            })?;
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
    fn preserved_paths_include_whats_new_state() {
        assert!(is_preserved_user_file(Path::new(r"configs\whats_new_state.json")));
        assert!(is_preserved_user_file(Path::new("configs/ui_state.json")));
        assert!(is_preserved_user_file(Path::new(r"configs\settings.json")));
        assert!(!is_preserved_user_file(Path::new("zapret-lite.exe")));
    }

    #[test]
    fn force_kill_prompt_lists_processes() {
        set_en(false);
        let msg = format_force_kill_prompt(&["winws.exe".into(), "zapret-lite.exe".into()]);
        assert!(msg.contains("winws.exe, zapret-lite.exe"));
        assert!(msg.contains("принудительно"));
        set_en(true);
        let msg_en = format_force_kill_prompt(&["winws.exe".into()]);
        assert!(msg_en.contains("Force terminate"));
    }
}

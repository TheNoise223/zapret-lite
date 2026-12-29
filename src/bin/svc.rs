#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE,
    NIM_MODIFY, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, ChangeWindowMessageFilterEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
    LoadImageW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT, HICON, IMAGE_ICON,
    LR_DEFAULTCOLOR, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MSGFLT_ALLOW,
    SM_CXSMICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RIGHTBUTTON, WINDOW_EX_STYLE,
    WM_APP, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_LBUTTONDBLCLK, WM_NULL, WM_RBUTTONUP, WNDCLASSW,
    WS_OVERLAPPEDWINDOW,
};

use zapret_lite::config::resolve_app_root;
use zapret_lite::ipc::{Request, Response, PIPE_NAME};
use zapret_lite::lists;
use zapret_lite::strategies::{all_strategies, StrategySource};
use zapret_lite::supervisor::Supervisor;
use zapret_lite::win32::{
    repair_windivert_service, set_autostart, spawn_sibling_exe, to_wide_null, PipeServer,
    SingleInstanceMutex,
};

fn load_res_icon(hinstance: HINSTANCE, id: usize) -> Option<isize> {
    unsafe {
        let w = GetSystemMetrics(SM_CXSMICON).max(16);
        let h = GetSystemMetrics(SM_CYSMICON).max(16);
        let handle = LoadImageW(
            hinstance,
            PCWSTR(id as *const u16),
            IMAGE_ICON,
            w,
            h,
            LR_DEFAULTCOLOR,
        )
        .ok()?;
        (!handle.is_invalid() && !handle.0.is_null()).then_some(handle.0 as isize)
    }
}

const WM_TRAY: u32 = WM_APP + 1;
const WM_BALLOON: u32 = WM_APP + 2;
const WM_REFRESH_TRAY: u32 = WM_APP + 3;
const WM_SETTINGCHANGE: u32 = 0x001A;

const ID_OPEN: usize = 1001;
const ID_TOGGLE: usize = 1002;
const ID_RESTART: usize = 1003;
const ID_PROBE: usize = 1004;
const ID_EXIT: usize = 1099;
const ID_STRAT_BASE: usize = 2000;

struct TrayState {
    sup: Arc<Supervisor>,
    hwnd: isize,
    icon_running: Option<isize>,
    icon_stopped: Option<isize>,
    icon_degraded: Option<isize>,
    icon_running_light: Option<isize>,
    icon_stopped_light: Option<isize>,
    icon_degraded_light: Option<isize>,
    menu_strategy_ids: Mutex<Vec<String>>,
}

/// Reads Windows taskbar/shell theme (`SystemUsesLightTheme`: 1 = light, 0 = dark).
fn read_system_uses_light_theme() -> bool {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const HKEY_CURRENT_USER: isize = -2147483647;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const ERROR_SUCCESS: i32 = 0;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let subkey = to_wide_null(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val_name = to_wide_null("SystemUsesLightTheme");
    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut val as *mut u32).cast::<c_void>(),
            &mut size,
        )
    };
    st == ERROR_SUCCESS && val != 0
}

fn to_hicon(raw: Option<isize>) -> HICON {
    match raw {
        Some(v) => HICON(v as *mut _),
        None => HICON::default(),
    }
}

static STATE: OnceLock<TrayState> = OnceLock::new();
static WM_TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

fn copy_wide_buf<const N: usize>(dst: &mut [u16; N], text: &str) {
    dst.fill(0);
    for (i, u) in text.encode_utf16().take(N - 1).enumerate() {
        dst[i] = u;
    }
}

fn current_tray_icon_and_tip(ts: &TrayState) -> (HICON, String) {
    let (running, degraded, auto_tune_running, strategy_id, engine) = ts.sup.tray_snapshot();
    let light = read_system_uses_light_theme();
    let icon = to_hicon(if !running {
        if light {
            ts.icon_stopped_light.or(ts.icon_stopped)
        } else {
            ts.icon_stopped
        }
    } else if degraded || auto_tune_running {
        if light {
            ts.icon_degraded_light.or(ts.icon_degraded)
        } else {
            ts.icon_degraded
        }
    } else if light {
        ts.icon_running_light.or(ts.icon_running)
    } else {
        ts.icon_running
    });

    let tip = if running {
        format!("zapret-lite: {strategy_id} ({engine})")
    } else {
        "zapret-lite".to_string()
    };
    (icon, tip)
}

fn add_or_modify_tray(ts: &TrayState, add: bool) {
    let (icon, tip) = current_tray_icon_and_tip(ts);
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(ts.hwnd as *mut _),
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    copy_wide_buf(&mut nid.szTip, &tip);
    unsafe {
        let _ = Shell_NotifyIconW(if add { NIM_ADD } else { NIM_MODIFY }, &nid);
    }
}

fn remove_tray(ts: &TrayState) {
    let nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(ts.hwnd as *mut _),
        uID: 1,
        ..Default::default()
    };
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn show_balloon(ts: &TrayState, title: &str, body: &str) {
    let (icon, tip) = current_tray_icon_and_tip(ts);
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: HWND(ts.hwnd as *mut _),
        uID: 1,
        uFlags: NIF_ICON | NIF_TIP | NIF_INFO,
        hIcon: icon,
        dwInfoFlags: NIIF_INFO,
        ..Default::default()
    };
    copy_wide_buf(&mut nid.szTip, &tip);
    copy_wide_buf(&mut nid.szInfoTitle, title);
    copy_wide_buf(&mut nid.szInfo, body);
    unsafe {
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn request_tray_refresh() {
    if let Some(ts) = STATE.get() {
        unsafe {
            let _ = PostMessageW(HWND(ts.hwnd as *mut _), WM_REFRESH_TRAY, WPARAM(0), LPARAM(0));
        }
    }
}

fn sync_lang_from_ui_state(root: &std::path::Path) {
    if let Ok(raw) = std::fs::read_to_string(root.join("configs").join("ui_state.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(raw.trim_start_matches('\u{FEFF}'))
        {
            if let Some(m) = v.get("lang_mode").and_then(|x| x.as_str()) {
                let mode = match m {
                    "ru" => zapret_lite::i18n::LangMode::Ru,
                    "en" => zapret_lite::i18n::LangMode::En,
                    _ => zapret_lite::i18n::LangMode::System,
                };
                zapret_lite::i18n::set_lang_mode(mode);
            }
        }
    }
}

fn show_context_menu(hwnd: HWND, ts: &TrayState) {
    // Sync tray menu language lazily from configs/ui_state.json when user right-clicks.
    sync_lang_from_ui_state(ts.sup.root());
    let (running, _, _, strategy_id, _) = ts.sup.tray_snapshot();
    unsafe {
        let Ok(menu) = CreatePopupMenu() else {
            return;
        };
        let open_w = to_wide_null(zapret_lite::i18n::tr("Открыть zapret-lite", "Open zapret-lite"));
        let _ = AppendMenuW(menu, MF_STRING, ID_OPEN, PCWSTR(open_w.as_ptr()));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

        let toggle_text = if running {
            zapret_lite::i18n::tr("Выключить обход", "Stop bypass")
        } else {
            zapret_lite::i18n::tr("Включить обход", "Start bypass")
        };
        let toggle_w = to_wide_null(toggle_text);
        let _ = AppendMenuW(menu, MF_STRING, ID_TOGGLE, PCWSTR(toggle_w.as_ptr()));

        let restart_w = to_wide_null(zapret_lite::i18n::tr("Перезапустить", "Restart"));
        let _ = AppendMenuW(menu, MF_STRING, ID_RESTART, PCWSTR(restart_w.as_ptr()));

        let probe_w = to_wide_null(zapret_lite::i18n::tr("Проверить доступность", "Run connectivity check"));
        let _ = AppendMenuW(menu, MF_STRING, ID_PROBE, PCWSTR(probe_w.as_ptr()));

        if let Ok(root_sub) = CreatePopupMenu() {
            let list = all_strategies(ts.sup.root());
            let mut ids = Vec::with_capacity(list.len());
            for src in StrategySource::ALL {
                let group: Vec<_> = list.iter().filter(|m| m.source == src).collect();
                if group.is_empty() {
                    continue;
                }
                if let Ok(src_sub) = CreatePopupMenu() {
                    for meta in group {
                        let idx = ids.len();
                        ids.push(meta.id.clone());
                        let flags = if meta.id == strategy_id {
                            MF_STRING | MF_CHECKED
                        } else {
                            MF_STRING
                        };
                        let label_w = to_wide_null(&meta.name);
                        let _ = AppendMenuW(
                            src_sub,
                            flags,
                            ID_STRAT_BASE + idx,
                            PCWSTR(label_w.as_ptr()),
                        );
                    }
                    let src_w = to_wide_null(&format!("{} ({})", src.label(), list.iter().filter(|m| m.source == src).count()));
                    let _ = AppendMenuW(
                        root_sub,
                        MF_POPUP,
                        src_sub.0 as usize,
                        PCWSTR(src_w.as_ptr()),
                    );
                }
            }
            *ts.menu_strategy_ids.lock().unwrap() = ids;
            let strat_w = to_wide_null(zapret_lite::i18n::tr("Стратегия", "Strategy"));
            let _ = AppendMenuW(menu, MF_POPUP, root_sub.0 as usize, PCWSTR(strat_w.as_ptr()));
        }

        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let exit_w = to_wide_null(zapret_lite::i18n::tr("Выход (остановить обход)", "Exit (stop bypass)"));
        let _ = AppendMenuW(menu, MF_STRING, ID_EXIT, PCWSTR(exit_w.as_ptr()));

        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let _ = SetForegroundWindow(hwnd);
        let _ = TrackPopupMenu(
            menu,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            None,
        );
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
    }
}

extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            let ev = lparam.0 as u32;
            if let Some(ts) = STATE.get() {
                if ev == WM_RBUTTONUP {
                    show_context_menu(hwnd, ts);
                } else if ev == WM_LBUTTONDBLCLK {
                    if let Err(e) = spawn_sibling_exe("zapret-lite.exe") {
                        ts.sup.log(e);
                    }
                }
            }
            LRESULT(0)
        }
        WM_REFRESH_TRAY => {
            if let Some(ts) = STATE.get() {
                add_or_modify_tray(ts, false);
            }
            LRESULT(0)
        }
        WM_BALLOON => {
            if lparam.0 != 0 {
                let boxed = unsafe { Box::from_raw(lparam.0 as *mut (String, String)) };
                if let Some(ts) = STATE.get() {
                    show_balloon(ts, &boxed.0, &boxed.1);
                }
            }
            LRESULT(0)
        }
        WM_COMMAND => {
            let cmd = wparam.0 & 0xFFFF;
            if let Some(ts) = STATE.get() {
                let sup = Arc::clone(&ts.sup);
                match cmd {
                    ID_OPEN => {
                        if let Err(e) = spawn_sibling_exe("zapret-lite.exe") {
                            sup.log(e);
                        }
                    }
                    ID_TOGGLE => {
                        std::thread::spawn(move || {
                            if sup.tray_snapshot().0 {
                                sup.stop();
                            } else if let Err(e) = sup.start() {
                                sup.log(e);
                            }
                            request_tray_refresh();
                        });
                    }
                    ID_RESTART => {
                        std::thread::spawn(move || {
                            if let Err(e) = sup.restart() {
                                sup.log(e);
                            }
                            request_tray_refresh();
                        });
                    }
                    ID_PROBE => {
                        std::thread::spawn(move || {
                            let rep = sup.run_probe();
                            request_tray_refresh();
                            let msg = format!(
                                "YT: {}, DC: {}, TG: {}",
                                rep.youtube.status.label(),
                                rep.discord.status.label(),
                                rep.telegram.status.label()
                            );
                            if let Some(ts) = STATE.get() {
                                let payload = Box::new(("zapret-lite — проверка".to_string(), msg));
                                unsafe {
                                    let _ = PostMessageW(
                                        HWND(ts.hwnd as *mut _),
                                        WM_BALLOON,
                                        WPARAM(0),
                                        LPARAM(Box::into_raw(payload) as isize),
                                    );
                                }
                            }
                        });
                    }
                    ID_EXIT => unsafe {
                        let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
                    },
                    id if id >= ID_STRAT_BASE => {
                        let strat_id = ts
                            .menu_strategy_ids
                            .lock()
                            .unwrap()
                            .get(id - ID_STRAT_BASE)
                            .cloned();
                        if let Some(strat_id) = strat_id {
                            std::thread::spawn(move || {
                                if let Err(e) = sup.switch_strategy(&strat_id) {
                                    sup.log(e);
                                }
                                request_tray_refresh();
                            });
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if let Some(ts) = STATE.get() {
                ts.sup.shutdown();
                remove_tray(ts);
            }
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_SETTINGCHANGE => {
            if let Some(ts) = STATE.get() {
                add_or_modify_tray(ts, false);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            if let Some(ts) = STATE.get() {
                unsafe {
                    for raw in [
                        ts.icon_running,
                        ts.icon_stopped,
                        ts.icon_degraded,
                        ts.icon_running_light,
                        ts.icon_stopped_light,
                        ts.icon_degraded_light,
                    ]
                    .into_iter()
                    .flatten()
                    {
                        let _ = DestroyIcon(HICON(raw as *mut _));
                    }
                }
            }
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => {
            if let Some(&tc) = WM_TASKBAR_CREATED.get() {
                if tc != 0 && msg == tc {
                    if let Some(ts) = STATE.get() {
                        add_or_modify_tray(ts, true);
                    }
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

fn handle_request(sup: &Arc<Supervisor>, req: Request) -> (Response, bool) {
    match req {
        Request::Status => (Response::Status(sup.status()), false),
        Request::Start => match sup.start() {
            Ok(()) => {
                request_tray_refresh();
                (Response::Status(sup.status()), false)
            }
            Err(message) => {
                request_tray_refresh();
                (Response::Error { message }, false)
            }
        },
        Request::Stop => {
            sup.stop();
            request_tray_refresh();
            (Response::Status(sup.status()), false)
        }
        Request::Restart => match sup.restart() {
            Ok(()) => {
                request_tray_refresh();
                (Response::Status(sup.status()), false)
            }
            Err(message) => {
                request_tray_refresh();
                (Response::Error { message }, false)
            }
        },
        Request::SetStrategy { strategy_id } => match sup.switch_strategy(&strategy_id) {
            Ok(()) => {
                request_tray_refresh();
                (Response::Status(sup.status()), false)
            }
            Err(message) => (Response::Error { message }, false),
        },
        Request::SetSettings { settings } => match sup.update_settings(settings) {
            Ok(()) => {
                request_tray_refresh();
                (Response::Status(sup.status()), false)
            }
            Err(message) => (Response::Error { message }, false),
        },
        Request::GetLogs => (Response::Logs { lines: sup.logs() }, false),
        Request::ClearLogs => {
            sup.clear_logs();
            (Response::Ok, false)
        }
        Request::RunProbe => {
            let report = sup.run_probe();
            request_tray_refresh();
            (Response::Probe { report }, false)
        }
        Request::AutoTune { strategy_ids } => match sup.run_auto_tune(strategy_ids) {
            Ok((results, applied_strategy)) => {
                request_tray_refresh();
                (
                    Response::AutoTuneResult {
                        results,
                        applied_strategy,
                    },
                    false,
                )
            }
            Err(message) => {
                request_tray_refresh();
                (Response::Error { message }, false)
            }
        },
        Request::CancelAutoTune => {
            sup.cancel_auto_tune();
            (Response::Ok, false)
        }
        Request::ListStrategies => (
            Response::Strategies {
                items: all_strategies(sup.root()),
            },
            false,
        ),
        Request::SyncStrategies => match sup.sync_strategies() {
            Ok((report, items)) => {
                request_tray_refresh();
                (Response::SyncDone { report, items }, false)
            }
            Err(message) => (Response::Error { message }, false),
        },
        Request::ListMeta => (
            Response::Lists {
                items: lists::list_all(sup.root()),
            },
            false,
        ),
        Request::ReadList { name } => match lists::read_list(sup.root(), &name) {
            Ok(content) => (Response::ListContent { name, content }, false),
            Err(message) => (Response::Error { message }, false),
        },
        Request::WriteList { name, content } => match lists::write_list(sup.root(), &name, &content)
        {
            Ok(entries) => {
                sup.log(format!("Сохранён список {name} ({entries} записей)"));
                if name == "list-exclude-user.txt" {
                    let _ = sup.prune_auto_list();
                } else if name == "smarthosts-exclude-user.txt"
                    || name == "youtube-bad-nodes.txt"
                {
                    sup.refresh_smart_hosts_async();
                }
                (Response::ListSaved { name, entries }, false)
            }
            Err(message) => (Response::Error { message }, false),
        },
        Request::PruneAutoList => match sup.prune_auto_list() {
            Ok((removed, remaining)) => (Response::AutoListUpdated { removed, remaining }, false),
            Err(message) => (Response::Error { message }, false),
        },
        Request::ClearAutoList => match sup.clear_auto_list() {
            Ok((removed, remaining)) => (Response::AutoListUpdated { removed, remaining }, false),
            Err(message) => (Response::Error { message }, false),
        },
        Request::ListRunningApps => (
            Response::RunningApps {
                items: zapret_lite::app_split::list_running_apps(),
            },
            false,
        ),
        Request::RepairDriver => {
            sup.stop();
            match repair_windivert_service() {
                Ok(message) => {
                    sup.log(&message);
                    request_tray_refresh();
                    (Response::DriverRepaired { message }, false)
                }
                Err(message) => {
                    sup.log(&message);
                    request_tray_refresh();
                    (Response::Error { message }, false)
                }
            }
        }
        Request::SetAutostart { enabled } => match std::env::current_exe() {
            Ok(exe) => match set_autostart(enabled, &exe) {
                Ok(state) => {
                    sup.set_autostart_cached(state);
                    sup.log(if state {
                        "Автозапуск Windows включён (задача ZapretLite)"
                    } else {
                        "Автозапуск Windows выключен"
                    });
                    (Response::Status(sup.status()), false)
                }
                Err(message) => (Response::Error { message }, false),
            },
            Err(e) => (
                Response::Error {
                    message: format!("current_exe: {e}"),
                },
                false,
            ),
        },
        Request::SetLanguage { mode } => {
            zapret_lite::i18n::set_lang_mode(mode);
            sup.on_language_changed();
            request_tray_refresh();
            (Response::Status(sup.status()), false)
        }
        Request::Shutdown => (Response::Ok, true),
    }
}

fn is_fast_read_only_request(req: &Request) -> bool {
    matches!(
        req,
        Request::Status
            | Request::GetLogs
            | Request::ListMeta
            | Request::ListStrategies
            | Request::ListRunningApps
            | Request::CancelAutoTune
            | Request::SetLanguage { .. }
    )
}

fn spawn_ipc_server(sup: Arc<Supervisor>, hwnd_raw: isize) {
    std::thread::Builder::new()
        .name("ipc-server".to_string())
        .spawn(move || loop {
            let server = match PipeServer::create(PIPE_NAME) {
                Ok(s) => s,
                Err(e) => {
                    sup.log(format!("Ошибка создания IPC-канала: {e}"));
                    std::thread::sleep(Duration::from_millis(500));
                    continue;
                }
            };
            if server.connect().is_err() {
                continue;
            }
            let line = match server.read_line() {
                Ok(l) if !l.is_empty() => l,
                _ => {
                    server.disconnect();
                    continue;
                }
            };
            let parsed = serde_json::from_str::<Request>(&line);
            let fast = matches!(&parsed, Ok(r) if is_fast_read_only_request(r)) || parsed.is_err();
            if fast {
                let (resp, should_shutdown) = match parsed {
                    Ok(req) => handle_request(&sup, req),
                    Err(e) => (
                        Response::Error {
                            message: format!("Неверный запрос: {e}"),
                        },
                        false,
                    ),
                };
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = server.write_line(&json);
                }
                server.disconnect();
                if should_shutdown {
                    std::thread::sleep(Duration::from_millis(50));
                    unsafe {
                        let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                continue;
            }
            let sup_c = Arc::clone(&sup);
            let req = parsed.unwrap();
            std::thread::spawn(move || {
                let (resp, should_shutdown) = handle_request(&sup_c, req);
                if let Ok(json) = serde_json::to_string(&resp) {
                    let _ = server.write_line(&json);
                }
                server.disconnect();

                if should_shutdown {
                    std::thread::sleep(Duration::from_millis(50));
                    unsafe {
                        let _ = PostMessageW(HWND(hwnd_raw as *mut _), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            });
        })
        .ok();
}

fn main() {
    let Some(_guard) = SingleInstanceMutex::try_acquire(r"Local\ZapretLiteSvcMutex") else {
        return;
    };

    let root = resolve_app_root();
    sync_lang_from_ui_state(&root);
    let sup = Supervisor::new(root);

    // Kick off engine start immediately before tray/UI setup so winws captures
    // traffic ahead of Explorer and user autostart apps.
    let cli_autostart = std::env::args().any(|a| a == "--autostart");
    if sup.should_auto_start() || cli_autostart {
        let sup_start = Arc::clone(&sup);
        std::thread::spawn(move || {
            if let Err(e) = sup_start.start() {
                sup_start.log(e);
            }
            request_tray_refresh();
        });
    }

    let tc_name = to_wide_null("TaskbarCreated");
    let tc_msg = unsafe { RegisterWindowMessageW(PCWSTR(tc_name.as_ptr())) };
    let _ = WM_TASKBAR_CREATED.set(tc_msg);

    let class_name = to_wide_null("ZapretLiteTrayClass");
    let title = to_wide_null("zapret-lite-svc");
    let hinstance = unsafe { GetModuleHandleW(None) }
        .map(|m| HINSTANCE(m.0))
        .unwrap_or_default();

    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let Ok(hwnd) = (unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            0,
            0,
            None,
            None,
            hinstance,
            None,
        )
    }) else {
        return;
    };

    let hwnd_raw = hwnd.0 as isize;
    // Allow TaskbarCreated from Medium-integrity Explorer when running elevated.
    if tc_msg != 0 {
        unsafe {
            let _ = ChangeWindowMessageFilterEx(hwnd, tc_msg, MSGFLT_ALLOW, None);
        }
    }
    let tray_state = TrayState {
        sup: Arc::clone(&sup),
        hwnd: hwnd_raw,
        icon_running: load_res_icon(hinstance, 2),
        icon_stopped: load_res_icon(hinstance, 3),
        icon_degraded: load_res_icon(hinstance, 4),
        icon_running_light: load_res_icon(hinstance, 5),
        icon_stopped_light: load_res_icon(hinstance, 6),
        icon_degraded_light: load_res_icon(hinstance, 7),
        menu_strategy_ids: Mutex::new(Vec::new()),
    };
    let _ = STATE.set(tray_state);

    if let Some(ts) = STATE.get() {
        add_or_modify_tray(ts, true);
    }

    sup.set_notifier(Arc::new(move |title, body| {
        let payload = Box::new((title.to_string(), body.to_string()));
        unsafe {
            let _ = PostMessageW(
                HWND(hwnd_raw as *mut _),
                WM_BALLOON,
                WPARAM(0),
                LPARAM(Box::into_raw(payload) as isize),
            );
        }
    }));

    spawn_ipc_server(Arc::clone(&sup), hwnd_raw);
    sup.spawn_watchdog();
    sup.spawn_spotify_rpc();

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    sup.stop_spotify_rpc();
}

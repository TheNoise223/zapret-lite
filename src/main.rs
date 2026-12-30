#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, RichText, Stroke, Vec2,
};

use zapret_lite::app_split::RunningAppInfo;
use zapret_lite::config::{
    default_home_layout, resolve_app_root, AppSplitMode, HomeBlockId, PresetOverride, Settings,
    SplitTunnelMode, UiMode, UpdateChannel,
};
use zapret_lite::exclusions;
use zapret_lite::ipc::{is_daemon_alive, send_request, Request, Response, StatusPayload};
use zapret_lite::lists::ListMeta;
use zapret_lite::probes::{DiagnosticsReport, ProbeMetric, ProbeStatus, StrategyProbeResult};
use zapret_lite::strategies::{builtin_strategies, StrategyMeta, StrategySource};
use zapret_lite::ui_text::{
    build_support_report, external_hosts_warning_key, human_smart_hosts_status, human_toast,
    human_warning_lines, human_youtube_status, proxy_warning_key, SimpleStateTone,
};
use zapret_lite::updater::{
    check_for_update, download_and_launch_installer, load_whats_new_state, mark_whats_new_seen,
    resolve_whats_new, save_pending_whats_new, UpdateInfo, CURRENT_VERSION,
};
use zapret_lite::win32::{spawn_sibling_exe, SingleInstanceMutex};

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Overview,
    Strategies,
    Lists,
    Settings,
    Logs,
}

enum WorkerCmd {
    RefreshStatus,
    RefreshLogs,
    Start,
    Stop,
    Restart,
    SetStrategy(String),
    SaveSettings(Settings),
    RunProbe,
    AutoTune(Option<Vec<String>>),
    CancelAutoTune,
    LoadStrategies,
    SyncStrategies,
    LoadListMeta,
    ReadList(String),
    SaveList(String, String),
    PruneAutoList,
    ClearAutoList,
    LoadRunningApps,
    ClearLogs,
    RepairDriver,
    SetAutostart(bool),
    ShutdownDaemon,
    SetLogsPolling(bool),
    CheckAppUpdate {
        silent: bool,
        channel: UpdateChannel,
    },
    InstallAppUpdate(String),
}

enum WorkerEvent {
    Status(StatusPayload),
    Logs(Vec<String>),
    Probe(DiagnosticsReport),
    AutoTune {
        results: Vec<StrategyProbeResult>,
        applied: Option<String>,
    },
    Strategies(Vec<StrategyMeta>),
    ListMeta(Vec<ListMeta>),
    ListContent {
        name: String,
        content: String,
    },
    ListSaved {
        name: String,
        entries: usize,
    },
    RunningApps(Vec<RunningAppInfo>),
    Toast(String, bool),
    UpdateChecked {
        info: UpdateInfo,
        silent: bool,
    },
    UpdateCheckError {
        error: String,
        channel: UpdateChannel,
        silent: bool,
    },
    DaemonShutdown,
    Busy(bool),
}

fn spawn_worker(ctx: egui::Context) -> (Sender<WorkerCmd>, Receiver<WorkerEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();

    std::thread::spawn(move || {
        let mut poll_logs = false;
        let mut last_poll = Instant::now() - Duration::from_secs(10);

        let send_ev = |ev: WorkerEvent| {
            let _ = ev_tx.send(ev);
            ctx.request_repaint();
        };

        let fetch_status = || match send_request(&Request::Status) {
            Ok(Response::Status(st)) => Some(st),
            _ => None,
        };

        loop {
            match cmd_rx.recv_timeout(Duration::from_millis(500)) {
                Ok(cmd) => match cmd {
                    WorkerCmd::SetLogsPolling(on) => {
                        poll_logs = on;
                    }
                    WorkerCmd::RefreshStatus => {
                        if let Some(st) = fetch_status() {
                            send_ev(WorkerEvent::Status(st));
                        }
                    }
                    WorkerCmd::RefreshLogs => {
                        if let Ok(Response::Logs { lines }) = send_request(&Request::GetLogs) {
                            send_ev(WorkerEvent::Logs(lines));
                        }
                    }
                    WorkerCmd::Start => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::Start) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast("Обход запущен".into(), false));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::Stop => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::Stop) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast("Обход остановлен".into(), false));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::Restart => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::Restart) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast("Обход перезапущен".into(), false));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::SetStrategy(id) => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::SetStrategy {
                            strategy_id: id.clone(),
                        }) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast(
                                    format!("Стратегия переключена: {id}"),
                                    false,
                                ));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::SaveSettings(settings) => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::SetSettings { settings }) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast("Настройки сохранены".into(), false));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::RunProbe => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::RunProbe) {
                            Ok(Response::Probe { report }) => {
                                send_ev(WorkerEvent::Probe(report));
                                if let Some(st) = fetch_status() {
                                    send_ev(WorkerEvent::Status(st));
                                }
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::AutoTune(strategy_ids) => {
                        // Spawn off the worker loop so status polling (progress) and cancel stay live.
                        let ev_tx_bg = ev_tx.clone();
                        let ctx_bg = ctx.clone();
                        std::thread::spawn(move || {
                            let emit = |ev: WorkerEvent| {
                                let _ = ev_tx_bg.send(ev);
                                ctx_bg.request_repaint();
                            };
                            emit(WorkerEvent::Busy(true));
                            match send_request(&Request::AutoTune { strategy_ids }) {
                                Ok(Response::AutoTuneResult {
                                    results,
                                    applied_strategy,
                                }) => {
                                    let summary = applied_strategy.as_ref().and_then(|id| {
                                        results
                                            .iter()
                                            .find(|r| &r.strategy_id == id)
                                            .map(|r| {
                                                format!(
                                                    "Лучшая стратегия: {id} ({}/{}, ср. {} мс)",
                                                    r.score,
                                                    r.max_score(),
                                                    r.average_ms.unwrap_or(0)
                                                )
                                            })
                                    });
                                    emit(WorkerEvent::AutoTune {
                                        results,
                                        applied: applied_strategy.clone(),
                                    });
                                    if let Ok(Response::Status(st)) = send_request(&Request::Status)
                                    {
                                        emit(WorkerEvent::Status(st));
                                    }
                                    let msg = summary.unwrap_or_else(|| match applied_strategy {
                                        Some(id) => format!("Автоподбор применил: {id}"),
                                        None => "Рабочая стратегия не найдена".into(),
                                    });
                                    emit(WorkerEvent::Toast(msg, false));
                                }
                                Ok(Response::Error { message }) | Err(message) => {
                                    emit(WorkerEvent::Toast(message, true));
                                }
                                _ => {}
                            }
                            emit(WorkerEvent::Busy(false));
                        });
                    }
                    WorkerCmd::CancelAutoTune => {
                        let _ = send_request(&Request::CancelAutoTune);
                        send_ev(WorkerEvent::Toast(
                            "Запрошена остановка автоподбора...".into(),
                            false,
                        ));
                    }
                    WorkerCmd::LoadStrategies => {
                        if let Ok(Response::Strategies { items }) =
                            send_request(&Request::ListStrategies)
                        {
                            send_ev(WorkerEvent::Strategies(items));
                        }
                    }
                    WorkerCmd::SyncStrategies => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::SyncStrategies) {
                            Ok(Response::SyncDone { report, items }) => {
                                send_ev(WorkerEvent::Strategies(items));
                                if let Some(st) = fetch_status() {
                                    send_ev(WorkerEvent::Status(st));
                                }
                                send_ev(WorkerEvent::Toast(
                                    format!(
                                        "Синхронизировано: {} (FV1 {}, FV2 {}, kinlay0 {}, Lua {})",
                                        report.total,
                                        report.flowseal_v1,
                                        report.flowseal_v2,
                                        report.kinlay0_v2,
                                        report.zapret2_lua
                                    ),
                                    false,
                                ));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::LoadListMeta => {
                        if let Ok(Response::Lists { items }) = send_request(&Request::ListMeta) {
                            send_ev(WorkerEvent::ListMeta(items));
                        }
                    }
                    WorkerCmd::ReadList(name) => {
                        match send_request(&Request::ReadList { name: name.clone() }) {
                            Ok(Response::ListContent { name, content }) => {
                                send_ev(WorkerEvent::ListContent { name, content });
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                    }
                    WorkerCmd::SaveList(name, content) => {
                        match send_request(&Request::WriteList { name, content }) {
                            Ok(Response::ListSaved { name, entries }) => {
                                send_ev(WorkerEvent::ListSaved { name, entries });
                                if let Ok(Response::Lists { items }) =
                                    send_request(&Request::ListMeta)
                                {
                                    send_ev(WorkerEvent::ListMeta(items));
                                }
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                    }
                    WorkerCmd::PruneAutoList => {
                        match send_request(&Request::PruneAutoList) {
                            Ok(Response::AutoListUpdated { removed, remaining }) => {
                                send_ev(WorkerEvent::Toast(
                                    format!(
                                        "Авто-список очищен от исключений: удалено {removed}, осталось {remaining}"
                                    ),
                                    false,
                                ));
                                if let Ok(Response::Lists { items }) =
                                    send_request(&Request::ListMeta)
                                {
                                    send_ev(WorkerEvent::ListMeta(items));
                                }
                                if let Ok(Response::ListContent { name, content }) =
                                    send_request(&Request::ReadList {
                                        name: "list-auto.txt".into(),
                                    })
                                {
                                    send_ev(WorkerEvent::ListContent { name, content });
                                }
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                    }
                    WorkerCmd::ClearAutoList => {
                        match send_request(&Request::ClearAutoList) {
                            Ok(Response::AutoListUpdated { removed, remaining }) => {
                                send_ev(WorkerEvent::Toast(
                                    format!(
                                        "Авто-список очищен: удалено {removed}, осталось {remaining}"
                                    ),
                                    false,
                                ));
                                if let Ok(Response::Lists { items }) =
                                    send_request(&Request::ListMeta)
                                {
                                    send_ev(WorkerEvent::ListMeta(items));
                                }
                                if let Ok(Response::ListContent { name, content }) =
                                    send_request(&Request::ReadList {
                                        name: "list-auto.txt".into(),
                                    })
                                {
                                    send_ev(WorkerEvent::ListContent { name, content });
                                }
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                    }
                    WorkerCmd::LoadRunningApps => {
                        match send_request(&Request::ListRunningApps) {
                            Ok(Response::RunningApps { items }) => {
                                send_ev(WorkerEvent::RunningApps(items));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                    }
                    WorkerCmd::ClearLogs => {
                        let _ = send_request(&Request::ClearLogs);
                        send_ev(WorkerEvent::Logs(Vec::new()));
                    }
                    WorkerCmd::RepairDriver => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::RepairDriver) {
                            Ok(Response::DriverRepaired { message }) => {
                                send_ev(WorkerEvent::Toast(message, false));
                                if let Some(st) = fetch_status() {
                                    send_ev(WorkerEvent::Status(st));
                                }
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::SetAutostart(enabled) => {
                        send_ev(WorkerEvent::Busy(true));
                        match send_request(&Request::SetAutostart { enabled }) {
                            Ok(Response::Status(st)) => {
                                send_ev(WorkerEvent::Status(st));
                                send_ev(WorkerEvent::Toast(
                                    if enabled {
                                        "Автозапуск Windows включён".into()
                                    } else {
                                        "Автозапуск Windows выключен".into()
                                    },
                                    false,
                                ));
                            }
                            Ok(Response::Error { message }) | Err(message) => {
                                send_ev(WorkerEvent::Toast(message, true));
                            }
                            _ => {}
                        }
                        send_ev(WorkerEvent::Busy(false));
                    }
                    WorkerCmd::ShutdownDaemon => {
                        let _ = send_request(&Request::Shutdown);
                        send_ev(WorkerEvent::DaemonShutdown);
                        break;
                    }
                    WorkerCmd::CheckAppUpdate { silent, channel } => {
                        if !silent {
                            send_ev(WorkerEvent::Busy(true));
                        }
                        match check_for_update(channel) {
                            Ok(info) => {
                                send_ev(WorkerEvent::UpdateChecked { info, silent });
                            }
                            Err(error) => {
                                send_ev(WorkerEvent::UpdateCheckError {
                                    error: error.clone(),
                                    channel,
                                    silent,
                                });
                                if !silent {
                                    send_ev(WorkerEvent::Toast(error, true));
                                }
                            }
                        }
                        if !silent {
                            send_ev(WorkerEvent::Busy(false));
                        }
                    }
                    WorkerCmd::InstallAppUpdate(url) => {
                        send_ev(WorkerEvent::Busy(true));
                        send_ev(WorkerEvent::Toast(
                            "Скачивание обновления zapret-lite...".into(),
                            false,
                        ));
                        match download_and_launch_installer(&url) {
                            Ok(_) => {
                                let _ = send_request(&Request::Shutdown);
                                send_ev(WorkerEvent::DaemonShutdown);
                                break;
                            }
                            Err(e) => {
                                send_ev(WorkerEvent::Toast(e, true));
                                send_ev(WorkerEvent::Busy(false));
                            }
                        }
                    }
                },
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }

            if last_poll.elapsed() >= Duration::from_secs(2) {
                last_poll = Instant::now();
                if let Some(st) = fetch_status() {
                    send_ev(WorkerEvent::Status(st));
                }
                if poll_logs {
                    if let Ok(Response::Logs { lines }) = send_request(&Request::GetLogs) {
                        send_ev(WorkerEvent::Logs(lines));
                    }
                }
            }
        }
    });

    (cmd_tx, ev_rx)
}

fn configure_fonts_and_theme(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf")
        .or_else(|_| std::fs::read(r"C:\Windows\Fonts\arial.ttf"))
    {
        fonts
            .font_data
            .insert("win_ui".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "win_ui".to_owned());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\consola.ttf") {
        fonts
            .font_data
            .insert("win_mono".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "win_mono".to_owned());
    }
    ctx.set_fonts(fonts);

    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(18, 20, 24);
    visuals.panel_fill = Color32::from_rgb(18, 20, 24);
    visuals.extreme_bg_color = Color32::from_rgb(13, 15, 19);
    visuals.widgets.noninteractive.bg_fill = Color32::from_rgb(26, 29, 35);
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(44, 49, 58));
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(33, 37, 45);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(45, 51, 62);
    visuals.widgets.active.bg_fill = Color32::from_rgb(56, 63, 77);
    visuals.selection.bg_fill = Color32::from_rgb(34, 128, 86);
    visuals.window_corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);
    ctx.style_mut(|style| {
        style.spacing.scroll = egui::style::ScrollStyle::solid();
    });
}

struct ZapretApp {
    tx: Sender<WorkerCmd>,
    rx: Receiver<WorkerEvent>,
    tab: Tab,
    status: Option<StatusPayload>,
    draft_settings: Settings,
    settings_dirty: bool,
    busy: bool,
    toast: Option<(String, bool, Instant)>,
    probe: Option<DiagnosticsReport>,
    tune_results: Vec<StrategyProbeResult>,
    tune_applied: Option<String>,
    strategies: Vec<StrategyMeta>,
    strategy_filter_source: Option<StrategySource>,
    strategy_search: String,
    lists: Vec<ListMeta>,
    selected_list: String,
    list_text: String,
    list_editable: bool,
    list_dirty: bool,
    logs: Vec<String>,
    log_filter: String,
    update_info: Option<UpdateInfo>,
    update_checking: bool,
    update_error: Option<String>,
    initial_update_checked: bool,
    whats_new_popup: Option<(String, String, String)>,
    session_hidden_warnings: std::collections::HashSet<String>,
    home_edit_mode: bool,
    daemon_gone: bool,
    app_split_manual_input: String,
    app_split_picker_open: bool,
    app_split_picker_search: String,
    running_apps: Vec<RunningAppInfo>,
    strategies_collapsed: bool,
    tune_results_collapsed: bool,
    last_split_card_h: f32,
    last_strat_header_h: f32,
    last_tune_header_h: f32,
}

impl ZapretApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        configure_fonts_and_theme(&cc.egui_ctx);
        let (tx, rx) = spawn_worker(cc.egui_ctx.clone());
        let _ = tx.send(WorkerCmd::RefreshStatus);
        let _ = tx.send(WorkerCmd::LoadStrategies);
        let _ = tx.send(WorkerCmd::LoadListMeta);
        let _ = tx.send(WorkerCmd::ReadList("list-exclude-user.txt".into()));

        let root = resolve_app_root();
        let wn_state = load_whats_new_state(&root);
        let launched_updated = std::env::args().any(|a| a == "--updated");
        let whats_new_popup = resolve_whats_new(&wn_state, launched_updated, CURRENT_VERSION);
        if whats_new_popup.is_none() && wn_state.last_seen_version.trim().is_empty() {
            mark_whats_new_seen(&root, CURRENT_VERSION);
        }

        Self {
            tx,
            rx,
            tab: Tab::Overview,
            status: None,
            draft_settings: Settings::default(),
            settings_dirty: false,
            busy: false,
            toast: None,
            probe: None,
            tune_results: Vec::new(),
            tune_applied: None,
            strategies: builtin_strategies(),
            strategy_filter_source: None,
            strategy_search: String::new(),
            lists: Vec::new(),
            selected_list: "list-exclude-user.txt".into(),
            list_text: String::new(),
            list_editable: true,
            list_dirty: false,
            logs: Vec::new(),
            log_filter: String::new(),
            update_info: None,
            update_checking: false,
            update_error: None,
            initial_update_checked: false,
            whats_new_popup,
            session_hidden_warnings: std::collections::HashSet::new(),
            home_edit_mode: false,
            daemon_gone: false,
            app_split_manual_input: String::new(),
            app_split_picker_open: false,
            app_split_picker_search: String::new(),
            running_apps: Vec::new(),
            strategies_collapsed: false,
            tune_results_collapsed: false,
            last_split_card_h: 116.0,
            last_strat_header_h: 136.0,
            last_tune_header_h: 72.0,
        }
    }

    fn request_update_check(&mut self, channel: UpdateChannel, silent: bool) {
        self.update_checking = true;
        self.update_error = None;
        let _ = self
            .tx
            .send(WorkerCmd::CheckAppUpdate { silent, channel });
    }

    fn set_update_channel(&mut self, channel: UpdateChannel) {
        if self.draft_settings.update_channel == channel {
            return;
        }
        self.draft_settings.update_channel = channel;
        self.update_info = None;
        self.update_error = None;
        let mut updated = self
            .status
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| self.draft_settings.clone());
        updated.update_channel = channel;
        let _ = self.tx.send(WorkerCmd::SaveSettings(updated));
        self.request_update_check(channel, false);
    }

    fn set_ui_mode(&mut self, mode: UiMode) {
        if self.draft_settings.ui_mode == mode {
            return;
        }
        self.draft_settings.ui_mode = mode;
        if mode == UiMode::Simple && !matches!(self.tab, Tab::Overview | Tab::Settings) {
            self.tab = Tab::Overview;
            let _ = self.tx.send(WorkerCmd::SetLogsPolling(false));
        }
        if self
            .status
            .as_ref()
            .is_some_and(|s| s.daemon_version != CURRENT_VERSION)
        {
            self.toast = Some((
                "Фоновая служба устарела — закройте её через трей («Выход»), чтобы сохранить режим."
                    .into(),
                true,
                Instant::now(),
            ));
            return;
        }
        let mut updated = self
            .status
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| self.draft_settings.clone());
        updated.ui_mode = mode;
        let _ = self.tx.send(WorkerCmd::SaveSettings(updated));
    }

    fn save_setting_now(&mut self, mutate: impl Fn(&mut Settings)) {
        mutate(&mut self.draft_settings);
        let mut updated = self
            .status
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| self.draft_settings.clone());
        mutate(&mut updated);
        let _ = self.tx.send(WorkerCmd::SaveSettings(updated));
    }

    fn is_simple_ui(&self) -> bool {
        self.draft_settings.ui_mode == UiMode::Simple
    }

    fn is_warning_hidden(&self, key: &str) -> bool {
        self.session_hidden_warnings.contains(key)
            || self.draft_settings.dismissed_warnings.iter().any(|k| k == key)
    }

    fn dismiss_warning(&mut self, key: String, persistent: bool) {
        if persistent
            && self
                .status
                .as_ref()
                .is_some_and(|s| s.daemon_version == CURRENT_VERSION)
        {
            let k = key.clone();
            self.save_setting_now(|s| {
                if !s.dismissed_warnings.iter().any(|x| x == &k) {
                    s.dismissed_warnings.push(k.clone());
                }
            });
        } else {
            self.session_hidden_warnings.insert(key);
        }
    }

    fn restore_hidden_warnings(&mut self) {
        self.session_hidden_warnings.clear();
        if !self.draft_settings.dismissed_warnings.is_empty() {
            if self
                .status
                .as_ref()
                .is_some_and(|s| s.daemon_version == CURRENT_VERSION)
            {
                self.save_setting_now(|s| s.dismissed_warnings.clear());
            } else {
                self.draft_settings.dismissed_warnings.clear();
            }
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::Status(st) => {
                    if !self.settings_dirty {
                        let prev_ui_mode = self.draft_settings.ui_mode;
                        let prev_dismissed = self.draft_settings.dismissed_warnings.clone();
                        let prev_auto_check = self.draft_settings.auto_check_updates;
                        let had_status = self.status.is_some();
                        self.draft_settings = st.settings.clone();
                        // Keep local UI preferences if an older daemon strips unknown fields.
                        if had_status && st.daemon_version != CURRENT_VERSION {
                            self.draft_settings.ui_mode = prev_ui_mode;
                            self.draft_settings.dismissed_warnings = prev_dismissed;
                            self.draft_settings.auto_check_updates = prev_auto_check;
                        }
                    }
                    if self.probe.is_none() {
                        self.probe = st.last_probe.clone();
                    }
                    if !self.initial_update_checked {
                        self.initial_update_checked = true;
                        if st.settings.auto_check_updates {
                            self.request_update_check(st.settings.update_channel, true);
                        }
                    }
                    self.status = Some(st);
                }
                WorkerEvent::Logs(lines) => self.logs = lines,
                WorkerEvent::Probe(rep) => self.probe = Some(rep),
                WorkerEvent::AutoTune { results, applied } => {
                    self.tune_applied = applied.clone();
                    self.tune_results = results;
                    if let Some(id) = applied {
                        self.draft_settings.strategy_id = id;
                    }
                }
                WorkerEvent::Strategies(items) => self.strategies = items,
                WorkerEvent::ListMeta(items) => self.lists = items,
                WorkerEvent::ListContent { name, content } => {
                    self.selected_list = name.clone();
                    self.list_text = content;
                    self.list_editable = self
                        .lists
                        .iter()
                        .find(|m| m.name == name)
                        .map(|m| m.editable)
                        .unwrap_or(true);
                    self.list_dirty = false;
                }
                WorkerEvent::ListSaved { name, entries } => {
                    self.list_dirty = false;
                    self.toast = Some((
                        format!("Сохранено: {name} ({entries} записей)"),
                        false,
                        Instant::now(),
                    ));
                }
                WorkerEvent::RunningApps(items) => {
                    self.running_apps = items;
                }
                WorkerEvent::Toast(msg, is_err) => {
                    self.toast = Some((msg, is_err, Instant::now()));
                }
                WorkerEvent::Busy(b) => self.busy = b,
                WorkerEvent::UpdateChecked { info, silent } => {
                    if info.channel != self.draft_settings.update_channel {
                        continue;
                    }
                    self.update_checking = false;
                    self.update_error = None;
                    if info.is_update_available {
                        self.toast = Some((
                            format!("Доступно обновление: {}", info.latest_tag),
                            false,
                            Instant::now(),
                        ));
                    } else if !silent {
                        self.toast = Some((
                            format!(
                                "Установлена актуальная версия ({}, канал: {})",
                                info.current_version,
                                info.channel.short_label()
                            ),
                            false,
                            Instant::now(),
                        ));
                    }
                    self.update_info = Some(info);
                }
                WorkerEvent::UpdateCheckError {
                    error,
                    channel,
                    silent,
                } => {
                    if channel != self.draft_settings.update_channel {
                        continue;
                    }
                    self.update_checking = false;
                    if !silent {
                        self.update_error = Some(error);
                    }
                }
                WorkerEvent::DaemonShutdown => {
                    self.daemon_gone = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        if let Some((_, _, at)) = &self.toast {
            if at.elapsed() > Duration::from_secs(6) {
                self.toast = None;
            }
        }
    }

    fn card<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
        Self::card_sized(ui, None, add).0
    }

    fn card_sized<R>(
        ui: &mut egui::Ui,
        exact_h: Option<f32>,
        add: impl FnOnce(&mut egui::Ui) -> R,
    ) -> (R, f32) {
        let inner_w = (ui.available_width() - 26.0).max(120.0);
        let inner_h = exact_h.map(|h| (h - 26.0).max(36.0));
        let frame_resp = egui::Frame::NONE
            .fill(Color32::from_rgb(25, 28, 34))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 47, 56)))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(12))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                if let Some(h) = inner_h {
                    ui.set_min_height(h);
                    ui.set_max_height(h);
                }
                add(ui)
            });
        (frame_resp.inner, frame_resp.response.rect.height())
    }

    fn draw_table_cell(
        ui: &mut egui::Ui,
        width: f32,
        height: f32,
        add: impl FnOnce(&mut egui::Ui),
    ) -> egui::Response {
        ui.allocate_ui_with_layout(
            Vec2::new(width, height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.set_min_width(width);
                ui.set_max_width(width);
                add(ui);
            },
        )
        .response
    }

    fn status_badge_color(st: ProbeStatus) -> Color32 {
        match st {
            ProbeStatus::Operational => Color32::from_rgb(34, 197, 94),
            ProbeStatus::Degraded => Color32::from_rgb(245, 158, 11),
            ProbeStatus::Blocked => Color32::from_rgb(239, 68, 68),
        }
    }

    fn draw_probe_row(ui: &mut egui::Ui, m: &ProbeMetric) {
        ui.label(RichText::new(&m.target).strong());
        ui.colored_label(Self::status_badge_color(m.status), m.status.label());
        ui.label(
            m.latency_ms
                .map(|ms| format!("{ms} мс"))
                .unwrap_or_else(|| "—".into()),
        );
        ui.add(
            egui::Label::new(RichText::new(&m.message).color(Color32::from_rgb(160, 168, 180)))
                .wrap(),
        );
        ui.end_row();
    }

    fn draw_probe_skeleton_row(ui: &mut egui::Ui, target: &str, busy: bool) {
        ui.label(RichText::new(target).strong());
        if busy {
            ui.colored_label(Color32::from_rgb(245, 158, 11), "Проверка...");
        } else {
            ui.label(RichText::new("Ожидание").color(Color32::from_rgb(120, 130, 145)));
        }
        ui.label(RichText::new("—").color(Color32::from_rgb(120, 130, 145)));
        ui.add(
            egui::Label::new(
                RichText::new(if busy {
                    "Выполняется запрос..."
                } else {
                    "Нажмите «Проверить сейчас»"
                })
                .color(Color32::from_rgb(120, 130, 145)),
            )
            .wrap(),
        );
        ui.end_row();
    }

    fn status_pill_sized(
        ui: &mut egui::Ui,
        label: &str,
        value: &str,
        accent: Color32,
        total_w: f32,
    ) {
        let inner_w = (total_w - 18.0).max(80.0);
        let resp = egui::Frame::NONE
            .fill(Color32::from_rgb(32, 36, 44))
            .stroke(Stroke::new(1.0_f32, accent.gamma_multiply(0.55)))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(egui::Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    ui.label(RichText::new("●").color(accent).size(10.0));
                    ui.label(RichText::new(format!("{label}:")).size(12.0).weak());
                    ui.add(egui::Label::new(RichText::new(value).size(12.0).strong()).truncate());
                });
            })
            .response;
        resp.on_hover_text(format!("{label}: {value}"));
    }

    fn render_overview_simple(&mut self, ui: &mut egui::Ui) {
        let Some(st) = self.status.clone() else {
            Self::card(ui, |ui| {
                ui.add_space(6.0);
                ui.label(RichText::new("Запускаем программу...").size(15.0).strong());
                ui.label(
                    RichText::new(
                        "Подождите пару секунд. Если окно не обновится, закройте и откройте программу от имени администратора.",
                    )
                    .size(12.5)
                    .weak(),
                );
                ui.add_space(6.0);
            });
            return;
        };

        let all_warnings = human_warning_lines(&st);
        let mut hidden_warnings = 0usize;
        let mut dismiss_target: Option<(String, bool)> = None;
        for (idx, w) in all_warnings.iter().enumerate() {
            if self.is_warning_hidden(&w.key) {
                hidden_warnings += 1;
                continue;
            }
            let (bg, border, text_col) = if w.is_error {
                (
                    Color32::from_rgb(55, 24, 28),
                    Color32::from_rgb(239, 68, 68),
                    Color32::from_rgb(252, 165, 165),
                )
            } else {
                (
                    Color32::from_rgb(54, 42, 18),
                    Color32::from_rgb(245, 158, 11),
                    Color32::from_rgb(253, 224, 71),
                )
            };
            let inner_w = (ui.available_width() - 22.0).max(120.0);
            egui::Frame::NONE
                .fill(bg)
                .stroke(Stroke::new(1.0_f32, border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(11))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        let actions_w = if w.show_repair { 175.0 } else { 76.0 };
                        let stack_actions = inner_w < actions_w + 190.0;
                        if !stack_actions {
                            ui.vertical(|ui| {
                                ui.set_max_width((inner_w - actions_w).max(140.0));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("⚠ {}", w.text))
                                            .color(text_col)
                                            .size(12.8),
                                    )
                                    .wrap(),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .small_button("Скрыть")
                                        .on_hover_text("Скрыть это предупреждение")
                                        .clicked()
                                    {
                                        dismiss_target = Some((w.key.clone(), w.persistent));
                                    }
                                    if w.show_repair
                                        && ui
                                            .add_enabled(!self.busy, egui::Button::new("Исправить"))
                                            .clicked()
                                    {
                                        let _ = self.tx.send(WorkerCmd::RepairDriver);
                                    }
                                },
                            );
                        } else {
                            ui.vertical(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("⚠ {}", w.text))
                                            .color(text_col)
                                            .size(12.8),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    if w.show_repair
                                        && ui
                                            .add_enabled(!self.busy, egui::Button::new("Исправить"))
                                            .clicked()
                                    {
                                        let _ = self.tx.send(WorkerCmd::RepairDriver);
                                    }
                                    if ui.small_button("Скрыть").clicked() {
                                        dismiss_target = Some((w.key.clone(), w.persistent));
                                    }
                                });
                            });
                        }
                    });
                    if let Some(details) = &w.details {
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new(
                            RichText::new("Подробнее").size(11.5).color(text_col),
                        )
                        .id_salt(format!("simple_warn_detail_{idx}"))
                        .default_open(false)
                        .show(ui, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(details).monospace().size(11.0).weak(),
                                )
                                .wrap(),
                            );
                        });
                    }
                });
            ui.add_space(8.0);
        }
        if let Some((key, persistent)) = dismiss_target {
            self.dismiss_warning(key, persistent);
        }

        // Hero status card (adapts between side-by-side and stacked layout on narrow windows)
        let inner_w = (ui.available_width() - 38.0).max(120.0);
        egui::Frame::NONE
            .fill(Color32::from_rgb(25, 28, 34))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(48, 54, 66)))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);

                let degraded_any = self.probe.as_ref().is_some_and(|rep| {
                    let (yt_st, _, _) = human_youtube_status(rep);
                    yt_st != ProbeStatus::Operational
                        || rep.discord.status != ProbeStatus::Operational
                });

                let (dot_color, headline, subtitle) = if st.auto_tune_running {
                    (
                        Color32::from_rgb(245, 158, 11),
                        "Подбираем рабочий вариант...",
                        "Это займёт минуту. Не закрывайте программу.",
                    )
                } else if !st.running {
                    (
                        Color32::from_rgb(148, 163, 184),
                        "Защита выключена",
                        "Нажмите «Включить», чтобы YouTube и Discord открывались.",
                    )
                } else if degraded_any {
                    (
                        Color32::from_rgb(245, 158, 11),
                        "Включено, но есть проблемы",
                        "Нажмите «Подобрать автоматически» — программа найдёт рабочий вариант.",
                    )
                } else {
                    (
                        Color32::from_rgb(34, 197, 94),
                        "Защита включена",
                        "Если какой-то сайт не грузится, нажмите «Подобрать автоматически».",
                    )
                };

                let (btn_label, btn_fill) = if st.running {
                    ("Выключить", Color32::from_rgb(127, 29, 29))
                } else {
                    ("Включить", Color32::from_rgb(22, 101, 52))
                };
                let draw_toggle_btn = |ui: &mut egui::Ui, min_w: f32, busy: bool| {
                    ui.add_enabled(
                        !busy,
                        egui::Button::new(
                            RichText::new(btn_label)
                                .size(15.0)
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(btn_fill)
                        .min_size(Vec2::new(min_w, 40.0)),
                    )
                    .clicked()
                };

                let mut toggle_clicked = false;
                if inner_w >= 500.0 {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((inner_w - 170.0).max(160.0));
                            ui.horizontal_wrapped(|ui| {
                                ui.label(RichText::new("●").color(dot_color).size(22.0));
                                ui.label(RichText::new(headline).size(21.0).strong());
                            });
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(subtitle)
                                        .size(13.0)
                                        .color(Color32::from_rgb(165, 174, 188)),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            toggle_clicked = draw_toggle_btn(ui, 144.0, self.busy);
                        });
                    });
                } else {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("●").color(dot_color).size(22.0));
                        ui.label(RichText::new(headline).size(20.0).strong());
                    });
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(subtitle)
                                .size(13.0)
                                .color(Color32::from_rgb(165, 174, 188)),
                        )
                        .wrap(),
                    );
                    ui.add_space(10.0);
                    toggle_clicked = draw_toggle_btn(ui, inner_w.min(220.0), self.busy);
                }
                if toggle_clicked {
                    let _ = self.tx.send(if st.running {
                        WorkerCmd::Stop
                    } else {
                        WorkerCmd::Start
                    });
                }

                if st.auto_tune_running && st.auto_tune_total > 0 {
                    ui.add_space(12.0);
                    let frac =
                        (st.auto_tune_done as f32 / st.auto_tune_total as f32).clamp(0.0, 1.0);
                    let text = format!(
                        "Проверено вариантов: {} из {}",
                        st.auto_tune_done, st.auto_tune_total
                    );
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .text(text)
                                .desired_width((ui.available_width() - 115.0).max(150.0)),
                        );
                        if ui.button("Остановить").clicked() {
                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                        }
                    });
                }

                ui.add_space(14.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                    if st.auto_tune_running {
                        if ui
                            .add(
                                egui::Button::new("Остановить подбор")
                                    .min_size(Vec2::new(0.0, 30.0)),
                            )
                            .clicked()
                        {
                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                        }
                    } else if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new("Подобрать автоматически")
                                .min_size(Vec2::new(0.0, 30.0)),
                        )
                        .on_hover_text("Программа сама проверит разные варианты и включит лучший")
                        .clicked()
                    {
                        let _ = self.tx.send(WorkerCmd::AutoTune(None));
                    }

                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new("Проверить сайты").min_size(Vec2::new(0.0, 30.0)),
                        )
                        .clicked()
                    {
                        let _ = self.tx.send(WorkerCmd::RunProbe);
                    }

                    if ui
                        .add_enabled(
                            !self.busy,
                            egui::Button::new("Перезапустить").min_size(Vec2::new(0.0, 30.0)),
                        )
                        .clicked()
                    {
                        let _ = self.tx.send(WorkerCmd::Restart);
                    }
                });
            });

        ui.add_space(12.0);

        // Simple 3-service check card (YouTube, Discord, Telegram — X removed)
        Self::card(ui, |ui| {
            ui.label(RichText::new("Как работают сайты").size(15.5).strong());
            ui.add_space(8.0);

            let rows: Vec<(&str, Option<(ProbeStatus, &str, String)>)> = match &self.probe {
                Some(rep) => {
                    let yt = human_youtube_status(rep);
                    vec![
                        ("YouTube (видео)", Some(yt)),
                        (
                            "Discord (чат и звонки)",
                            Some((
                                rep.discord.status,
                                rep.discord.status.simple_label(),
                                rep.discord.message.clone(),
                            )),
                        ),
                        (
                            "Telegram",
                            Some((
                                rep.telegram.status,
                                rep.telegram.status.simple_label(),
                                rep.telegram.message.clone(),
                            )),
                        ),
                    ]
                }
                None => vec![
                    ("YouTube (видео)", None),
                    ("Discord (чат и звонки)", None),
                    ("Telegram", None),
                ],
            };

            let mut any_bad = false;
            for (idx, (site, state)) in rows.iter().enumerate() {
                if idx > 0 {
                    ui.separator();
                }
                let row_resp = ui
                    .horizontal(|ui| {
                        ui.label(RichText::new(*site).size(13.5));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            match state {
                                Some((status, text, _)) => {
                                    if *status != ProbeStatus::Operational {
                                        any_bad = true;
                                    }
                                    let col = Self::status_badge_color(*status);
                                    ui.colored_label(
                                        col,
                                        RichText::new(*text).size(13.5).strong(),
                                    );
                                    ui.label(RichText::new("●").color(col).size(11.0));
                                }
                                None => {
                                    let (col, text) = if self.busy {
                                        (Color32::from_rgb(245, 158, 11), "Проверяем...")
                                    } else {
                                        (Color32::from_rgb(130, 140, 156), "Не проверялось")
                                    };
                                    ui.colored_label(col, RichText::new(text).size(13.0));
                                }
                            }
                        });
                    })
                    .response;
                if let Some((_, _, detail)) = state {
                    if !detail.is_empty() {
                        row_resp.on_hover_text(detail);
                    }
                }
            }

            if any_bad {
                ui.add_space(8.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Не всё открывается? Нажмите «Подобрать автоматически» выше.",
                        )
                        .size(12.2)
                        .color(Color32::from_rgb(253, 224, 71)),
                    )
                    .wrap(),
                );
            } else if self.probe.is_none() && !self.busy {
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Нажмите «Проверить сайты», чтобы увидеть, что открывается.")
                        .size(12.0)
                        .weak(),
                );
            }
        });

        ui.add_space(12.0);
        Self::card(ui, |ui| {
            self.render_updates_section_simple(ui, "home_simple_update_notes");
        });

        if hidden_warnings > 0 {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("Скрыто предупреждений: {hidden_warnings}"))
                        .size(11.5)
                        .weak(),
                );
                if ui.small_button("Показать").clicked() {
                    self.restore_hidden_warnings();
                }
            });
        }
    }

    fn render_overview(&mut self, ui: &mut egui::Ui) {
        if self.is_simple_ui() {
            self.render_overview_simple(ui);
            return;
        }
        let Some(st) = self.status.clone() else {
            Self::card(ui, |ui| {
                ui.label("Подключение к службе zapret-lite-svc...");
            });
            return;
        };

        let mut critical_warnings: Vec<(String, String)> = Vec::new();
        if st.daemon_version != CURRENT_VERSION {
            let found = if st.daemon_version.is_empty() {
                "старее 1.9.0".to_string()
            } else {
                format!("v{}", st.daemon_version)
            };
            critical_warnings.push((
                format!("daemon_outdated:{}", st.daemon_version),
                format!(
                    "Запущена старая версия службы zapret-lite-svc ({found}, GUI v{CURRENT_VERSION}). Завершите службу через трей («Выход») и откройте программу заново, иначе новые настройки интерфейса не сохранятся."
                ),
            ));
        }
        if !st.elevated {
            critical_warnings.push((
                "no_elevation".into(),
                "Нет прав администратора (нужен UAC для драйвера WinDivert и hosts)".into(),
            ));
        }
        if st.running && !st.windivert_running {
            critical_warnings.push((
                "windivert_down".into(),
                "Драйвер WinDivert не активен — воспользуйтесь «Починить драйвер» в Настройках"
                    .into(),
            ));
        }
        if let Some(err) = &st.last_error {
            critical_warnings.push((
                format!("last_error:{err}"),
                format!("Ошибка службы: {err}"),
            ));
        }
        let ext_key = (!st.external_hosts_warnings.is_empty())
            .then(|| external_hosts_warning_key(&st.external_hosts_warnings));
        let proxy_key = st.system_proxy_warning.as_deref().map(proxy_warning_key);

        let hidden_warnings_adv = critical_warnings
            .iter()
            .filter(|(k, _)| self.is_warning_hidden(k))
            .count()
            + usize::from(ext_key.as_deref().is_some_and(|k| self.is_warning_hidden(k)))
            + usize::from(proxy_key.as_deref().is_some_and(|k| self.is_warning_hidden(k)));

        // Top bar of "Главное" with Customize toggle
        ui.horizontal(|ui| {
            ui.label(RichText::new("Главное").size(16.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let btn_text = if self.home_edit_mode {
                    "Готово"
                } else {
                    "Настроить"
                };
                if ui.selectable_label(self.home_edit_mode, btn_text).clicked() {
                    self.home_edit_mode = !self.home_edit_mode;
                }
                if hidden_warnings_adv > 0
                    && ui
                        .small_button(format!("Показать предупреждения ({hidden_warnings_adv})"))
                        .clicked()
                {
                    self.restore_hidden_warnings();
                }
            });
        });
        ui.add_space(6.0);

        // Collapsible constructor panel at the top of "Главное"
        if self.home_edit_mode {
            let mut layout_changed = false;
            Self::card(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Конструктор вкладки «Главное»")
                            .size(14.5)
                            .strong(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Сбросить по умолчанию").clicked() {
                            self.draft_settings.home_layout = default_home_layout();
                            layout_changed = true;
                        }
                    });
                });
                ui.add_space(6.0);
                let len = self.draft_settings.home_layout.len();
                let mut swap_pair: Option<(usize, usize)> = None;
                for idx in 0..len {
                    ui.horizontal(|ui| {
                        let block = &mut self.draft_settings.home_layout[idx];
                        if ui
                            .checkbox(&mut block.visible, block.id.label())
                            .changed()
                        {
                            layout_changed = true;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(idx + 1 < len, egui::Button::new("↓"))
                                .clicked()
                            {
                                swap_pair = Some((idx, idx + 1));
                            }
                            if ui.add_enabled(idx > 0, egui::Button::new("↑")).clicked() {
                                swap_pair = Some((idx, idx - 1));
                            }
                            let mode_label = if block.compact {
                                "Компактный"
                            } else {
                                "Подробный"
                            };
                            if ui.button(mode_label).clicked() {
                                block.compact = !block.compact;
                                layout_changed = true;
                            }
                        });
                    });
                }
                if let Some((a, b)) = swap_pair {
                    self.draft_settings.home_layout.swap(a, b);
                    layout_changed = true;
                }
            });
            if layout_changed {
                let _ = self
                    .tx
                    .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
            }
            ui.add_space(10.0);
        }

        // Critical warnings banner (always visible when something needs immediate attention)
        let visible_critical: Vec<(String, String)> = critical_warnings
            .into_iter()
            .filter(|(k, _)| !self.is_warning_hidden(k))
            .collect();
        if !visible_critical.is_empty() {
            let inner_w = (ui.available_width() - 22.0).max(120.0);
            let mut hide_critical = false;
            egui::Frame::NONE
                .fill(Color32::from_rgb(55, 24, 28))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(239, 68, 68)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((inner_w - 76.0).max(140.0));
                            for (_, w) in &visible_critical {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(format!("⚠ {w}"))
                                            .color(Color32::from_rgb(252, 165, 165)),
                                    )
                                    .wrap(),
                                );
                            }
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if ui
                                .small_button("Скрыть")
                                .on_hover_text("Скрыть до перезапуска окна")
                                .clicked()
                            {
                                hide_critical = true;
                            }
                        });
                    });
                });
            if hide_critical {
                for (k, _) in visible_critical {
                    self.dismiss_warning(k, false);
                }
            }
            ui.add_space(8.0);
        }

        if let Some(key) = ext_key.filter(|k| !self.is_warning_hidden(k)) {
            let inner_w = (ui.available_width() - 22.0).max(120.0);
            let mut hide_ext = false;
            egui::Frame::NONE
                .fill(Color32::from_rgb(54, 42, 18))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(245, 158, 11)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((inner_w - 76.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "⚠ Внешние записи в файле hosts ({} шт.) вне секций zapret-lite — пересекаются с включёнными пресетами исключений (файл не изменяется автоматически):",
                                        st.external_hosts_warnings.len()
                                    ))
                                    .color(Color32::from_rgb(253, 224, 71))
                                    .strong(),
                                )
                                .wrap(),
                            );
                            let preview: Vec<&str> = st
                                .external_hosts_warnings
                                .iter()
                                .take(5)
                                .map(String::as_str)
                                .collect();
                            let extra = st.external_hosts_warnings.len().saturating_sub(5);
                            let summary = if extra > 0 {
                                format!("{} (+ ещё {})", preview.join(", "), extra)
                            } else {
                                preview.join(", ")
                            };
                            ui.add(
                                egui::Label::new(
                                    RichText::new(summary)
                                        .monospace()
                                        .size(11.5)
                                        .color(Color32::from_rgb(254, 240, 138)),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if ui
                                .small_button("Скрыть")
                                .on_hover_text("Скрыть это предупреждение")
                                .clicked()
                            {
                                hide_ext = true;
                            }
                        });
                    });
                });
            if hide_ext {
                self.dismiss_warning(key, true);
            }
            ui.add_space(8.0);
        }

        if let (Some(proxy_warn), Some(key)) = (
            &st.system_proxy_warning,
            proxy_key.filter(|k| !self.is_warning_hidden(k)),
        ) {
            let inner_w = (ui.available_width() - 22.0).max(120.0);
            let mut hide_proxy = false;
            egui::Frame::NONE
                .fill(Color32::from_rgb(54, 42, 18))
                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(245, 158, 11)))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::same(10))
                .show(ui, |ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.set_max_width((inner_w - 76.0).max(140.0));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!("⚠ {proxy_warn}"))
                                        .color(Color32::from_rgb(253, 224, 71))
                                        .size(12.0),
                                )
                                .wrap(),
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            if ui
                                .small_button("Скрыть")
                                .on_hover_text("Скрыть это предупреждение")
                                .clicked()
                            {
                                hide_proxy = true;
                            }
                        });
                    });
                });
            if hide_proxy {
                self.dismiss_warning(key, true);
            }
            ui.add_space(8.0);
        }

        // Render visible blocks in user-configured order
        let layout = self.draft_settings.home_layout.clone();
        let mut rendered_any = false;
        for block in layout {
            if !block.visible {
                continue;
            }
            if rendered_any {
                ui.add_space(10.0);
            }
            rendered_any = true;
            match block.id {
                HomeBlockId::Status => {
                    Self::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            let (dot_color, title) = if st.auto_tune_running {
                                (Color32::from_rgb(245, 158, 11), "Автоподбор стратегии...")
                            } else if st.running {
                                (Color32::from_rgb(34, 197, 94), "Обход активен")
                            } else {
                                (Color32::from_rgb(148, 163, 184), "Обход остановлен")
                            };
                            ui.label(RichText::new("●").color(dot_color).size(20.0));
                            ui.label(RichText::new(title).size(20.0).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(!self.busy, egui::Button::new("Перезапустить"))
                                        .clicked()
                                    {
                                        let _ = self.tx.send(WorkerCmd::Restart);
                                    }
                                    let (btn_label, btn_fill) = if st.running {
                                        ("Выключить", Color32::from_rgb(127, 29, 29))
                                    } else {
                                        ("Включить", Color32::from_rgb(22, 101, 52))
                                    };
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            egui::Button::new(
                                                RichText::new(btn_label)
                                                    .strong()
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(btn_fill),
                                        )
                                        .clicked()
                                    {
                                        let _ = self.tx.send(if st.running {
                                            WorkerCmd::Stop
                                        } else {
                                            WorkerCmd::Start
                                        });
                                    }
                                },
                            );
                        });
                        if !block.compact {
                            ui.add_space(10.0);
                            let gap = 8.0;
                            let avail_w = ui.available_width();
                            let pills = [
                                (
                                    "Стратегия",
                                    st.strategy_id.as_str(),
                                    if st.running {
                                        Color32::from_rgb(34, 197, 94)
                                    } else {
                                        Color32::from_rgb(148, 163, 184)
                                    },
                                ),
                                (
                                    "Режим фильтрации",
                                    st.settings.split_tunnel_mode.short_label(),
                                    Color32::from_rgb(56, 189, 248),
                                ),
                                (
                                    "YouTubeThrottle",
                                    st.youtube_throttle_status.as_str(),
                                    if st.settings.youtube_throttle_enabled {
                                        Color32::from_rgb(34, 197, 94)
                                    } else {
                                        Color32::from_rgb(148, 163, 184)
                                    },
                                ),
                                (
                                    "SmartHosts",
                                    st.smart_hosts_status.as_str(),
                                    if !st.settings.smart_hosts_enabled {
                                        Color32::from_rgb(148, 163, 184)
                                    } else if st.smart_hosts_active {
                                        Color32::from_rgb(34, 197, 94)
                                    } else {
                                        Color32::from_rgb(245, 158, 11)
                                    },
                                ),
                            ];
                            if avail_w < 460.0 {
                                for (i, (lbl, val, acc)) in pills.iter().enumerate() {
                                    if i > 0 {
                                        ui.add_space(6.0);
                                    }
                                    Self::status_pill_sized(ui, lbl, val, *acc, avail_w);
                                }
                            } else {
                                let pill_w = ((avail_w - gap) / 2.0).max(140.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    Self::status_pill_sized(
                                        ui, pills[0].0, pills[0].1, pills[0].2, pill_w,
                                    );
                                    Self::status_pill_sized(
                                        ui, pills[1].0, pills[1].1, pills[1].2, pill_w,
                                    );
                                });
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    Self::status_pill_sized(
                                        ui, pills[2].0, pills[2].1, pills[2].2, pill_w,
                                    );
                                    Self::status_pill_sized(
                                        ui, pills[3].0, pills[3].1, pills[3].2, pill_w,
                                    );
                                });
                            }
                        }
                    });
                }
                HomeBlockId::QuickStrategy => {
                    Self::card(ui, |ui| {
                        let avail_w = ui.available_width();
                        let combo_w = if avail_w < 540.0 {
                            (avail_w - 16.0).clamp(160.0, 360.0)
                        } else {
                            (avail_w - 350.0).clamp(140.0, 380.0)
                        };
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new("Быстрый выбор стратегии").strong());
                            let mut selected_id = st.strategy_id.clone();
                            egui::ComboBox::from_id_salt("home_quick_strategy")
                                .selected_text(&selected_id)
                                .width(combo_w)
                                .show_ui(ui, |ui| {
                                    for meta in &self.strategies {
                                        if ui
                                            .selectable_value(
                                                &mut selected_id,
                                                meta.id.clone(),
                                                format!("{} [{:?}]", meta.name, meta.engine),
                                            )
                                            .changed()
                                        {
                                            let _ = self
                                                .tx
                                                .send(WorkerCmd::SetStrategy(selected_id.clone()));
                                        }
                                    }
                                });
                            if ui
                                .add_enabled(
                                    !self.busy,
                                    egui::Button::new("Автоподбор (быстрый)"),
                                )
                                .clicked()
                            {
                                let _ = self.tx.send(WorkerCmd::AutoTune(None));
                            }
                        });
                        if !block.compact {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(format!(
                                    "Доступно стратегий: {}  •  Режим: {}  •  Авто-список: {}",
                                    st.strategies_count,
                                    st.settings.split_tunnel_mode.label(),
                                    if st.settings.auto_hostlist_enabled {
                                        "вкл"
                                    } else {
                                        "выкл"
                                    }
                                ))
                                .size(12.0)
                                .weak(),
                            );
                        }
                    });
                }
                HomeBlockId::Probes => {
                    Self::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Проверка доступности").size(15.0).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            egui::Button::new("Проверить сейчас"),
                                        )
                                        .clicked()
                                    {
                                        let _ = self.tx.send(WorkerCmd::RunProbe);
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        let details_col_w = (ui.available_width() - 350.0).max(140.0);
                        egui::Grid::new("probe_grid")
                            .num_columns(4)
                            .striped(true)
                            .spacing([14.0, 6.0])
                            .max_col_width(details_col_w)
                            .show(ui, |ui| {
                                ui.label(RichText::new("Сервис").weak());
                                ui.label(RichText::new("Статус").weak());
                                ui.label(RichText::new("Отклик").weak());
                                ui.label(RichText::new("Подробности").weak());
                                ui.end_row();
                                if let Some(rep) = &self.probe {
                                    Self::draw_probe_row(ui, &rep.youtube);
                                    if let Some(gv) = &rep.googlevideo {
                                        Self::draw_probe_row(ui, gv);
                                    } else {
                                        Self::draw_probe_skeleton_row(
                                            ui,
                                            "YouTube GGC (googlevideo)",
                                            self.busy,
                                        );
                                    }
                                    Self::draw_probe_row(ui, &rep.discord);
                                    if !block.compact {
                                        Self::draw_probe_row(ui, &rep.discord_voice);
                                        Self::draw_probe_row(ui, &rep.telegram);
                                        Self::draw_probe_row(ui, &rep.cloudflare);
                                    }
                                    if let Some(m) = &rep.malw_link {
                                        Self::draw_probe_row(ui, m);
                                    } else {
                                        Self::draw_probe_skeleton_row(
                                            ui,
                                            "MALW.link (SmartHosts)",
                                            self.busy,
                                        );
                                    }
                                    if let Some(g) = &rep.geohide {
                                        Self::draw_probe_row(ui, g);
                                    } else {
                                        Self::draw_probe_skeleton_row(
                                            ui,
                                            "GeoHide (SmartHosts)",
                                            self.busy,
                                        );
                                    }
                                    if !block.compact {
                                        for c in &rep.canaries {
                                            let mut tagged = c.clone();
                                            tagged.target = format!("Канарейка: {}", c.target);
                                            Self::draw_probe_row(ui, &tagged);
                                        }
                                    }
                                } else {
                                    let targets: &[&str] = if block.compact {
                                        &[
                                            "YouTube (deep 48 KB)",
                                            "YouTube GGC (googlevideo)",
                                            "Discord Gateway",
                                            "MALW.link (SmartHosts)",
                                            "GeoHide (SmartHosts)",
                                        ]
                                    } else {
                                        &[
                                            "YouTube (deep 48 KB)",
                                            "YouTube GGC (googlevideo)",
                                            "Discord Gateway",
                                            "Discord Voice",
                                            "Telegram Web",
                                            "Cloudflare",
                                            "MALW.link (SmartHosts)",
                                            "GeoHide (SmartHosts)",
                                        ]
                                    };
                                    for target in targets {
                                        Self::draw_probe_skeleton_row(ui, target, self.busy);
                                    }
                                }
                            });
                    });
                }
                HomeBlockId::Updates => {
                    Self::card(ui, |ui| {
                        self.render_updates_section(ui, "home_update_channel", block.compact);
                    });
                }
                HomeBlockId::Telemetry => {
                    Self::card(ui, |ui| {
                        let muted = Color32::from_rgb(140, 150, 165);
                        let pid_str = st
                            .pid
                            .map(|p| format!("{} (PID {p})", st.engine))
                            .unwrap_or_else(|| st.engine.clone());
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Движок: {}  •  Аптайм: {}  •  Память: {:.1} / {:.1} МБ",
                                    pid_str,
                                    format_uptime(st.uptime_secs),
                                    st.engine_ws_mb,
                                    st.daemon_ws_mb,
                                ))
                                .size(12.0)
                                .color(muted),
                            )
                            .wrap(),
                        );
                        if !block.compact {
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "WinDivert: {}  •  Права: {}  •  Watchdog: {}  •  Программы: {}  •  Стратегий: {}",
                                        if st.windivert_running {
                                            "активен"
                                        } else {
                                            "остановлен"
                                        },
                                        if st.elevated {
                                            "администратор"
                                        } else {
                                            "обычные"
                                        },
                                        st.watchdog_status,
                                        if st.app_split_status.is_empty() {
                                            st.settings.app_split_mode.label()
                                        } else {
                                            &st.app_split_status
                                        },
                                        st.strategies_count,
                                    ))
                                    .size(12.0)
                                    .color(muted),
                                )
                                .wrap(),
                            );
                        }
                    });
                }
                HomeBlockId::MiniLogs => {
                    Self::card(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Мини-логи службы").strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button("Обновить").clicked() {
                                        let _ = self.tx.send(WorkerCmd::RefreshLogs);
                                    }
                                },
                            );
                        });
                        ui.add_space(4.0);
                        let limit = if block.compact { 5 } else { 12 };
                        if self.logs.is_empty() {
                            ui.label(
                                RichText::new("Логи ещё не загружены — нажмите «Обновить».")
                                    .size(11.5)
                                    .weak(),
                            );
                        } else {
                            let start = self.logs.len().saturating_sub(limit);
                            for line in &self.logs[start..] {
                                ui.add(
                                    egui::Label::new(RichText::new(line).monospace().size(11.5))
                                        .wrap(),
                                );
                            }
                        }
                    });
                }
            }
        }
        if !rendered_any {
            Self::card(ui, |ui| {
                ui.label(
                    RichText::new(
                        "Все блоки скрыты. Нажмите «Настроить» в правом верхнем углу, чтобы вернуть нужные.",
                    )
                    .weak(),
                );
            });
        }
    }

    fn render_strategies_card(
        &mut self,
        ui: &mut egui::Ui,
        filtered: &[StrategyMeta],
        exact_h: Option<f32>,
        allow_collapse: bool,
    ) {
        let collapsed = allow_collapse && self.strategies_collapsed;
        let card_h = if collapsed { None } else { exact_h };
        let mut measured_header_h: Option<f32> = None;

        Self::card_sized(ui, card_h, |ui| {
            let header_top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!(
                        "Стратегии ({} / {})",
                        filtered.len(),
                        self.strategies.len()
                    ))
                    .size(15.0)
                    .strong(),
                );
                if allow_collapse {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let lbl = if collapsed {
                            "▸ Развернуть"
                        } else {
                            "▾ Свернуть"
                        };
                        if ui.small_button(lbl).clicked() {
                            self.strategies_collapsed = !self.strategies_collapsed;
                        }
                    });
                }
            });

            if collapsed {
                return;
            }

            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                let all_count = self.strategies.len();
                if ui
                    .add_enabled(
                        !self.busy && all_count > 0,
                        egui::Button::new(format!("Автоподбор (все {all_count})")),
                    )
                    .clicked()
                {
                    let ids: Vec<String> = self.strategies.iter().map(|m| m.id.clone()).collect();
                    let _ = self.tx.send(WorkerCmd::AutoTune(Some(ids)));
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Автоподбор (быстрый)"))
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::AutoTune(None));
                }
                if ui
                    .add_enabled(
                        !self.busy && !filtered.is_empty(),
                        egui::Button::new("Проверить фильтр"),
                    )
                    .clicked()
                {
                    let ids: Vec<String> = filtered.iter().map(|m| m.id.clone()).collect();
                    let _ = self.tx.send(WorkerCmd::AutoTune(Some(ids)));
                }
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Синхронизировать с GitHub"))
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::SyncStrategies);
                }
            });
            if let Some(st) = &self.status {
                if st.auto_tune_running && st.auto_tune_total > 0 {
                    ui.add_space(6.0);
                    let frac =
                        (st.auto_tune_done as f32 / st.auto_tune_total as f32).clamp(0.0, 1.0);
                    let text = match &st.auto_tune_current {
                        Some(cur) => {
                            format!("{} / {} · {cur}", st.auto_tune_done, st.auto_tune_total)
                        }
                        None => format!("{} / {}", st.auto_tune_done, st.auto_tune_total),
                    };
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::ProgressBar::new(frac)
                                .text(text)
                                .desired_width((ui.available_width() - 105.0).max(120.0)),
                        );
                        if ui.button("Остановить").clicked() {
                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                        }
                    });
                }
            }
            ui.add_space(6.0);

            ui.horizontal_wrapped(|ui| {
                if ui
                    .selectable_label(self.strategy_filter_source.is_none(), "Все")
                    .clicked()
                {
                    self.strategy_filter_source = None;
                }
                for src in StrategySource::ALL {
                    let count = self.strategies.iter().filter(|m| m.source == src).count();
                    let label = format!("{} ({count})", src.label());
                    if ui
                        .selectable_label(self.strategy_filter_source == Some(src), label)
                        .clicked()
                    {
                        self.strategy_filter_source = Some(src);
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Поиск:");
                let search_w = ui.available_width().max(100.0);
                ui.add(
                    egui::TextEdit::singleline(&mut self.strategy_search)
                        .hint_text("Фильтр по названию или ID стратегии...")
                        .desired_width(search_w),
                );
            });
            ui.add_space(6.0);
            measured_header_h = Some(ui.cursor().top() - header_top + 26.0);

            let list_h = if exact_h.is_some() {
                ui.available_height().max(90.0)
            } else {
                260.0
            };

            let scroll_reserve = ui.spacing().scroll.allocated_width() + 4.0;
            egui::ScrollArea::vertical()
                .id_salt("strategies_scroll")
                .auto_shrink([false, false])
                .max_height(list_h)
                .show(ui, |ui| {
                    let row_w = (ui.available_width() - scroll_reserve).max(160.0);
                    let row_h = 20.0_f32;
                    let badges_w = 156.0_f32.min(row_w * 0.42);
                    let left_w = (row_w - badges_w - 6.0).max(80.0);
                    for (idx, meta) in filtered.iter().enumerate() {
                        let selected = self.draft_settings.strategy_id == meta.id;
                        let mut row_clicked = false;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let row_rect = egui::Rect::from_min_size(
                                ui.cursor().min,
                                Vec2::new(row_w, row_h),
                            );
                            if idx % 2 == 1 {
                                ui.painter()
                                    .rect_filled(row_rect, 2.0, Color32::from_rgb(31, 35, 43));
                            }
                            ui.allocate_ui_with_layout(
                                Vec2::new(left_w, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.set_max_width(left_w);
                                    if ui
                                        .add_enabled(
                                            !self.busy,
                                            egui::RadioButton::new(selected, ""),
                                        )
                                        .clicked()
                                    {
                                        row_clicked = true;
                                    }
                                    let lbl_resp = ui
                                        .add(
                                            egui::Label::new(&meta.name)
                                                .truncate()
                                                .sense(egui::Sense::click()),
                                        )
                                        .on_hover_text(&meta.name);
                                    if lbl_resp.clicked() && !self.busy {
                                        row_clicked = true;
                                    }
                                },
                            );
                            ui.allocate_ui_with_layout(
                                Vec2::new(badges_w, row_h),
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(meta.source.label())
                                                .small()
                                                .color(Color32::from_rgb(145, 155, 170)),
                                        )
                                        .truncate(),
                                    );
                                    ui.label(
                                        RichText::new(format!("[{}]", meta.engine.label()))
                                            .monospace()
                                            .small()
                                            .color(Color32::from_rgb(120, 175, 255)),
                                    );
                                },
                            );
                        });
                        if row_clicked {
                            self.draft_settings.strategy_id = meta.id.clone();
                            let _ = self.tx.send(WorkerCmd::SetStrategy(meta.id.clone()));
                        }
                    }
                });
        });

        if let Some(h) = measured_header_h {
            if (h - self.last_strat_header_h).abs() > 1.0 {
                self.last_strat_header_h = h;
                ui.ctx().request_repaint();
            }
        }
    }

    fn render_split_tunnel_card(&mut self, ui: &mut egui::Ui) -> f32 {
        let (_, card_h) = Self::card_sized(ui, None, |ui| {
            ui.label(
                RichText::new("Режим фильтрации и игровые порты")
                    .size(15.0)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Выберите, к какому трафику применять обход. «Только домены» безопаснее для обычных программ (Spotify, Steam и др.).",
                    )
                    .small()
                    .weak(),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for mode in SplitTunnelMode::ALL {
                    if ui
                        .radio_value(&mut self.draft_settings.split_tunnel_mode, mode, mode.label())
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label("TCP порты игр:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.draft_settings.game_filter_tcp)
                            .desired_width(140.0),
                    )
                    .changed()
                {
                    self.settings_dirty = true;
                }
                ui.add_space(12.0);
                ui.label("UDP порты игр:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.draft_settings.game_filter_udp)
                            .desired_width(140.0),
                    )
                    .changed()
                {
                    self.settings_dirty = true;
                }
                if ui
                    .add_enabled(
                        self.settings_dirty && !self.busy,
                        egui::Button::new("Применить"),
                    )
                    .clicked()
                {
                    let _ = self
                        .tx
                        .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
                    self.settings_dirty = false;
                }
            });
        });
        card_h
    }

    fn render_tune_results_card(
        &mut self,
        ui: &mut egui::Ui,
        exact_h: Option<f32>,
        allow_collapse: bool,
    ) {
        let collapsed = allow_collapse && self.tune_results_collapsed;
        let card_h = if collapsed { None } else { exact_h };
        let mut measured_header_h: Option<f32> = None;

        Self::card_sized(ui, card_h, |ui| {
            let header_top = ui.cursor().top();
            ui.horizontal(|ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "Результаты автоподбора ({})",
                            self.tune_results.len()
                        ))
                        .size(15.0)
                        .strong(),
                    );
                    if let Some(winner_id) = &self.tune_applied {
                        if let Some(w) = self
                            .tune_results
                            .iter()
                            .find(|r| &r.strategy_id == winner_id)
                        {
                            ui.label(
                                RichText::new(format!(
                                    "· Лучшая: {winner_id} ({}/{}, ср. {} мс)",
                                    w.score,
                                    w.max_score(),
                                    w.average_ms.unwrap_or(0)
                                ))
                                .color(Color32::from_rgb(74, 222, 128)),
                            );
                        }
                    }
                });
                if allow_collapse {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let lbl = if collapsed {
                            "▸ Развернуть"
                        } else {
                            "▾ Свернуть"
                        };
                        if ui.small_button(lbl).clicked() {
                            self.tune_results_collapsed = !self.tune_results_collapsed;
                        }
                    });
                }
            });

            if collapsed {
                return;
            }

            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Ранжирование: 0 регрессий канареек → доступность YT + Discord → TG → число OK → минимальный отклик.",
                    )
                    .small()
                    .weak(),
                )
                .wrap(),
            );
            ui.add_space(6.0);

            let scroll_reserve = ui.spacing().scroll.allocated_width() + 4.0;
            let avail_w = (ui.available_width() - scroll_reserve).max(200.0);
            let gap = 6.0_f32;
            let total_gaps = gap * 6.0;
            let wide_status = avail_w >= 860.0;
            let status_w = if wide_status { 104.0 } else { 76.0 };
            let score_w = 38.0;
            let canary_w = 84.0;
            let latency_w = 62.0;
            let fixed = score_w + canary_w + status_w * 3.0 + latency_w + total_gaps;
            let strat_w = (avail_w - fixed).max(140.0);
            let table_w = fixed + strat_w;
            let row_h = 21.0_f32;
            let need_h_scroll = avail_w + 1.0 < table_w;
            let h_scroll_reserve = if need_h_scroll {
                ui.spacing().scroll.allocated_width() + 2.0
            } else {
                0.0
            };

            let status_label = |st: ProbeStatus| -> &'static str {
                if !wide_status && st == ProbeStatus::Degraded {
                    "Медленно"
                } else {
                    st.label()
                }
            };

            // Measure header + sticky column row + separator overhead
            measured_header_h = Some(
                ui.cursor().top() - header_top + 26.0 + row_h + 12.0 + h_scroll_reserve,
            );

            let list_h = if exact_h.is_some() {
                (ui.available_height() - row_h - 12.0 - h_scroll_reserve).max(110.0)
            } else {
                260.0
            };

            let draw_table = |ui: &mut egui::Ui| {
                // Sticky column header
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    Self::draw_table_cell(ui, strat_w, row_h, |ui| {
                        ui.label(RichText::new("Стратегия").weak());
                    });
                    Self::draw_table_cell(ui, score_w, row_h, |ui| {
                        ui.label(RichText::new("Балл").weak());
                    });
                    Self::draw_table_cell(ui, canary_w, row_h, |ui| {
                        ui.label(RichText::new("Канарейки").weak());
                    });
                    Self::draw_table_cell(ui, status_w, row_h, |ui| {
                        ui.label(RichText::new("YT").weak());
                    });
                    Self::draw_table_cell(ui, status_w, row_h, |ui| {
                        ui.label(RichText::new("DC").weak());
                    });
                    Self::draw_table_cell(ui, status_w, row_h, |ui| {
                        ui.label(RichText::new("TG").weak());
                    });
                    Self::draw_table_cell(ui, latency_w, row_h, |ui| {
                        ui.label(RichText::new("Отклик").weak());
                    });
                });
                ui.separator();

                egui::ScrollArea::vertical()
                    .id_salt("tune_results_v_scroll")
                    .auto_shrink([false, false])
                    .max_height(list_h)
                    .show(ui, |ui| {
                        ui.set_min_width(table_w);
                        for (idx, r) in self.tune_results.iter().enumerate() {
                            let row_rect = egui::Rect::from_min_size(
                                ui.cursor().min,
                                Vec2::new(table_w, row_h),
                            );
                            if idx % 2 == 1 {
                                ui.painter()
                                    .rect_filled(row_rect, 2.0, Color32::from_rgb(31, 35, 43));
                            }
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                let is_winner = self.tune_applied.as_deref()
                                    == Some(r.strategy_id.as_str());
                                let id_text = if is_winner {
                                    RichText::new(format!("★ {}", r.strategy_id))
                                        .strong()
                                        .color(Color32::from_rgb(74, 222, 128))
                                } else {
                                    RichText::new(&r.strategy_id)
                                };
                                Self::draw_table_cell(ui, strat_w, row_h, |ui| {
                                    ui.add(egui::Label::new(id_text).truncate())
                                        .on_hover_text(&r.strategy_id);
                                });
                                Self::draw_table_cell(ui, score_w, row_h, |ui| {
                                    ui.label(format!("{}/{}", r.score, r.max_score()));
                                });
                                Self::draw_table_cell(ui, canary_w, row_h, |ui| {
                                    let canary_resp = if r.canaries.is_empty() {
                                        ui.label(RichText::new("—").weak())
                                    } else if r.canary_regressions > 0 {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(format!(
                                                    "Регрессия ({})",
                                                    r.canary_regressions
                                                ))
                                                .color(Color32::from_rgb(239, 68, 68)),
                                            )
                                            .truncate(),
                                        )
                                    } else if r
                                        .canaries
                                        .iter()
                                        .all(|c| c.message.contains("baseline"))
                                    {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new("Пропущена")
                                                    .color(Color32::from_rgb(148, 163, 184)),
                                            )
                                            .truncate(),
                                        )
                                    } else {
                                        ui.colored_label(Color32::from_rgb(34, 197, 94), "OK")
                                    };
                                    if !r.canaries.is_empty() {
                                        let details: Vec<String> = r
                                            .canaries
                                            .iter()
                                            .map(|c| format!("{}: {}", c.target, c.message))
                                            .collect();
                                        canary_resp.on_hover_text(details.join("\n"));
                                    }
                                });
                                Self::draw_table_cell(ui, status_w, row_h, |ui| {
                                    let m = &r.youtube;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(status_label(m.status))
                                                .color(Self::status_badge_color(m.status)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(format!("{}: {}", m.status.label(), m.message));
                                });
                                Self::draw_table_cell(ui, status_w, row_h, |ui| {
                                    let m = &r.discord;
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(status_label(m.status))
                                                .color(Self::status_badge_color(m.status)),
                                        )
                                        .truncate(),
                                    )
                                    .on_hover_text(format!("{}: {}", m.status.label(), m.message));
                                });
                                Self::draw_table_cell(ui, status_w, row_h, |ui| match &r.telegram {
                                    Some(m) => {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(status_label(m.status))
                                                    .color(Self::status_badge_color(m.status)),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(format!(
                                            "{}: {}",
                                            m.status.label(),
                                            m.message
                                        ));
                                    }
                                    None => {
                                        ui.label("—");
                                    }
                                });
                                Self::draw_table_cell(ui, latency_w, row_h, |ui| {
                                    ui.label(
                                        r.average_ms
                                            .map(|m| format!("{m} мс"))
                                            .unwrap_or_else(|| "—".into()),
                                    );
                                });
                            });
                        }
                    });
            };

            if need_h_scroll {
                egui::ScrollArea::horizontal()
                    .id_salt("tune_results_h_scroll")
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        draw_table(ui);
                    });
            } else {
                draw_table(ui);
            }
        });

        if let Some(h) = measured_header_h {
            if (h - self.last_tune_header_h).abs() > 1.0 {
                self.last_tune_header_h = h;
                ui.ctx().request_repaint();
            }
        }
    }

    fn render_strategies(&mut self, ui: &mut egui::Ui, viewport_w: f32, viewport_h: f32) {
        let query = self.strategy_search.trim().to_lowercase();
        let filtered: Vec<StrategyMeta> = self
            .strategies
            .iter()
            .filter(|m| {
                self.strategy_filter_source
                    .map_or(true, |src| m.source == src)
                    && (query.is_empty()
                        || m.name.to_lowercase().contains(&query)
                        || m.id.to_lowercase().contains(&query))
            })
            .cloned()
            .collect();

        let has_results = !self.tune_results.is_empty();
        let gap = 10.0_f32;
        let split_h = self.last_split_card_h;

        if has_results && viewport_w >= 1260.0 {
            // Wide 2-column mode: Strategies & AutoTune results share full height side-by-side
            let top_h = (viewport_h - split_h - gap).max(260.0);
            let left_w = (viewport_w * 0.39).clamp(380.0, 560.0);
            let right_w = (viewport_w - left_w - gap).max(560.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, top_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.render_strategies_card(ui, &filtered, Some(top_h), false);
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, top_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        self.render_tune_results_card(ui, Some(top_h), false);
                    },
                );
            });
            ui.add_space(gap);
            let new_split_h = self.render_split_tunnel_card(ui);
            if (new_split_h - self.last_split_card_h).abs() > 1.0 {
                self.last_split_card_h = new_split_h;
                ui.ctx().request_repaint();
            }
            return;
        }

        if !has_results {
            // No AutoTune results: Strategies card fills all remaining height above split-tunnel card
            let strat_h = (viewport_h - split_h - gap).max(220.0);
            self.render_strategies_card(ui, &filtered, Some(strat_h), false);
            ui.add_space(gap);
            let new_split_h = self.render_split_tunnel_card(ui);
            if (new_split_h - self.last_split_card_h).abs() > 1.0 {
                self.last_split_card_h = new_split_h;
                ui.ctx().request_repaint();
            }
            return;
        }

        // Stacked mode with AutoTune results
        let collapsed_card_h = 46.0_f32;
        let avail_top = viewport_h - split_h - gap * 2.0;
        let min_strat_h = if self.strategies_collapsed {
            collapsed_card_h
        } else {
            (self.last_strat_header_h + 96.0).max(220.0)
        };
        let min_tune_h = if self.tune_results_collapsed {
            collapsed_card_h
        } else {
            (self.last_tune_header_h + 150.0).max(220.0)
        };

        let need_outer_scroll =
            !self.strategies_collapsed && !self.tune_results_collapsed && avail_top < min_strat_h + min_tune_h;

        if need_outer_scroll {
            let scroll_reserve = ui.spacing().scroll.allocated_width() + 2.0;
            let locked_w = (viewport_w - scroll_reserve).max(240.0);
            egui::ScrollArea::vertical()
                .id_salt("strategies_outer_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_min_width(locked_w);
                    ui.set_max_width(locked_w);
                    self.render_strategies_card(ui, &filtered, Some(min_strat_h), true);
                    ui.add_space(gap);
                    self.render_tune_results_card(ui, Some(min_tune_h.max(280.0)), true);
                    ui.add_space(gap);
                    let new_split_h = self.render_split_tunnel_card(ui);
                    if (new_split_h - self.last_split_card_h).abs() > 1.0 {
                        self.last_split_card_h = new_split_h;
                        ui.ctx().request_repaint();
                    }
                });
        } else {
            let (strat_h, tune_h) = match (self.strategies_collapsed, self.tune_results_collapsed) {
                (true, true) => (None, None),
                (true, false) => (None, Some((avail_top - collapsed_card_h).max(min_tune_h))),
                (false, true) => (Some((avail_top - collapsed_card_h).max(min_strat_h)), None),
                (false, false) => {
                    // Favor AutoTune results (60%) when user is inspecting ranked strategies
                    let raw_strat = (avail_top * 0.40).max(min_strat_h);
                    let strat = raw_strat.min((avail_top - min_tune_h).max(min_strat_h));
                    let tune = (avail_top - strat).max(min_tune_h);
                    (Some(strat), Some(tune))
                }
            };
            self.render_strategies_card(ui, &filtered, strat_h, true);
            ui.add_space(gap);
            self.render_tune_results_card(ui, tune_h, true);
            ui.add_space(gap);
            let new_split_h = self.render_split_tunnel_card(ui);
            if (new_split_h - self.last_split_card_h).abs() > 1.0 {
                self.last_split_card_h = new_split_h;
                ui.ctx().request_repaint();
            }
        }
    }

    fn render_lists(&mut self, ui: &mut egui::Ui, viewport_w: f32, viewport_h: f32) {
        let gap = 10.0_f32;
        let stacked = viewport_w < 580.0;

        let render_selector = |this: &mut Self, ui: &mut egui::Ui, exact_h: Option<f32>| {
            Self::card_sized(ui, exact_h, |ui| {
                ui.label(RichText::new("Списки сайтов").strong());
                ui.add_space(4.0);
                let scroll_h = if exact_h.is_some() {
                    ui.available_height().max(80.0)
                } else {
                    150.0
                };
                egui::ScrollArea::vertical()
                    .id_salt("lists_selector_scroll")
                    .auto_shrink([false, false])
                    .max_height(scroll_h)
                    .show(ui, |ui| {
                        for item in this.lists.clone() {
                            let active = this.selected_list == item.name;
                            let text = format!(
                                "{} ({}){}",
                                item.label,
                                item.entries,
                                if item.editable { "" } else { " · только чтение" }
                            );
                            let resp = ui
                                .selectable_label(active, text)
                                .on_hover_text(format!("Файл: bin/lists/{}", item.name));
                            if resp.clicked() {
                                let _ = this.tx.send(WorkerCmd::ReadList(item.name));
                            }
                        }
                    });
            });
        };

        let render_editor = |this: &mut Self, ui: &mut egui::Ui, exact_h: f32| {
            Self::card_sized(ui, Some(exact_h), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(&this.selected_list).strong());
                    if !this.list_editable {
                        ui.label(RichText::new("только чтение").weak());
                    }
                    if this.list_editable
                        && ui
                            .add_enabled(!this.busy, egui::Button::new("Сохранить"))
                            .clicked()
                    {
                        let _ = this.tx.send(WorkerCmd::SaveList(
                            this.selected_list.clone(),
                            this.list_text.clone(),
                        ));
                    }
                    if ui.button("Обновить").clicked() {
                        let _ = this.tx.send(WorkerCmd::LoadListMeta);
                        let _ = this
                            .tx
                            .send(WorkerCmd::ReadList(this.selected_list.clone()));
                    }
                    if this.selected_list == "list-auto.txt" {
                        if ui
                            .add_enabled(
                                !this.busy,
                                egui::Button::new("Вычистить исключения"),
                            )
                            .clicked()
                        {
                            let _ = this.tx.send(WorkerCmd::PruneAutoList);
                        }
                        if ui
                            .add_enabled(
                                !this.busy,
                                egui::Button::new("Очистить авто-список"),
                            )
                            .clicked()
                        {
                            let _ = this.tx.send(WorkerCmd::ClearAutoList);
                        }
                    }
                });
                ui.add_space(6.0);
                let editor_h = ui.available_height().max(120.0);
                let scroll_reserve = ui.spacing().scroll.allocated_width() + 2.0;
                let editor_w = (ui.available_width() - scroll_reserve).max(160.0);
                egui::ScrollArea::vertical()
                    .id_salt("list_editor_scroll")
                    .auto_shrink([false, false])
                    .max_height(editor_h)
                    .show(ui, |ui| {
                        let mut editor = egui::TextEdit::multiline(&mut this.list_text)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY)
                            .min_size(Vec2::new(editor_w, editor_h));
                        if !this.list_editable {
                            editor = editor.interactive(false);
                        }
                        if ui.add(editor).changed() {
                            this.list_dirty = true;
                        }
                    });
            });
        };

        if stacked {
            let sel_h = 180.0_f32.min(viewport_h * 0.35);
            render_selector(self, ui, Some(sel_h));
            ui.add_space(gap);
            let ed_h = (viewport_h - sel_h - gap).max(180.0);
            render_editor(self, ui, ed_h);
        } else {
            let left_w = (viewport_w * 0.28).clamp(190.0, 290.0);
            let right_w = (viewport_w - left_w - gap).max(240.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = gap;
                ui.allocate_ui_with_layout(
                    Vec2::new(left_w, viewport_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        render_selector(self, ui, Some(viewport_h));
                    },
                );
                ui.allocate_ui_with_layout(
                    Vec2::new(right_w, viewport_h),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        render_editor(self, ui, viewport_h);
                    },
                );
            });
        }
    }

    fn render_spotify_rpc_guide(ui: &mut egui::Ui) {
        let muted = Color32::from_rgb(148, 163, 184);
        let accent = Color32::from_rgb(88, 101, 242); // Discord Blurple
        let highlight = Color32::from_rgb(250, 204, 21);

        ui.add_space(4.0);
        ui.label(RichText::new("Шаг 1. Откройте Discord Developer Portal").strong());
        ui.horizontal_wrapped(|ui| {
            ui.label("Перейдите на ");
            ui.hyperlink_to(
                "discord.com/developers/applications",
                "https://discord.com/developers/applications",
            );
            ui.label(" и войдите в свой аккаунт Discord.");
        });
        ui.label(
            RichText::new("Если сайт не открывается — убедитесь, что обход в zapret-lite запущен.")
                .size(11.5)
                .color(muted),
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Шаг 2. Создайте приложение с именем «Spotify»").strong());
        ui.label(
            "Нажмите синюю кнопку «New Application» справа вверху, в поле Name введите «Spotify» (именно оно отобразится как «Слушает Spotify»), примите условия и нажмите «Create».",
        );
        ui.add_space(4.0);

        // Mini-diagram 1: Discord Developer Portal -> New Application modal
        let diag_w = ui.available_width().clamp(280.0, 460.0);
        let (rect1, _) = ui.allocate_exact_size(egui::vec2(diag_w, 96.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect1, 6.0, Color32::from_rgb(24, 25, 30));
        p.rect_stroke(
            rect1,
            6.0,
            egui::Stroke::new(1.0_f32, Color32::from_rgb(51, 65, 85)),
            egui::StrokeKind::Inside,
        );
        // Header bar
        let header1 = egui::Rect::from_min_size(rect1.min, egui::vec2(rect1.width(), 28.0));
        p.rect_filled(header1, 6.0, Color32::from_rgb(32, 34, 42));
        p.text(
            egui::pos2(rect1.left() + 10.0, rect1.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            if diag_w < 360.0 {
                "Discord Dev Portal"
            } else {
                "Discord Developer Portal  /  Applications"
            },
            egui::FontId::proportional(11.0),
            Color32::from_rgb(203, 213, 225),
        );
        // Highlighted "New Application" button
        let btn_new = egui::Rect::from_min_size(
            egui::pos2(rect1.right() - 118.0, rect1.top() + 4.0),
            egui::vec2(110.0, 20.0),
        );
        p.rect_filled(btn_new, 4.0, accent);
        p.rect_stroke(
            btn_new,
            4.0,
            egui::Stroke::new(1.5_f32, highlight),
            egui::StrokeKind::Outside,
        );
        p.text(
            btn_new.center(),
            egui::Align2::CENTER_CENTER,
            "New Application",
            egui::FontId::proportional(10.5),
            Color32::WHITE,
        );
        // Modal preview inside diagram
        let modal_w = (diag_w - 24.0).max(200.0);
        let modal = egui::Rect::from_min_size(
            egui::pos2(rect1.left() + 12.0, rect1.top() + 36.0),
            egui::vec2(modal_w, 52.0),
        );
        p.rect_filled(modal, 5.0, Color32::from_rgb(39, 41, 50));
        p.text(
            egui::pos2(modal.left() + 10.0, modal.top() + 14.0),
            egui::Align2::LEFT_CENTER,
            "NAME",
            egui::FontId::proportional(9.5),
            muted,
        );
        let input_w = (modal_w - 102.0).max(100.0).min(260.0);
        let input_box = egui::Rect::from_min_size(
            egui::pos2(modal.left() + 10.0, modal.top() + 24.0),
            egui::vec2(input_w, 20.0),
        );
        p.rect_filled(input_box, 3.0, Color32::from_rgb(20, 21, 26));
        p.rect_stroke(
            input_box,
            3.0,
            egui::Stroke::new(1.0_f32, Color32::from_rgb(71, 85, 105)),
            egui::StrokeKind::Inside,
        );
        p.text(
            egui::pos2(input_box.left() + 6.0, input_box.center().y),
            egui::Align2::LEFT_CENTER,
            "Spotify",
            egui::FontId::monospace(11.0),
            Color32::WHITE,
        );
        let btn_create = egui::Rect::from_min_size(
            egui::pos2(modal.right() - 78.0, modal.top() + 24.0),
            egui::vec2(68.0, 20.0),
        );
        p.rect_filled(btn_create, 4.0, accent);
        p.text(
            btn_create.center(),
            egui::Align2::CENTER_CENTER,
            "Create",
            egui::FontId::proportional(10.5),
            Color32::WHITE,
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Шаг 3. Скопируйте Application ID").strong());
        ui.label(
            "На открывшейся странице «General Information» найдите поле «APPLICATION ID» и нажмите кнопку «Copy» (18–19 цифр).",
        );
        ui.add_space(4.0);

        // Mini-diagram 2: General Information -> Application ID -> Copy
        let (rect2, _) = ui.allocate_exact_size(egui::vec2(diag_w, 82.0), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect2, 6.0, Color32::from_rgb(24, 25, 30));
        p.rect_stroke(
            rect2,
            6.0,
            egui::Stroke::new(1.0_f32, Color32::from_rgb(51, 65, 85)),
            egui::StrokeKind::Inside,
        );
        // Left sidebar
        let side_w = 138.0_f32.min(diag_w * 0.36);
        let side = egui::Rect::from_min_size(rect2.min, egui::vec2(side_w, rect2.height()));
        p.rect_filled(side, 6.0, Color32::from_rgb(32, 34, 42));
        let active_item = egui::Rect::from_min_size(
            egui::pos2(side.left() + 8.0, side.top() + 12.0),
            egui::vec2((side_w - 16.0).max(60.0), 22.0),
        );
        p.rect_filled(active_item, 4.0, Color32::from_rgb(56, 60, 74));
        p.text(
            egui::pos2(active_item.left() + 8.0, active_item.center().y),
            egui::Align2::LEFT_CENTER,
            if side_w < 120.0 {
                "General Info"
            } else {
                "General Information"
            },
            egui::FontId::proportional(10.5),
            Color32::WHITE,
        );
        p.text(
            egui::pos2(side.left() + 12.0, side.top() + 48.0),
            egui::Align2::LEFT_CENTER,
            if side_w < 120.0 {
                "OAuth2 / RPC"
            } else {
                "OAuth2 / Rich Presence"
            },
            egui::FontId::proportional(10.0),
            muted,
        );
        // Right pane: APPLICATION ID
        let content_x = side.right() + 14.0;
        p.text(
            egui::pos2(content_x, rect2.top() + 18.0),
            egui::Align2::LEFT_CENTER,
            "APPLICATION ID",
            egui::FontId::proportional(9.5),
            muted,
        );
        p.text(
            egui::pos2(content_x, rect2.top() + 36.0),
            egui::Align2::LEFT_CENTER,
            "1234567890123456789",
            egui::FontId::monospace(12.0),
            Color32::WHITE,
        );
        let btn_copy = egui::Rect::from_min_size(
            egui::pos2(content_x, rect2.top() + 50.0),
            egui::vec2(58.0, 20.0),
        );
        p.rect_filled(btn_copy, 4.0, accent);
        p.rect_stroke(
            btn_copy,
            4.0,
            egui::Stroke::new(1.5_f32, highlight),
            egui::StrokeKind::Outside,
        );
        p.text(
            btn_copy.center(),
            egui::Align2::CENTER_CENTER,
            "Copy",
            egui::FontId::proportional(10.5),
            Color32::WHITE,
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Шаг 4. Вставьте ID и проверьте статус в Discord").strong());
        ui.label(
            "Вставьте скопированные цифры в поле «Discord Application ID» выше, отметьте галочку моста и нажмите «Сохранить настройки».",
        );
        ui.horizontal_wrapped(|ui| {
            ui.label("В самом Discord должна быть включена опция «Делиться информацией о своей активности» (");
            ui.hyperlink_to(
                "справка Discord",
                "https://support.discord.com/hc/ru/articles/7931156448919",
            );
            ui.label(").");
        });
        ui.add_space(4.0);
    }

    fn render_special_settings_card(&mut self, ui: &mut egui::Ui, simple: bool) {
        let has_active_special = self.draft_settings.spotify_rpc_enabled
            || !self.draft_settings.auto_hostlist_enabled;

        Self::card(ui, |ui| {
            let id = ui.make_persistent_id(if simple {
                "special_settings_simple"
            } else {
                "special_settings_advanced"
            });
            let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                ui.ctx(),
                id,
                has_active_special,
            );
            ui.horizontal(|ui| {
                state.show_toggle_button(ui, egui::collapsing_header::paint_default_icon);
                if ui
                    .add(
                        egui::Label::new(RichText::new("Особые настройки").size(15.0).strong())
                            .sense(egui::Sense::click()),
                    )
                    .clicked()
                {
                    state.toggle(ui);
                }
            });
            ui.label(
                RichText::new("Для редких случаев — большинству пользователей трогать не нужно.")
                    .size(12.0)
                    .weak(),
            );
            state.show_body_unindented(ui, |ui| {
                ui.add_space(6.0);

                ui.label(
                    RichText::new("Музыка из Spotify в статусе Discord")
                        .size(14.0)
                        .strong(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Когда нужно: если вы слушаете Spotify на компьютере и хотите, чтобы друзья в Discord видели текущий трек без включения VPN.",
                        )
                        .size(12.0)
                        .weak(),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                let mut rpc_enabled = self.draft_settings.spotify_rpc_enabled;
                if ui
                    .checkbox(
                        &mut rpc_enabled,
                        "Показывать текущий трек Spotify в Discord",
                    )
                    .changed()
                {
                    if simple {
                        self.save_setting_now(|s| s.spotify_rpc_enabled = rpc_enabled);
                    } else {
                        self.draft_settings.spotify_rpc_enabled = rpc_enabled;
                        self.settings_dirty = true;
                    }
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label("Discord Application ID:");
                    if ui
                        .add(
                            egui::TextEdit::singleline(
                                &mut self.draft_settings.spotify_rpc_client_id,
                            )
                            .hint_text("например, 1234567890123456789")
                            .desired_width(210.0),
                        )
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                    if simple
                        && ui
                            .add_enabled(
                                self.settings_dirty && !self.busy,
                                egui::Button::new("Сохранить ID"),
                            )
                            .clicked()
                    {
                        let cid = self.draft_settings.spotify_rpc_client_id.clone();
                        self.save_setting_now(|s| s.spotify_rpc_client_id = cid.clone());
                        self.settings_dirty = false;
                    }
                });
                if let Some(rpc_status) = self
                    .status
                    .as_ref()
                    .map(|s| s.spotify_rpc_status.as_str())
                    .filter(|s| !s.is_empty())
                {
                    ui.label(
                        RichText::new(format!("Статус: {rpc_status}"))
                            .size(12.0)
                            .color(Color32::from_rgb(148, 163, 184)),
                    );
                }
                ui.add_space(4.0);
                egui::CollapsingHeader::new(
                    RichText::new("Пошаговая инструкция по настройке (ссылки и схемы)")
                        .size(12.5)
                        .color(Color32::from_rgb(125, 211, 252)),
                )
                .id_salt("spotify_rpc_guide")
                .default_open(false)
                .show(ui, |ui| {
                    Self::render_spotify_rpc_guide(ui);
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                ui.label(
                    RichText::new(if simple {
                        "Автоматическое запоминание проблемных сайтов"
                    } else {
                        "Авто-список доменов"
                    })
                    .size(14.0)
                    .strong(),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(
                            "Когда нужно: программа сама замечает редкие сайты, которые не открылись, и начинает им помогать. Отключите, только если какой-то обычный сайт стал работать хуже.",
                        )
                        .size(12.0)
                        .weak(),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                let mut auto_hl = self.draft_settings.auto_hostlist_enabled;
                let auto_cb = ui.checkbox(
                    &mut auto_hl,
                    if simple {
                        "Запоминать проблемные сайты автоматически"
                    } else {
                        "Автоматически пополнять список проблемных доменов"
                    },
                );
                let auto_cb = if simple {
                    auto_cb
                } else {
                    auto_cb.on_hover_text("Флаг движка: --hostlist-auto")
                };
                if auto_cb.changed() {
                    if simple {
                        self.save_setting_now(|s| s.auto_hostlist_enabled = auto_hl);
                    } else {
                        self.draft_settings.auto_hostlist_enabled = auto_hl;
                        self.settings_dirty = true;
                    }
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);

                if simple {
                    ui.add(
                        egui::Label::new(
                            RichText::new(
                                "Нужно исключить отдельную программу, настроить игровые порты или вручную править списки сайтов? Переключитесь на «Расширенный» режим вверху окна.",
                            )
                            .size(12.0)
                            .weak(),
                        )
                        .wrap(),
                    );
                } else if ui
                    .add_enabled(
                        self.settings_dirty && !self.busy,
                        egui::Button::new("Применить особые настройки"),
                    )
                    .clicked()
                {
                    let _ = self
                        .tx
                        .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
                    self.settings_dirty = false;
                }
            });
        });
    }

    fn render_settings_simple(&mut self, ui: &mut egui::Ui) {
        let autostart_now = self
            .status
            .as_ref()
            .map(|s| s.autostart_enabled)
            .unwrap_or(false);

        Self::card(ui, |ui| {
            ui.label(RichText::new("Основное").size(15.0).strong());
            ui.add_space(6.0);

            let mut autostart = autostart_now;
            if ui
                .checkbox(&mut autostart, "Запускать вместе с Windows")
                .changed()
            {
                let _ = self.tx.send(WorkerCmd::SetAutostart(autostart));
            }

            let mut auto_start_bypass = self.draft_settings.auto_start_bypass;
            if ui
                .checkbox(
                    &mut auto_start_bypass,
                    "Включать защиту автоматически при запуске программы",
                )
                .changed()
            {
                self.save_setting_now(|s| s.auto_start_bypass = auto_start_bypass);
            }

            let mut watchdog = self.draft_settings.watchdog_enabled;
            if ui
                .checkbox(
                    &mut watchdog,
                    "Следить за работой и чинить автоматически при сбое",
                )
                .changed()
            {
                self.save_setting_now(|s| s.watchdog_enabled = watchdog);
            }
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "    Каждые {} мин проверяет YouTube и Discord и сам подбирает рабочий вариант.",
                        self.draft_settings.watchdog_interval_minutes
                    ))
                    .size(11.5)
                    .weak(),
                )
                .wrap(),
            );

            let mut notifications = self.draft_settings.notifications_enabled;
            if ui
                .checkbox(&mut notifications, "Показывать уведомления рядом с часами")
                .changed()
            {
                self.save_setting_now(|s| s.notifications_enabled = notifications);
            }
        });

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("YouTube и сайты").size(15.0).strong());
            ui.add_space(6.0);

            let mut yt = self.draft_settings.youtube_throttle_enabled;
            if ui.checkbox(&mut yt, "Ускорять загрузку YouTube").changed() {
                self.save_setting_now(|s| s.youtube_throttle_enabled = yt);
            }
            ui.add(
                egui::Label::new(
                    RichText::new("    Помогает, если видео долго грузятся или зависают.")
                        .size(11.5)
                        .weak(),
                )
                .wrap(),
            );

            ui.add_space(4.0);
            let mut sh = self.draft_settings.smart_hosts_enabled;
            if ui
                .checkbox(&mut sh, "Дополнительная помощь для зарубежных сайтов")
                .changed()
            {
                self.save_setting_now(|s| s.smart_hosts_enabled = sh);
            }
            if let Some(st) = &self.status {
                let (label, tone) = human_smart_hosts_status(
                    self.draft_settings.smart_hosts_enabled,
                    st.smart_hosts_active,
                    &st.smart_hosts_status,
                );
                let color = match tone {
                    SimpleStateTone::Muted => Color32::from_rgb(148, 163, 184),
                    SimpleStateTone::Ok => Color32::from_rgb(34, 197, 94),
                    SimpleStateTone::Warn => Color32::from_rgb(245, 158, 11),
                    SimpleStateTone::Error => Color32::from_rgb(248, 113, 113),
                };
                ui.label(
                    RichText::new(format!("    Сейчас: {label}"))
                        .size(11.5)
                        .color(color),
                );
            }

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(RichText::new("Не мешать другим программам").size(14.0).strong());
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Отметьте программы, которые плохо работают при включённой защите — программа не будет их трогать.",
                    )
                    .size(12.0)
                    .weak(),
                )
                .wrap(),
            );
            ui.add_space(4.0);
            for preset in exclusions::all_presets() {
                let ov = exclusions::effective_override(&self.draft_settings, preset);
                let mut skip = ov.exclude_winws;
                if ui.checkbox(&mut skip, preset.name).changed() {
                    let preset_id = preset.id.to_string();
                    let keep_sh = ov.exclude_smart_hosts;
                    self.save_setting_now(|s| {
                        s.exclusion_presets.insert(
                            preset_id.clone(),
                            PresetOverride {
                                exclude_winws: skip,
                                exclude_smart_hosts: keep_sh,
                            },
                        );
                    });
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(format!("    {}", preset.description))
                            .size(11.5)
                            .weak(),
                    )
                    .wrap(),
                );
            }
        });

        ui.add_space(10.0);
        self.render_special_settings_card(ui, true);

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("Если что-то не работает").size(15.0).strong());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !self.busy,
                        egui::Button::new("Починить работу с сетью"),
                    )
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::RepairDriver);
                }
                if ui.button("Скопировать отчёт для помощи").clicked() {
                    let report = build_support_report(
                        self.status.as_ref(),
                        self.probe.as_ref(),
                        &self.logs,
                    );
                    ui.ctx().copy_text(report);
                    self.toast = Some((
                        "Отчёт скопирован — отправьте его в чат поддержки".into(),
                        false,
                        Instant::now(),
                    ));
                }
                if ui
                    .add_enabled(
                        !self.busy,
                        egui::Button::new(
                            RichText::new("Выключить программу полностью")
                                .color(Color32::from_rgb(248, 113, 113)),
                        ),
                    )
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::ShutdownDaemon);
                }
            });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Обычно достаточно просто закрыть окно — программа продолжит работать в фоне рядом с часами.",
                    )
                    .small()
                    .weak(),
                )
                .wrap(),
            );
        });

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            self.render_updates_section_simple(ui, "settings_simple_update_notes");
        });

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Открыть расширенные настройки").clicked() {
                    self.set_ui_mode(UiMode::Advanced);
                }
            });
        });
    }

    fn render_updates_section_simple(&mut self, ui: &mut egui::Ui, notes_salt: &str) {
        let selected_channel = self.draft_settings.update_channel;
        let mut check_clicked = false;
        let mut install_url: Option<String> = None;

        let active_info = self
            .update_info
            .as_ref()
            .filter(|i| i.channel == selected_channel)
            .cloned();

        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("Обновления").strong());
            ui.label(
                RichText::new(format!("v{CURRENT_VERSION}"))
                    .size(12.0)
                    .weak(),
            );
            if selected_channel == UpdateChannel::Beta {
                ui.label(RichText::new("(бета)").size(11.5).weak());
            }
            if self.update_checking {
                ui.colored_label(Color32::from_rgb(245, 158, 11), "Проверяем...");
            } else if let Some(info) = &active_info {
                if info.is_update_available {
                    ui.colored_label(
                        Color32::from_rgb(34, 197, 94),
                        format!("Доступна версия {}", info.latest_tag),
                    );
                } else {
                    ui.label(
                        RichText::new("Установлена последняя версия")
                            .size(12.0)
                            .weak(),
                    );
                }
            } else if self.update_error.is_some() {
                ui.colored_label(Color32::from_rgb(248, 113, 113), "Не удалось проверить");
            } else if !self.draft_settings.auto_check_updates {
                ui.label(
                    RichText::new("Автопроверка выключена")
                        .size(12.0)
                        .weak(),
                );
            }
            if ui
                .add_enabled(
                    !self.busy && !self.update_checking,
                    egui::Button::new("Проверить"),
                )
                .clicked()
            {
                check_clicked = true;
            }
        });
        if notes_salt == "settings_simple_update_notes" {
            ui.add_space(4.0);
            let mut auto_check = self.draft_settings.auto_check_updates;
            if ui
                .checkbox(
                    &mut auto_check,
                    "Проверять обновления автоматически при запуске",
                )
                .on_hover_text("Вручную проверять и устанавливать обновления можно в любой момент")
                .changed()
            {
                self.save_setting_now(|s| s.auto_check_updates = auto_check);
            }
        }

        if let Some(info) = &active_info {
            if info.is_update_available {
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if let Some(url) = &info.download_url {
                        if ui
                            .add_enabled(
                                !self.busy,
                                egui::Button::new(
                                    RichText::new(format!("Обновить до {}", info.latest_tag))
                                        .strong()
                                        .color(Color32::WHITE),
                                )
                                .fill(Color32::from_rgb(22, 101, 52)),
                            )
                            .clicked()
                        {
                            install_url = Some(url.clone());
                        }
                    }
                    ui.hyperlink_to("Что нового на сайте", &info.release_url);
                });
                let notes = info.release_notes.trim();
                if !notes.is_empty() {
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new("Что нового")
                        .id_salt(notes_salt)
                        .default_open(false)
                        .show(ui, |ui| {
                            render_release_notes(
                                ui,
                                notes,
                                &info.latest_tag,
                                &format!("{notes_salt}_scroll"),
                            );
                        });
                }
            }
        }

        if check_clicked {
            self.request_update_check(selected_channel, false);
        } else if let Some(url) = install_url {
            if let Some(info) = &active_info {
                save_pending_whats_new(
                    &resolve_app_root(),
                    &info.latest_tag,
                    &info.release_notes,
                    &info.release_url,
                );
            }
            let _ = self.tx.send(WorkerCmd::InstallAppUpdate(url));
        }
    }

    fn render_settings(&mut self, ui: &mut egui::Ui) {
        if self.is_simple_ui() {
            self.render_settings_simple(ui);
            return;
        }
        let autostart_now = self
            .status
            .as_ref()
            .map(|s| s.autostart_enabled)
            .unwrap_or(false);

        Self::card(ui, |ui| {
            ui.label(RichText::new("Параметры работы").size(15.0).strong());
            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut self.draft_settings.auto_start_bypass,
                    "Включать обход автоматически при запуске службы",
                )
                .changed()
            {
                self.settings_dirty = true;
            }
            if ui
                .checkbox(
                    &mut self.draft_settings.youtube_throttle_enabled,
                    "YouTubeThrottle: блокировать замедленные CDN-ноды googlevideo (127.0.0.2 в hosts)",
                )
                .changed()
            {
                self.settings_dirty = true;
            }
            if ui
                .checkbox(
                    &mut self.draft_settings.smart_hosts_enabled,
                    "SmartHosts: синхронизировать списки переадресации (MALW.link + GeoHide) в hosts",
                )
                .changed()
            {
                self.settings_dirty = true;
            }
            if let Some(st) = &self.status {
                ui.label(
                    RichText::new(format!("Статус SmartHosts: {}", st.smart_hosts_status))
                        .size(12.0)
                        .color(if !self.draft_settings.smart_hosts_enabled {
                            Color32::from_rgb(148, 163, 184)
                        } else if st.smart_hosts_active {
                            Color32::from_rgb(34, 197, 94)
                        } else {
                            Color32::from_rgb(245, 158, 11)
                        }),
                );
            }
            ui.label(
                RichText::new(
                    "Точечные домены-исключения для SmartHosts можно задать в файле smarthosts-exclude-user.txt на вкладке «Списки».",
                )
                .size(11.5)
                .weak(),
            );
            if ui
                .checkbox(
                    &mut self.draft_settings.notifications_enabled,
                    "Уведомления в трее (balloon-подсказки)",
                )
                .changed()
            {
                self.settings_dirty = true;
            }
            if ui
                .checkbox(
                    &mut self.draft_settings.watchdog_enabled,
                    "Фоновый watchdog (проверка YouTube + Discord и автоподбор при сбое)",
                )
                .changed()
            {
                self.settings_dirty = true;
            }
            ui.horizontal(|ui| {
                ui.label("Интервал watchdog (мин):");
                if ui
                    .add(egui::DragValue::new(&mut self.draft_settings.watchdog_interval_minutes).range(1..=1440))
                    .changed()
                {
                    self.settings_dirty = true;
                }
            });
            ui.add_space(8.0);
            if ui
                .add_enabled(
                    self.settings_dirty && !self.busy,
                    egui::Button::new("Сохранить настройки"),
                )
                .clicked()
            {
                let _ = self
                    .tx
                    .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
                self.settings_dirty = false;
            }
        });

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("Пресеты исключений").size(15.0).strong());
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Раздельная защита сторонних сервисов от побочек обхода DPI (winws) и переадресации SmartHosts. Изменения только для SmartHosts применяются без перезапуска движка.",
                    )
                    .small()
                    .weak(),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            egui::Grid::new("exclusion_presets_grid")
                .num_columns(3)
                .striped(true)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Сервис").weak());
                    ui.label(RichText::new("Мимо winws").weak());
                    ui.label(RichText::new("Мимо SmartHosts").weak());
                    ui.end_row();
                    for preset in exclusions::all_presets() {
                        let mut ov = exclusions::effective_override(&self.draft_settings, preset);
                        ui.label(RichText::new(preset.name).strong())
                            .on_hover_text(format!(
                                "{}\nДомены: {}",
                                preset.description,
                                preset.domains.join(", ")
                            ));
                        let c1 = ui.checkbox(&mut ov.exclude_winws, "").changed();
                        let c2 = ui.checkbox(&mut ov.exclude_smart_hosts, "").changed();
                        if c1 || c2 {
                            self.draft_settings.exclusion_presets.insert(
                                preset.id.to_string(),
                                PresetOverride {
                                    exclude_winws: ov.exclude_winws,
                                    exclude_smart_hosts: ov.exclude_smart_hosts,
                                },
                            );
                            self.settings_dirty = true;
                        }
                        ui.end_row();
                    }
                });
            ui.add_space(8.0);
            if ui
                .add_enabled(
                    self.settings_dirty && !self.busy,
                    egui::Button::new("Применить пресеты и настройки"),
                )
                .clicked()
            {
                let _ = self
                    .tx
                    .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
                self.settings_dirty = false;
            }
        });

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            ui.label(
                RichText::new("Фильтрация по программам")
                    .size(15.0)
                    .strong(),
            );
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Применяется до режима фильтрации поверх WinDivert без установки дополнительных драйверов. В режиме «Все программы» дополнительный перехват не открывается.",
                    )
                    .small()
                    .weak(),
                )
                .wrap(),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                for mode in AppSplitMode::ALL {
                    if ui
                        .radio_value(&mut self.draft_settings.app_split_mode, mode, mode.label())
                        .on_hover_text(mode.description())
                        .changed()
                    {
                        self.settings_dirty = true;
                    }
                }
            });
            ui.label(
                RichText::new(self.draft_settings.app_split_mode.description())
                    .size(12.0)
                    .weak(),
            );
            if let Some(st) = &self.status {
                if !st.app_split_status.is_empty() {
                    ui.label(
                        RichText::new(format!("Статус фильтра: {}", st.app_split_status))
                            .size(12.0)
                            .color(if st.app_split_active {
                                Color32::from_rgb(34, 197, 94)
                            } else {
                                Color32::from_rgb(148, 163, 184)
                            }),
                    );
                }
            }

            if self.draft_settings.app_split_mode != AppSplitMode::All {
                ui.add_space(8.0);
                if self.draft_settings.app_split_mode == AppSplitMode::ExcludeSelected {
                    let preset_exes = exclusions::winws_preset_exe_names(&self.draft_settings);
                    if !preset_exes.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
                                    "Автоматически подтянуто из включённых пресетов исключений: {}",
                                    preset_exes.join(", ")
                                ))
                                .size(12.0)
                                .color(Color32::from_rgb(125, 211, 252)),
                            )
                            .wrap(),
                        );
                        ui.add_space(4.0);
                    }
                }

                ui.horizontal_wrapped(|ui| {
                    ui.label("Добавить .exe:");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.app_split_manual_input)
                            .hint_text("Spotify.exe или полный путь к .exe")
                            .desired_width(240.0),
                    );
                    let enter =
                        resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if ui.button("Добавить").clicked() || enter {
                        let clean = self
                            .app_split_manual_input
                            .trim()
                            .replace('/', "\\")
                            .to_ascii_lowercase();
                        if !clean.is_empty()
                            && !self.draft_settings.app_split_apps.iter().any(|x| x == &clean)
                        {
                            self.draft_settings.app_split_apps.push(clean);
                            self.settings_dirty = true;
                        }
                        self.app_split_manual_input.clear();
                    }
                    let picker_label = if self.app_split_picker_open {
                        "Скрыть запущенные"
                    } else {
                        "Выбрать из запущенных"
                    };
                    if ui.button(picker_label).clicked() {
                        self.app_split_picker_open = !self.app_split_picker_open;
                        if self.app_split_picker_open {
                            let _ = self.tx.send(WorkerCmd::LoadRunningApps);
                        }
                    }
                });

                ui.add_space(6.0);
                if self.draft_settings.app_split_apps.is_empty() {
                    ui.label(
                        RichText::new("Пользовательский список программ пуст.")
                            .small()
                            .weak(),
                    );
                } else {
                    let mut remove_idx: Option<usize> = None;
                    for (idx, app) in self.draft_settings.app_split_apps.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(app).monospace().size(12.0));
                            if ui.small_button("Удалить").clicked() {
                                remove_idx = Some(idx);
                            }
                        });
                    }
                    if let Some(idx) = remove_idx {
                        self.draft_settings.app_split_apps.remove(idx);
                        self.settings_dirty = true;
                    }
                }

                if self.app_split_picker_open {
                    ui.add_space(8.0);
                    ui.separator();
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Запущенные процессы:").strong());
                        ui.add(
                            egui::TextEdit::singleline(&mut self.app_split_picker_search)
                                .hint_text("Поиск по имени или пути...")
                                .desired_width(200.0),
                        );
                        if ui.button("Обновить список").clicked() {
                            let _ = self.tx.send(WorkerCmd::LoadRunningApps);
                        }
                    });
                    ui.add_space(4.0);
                    let q = self.app_split_picker_search.trim().to_ascii_lowercase();
                    let apps_scroll_h =
                        (ui.ctx().screen_rect().height() * 0.35).clamp(180.0, 420.0);
                    egui::ScrollArea::vertical()
                        .id_salt("running_apps_scroll")
                        .max_height(apps_scroll_h)
                        .show(ui, |ui| {
                            for app in &self.running_apps {
                                let name_low = app.exe_name.to_ascii_lowercase();
                                let path_low = app.full_path.to_ascii_lowercase();
                                if !q.is_empty() && !name_low.contains(&q) && !path_low.contains(&q)
                                {
                                    continue;
                                }
                                let already = self
                                    .draft_settings
                                    .app_split_apps
                                    .iter()
                                    .any(|x| x == &name_low || (!path_low.is_empty() && x == &path_low));
                                ui.horizontal(|ui| {
                                    let btn_lbl = if already { "Убрать" } else { "+ Добавить" };
                                    if ui.small_button(btn_lbl).clicked() {
                                        if already {
                                            self.draft_settings.app_split_apps.retain(|x| {
                                                x != &name_low && (path_low.is_empty() || x != &path_low)
                                            });
                                        } else {
                                            self.draft_settings
                                                .app_split_apps
                                                .push(name_low.clone());
                                        }
                                        self.settings_dirty = true;
                                    }
                                    let lbl = format!("{} ({})", app.exe_name, app.pid_count);
                                    let r = ui.label(RichText::new(lbl).strong());
                                    if !app.full_path.is_empty() {
                                        r.on_hover_text(&app.full_path);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&app.full_path).small().weak(),
                                            )
                                            .truncate(),
                                        );
                                    }
                                });
                            }
                        });
                }
            }

            ui.add_space(8.0);
            if ui
                .add_enabled(
                    self.settings_dirty && !self.busy,
                    egui::Button::new("Применить фильтрацию и настройки"),
                )
                .clicked()
            {
                let _ = self
                    .tx
                    .send(WorkerCmd::SaveSettings(self.draft_settings.clone()));
                self.settings_dirty = false;
            }
        });

        ui.add_space(10.0);
        self.render_special_settings_card(ui, false);

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            ui.label(RichText::new("Система").size(15.0).strong());
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "Автозапуск Windows (задача ZapretLite): {}",
                    if autostart_now { "включён" } else { "выключен" }
                ));
                if ui
                    .add_enabled(
                        !self.busy,
                        egui::Button::new(if autostart_now {
                            "Отключить"
                        } else {
                            "Включить"
                        }),
                    )
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::SetAutostart(!autostart_now));
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(!self.busy, egui::Button::new("Починить драйвер WinDivert"))
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::RepairDriver);
                }
                if ui
                    .add_enabled(
                        !self.busy,
                        egui::Button::new(
                            RichText::new("Завершить службу полностью")
                                .color(Color32::from_rgb(248, 113, 113)),
                        ),
                    )
                    .clicked()
                {
                    let _ = self.tx.send(WorkerCmd::ShutdownDaemon);
                }
            });
            if let Some(st) = &self.status {
                ui.add_space(8.0);
                ui.label(
                    RichText::new(format!("Каталог: {}", st.app_root))
                        .small()
                        .weak(),
                );
            }
            ui.label(
                RichText::new(
                    "Окно закроется, а программа останется работать в фоне рядом с часами.",
                )
                .small()
                .weak(),
            );
        });

        ui.add_space(10.0);
        Self::card(ui, |ui| {
            self.render_updates_section(ui, "settings_update_channel", false);
        });
    }

    fn render_updates_section(&mut self, ui: &mut egui::Ui, combo_id: &str, compact: bool) {
        let mut selected_channel = self.draft_settings.update_channel;
        let mut channel_changed = false;
        let mut check_clicked = false;
        let mut install_url: Option<String> = None;

        let active_info = self
            .update_info
            .as_ref()
            .filter(|i| i.channel == selected_channel)
            .cloned();

        if compact {
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Обновления").strong());
                ui.label(
                    RichText::new(format!("v{CURRENT_VERSION}"))
                        .size(12.0)
                        .weak(),
                );
                if self.update_checking {
                    ui.colored_label(Color32::from_rgb(245, 158, 11), "Проверка...");
                } else if let Some(info) = &active_info {
                    if info.is_update_available {
                        let tag_label = if info.is_prerelease {
                            format!("Доступно: {} (beta)", info.latest_tag)
                        } else {
                            format!("Доступно: {}", info.latest_tag)
                        };
                        ui.colored_label(Color32::from_rgb(34, 197, 94), tag_label);
                    } else {
                        ui.label(RichText::new("Актуально").size(12.0).weak());
                    }
                } else if self.update_error.is_some() {
                    ui.colored_label(Color32::from_rgb(248, 113, 113), "Ошибка");
                } else if !self.draft_settings.auto_check_updates {
                    ui.label(RichText::new("Автопроверка выкл.").size(12.0).weak());
                } else {
                    ui.label(RichText::new("Не проверялось").size(12.0).weak());
                }

                egui::ComboBox::from_id_salt(combo_id)
                    .selected_text(selected_channel.short_label())
                    .width(78.0)
                    .show_ui(ui, |ui| {
                        for ch in UpdateChannel::ALL {
                            if ui
                                .selectable_value(&mut selected_channel, ch, ch.label())
                                .changed()
                            {
                                channel_changed = true;
                            }
                        }
                    });
                if ui
                    .add_enabled(
                        !self.busy && !self.update_checking,
                        egui::Button::new("Проверить"),
                    )
                    .clicked()
                {
                    check_clicked = true;
                }
            });

            if let Some(info) = &active_info {
                if info.is_update_available {
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(url) = &info.download_url {
                            if ui
                                .add_enabled(
                                    !self.busy,
                                    egui::Button::new(format!(
                                        "Скачать и установить {}",
                                        info.latest_tag
                                    )),
                                )
                                .clicked()
                            {
                                install_url = Some(url.clone());
                            }
                        } else {
                            ui.label(
                                RichText::new("Установщик не найден в релизе —")
                                    .small()
                                    .color(Color32::from_rgb(245, 158, 11)),
                            );
                        }
                        ui.hyperlink_to("Страница релиза", &info.release_url);
                    });
                    let notes = info.release_notes.trim();
                    if !notes.is_empty() {
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new("Что нового")
                            .id_salt(format!("{combo_id}_notes"))
                            .default_open(false)
                            .show(ui, |ui| {
                                render_release_notes(
                                    ui,
                                    notes,
                                    &info.latest_tag,
                                    &format!("{combo_id}_notes_scroll"),
                                );
                            });
                    }
                }
            } else if let Some(err) = &self.update_error {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(
                        RichText::new(err)
                            .small()
                            .color(Color32::from_rgb(248, 113, 113)),
                    )
                    .wrap(),
                );
            }
        } else {
            ui.label(
                RichText::new("Обновления приложения (GitHub Releases)")
                    .size(15.0)
                    .strong(),
            );
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Текущая версия: v{CURRENT_VERSION}"));
                ui.add_space(8.0);
                ui.label("Канал:");
                egui::ComboBox::from_id_salt(combo_id)
                    .selected_text(selected_channel.label())
                    .width(165.0)
                    .show_ui(ui, |ui| {
                        for ch in UpdateChannel::ALL {
                            if ui
                                .selectable_value(&mut selected_channel, ch, ch.label())
                                .changed()
                            {
                                channel_changed = true;
                            }
                        }
                    });
                if ui
                    .add_enabled(
                        !self.busy && !self.update_checking,
                        egui::Button::new("Проверить обновления"),
                    )
                    .clicked()
                {
                    check_clicked = true;
                }
            });
            ui.add_space(4.0);
            let mut auto_check = self.draft_settings.auto_check_updates;
            if ui
                .checkbox(
                    &mut auto_check,
                    "Проверять обновления автоматически при запуске",
                )
                .on_hover_text("Вручную проверять и устанавливать обновления можно в любой момент")
                .changed()
            {
                self.save_setting_now(|s| s.auto_check_updates = auto_check);
            }
            ui.add_space(6.0);
            if self.update_checking {
                ui.colored_label(
                    Color32::from_rgb(245, 158, 11),
                    format!(
                        "Проверка обновлений на GitHub (канал: {})...",
                        selected_channel.label()
                    ),
                );
            } else if let Some(info) = &active_info {
                if info.is_update_available {
                    let badge = if info.is_prerelease {
                        " (pre-release)"
                    } else {
                        ""
                    };
                    ui.colored_label(
                        Color32::from_rgb(34, 197, 94),
                        format!("Доступна новая версия: {}{badge}", info.latest_tag),
                    );
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if let Some(url) = &info.download_url {
                            if ui
                                .add_enabled(
                                    !self.busy,
                                    egui::Button::new(format!(
                                        "Скачать и установить {}",
                                        info.latest_tag
                                    )),
                                )
                                .clicked()
                            {
                                install_url = Some(url.clone());
                            }
                        } else {
                            ui.label(
                                RichText::new("В релизе не найден zapret-lite-setup.exe —")
                                    .small()
                                    .color(Color32::from_rgb(245, 158, 11)),
                            );
                        }
                        ui.hyperlink_to("Страница релиза", &info.release_url);
                    });
                    let notes = info.release_notes.trim();
                    if !notes.is_empty() {
                        ui.add_space(4.0);
                        egui::CollapsingHeader::new("Что нового")
                            .id_salt(format!("{combo_id}_notes"))
                            .default_open(false)
                            .show(ui, |ui| {
                                render_release_notes(
                                    ui,
                                    notes,
                                    &info.latest_tag,
                                    &format!("{combo_id}_notes_scroll"),
                                );
                            });
                    }
                } else {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Установлена актуальная версия (последний релиз: {}, канал: {}).",
                                info.latest_tag,
                                info.channel.label()
                            ))
                            .small()
                            .weak(),
                        )
                        .wrap(),
                    );
                }
            } else if let Some(err) = &self.update_error {
                ui.add(
                    egui::Label::new(
                        RichText::new(err)
                            .small()
                            .color(Color32::from_rgb(248, 113, 113)),
                    )
                    .wrap(),
                );
            } else {
                ui.label(
                    RichText::new("Нажмите «Проверить обновления», чтобы запросить релизы GitHub.")
                        .small()
                        .weak(),
                );
            }
        }

        if channel_changed {
            self.set_update_channel(selected_channel);
        } else if check_clicked {
            self.request_update_check(selected_channel, false);
        } else if let Some(url) = install_url {
            if let Some(info) = &active_info {
                save_pending_whats_new(
                    &resolve_app_root(),
                    &info.latest_tag,
                    &info.release_notes,
                    &info.release_url,
                );
            }
            let _ = self.tx.send(WorkerCmd::InstallAppUpdate(url));
        }
    }

    fn render_logs(&mut self, ui: &mut egui::Ui, _viewport_w: f32, viewport_h: f32) {
        Self::card_sized(ui, Some(viewport_h), |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("Фильтр:");
                let filter_w = (ui.available_width() - 320.0).clamp(120.0, 320.0);
                ui.add(egui::TextEdit::singleline(&mut self.log_filter).desired_width(filter_w));
                if ui.button("Обновить").clicked() {
                    let _ = self.tx.send(WorkerCmd::RefreshLogs);
                }
                if ui.button("Скопировать для поддержки").clicked() {
                    ui.ctx().copy_text(build_support_report(
                        self.status.as_ref(),
                        self.probe.as_ref(),
                        &self.logs,
                    ));
                    self.toast = Some((
                        "Отчёт и логи скопированы".into(),
                        false,
                        Instant::now(),
                    ));
                }
                if ui.button("Очистить").clicked() {
                    let _ = self.tx.send(WorkerCmd::ClearLogs);
                }
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(4.0);
            let filter = self.log_filter.to_lowercase();
            if self.logs.is_empty() {
                ui.label(RichText::new("Журнал пока пуст.").weak());
            } else {
                let log_h = ui.available_height().max(120.0);
                egui::ScrollArea::vertical()
                    .id_salt("logs_scroll")
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .max_height(log_h)
                    .show(ui, |ui| {
                        let text_w = (ui.available_width() - 4.0).max(120.0);
                        ui.set_min_width(text_w);
                        for line in &self.logs {
                            if filter.is_empty() || line.to_lowercase().contains(&filter) {
                                ui.add(
                                    egui::Label::new(RichText::new(line).monospace().size(12.0))
                                        .wrap(),
                                );
                            }
                        }
                    });
            }
        });
    }
}

impl eframe::App for ZapretApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        if self.daemon_gone {
            return;
        }

        let is_simple = self.is_simple_ui();
        let mut switch_mode: Option<UiMode> = None;

        egui::TopBottomPanel::top("nav_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                ui.spacing_mut().button_padding = Vec2::new(6.0, 3.0);
                ui.label(RichText::new("zapret-lite").strong().size(15.5));
                ui.separator();
                let mut changed_tab = false;
                let tabs: &[(Tab, &str)] = if is_simple {
                    &[(Tab::Overview, "Главное"), (Tab::Settings, "Настройки")]
                } else {
                    &[
                        (Tab::Overview, "Главное"),
                        (Tab::Strategies, "Стратегии"),
                        (Tab::Lists, "Списки"),
                        (Tab::Settings, "Настройки"),
                        (Tab::Logs, "Логи"),
                    ]
                };
                for &(tab, label) in tabs {
                    if ui.selectable_label(self.tab == tab, label).clicked() && self.tab != tab {
                        self.tab = tab;
                        changed_tab = true;
                    }
                }
                if changed_tab {
                    let _ = self
                        .tx
                        .send(WorkerCmd::SetLogsPolling(self.tab == Tab::Logs));
                    if self.tab == Tab::Logs {
                        let _ = self.tx.send(WorkerCmd::RefreshLogs);
                    }
                    if self.tab == Tab::Lists {
                        let _ = self.tx.send(WorkerCmd::LoadListMeta);
                    }
                    if self.tab == Tab::Strategies {
                        let _ = self.tx.send(WorkerCmd::LoadStrategies);
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    for mode in [UiMode::Advanced, UiMode::Simple] {
                        let tooltip = match mode {
                            UiMode::Simple => "Упрощённый интерфейс без лишних терминов",
                            UiMode::Advanced => "Стратегии, списки, логи и тонкие параметры",
                        };
                        if ui
                            .selectable_label(self.draft_settings.ui_mode == mode, mode.label())
                            .on_hover_text(tooltip)
                            .clicked()
                            && self.draft_settings.ui_mode != mode
                        {
                            switch_mode = Some(mode);
                        }
                    }
                    if self.busy {
                        ui.add_space(6.0);
                        let busy_text = if is_simple {
                            if self.status.as_ref().is_some_and(|s| s.auto_tune_running) {
                                "Подбираем..."
                            } else {
                                "Подождите..."
                            }
                        } else {
                            "Выполняется..."
                        };
                        ui.label(RichText::new(busy_text).color(Color32::from_rgb(245, 158, 11)));
                    }
                });
            });
            ui.add_space(4.0);
        });

        if let Some(mode) = switch_mode {
            self.set_ui_mode(mode);
        }

        if let Some((msg, is_err, _)) = &self.toast {
            let shown = if is_simple {
                human_toast(msg, *is_err)
            } else {
                msg.clone()
            };
            egui::TopBottomPanel::bottom("toast_bar").show(ctx, |ui| {
                ui.add_space(2.0);
                let col = if *is_err {
                    Color32::from_rgb(248, 113, 113)
                } else {
                    Color32::from_rgb(74, 222, 128)
                };
                ui.add(egui::Label::new(RichText::new(shown).color(col)).wrap());
                ui.add_space(2.0);
            });
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            let viewport_w = ui.available_width();
            let viewport_h = ui.available_height();
            match self.tab {
                Tab::Strategies => self.render_strategies(ui, viewport_w, viewport_h),
                Tab::Lists => self.render_lists(ui, viewport_w, viewport_h),
                Tab::Logs => self.render_logs(ui, viewport_w, viewport_h),
                Tab::Overview | Tab::Settings => {
                    let scroll_reserve = ui.spacing().scroll.allocated_width() + 2.0;
                    let content_w = (viewport_w - scroll_reserve).max(240.0);
                    egui::ScrollArea::vertical()
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            let locked_w = ui.available_width().min(content_w);
                            ui.allocate_ui_with_layout(
                                Vec2::new(locked_w, 0.0),
                                egui::Layout::top_down(egui::Align::Min),
                                |ui| {
                                    ui.set_min_width(locked_w);
                                    ui.set_max_width(locked_w);
                                    match self.tab {
                                        Tab::Overview => self.render_overview(ui),
                                        Tab::Settings => self.render_settings(ui),
                                        _ => {}
                                    }
                                },
                            );
                        });
                }
            }
        });

        if let Some((tag, notes, release_url)) = self.whats_new_popup.clone() {
            let mut dismiss = false;
            let mut open = true;
            let screen = ctx.screen_rect();
            egui::Area::new(egui::Id::new("whats_new_backdrop"))
                .order(egui::Order::Foreground)
                .fixed_pos(screen.min)
                .show(ctx, |ui| {
                    let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                    ui.painter()
                        .rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(8, 10, 14, 175));
                });

            let max_w = (screen.width() - 48.0).clamp(320.0, 560.0);
            let max_h = (screen.height() - 64.0).clamp(240.0, 460.0);
            egui::Window::new(format!("Что нового в {tag}"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .order(egui::Order::Foreground)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(max_w, max_h))
                .show(ctx, |ui| {
                    render_release_notes(ui, &notes, &tag, "whats_new_popup_scroll");
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.hyperlink_to("Страница релиза на GitHub", &release_url);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Понятно").strong().color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(22, 101, 52))
                                    .min_size(Vec2::new(110.0, 30.0)),
                                )
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
                });

            if dismiss || !open {
                self.whats_new_popup = None;
                mark_whats_new_seen(&resolve_app_root(), CURRENT_VERSION);
            }
        }
    }
}

fn format_uptime(secs: u64) -> String {
    if secs == 0 {
        return "—".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}ч {m:02}м {s:02}с")
    } else if m > 0 {
        format!("{m}м {s:02}с")
    } else {
        format!("{s}с")
    }
}

fn ensure_daemon_started() {
    if is_daemon_alive() {
        return;
    }
    if spawn_sibling_exe("zapret-lite-svc.exe").is_ok() {
        let deadline = Instant::now() + Duration::from_secs(4);
        while Instant::now() < deadline {
            if is_daemon_alive() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MdSpan {
    Plain(String),
    Bold(String),
    Code(String),
    Link { label: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum MdBlock {
    Heading { level: u8, text: String },
    Paragraph(Vec<MdSpan>),
    Bullet(Vec<MdSpan>),
    Quote(Vec<Vec<MdSpan>>),
    Separator,
}

fn is_safe_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn parse_inline_md(input: &str) -> Vec<MdSpan> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    let flush_plain = |buf: &mut String, out: &mut Vec<MdSpan>| {
        if !buf.is_empty() {
            out.push(MdSpan::Plain(std::mem::take(buf)));
        }
    };

    while i < chars.len() {
        // Inline code: `...`
        if chars[i] == '`' {
            if let Some(rel_end) = chars[i + 1..].iter().position(|&c| c == '`') {
                let end = i + 1 + rel_end;
                flush_plain(&mut buf, &mut out);
                let code: String = chars[i + 1..end].iter().collect();
                out.push(MdSpan::Code(code));
                i = end + 1;
                continue;
            }
        }
        // Bold: **...**
        if chars[i] == '*' && i + 1 < chars.len() && chars[i + 1] == '*' {
            let start = i + 2;
            let mut j = start;
            let mut found = None;
            while j + 1 < chars.len() {
                if chars[j] == '*' && chars[j + 1] == '*' {
                    found = Some(j);
                    break;
                }
                j += 1;
            }
            if let Some(end) = found {
                if end > start {
                    flush_plain(&mut buf, &mut out);
                    let text: String = chars[start..end].iter().collect();
                    out.push(MdSpan::Bold(text));
                    i = end + 2;
                    continue;
                }
            }
        }
        // Link: [label](url)
        if chars[i] == '[' {
            if let Some(rel_mid) = chars[i + 1..].iter().position(|&c| c == ']') {
                let mid = i + 1 + rel_mid;
                if mid + 1 < chars.len() && chars[mid + 1] == '(' {
                    if let Some(rel_end) = chars[mid + 2..].iter().position(|&c| c == ')') {
                        let end = mid + 2 + rel_end;
                        let label: String = chars[i + 1..mid].iter().collect();
                        let url: String = chars[mid + 2..end].iter().collect();
                        let url_trim = url.trim();
                        if !label.is_empty() && is_safe_http_url(url_trim) {
                            flush_plain(&mut buf, &mut out);
                            out.push(MdSpan::Link {
                                label,
                                url: url_trim.to_string(),
                            });
                            i = end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        buf.push(chars[i]);
        i += 1;
    }
    flush_plain(&mut buf, &mut out);
    out
}

fn parse_release_notes(notes: &str, latest_tag: &str) -> Vec<MdBlock> {
    let mut blocks: Vec<MdBlock> = Vec::new();
    let mut quote_lines: Vec<Vec<MdSpan>> = Vec::new();
    let mut skipped_title = false;
    let tag_lower = latest_tag.trim().to_ascii_lowercase();

    let flush_quote = |quote_lines: &mut Vec<Vec<MdSpan>>, blocks: &mut Vec<MdBlock>| {
        if !quote_lines.is_empty() {
            blocks.push(MdBlock::Quote(std::mem::take(quote_lines)));
        }
    };

    for raw in notes.lines() {
        let line = raw.trim();
        if line.is_empty() {
            flush_quote(&mut quote_lines, &mut blocks);
            continue;
        }
        // Horizontal rule: --- / *** / ___
        if line.len() >= 3
            && (line.chars().all(|c| c == '-')
                || line.chars().all(|c| c == '*')
                || line.chars().all(|c| c == '_'))
        {
            flush_quote(&mut quote_lines, &mut blocks);
            blocks.push(MdBlock::Separator);
            continue;
        }
        // Blockquote: > ...
        if let Some(rest) = line.strip_prefix('>') {
            let content = rest.trim_start();
            if !content.is_empty() {
                quote_lines.push(parse_inline_md(content));
            }
            continue;
        }
        flush_quote(&mut quote_lines, &mut blocks);

        // Headings: # / ## / ###
        let hashes = line.chars().take_while(|&c| c == '#').count();
        if (1..=6).contains(&hashes) {
            let after = &line[hashes..];
            if after.starts_with(' ') || after.starts_with('\t') {
                let text = after.trim().to_string();
                if hashes == 1
                    && !skipped_title
                    && blocks.is_empty()
                    && !tag_lower.is_empty()
                    && text.to_ascii_lowercase().contains(&tag_lower)
                {
                    skipped_title = true;
                    continue;
                }
                blocks.push(MdBlock::Heading {
                    level: hashes as u8,
                    text,
                });
                continue;
            }
        }
        // Bullet list: - / *
        if let Some(rest) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
            blocks.push(MdBlock::Bullet(parse_inline_md(rest.trim())));
            continue;
        }
        blocks.push(MdBlock::Paragraph(parse_inline_md(line)));
    }
    flush_quote(&mut quote_lines, &mut blocks);
    blocks
}

fn spans_to_layout_job(spans: &[MdSpan], base_size: f32, base_color: Color32) -> egui::text::LayoutJob {
    use egui::text::{LayoutJob, TextFormat};
    let mut job = LayoutJob::default();
    let plain_fmt = TextFormat {
        font_id: egui::FontId::new(base_size, FontFamily::Proportional),
        color: base_color,
        ..Default::default()
    };
    let bold_fmt = TextFormat {
        font_id: egui::FontId::new(base_size, FontFamily::Proportional),
        color: Color32::from_rgb(241, 245, 249),
        ..Default::default()
    };
    // Match proportional font metrics so inline code shares the exact baseline (consola has extra lineGap).
    let code_fmt = TextFormat {
        font_id: egui::FontId::new(base_size, FontFamily::Proportional),
        color: Color32::from_rgb(186, 230, 253),
        background: Color32::from_rgb(36, 45, 61),
        ..Default::default()
    };
    let link_fmt = TextFormat {
        font_id: egui::FontId::new(base_size, FontFamily::Proportional),
        color: Color32::from_rgb(96, 165, 250),
        ..Default::default()
    };

    let mut after_code = false;
    for span in spans {
        let lead = if after_code { 1.5 } else { 0.0 };
        match span {
            MdSpan::Plain(t) => {
                job.append(t, lead, plain_fmt.clone());
                after_code = false;
            }
            MdSpan::Bold(t) => {
                job.append(t, lead, bold_fmt.clone());
                after_code = false;
            }
            MdSpan::Code(t) => {
                job.append(" ", 1.5, code_fmt.clone());
                job.append(t, 0.0, code_fmt.clone());
                job.append(" ", 0.0, code_fmt.clone());
                after_code = true;
            }
            MdSpan::Link { label, .. } => {
                job.append(label, lead, link_fmt.clone());
                after_code = false;
            }
        }
    }
    job
}

fn render_md_spans(ui: &mut egui::Ui, spans: &[MdSpan], base_size: f32, base_color: Color32) {
    let has_links = spans.iter().any(|s| matches!(s, MdSpan::Link { .. }));
    if !has_links {
        let job = spans_to_layout_job(spans, base_size, base_color);
        ui.add(egui::Label::new(job).wrap());
        return;
    }

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let mut chunk: Vec<MdSpan> = Vec::new();
        for span in spans {
            if let MdSpan::Link { label, url } = span {
                if !chunk.is_empty() {
                    let job = spans_to_layout_job(&chunk, base_size, base_color);
                    ui.add(egui::Label::new(job).wrap());
                    chunk.clear();
                }
                ui.hyperlink_to(
                    RichText::new(label)
                        .size(base_size)
                        .color(Color32::from_rgb(96, 165, 250)),
                    url,
                );
            } else {
                chunk.push(span.clone());
            }
        }
        if !chunk.is_empty() {
            let job = spans_to_layout_job(&chunk, base_size, base_color);
            ui.add(egui::Label::new(job).wrap());
        }
    });
}

fn render_release_notes(ui: &mut egui::Ui, notes: &str, latest_tag: &str, scroll_salt: &str) {
    let blocks = parse_release_notes(notes, latest_tag);
    if blocks.is_empty() {
        return;
    }
    let inner_w = (ui.available_width() - 22.0).max(160.0);
    egui::Frame::NONE
        .fill(Color32::from_rgb(18, 22, 30))
        .stroke(Stroke::new(1.0_f32, Color32::from_rgb(44, 52, 68)))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            egui::ScrollArea::vertical()
                .id_salt(scroll_salt)
                .max_height(280.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    let body_color = Color32::from_rgb(203, 213, 225);
                    let muted_color = Color32::from_rgb(148, 163, 184);
                    let mut first = true;
                    for block in &blocks {
                        match block {
                            MdBlock::Heading { level, text } => {
                                if !first {
                                    ui.add_space(6.0);
                                }
                                let size = match level {
                                    1 => 14.0,
                                    2 => 13.0,
                                    _ => 12.2,
                                };
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text)
                                            .size(size)
                                            .strong()
                                            .color(Color32::from_rgb(241, 245, 249)),
                                    )
                                    .wrap(),
                                );
                                ui.add_space(2.0);
                            }
                            MdBlock::Paragraph(spans) => {
                                render_md_spans(ui, spans, 12.2, body_color);
                                ui.add_space(3.0);
                            }
                            MdBlock::Bullet(spans) => {
                                ui.horizontal_top(|ui| {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("•")
                                            .size(12.5)
                                            .color(Color32::from_rgb(96, 165, 250)),
                                    );
                                    ui.vertical(|ui| {
                                        render_md_spans(ui, spans, 12.2, body_color);
                                    });
                                });
                                ui.add_space(2.0);
                            }
                            MdBlock::Quote(lines) => {
                                ui.add_space(2.0);
                                egui::Frame::NONE
                                    .fill(Color32::from_rgb(24, 30, 42))
                                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(56, 70, 94)))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        ui.set_min_width((ui.available_width() - 4.0).max(120.0));
                                        for qline in lines {
                                            render_md_spans(ui, qline, 11.6, muted_color);
                                        }
                                    });
                                ui.add_space(2.0);
                            }
                            MdBlock::Separator => {
                                ui.add_space(4.0);
                                ui.separator();
                                ui.add_space(4.0);
                            }
                        }
                        first = false;
                    }
                });
        });
}

fn main() -> eframe::Result<()> {
    let Some(_guard) = SingleInstanceMutex::try_acquire(r"Local\ZapretLiteGuiMutex") else {
        return Ok(());
    };

    ensure_daemon_started();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("zapret-lite")
        .with_inner_size([920.0, 660.0])
        .with_min_inner_size([640.0, 440.0]);
    if let Ok(icon) = eframe::icon_data::from_png_bytes(include_bytes!("../app_icon.png")) {
        viewport = viewport.with_icon(icon);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Glow,
        vsync: true,
        ..Default::default()
    };

    eframe::run_native(
        "zapret-lite",
        options,
        Box::new(|cc| Ok(Box::new(ZapretApp::new(cc)))),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_release_notes_strips_markdown_and_extracts_links() {
        let md = "\
# zapret-lite v1.9.0-beta.2-lite

Вторая бета-версия: добавлена проверка `YouTubeThrottle`.

## Что нового

- В таблице появилась строка `YouTube GGC (googlevideo)`.
- Запустите **от имени администратора**.

---

> **AI-Assisted / Vibe-Coded Project**
> Ссылки: [zapret2-gui](https://github.com/mqclass/zapret2-gui) · [zapret2](https://github.com/bol-van/zapret2)
";
        let blocks = parse_release_notes(md, "v1.9.0-beta.2-lite");
        // Duplicate H1 matching latest_tag is skipped
        assert!(matches!(blocks[0], MdBlock::Paragraph(_)));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MdBlock::Heading { level: 2, text } if text == "Что нового")));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Separator)));
        assert_eq!(
            blocks
                .iter()
                .filter(|b| matches!(b, MdBlock::Bullet(_)))
                .count(),
            2
        );
        let quote = blocks.iter().find_map(|b| match b {
            MdBlock::Quote(lines) => Some(lines),
            _ => None,
        });
        let quote = quote.expect("quote block expected");
        assert_eq!(quote.len(), 2);
        assert!(quote[1].iter().any(|s| matches!(
            s,
            MdSpan::Link { label, url }
                if label == "zapret2-gui" && url == "https://github.com/mqclass/zapret2-gui"
        )));
    }
}

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui;

use zapret_lite::app_split::RunningAppInfo;
use zapret_lite::config::{Settings, UpdateChannel};
use zapret_lite::i18n::{is_en, tr, LangMode};
use zapret_lite::ipc::{is_daemon_alive, send_request, Request, Response, StatusPayload};
use zapret_lite::lists::ListMeta;
use zapret_lite::probes::{DiagnosticsReport, StrategyProbeResult};
use zapret_lite::strategies::StrategyMeta;
use zapret_lite::updater::{
    check_for_update, download_and_launch_installer, UpdateInfo,
};
use zapret_lite::win32::spawn_sibling_exe;

pub enum WorkerCmd {
    EnsureDaemonStarted,
    RefreshStatus,
    RefreshLogs,
    Start,
    Stop,
    Restart,
    SetStrategy(String),
    SaveSettings {
        settings: Settings,
        quiet_toast: bool,
    },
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
    SetLang(LangMode),
    ShutdownDaemon,
    SetLogsPolling(bool),
    SetWindowState {
        focused: bool,
        minimized: bool,
    },
    CheckAppUpdate {
        silent: bool,
        channel: UpdateChannel,
    },
    InstallAppUpdate(String),
}

pub enum WorkerEvent {
    DaemonReady,
    DaemonError(String),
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

/// Computes a lightweight fingerprint for `StatusPayload` so unchanged polls skip repainting.
fn status_fingerprint(st: &StatusPayload, focused: bool) -> u64 {
    let mut h = DefaultHasher::new();
    st.running.hash(&mut h);
    st.pid.hash(&mut h);
    st.engine.hash(&mut h);
    st.strategy_id.hash(&mut h);
    if focused {
        st.uptime_secs.hash(&mut h);
    }
    ((st.engine_ws_mb * 2.0).round() as i32).hash(&mut h);
    ((st.daemon_ws_mb * 2.0).round() as i32).hash(&mut h);
    st.autostart_enabled.hash(&mut h);
    st.elevated.hash(&mut h);
    st.windivert_running.hash(&mut h);
    st.last_error.hash(&mut h);
    st.watchdog_status.hash(&mut h);
    st.spotify_rpc_available.hash(&mut h);
    st.spotify_rpc_status.hash(&mut h);
    st.smart_hosts_active.hash(&mut h);
    st.smart_hosts_status.hash(&mut h);
    st.youtube_throttle_status.hash(&mut h);
    st.external_hosts_warnings.hash(&mut h);
    st.system_proxy_warning.hash(&mut h);
    st.app_split_active.hash(&mut h);
    st.app_split_status.hash(&mut h);
    st.auto_tune_running.hash(&mut h);
    st.auto_tune_done.hash(&mut h);
    st.auto_tune_total.hash(&mut h);
    st.auto_tune_current.hash(&mut h);
    st.strategies_count.hash(&mut h);
    st.daemon_version.hash(&mut h);
    serde_json::to_string(&st.settings).ok().hash(&mut h);
    st.last_probe
        .as_ref()
        .map(|p| p.timestamp_epoch)
        .hash(&mut h);
    h.finish()
}

fn ensure_daemon_once() -> Result<(), String> {
    if is_daemon_alive() {
        return Ok(());
    }
    spawn_sibling_exe("zapret-lite-svc.exe").map_err(|e| {
        if is_en() {
            format!("Failed to launch zapret-lite-svc.exe: {e}")
        } else {
            format!("Не удалось запустить zapret-lite-svc.exe: {e}")
        }
    })?;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if is_daemon_alive() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(tr(
        "Служба zapret-lite-svc не ответила за 4 секунды. Убедитесь, что приложение запущено от имени администратора и не заблокировано антивирусом.",
        "zapret-lite-svc did not respond within 4 seconds. Make sure the app is running as administrator and not blocked by antivirus.",
    )
    .to_string())
}

pub fn spawn_worker(ctx: egui::Context) -> (Sender<WorkerCmd>, Receiver<WorkerEvent>) {
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCmd>();
    let (ev_tx, ev_rx) = mpsc::channel::<WorkerEvent>();

    let _ = std::thread::Builder::new()
        .name("ui-ipc-worker".to_string())
        .spawn(move || {
            let mut poll_logs = false;
            let mut win_focused = true;
            let mut win_minimized = false;
            let mut daemon_ready = false;
            let mut last_poll = Instant::now() - Duration::from_secs(30);
            let mut last_status_fp: Option<u64> = None;
            let mut last_logs_hash: Option<u64> = None;

            let send_ev = |ev: WorkerEvent| {
                let _ = ev_tx.send(ev);
                ctx.request_repaint();
            };

            let fetch_status = || match send_request(&Request::Status) {
                Ok(Response::Status(st)) => Some(st),
                _ => None,
            };

            let emit_status_if_changed =
                |st: StatusPayload, force: bool, last_fp: &mut Option<u64>, focused: bool| {
                    let fp = status_fingerprint(&st, focused);
                    if force || *last_fp != Some(fp) {
                        *last_fp = Some(fp);
                        send_ev(WorkerEvent::Status(st));
                    }
                };

            let emit_logs_if_changed =
                |lines: Vec<String>, force: bool, last_h: &mut Option<u64>| {
                    let mut h = DefaultHasher::new();
                    lines.hash(&mut h);
                    let digest = h.finish();
                    if force || *last_h != Some(digest) {
                        *last_h = Some(digest);
                        send_ev(WorkerEvent::Logs(lines));
                    }
                };

            loop {
                match cmd_rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(cmd) => match cmd {
                        WorkerCmd::EnsureDaemonStarted => {
                            match ensure_daemon_once() {
                                Ok(()) => {
                                    daemon_ready = true;
                                    send_ev(WorkerEvent::DaemonReady);
                                    if let Some(st) = fetch_status() {
                                        emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    }
                                    if let Ok(Response::Strategies { items }) =
                                        send_request(&Request::ListStrategies)
                                    {
                                        send_ev(WorkerEvent::Strategies(items));
                                    }
                                    if let Ok(Response::Lists { items }) =
                                        send_request(&Request::ListMeta)
                                    {
                                        send_ev(WorkerEvent::ListMeta(items));
                                    }
                                    if let Ok(Response::ListContent { name, content }) =
                                        send_request(&Request::ReadList {
                                            name: "list-exclude-user.txt".into(),
                                        })
                                    {
                                        send_ev(WorkerEvent::ListContent { name, content });
                                    }
                                    last_poll = Instant::now();
                                }
                                Err(err) => {
                                    daemon_ready = false;
                                    send_ev(WorkerEvent::DaemonError(err));
                                }
                            }
                        }
                        WorkerCmd::SetLogsPolling(on) => {
                            poll_logs = on;
                        }
                        WorkerCmd::SetWindowState { focused, minimized } => {
                            let became_active =
                                (focused && !win_focused) || (!minimized && win_minimized);
                            win_focused = focused;
                            win_minimized = minimized;
                            if became_active && daemon_ready {
                                // Immediate refresh upon returning focus or restoring window.
                                last_poll = Instant::now() - Duration::from_secs(30);
                            }
                        }
                        WorkerCmd::RefreshStatus => {
                            if let Some(st) = fetch_status() {
                                emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                            }
                        }
                        WorkerCmd::RefreshLogs => {
                            if let Ok(Response::Logs { lines }) = send_request(&Request::GetLogs) {
                                emit_logs_if_changed(lines, true, &mut last_logs_hash);
                            }
                        }
                        WorkerCmd::Start => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::Start) {
                                Ok(Response::Status(st)) => {
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    send_ev(WorkerEvent::Toast(
                                        tr("Обход запущен", "Bypass started").into(),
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
                        WorkerCmd::Stop => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::Stop) {
                                Ok(Response::Status(st)) => {
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    send_ev(WorkerEvent::Toast(
                                        tr("Обход остановлен", "Bypass stopped").into(),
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
                        WorkerCmd::Restart => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::Restart) {
                                Ok(Response::Status(st)) => {
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    send_ev(WorkerEvent::Toast(
                                        tr("Обход перезапущен", "Bypass restarted").into(),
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
                        WorkerCmd::SetStrategy(id) => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::SetStrategy {
                                strategy_id: id.clone(),
                            }) {
                                Ok(Response::Status(st)) => {
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    send_ev(WorkerEvent::Toast(
                                        if is_en() {
                                            format!("Strategy switched: {id}")
                                        } else {
                                            format!("Стратегия переключена: {id}")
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
                        WorkerCmd::SaveSettings {
                            settings,
                            quiet_toast,
                        } => {
                            if !quiet_toast {
                                send_ev(WorkerEvent::Busy(true));
                            }
                            match send_request(&Request::SetSettings { settings }) {
                                Ok(Response::Status(st)) => {
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    if !quiet_toast {
                                        send_ev(WorkerEvent::Toast(
                                            tr("Настройки сохранены", "Settings saved").into(),
                                            false,
                                        ));
                                    }
                                }
                                Ok(Response::Error { message }) | Err(message) => {
                                    send_ev(WorkerEvent::Toast(message, true));
                                }
                                _ => {}
                            }
                            if !quiet_toast {
                                send_ev(WorkerEvent::Busy(false));
                            }
                        }
                        WorkerCmd::RunProbe => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::RunProbe) {
                                Ok(Response::Probe { report }) => {
                                    send_ev(WorkerEvent::Probe(report));
                                    if let Some(st) = fetch_status() {
                                        emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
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
                                                    if is_en() {
                                                        format!(
                                                            "Best strategy: {id} ({}/{}, avg {} ms)",
                                                            r.score,
                                                            r.max_score(),
                                                            r.average_ms.unwrap_or(0)
                                                        )
                                                    } else {
                                                        format!(
                                                            "Лучшая стратегия: {id} ({}/{}, ср. {} мс)",
                                                            r.score,
                                                            r.max_score(),
                                                            r.average_ms.unwrap_or(0)
                                                        )
                                                    }
                                                })
                                        });
                                        emit(WorkerEvent::AutoTune {
                                            results,
                                            applied: applied_strategy.clone(),
                                        });
                                        if let Ok(Response::Status(st)) =
                                            send_request(&Request::Status)
                                        {
                                            emit(WorkerEvent::Status(st));
                                        }
                                        let msg = summary.unwrap_or_else(|| match applied_strategy {
                                            Some(id) => {
                                                if is_en() {
                                                    format!("AutoTune applied: {id}")
                                                } else {
                                                    format!("Автоподбор применил: {id}")
                                                }
                                            }
                                            None => tr(
                                                "Рабочая стратегия не найдена",
                                                "No working strategy found",
                                            )
                                            .into(),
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
                                tr(
                                    "Запрошена остановка автоподбора...",
                                    "Stopping AutoTune...",
                                )
                                .into(),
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
                                        emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    }
                                    send_ev(WorkerEvent::Toast(
                                        if is_en() {
                                            format!(
                                                "Synced: {} (FV1 {}, FV2 {}, kinlay0 {}, Lua {})",
                                                report.total,
                                                report.flowseal_v1,
                                                report.flowseal_v2,
                                                report.kinlay0_v2,
                                                report.zapret2_lua
                                            )
                                        } else {
                                            format!(
                                                "Синхронизировано: {} (FV1 {}, FV2 {}, kinlay0 {}, Lua {})",
                                                report.total,
                                                report.flowseal_v1,
                                                report.flowseal_v2,
                                                report.kinlay0_v2,
                                                report.zapret2_lua
                                            )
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
                        WorkerCmd::LoadListMeta => {
                            if let Ok(Response::Lists { items }) = send_request(&Request::ListMeta)
                            {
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
                                        if is_en() {
                                            format!(
                                                "Auto-list pruned: removed {removed}, remaining {remaining}"
                                            )
                                        } else {
                                            format!(
                                                "Авто-список очищен от исключений: удалено {removed}, осталось {remaining}"
                                            )
                                        },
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
                                        if is_en() {
                                            format!(
                                                "Auto-list cleared: removed {removed}, remaining {remaining}"
                                            )
                                        } else {
                                            format!(
                                                "Авто-список очищен: удалено {removed}, осталось {remaining}"
                                            )
                                        },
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
                            last_logs_hash = None;
                            send_ev(WorkerEvent::Logs(Vec::new()));
                        }
                        WorkerCmd::RepairDriver => {
                            send_ev(WorkerEvent::Busy(true));
                            match send_request(&Request::RepairDriver) {
                                Ok(Response::DriverRepaired { message }) => {
                                    send_ev(WorkerEvent::Toast(message, false));
                                    if let Some(st) = fetch_status() {
                                        emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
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
                                    emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                                    send_ev(WorkerEvent::Toast(
                                        if enabled {
                                            tr("Автозапуск Windows включён", "Windows autostart enabled").into()
                                        } else {
                                            tr("Автозапуск Windows выключен", "Windows autostart disabled").into()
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
                        WorkerCmd::SetLang(mode) => {
                            if let Ok(Response::Status(st)) =
                                send_request(&Request::SetLanguage { mode })
                            {
                                emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                            } else if let Some(st) = fetch_status() {
                                emit_status_if_changed(st, true, &mut last_status_fp, win_focused);
                            }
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
                                tr(
                                    "Скачивание обновления zapret-lite...",
                                    "Downloading zapret-lite update...",
                                )
                                .into(),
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

                if !daemon_ready || win_minimized {
                    continue;
                }
                let interval = if win_focused {
                    Duration::from_secs(2)
                } else {
                    Duration::from_secs(10)
                };
                if last_poll.elapsed() >= interval {
                    last_poll = Instant::now();
                    if let Some(st) = fetch_status() {
                        emit_status_if_changed(st, false, &mut last_status_fp, win_focused);
                    }
                    if poll_logs {
                        if let Ok(Response::Logs { lines }) = send_request(&Request::GetLogs) {
                            emit_logs_if_changed(lines, false, &mut last_logs_hash);
                        }
                    }
                }
            }
        });

    (cmd_tx, ev_rx)
}

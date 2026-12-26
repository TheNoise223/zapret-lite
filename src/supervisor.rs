use crate::config::{load_settings, save_settings, Settings};
use crate::ipc::StatusPayload;
use crate::probes::{
    pick_winner, run_full_diagnostics, run_quick_health, run_strategy_probe, DiagnosticsReport,
    ProbeStatus, StrategyProbeResult,
};
use crate::spotify_rpc::SpotifyRpcController;
use crate::strategies;
use crate::strategy_sync::{sync_from_github, SyncReport};
use crate::win32::{
    get_process_memory_mb, is_autostart_enabled, is_elevated, is_service_running, local_hms,
    terminate_stale_engines, JobObject, ABOVE_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW,
};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const MAX_LOG_LINES: usize = 500;

struct RunningEngine {
    child: Child,
    job: JobObject,
    pid: u32,
    engine_label: String,
    started_at: Instant,
}

struct Inner {
    settings: Settings,
    running: Option<RunningEngine>,
    logs: VecDeque<String>,
    last_error: Option<String>,
    last_probe: Option<DiagnosticsReport>,
    watchdog_status: String,
    auto_tune_running: bool,
    auto_tune_cancel: bool,
    auto_tune_done: usize,
    auto_tune_total: usize,
    auto_tune_current: Option<String>,
    shutting_down: bool,
    /// Monotonic counter incremented when watchdog settings change.
    watchdog_gen: u64,
}

pub type NotifyCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub struct Supervisor {
    root: PathBuf,
    inner: Mutex<Inner>,
    watchdog_cv: Condvar,
    notify: Mutex<Option<NotifyCallback>>,
    spotify_rpc: Arc<SpotifyRpcController>,
}

impl Supervisor {
    pub fn new(root: PathBuf) -> Arc<Self> {
        let settings = load_settings(&root);
        let watchdog_status = if settings.watchdog_enabled {
            format!("Ожидает (интервал {} мин)", settings.watchdog_interval_minutes)
        } else {
            "Выключен".to_string()
        };
        let mut logs = VecDeque::with_capacity(MAX_LOG_LINES);
        logs.push_back(format!(
            "[{}] Инициализация zapret-lite-svc (корень: {}, стратегия: {})",
            local_hms(),
            root.display(),
            settings.strategy_id
        ));

        let spotify_rpc = SpotifyRpcController::new(
            settings.spotify_rpc_enabled,
            settings.spotify_rpc_client_id.clone(),
        );

        Arc::new(Self {
            root,
            inner: Mutex::new(Inner {
                settings,
                running: None,
                logs,
                last_error: None,
                last_probe: None,
                watchdog_status,
                auto_tune_running: false,
                auto_tune_cancel: false,
                auto_tune_done: 0,
                auto_tune_total: 0,
                auto_tune_current: None,
                shutting_down: false,
                watchdog_gen: 0,
            }),
            watchdog_cv: Condvar::new(),
            notify: Mutex::new(None),
            spotify_rpc,
        })
    }

    pub fn set_notifier(&self, cb: NotifyCallback) {
        *self.notify.lock().unwrap() = Some(cb);
    }

    fn emit_notification(&self, title: &str, body: &str) {
        let enabled = self.inner.lock().unwrap().settings.notifications_enabled;
        if !enabled {
            return;
        }
        if let Some(cb) = self.notify.lock().unwrap().as_ref() {
            cb(title, body);
        }
    }

    pub fn root(&self) -> &PathBuf {
        &self.root
    }

    pub fn log(&self, msg: impl AsRef<str>) {
        let line = format!("[{}] {}", local_hms(), msg.as_ref());
        let mut g = self.inner.lock().unwrap();
        if g.logs.len() >= MAX_LOG_LINES {
            g.logs.pop_front();
        }
        g.logs.push_back(line);
    }

    pub fn logs(&self) -> Vec<String> {
        self.inner.lock().unwrap().logs.iter().cloned().collect()
    }

    pub fn clear_logs(&self) {
        self.inner.lock().unwrap().logs.clear();
    }

    fn refresh_exit_locked(g: &mut Inner) {
        if let Some(eng) = g.running.as_mut() {
            if let Ok(Some(status)) = eng.child.try_wait() {
                let msg = format!(
                    "[{}] Движок {} (PID {}) завершился: {status}",
                    local_hms(),
                    eng.engine_label,
                    eng.pid
                );
                if g.logs.len() >= MAX_LOG_LINES {
                    g.logs.pop_front();
                }
                g.logs.push_back(msg);
                g.running = None;
            }
        }
    }

    pub fn should_auto_start(&self) -> bool {
        self.inner.lock().unwrap().settings.auto_start_bypass
    }

    /// Lightweight snapshot for the tray icon and context menu (no subprocess spawns).
    pub fn tray_snapshot(&self) -> (bool, bool, bool, String, String) {
        let mut g = self.inner.lock().unwrap();
        Self::refresh_exit_locked(&mut g);
        let (running, engine) = match &g.running {
            Some(eng) => (true, eng.engine_label.clone()),
            None => (false, String::new()),
        };
        let degraded = g
            .last_probe
            .as_ref()
            .map(|p| !p.degraded_services().is_empty())
            .unwrap_or(false);
        (
            running,
            degraded,
            g.auto_tune_running,
            g.settings.strategy_id.clone(),
            engine,
        )
    }

    pub fn status(&self) -> StatusPayload {
        let (daemon_ws_mb, daemon_priv_mb) = get_process_memory_mb(std::process::id());
        let mut g = self.inner.lock().unwrap();
        Self::refresh_exit_locked(&mut g);

        let (running, pid, engine, uptime_secs, engine_ws_mb, engine_priv_mb) =
            if let Some(eng) = &g.running {
                let (ws, pm) = get_process_memory_mb(eng.pid);
                (
                    true,
                    Some(eng.pid),
                    eng.engine_label.clone(),
                    eng.started_at.elapsed().as_secs(),
                    ws,
                    pm,
                )
            } else {
                let fallback = strategies::find_in(&self.root, &g.settings.strategy_id)
                    .map(|s| s.engine.label().to_string())
                    .unwrap_or_else(|| "winws".to_string());
                (false, None, fallback, 0, 0.0, 0.0)
            };

        let strategies_count = strategies::all_strategies(&self.root).len();

        StatusPayload {
            running,
            pid,
            engine,
            strategy_id: g.settings.strategy_id.clone(),
            uptime_secs,
            engine_ws_mb,
            engine_priv_mb,
            daemon_ws_mb,
            daemon_priv_mb,
            settings: g.settings.clone(),
            autostart_enabled: is_autostart_enabled(),
            elevated: is_elevated(),
            windivert_running: is_service_running("WinDivert"),
            last_error: g.last_error.clone(),
            last_probe: g.last_probe.clone(),
            watchdog_status: g.watchdog_status.clone(),
            spotify_rpc_status: self.spotify_rpc.status(),
            smart_hosts_active: {
                let sh = crate::smart_hosts::load_state(&self.root);
                sh.active
            },
            smart_hosts_status: {
                let sh = crate::smart_hosts::load_state(&self.root);
                if sh.status_text.is_empty() {
                    "Ожидает проверки".to_string()
                } else {
                    sh.status_text
                }
            },
            youtube_throttle_status: {
                let sh = crate::smart_hosts::load_state(&self.root);
                if sh.youtube_status_text.is_empty() {
                    if g.settings.youtube_throttle_enabled {
                        "Включён (применяется)".to_string()
                    } else {
                        "Выключен".to_string()
                    }
                } else {
                    sh.youtube_status_text
                }
            },
            auto_tune_running: g.auto_tune_running,
            auto_tune_done: g.auto_tune_done,
            auto_tune_total: g.auto_tune_total,
            auto_tune_current: g.auto_tune_current.clone(),
            app_root: self.root.to_string_lossy().to_string(),
            strategies_count,
        }
    }

    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        let settings = {
            let mut g = self.inner.lock().unwrap();
            Self::refresh_exit_locked(&mut g);
            if g.running.is_some() {
                return Ok(());
            }
            g.settings.clone()
        };

        let stale = terminate_stale_engines(None);
        if stale > 0 {
            self.log(format!("Завершено зависших процессов движка: {stale}"));
            std::thread::sleep(Duration::from_millis(350));
        }

        let built = strategies::build_command(&self.root, &settings)?;
        {
            let root_clone = self.root.clone();
            let yt_enabled = settings.youtube_throttle_enabled;
            std::thread::spawn(move || {
                let _ = crate::smart_hosts::refresh_all(&root_clone, yt_enabled);
            });
        }
        let job = JobObject::create()?;

        let mut cmd = Command::new(&built.exe);
        cmd.args(&built.args)
            .current_dir(&built.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW | ABOVE_NORMAL_PRIORITY_CLASS);

        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let err = format!("Не удалось запустить {}: {e}", built.exe.display());
                self.inner.lock().unwrap().last_error = Some(err.clone());
                self.log(&err);
                return Err(err);
            }
        };

        if let Err(e) = job.assign_raw_handle(child.as_raw_handle()) {
            let _ = child.kill();
            let _ = child.wait();
            self.inner.lock().unwrap().last_error = Some(e.clone());
            self.log(&e);
            return Err(e);
        }

        let pid = child.id();
        if let Some(stdout) = child.stdout.take() {
            let sup = Arc::clone(self);
            std::thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        sup.log(format!("[engine] {trimmed}"));
                    }
                }
            });
        }
        if let Some(stderr) = child.stderr.take() {
            let sup = Arc::clone(self);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        sup.log(format!("[engine:err] {trimmed}"));
                    }
                }
            });
        }

        // Wait briefly to detect immediate startup failure (e.g. bad flag or WinDivert error).
        std::thread::sleep(Duration::from_millis(250));
        if let Ok(Some(exit)) = child.try_wait() {
            let err = format!(
                "{} сразу завершился с кодом {exit} (проверьте права администратора и логи)",
                built.engine.exe_name()
            );
            self.inner.lock().unwrap().last_error = Some(err.clone());
            self.log(&err);
            return Err(err);
        }

        {
            let mut g = self.inner.lock().unwrap();
            g.last_error = None;
            g.running = Some(RunningEngine {
                child,
                job,
                pid,
                engine_label: built.engine.label().to_string(),
                started_at: Instant::now(),
            });
        }

        self.log(format!(
            "Обход запущен: {} (PID {pid}, стратегия {}, режим {:?}, auto_hostlist={})",
            built.engine.label(),
            settings.strategy_id,
            settings.split_tunnel_mode,
            settings.auto_hostlist_enabled
        ));
        Ok(())
    }

    pub fn stop(&self) {
        let eng = self.inner.lock().unwrap().running.take();
        if let Some(mut e) = eng {
            let _ = e.job.terminate(0);
            let deadline = Instant::now() + Duration::from_secs(3);
            while Instant::now() < deadline {
                if matches!(e.child.try_wait(), Ok(Some(_))) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let _ = e.child.kill();
            let _ = e.child.wait();
            drop(e.job);
            self.log(format!("Обход остановлен ({} PID {})", e.engine_label, e.pid));
        }
        // Small cooldown lets WinDivert release WFP callout cleanly before another start.
        std::thread::sleep(Duration::from_millis(300));
    }

    pub fn restart(self: &Arc<Self>) -> Result<(), String> {
        self.stop();
        self.start()
    }

    pub fn switch_strategy(self: &Arc<Self>, strategy_id: &str) -> Result<(), String> {
        if strategies::find_in(&self.root, strategy_id).is_none() {
            return Err(format!("Неизвестная стратегия: {strategy_id}"));
        }
        let was_running = {
            let mut g = self.inner.lock().unwrap();
            g.settings.strategy_id = strategy_id.to_string();
            let s = g.settings.clone();
            save_settings(&self.root, &s)?;
            Self::refresh_exit_locked(&mut g);
            g.running.is_some()
        };
        self.log(format!("Выбрана стратегия: {strategy_id}"));
        if was_running {
            self.restart()?;
        }
        Ok(())
    }

    pub fn spawn_spotify_rpc(&self) {
        self.spotify_rpc.spawn();
    }

    pub fn stop_spotify_rpc(&self) {
        self.spotify_rpc.stop();
    }

    pub fn update_settings(self: &Arc<Self>, new_settings: Settings) -> Result<(), String> {
        let norm = new_settings.normalized_for(&self.root);
        let rpc_enabled = norm.spotify_rpc_enabled;
        let rpc_client_id = norm.spotify_rpc_client_id.clone();
        let yt_throttle_enabled = norm.youtube_throttle_enabled;
        let (need_restart, need_watchdog_wake, need_hosts_refresh) = {
            let mut g = self.inner.lock().unwrap();
            Self::refresh_exit_locked(&mut g);
            let restart = g.running.is_some() && g.settings.engine_affecting_diff(&norm);
            let wd_changed = g.settings.watchdog_enabled != norm.watchdog_enabled
                || g.settings.watchdog_interval_minutes != norm.watchdog_interval_minutes;
            let hosts_changed = g.settings.youtube_throttle_enabled != norm.youtube_throttle_enabled;
            save_settings(&self.root, &norm)?;
            g.settings = norm;
            if wd_changed {
                g.watchdog_gen += 1;
                g.watchdog_status = if g.settings.watchdog_enabled {
                    format!("Ожидает (интервал {} мин)", g.settings.watchdog_interval_minutes)
                } else {
                    "Выключен".to_string()
                };
            }
            (restart, wd_changed, hosts_changed)
        };
        if need_watchdog_wake {
            self.watchdog_cv.notify_all();
        }
        if need_hosts_refresh {
            let root_clone = self.root.clone();
            std::thread::spawn(move || {
                let _ = crate::smart_hosts::refresh_all(&root_clone, yt_throttle_enabled);
            });
        }
        self.spotify_rpc.update_config(rpc_enabled, rpc_client_id);
        self.log("Настройки сохранены");
        if need_restart {
            self.restart()?;
        }
        Ok(())
    }

    pub fn run_probe(&self) -> DiagnosticsReport {
        self.log("Запуск проверки доступности...");
        let report = run_full_diagnostics();
        self.log(format!(
            "Проверка завершена: YT={} ({}мс), DC={} ({}мс), TG={}, X={}, CF={}",
            report.youtube.status.label(),
            report.youtube.latency_ms.unwrap_or(0),
            report.discord.status.label(),
            report.discord.latency_ms.unwrap_or(0),
            report.telegram.status.label(),
            report.twitter.status.label(),
            report.cloudflare.status.label(),
        ));
        self.inner.lock().unwrap().last_probe = Some(report.clone());
        report
    }

    pub fn sync_strategies(&self) -> Result<(SyncReport, Vec<strategies::StrategyMeta>), String> {
        self.log("Синхронизация стратегий с GitHub (Flowseal v1/v2 + kinlay0 + zapret2 Lua)...");
        let report = sync_from_github(&self.root)?;
        self.log(format!(
            "Синхронизация завершена: Flowseal v1={}, Flowseal v2={}, kinlay0={}, zapret2 Lua={}, всего={}, ассетов скопировано={}",
            report.flowseal_v1,
            report.flowseal_v2,
            report.kinlay0_v2,
            report.zapret2_lua,
            report.total,
            report.assets_copied
        ));
        if !report.skipped.is_empty() {
            self.log(format!("Пропущено файлов при разборе: {}", report.skipped.len()));
        }
        Ok((report, strategies::all_strategies(&self.root)))
    }

    pub fn cancel_auto_tune(&self) {
        let mut g = self.inner.lock().unwrap();
        if g.auto_tune_running {
            g.auto_tune_cancel = true;
        }
    }

    pub fn run_auto_tune(
        self: &Arc<Self>,
        strategy_ids: Option<Vec<String>>,
    ) -> Result<(Vec<StrategyProbeResult>, Option<String>), String> {
        let (original_id, was_running) = {
            let mut g = self.inner.lock().unwrap();
            if g.auto_tune_running {
                return Err("Автоподбор уже выполняется".to_string());
            }
            Self::refresh_exit_locked(&mut g);
            g.auto_tune_running = true;
            g.auto_tune_cancel = false;
            g.auto_tune_done = 0;
            g.auto_tune_total = 0;
            g.auto_tune_current = None;
            (g.settings.strategy_id.clone(), g.running.is_some())
        };

        let all = strategies::all_strategies(&self.root);
        let candidates: Vec<strategies::StrategyMeta> = match strategy_ids {
            Some(ids) if !ids.is_empty() => ids
                .into_iter()
                .filter_map(|id| all.iter().find(|m| m.id == id).cloned())
                .collect(),
            _ => {
                let fast = strategies::fast_auto_tune_ids(&self.root);
                fast.into_iter()
                    .filter_map(|id| all.iter().find(|m| m.id == id).cloned())
                    .collect()
            }
        };

        {
            let mut g = self.inner.lock().unwrap();
            g.auto_tune_total = candidates.len();
        }

        self.log(format!(
            "Старт автоподбора ({} стратегий)...",
            candidates.len()
        ));
        let mut results = Vec::new();
        let mut cancelled = false;

        for (idx, meta) in candidates.iter().enumerate() {
            {
                let mut g = self.inner.lock().unwrap();
                if g.auto_tune_cancel || g.shutting_down {
                    cancelled = true;
                    break;
                }
                g.auto_tune_done = idx;
                g.auto_tune_current = Some(meta.id.clone());
            }

            let res = self.probe_single_strategy(&meta.id, &meta.name);
            let tg_lbl = res
                .telegram
                .as_ref()
                .map(|m| m.status.label())
                .unwrap_or("—");
            let tw_lbl = res
                .twitter
                .as_ref()
                .map(|m| m.status.label())
                .unwrap_or("—");
            self.log(format!(
                "Автоподбор [{}/{} {}]: {}/{}, YT={}, DC={}, TG={}, X={}, ср.={}мс",
                idx + 1,
                candidates.len(),
                meta.id,
                res.score,
                res.max_score(),
                res.youtube.status.label(),
                res.discord.status.label(),
                tg_lbl,
                tw_lbl,
                res.average_ms.unwrap_or(0)
            ));
            results.push(res);

            let mut g = self.inner.lock().unwrap();
            g.auto_tune_done = idx + 1;
        }

        results.sort_by(|a, b| {
            let a_ok = a.error.is_none();
            let b_ok = b.error.is_none();
            b_ok.cmp(&a_ok).then_with(|| b.rank_key().cmp(&a.rank_key()))
        });

        let applied = if let Some(best) = pick_winner(&results) {
            let id = best.strategy_id.clone();
            let score = best.score;
            let max_score = best.max_score();
            let avg = best.average_ms.unwrap_or(0);
            {
                let mut g = self.inner.lock().unwrap();
                g.settings.strategy_id = id.clone();
                let s = g.settings.clone();
                let _ = save_settings(&self.root, &s);
            }
            if let Err(e) = self.restart() {
                self.log(format!("Ошибка запуска победителя {id}: {e}"));
                None
            } else {
                let prefix = if cancelled {
                    "Автоподбор остановлен, лучшая из проверенных:"
                } else {
                    "Автоподбор применил стратегию:"
                };
                self.log(format!("{prefix} {id} ({score}/{max_score}, ср. {avg} мс)"));
                self.emit_notification(
                    "zapret-lite",
                    &format!("Выбрана стратегия {id} ({score}/{max_score}, ср. {avg} мс)"),
                );
                Some(id)
            }
        } else {
            // Restore previous strategy state.
            {
                let mut g = self.inner.lock().unwrap();
                g.settings.strategy_id = original_id.clone();
                let s = g.settings.clone();
                let _ = save_settings(&self.root, &s);
            }
            if was_running {
                let _ = self.restart();
            } else {
                self.stop();
            }
            self.log(if cancelled {
                "Автоподбор остановлен, восстановлена исходная стратегия."
            } else {
                "Автоподбор не нашёл рабочей стратегии, восстановлена исходная."
            });
            None
        };

        {
            let mut g = self.inner.lock().unwrap();
            g.auto_tune_running = false;
            g.auto_tune_cancel = false;
            g.auto_tune_done = 0;
            g.auto_tune_total = 0;
            g.auto_tune_current = None;
        }
        Ok((results, applied))
    }

    fn probe_single_strategy(self: &Arc<Self>, strategy_id: &str, name: &str) -> StrategyProbeResult {
        {
            let mut g = self.inner.lock().unwrap();
            g.settings.strategy_id = strategy_id.to_string();
        }
        let mk_err = |err: String| StrategyProbeResult {
            strategy_id: strategy_id.to_string(),
            strategy_name: name.to_string(),
            youtube: crate::probes::ProbeMetric {
                target: "YouTube".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: err.clone(),
            },
            discord: crate::probes::ProbeMetric {
                target: "Discord".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: err.clone(),
            },
            telegram: None,
            twitter: None,
            score: 0,
            average_ms: None,
            error: Some(err),
        };

        if let Err(e) = self.restart() {
            return mk_err(e);
        }
        std::thread::sleep(Duration::from_millis(700));
        let (yt, dc, tg, tw) = run_strategy_probe();
        let score = yt.status.score() + dc.status.score() + tg.status.score() + tw.status.score();
        let lats: Vec<u64> = [yt.latency_ms, dc.latency_ms, tg.latency_ms, tw.latency_ms]
            .into_iter()
            .flatten()
            .collect();
        let avg = (!lats.is_empty()).then(|| lats.iter().sum::<u64>() / lats.len() as u64);

        StrategyProbeResult {
            strategy_id: strategy_id.to_string(),
            strategy_name: name.to_string(),
            youtube: yt,
            discord: dc,
            telegram: Some(tg),
            twitter: Some(tw),
            score,
            average_ms: avg,
            error: None,
        }
    }

    pub fn spawn_watchdog(self: &Arc<Self>) {
        let sup = Arc::clone(self);
        std::thread::spawn(move || loop {
            let (wait, gen_before, enabled) = {
                let mut g = sup.inner.lock().unwrap();
                if g.shutting_down {
                    break;
                }
                let mins = g.settings.watchdog_interval_minutes.max(1) as u64;
                let en = g.settings.watchdog_enabled;
                if !en {
                    g.watchdog_status = "Выключен".to_string();
                }
                (Duration::from_secs(mins * 60), g.watchdog_gen, en)
            };

            let (timed_out, shutting_down, gen_after) = {
                let g = sup.inner.lock().unwrap();
                let (g2, res) = sup
                    .watchdog_cv
                    .wait_timeout_while(g, wait, |st| {
                        !st.shutting_down && st.watchdog_gen == gen_before
                    })
                    .unwrap();
                (res.timed_out(), g2.shutting_down, g2.watchdog_gen)
            };

            if shutting_down {
                break;
            }
            if gen_after != gen_before || !timed_out || !enabled {
                continue;
            }

            let is_running = {
                let mut g = sup.inner.lock().unwrap();
                Self::refresh_exit_locked(&mut g);
                g.running.is_some() && !g.auto_tune_running
            };
            if !is_running {
                sup.inner.lock().unwrap().watchdog_status = "Обход остановлен".to_string();
                continue;
            }

            sup.inner.lock().unwrap().watchdog_status = "Проверка...".to_string();
            let (yt, dc) = run_quick_health();
            let ok = yt.status == ProbeStatus::Operational && dc.status == ProbeStatus::Operational;
            if ok {
                let msg = format!(
                    "OK ({}) · YT {}мс, DC {}мс",
                    local_hms(),
                    yt.latency_ms.unwrap_or(0),
                    dc.latency_ms.unwrap_or(0)
                );
                sup.inner.lock().unwrap().watchdog_status = msg;
                sup.log(format!(
                    "Watchdog: ОК (YT {}мс, DC {}мс)",
                    yt.latency_ms.unwrap_or(0),
                    dc.latency_ms.unwrap_or(0)
                ));
            } else {
                let warn = format!(
                    "Деградация ({}) · YT={}, DC={} — автоподбор",
                    local_hms(),
                    yt.status.label(),
                    dc.status.label()
                );
                sup.inner.lock().unwrap().watchdog_status = warn.clone();
                sup.log(format!("Watchdog: {warn}"));
                sup.emit_notification("zapret-lite", &format!("Watchdog обнаружил сбой: YT={}, DC={}. Запущен автоподбор.", yt.status.label(), dc.status.label()));
                if let Ok((_, applied)) = sup.run_auto_tune(None) {
                    let after = match applied {
                        Some(id) => format!("Переключено на {id} ({})", local_hms()),
                        None => format!("Сбой, рабочая стратегия не найдена ({})", local_hms()),
                    };
                    sup.inner.lock().unwrap().watchdog_status = after;
                }
            }
        });
    }

    pub fn shutdown(&self) {
        {
            let mut g = self.inner.lock().unwrap();
            g.shutting_down = true;
        }
        self.watchdog_cv.notify_all();
        self.stop();
        self.log("Служба zapret-lite-svc завершена");
    }
}

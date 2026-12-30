use crate::app_split::AppSplitController;
use crate::config::{load_settings, save_settings, Settings};
use crate::exclusions;
use crate::ipc::StatusPayload;
use crate::lists;
use crate::probes::{
    pick_winner, run_canary_baseline, run_canary_probes_with, run_full_diagnostics,
    run_quick_health, run_strategy_probe_with, DiagnosticsReport, ProbeMetric, ProbeStatus,
    StrategyProbeResult,
};
#[cfg(feature = "spotify-rpc")]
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
    autostart_enabled: bool,
    smart_hosts_state: crate::smart_hosts::SmartHostsState,
    proxy_warning: Option<String>,
    proxy_warning_checked_at: Instant,
}

pub type NotifyCallback = Arc<dyn Fn(&str, &str) + Send + Sync>;

pub struct Supervisor {
    root: PathBuf,
    inner: Mutex<Inner>,
    watchdog_cv: Condvar,
    notify: Mutex<Option<NotifyCallback>>,
    #[cfg(feature = "spotify-rpc")]
    spotify_rpc: Arc<SpotifyRpcController>,
    app_split: Mutex<AppSplitController>,
}

impl Supervisor {
    pub fn new(root: PathBuf) -> Arc<Self> {
        let settings = load_settings(&root);
        let watchdog_status = if settings.watchdog_enabled {
            if crate::i18n::is_en() {
                format!("Waiting (interval {} min)", settings.watchdog_interval_minutes)
            } else {
                format!("Ожидает (интервал {} мин)", settings.watchdog_interval_minutes)
            }
        } else {
            crate::i18n::tr("Выключен", "Disabled").to_string()
        };
        let mut logs = VecDeque::with_capacity(MAX_LOG_LINES);
        logs.push_back(format!(
            "[{}] Инициализация zapret-lite-svc (корень: {}, стратегия: {})",
            local_hms(),
            root.display(),
            settings.strategy_id
        ));

        #[cfg(feature = "spotify-rpc")]
        let spotify_rpc = SpotifyRpcController::new(
            settings.spotify_rpc_enabled,
            settings.spotify_rpc_client_id.clone(),
        );

        // Ensure generated preset exclusion files are up to date and auto-list has no excluded overlaps.
        if let Err(e) = exclusions::sync_preset_files(&root, &settings) {
            logs.push_back(format!(
                "[{}] Предупреждение: не удалось обновить пресеты исключений: {e}",
                local_hms()
            ));
        }
        let excluded_for_auto = exclusions::all_winws_excluded_domains(&root, &settings);
        if !excluded_for_auto.is_empty() {
            if let Ok((removed, remaining)) = lists::prune_auto_hostlist(&root, &excluded_for_auto) {
                if removed > 0 {
                    logs.push_back(format!(
                        "[{}] Авто-список очищен от исключений при старте: удалено {removed}, осталось {remaining}",
                        local_hms()
                    ));
                }
            }
        }
        // Perform read-only external hosts conflict scan so UI shows warnings immediately.
        let smart_hosts_state = {
            let watched = exclusions::watched_hosts_conflict_domains(&settings);
            let conflicts = crate::smart_hosts::scan_external_hosts_conflicts(&watched);
            let mut sh_state = crate::smart_hosts::load_state(&root);
            if sh_state.external_hosts_warnings != conflicts {
                sh_state.external_hosts_warnings = conflicts;
                crate::smart_hosts::save_state(&root, &sh_state);
            }
            crate::smart_hosts::localize_state(
                &mut sh_state,
                settings.smart_hosts_enabled,
                settings.youtube_throttle_enabled,
            );
            sh_state
        };
        let autostart_enabled = is_autostart_enabled();
        let proxy_warning =
            crate::smart_hosts::detect_system_proxy_youtube_warning(settings.youtube_throttle_enabled);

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
                autostart_enabled,
                smart_hosts_state,
                proxy_warning,
                proxy_warning_checked_at: Instant::now(),
            }),
            watchdog_cv: Condvar::new(),
            notify: Mutex::new(None),
            #[cfg(feature = "spotify-rpc")]
            spotify_rpc,
            app_split: Mutex::new(AppSplitController::default()),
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

    pub fn set_autostart_cached(&self, enabled: bool) {
        self.inner.lock().unwrap().autostart_enabled = enabled;
    }

    pub fn status(&self) -> StatusPayload {
        let (daemon_ws_mb, daemon_priv_mb) = get_process_memory_mb(std::process::id());
        let (
            running,
            pid,
            engine_opt,
            uptime_secs,
            settings,
            autostart_enabled,
            last_error,
            last_probe,
            watchdog_status,
            sh,
            proxy_warning_cached,
            need_proxy_refresh,
            auto_tune_running,
            auto_tune_done,
            auto_tune_total,
            auto_tune_current,
        ) = {
            let mut g = self.inner.lock().unwrap();
            Self::refresh_exit_locked(&mut g);
            let (running, pid, eng_lbl, up) = if let Some(eng) = &g.running {
                (true, Some(eng.pid), Some(eng.engine_label.clone()), eng.started_at.elapsed().as_secs())
            } else {
                (false, None, None, 0)
            };
            let need_proxy = g.settings.youtube_throttle_enabled
                && g.proxy_warning_checked_at.elapsed() >= Duration::from_secs(30);
            (
                running,
                pid,
                eng_lbl,
                up,
                g.settings.clone(),
                g.autostart_enabled,
                g.last_error.clone(),
                g.last_probe.clone(),
                g.watchdog_status.clone(),
                g.smart_hosts_state.clone(),
                g.proxy_warning.clone(),
                need_proxy,
                g.auto_tune_running,
                g.auto_tune_done,
                g.auto_tune_total,
                g.auto_tune_current.clone(),
            )
        };

        // Perform all external OS / lock calls outside `self.inner.lock()`.
        let (engine_ws_mb, engine_priv_mb) = match pid {
            Some(p) => get_process_memory_mb(p),
            None => (0.0, 0.0),
        };
        let engine = engine_opt.unwrap_or_else(|| {
            strategies::find_in(&self.root, &settings.strategy_id)
                .map(|s| s.engine.label().to_string())
                .unwrap_or_else(|| "winws".to_string())
        });
        let strategies_count = strategies::count(&self.root);
        let (app_split_active, app_split_status) = self.app_split.lock().unwrap().status();
        let windivert_running = is_service_running("WinDivert");
        let system_proxy_warning = if !settings.youtube_throttle_enabled {
            None
        } else if need_proxy_refresh {
            let warn = crate::smart_hosts::detect_system_proxy_youtube_warning(true);
            let mut g = self.inner.lock().unwrap();
            g.proxy_warning = warn.clone();
            g.proxy_warning_checked_at = Instant::now();
            warn
        } else {
            proxy_warning_cached
        };

        StatusPayload {
            running,
            pid,
            engine,
            strategy_id: settings.strategy_id.clone(),
            uptime_secs,
            engine_ws_mb,
            engine_priv_mb,
            daemon_ws_mb,
            daemon_priv_mb,
            autostart_enabled,
            elevated: is_elevated(),
            windivert_running,
            last_error,
            last_probe,
            watchdog_status,
            #[cfg(feature = "spotify-rpc")]
            spotify_rpc_available: true,
            #[cfg(not(feature = "spotify-rpc"))]
            spotify_rpc_available: false,
            #[cfg(feature = "spotify-rpc")]
            spotify_rpc_status: self.spotify_rpc.status(),
            #[cfg(not(feature = "spotify-rpc"))]
            spotify_rpc_status: crate::i18n::tr(
                "Не установлено (доступно в установщике)",
                "Not installed (available in installer)",
            )
            .to_string(),
            smart_hosts_active: sh.active && settings.smart_hosts_enabled,
            smart_hosts_status: if !settings.smart_hosts_enabled {
                if sh.status_text.is_empty() {
                    crate::i18n::tr("Отключён пользователем", "Disabled by user").to_string()
                } else {
                    sh.status_text.clone()
                }
            } else if sh.status_text.is_empty() {
                crate::i18n::tr("Ожидает проверки", "Waiting for check").to_string()
            } else {
                sh.status_text.clone()
            },
            youtube_throttle_status: if !settings.youtube_throttle_enabled {
                if crate::smart_hosts::is_disabled_status(&sh.youtube_status_text) {
                    sh.youtube_status_text.clone()
                } else {
                    crate::i18n::tr("Выключен", "Disabled").to_string()
                }
            } else if sh.youtube_status_text.is_empty()
                || crate::smart_hosts::is_disabled_status(&sh.youtube_status_text)
            {
                crate::i18n::tr("Включён (применяется)", "Enabled (applying)").to_string()
            } else {
                sh.youtube_status_text.clone()
            },
            external_hosts_warnings: sh.external_hosts_warnings,
            system_proxy_warning,
            app_split_active,
            app_split_status,
            auto_tune_running,
            auto_tune_done,
            auto_tune_total,
            auto_tune_current,
            app_root: self.root.to_string_lossy().to_string(),
            strategies_count,
            daemon_version: crate::updater::CURRENT_VERSION.to_string(),
            settings,
        }
    }

    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        self.start_internal(true)
    }

    fn start_internal(self: &Arc<Self>, refresh_hosts: bool) -> Result<(), String> {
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

        match lists::ensure_user_lists(&self.root) {
            Ok(created) if !created.is_empty() => {
                self.log(format!(
                    "Созданы недостающие файлы списков: {}",
                    created.join(", ")
                ));
            }
            Ok(_) => {}
            Err(e) => {
                self.log(format!("Предупреждение: не удалось создать файлы списков: {e}"));
            }
        }

        if let Err(e) = exclusions::sync_preset_files(&self.root, &settings) {
            self.log(format!("Предупреждение: не удалось записать пресеты исключений: {e}"));
        }
        let excluded_for_auto = exclusions::all_winws_excluded_domains(&self.root, &settings);
        if !excluded_for_auto.is_empty() {
            if let Ok((removed, remaining)) =
                lists::prune_auto_hostlist(&self.root, &excluded_for_auto)
            {
                if removed > 0 {
                    self.log(format!(
                        "Авто-список очищен от исключений: удалено {removed}, осталось {remaining}"
                    ));
                }
            }
        }

        let built = strategies::build_command(&self.root, &settings)?;
        let effective_apps = exclusions::effective_app_split_apps(&settings);
        if let Err(e) = self.app_split.lock().unwrap().start(
            &self.root,
            settings.app_split_mode,
            &effective_apps,
            &built,
        ) {
            self.inner.lock().unwrap().last_error = Some(e.clone());
            self.log(format!("Ошибка фильтрации по программам: {e}"));
            return Err(e);
        }
        if refresh_hosts {
            self.refresh_smart_hosts_async_with(&settings);
        }
        let job = match JobObject::create() {
            Ok(j) => j,
            Err(e) => {
                self.app_split.lock().unwrap().stop();
                return Err(e);
            }
        };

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
                self.app_split.lock().unwrap().stop();
                let err = format!("Не удалось запустить {}: {e}", built.exe.display());
                self.inner.lock().unwrap().last_error = Some(err.clone());
                self.log(&err);
                return Err(err);
            }
        };

        if let Err(e) = job.assign_raw_handle(child.as_raw_handle()) {
            let _ = child.kill();
            let _ = child.wait();
            self.app_split.lock().unwrap().stop();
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
            self.app_split.lock().unwrap().stop();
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
            "Обход запущен: {} (PID {pid}, стратегия {}, режим {:?}, app_split={:?}, auto_hostlist={})",
            built.engine.label(),
            settings.strategy_id,
            settings.split_tunnel_mode,
            settings.app_split_mode,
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
        // Always release AppSplit WinDivert handles after engine exits.
        self.app_split.lock().unwrap().stop();
        // Small cooldown lets WinDivert release WFP callout cleanly before another start.
        std::thread::sleep(Duration::from_millis(300));
    }

    pub fn restart(self: &Arc<Self>) -> Result<(), String> {
        self.stop();
        self.start()
    }

    fn restart_engine_only(self: &Arc<Self>) -> Result<(), String> {
        self.stop();
        self.start_internal(false)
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
        #[cfg(feature = "spotify-rpc")]
        self.spotify_rpc.spawn();
    }

    pub fn stop_spotify_rpc(&self) {
        #[cfg(feature = "spotify-rpc")]
        self.spotify_rpc.stop();
    }

    fn refresh_smart_hosts_async_with(self: &Arc<Self>, settings: &Settings) {
        let sup = Arc::clone(self);
        let root_clone = self.root.clone();
        let sh_enabled = settings.smart_hosts_enabled;
        let yt_enabled = settings.youtube_throttle_enabled;
        let excluded = exclusions::smart_hosts_excluded_domains(&self.root, settings);
        let watched = exclusions::watched_hosts_conflict_domains(settings);
        std::thread::spawn(move || {
            let st = crate::smart_hosts::refresh_all(
                &root_clone,
                sh_enabled,
                yt_enabled,
                &excluded,
                &watched,
            );
            if crate::smart_hosts::is_hosts_error_status(&st.youtube_status_text) {
                sup.log(format!("YouTubeThrottle: {}", st.youtube_status_text));
            }
            if crate::smart_hosts::is_hosts_error_status(&st.status_text) {
                sup.log(format!("SmartHosts: {}", st.status_text));
            }
            sup.inner.lock().unwrap().smart_hosts_state = st;
        });
    }

    pub fn on_language_changed(&self) {
        let mut g = self.inner.lock().unwrap();
        let sh_en = g.settings.smart_hosts_enabled;
        let yt_en = g.settings.youtube_throttle_enabled;
        crate::smart_hosts::localize_state(&mut g.smart_hosts_state, sh_en, yt_en);
        g.proxy_warning_checked_at = Instant::now() - Duration::from_secs(60);
        if g.settings.watchdog_enabled {
            if g.watchdog_status.starts_with("Ожидает")
                || g.watchdog_status.starts_with("Waiting")
                || g.watchdog_status.starts_with("Выключен")
                || g.watchdog_status.starts_with("Disabled")
            {
                g.watchdog_status = if crate::i18n::is_en() {
                    format!("Waiting (interval {} min)", g.settings.watchdog_interval_minutes)
                } else {
                    format!("Ожидает (интервал {} мин)", g.settings.watchdog_interval_minutes)
                };
            } else if g.watchdog_status.starts_with("Обход остановлен")
                || g.watchdog_status.starts_with("Bypass stopped")
            {
                g.watchdog_status =
                    crate::i18n::tr("Обход остановлен", "Bypass stopped").to_string();
            } else if g.watchdog_status.starts_with("Проверка")
                || g.watchdog_status.starts_with("Checking")
            {
                g.watchdog_status = crate::i18n::tr("Проверка...", "Checking...").to_string();
            }
        } else {
            g.watchdog_status = crate::i18n::tr("Выключен", "Disabled").to_string();
        }
    }

    pub fn refresh_smart_hosts_async(self: &Arc<Self>) {
        let settings = self.inner.lock().unwrap().settings.clone();
        self.refresh_smart_hosts_async_with(&settings);
    }

    pub fn prune_auto_list(&self) -> Result<(usize, usize), String> {
        let settings = self.inner.lock().unwrap().settings.clone();
        let excluded = exclusions::all_winws_excluded_domains(&self.root, &settings);
        let (removed, remaining) = lists::prune_auto_hostlist(&self.root, &excluded)?;
        if removed > 0 {
            self.log(format!(
                "Авто-список очищен от исключений: удалено {removed}, осталось {remaining}"
            ));
        }
        Ok((removed, remaining))
    }

    pub fn clear_auto_list(&self) -> Result<(usize, usize), String> {
        let (removed, remaining) = lists::clear_auto_hostlist(&self.root)?;
        self.log(format!("Авто-список полностью очищен (удалено {removed} записей)"));
        Ok((removed, remaining))
    }

    pub fn update_settings(self: &Arc<Self>, new_settings: Settings) -> Result<(), String> {
        let norm = new_settings.normalized_for(&self.root);
        #[cfg(feature = "spotify-rpc")]
        let rpc_enabled = norm.spotify_rpc_enabled;
        #[cfg(feature = "spotify-rpc")]
        let rpc_client_id = norm.spotify_rpc_client_id.clone();
        let (
            need_restart,
            need_watchdog_wake,
            need_hosts_refresh,
            need_auto_prune,
            yt_changed,
            saved_settings,
        ) = {
            let mut g = self.inner.lock().unwrap();
            Self::refresh_exit_locked(&mut g);
            let restart = g.running.is_some() && g.settings.engine_affecting_diff(&norm);
            let wd_changed = g.settings.watchdog_enabled != norm.watchdog_enabled
                || g.settings.watchdog_interval_minutes != norm.watchdog_interval_minutes;
            let winws_presets_changed = exclusions::winws_presets_differ(&g.settings, &norm);
            let sh_presets_changed = exclusions::smart_hosts_presets_differ(&g.settings, &norm);
            let yt_changed = g.settings.youtube_throttle_enabled != norm.youtube_throttle_enabled;
            let hosts_changed = yt_changed
                || g.settings.smart_hosts_enabled != norm.smart_hosts_enabled
                || sh_presets_changed
                || winws_presets_changed;
            save_settings(&self.root, &norm)?;
            g.settings = norm;
            if wd_changed {
                g.watchdog_gen += 1;
                g.watchdog_status = if g.settings.watchdog_enabled {
                    if crate::i18n::is_en() {
                        format!("Waiting (interval {} min)", g.settings.watchdog_interval_minutes)
                    } else {
                        format!("Ожидает (интервал {} мин)", g.settings.watchdog_interval_minutes)
                    }
                } else {
                    crate::i18n::tr("Выключен", "Disabled").to_string()
                };
            }
            (
                restart,
                wd_changed,
                hosts_changed,
                winws_presets_changed,
                yt_changed,
                g.settings.clone(),
            )
        };
        if let Err(e) = exclusions::sync_preset_files(&self.root, &saved_settings) {
            self.log(format!("Предупреждение: не удалось синхронизировать пресеты: {e}"));
        }
        if need_auto_prune {
            let _ = self.prune_auto_list();
        }
        if need_watchdog_wake {
            self.watchdog_cv.notify_all();
        }
        if yt_changed {
            let warn = crate::smart_hosts::detect_system_proxy_youtube_warning(
                saved_settings.youtube_throttle_enabled,
            );
            let mut g = self.inner.lock().unwrap();
            g.proxy_warning = warn;
            g.proxy_warning_checked_at = Instant::now();
        }
        if need_hosts_refresh {
            self.refresh_smart_hosts_async_with(&saved_settings);
        }
        #[cfg(feature = "spotify-rpc")]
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
            "Проверка завершена: YT={} ({}мс), DC={} ({}мс), TG={}, CF={}",
            report.youtube.status.label(),
            report.youtube.latency_ms.unwrap_or(0),
            report.discord.status.label(),
            report.discord.latency_ms.unwrap_or(0),
            report.telegram.status.label(),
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
            "Старт автоподбора ({} стратегий). Базовый замер канареечных проверок без обхода...",
            candidates.len()
        ));
        self.stop();
        let (active_canaries, skipped_canaries, _baseline_metrics) = run_canary_baseline();
        let active_names: Vec<&str> = active_canaries.iter().map(|(n, _)| *n).collect();
        self.log(format!(
            "Канареечный baseline: активны [{}], пропущены [{}]",
            if active_names.is_empty() {
                "нет".to_string()
            } else {
                active_names.join(", ")
            },
            if skipped_canaries.is_empty() {
                "нет".to_string()
            } else {
                skipped_canaries.join(", ")
            }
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

            let res = self.probe_single_strategy(
                &meta.id,
                &meta.name,
                &active_canaries,
                &skipped_canaries,
            );
            let tg_lbl = res
                .telegram
                .as_ref()
                .map(|m| m.status.label())
                .unwrap_or("—");
            self.log(format!(
                "Автоподбор [{}/{} {}]: {}/{}, регр.канареек={}, YT={}, DC={}, TG={}, ср.={}мс",
                idx + 1,
                candidates.len(),
                meta.id,
                res.score,
                res.max_score(),
                res.canary_regressions,
                res.youtube.status.label(),
                res.discord.status.label(),
                tg_lbl,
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

    fn probe_single_strategy(
        self: &Arc<Self>,
        strategy_id: &str,
        name: &str,
        active_canaries: &[(&'static str, &'static str)],
        skipped_canaries: &[&'static str],
    ) -> StrategyProbeResult {
        {
            let mut g = self.inner.lock().unwrap();
            g.settings.strategy_id = strategy_id.to_string();
        }
        let mk_err = |err: String| StrategyProbeResult {
            strategy_id: strategy_id.to_string(),
            strategy_name: name.to_string(),
            youtube: ProbeMetric {
                target: "YouTube".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: err.clone(),
            },
            discord: ProbeMetric {
                target: "Discord".into(),
                status: ProbeStatus::Blocked,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: err.clone(),
            },
            telegram: None,
            twitter: None,
            canary_regressions: 0,
            canaries: Vec::new(),
            score: 0,
            average_ms: None,
            error: Some(err),
        };

        if let Err(e) = self.restart_engine_only() {
            return mk_err(e);
        }
        std::thread::sleep(Duration::from_millis(700));

        let shared_agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(4))
            .timeout_read(Duration::from_secs(6))
            .timeout(Duration::from_secs(8))
            .build();
        let active_owned = active_canaries.to_vec();
        let canary_agent = shared_agent.clone();
        let canary_handle =
            std::thread::spawn(move || run_canary_probes_with(&canary_agent, &active_owned));
        let (yt, dc, tg) = run_strategy_probe_with(&shared_agent);
        let mut canaries = canary_handle.join().unwrap_or_default();

        let canary_regressions = canaries
            .iter()
            .filter(|m| m.http_status.is_none())
            .count() as u32;

        for &skipped_name in skipped_canaries {
            canaries.push(ProbeMetric {
                target: skipped_name.to_string(),
                status: ProbeStatus::Degraded,
                latency_ms: None,
                http_status: None,
                bytes_read: 0,
                message: "Пропущена (baseline)".to_string(),
            });
        }

        let score = yt.status.score() + dc.status.score() + tg.status.score();
        let lats: Vec<u64> = [yt.latency_ms, dc.latency_ms, tg.latency_ms]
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
            twitter: None,
            canary_regressions,
            canaries,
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
                    g.watchdog_status = crate::i18n::tr("Выключен", "Disabled").to_string();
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
                sup.inner.lock().unwrap().watchdog_status =
                    crate::i18n::tr("Обход остановлен", "Bypass stopped").to_string();
                continue;
            }

            sup.inner.lock().unwrap().watchdog_status =
                crate::i18n::tr("Проверка...", "Checking...").to_string();
            let (yt, dc) = run_quick_health();
            let ok = yt.status == ProbeStatus::Operational && dc.status == ProbeStatus::Operational;
            if ok {
                let msg = if crate::i18n::is_en() {
                    format!(
                        "OK ({}) · YT {}ms, DC {}ms",
                        local_hms(),
                        yt.latency_ms.unwrap_or(0),
                        dc.latency_ms.unwrap_or(0)
                    )
                } else {
                    format!(
                        "OK ({}) · YT {}мс, DC {}мс",
                        local_hms(),
                        yt.latency_ms.unwrap_or(0),
                        dc.latency_ms.unwrap_or(0)
                    )
                };
                sup.inner.lock().unwrap().watchdog_status = msg;
                sup.log(format!(
                    "Watchdog: OK (YT {}ms, DC {}ms)",
                    yt.latency_ms.unwrap_or(0),
                    dc.latency_ms.unwrap_or(0)
                ));
            } else {
                let warn = if crate::i18n::is_en() {
                    format!(
                        "Degraded ({}) · YT={}, DC={} — auto-tuning",
                        local_hms(),
                        yt.status.label(),
                        dc.status.label()
                    )
                } else {
                    format!(
                        "Деградация ({}) · YT={}, DC={} — автоподбор",
                        local_hms(),
                        yt.status.label(),
                        dc.status.label()
                    )
                };
                sup.inner.lock().unwrap().watchdog_status = warn.clone();
                sup.log(format!("Watchdog: {warn}"));
                let balloon = if crate::i18n::is_en() {
                    format!(
                        "Watchdog detected a failure: YT={}, DC={}. Running AutoTune.",
                        yt.status.label(),
                        dc.status.label()
                    )
                } else {
                    format!(
                        "Watchdog обнаружил сбой: YT={}, DC={}. Запущен автоподбор.",
                        yt.status.label(),
                        dc.status.label()
                    )
                };
                sup.emit_notification("zapret-lite", &balloon);
                if let Ok((_, applied)) = sup.run_auto_tune(None) {
                    let after = match applied {
                        Some(id) => {
                            if crate::i18n::is_en() {
                                format!("Switched to {id} ({})", local_hms())
                            } else {
                                format!("Переключено на {id} ({})", local_hms())
                            }
                        }
                        None => {
                            if crate::i18n::is_en() {
                                format!("Failed, no working strategy found ({})", local_hms())
                            } else {
                                format!("Сбой, рабочая стратегия не найдена ({})", local_hms())
                            }
                        }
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

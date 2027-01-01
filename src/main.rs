#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod ui;

use std::collections::{BTreeSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Key, RichText, Stroke, Vec2};

use ui::lists::{render_lists, ListsAction};
use ui::logs::{render_logs, LogsAction};
use ui::markdown::{render_release_notes_sized, MdCache};
use ui::overview::{render_overview, OverviewAction, OverviewCtx};
use ui::settings::{render_settings, SettingsAction, SettingsCtx};
use ui::simple::{
    render_simple_overview, render_simple_settings, SimpleOverviewAction, SimpleOverviewCtx,
    SimpleSettingsAction, SimpleSettingsCtx,
};
use ui::state::{load_ui_state, save_ui_state, ThemeMode, UiState, MIN_HEIGHT, MIN_WIDTH};
use ui::strategies::{render_strategies, StrategiesAction, StrategiesCtx, StrategyFilterCache};
use ui::theme::{
    apply_palette, load_windows_fonts, status_dot, toggle_button, window_icon_for_palette, Palette,
};
use ui::updates::UpdatesAction;
use ui::worker::{spawn_worker, WorkerCmd, WorkerEvent};
use ui::{ConfirmAction, Tab, ToastItem};

use zapret_lite::app_split::RunningAppInfo;
use zapret_lite::config::{resolve_app_root, HomeBlockId, Settings, UiMode, UpdateChannel};
use zapret_lite::i18n::{is_en, set_lang_mode, tr, LangMode};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::lists::ListMeta;
use zapret_lite::probes::{DiagnosticsReport, StrategyProbeResult};
use zapret_lite::strategies::{builtin_strategies, StrategyMeta, StrategySource};
use zapret_lite::updater::{
    load_whats_new_state, mark_whats_new_seen, resolve_whats_new, save_pending_whats_new,
    UpdateInfo, CURRENT_VERSION,
};
use zapret_lite::win32::SingleInstanceMutex;

struct ZapretApp {
    app_root: PathBuf,
    ui_state: UiState,
    palette: Palette,
    tx: Sender<WorkerCmd>,
    rx: Receiver<WorkerEvent>,
    tab: Tab,
    status: Option<StatusPayload>,
    daemon_error: Option<String>,
    draft_settings: Settings,
    settings_dirty: bool,
    busy: bool,
    toasts: VecDeque<ToastItem>,
    probe: Option<DiagnosticsReport>,
    tune_results: Vec<StrategyProbeResult>,
    tune_applied: Option<String>,
    strategies: Vec<StrategyMeta>,
    strategy_filter_source: Option<StrategySource>,
    strategy_search: String,
    strategy_filter_cache: StrategyFilterCache,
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
    hidden_warnings: BTreeSet<String>,
    md_cache: MdCache,
    home_edit_mode: bool,
    daemon_gone: bool,
    app_split_manual_input: String,
    app_split_picker_open: bool,
    app_split_picker_search: String,
    running_apps: Vec<RunningAppInfo>,
    running_apps_loading: bool,
    confirm: Option<ConfirmAction>,
    last_focused: bool,
    last_minimized: bool,
    last_logs_poll_on: bool,
    focus_search_once: bool,
}

impl ZapretApp {
    fn new(cc: &eframe::CreationContext<'_>, app_root: PathBuf, ui_state: UiState) -> Self {
        load_windows_fonts(&cc.egui_ctx);
        let palette = Palette::for_mode(ui_state.theme_mode);
        apply_palette(&cc.egui_ctx, palette);

        let (tx, rx) = spawn_worker(cc.egui_ctx.clone());
        let _ = tx.send(WorkerCmd::EnsureDaemonStarted);
        let wn_state = load_whats_new_state(&app_root);
        let launched_updated = std::env::args().any(|a| a == "--updated");
        let whats_new_popup = resolve_whats_new(&wn_state, launched_updated, CURRENT_VERSION);
        if whats_new_popup.is_none() && wn_state.last_seen_version.trim().is_empty() {
            mark_whats_new_seen(&app_root, CURRENT_VERSION);
        }

        Self {
            app_root,
            ui_state,
            palette,
            tx,
            rx,
            tab: Tab::Overview,
            status: None,
            daemon_error: None,
            draft_settings: Settings::default(),
            settings_dirty: false,
            busy: false,
            toasts: VecDeque::new(),
            probe: None,
            tune_results: Vec::new(),
            tune_applied: None,
            strategies: builtin_strategies(),
            strategy_filter_source: None,
            strategy_search: String::new(),
            strategy_filter_cache: StrategyFilterCache::default(),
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
            hidden_warnings: BTreeSet::new(),
            md_cache: MdCache::default(),
            home_edit_mode: false,
            daemon_gone: false,
            app_split_manual_input: String::new(),
            app_split_picker_open: false,
            app_split_picker_search: String::new(),
            running_apps: Vec::new(),
            running_apps_loading: false,
            confirm: None,
            last_focused: true,
            last_minimized: false,
            last_logs_poll_on: false,
            focus_search_once: false,
        }
    }

    fn push_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        let message = msg.into();
        // Keep active error toasts visible instead of letting routine info messages overwrite them.
        if !is_error && self.toasts.front().map_or(false, |t| t.is_error) {
            if self.toasts.len() < 4 {
                self.toasts.push_back(ToastItem {
                    message,
                    is_error,
                    created_at: Instant::now(),
                });
            }
            return;
        }
        if self.toasts.len() >= 4 {
            self.toasts.pop_back();
        }
        self.toasts.push_front(ToastItem {
            message,
            is_error,
            created_at: Instant::now(),
        });
    }

    fn set_theme_mode(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        self.ui_state.theme_mode = mode;
        let prev_dark = self.palette.is_dark;
        self.palette = Palette::for_mode(mode);
        apply_palette(ctx, self.palette);
        if self.palette.is_dark != prev_dark {
            if let Some(icon) = window_icon_for_palette(self.palette.is_dark) {
                ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(std::sync::Arc::new(icon))));
            }
        }
        let _ = save_ui_state(&self.app_root, &self.ui_state);
    }

    fn set_lang_mode(&mut self, mode: LangMode) {
        self.ui_state.lang_mode = mode;
        set_lang_mode(mode);
        let _ = save_ui_state(&self.app_root, &self.ui_state);
        let _ = self.tx.send(WorkerCmd::SetLang(mode));
    }

    fn request_update_check(&mut self, channel: UpdateChannel, silent: bool) {
        self.update_checking = true;
        self.update_error = None;
        let _ = self.tx.send(WorkerCmd::CheckAppUpdate { silent, channel });
    }

    fn hidden_warnings_count(&self) -> usize {
        let Some(st) = self.status.as_ref() else {
            return 0;
        };
        let hosts_dismissed = !st.external_hosts_warnings.is_empty()
            && self.ui_state.dismissed_hosts_warnings_key.as_deref()
                == Some(ui::state::hosts_warnings_key(&st.external_hosts_warnings).as_str());
        let proxy_dismissed = st.system_proxy_warning.as_deref().map_or(false, |pw| {
            self.ui_state.dismissed_proxy_server.as_deref()
                == Some(ui::state::proxy_warning_key(pw).as_str())
        });
        [
            ("daemon_outdated", self.daemon_is_outdated()),
            ("not_elevated", !st.elevated),
            ("windivert_stopped", st.running && !st.windivert_running),
            ("daemon_error", st.last_error.is_some()),
        ]
        .iter()
        .filter(|(k, active)| *active && self.hidden_warnings.contains(*k))
        .count()
            + usize::from(hosts_dismissed)
            + usize::from(proxy_dismissed)
    }

    fn restore_all_warnings(&mut self) {
        self.hidden_warnings.clear();
        self.ui_state.dismissed_hosts_warnings_key = None;
        self.ui_state.dismissed_proxy_server = None;
        let _ = save_ui_state(&self.app_root, &self.ui_state);
    }

    fn daemon_is_outdated(&self) -> bool {
        self.status
            .as_ref()
            .map_or(false, |st| st.daemon_version != CURRENT_VERSION)
    }

    fn set_ui_mode(&mut self, mode: UiMode) {
        if self.draft_settings.ui_mode == mode {
            return;
        }
        self.draft_settings.ui_mode = mode;
        if mode == UiMode::Simple && !matches!(self.tab, Tab::Overview | Tab::Settings) {
            self.tab = Tab::Overview;
        }
        self.sync_logs_polling();
        if self.daemon_is_outdated() {
            return;
        }
        let mut updated = self
            .status
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| self.draft_settings.clone());
        updated.ui_mode = mode;
        let _ = self.tx.send(WorkerCmd::SaveSettings {
            settings: updated,
            quiet_toast: true,
        });
    }

    fn set_auto_check_updates(&mut self, enabled: bool) {
        if self.draft_settings.auto_check_updates == enabled {
            return;
        }
        self.draft_settings.auto_check_updates = enabled;
        if self.daemon_is_outdated() {
            return;
        }
        let mut updated = self
            .status
            .as_ref()
            .map(|s| s.settings.clone())
            .unwrap_or_else(|| self.draft_settings.clone());
        updated.auto_check_updates = enabled;
        let _ = self.tx.send(WorkerCmd::SaveSettings {
            settings: updated,
            quiet_toast: true,
        });
    }

    fn is_simple_ui(&self) -> bool {
        self.draft_settings.ui_mode == UiMode::Simple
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
        let _ = self.tx.send(WorkerCmd::SaveSettings {
            settings: updated,
            quiet_toast: true,
        });
        self.request_update_check(channel, false);
    }

    fn handle_update_action(&mut self, act: UpdatesAction) {
        match act {
            UpdatesAction::None => {}
            UpdatesAction::ChannelChanged(ch) => self.set_update_channel(ch),
            UpdatesAction::AutoCheckChanged(en) => self.set_auto_check_updates(en),
            UpdatesAction::CheckClicked(ch) => self.request_update_check(ch, false),
            UpdatesAction::InstallRequested { tag, url } => {
                self.confirm = Some(ConfirmAction::InstallUpdate { tag, url });
            }
        }
    }

    fn save_draft_settings(&mut self) {
        let _ = self.tx.send(WorkerCmd::SaveSettings {
            settings: self.draft_settings.clone(),
            quiet_toast: false,
        });
        self.settings_dirty = false;
    }

    fn revert_draft_settings(&mut self) {
        if let Some(st) = &self.status {
            self.draft_settings = st.settings.clone();
        }
        self.settings_dirty = false;
        self.push_toast(
            tr("Несохранённые изменения сброшены", "Unsaved changes discarded"),
            false,
        );
    }

    fn mini_logs_visible(&self) -> bool {
        self.tab == Tab::Overview
            && self
                .draft_settings
                .home_layout
                .iter()
                .any(|b| b.id == HomeBlockId::MiniLogs && b.visible)
    }

    fn sync_logs_polling(&mut self) {
        let want = self.tab == Tab::Logs || self.mini_logs_visible();
        if want != self.last_logs_poll_on {
            self.last_logs_poll_on = want;
            let _ = self.tx.send(WorkerCmd::SetLogsPolling(want));
            if want {
                let _ = self.tx.send(WorkerCmd::RefreshLogs);
            }
        }
    }

    fn switch_tab(&mut self, tab: Tab) {
        if self.is_simple_ui() && !matches!(tab, Tab::Overview | Tab::Settings) {
            return;
        }
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.sync_logs_polling();
        match tab {
            Tab::Lists => {
                let _ = self.tx.send(WorkerCmd::LoadListMeta);
            }
            Tab::Strategies => {
                let _ = self.tx.send(WorkerCmd::LoadStrategies);
            }
            Tab::Logs => {
                let _ = self.tx.send(WorkerCmd::RefreshLogs);
            }
            _ => {}
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            if self.confirm.is_some() {
                self.confirm = None;
            } else if self.whats_new_popup.is_some() {
                self.whats_new_popup = None;
                mark_whats_new_seen(&self.app_root, CURRENT_VERSION);
            } else if self.home_edit_mode {
                self.home_edit_mode = false;
            }
        }

        let ctrl = ctx.input(|i| i.modifiers.ctrl || i.modifiers.command);
        if ctrl && ctx.input(|i| i.key_pressed(Key::S)) {
            match self.tab {
                Tab::Lists if self.list_editable && self.list_dirty && !self.busy => {
                    let _ = self.tx.send(WorkerCmd::SaveList(
                        self.selected_list.clone(),
                        self.list_text.clone(),
                    ));
                }
                _ if self.settings_dirty && !self.busy => {
                    self.save_draft_settings();
                }
                _ => {}
            }
        }
        if ctrl && ctx.input(|i| i.key_pressed(Key::F)) {
            if matches!(self.tab, Tab::Strategies | Tab::Logs) {
                self.focus_search_once = true;
            }
        }
        if ctrl {
            for (k, t) in [
                (Key::Num1, Tab::Overview),
                (Key::Num2, Tab::Strategies),
                (Key::Num3, Tab::Lists),
                (Key::Num4, Tab::Settings),
                (Key::Num5, Tab::Logs),
            ] {
                if ctx.input(|i| i.key_pressed(k)) {
                    self.switch_tab(t);
                }
            }
        }
        let refresh = ctx.input(|i| i.key_pressed(Key::F5))
            || (ctrl && ctx.input(|i| i.key_pressed(Key::R)));
        if refresh && !self.busy {
            match self.tab {
                Tab::Overview => {
                    let _ = self.tx.send(WorkerCmd::RunProbe);
                }
                Tab::Lists => {
                    let _ = self.tx.send(WorkerCmd::LoadListMeta);
                    let _ = self.tx.send(WorkerCmd::ReadList(self.selected_list.clone()));
                }
                Tab::Logs => {
                    let _ = self.tx.send(WorkerCmd::RefreshLogs);
                }
                Tab::Strategies => {
                    let _ = self.tx.send(WorkerCmd::LoadStrategies);
                }
                Tab::Settings => {
                    let _ = self.tx.send(WorkerCmd::RefreshStatus);
                }
            }
        }
    }

    fn drain_events(&mut self, ctx: &egui::Context) {
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::DaemonReady => {
                    self.daemon_error = None;
                }
                WorkerEvent::DaemonError(err) => {
                    self.daemon_error = Some(err);
                }
                WorkerEvent::Status(st) => {
                    self.daemon_error = None;
                    let outdated = st.daemon_version != CURRENT_VERSION;
                    if !self.settings_dirty {
                        let prev_ui_mode = self.draft_settings.ui_mode;
                        let prev_auto_check = self.draft_settings.auto_check_updates;
                        let had_status = self.status.is_some();
                        self.draft_settings = st.settings.clone();
                        if outdated && had_status {
                            self.draft_settings.ui_mode = prev_ui_mode;
                            self.draft_settings.auto_check_updates = prev_auto_check;
                        }
                    }
                    if self.probe.is_none() {
                        self.probe = st.last_probe.clone();
                    }
                    if !self.initial_update_checked {
                        self.initial_update_checked = true;
                        if self.draft_settings.auto_check_updates {
                            self.request_update_check(self.draft_settings.update_channel, true);
                        }
                    }
                    self.status = Some(st);
                    self.sync_logs_polling();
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
                    self.push_toast(
                        if is_en() {
                            format!("Saved: {name} ({entries} entries)")
                        } else {
                            format!("Сохранено: {name} ({entries} записей)")
                        },
                        false,
                    );
                }
                WorkerEvent::RunningApps(items) => {
                    self.running_apps_loading = false;
                    self.running_apps = items;
                }
                WorkerEvent::Toast(msg, is_err) => {
                    self.push_toast(msg, is_err);
                }
                WorkerEvent::Busy(b) => self.busy = b,
                WorkerEvent::UpdateChecked { info, silent } => {
                    if info.channel != self.draft_settings.update_channel {
                        continue;
                    }
                    self.update_checking = false;
                    self.update_error = None;
                    if info.is_update_available {
                        self.push_toast(
                            if is_en() {
                                format!("Update available: {}", info.latest_tag)
                            } else {
                                format!("Доступно обновление: {}", info.latest_tag)
                            },
                            false,
                        );
                    } else if !silent {
                        self.push_toast(
                            if is_en() {
                                format!(
                                    "You are up to date ({}, channel: {})",
                                    info.current_version,
                                    info.channel.short_label()
                                )
                            } else {
                                format!(
                                    "Установлена актуальная версия ({}, канал: {})",
                                    info.current_version,
                                    info.channel.short_label()
                                )
                            },
                            false,
                        );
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
                    self.update_error = Some(error.clone());
                    if !silent {
                        self.push_toast(
                            if is_en() {
                                format!("Update check failed: {error}")
                            } else {
                                format!("Ошибка проверки обновлений: {error}")
                            },
                            true,
                        );
                    }
                }
                WorkerEvent::DaemonShutdown => {
                    self.daemon_gone = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        let now = Instant::now();
        self.toasts.retain(|t| {
            let ttl = if t.is_error {
                Duration::from_secs(10)
            } else {
                Duration::from_secs(5)
            };
            now.duration_since(t.created_at) < ttl
        });
    }

    fn render_confirm_modal(&mut self, ctx: &egui::Context) {
        let Some(action) = self.confirm.clone() else {
            return;
        };
        let pal = self.palette;
        let (title, body, ok_label, is_danger, has_save) = match &action {
            ConfirmAction::ShutdownDaemon => (
                tr("Завершить службу zapret-lite-svc?", "Shut down zapret-lite-svc?"),
                tr(
                    "Обход DPI будет остановлен, и служба полностью выгрузится из системного трея. При закрытии только этого окна служба продолжает работать.",
                    "DPI bypass will stop and the daemon will exit the system tray. Closing only this window leaves the daemon running.",
                ),
                tr("Завершить", "Shut down"),
                true,
                false,
            ),
            ConfirmAction::ClearAutoList => (
                tr("Очистить авто-список?", "Clear auto-list?"),
                tr(
                    "Все автоматически обнаруженные домены в list-auto.txt будут удалены (комментарии сохранятся).",
                    "All automatically learned domains in list-auto.txt will be removed (header comments are preserved).",
                ),
                tr("Очистить", "Clear"),
                true,
                false,
            ),
            ConfirmAction::InstallUpdate { tag, .. } => (
                tr("Установить обновление?", "Install update?"),
                if tag.is_empty() {
                    tr(
                        "Текущая служба будет остановлена, после чего запустится установщик новой версии.",
                        "The current daemon will stop and the new installer will launch.",
                    )
                } else {
                    tr(
                        "Текущая служба будет остановлена, после чего скачается и запустится установщик выбранного релиза.",
                        "The current daemon will stop, then the selected release installer will download and run.",
                    )
                },
                tr("Скачать и установить", "Download & install"),
                false,
                false,
            ),
            ConfirmAction::SwitchListWhileDirty { target } => (
                tr(
                    "Есть несохранённые изменения в списке",
                    "Unsaved list changes",
                ),
                if target.is_empty() {
                    tr(
                        "Сохранить текущий файл списка перед переключением?",
                        "Save the current list file before switching?",
                    )
                } else {
                    tr(
                        "Сохранить текущий файл списка перед открытием другого?",
                        "Save the current list file before opening another one?",
                    )
                },
                tr("Не сохранять", "Discard"),
                false,
                true,
            ),
        };

        egui::Window::new(title)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(380.0, 0.0))
            .show(ctx, |ui| {
                ui.add(egui::Label::new(RichText::new(body).color(pal.text_primary)).wrap());
                if let ConfirmAction::InstallUpdate { tag, .. } = &action {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if is_en() {
                            format!("Release: {tag}")
                        } else {
                            format!("Релиз: {tag}")
                        })
                        .strong()
                        .color(pal.ok),
                    );
                }
                if let ConfirmAction::SwitchListWhileDirty { target } = &action {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(if is_en() {
                            format!("Open: {target}")
                        } else {
                            format!("Открыть: {target}")
                        })
                        .small()
                        .color(pal.text_muted),
                    );
                }
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    if ui.button(tr("Отмена", "Cancel")).clicked() {
                        self.confirm = None;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ok_btn = if is_danger {
                            egui::Button::new(RichText::new(ok_label).color(pal.err))
                        } else {
                            egui::Button::new(ok_label)
                        };
                        if ui.add(ok_btn).clicked() {
                            self.confirm = None;
                            match action.clone() {
                                ConfirmAction::ShutdownDaemon => {
                                    let _ = self.tx.send(WorkerCmd::ShutdownDaemon);
                                }
                                ConfirmAction::ClearAutoList => {
                                    let _ = self.tx.send(WorkerCmd::ClearAutoList);
                                }
                                ConfirmAction::InstallUpdate { tag, url } => {
                                    if let Some(info) =
                                        self.update_info.as_ref().filter(|i| i.latest_tag == tag)
                                    {
                                        save_pending_whats_new(
                                            &self.app_root,
                                            &tag,
                                            &info.release_notes,
                                            &info.release_url,
                                        );
                                    }
                                    let _ = self.tx.send(WorkerCmd::InstallAppUpdate(url));
                                }
                                ConfirmAction::SwitchListWhileDirty { target } => {
                                    self.list_dirty = false;
                                    let _ = self.tx.send(WorkerCmd::ReadList(target));
                                }
                            }
                        }
                        if has_save && ui.button(tr("Сохранить и перейти", "Save & open")).clicked()
                        {
                            if let ConfirmAction::SwitchListWhileDirty { target } = action.clone() {
                                let _ = self.tx.send(WorkerCmd::SaveList(
                                    self.selected_list.clone(),
                                    self.list_text.clone(),
                                ));
                                self.list_dirty = false;
                                let _ = self.tx.send(WorkerCmd::ReadList(target));
                            }
                            self.confirm = None;
                        }
                    });
                });
            });
    }

    fn render_whats_new_modal(&mut self, ctx: &egui::Context) {
        let Some((tag, notes, release_url)) = self.whats_new_popup.clone() else {
            return;
        };
        let pal = self.palette;
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("whats_new_backdrop"))
            .order(egui::Order::Foreground)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
                ui.painter()
                    .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(145));
            });

        let mut close = false;
        let mut open = true;
        let title = if is_en() {
            format!("What's new in {tag}")
        } else {
            format!("Что нового в {tag}")
        };
        let win_w = (screen.width() - 48.0).clamp(440.0, 720.0);
        let win_h = (screen.height() - 96.0).clamp(360.0, 560.0);
        let notes_h = (win_h - 118.0).max(200.0);
        egui::Window::new(title)
            .id(egui::Id::new("whats_new_modal"))
            .order(egui::Order::Foreground)
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(win_w, win_h))
            .show(ctx, |ui| {
                ui.add_space(2.0);
                render_release_notes_sized(
                    ui,
                    &mut self.md_cache,
                    &notes,
                    &tag,
                    "whats_new_modal_scroll",
                    pal,
                    13.0,
                    notes_h,
                    false,
                );
                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.hyperlink_to(tr("Страница релиза", "Release page"), &release_url);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr("Понятно", "Got it"))
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(pal.accent),
                            )
                            .clicked()
                        {
                            close = true;
                        }
                    });
                });
            });

        if close || !open {
            self.whats_new_popup = None;
            mark_whats_new_seen(&self.app_root, CURRENT_VERSION);
        }
    }

    fn render_toasts_overlay(&mut self, ctx: &egui::Context) {
        let Some(toast) = self.toasts.front().cloned() else {
            return;
        };
        let pal = self.palette;
        let (fg, bg) = if toast.is_error {
            (pal.err, pal.err_bg)
        } else {
            (pal.ok, pal.ok_bg)
        };
        let mut dismiss = false;
        let mut copy_err = false;
        egui::Area::new(egui::Id::new("toast_overlay"))
            .anchor(
                egui::Align2::RIGHT_BOTTOM,
                Vec2::new(-16.0, if self.settings_dirty { -52.0 } else { -14.0 }),
            )
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(bg)
                    .stroke(Stroke::new(1.0_f32, fg))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(egui::Margin::symmetric(10, 7))
                    .show(ui, |ui| {
                        ui.set_max_width(420.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&toast.message).size(12.5).color(fg),
                                )
                                .wrap(),
                            );
                            if toast.is_error
                                && ui
                                    .button(RichText::new(tr("Копировать", "Copy")).size(12.0))
                                    .on_hover_text(tr("Скопировать текст ошибки", "Copy error text"))
                                    .clicked()
                            {
                                copy_err = true;
                            }
                            if ui
                                .button(RichText::new("×").size(12.0))
                                .on_hover_text(tr("Закрыть уведомление", "Dismiss notification"))
                                .clicked()
                            {
                                dismiss = true;
                            }
                        });
                    });
            });
        if copy_err {
            ctx.copy_text(toast.message);
        }
        if dismiss {
            self.toasts.pop_front();
        }
    }

    fn persist_window_state(&mut self, ctx: &egui::Context) {
        let info = ctx.input(|i| i.viewport().clone());
        let mut changed = false;
        if let Some(max) = info.maximized {
            if self.ui_state.maximized != max {
                self.ui_state.maximized = max;
                changed = true;
            }
        }
        if !self.ui_state.maximized {
            if let Some(inner) = info.inner_rect {
                let w = inner.width().max(MIN_WIDTH);
                let h = inner.height().max(MIN_HEIGHT);
                if (self.ui_state.width - w).abs() > 1.0 || (self.ui_state.height - h).abs() > 1.0 {
                    self.ui_state.width = w;
                    self.ui_state.height = h;
                    changed = true;
                }
            }
            if let Some(outer) = info.outer_rect {
                let x = outer.left();
                let y = outer.top();
                if self.ui_state.x != Some(x) || self.ui_state.y != Some(y) {
                    self.ui_state.x = Some(x);
                    self.ui_state.y = Some(y);
                    changed = true;
                }
            }
        }
        if changed {
            let _ = save_ui_state(&self.app_root, &self.ui_state);
        }
    }
}

impl eframe::App for ZapretApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        let _ = save_ui_state(&self.app_root, &self.ui_state);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events(ctx);
        if self.daemon_gone {
            return;
        }

        // Track window focus / minimize to throttle or pause background IPC polling.
        let (focused, minimized, close_req) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.focused.unwrap_or(true),
                vp.minimized.unwrap_or(false),
                vp.close_requested(),
            )
        });
        if close_req {
            self.persist_window_state(ctx);
        }
        if focused != self.last_focused || minimized != self.last_minimized {
            let regained_focus = focused && !self.last_focused;
            self.last_focused = focused;
            self.last_minimized = minimized;
            let _ = self
                .tx
                .send(WorkerCmd::SetWindowState { focused, minimized });
            if regained_focus && self.ui_state.theme_mode == ThemeMode::System {
                let fresh = Palette::for_mode(ThemeMode::System);
                if fresh != self.palette {
                    let dark_changed = fresh.is_dark != self.palette.is_dark;
                    self.palette = fresh;
                    apply_palette(ctx, self.palette);
                    if dark_changed {
                        if let Some(icon) = window_icon_for_palette(self.palette.is_dark) {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(
                                std::sync::Arc::new(icon),
                            )));
                        }
                    }
                }
            }
        }

        self.handle_shortcuts(ctx);

        let pal = self.palette;
        let is_simple = self.is_simple_ui();
        let mut switch_ui_mode: Option<UiMode> = None;
        let mut switch_lang_mode: Option<LangMode> = None;
        egui::TopBottomPanel::top("nav_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            let nav_w = ui.available_width();
            ui.allocate_ui_with_layout(
                Vec2::new(nav_w, 28.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_height(28.0);
                    ui.label(RichText::new("zapret-lite").strong().size(16.0));
                    ui.separator();
                    let mut tabs = vec![(Tab::Overview, tr("Главное", "Home").to_string())];
                    if !is_simple {
                        tabs.push((
                            Tab::Strategies,
                            if self.settings_dirty {
                                format!("{} •", tr("Стратегии", "Strategies"))
                            } else {
                                tr("Стратегии", "Strategies").to_string()
                            },
                        ));
                        tabs.push((
                            Tab::Lists,
                            if self.list_dirty {
                                format!("{} •", tr("Списки", "Lists"))
                            } else {
                                tr("Списки", "Lists").to_string()
                            },
                        ));
                    }
                    tabs.push((
                        Tab::Settings,
                        if self.settings_dirty {
                            format!("{} •", tr("Настройки", "Settings"))
                        } else {
                            tr("Настройки", "Settings").to_string()
                        },
                    ));
                    if !is_simple {
                        tabs.push((Tab::Logs, tr("Логи", "Logs").to_string()));
                    }
                    for (tab, label) in tabs {
                        if ui.selectable_label(self.tab == tab, label).clicked() {
                            self.switch_tab(tab);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.set_min_height(28.0);
                        let next_lang = if is_en() { LangMode::Ru } else { LangMode::En };
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(if is_en() { "RU" } else { "EN" }).size(12.0),
                                )
                                .min_size(Vec2::new(0.0, 26.0)),
                            )
                            .on_hover_text(tr(
                                "Переключить интерфейс на английский",
                                "Switch interface to Russian",
                            ))
                            .clicked()
                        {
                            switch_lang_mode = Some(next_lang);
                        }
                        ui.separator();
                        for mode in [UiMode::Advanced, UiMode::Simple] {
                            let tooltip = match mode {
                                UiMode::Simple => tr(
                                    "Упрощённый интерфейс без лишних терминов",
                                    "Simplified UI without technical jargon",
                                ),
                                UiMode::Advanced => tr(
                                    "Стратегии, списки, логи и тонкие параметры",
                                    "Strategies, lists, logs, and advanced settings",
                                ),
                            };
                            if toggle_button(
                                ui,
                                mode.label(),
                                self.draft_settings.ui_mode == mode,
                                pal,
                            )
                            .on_hover_text(tooltip)
                            .clicked()
                                && self.draft_settings.ui_mode != mode
                            {
                                switch_ui_mode = Some(mode);
                            }
                        }
                        if self.busy {
                            ui.separator();
                            ui.label(
                                RichText::new(tr("Выполняется...", "Working...")).color(pal.warn),
                            );
                            ui.spinner();
                        }
                    });
                },
            );
            ui.add_space(4.0);
        });
        if let Some(mode) = switch_lang_mode {
            self.set_lang_mode(mode);
        }
        if let Some(mode) = switch_ui_mode {
            self.set_ui_mode(mode);
        }

        // Unified sticky save bar across Strategies & Settings (replaces 4 duplicate Save buttons)
        if self.settings_dirty {
            egui::TopBottomPanel::bottom("dirty_save_bar").show(ctx, |ui| {
                ui.add_space(3.0);
                ui.horizontal_wrapped(|ui| {
                    status_dot(ui, pal.warn, 4.0);
                    ui.label(
                        RichText::new(tr(
                            "Есть несохранённые изменения",
                            "You have unsaved changes",
                        ))
                        .strong()
                        .color(pal.warn),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(
                                !self.busy,
                                egui::Button::new(
                                    RichText::new(tr("Сохранить (Ctrl+S)", "Save (Ctrl+S)"))
                                        .strong()
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(pal.accent),
                            )
                            .clicked()
                        {
                            self.save_draft_settings();
                        }
                        if ui
                            .add_enabled(!self.busy, egui::Button::new(tr("Сбросить", "Discard")))
                            .clicked()
                        {
                            self.revert_draft_settings();
                        }
                    });
                });
                ui.add_space(3.0);
            });
        }

        let focus_search = std::mem::take(&mut self.focus_search_once);
        egui::CentralPanel::default().show(ctx, |ui| {
            // Render Logs directly in CentralPanel (no outer ScrollArea) so the virtualized log
            // viewport receives the real window height and fills the entire window cleanly.
            if self.tab == Tab::Logs {
                let act = render_logs(
                    ui,
                    &self.logs,
                    &mut self.log_filter,
                    focus_search,
                    pal,
                );
                match act {
                    LogsAction::None => {}
                    LogsAction::Refresh => {
                        let _ = self.tx.send(WorkerCmd::RefreshLogs);
                    }
                    LogsAction::Clear => {
                        let _ = self.tx.send(WorkerCmd::ClearLogs);
                    }
                    LogsAction::Copy(text) => {
                        ctx.copy_text(text);
                        self.push_toast(tr("Логи скопированы", "Logs copied"), false);
                    }
                }
            } else {
                let viewport_w = ui.available_width();
                let viewport_h = ui.available_height();
                let scroll_reserve = ui.spacing().scroll.allocated_width() + 2.0;
                let content_w = (viewport_w - scroll_reserve).max(240.0);
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let locked_w = ui.available_width().min(content_w);
                        ui.allocate_ui_with_layout(
                            Vec2::new(locked_w, viewport_h),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.set_min_width(locked_w);
                                ui.set_max_width(locked_w);
                                match self.tab {
                                Tab::Overview if is_simple => {
                                    let daemon_outdated = self.daemon_is_outdated();
                                    let act = render_simple_overview(
                                        ui,
                                        SimpleOverviewCtx {
                                            status: self.status.as_ref(),
                                            daemon_error: self.daemon_error.as_deref(),
                                            daemon_outdated,
                                            busy: self.busy,
                                            probe: self.probe.as_ref(),
                                            update_channel: self.draft_settings.update_channel,
                                            auto_check_updates: self
                                                .draft_settings
                                                .auto_check_updates,
                                            update_info: self.update_info.as_ref(),
                                            update_checking: self.update_checking,
                                            update_error: self.update_error.as_deref(),
                                            md_cache: &mut self.md_cache,
                                            hidden_warnings: &self.hidden_warnings,
                                        },
                                        pal,
                                    );
                                    match act {
                                        SimpleOverviewAction::None => {}
                                        SimpleOverviewAction::RetryDaemon => {
                                            self.daemon_error = None;
                                            let _ = self.tx.send(WorkerCmd::EnsureDaemonStarted);
                                        }
                                        SimpleOverviewAction::CopyText(txt, toast) => {
                                            ctx.copy_text(txt);
                                            self.push_toast(toast, false);
                                        }
                                        SimpleOverviewAction::DismissWarning(key) => {
                                            self.hidden_warnings.insert(key);
                                        }
                                        SimpleOverviewAction::Start => {
                                            let _ = self.tx.send(WorkerCmd::Start);
                                        }
                                        SimpleOverviewAction::Stop => {
                                            let _ = self.tx.send(WorkerCmd::Stop);
                                        }
                                        SimpleOverviewAction::AutoTuneFast => {
                                            let _ = self.tx.send(WorkerCmd::AutoTune(None));
                                        }
                                        SimpleOverviewAction::CancelAutoTune => {
                                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                                        }
                                        SimpleOverviewAction::RunProbe => {
                                            let _ = self.tx.send(WorkerCmd::RunProbe);
                                        }
                                        SimpleOverviewAction::RepairDriver => {
                                            let _ = self.tx.send(WorkerCmd::RepairDriver);
                                        }
                                        SimpleOverviewAction::UpdateAction(u) => {
                                            self.handle_update_action(u);
                                        }
                                    }
                                }
                                Tab::Overview => {
                                    let daemon_outdated = self.daemon_is_outdated();
                                    let act = render_overview(
                                        ui,
                                        OverviewCtx {
                                            status: self.status.as_ref(),
                                            daemon_error: self.daemon_error.as_deref(),
                                            daemon_outdated,
                                            busy: self.busy,
                                            home_edit_mode: &mut self.home_edit_mode,
                                            home_layout: &mut self.draft_settings.home_layout,
                                            strategies: &self.strategies,
                                            probe: self.probe.as_ref(),
                                            logs: &self.logs,
                                            update_channel: self.draft_settings.update_channel,
                                            auto_check_updates: self
                                                .draft_settings
                                                .auto_check_updates,
                                            update_info: self.update_info.as_ref(),
                                            update_checking: self.update_checking,
                                            update_error: self.update_error.as_deref(),
                                            md_cache: &mut self.md_cache,
                                            hidden_warnings: &self.hidden_warnings,
                                            dismissed_hosts_warnings_key: self
                                                .ui_state
                                                .dismissed_hosts_warnings_key
                                                .as_deref(),
                                            dismissed_proxy_server: self
                                                .ui_state
                                                .dismissed_proxy_server
                                                .as_deref(),
                                        },
                                        pal,
                                    );
                                    match act {
                                        OverviewAction::None => {}
                                        OverviewAction::RetryDaemon => {
                                            self.daemon_error = None;
                                            let _ = self.tx.send(WorkerCmd::EnsureDaemonStarted);
                                        }
                                        OverviewAction::CopyText(txt, toast) => {
                                            ctx.copy_text(txt);
                                            self.push_toast(toast, false);
                                        }
                                        OverviewAction::DismissWarning(key) => {
                                            self.hidden_warnings.insert(key);
                                        }
                                        OverviewAction::DismissHostsWarnings(key) => {
                                            self.ui_state.dismissed_hosts_warnings_key = Some(key);
                                            let _ = save_ui_state(&self.app_root, &self.ui_state);
                                        }
                                        OverviewAction::DismissProxyWarning(server) => {
                                            self.ui_state.dismissed_proxy_server = Some(server);
                                            let _ = save_ui_state(&self.app_root, &self.ui_state);
                                        }
                                        OverviewAction::Start => {
                                            let _ = self.tx.send(WorkerCmd::Start);
                                        }
                                        OverviewAction::Stop => {
                                            let _ = self.tx.send(WorkerCmd::Stop);
                                        }
                                        OverviewAction::Restart => {
                                            let _ = self.tx.send(WorkerCmd::Restart);
                                        }
                                        OverviewAction::SetStrategy(id) => {
                                            self.draft_settings.strategy_id = id.clone();
                                            let _ = self.tx.send(WorkerCmd::SetStrategy(id));
                                        }
                                        OverviewAction::AutoTuneFast => {
                                            let _ = self.tx.send(WorkerCmd::AutoTune(None));
                                        }
                                        OverviewAction::CancelAutoTune => {
                                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                                        }
                                        OverviewAction::RunProbe => {
                                            let _ = self.tx.send(WorkerCmd::RunProbe);
                                        }
                                        OverviewAction::RefreshLogs => {
                                            let _ = self.tx.send(WorkerCmd::RefreshLogs);
                                        }
                                        OverviewAction::SaveHomeLayout => {
                                            let mut updated = self
                                                .status
                                                .as_ref()
                                                .map(|s| s.settings.clone())
                                                .unwrap_or_else(|| self.draft_settings.clone());
                                            updated.home_layout =
                                                self.draft_settings.home_layout.clone();
                                            let _ = self.tx.send(WorkerCmd::SaveSettings {
                                                settings: updated,
                                                quiet_toast: true,
                                            });
                                            self.sync_logs_polling();
                                        }
                                        OverviewAction::OpenTab(t) => self.switch_tab(t),
                                        OverviewAction::UpdateAction(u) => {
                                            self.handle_update_action(u);
                                        }
                                    }
                                }
                                Tab::Strategies => {
                                    let act = render_strategies(
                                        ui,
                                        StrategiesCtx {
                                            strategies: &self.strategies,
                                            filter_source: &mut self.strategy_filter_source,
                                            search: &mut self.strategy_search,
                                            filter_cache: &mut self.strategy_filter_cache,
                                            focus_search,
                                            draft_settings: &mut self.draft_settings,
                                            settings_dirty: &mut self.settings_dirty,
                                            status: self.status.as_ref(),
                                            busy: self.busy,
                                            tune_results: &self.tune_results,
                                            tune_applied: self.tune_applied.as_deref(),
                                        },
                                        pal,
                                    );
                                    match act {
                                        StrategiesAction::None => {}
                                        StrategiesAction::SetStrategy(id) => {
                                            let _ = self.tx.send(WorkerCmd::SetStrategy(id));
                                        }
                                        StrategiesAction::AutoTune(ids) => {
                                            let _ = self.tx.send(WorkerCmd::AutoTune(ids));
                                        }
                                        StrategiesAction::CancelAutoTune => {
                                            let _ = self.tx.send(WorkerCmd::CancelAutoTune);
                                        }
                                        StrategiesAction::SyncStrategies => {
                                            let _ = self.tx.send(WorkerCmd::SyncStrategies);
                                        }
                                        StrategiesAction::CopyStrategyId(id) => {
                                            ctx.copy_text(id);
                                            self.push_toast(
                                                tr("ID стратегии скопирован", "Strategy ID copied"),
                                                false,
                                            );
                                        }
                                    }
                                }
                                Tab::Lists => {
                                    let act = render_lists(
                                        ui,
                                        &self.lists,
                                        &self.selected_list,
                                        &mut self.list_text,
                                        self.list_editable,
                                        &mut self.list_dirty,
                                        self.busy,
                                        pal,
                                    );
                                    match act {
                                        ListsAction::None => {}
                                        ListsAction::SelectList(name) => {
                                            if self.list_dirty && self.list_editable {
                                                self.confirm =
                                                    Some(ConfirmAction::SwitchListWhileDirty {
                                                        target: name,
                                                    });
                                            } else {
                                                let _ = self.tx.send(WorkerCmd::ReadList(name));
                                            }
                                        }
                                        ListsAction::Save => {
                                            let _ = self.tx.send(WorkerCmd::SaveList(
                                                self.selected_list.clone(),
                                                self.list_text.clone(),
                                            ));
                                        }
                                        ListsAction::Refresh => {
                                            let _ = self.tx.send(WorkerCmd::LoadListMeta);
                                            let _ = self.tx.send(WorkerCmd::ReadList(
                                                self.selected_list.clone(),
                                            ));
                                        }
                                        ListsAction::PruneAuto => {
                                            let _ = self.tx.send(WorkerCmd::PruneAutoList);
                                        }
                                        ListsAction::RequestClearAuto => {
                                            self.confirm = Some(ConfirmAction::ClearAutoList);
                                        }
                                    }
                                }
                                Tab::Settings if is_simple => {
                                    let update_channel = self.draft_settings.update_channel;
                                    let hidden_warnings_count = self.hidden_warnings_count();
                                    let act = render_simple_settings(
                                        ui,
                                        SimpleSettingsCtx {
                                            status: self.status.as_ref(),
                                            probe: self.probe.as_ref(),
                                            draft_settings: &mut self.draft_settings,
                                            settings_dirty: &mut self.settings_dirty,
                                            theme_mode: &mut self.ui_state.theme_mode,
                                            lang_mode: &mut self.ui_state.lang_mode,
                                            busy: self.busy,
                                            update_channel,
                                            update_info: self.update_info.as_ref(),
                                            update_checking: self.update_checking,
                                            update_error: self.update_error.as_deref(),
                                            md_cache: &mut self.md_cache,
                                            hidden_warnings_count,
                                        },
                                        pal,
                                    );
                                    match act {
                                        SimpleSettingsAction::None => {}
                                        SimpleSettingsAction::ThemeChanged(mode) => {
                                            self.set_theme_mode(ctx, mode);
                                        }
                                        SimpleSettingsAction::LangChanged(mode) => {
                                            self.set_lang_mode(mode);
                                        }
                                        SimpleSettingsAction::SetAutostart(en) => {
                                            let _ = self.tx.send(WorkerCmd::SetAutostart(en));
                                        }
                                        SimpleSettingsAction::RepairDriver => {
                                            let _ = self.tx.send(WorkerCmd::RepairDriver);
                                        }
                                        SimpleSettingsAction::RestoreWarnings => {
                                            self.restore_all_warnings();
                                        }
                                        SimpleSettingsAction::CopyText(txt, toast) => {
                                            ctx.copy_text(txt);
                                            self.push_toast(toast, false);
                                        }
                                        SimpleSettingsAction::SwitchToAdvanced => {
                                            self.set_ui_mode(UiMode::Advanced);
                                        }
                                        SimpleSettingsAction::UpdateAction(u) => {
                                            self.handle_update_action(u);
                                        }
                                    }
                                }
                                Tab::Settings => {
                                    let update_channel = self.draft_settings.update_channel;
                                    let hidden_warnings_count = self.hidden_warnings_count();
                                    let act = render_settings(
                                        ui,
                                        SettingsCtx {
                                            status: self.status.as_ref(),
                                            draft_settings: &mut self.draft_settings,
                                            settings_dirty: &mut self.settings_dirty,
                                            theme_mode: &mut self.ui_state.theme_mode,
                                            lang_mode: &mut self.ui_state.lang_mode,
                                            busy: self.busy,
                                            app_split_manual_input: &mut self
                                                .app_split_manual_input,
                                            app_split_picker_open: &mut self.app_split_picker_open,
                                            app_split_picker_search: &mut self
                                                .app_split_picker_search,
                                            running_apps: &self.running_apps,
                                            running_apps_loading: self.running_apps_loading,
                                            update_channel,
                                            update_info: self.update_info.as_ref(),
                                            update_checking: self.update_checking,
                                            update_error: self.update_error.as_deref(),
                                            md_cache: &mut self.md_cache,
                                            hidden_warnings_count,
                                        },
                                        pal,
                                    );
                                    match act {
                                        SettingsAction::None => {}
                                        SettingsAction::ThemeChanged(mode) => {
                                            self.set_theme_mode(ctx, mode);
                                        }
                                        SettingsAction::LangChanged(mode) => {
                                            self.set_lang_mode(mode);
                                        }
                                        SettingsAction::LoadRunningApps => {
                                            self.running_apps_loading = true;
                                            let _ = self.tx.send(WorkerCmd::LoadRunningApps);
                                        }
                                        SettingsAction::OpenSmartHostsExclude => {
                                            self.switch_tab(Tab::Lists);
                                            let target = "smarthosts-exclude-user.txt".to_string();
                                            if self.list_dirty && self.list_editable {
                                                self.confirm =
                                                    Some(ConfirmAction::SwitchListWhileDirty {
                                                        target,
                                                    });
                                            } else {
                                                let _ = self.tx.send(WorkerCmd::ReadList(target));
                                            }
                                        }
                                        SettingsAction::SetAutostart(en) => {
                                            let _ = self.tx.send(WorkerCmd::SetAutostart(en));
                                        }
                                        SettingsAction::RepairDriver => {
                                            let _ = self.tx.send(WorkerCmd::RepairDriver);
                                        }
                                        SettingsAction::RestoreWarnings => {
                                            self.restore_all_warnings();
                                        }
                                        SettingsAction::RequestShutdownDaemon => {
                                            self.confirm = Some(ConfirmAction::ShutdownDaemon);
                                        }
                                        SettingsAction::CopyText(txt, toast) => {
                                            ctx.copy_text(txt);
                                            self.push_toast(toast, false);
                                        }
                                        SettingsAction::UpdateAction(u) => {
                                            self.handle_update_action(u);
                                        }
                                    }
                                }
                                Tab::Logs => {}
                            }
                        },
                    );
                });
            }
        });

        self.render_confirm_modal(ctx);
        self.render_whats_new_modal(ctx);
        self.render_toasts_overlay(ctx);
    }
}

fn main() -> eframe::Result<()> {
    let Some(_guard) = SingleInstanceMutex::try_acquire(r"Local\ZapretLiteGuiMutex") else {
        return Ok(());
    };

    let app_root = resolve_app_root();
    let ui_state = load_ui_state(&app_root);
    set_lang_mode(ui_state.lang_mode);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("zapret-lite")
        .with_inner_size([ui_state.width, ui_state.height])
        .with_min_inner_size([MIN_WIDTH, MIN_HEIGHT])
        .with_maximized(ui_state.maximized);
    if let (Some(x), Some(y)) = (ui_state.x, ui_state.y) {
        viewport = viewport.with_position([x, y]);
    }
    let initial_palette = Palette::for_mode(ui_state.theme_mode);
    if let Some(icon) = window_icon_for_palette(initial_palette.is_dark) {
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
        Box::new(move |cc| Ok(Box::new(ZapretApp::new(cc, app_root, ui_state)))),
    )
}

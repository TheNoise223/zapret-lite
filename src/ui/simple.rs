use std::collections::BTreeSet;

use eframe::egui::{self, Color32, CornerRadius, RichText};

use zapret_lite::config::{Settings, UiMode, UpdateChannel};
use zapret_lite::i18n::{is_en, tr, LangMode};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::probes::{DiagnosticsReport, ProbeStatus};
use zapret_lite::updater::{UpdateInfo, CURRENT_VERSION};

use super::markdown::MdCache;
use super::settings::render_special_settings_card;
use super::state::ThemeMode;
use super::theme::{alert_frame, alert_row_with_hide, card, status_dot, warn_triangle, Palette};
use super::updates::{render_updates_section, UpdatesAction, UpdatesViewInput};

pub struct SimpleOverviewCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub daemon_error: Option<&'a str>,
    pub daemon_outdated: bool,
    pub busy: bool,
    pub probe: Option<&'a DiagnosticsReport>,
    pub update_channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
    pub hidden_warnings: &'a BTreeSet<String>,
}

pub enum SimpleOverviewAction {
    None,
    RetryDaemon,
    CopyText(String, &'static str),
    DismissWarning(String),
    Start,
    Stop,
    AutoTuneFast,
    CancelAutoTune,
    RunProbe,
    RepairDriver,
    UpdateAction(UpdatesAction),
}

fn simple_probe_label(st: ProbeStatus) -> &'static str {
    match st {
        ProbeStatus::Operational => tr("Работает", "Working"),
        ProbeStatus::Degraded => tr("Медленно", "Slow"),
        ProbeStatus::Blocked => tr("Не открывается", "Blocked"),
    }
}

fn simple_probe_color(st: ProbeStatus, pal: Palette) -> Color32 {
    match st {
        ProbeStatus::Operational => pal.ok,
        ProbeStatus::Degraded => pal.warn,
        ProbeStatus::Blocked => pal.err,
    }
}

fn human_youtube(rep: &DiagnosticsReport) -> (ProbeStatus, &'static str) {
    if rep.youtube.status == ProbeStatus::Operational {
        if let Some(gv) = &rep.googlevideo {
            if gv.status != ProbeStatus::Operational {
                return (
                    ProbeStatus::Degraded,
                    tr("Видео может тормозить", "Video may buffer"),
                );
            }
        }
    }
    (rep.youtube.status, simple_probe_label(rep.youtube.status))
}

pub fn render_simple_overview(
    ui: &mut egui::Ui,
    cx: SimpleOverviewCtx<'_>,
    pal: Palette,
) -> SimpleOverviewAction {
    let mut action = SimpleOverviewAction::None;

    let Some(st) = cx.status else {
        card(ui, pal, |ui| {
            if let Some(err) = cx.daemon_error {
                ui.horizontal_wrapped(|ui| {
                    warn_triangle(ui, pal.err);
                    ui.label(
                        RichText::new(tr(
                            "Не удалось запустить фоновую часть программы",
                            "Could not start the background service",
                        ))
                        .strong()
                        .color(pal.err),
                    );
                });
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(err).size(12.5)).wrap());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr("Повторить", "Retry")).clicked() {
                        action = SimpleOverviewAction::RetryDaemon;
                    }
                    if ui.button(tr("Скопировать ошибку", "Copy error")).clicked() {
                        action = SimpleOverviewAction::CopyText(
                            err.to_string(),
                            tr("Ошибка скопирована", "Error copied"),
                        );
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(
                        "Подключение к службе zapret-lite...",
                        "Connecting to zapret-lite service...",
                    ));
                });
            }
        });
        return action;
    };

    // Human-readable warnings (no jargon), each dismissable (restorable from Settings).
    let show_windivert_warn = st.running && !st.windivert_running;

    if cx.daemon_outdated && !cx.hidden_warnings.contains("daemon_outdated") {
        let mut hide = false;
        alert_frame(ui, pal.warn, pal.warn_bg, |ui| {
            hide = alert_row_with_hide(
                ui,
                pal.warn,
                tr("Скрыть это предупреждение", "Hide this warning"),
                |ui| {
                    let msg = if is_en() {
                        let old_v = if st.daemon_version.is_empty() {
                            "old"
                        } else {
                            st.daemon_version.as_str()
                        };
                        format!(
                            "Background service ({old_v}) is older than this window (v{CURRENT_VERSION}). Restart it via the tray icon or run the installer."
                        )
                    } else {
                        let old_v = if st.daemon_version.is_empty() {
                            "старой версии"
                        } else {
                            st.daemon_version.as_str()
                        };
                        format!(
                            "Фоновая часть ({old_v}) старее этого окна (v{CURRENT_VERSION}). Перезапустите её через значок у часов или установщик."
                        )
                    };
                    ui.add(egui::Label::new(RichText::new(msg).color(pal.warn)).wrap());
                },
            );
        });
        if hide {
            action = SimpleOverviewAction::DismissWarning("daemon_outdated".into());
        }
        ui.add_space(8.0);
    }

    let visible_elevated = !st.elevated && !cx.hidden_warnings.contains("not_elevated");
    let visible_windivert =
        show_windivert_warn && !cx.hidden_warnings.contains("windivert_stopped");
    let visible_error = st.last_error.is_some() && !cx.hidden_warnings.contains("daemon_error");
    if visible_elevated || visible_windivert || visible_error {
        alert_frame(ui, pal.err, pal.err_bg, |ui| {
            if visible_elevated
                && alert_row_with_hide(
                    ui,
                    pal.err,
                    tr("Скрыть это предупреждение", "Hide this warning"),
                    |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(tr(
                                    "Нужны права администратора, чтобы программа могла работать с сетью. Перезапустите её от имени администратора.",
                                    "Administrator privileges are required to filter network traffic. Please restart as administrator.",
                                ))
                                .color(pal.err),
                            )
                            .wrap(),
                        );
                    },
                )
            {
                action = SimpleOverviewAction::DismissWarning("not_elevated".into());
            }
            if visible_windivert
                && alert_row_with_hide(
                    ui,
                    pal.err,
                    tr("Скрыть это предупреждение", "Hide this warning"),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr(
                                        "Системный компонент для работы с сетью остановился.",
                                        "The network driver component stopped.",
                                    ))
                                    .color(pal.err),
                                )
                                .wrap(),
                            );
                            if ui
                                .button(RichText::new(tr("Исправить", "Repair")).size(12.0))
                                .clicked()
                            {
                                action = SimpleOverviewAction::RepairDriver;
                            }
                        });
                    },
                )
            {
                action = SimpleOverviewAction::DismissWarning("windivert_stopped".into());
            }
            if let Some(err) = st.last_error.as_deref().filter(|_| visible_error) {
                if alert_row_with_hide(
                    ui,
                    pal.err,
                    tr("Скрыть это предупреждение", "Hide this warning"),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(tr(
                                        "Во время работы произошла ошибка. Нажмите «Исправить» или перезапустите защиту.",
                                        "An error occurred. Click Repair or restart protection.",
                                    ))
                                    .color(pal.err),
                                )
                                .wrap(),
                            );
                            if ui
                                .button(RichText::new(tr("Исправить", "Repair")).size(12.0))
                                .clicked()
                            {
                                action = SimpleOverviewAction::RepairDriver;
                            }
                        });
                    },
                ) {
                    action = SimpleOverviewAction::DismissWarning("daemon_error".into());
                }
                egui::CollapsingHeader::new(
                    RichText::new(tr("Подробнее", "Details"))
                        .size(11.5)
                        .color(pal.text_muted),
                )
                .id_salt("simple_last_error_details")
                .default_open(false)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(err).monospace().size(11.5)).wrap(),
                        );
                        if ui
                            .button(RichText::new(tr("Копировать", "Copy")).size(11.5))
                            .clicked()
                        {
                            action = SimpleOverviewAction::CopyText(
                                err.to_string(),
                                tr("Ошибка скопирована", "Error copied"),
                            );
                        }
                    });
                });
            }
        });
        ui.add_space(10.0);
    }

    // Hero protection card
    card(ui, pal, |ui| {
        ui.horizontal_wrapped(|ui| {
            let (dot_color, title, subtitle) = if st.auto_tune_running {
                (
                    pal.warn,
                    tr("Подбираем лучший вариант...", "Finding the best strategy..."),
                    tr(
                        "Пожалуйста, подождите — это займёт меньше минуты.",
                        "Please wait — this takes less than a minute.",
                    ),
                )
            } else if st.running {
                (
                    pal.ok,
                    tr("Защита включена", "Protection active"),
                    tr(
                        "YouTube, Discord и выбранные сайты работают в фоне.",
                        "YouTube, Discord, and selected sites are handled in the background.",
                    ),
                )
            } else {
                (
                    pal.text_muted,
                    tr("Защита выключена", "Protection paused"),
                    tr(
                        "Нажмите «Включить», чтобы восстановить доступ к сервисам.",
                        "Click Enable to restore access to services.",
                    ),
                )
            };
            status_dot(ui, dot_color, 7.0);
            ui.vertical(|ui| {
                ui.label(RichText::new(title).size(20.0).strong());
                ui.label(RichText::new(subtitle).size(12.5).color(pal.text_muted));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (btn_label, btn_fill) = if st.running {
                    (tr("Выключить", "Disable"), Color32::from_rgb(153, 27, 27))
                } else {
                    (tr("Включить", "Enable"), pal.accent)
                };
                if ui
                    .add_enabled(
                        !cx.busy,
                        egui::Button::new(
                            RichText::new(btn_label).strong().color(Color32::WHITE),
                        )
                        .fill(btn_fill),
                    )
                    .clicked()
                {
                    action = if st.running {
                        SimpleOverviewAction::Stop
                    } else {
                        SimpleOverviewAction::Start
                    };
                }
            });
        });

        if st.auto_tune_running && st.auto_tune_total > 0 {
            ui.add_space(10.0);
            let frac = (st.auto_tune_done as f32 / st.auto_tune_total as f32).clamp(0.0, 1.0);
            let progress_text = if is_en() {
                format!("Checked {} of {}", st.auto_tune_done, st.auto_tune_total)
            } else {
                format!("Проверено {} из {}", st.auto_tune_done, st.auto_tune_total)
            };
            ui.horizontal(|ui| {
                ui.add(
                    egui::ProgressBar::new(frac)
                        .text(progress_text)
                        .desired_width((ui.available_width() - 105.0).max(140.0)),
                );
                if ui.button(tr("Отмена", "Cancel")).clicked() {
                    action = SimpleOverviewAction::CancelAutoTune;
                }
            });
        } else {
            ui.add_space(10.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add_enabled(
                        !cx.busy,
                        egui::Button::new(tr("Подобрать автоматически", "Auto-pick best")),
                    )
                    .on_hover_text(tr(
                        "Сам проверит варианты и включит лучший рабочий",
                        "Tests presets automatically and applies the best working one",
                    ))
                    .clicked()
                {
                    action = SimpleOverviewAction::AutoTuneFast;
                }
                if ui
                    .add_enabled(!cx.busy, egui::Button::new(tr("Проверить сайты", "Check sites")))
                    .clicked()
                {
                    action = SimpleOverviewAction::RunProbe;
                }
            });
        }
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new(tr("Проверка сервисов", "Service checks"))
                .size(15.0)
                .strong(),
        );
        ui.add_space(6.0);
        let regular_label = tr("Обычные сайты", "Regular sites");
        let display_rows: [(&str, Color32, &str); 4] = if let Some(rep) = cx.probe {
            let (yt_st, yt_txt) = human_youtube(rep);
            [
                ("YouTube", simple_probe_color(yt_st, pal), yt_txt),
                (
                    "Discord",
                    simple_probe_color(rep.discord.status, pal),
                    simple_probe_label(rep.discord.status),
                ),
                (
                    "Telegram",
                    simple_probe_color(rep.telegram.status, pal),
                    simple_probe_label(rep.telegram.status),
                ),
                (
                    regular_label,
                    simple_probe_color(rep.cloudflare.status, pal),
                    simple_probe_label(rep.cloudflare.status),
                ),
            ]
        } else {
            let pending = if cx.busy {
                tr("Проверка...", "Checking...")
            } else {
                tr("Нажмите «Проверить сайты»", "Click \"Check sites\"")
            };
            [
                ("YouTube", pal.text_muted, pending),
                ("Discord", pal.text_muted, pending),
                ("Telegram", pal.text_muted, pending),
                (regular_label, pal.text_muted, pending),
            ]
        };

        let table_w = ui.available_width().max(240.0);
        let inner_w = (table_w - 20.0).max(200.0);
        let col1_w = 180.0_f32.min((inner_w * 0.45).max(110.0));
        let col2_w = (inner_w - col1_w).max(100.0);
        let row_h = 26.0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (idx, (name, color, label)) in display_rows.iter().enumerate() {
                let row_bg = if idx % 2 == 1 {
                    pal.bg_card_subtle
                } else {
                    Color32::TRANSPARENT
                };
                egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(10, 2))
                    .show(ui, |ui| {
                        ui.set_min_width(inner_w);
                        ui.set_max_width(inner_w);
                        ui.allocate_ui_with_layout(
                            egui::vec2(inner_w, row_h),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(col1_w, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.label(RichText::new(*name).strong());
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(col2_w, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(*label).color(*color),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(*label);
                                    },
                                );
                            },
                        );
                    });
            }
        });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        let up_act = render_updates_section(
            ui,
            UpdatesViewInput {
                channel: cx.update_channel,
                auto_check_updates: cx.auto_check_updates,
                update_info: cx.update_info,
                checking: cx.update_checking,
                error: cx.update_error,
                busy: cx.busy,
                combo_id: "simple_home_update_channel",
                compact: true,
            },
            cx.md_cache,
            pal,
        );
        if !matches!(up_act, UpdatesAction::None) {
            action = SimpleOverviewAction::UpdateAction(up_act);
        }
    });

    action
}

pub struct SimpleSettingsCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub probe: Option<&'a DiagnosticsReport>,
    pub draft_settings: &'a mut Settings,
    pub settings_dirty: &'a mut bool,
    pub theme_mode: &'a mut ThemeMode,
    pub lang_mode: &'a mut LangMode,
    pub busy: bool,
    pub update_channel: UpdateChannel,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
    pub hidden_warnings_count: usize,
}

pub enum SimpleSettingsAction {
    None,
    ThemeChanged(ThemeMode),
    LangChanged(LangMode),
    SetAutostart(bool),
    RepairDriver,
    RestoreWarnings,
    CopyText(String, &'static str),
    SwitchToAdvanced,
    UpdateAction(UpdatesAction),
}

fn build_support_report(st: Option<&StatusPayload>, probe: Option<&DiagnosticsReport>) -> String {
    let mut lines = vec![format!("zapret-lite v{CURRENT_VERSION}")];
    if let Some(s) = st {
        lines.push(format!(
            "daemon={} running={} engine={} strategy={} mode={:?} elevated={} windivert={}",
            if s.daemon_version.is_empty() {
                "unknown"
            } else {
                &s.daemon_version
            },
            s.running,
            s.engine,
            s.strategy_id,
            s.settings.split_tunnel_mode,
            s.elevated,
            s.windivert_running
        ));
        lines.push(format!(
            "youtube_throttle={} ({}) smart_hosts={} ({})",
            s.settings.youtube_throttle_enabled,
            s.youtube_throttle_status,
            s.settings.smart_hosts_enabled,
            s.smart_hosts_status
        ));
        if let Some(err) = &s.last_error {
            lines.push(format!("last_error={err}"));
        }
        if let Some(pw) = &s.system_proxy_warning {
            lines.push(format!("proxy_warning={pw}"));
        }
    } else {
        lines.push("daemon=disconnected".into());
    }
    if let Some(rep) = probe {
        let gv = rep
            .googlevideo
            .as_ref()
            .map(|m| m.status.label())
            .unwrap_or("—");
        lines.push(format!(
            "probes: youtube={} googlevideo={} discord={} telegram={} cloudflare={}",
            rep.youtube.status.label(),
            gv,
            rep.discord.status.label(),
            rep.telegram.status.label(),
            rep.cloudflare.status.label()
        ));
    }
    lines.join("\n")
}

pub fn render_simple_settings(
    ui: &mut egui::Ui,
    cx: SimpleSettingsCtx<'_>,
    pal: Palette,
) -> SimpleSettingsAction {
    let mut action = SimpleSettingsAction::None;
    let autostart_now = cx.status.map(|s| s.autostart_enabled).unwrap_or(false);

    card(ui, pal, |ui| {
        ui.label(RichText::new(tr("Оформление", "Appearance")).size(15.0).strong());
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Тема интерфейса:", "Theme:"));
            for mode in ThemeMode::ALL {
                if ui.radio_value(cx.theme_mode, mode, mode.label()).changed() {
                    action = SimpleSettingsAction::ThemeChanged(mode);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Язык интерфейса:", "Language:"));
            for mode in LangMode::ALL {
                if ui.radio_value(cx.lang_mode, mode, mode.label()).changed() {
                    action = SimpleSettingsAction::LangChanged(mode);
                }
            }
        });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new(tr("Основные настройки", "Basic settings"))
                .size(15.0)
                .strong(),
        );
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cx.draft_settings.auto_start_bypass,
                tr(
                    "Включать защиту автоматически при запуске",
                    "Enable protection automatically on startup",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.youtube_throttle_enabled,
                tr(
                    "Ускорять загрузку видео на YouTube",
                    "Speed up YouTube video loading (YouTubeThrottle)",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.smart_hosts_enabled,
                tr(
                    "Помогать зарубежным сайтам открываться",
                    "Help external sites connect (SmartHosts)",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.notifications_enabled,
                tr(
                    "Показывать уведомления рядом с часами",
                    "Show tray notifications",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.watchdog_enabled,
                tr(
                    "Автоматически чинить обход при сбое",
                    "Automatically recover bypass on failure",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(if is_en() {
                format!(
                    "Start with Windows: {}",
                    if autostart_now { "enabled" } else { "disabled" }
                )
            } else {
                format!(
                    "Запуск вместе с Windows: {}",
                    if autostart_now { "включён" } else { "выключен" }
                )
            });
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(if autostart_now {
                        tr("Выключить", "Disable")
                    } else {
                        tr("Включить", "Enable")
                    }),
                )
                .clicked()
            {
                action = SimpleSettingsAction::SetAutostart(!autostart_now);
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(tr("Починить соединение", "Repair connection")),
                )
                .clicked()
            {
                action = SimpleSettingsAction::RepairDriver;
            }
            if ui
                .button(tr("Скопировать отчёт для помощи", "Copy support report"))
                .clicked()
            {
                action = SimpleSettingsAction::CopyText(
                    build_support_report(cx.status, cx.probe),
                    tr("Отчёт скопирован", "Support report copied"),
                );
            }
            if ui
                .button(tr("Открыть расширенные настройки", "Open advanced settings"))
                .clicked()
            {
                action = SimpleSettingsAction::SwitchToAdvanced;
            }
            if cx.hidden_warnings_count > 0 {
                let lbl = if is_en() {
                    format!("Show hidden warnings ({})", cx.hidden_warnings_count)
                } else {
                    format!("Показать скрытые предупреждения ({})", cx.hidden_warnings_count)
                };
                if ui
                    .add(egui::Button::new(lbl).min_size(egui::vec2(0.0, 26.0)))
                    .clicked()
                {
                    action = SimpleSettingsAction::RestoreWarnings;
                }
            }
        });
        ui.add_space(6.0);
        ui.add(
            egui::Label::new(
                RichText::new(if is_en() {
                    format!(
                        "Need to exclude a specific app, tweak game ports, or edit domain lists? Switch to \"{}\" mode at the top.",
                        UiMode::Advanced.label()
                    )
                } else {
                    format!(
                        "Нужно исключить отдельную программу, настроить игровые порты или править списки сайтов? Переключитесь на «{}» режим вверху окна.",
                        UiMode::Advanced.label()
                    )
                })
                .size(12.0)
                .color(pal.text_muted),
            )
            .wrap(),
        );
    });

    ui.add_space(10.0);
    render_special_settings_card(
        ui,
        cx.status,
        cx.draft_settings,
        cx.settings_dirty,
        true,
        pal,
    );

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        let up_act = render_updates_section(
            ui,
            UpdatesViewInput {
                channel: cx.update_channel,
                auto_check_updates: cx.draft_settings.auto_check_updates,
                update_info: cx.update_info,
                checking: cx.update_checking,
                error: cx.update_error,
                busy: cx.busy,
                combo_id: "simple_settings_update_channel",
                compact: false,
            },
            cx.md_cache,
            pal,
        );
        if !matches!(up_act, UpdatesAction::None) {
            action = SimpleSettingsAction::UpdateAction(up_act);
        }
    });

    action
}

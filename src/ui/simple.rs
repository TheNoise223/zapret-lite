use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

use zapret_lite::config::{Settings, UiMode, UpdateChannel};
use zapret_lite::i18n::{is_en, tr, LangMode};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::probes::{DiagnosticsReport, ProbeStatus};
use zapret_lite::updater::UpdateInfo;

use super::markdown::MdCache;
use super::state::ThemeMode;
use super::theme::{card, status_dot, warn_triangle, Palette};
use super::updates::{render_updates_section, UpdatesAction, UpdatesViewInput};

pub struct SimpleOverviewCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub daemon_error: Option<&'a str>,
    pub busy: bool,
    pub probe: Option<&'a DiagnosticsReport>,
    pub update_channel: UpdateChannel,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
}

pub enum SimpleOverviewAction {
    None,
    RetryDaemon,
    CopyText(String, &'static str),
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

    // Human-readable warnings (no jargon)
    let show_windivert_warn = st.running && !st.windivert_running;
    if !st.elevated || show_windivert_warn || st.last_error.is_some() {
        let inner_w = (ui.available_width() - 22.0).max(120.0);
        egui::Frame::new()
            .fill(pal.err_bg)
            .stroke(Stroke::new(1.0_f32, pal.err))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                if !st.elevated {
                    ui.horizontal_wrapped(|ui| {
                        warn_triangle(ui, pal.err);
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
                    });
                }
                if show_windivert_warn {
                    ui.horizontal_wrapped(|ui| {
                        warn_triangle(ui, pal.err);
                        ui.label(
                            RichText::new(tr(
                                "Системный компонент для работы с сетью остановился.",
                                "The network driver component stopped.",
                            ))
                            .color(pal.err),
                        );
                        if ui
                            .button(RichText::new(tr("Исправить", "Repair")).size(12.0))
                            .clicked()
                        {
                            action = SimpleOverviewAction::RepairDriver;
                        }
                    });
                }
                if st.last_error.is_some() {
                    ui.horizontal_wrapped(|ui| {
                        warn_triangle(ui, pal.err);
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
        egui::Grid::new("simple_probe_grid")
            .num_columns(2)
            .striped(true)
            .spacing([24.0, 6.0])
            .show(ui, |ui| {
                let regular_label = tr("Обычные сайты", "Regular sites");
                if let Some(rep) = cx.probe {
                    let (yt_st, yt_txt) = human_youtube(rep);
                    let rows = [
                        ("YouTube", yt_st, yt_txt),
                        (
                            "Discord",
                            rep.discord.status,
                            simple_probe_label(rep.discord.status),
                        ),
                        (
                            "Telegram",
                            rep.telegram.status,
                            simple_probe_label(rep.telegram.status),
                        ),
                        (
                            regular_label,
                            rep.cloudflare.status,
                            simple_probe_label(rep.cloudflare.status),
                        ),
                    ];
                    for (name, st, label) in rows {
                        ui.label(RichText::new(name).strong());
                        ui.colored_label(simple_probe_color(st, pal), label);
                        ui.end_row();
                    }
                } else {
                    for name in ["YouTube", "Discord", "Telegram", regular_label] {
                        ui.label(RichText::new(name).strong());
                        ui.label(
                            RichText::new(if cx.busy {
                                tr("Проверка...", "Checking...")
                            } else {
                                tr("Нажмите «Проверить сайты»", "Click \"Check sites\"")
                            })
                            .color(pal.text_muted),
                        );
                        ui.end_row();
                    }
                }
            });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        let up_act = render_updates_section(
            ui,
            UpdatesViewInput {
                channel: cx.update_channel,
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
}

pub enum SimpleSettingsAction {
    None,
    ThemeChanged(ThemeMode),
    LangChanged(LangMode),
    SetAutostart(bool),
    RepairDriver,
    SwitchToAdvanced,
    UpdateAction(UpdatesAction),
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
                .button(tr("Открыть расширенные настройки", "Open advanced settings"))
                .clicked()
            {
                action = SimpleSettingsAction::SwitchToAdvanced;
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
    card(ui, pal, |ui| {
        let up_act = render_updates_section(
            ui,
            UpdatesViewInput {
                channel: cx.update_channel,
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

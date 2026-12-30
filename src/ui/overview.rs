use std::collections::BTreeSet;

use eframe::egui::{self, Color32, CornerRadius, RichText};

use zapret_lite::config::{default_home_layout, HomeBlockConfig, HomeBlockId, UpdateChannel};
use zapret_lite::i18n::{is_en, tr};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::probes::{DiagnosticsReport, ProbeMetric, ProbeStatus};
use zapret_lite::strategies::StrategyMeta;
use zapret_lite::updater::{UpdateInfo, CURRENT_VERSION};

use super::markdown::MdCache;
use super::state::{hosts_warnings_key, proxy_warning_key};
use super::theme::{
    alert_frame, alert_row_with_hide, card, status_dot, status_pill_sized, toggle_button,
    warn_triangle, Palette,
};
use super::updates::{render_updates_section, UpdatesAction, UpdatesViewInput};
use super::Tab;

pub struct OverviewCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub daemon_error: Option<&'a str>,
    pub daemon_outdated: bool,
    pub busy: bool,
    pub home_edit_mode: &'a mut bool,
    pub home_layout: &'a mut Vec<HomeBlockConfig>,
    pub strategies: &'a [StrategyMeta],
    pub probe: Option<&'a DiagnosticsReport>,
    pub logs: &'a [String],
    pub update_channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
    pub hidden_warnings: &'a BTreeSet<String>,
    pub dismissed_hosts_warnings_key: Option<&'a str>,
    pub dismissed_proxy_server: Option<&'a str>,
}

pub enum OverviewAction {
    None,
    RetryDaemon,
    CopyText(String, &'static str),
    DismissWarning(String),
    DismissHostsWarnings(String),
    DismissProxyWarning(String),
    Start,
    Stop,
    Restart,
    SetStrategy(String),
    AutoTuneFast,
    CancelAutoTune,
    RunProbe,
    RefreshLogs,
    SaveHomeLayout,
    OpenTab(Tab),
    UpdateAction(UpdatesAction),
}

pub fn format_uptime(secs: u64) -> String {
    if secs == 0 {
        return "—".into();
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        if is_en() {
            format!("{h}h {m:02}m {s:02}s")
        } else {
            format!("{h}ч {m:02}м {s:02}с")
        }
    } else if m > 0 {
        if is_en() {
            format!("{m}m {s:02}s")
        } else {
            format!("{m}м {s:02}с")
        }
    } else if is_en() {
        format!("{s}s")
    } else {
        format!("{s}с")
    }
}

pub fn format_epoch_hms(epoch_secs: u64) -> String {
    if epoch_secs == 0 {
        return "—".into();
    }
    // Display HH:MM:SS in UTC+0 offset fallback without adding chrono crate.
    let s_day = epoch_secs % 86_400;
    let h = s_day / 3600;
    let m = (s_day % 3600) / 60;
    let s = s_day % 60;
    format!("{h:02}:{m:02}:{s:02} UTC")
}

pub fn status_badge_color(st: ProbeStatus, pal: Palette) -> Color32 {
    match st {
        ProbeStatus::Operational => pal.ok,
        ProbeStatus::Degraded => pal.warn,
        ProbeStatus::Blocked => pal.err,
    }
}

fn draw_probe_row_band(
    ui: &mut egui::Ui,
    idx: usize,
    inner_w: f32,
    cols: [f32; 4],
    target: &str,
    status_text: &str,
    status_color: Color32,
    latency: &str,
    details: &str,
    details_color: Color32,
    pal: Palette,
) {
    let row_bg = if idx % 2 == 0 {
        pal.bg_card_subtle
    } else {
        Color32::TRANSPARENT
    };
    let row_h = 26.0;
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
                        egui::vec2(cols[0], row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(egui::Label::new(target).truncate())
                                .on_hover_text(target);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(cols[1], row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(RichText::new(status_text).color(status_color))
                                    .truncate(),
                            );
                        },
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(cols[2], row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.label(latency);
                        },
                    );
                    ui.allocate_ui_with_layout(
                        egui::vec2(cols[3], row_h),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(details).size(12.0).color(details_color),
                                )
                                .truncate(),
                            )
                            .on_hover_text(details);
                        },
                    );
                },
            );
        });
}

fn format_probe_metric(m: &ProbeMetric, pal: Palette) -> (String, String, Color32, String, String) {
    let latency = m
        .latency_ms
        .map(|ms| {
            if is_en() {
                format!("{ms} ms")
            } else {
                format!("{ms} мс")
            }
        })
        .unwrap_or_else(|| "—".into());
    (
        m.target.clone(),
        m.status.label().to_string(),
        status_badge_color(m.status, pal),
        latency,
        m.message.clone(),
    )
}

fn format_probe_skeleton(target: &str, busy: bool, pal: Palette) -> (String, String, Color32, String, String) {
    let (st_txt, st_col) = if busy {
        (tr("Проверка...", "Checking...").to_string(), pal.warn)
    } else {
        (tr("Ожидание", "Pending").to_string(), pal.text_muted)
    };
    let details = if busy {
        tr("Запрос выполняется...", "Probing...")
    } else {
        tr("Нажмите «Проверить сейчас»", "Click \"Check now\"")
    };
    (target.to_string(), st_txt, st_col, "—".into(), details.to_string())
}

pub fn render_overview(ui: &mut egui::Ui, cx: OverviewCtx<'_>, pal: Palette) -> OverviewAction {
    let mut action = OverviewAction::None;

    let Some(st) = cx.status else {
        card(ui, pal, |ui| {
            if let Some(err) = cx.daemon_error {
                ui.horizontal(|ui| {
                    warn_triangle(ui, pal.err);
                    ui.label(
                        RichText::new(tr(
                            "Не удалось подключиться к службе zapret-lite-svc",
                            "Could not connect to zapret-lite-svc daemon",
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
                        action = OverviewAction::RetryDaemon;
                    }
                    if ui.button(tr("Скопировать ошибку", "Copy error")).clicked() {
                        action = OverviewAction::CopyText(
                            err.to_string(),
                            tr("Ошибка скопирована", "Error copied"),
                        );
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(tr(
                        "Подключение к службе zapret-lite-svc...",
                        "Connecting to zapret-lite-svc daemon...",
                    ));
                });
            }
        });
        return action;
    };

    // Top bar of "Главное" / "Home" with Customize toggle
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Главное", "Home")).size(16.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let btn_text = if *cx.home_edit_mode {
                tr("Готово", "Done")
            } else {
                tr("Настроить", "Customize")
            };
            if toggle_button(ui, btn_text, *cx.home_edit_mode, pal)
                .on_hover_text(tr(
                    "Настроить порядок, видимость и плотность блоков (Esc)",
                    "Customize block order, visibility, and density (Esc)",
                ))
                .clicked()
            {
                *cx.home_edit_mode = !*cx.home_edit_mode;
            }
        });
    });
    ui.add_space(6.0);

    // Constructor panel (kept deliberately compact per AGENTS.md)
    if *cx.home_edit_mode {
        let mut layout_changed = false;
        card(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(tr("Конструктор вкладки «Главное»", "Home layout"))
                        .size(14.5)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(tr("Сбросить по умолчанию", "Reset defaults"))
                        .clicked()
                    {
                        *cx.home_layout = default_home_layout();
                        layout_changed = true;
                    }
                });
            });
            ui.add_space(6.0);
            let len = cx.home_layout.len();
            let mut swap_pair: Option<(usize, usize)> = None;
            for idx in 0..len {
                ui.horizontal(|ui| {
                    let block = &mut cx.home_layout[idx];
                    if ui.checkbox(&mut block.visible, block.id.label()).changed() {
                        layout_changed = true;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add_enabled(idx + 1 < len, egui::Button::new("↓"))
                            .on_hover_text(tr("Переместить блок ниже", "Move block down"))
                            .clicked()
                        {
                            swap_pair = Some((idx, idx + 1));
                        }
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("↑"))
                            .on_hover_text(tr("Переместить блок выше", "Move block up"))
                            .clicked()
                        {
                            swap_pair = Some((idx, idx - 1));
                        }
                        let mode_label = if block.compact {
                            tr("Компактный", "Compact")
                        } else {
                            tr("Подробный", "Detailed")
                        };
                        if ui
                            .button(mode_label)
                            .on_hover_text(tr(
                                "Переключить объём деталей в карточке",
                                "Toggle card detail level",
                            ))
                            .clicked()
                        {
                            block.compact = !block.compact;
                            layout_changed = true;
                        }
                    });
                });
            }
            if let Some((a, b)) = swap_pair {
                cx.home_layout.swap(a, b);
                layout_changed = true;
            }
        });
        if layout_changed {
            action = OverviewAction::SaveHomeLayout;
        }
        ui.add_space(10.0);
    }

    // Critical and advisory warnings (each dismissable, with one-click restore).
    let show_windivert_warn = st.running && !st.windivert_running;
    let hosts_key = if st.external_hosts_warnings.is_empty() {
        None
    } else {
        Some(hosts_warnings_key(&st.external_hosts_warnings))
    };
    let hosts_dismissed = hosts_key
        .as_deref()
        .map_or(false, |k| cx.dismissed_hosts_warnings_key == Some(k));
    let proxy_key = st.system_proxy_warning.as_deref().map(proxy_warning_key);
    let proxy_dismissed = proxy_key
        .as_deref()
        .map_or(false, |k| cx.dismissed_proxy_server == Some(k));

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
                            "unknown/old"
                        } else {
                            st.daemon_version.as_str()
                        };
                        format!(
                            "Running daemon ({old_v}) differs from GUI (v{CURRENT_VERSION}). Restart the daemon via tray or run the installer."
                        )
                    } else {
                        let old_v = if st.daemon_version.is_empty() {
                            "старая"
                        } else {
                            st.daemon_version.as_str()
                        };
                        format!(
                            "Запущенная служба ({old_v}) отличается от окна (v{CURRENT_VERSION}). Перезапустите службу через трей или установщик."
                        )
                    };
                    ui.add(egui::Label::new(RichText::new(msg).color(pal.warn)).wrap());
                },
            );
        });
        if hide {
            action = OverviewAction::DismissWarning("daemon_outdated".into());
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
                                    "Нет прав администратора (нужен UAC для драйвера WinDivert и hosts)",
                                    "Missing administrator privileges (UAC required for WinDivert and hosts)",
                                ))
                                .color(pal.err),
                            )
                            .wrap(),
                        );
                    },
                )
            {
                action = OverviewAction::DismissWarning("not_elevated".into());
            }
            if visible_windivert
                && alert_row_with_hide(
                    ui,
                    pal.err,
                    tr("Скрыть это предупреждение", "Hide this warning"),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(tr(
                                    "Драйвер WinDivert не активен.",
                                    "WinDivert driver is not active.",
                                ))
                                .color(pal.err),
                            );
                            if ui
                                .button(
                                    RichText::new(tr("Открыть настройки", "Open settings"))
                                        .size(12.0),
                                )
                                .clicked()
                            {
                                action = OverviewAction::OpenTab(Tab::Settings);
                            }
                        });
                    },
                )
            {
                action = OverviewAction::DismissWarning("windivert_stopped".into());
            }
            if let Some(err) = st.last_error.as_ref().filter(|_| visible_error) {
                if alert_row_with_hide(
                    ui,
                    pal.err,
                    tr("Скрыть это предупреждение", "Hide this warning"),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(if is_en() {
                                        format!("Daemon error: {err}")
                                    } else {
                                        format!("Ошибка службы: {err}")
                                    })
                                    .color(pal.err),
                                )
                                .wrap(),
                            );
                            if ui
                                .button(RichText::new(tr("Копировать", "Copy")).size(12.0))
                                .clicked()
                            {
                                action = OverviewAction::CopyText(
                                    err.clone(),
                                    tr("Ошибка скопирована", "Error copied"),
                                );
                            }
                        });
                    },
                ) {
                    action = OverviewAction::DismissWarning("daemon_error".into());
                }
            }
        });
        ui.add_space(8.0);
    }

    if let Some(key_to_dismiss) = hosts_key.filter(|_| !hosts_dismissed) {
        alert_frame(ui, pal.warn, pal.warn_bg, |ui| {
            if alert_row_with_hide(
                ui,
                pal.warn,
                tr(
                    "Скрыть предупреждение до изменения этих записей в hosts",
                    "Hide this warning until these hosts entries change",
                ),
                |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(if is_en() {
                                format!(
                                    "External hosts entries ({}) outside zapret-lite sections overlap with exclusion presets:",
                                    st.external_hosts_warnings.len()
                                )
                            } else {
                                format!(
                                    "Внешние записи в файле hosts ({} шт.) вне секций zapret-lite — пересекаются с пресетами исключений:",
                                    st.external_hosts_warnings.len()
                                )
                            })
                            .color(pal.warn)
                            .strong(),
                        )
                        .wrap(),
                    );
                },
            ) {
                action = OverviewAction::DismissHostsWarnings(key_to_dismiss.clone());
            }
            let preview: Vec<&str> = st
                .external_hosts_warnings
                .iter()
                .take(5)
                .map(String::as_str)
                .collect();
            let extra = st.external_hosts_warnings.len().saturating_sub(5);
            let summary = if extra > 0 {
                if is_en() {
                    format!("{} (+ {extra} more)", preview.join(", "))
                } else {
                    format!("{} (+ ещё {extra})", preview.join(", "))
                }
            } else {
                preview.join(", ")
            };
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::Label::new(
                        RichText::new(&summary)
                            .monospace()
                            .size(11.5)
                            .color(pal.text_primary),
                    )
                    .wrap(),
                );
                if ui
                    .button(RichText::new(tr("Копировать", "Copy")).size(12.0))
                    .clicked()
                {
                    action = OverviewAction::CopyText(
                        st.external_hosts_warnings.join("\n"),
                        tr("Список записей hosts скопирован", "Hosts entries copied"),
                    );
                }
            });
        });
        ui.add_space(8.0);
    }

    if let (Some(proxy_warn), Some(pkey)) = (
        st.system_proxy_warning.as_deref(),
        proxy_key.filter(|_| !proxy_dismissed),
    ) {
        alert_frame(ui, pal.warn, pal.warn_bg, |ui| {
            if alert_row_with_hide(
                ui,
                pal.warn,
                tr(
                    "Скрыть предупреждение для этого прокси-сервера",
                    "Hide this warning for this proxy server",
                ),
                |ui| {
                    ui.add(
                        egui::Label::new(RichText::new(proxy_warn).color(pal.warn).size(12.0))
                            .wrap(),
                    );
                },
            ) {
                action = OverviewAction::DismissProxyWarning(pkey);
            }
        });
        ui.add_space(8.0);
    }

    // Iterate by index without cloning `home_layout` each frame.
    let mut rendered_any = false;
    let block_count = cx.home_layout.len();
    for idx in 0..block_count {
        let block = &cx.home_layout[idx];
        if !block.visible {
            continue;
        }
        if rendered_any {
            ui.add_space(10.0);
        }
        rendered_any = true;

        match block.id {
            HomeBlockId::Status => {
                card(ui, pal, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let (dot_color, title) = if st.auto_tune_running {
                            (pal.warn, tr("Автоподбор стратегии...", "Auto-tuning strategy..."))
                        } else if st.running {
                            (pal.ok, tr("Обход активен", "Bypass active"))
                        } else {
                            (pal.text_muted, tr("Обход остановлен", "Bypass stopped"))
                        };
                        status_dot(ui, dot_color, 6.5);
                        ui.label(RichText::new(title).size(19.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!cx.busy, egui::Button::new(tr("Перезапустить", "Restart")))
                                .on_hover_text(tr(
                                    "Перезапустить движок winws / winws2",
                                    "Restart winws / winws2 engine",
                                ))
                                .clicked()
                            {
                                action = OverviewAction::Restart;
                            }
                            let (btn_label, btn_fill) = if st.running {
                                (tr("Выключить", "Stop"), Color32::from_rgb(153, 27, 27))
                            } else {
                                (tr("Включить", "Start"), pal.accent)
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
                                    OverviewAction::Stop
                                } else {
                                    OverviewAction::Start
                                };
                            }
                        });
                    });

                    if st.auto_tune_running && st.auto_tune_total > 0 {
                        ui.add_space(8.0);
                        let frac = (st.auto_tune_done as f32 / st.auto_tune_total as f32)
                            .clamp(0.0, 1.0);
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
                                    .desired_width((ui.available_width() - 105.0).max(140.0)),
                            );
                            if ui.button(tr("Отмена", "Cancel")).clicked() {
                                action = OverviewAction::CancelAutoTune;
                            }
                        });
                    }

                    if !block.compact {
                        ui.add_space(10.0);
                        let gap = 8.0;
                        let avail_w = ui.available_width();
                        let strat_label = cx
                            .strategies
                            .iter()
                            .find(|m| m.id == st.strategy_id)
                            .map(|m| m.name.as_str())
                            .unwrap_or(&st.strategy_id);
                        let pills = [
                            (
                                tr("Стратегия", "Strategy"),
                                strat_label,
                                if st.running { pal.ok } else { pal.text_muted },
                            ),
                            (
                                tr("Режим фильтрации", "Filtering mode"),
                                st.settings.split_tunnel_mode.short_label(),
                                pal.info,
                            ),
                            (
                                "YouTubeThrottle",
                                st.youtube_throttle_status.as_str(),
                                if st.settings.youtube_throttle_enabled {
                                    pal.ok
                                } else {
                                    pal.text_muted
                                },
                            ),
                            (
                                "SmartHosts",
                                st.smart_hosts_status.as_str(),
                                if !st.settings.smart_hosts_enabled {
                                    pal.text_muted
                                } else if st.smart_hosts_active {
                                    pal.ok
                                } else {
                                    pal.warn
                                },
                            ),
                        ];
                        if avail_w < 460.0 {
                            for (i, (lbl, val, acc)) in pills.iter().enumerate() {
                                if i > 0 {
                                    ui.add_space(6.0);
                                }
                                status_pill_sized(ui, pal, lbl, val, *acc, avail_w);
                            }
                        } else {
                            let pill_w = ((avail_w - gap) / 2.0).max(140.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                status_pill_sized(ui, pal, pills[0].0, pills[0].1, pills[0].2, pill_w);
                                status_pill_sized(ui, pal, pills[1].0, pills[1].1, pills[1].2, pill_w);
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = gap;
                                status_pill_sized(ui, pal, pills[2].0, pills[2].1, pills[2].2, pill_w);
                                status_pill_sized(ui, pal, pills[3].0, pills[3].1, pills[3].2, pill_w);
                            });
                        }
                    }
                });
            }
            HomeBlockId::QuickStrategy => {
                card(ui, pal, |ui| {
                    let avail_w = ui.available_width();
                    let combo_w = (avail_w - 320.0).clamp(150.0, 340.0);
                    let current_name = cx
                        .strategies
                        .iter()
                        .find(|m| m.id == st.strategy_id)
                        .map(|m| format!("{} [{}]", m.name, m.engine.label()))
                        .unwrap_or_else(|| st.strategy_id.clone());
                    let draw_row = |ui: &mut egui::Ui, action: &mut OverviewAction| {
                        ui.label(
                            RichText::new(tr("Быстрый выбор стратегии", "Quick strategy picker"))
                                .strong(),
                        );
                        let mut selected_id = st.strategy_id.clone();
                        egui::ComboBox::from_id_salt("home_quick_strategy")
                            .selected_text(current_name.clone())
                            .width(combo_w)
                            .show_ui(ui, |ui| {
                                for meta in cx.strategies {
                                    if ui
                                        .selectable_value(
                                            &mut selected_id,
                                            meta.id.clone(),
                                            format!("{} [{}]", meta.name, meta.engine.label()),
                                        )
                                        .changed()
                                    {
                                        *action = OverviewAction::SetStrategy(selected_id.clone());
                                    }
                                }
                            });
                        if ui
                            .add(egui::Button::new(RichText::new("ID").size(12.0)).min_size(egui::vec2(0.0, 26.0)))
                            .on_hover_text(if is_en() {
                                format!("Copy ID: {}", st.strategy_id)
                            } else {
                                format!("Скопировать ID: {}", st.strategy_id)
                            })
                            .clicked()
                        {
                            *action = OverviewAction::CopyText(
                                st.strategy_id.clone(),
                                tr("ID стратегии скопирован", "Strategy ID copied"),
                            );
                        }
                        if ui
                            .add_enabled(
                                !cx.busy,
                                egui::Button::new(tr("Автоподбор (быстрый)", "AutoTune (fast)"))
                                    .min_size(egui::vec2(0.0, 26.0)),
                            )
                            .on_hover_text(tr(
                                "Проверить рекомендуемый набор стратегий и выбрать лучшую",
                                "Test the recommended strategy subset and pick the best one",
                            ))
                            .clicked()
                        {
                            *action = OverviewAction::AutoTuneFast;
                        }
                    };
                    if avail_w >= 540.0 {
                        ui.allocate_ui_with_layout(
                            egui::vec2(avail_w, 28.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                ui.set_min_height(28.0);
                                draw_row(ui, &mut action);
                            },
                        );
                    } else {
                        ui.horizontal_wrapped(|ui| draw_row(ui, &mut action));
                    }
                    if !block.compact {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(if is_en() {
                                format!(
                                    "Strategies: {}  ·  Mode: {}  ·  Auto-list: {}",
                                    st.strategies_count,
                                    st.settings.split_tunnel_mode.label(),
                                    if st.settings.auto_hostlist_enabled {
                                        "on"
                                    } else {
                                        "off"
                                    }
                                )
                            } else {
                                format!(
                                    "Доступно стратегий: {}  ·  Режим: {}  ·  Авто-список: {}",
                                    st.strategies_count,
                                    st.settings.split_tunnel_mode.label(),
                                    if st.settings.auto_hostlist_enabled {
                                        "вкл"
                                    } else {
                                        "выкл"
                                    }
                                )
                            })
                            .size(12.0)
                            .color(pal.text_muted),
                        );
                    }
                });
            }
            HomeBlockId::Probes => {
                card(ui, pal, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(tr("Проверка доступности", "Connectivity probes"))
                                .size(15.0)
                                .strong(),
                        );
                        if let Some(rep) = cx.probe {
                            if rep.timestamp_epoch > 0 {
                                ui.label(
                                    RichText::new(format!(
                                        "· {}",
                                        format_epoch_hms(rep.timestamp_epoch)
                                    ))
                                    .small()
                                    .color(pal.text_muted),
                                );
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(
                                    !cx.busy,
                                    egui::Button::new(tr("Проверить сейчас", "Check now")),
                                )
                                .on_hover_text(tr(
                                    "Выполнить живую проверку всех хостов (F5)",
                                    "Run live connectivity checks for all hosts (F5)",
                                ))
                                .clicked()
                            {
                                action = OverviewAction::RunProbe;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    let mut rows: Vec<(String, String, Color32, String, String, Color32)> = Vec::new();
                    if let Some(rep) = cx.probe {
                        let push_m = |rows: &mut Vec<_>, m: &ProbeMetric| {
                            let (t, s, c, l, d) = format_probe_metric(m, pal);
                            rows.push((t, s, c, l, d, pal.text_primary));
                        };
                        let push_sk = |rows: &mut Vec<_>, target: &str| {
                            let (t, s, c, l, d) = format_probe_skeleton(target, cx.busy, pal);
                            rows.push((t, s, c, l, d, pal.text_muted));
                        };
                        push_m(&mut rows, &rep.youtube);
                        if let Some(gv) = &rep.googlevideo {
                            push_m(&mut rows, gv);
                        } else {
                            push_sk(&mut rows, "YouTube GGC (googlevideo)");
                        }
                        push_m(&mut rows, &rep.discord);
                        if !block.compact {
                            push_m(&mut rows, &rep.discord_voice);
                            push_m(&mut rows, &rep.telegram);
                            push_m(&mut rows, &rep.cloudflare);
                        }
                        if let Some(m) = &rep.malw_link {
                            push_m(&mut rows, m);
                        } else {
                            push_sk(&mut rows, "MALW.link (SmartHosts)");
                        }
                        if let Some(g) = &rep.geohide {
                            push_m(&mut rows, g);
                        } else {
                            push_sk(&mut rows, "GeoHide (SmartHosts)");
                        }
                        if !block.compact {
                            for c in &rep.canaries {
                                let mut tagged = c.clone();
                                tagged.target = if is_en() {
                                    format!("Canary: {}", c.target)
                                } else {
                                    format!("Канарейка: {}", c.target)
                                };
                                push_m(&mut rows, &tagged);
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
                            let (t, s, c, l, d) = format_probe_skeleton(target, cx.busy, pal);
                            rows.push((t, s, c, l, d, pal.text_muted));
                        }
                    }

                    let table_w = ui.available_width().max(320.0);
                    let inner_w = (table_w - 20.0).max(300.0);
                    let c0 = 200.0_f32.min((inner_w * 0.34).max(120.0));
                    let c1 = 104.0_f32.min((inner_w * 0.20).max(78.0));
                    let c2 = 74.0_f32.min((inner_w * 0.14).max(52.0));
                    let c3 = (inner_w - c0 - c1 - c2).max(90.0);
                    let cols = [c0, c1, c2, c3];
                    ui.scope(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        draw_probe_row_band(
                            ui,
                            1,
                            inner_w,
                            cols,
                            tr("Сервис", "Service"),
                            tr("Статус", "Status"),
                            pal.text_muted,
                            tr("Отклик", "Latency"),
                            tr("Подробности", "Details"),
                            pal.text_muted,
                            pal,
                        );
                        for (idx, (t, s, sc, l, d, dc)) in rows.iter().enumerate() {
                            draw_probe_row_band(ui, idx, inner_w, cols, t, s, *sc, l, d, *dc, pal);
                        }
                    });
                });
            }
            HomeBlockId::Updates => {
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
                            combo_id: "home_update_channel",
                            compact: block.compact,
                        },
                        cx.md_cache,
                        pal,
                    );
                    if !matches!(up_act, UpdatesAction::None) {
                        action = OverviewAction::UpdateAction(up_act);
                    }
                });
            }
            HomeBlockId::Telemetry => {
                card(ui, pal, |ui| {
                    let pid_str = st
                        .pid
                        .map(|p| format!("{} (PID {p})", st.engine))
                        .unwrap_or_else(|| st.engine.clone());
                    ui.add(
                        egui::Label::new(
                            RichText::new(if is_en() {
                                format!(
                                    "Engine: {}  ·  Uptime: {}  ·  Memory: {:.1} / {:.1} MB",
                                    pid_str,
                                    format_uptime(st.uptime_secs),
                                    st.engine_ws_mb,
                                    st.daemon_ws_mb,
                                )
                            } else {
                                format!(
                                    "Движок: {}  ·  Аптайм: {}  ·  Память: {:.1} / {:.1} МБ",
                                    pid_str,
                                    format_uptime(st.uptime_secs),
                                    st.engine_ws_mb,
                                    st.daemon_ws_mb,
                                )
                            })
                            .size(12.0)
                            .color(pal.text_muted),
                        )
                        .wrap(),
                    );
                    if !block.compact {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(if is_en() {
                                    format!(
                                        "WinDivert: {}  ·  Privileges: {}  ·  Watchdog: {}  ·  Apps: {}  ·  Strategies: {}",
                                        if st.windivert_running { "active" } else { "stopped" },
                                        if st.elevated { "admin" } else { "standard" },
                                        st.watchdog_status,
                                        if st.app_split_status.is_empty() {
                                            st.settings.app_split_mode.label()
                                        } else {
                                            &st.app_split_status
                                        },
                                        st.strategies_count,
                                    )
                                } else {
                                    format!(
                                        "WinDivert: {}  ·  Права: {}  ·  Watchdog: {}  ·  Программы: {}  ·  Стратегий: {}",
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
                                    )
                                })
                                .size(12.0)
                                .color(pal.text_muted),
                            )
                            .wrap(),
                        );
                    }
                });
            }
            HomeBlockId::MiniLogs => {
                card(ui, pal, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(tr("Мини-логи службы", "Service mini-logs")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button(tr("Открыть логи", "Open logs")).clicked() {
                                action = OverviewAction::OpenTab(Tab::Logs);
                            }
                            if ui.button(tr("Обновить", "Refresh")).clicked() {
                                action = OverviewAction::RefreshLogs;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let limit = if block.compact { 5 } else { 12 };
                    if cx.logs.is_empty() {
                        ui.label(
                            RichText::new(tr(
                                "Логи ещё не загружены — нажмите «Обновить».",
                                "Logs not loaded yet — click Refresh.",
                            ))
                            .size(11.5)
                            .color(pal.text_muted),
                        );
                    } else {
                        let start = cx.logs.len().saturating_sub(limit);
                        for line in &cx.logs[start..] {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(line)
                                        .monospace()
                                        .size(11.5)
                                        .color(pal.text_primary),
                                )
                                .wrap(),
                            );
                        }
                    }
                });
            }
        }
    }

    if !rendered_any {
        card(ui, pal, |ui| {
            ui.label(
                RichText::new(tr(
                    "Все блоки скрыты. Нажмите «Настроить» в правом верхнем углу, чтобы вернуть нужные.",
                    "All blocks are hidden. Click Customize in the top right to restore them.",
                ))
                .color(pal.text_muted),
            );
        });
    }

    action
}

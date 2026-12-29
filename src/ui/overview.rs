use eframe::egui::{self, Color32, CornerRadius, RichText, Stroke};

use zapret_lite::config::{default_home_layout, HomeBlockConfig, HomeBlockId, UpdateChannel};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::probes::{DiagnosticsReport, ProbeMetric, ProbeStatus};
use zapret_lite::strategies::StrategyMeta;
use zapret_lite::updater::UpdateInfo;

use super::markdown::MdCache;
use super::theme::{card, status_dot, status_pill_sized, warn_triangle, Palette};
use super::updates::{render_updates_section, UpdatesAction, UpdatesViewInput};
use super::Tab;

pub struct OverviewCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub daemon_error: Option<&'a str>,
    pub busy: bool,
    pub home_edit_mode: &'a mut bool,
    pub home_layout: &'a mut Vec<HomeBlockConfig>,
    pub strategies: &'a [StrategyMeta],
    pub probe: Option<&'a DiagnosticsReport>,
    pub logs: &'a [String],
    pub update_channel: UpdateChannel,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
}

pub enum OverviewAction {
    None,
    RetryDaemon,
    CopyText(String, &'static str),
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
        format!("{h}ч {m:02}м {s:02}с")
    } else if m > 0 {
        format!("{m}м {s:02}с")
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

fn draw_probe_row(ui: &mut egui::Ui, m: &ProbeMetric, pal: Palette) {
    ui.label(&m.target);
    ui.colored_label(status_badge_color(m.status, pal), m.status.label());
    ui.label(
        m.latency_ms
            .map(|ms| format!("{ms} мс"))
            .unwrap_or_else(|| "—".into()),
    );
    ui.add(egui::Label::new(RichText::new(&m.message).size(12.0)).wrap());
    ui.end_row();
}

fn draw_probe_skeleton_row(ui: &mut egui::Ui, target: &str, busy: bool, pal: Palette) {
    ui.label(target);
    if busy {
        ui.colored_label(pal.warn, "Проверка...");
    } else {
        ui.label(RichText::new("Ожидание").color(pal.text_muted));
    }
    ui.label("—");
    ui.label(
        RichText::new(if busy {
            "Запрос выполняется..."
        } else {
            "Нажмите «Проверить сейчас»"
        })
        .size(12.0)
        .color(pal.text_muted),
    );
    ui.end_row();
}

pub fn render_overview(ui: &mut egui::Ui, cx: OverviewCtx<'_>, pal: Palette) -> OverviewAction {
    let mut action = OverviewAction::None;

    let Some(st) = cx.status else {
        card(ui, pal, |ui| {
            if let Some(err) = cx.daemon_error {
                ui.horizontal(|ui| {
                    warn_triangle(ui, pal.err);
                    ui.label(
                        RichText::new("Не удалось подключиться к службе zapret-lite-svc")
                            .strong()
                            .color(pal.err),
                    );
                });
                ui.add_space(4.0);
                ui.add(egui::Label::new(RichText::new(err).size(12.5)).wrap());
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Повторить").clicked() {
                        action = OverviewAction::RetryDaemon;
                    }
                    if ui.button("Скопировать ошибку").clicked() {
                        action = OverviewAction::CopyText(err.to_string(), "Ошибка скопирована");
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Подключение к службе zapret-lite-svc...");
                });
            }
        });
        return action;
    };

    // Top bar of "Главное" with Customize toggle
    ui.horizontal(|ui| {
        ui.label(RichText::new("Главное").size(16.0).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let btn_text = if *cx.home_edit_mode {
                "Готово"
            } else {
                "Настроить"
            };
            if ui
                .selectable_label(*cx.home_edit_mode, btn_text)
                .on_hover_text("Настроить порядок, видимость и плотность блоков (Esc)")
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
                    RichText::new("Конструктор вкладки «Главное»")
                        .size(14.5)
                        .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Сбросить по умолчанию").clicked() {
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
                            .on_hover_text("Переместить блок ниже")
                            .clicked()
                        {
                            swap_pair = Some((idx, idx + 1));
                        }
                        if ui
                            .add_enabled(idx > 0, egui::Button::new("↑"))
                            .on_hover_text("Переместить блок выше")
                            .clicked()
                        {
                            swap_pair = Some((idx, idx - 1));
                        }
                        let mode_label = if block.compact {
                            "Компактный"
                        } else {
                            "Подробный"
                        };
                        if ui
                            .button(mode_label)
                            .on_hover_text("Переключить объём деталей в карточке")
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

    // Critical warnings banner
    let show_windivert_warn = st.running && !st.windivert_running;
    let has_critical = !st.elevated || show_windivert_warn || st.last_error.is_some();
    if has_critical {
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
                                RichText::new("Нет прав администратора (нужен UAC для драйвера WinDivert и hosts)")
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
                            RichText::new("Драйвер WinDivert не активен.").color(pal.err),
                        );
                        if ui.small_button("Открыть настройки").clicked() {
                            action = OverviewAction::OpenTab(Tab::Settings);
                        }
                    });
                }
                if let Some(err) = &st.last_error {
                    ui.horizontal_wrapped(|ui| {
                        warn_triangle(ui, pal.err);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("Ошибка службы: {err}")).color(pal.err),
                            )
                            .wrap(),
                        );
                        if ui.small_button("Копировать").clicked() {
                            action = OverviewAction::CopyText(err.clone(), "Ошибка скопирована");
                        }
                    });
                }
            });
        ui.add_space(8.0);
    }

    if !st.external_hosts_warnings.is_empty() {
        let inner_w = (ui.available_width() - 22.0).max(120.0);
        egui::Frame::new()
            .fill(pal.warn_bg)
            .stroke(Stroke::new(1.0_f32, pal.warn))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal_wrapped(|ui| {
                    warn_triangle(ui, pal.warn);
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Внешние записи в файле hosts ({} шт.) вне секций zapret-lite — пересекаются с пресетами исключений:",
                                st.external_hosts_warnings.len()
                            ))
                            .color(pal.warn)
                            .strong(),
                        )
                        .wrap(),
                    );
                });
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
                    if ui.small_button("Копировать").clicked() {
                        action = OverviewAction::CopyText(
                            st.external_hosts_warnings.join("\n"),
                            "Список записей hosts скопирован",
                        );
                    }
                });
            });
        ui.add_space(8.0);
    }

    if let Some(proxy_warn) = &st.system_proxy_warning {
        let inner_w = (ui.available_width() - 22.0).max(120.0);
        egui::Frame::new()
            .fill(pal.warn_bg)
            .stroke(Stroke::new(1.0_f32, pal.warn))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(egui::Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(inner_w);
                ui.set_max_width(inner_w);
                ui.horizontal_wrapped(|ui| {
                    warn_triangle(ui, pal.warn);
                    ui.add(
                        egui::Label::new(RichText::new(proxy_warn).color(pal.warn).size(12.0))
                            .wrap(),
                    );
                });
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
                            (pal.warn, "Автоподбор стратегии...")
                        } else if st.running {
                            (pal.ok, "Обход активен")
                        } else {
                            (pal.text_muted, "Обход остановлен")
                        };
                        status_dot(ui, dot_color, 6.5);
                        ui.label(RichText::new(title).size(19.0).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add_enabled(!cx.busy, egui::Button::new("Перезапустить"))
                                .on_hover_text("Перезапустить движок winws / winws2")
                                .clicked()
                            {
                                action = OverviewAction::Restart;
                            }
                            let (btn_label, btn_fill) = if st.running {
                                ("Выключить", Color32::from_rgb(153, 27, 27))
                            } else {
                                ("Включить", pal.accent)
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
                            if ui.button("Отмена").clicked() {
                                action = OverviewAction::CancelAutoTune;
                            }
                        });
                    }

                    if !block.compact {
                        ui.add_space(10.0);
                        let gap = 8.0;
                        let pill_w = ((ui.available_width() - gap) / 2.0).max(140.0);
                        let strat_label = cx
                            .strategies
                            .iter()
                            .find(|m| m.id == st.strategy_id)
                            .map(|m| m.name.as_str())
                            .unwrap_or(&st.strategy_id);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            status_pill_sized(
                                ui,
                                pal,
                                "Стратегия",
                                strat_label,
                                if st.running { pal.ok } else { pal.text_muted },
                                pill_w,
                            );
                            status_pill_sized(
                                ui,
                                pal,
                                "Режим фильтрации",
                                st.settings.split_tunnel_mode.short_label(),
                                pal.info,
                                pill_w,
                            );
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            status_pill_sized(
                                ui,
                                pal,
                                "YouTubeThrottle",
                                &st.youtube_throttle_status,
                                if st.settings.youtube_throttle_enabled {
                                    pal.ok
                                } else {
                                    pal.text_muted
                                },
                                pill_w,
                            );
                            status_pill_sized(
                                ui,
                                pal,
                                "SmartHosts",
                                &st.smart_hosts_status,
                                if !st.settings.smart_hosts_enabled {
                                    pal.text_muted
                                } else if st.smart_hosts_active {
                                    pal.ok
                                } else {
                                    pal.warn
                                },
                                pill_w,
                            );
                        });
                    }
                });
            }
            HomeBlockId::QuickStrategy => {
                card(ui, pal, |ui| {
                    let combo_w = (ui.available_width() - 320.0).clamp(150.0, 340.0);
                    let current_name = cx
                        .strategies
                        .iter()
                        .find(|m| m.id == st.strategy_id)
                        .map(|m| format!("{} [{}]", m.name, m.engine.label()))
                        .unwrap_or_else(|| st.strategy_id.clone());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Быстрый выбор стратегии").strong());
                        let mut selected_id = st.strategy_id.clone();
                        egui::ComboBox::from_id_salt("home_quick_strategy")
                            .selected_text(current_name)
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
                                        action = OverviewAction::SetStrategy(selected_id.clone());
                                    }
                                }
                            });
                        if ui
                            .small_button("ID")
                            .on_hover_text(format!("Скопировать ID: {}", st.strategy_id))
                            .clicked()
                        {
                            action = OverviewAction::CopyText(
                                st.strategy_id.clone(),
                                "ID стратегии скопирован",
                            );
                        }
                        if ui
                            .add_enabled(!cx.busy, egui::Button::new("Автоподбор (быстрый)"))
                            .on_hover_text("Проверить рекомендуемый набор стратегий и выбрать лучшую")
                            .clicked()
                        {
                            action = OverviewAction::AutoTuneFast;
                        }
                    });
                    if !block.compact {
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!(
                                "Доступно стратегий: {}  ·  Режим: {}  ·  Авто-список: {}",
                                st.strategies_count,
                                st.settings.split_tunnel_mode.label(),
                                if st.settings.auto_hostlist_enabled {
                                    "вкл"
                                } else {
                                    "выкл"
                                }
                            ))
                            .size(12.0)
                            .color(pal.text_muted),
                        );
                    }
                });
            }
            HomeBlockId::Probes => {
                card(ui, pal, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("Проверка доступности").size(15.0).strong());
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
                                .add_enabled(!cx.busy, egui::Button::new("Проверить сейчас"))
                                .on_hover_text("Выполнить живую проверку всех хостов (F5)")
                                .clicked()
                            {
                                action = OverviewAction::RunProbe;
                            }
                        });
                    });
                    ui.add_space(6.0);
                    egui::Grid::new("probe_grid")
                        .num_columns(4)
                        .striped(true)
                        .spacing([14.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new("Сервис").color(pal.text_muted));
                            ui.label(RichText::new("Статус").color(pal.text_muted));
                            ui.label(RichText::new("Отклик").color(pal.text_muted));
                            ui.label(RichText::new("Подробности").color(pal.text_muted));
                            ui.end_row();
                            if let Some(rep) = cx.probe {
                                draw_probe_row(ui, &rep.youtube, pal);
                                if let Some(gv) = &rep.googlevideo {
                                    draw_probe_row(ui, gv, pal);
                                } else {
                                    draw_probe_skeleton_row(
                                        ui,
                                        "YouTube GGC (googlevideo)",
                                        cx.busy,
                                        pal,
                                    );
                                }
                                draw_probe_row(ui, &rep.discord, pal);
                                if !block.compact {
                                    draw_probe_row(ui, &rep.discord_voice, pal);
                                    draw_probe_row(ui, &rep.telegram, pal);
                                    draw_probe_row(ui, &rep.cloudflare, pal);
                                }
                                if let Some(m) = &rep.malw_link {
                                    draw_probe_row(ui, m, pal);
                                } else {
                                    draw_probe_skeleton_row(
                                        ui,
                                        "MALW.link (SmartHosts)",
                                        cx.busy,
                                        pal,
                                    );
                                }
                                if let Some(g) = &rep.geohide {
                                    draw_probe_row(ui, g, pal);
                                } else {
                                    draw_probe_skeleton_row(
                                        ui,
                                        "GeoHide (SmartHosts)",
                                        cx.busy,
                                        pal,
                                    );
                                }
                                if !block.compact {
                                    for c in &rep.canaries {
                                        let mut tagged = c.clone();
                                        tagged.target = format!("Канарейка: {}", c.target);
                                        draw_probe_row(ui, &tagged, pal);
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
                                    draw_probe_skeleton_row(ui, target, cx.busy, pal);
                                }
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
                            RichText::new(format!(
                                "Движок: {}  ·  Аптайм: {}  ·  Память: {:.1} / {:.1} МБ",
                                pid_str,
                                format_uptime(st.uptime_secs),
                                st.engine_ws_mb,
                                st.daemon_ws_mb,
                            ))
                            .size(12.0)
                            .color(pal.text_muted),
                        )
                        .wrap(),
                    );
                    if !block.compact {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!(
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
                                ))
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
                        ui.label(RichText::new("Мини-логи службы").strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Открыть логи").clicked() {
                                action = OverviewAction::OpenTab(Tab::Logs);
                            }
                            if ui.button("Обновить").clicked() {
                                action = OverviewAction::RefreshLogs;
                            }
                        });
                    });
                    ui.add_space(4.0);
                    let limit = if block.compact { 5 } else { 12 };
                    if cx.logs.is_empty() {
                        ui.label(
                            RichText::new("Логи ещё не загружены — нажмите «Обновить».")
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
                RichText::new(
                    "Все блоки скрыты. Нажмите «Настроить» в правом верхнем углу, чтобы вернуть нужные.",
                )
                .color(pal.text_muted),
            );
        });
    }

    action
}

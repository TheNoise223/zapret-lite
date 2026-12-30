use eframe::egui::{self, RichText};

use zapret_lite::config::UpdateChannel;
use zapret_lite::i18n::{is_en, tr};
use zapret_lite::updater::{UpdateInfo, CURRENT_VERSION};

use super::markdown::{render_release_notes_cached, MdCache};
use super::theme::Palette;

pub struct UpdatesViewInput<'a> {
    pub channel: UpdateChannel,
    pub auto_check_updates: bool,
    pub update_info: Option<&'a UpdateInfo>,
    pub checking: bool,
    pub error: Option<&'a str>,
    pub busy: bool,
    pub combo_id: &'a str,
    pub compact: bool,
}

pub enum UpdatesAction {
    None,
    ChannelChanged(UpdateChannel),
    AutoCheckChanged(bool),
    CheckClicked(UpdateChannel),
    InstallRequested { tag: String, url: String },
}

fn render_available_actions(
    ui: &mut egui::Ui,
    info: &UpdateInfo,
    busy: bool,
    pal: Palette,
    combo_id: &str,
    cache: &mut MdCache,
) -> Option<(String, String)> {
    let mut install = None;
    ui.horizontal_wrapped(|ui| {
        if let Some(url) = &info.download_url {
            let btn_text = if is_en() {
                format!("Download & install {}", info.latest_tag)
            } else {
                format!("Скачать и установить {}", info.latest_tag)
            };
            if ui
                .add_enabled(!busy, egui::Button::new(btn_text))
                .on_hover_text(tr(
                    "Скачает установщик, остановит службу и применит обновление",
                    "Downloads installer, stops daemon, and applies the update",
                ))
                .clicked()
            {
                install = Some((info.latest_tag.clone(), url.clone()));
            }
        } else {
            ui.label(
                RichText::new(tr(
                    "Установщик zapret-lite-setup.exe не найден в релизе —",
                    "zapret-lite-setup.exe not found in release —",
                ))
                .small()
                .color(pal.warn),
            );
        }
        ui.hyperlink_to(tr("Страница релиза", "Release page"), &info.release_url);
    });
    let notes = info.release_notes.trim();
    if !notes.is_empty() {
        ui.add_space(4.0);
        egui::CollapsingHeader::new(tr("Что нового", "What's new"))
            .id_salt(format!("{combo_id}_notes"))
            .default_open(false)
            .show(ui, |ui| {
                render_release_notes_cached(
                    ui,
                    cache,
                    notes,
                    &info.latest_tag,
                    &format!("{combo_id}_notes_scroll"),
                    pal,
                );
            });
    }
    install
}

pub fn render_updates_section(
    ui: &mut egui::Ui,
    input: UpdatesViewInput<'_>,
    cache: &mut MdCache,
    pal: Palette,
) -> UpdatesAction {
    let mut selected_channel = input.channel;
    let mut channel_changed = false;
    let mut auto_check = input.auto_check_updates;
    let mut auto_check_changed = false;
    let mut check_clicked = false;
    let mut install_req: Option<(String, String)> = None;

    let active_info = input.update_info.filter(|i| i.channel == selected_channel);

    if input.compact {
        let avail_w = ui.available_width();
        let draw_left = |ui: &mut egui::Ui| {
            ui.label(RichText::new(tr("Обновления", "Updates")).strong());
            ui.label(
                RichText::new(format!("v{CURRENT_VERSION}"))
                    .size(12.0)
                    .color(pal.text_muted),
            );
            if input.checking {
                ui.spinner();
                ui.colored_label(pal.warn, tr("Проверка...", "Checking..."));
            } else if let Some(info) = active_info {
                if info.is_update_available {
                    let tag_label = if info.is_prerelease {
                        if is_en() {
                            format!("Available: {} (beta)", info.latest_tag)
                        } else {
                            format!("Доступно: {} (beta)", info.latest_tag)
                        }
                    } else if is_en() {
                        format!("Available: {}", info.latest_tag)
                    } else {
                        format!("Доступно: {}", info.latest_tag)
                    };
                    ui.colored_label(pal.ok, tag_label);
                } else {
                    ui.label(
                        RichText::new(tr("Актуально", "Up to date"))
                            .size(12.0)
                            .color(pal.text_muted),
                    );
                }
            } else if let Some(err) = input.error {
                ui.colored_label(pal.err, tr("Ошибка проверки", "Check failed"))
                    .on_hover_text(err);
            } else if !input.auto_check_updates {
                ui.label(
                    RichText::new(tr("Автопроверка выключена", "Auto-check disabled"))
                        .size(12.0)
                        .color(pal.text_muted),
                );
            } else {
                ui.label(
                    RichText::new(tr("Не проверялось", "Not checked"))
                        .size(12.0)
                        .color(pal.text_muted),
                );
            }
        };
        let draw_right = |ui: &mut egui::Ui,
                          selected_channel: &mut UpdateChannel,
                          channel_changed: &mut bool,
                          check_clicked: &mut bool| {
            let btn = egui::Button::new(tr("Проверить", "Check")).min_size(egui::vec2(0.0, 26.0));
            if ui
                .add_enabled(!input.busy && !input.checking, btn)
                .on_hover_text(tr(
                    "Запросить последние релизы на GitHub",
                    "Fetch latest releases from GitHub",
                ))
                .clicked()
            {
                *check_clicked = true;
            }
            egui::ComboBox::from_id_salt(input.combo_id)
                .selected_text(selected_channel.short_label())
                .width(78.0)
                .show_ui(ui, |ui| {
                    for ch in UpdateChannel::ALL {
                        if ui
                            .selectable_value(selected_channel, ch, ch.label())
                            .changed()
                        {
                            *channel_changed = true;
                        }
                    }
                });
        };

        if avail_w >= 440.0 {
            let row_h = 28.0;
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, row_h),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_height(row_h);
                    draw_left(ui);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.set_min_height(row_h);
                        draw_right(ui, &mut selected_channel, &mut channel_changed, &mut check_clicked);
                    });
                },
            );
        } else {
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, 24.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    draw_left(ui);
                },
            );
            ui.add_space(4.0);
            ui.allocate_ui_with_layout(
                egui::vec2(avail_w, 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    draw_right(ui, &mut selected_channel, &mut channel_changed, &mut check_clicked);
                },
            );
        }
    } else {
        ui.label(
            RichText::new(tr(
                "Обновления приложения (GitHub Releases)",
                "App updates (GitHub Releases)",
            ))
            .size(15.0)
            .strong(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(if is_en() {
                format!("Current version: v{CURRENT_VERSION}")
            } else {
                format!("Текущая версия: v{CURRENT_VERSION}")
            });
            ui.add_space(8.0);
            ui.label(tr("Канал:", "Channel:"));
            egui::ComboBox::from_id_salt(input.combo_id)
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
                    !input.busy && !input.checking,
                    egui::Button::new(tr("Проверить обновления", "Check for updates")),
                )
                .clicked()
            {
                check_clicked = true;
            }
        });
        ui.add_space(6.0);
        if input.checking {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.colored_label(
                    pal.warn,
                    if is_en() {
                        format!(
                            "Checking GitHub releases (channel: {})...",
                            selected_channel.label()
                        )
                    } else {
                        format!(
                            "Проверка обновлений на GitHub (канал: {})...",
                            selected_channel.label()
                        )
                    },
                );
            });
        } else if let Some(info) = active_info {
            if !info.is_update_available {
                ui.add(
                    egui::Label::new(
                        RichText::new(if is_en() {
                            format!(
                                "You are up to date (latest release: {}, channel: {}).",
                                info.latest_tag,
                                info.channel.label()
                            )
                        } else {
                            format!(
                                "Установлена актуальная версия (последний релиз: {}, канал: {}).",
                                info.latest_tag,
                                info.channel.label()
                            )
                        })
                        .small()
                        .color(pal.text_muted),
                    )
                    .wrap(),
                );
            } else {
                let badge = if info.is_prerelease {
                    " (pre-release)"
                } else {
                    ""
                };
                ui.colored_label(
                    pal.ok,
                    if is_en() {
                        format!("New version available: {}{badge}", info.latest_tag)
                    } else {
                        format!("Доступна новая версия: {}{badge}", info.latest_tag)
                    },
                );
            }
        } else if input.error.is_none() {
            ui.label(
                RichText::new(if !input.auto_check_updates {
                    tr(
                        "Автопроверка при запуске выключена. Проверять и устанавливать обновления вручную всё равно можно.",
                        "Automatic startup check is off. You can still check for and install updates manually.",
                    )
                } else {
                    tr(
                        "Нажмите «Проверить обновления», чтобы запросить релизы GitHub.",
                        "Click \"Check for updates\" to query GitHub releases.",
                    )
                })
                .small()
                .color(pal.text_muted),
            );
        }
        ui.add_space(4.0);
        if ui
            .checkbox(
                &mut auto_check,
                tr(
                    "Автоматически проверять обновления при запуске",
                    "Automatically check for updates on startup",
                ),
            )
            .on_hover_text(tr(
                "Отключает только фоновую проверку при старте; ручная проверка и установка остаются доступны",
                "Disables startup check only; manual check and install remain available",
            ))
            .changed()
        {
            auto_check_changed = true;
        }
    }

    if let Some(info) = active_info {
        if info.is_update_available {
            ui.add_space(6.0);
            install_req =
                render_available_actions(ui, info, input.busy, pal, input.combo_id, cache);
        }
    } else if let Some(err) = input.error {
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(err).small().color(pal.err)).wrap());
    }

    if auto_check_changed {
        UpdatesAction::AutoCheckChanged(auto_check)
    } else if channel_changed {
        UpdatesAction::ChannelChanged(selected_channel)
    } else if check_clicked {
        UpdatesAction::CheckClicked(selected_channel)
    } else if let Some((tag, url)) = install_req {
        UpdatesAction::InstallRequested { tag, url }
    } else {
        UpdatesAction::None
    }
}

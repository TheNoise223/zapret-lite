use eframe::egui::{self, RichText};

use zapret_lite::app_split::RunningAppInfo;
use zapret_lite::config::{AppSplitMode, PresetOverride, Settings, UpdateChannel};
use zapret_lite::exclusions;
use zapret_lite::ipc::StatusPayload;
use zapret_lite::updater::UpdateInfo;

use super::markdown::MdCache;
#[cfg(feature = "spotify-rpc")]
use super::spotify_guide::render_spotify_rpc_guide;
use super::state::ThemeMode;
use super::theme::{card, Palette};
use super::updates::{render_updates_section, UpdatesAction, UpdatesViewInput};

pub struct SettingsCtx<'a> {
    pub status: Option<&'a StatusPayload>,
    pub draft_settings: &'a mut Settings,
    pub settings_dirty: &'a mut bool,
    pub theme_mode: &'a mut ThemeMode,
    pub busy: bool,
    pub app_split_manual_input: &'a mut String,
    pub app_split_picker_open: &'a mut bool,
    pub app_split_picker_search: &'a mut String,
    pub running_apps: &'a [RunningAppInfo],
    pub running_apps_loading: bool,
    pub update_channel: UpdateChannel,
    pub update_info: Option<&'a UpdateInfo>,
    pub update_checking: bool,
    pub update_error: Option<&'a str>,
    pub md_cache: &'a mut MdCache,
}

pub enum SettingsAction {
    None,
    ThemeChanged(ThemeMode),
    LoadRunningApps,
    OpenSmartHostsExclude,
    SetAutostart(bool),
    RepairDriver,
    RequestShutdownDaemon,
    CopyText(String, &'static str),
    UpdateAction(UpdatesAction),
}

pub fn render_settings(
    ui: &mut egui::Ui,
    cx: SettingsCtx<'_>,
    pal: Palette,
) -> SettingsAction {
    let mut action = SettingsAction::None;
    let autostart_now = cx.status.map(|s| s.autostart_enabled).unwrap_or(false);

    // Appearance card (pure GUI state in configs/ui_state.json, never touches daemon)
    card(ui, pal, |ui| {
        ui.label(RichText::new("Оформление").size(15.0).strong());
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label("Тема интерфейса:");
            for mode in ThemeMode::ALL {
                if ui
                    .radio_value(cx.theme_mode, mode, mode.label())
                    .changed()
                {
                    action = SettingsAction::ThemeChanged(mode);
                }
            }
        });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(RichText::new("Параметры работы").size(15.0).strong());
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cx.draft_settings.auto_start_bypass,
                "Включать обход автоматически при запуске службы",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.auto_hostlist_enabled,
                "Авто-список доменов (--hostlist-auto)",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.youtube_throttle_enabled,
                "YouTubeThrottle: блокировать замедленные CDN-ноды googlevideo (127.0.0.2 в hosts)",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.smart_hosts_enabled,
                "SmartHosts: синхронизировать списки переадресации (MALW.link + GeoHide) в hosts",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if let Some(st) = cx.status {
            ui.label(
                RichText::new(format!("Статус SmartHosts: {}", st.smart_hosts_status))
                    .size(12.0)
                    .color(if !cx.draft_settings.smart_hosts_enabled {
                        pal.text_muted
                    } else if st.smart_hosts_active {
                        pal.ok
                    } else {
                        pal.warn
                    }),
            );
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Точечные исключения для SmartHosts:")
                    .size(11.5)
                    .color(pal.text_muted),
            );
            if ui
                .small_button("Открыть smarthosts-exclude-user.txt")
                .clicked()
            {
                action = SettingsAction::OpenSmartHostsExclude;
            }
        });
        if ui
            .checkbox(
                &mut cx.draft_settings.notifications_enabled,
                "Уведомления в трее (balloon-подсказки)",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if ui
            .checkbox(
                &mut cx.draft_settings.watchdog_enabled,
                "Фоновый watchdog (проверка YouTube + Discord и автоподбор при сбое)",
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        ui.horizontal(|ui| {
            ui.label("Интервал watchdog (мин):");
            if ui
                .add(
                    egui::DragValue::new(&mut cx.draft_settings.watchdog_interval_minutes)
                        .range(1..=1440),
                )
                .changed()
            {
                *cx.settings_dirty = true;
            }
        });

        #[cfg(feature = "spotify-rpc")]
        {
            ui.add_space(10.0);
            ui.separator();
            ui.add_space(6.0);
            ui.label(
                RichText::new("Spotify → Discord Rich Presence (локальный мост)")
                    .size(14.0)
                    .strong(),
            );
            ui.add_space(4.0);
            if ui
                .checkbox(
                    &mut cx.draft_settings.spotify_rpc_enabled,
                    "Передавать текущий трек Spotify в Discord без VPN (Windows SMTC → Discord IPC)",
                )
                .changed()
            {
                *cx.settings_dirty = true;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label("Discord Application ID:");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut cx.draft_settings.spotify_rpc_client_id)
                            .hint_text("например, 1234567890123456789")
                            .desired_width(220.0),
                    )
                    .changed()
                {
                    *cx.settings_dirty = true;
                }
            });
            let id_trimmed = cx.draft_settings.spotify_rpc_client_id.trim();
            if !id_trimmed.is_empty() && !id_trimmed.chars().all(|c| c.is_ascii_digit()) {
                ui.label(
                    RichText::new("Внимание: Application ID должен содержать только цифры (лишние символы будут удалены при сохранении).")
                        .small()
                        .color(pal.warn),
                );
            }
            if let Some(rpc_status) = cx
                .status
                .map(|s| s.spotify_rpc_status.as_str())
                .filter(|s| !s.is_empty())
            {
                ui.label(
                    RichText::new(format!("Статус моста: {rpc_status}"))
                        .size(12.0)
                        .color(pal.text_muted),
                );
            }
            ui.add_space(4.0);
            egui::CollapsingHeader::new(
                RichText::new("Пошаговая инструкция по настройке (ссылки и схемы)")
                    .size(12.5)
                    .color(pal.info),
            )
            .id_salt("spotify_rpc_guide")
            .default_open(false)
            .show(ui, |ui| {
                render_spotify_rpc_guide(ui, pal);
            });
        }
        #[cfg(not(feature = "spotify-rpc"))]
        {
            ui.add_space(8.0);
            ui.label(
                RichText::new("Дополнение Spotify RPC не установлено (можно включить при установке через zapret-lite-setup.exe).")
                    .small()
                    .color(pal.text_muted),
            );
        }
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(RichText::new("Пресеты исключений").size(15.0).strong());
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Раздельная защита сторонних сервисов от побочек обхода DPI (winws) и переадресации SmartHosts. Изменения только для SmartHosts применяются без перезапуска движка.",
                )
                .small()
                .color(pal.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        egui::Grid::new("exclusion_presets_grid")
            .num_columns(3)
            .striped(true)
            .spacing([16.0, 6.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Сервис").color(pal.text_muted));
                ui.label(RichText::new("Мимо winws").color(pal.text_muted));
                ui.label(RichText::new("Мимо SmartHosts").color(pal.text_muted));
                ui.end_row();
                for preset in exclusions::all_presets() {
                    let mut ov = exclusions::effective_override(cx.draft_settings, preset);
                    ui.label(RichText::new(preset.name).strong())
                        .on_hover_text(format!(
                            "{}\nДомены: {}",
                            preset.description,
                            preset.domains.join(", ")
                        ));
                    let c1 = ui.checkbox(&mut ov.exclude_winws, "").changed();
                    let c2 = ui.checkbox(&mut ov.exclude_smart_hosts, "").changed();
                    if c1 || c2 {
                        cx.draft_settings.exclusion_presets.insert(
                            preset.id.to_string(),
                            PresetOverride {
                                exclude_winws: ov.exclude_winws,
                                exclude_smart_hosts: ov.exclude_smart_hosts,
                            },
                        );
                        *cx.settings_dirty = true;
                    }
                    ui.end_row();
                }
            });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new("Фильтрация по программам")
                .size(15.0)
                .strong(),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(
                    "Применяется до режима фильтрации поверх WinDivert (Dual-Priority Gate, без дополнительных драйверов). В режиме «Все программы» дополнительный перехват не открывается.",
                )
                .small()
                .color(pal.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for mode in AppSplitMode::ALL {
                if ui
                    .radio_value(&mut cx.draft_settings.app_split_mode, mode, mode.label())
                    .on_hover_text(mode.description())
                    .changed()
                {
                    *cx.settings_dirty = true;
                }
            }
        });
        ui.label(
            RichText::new(cx.draft_settings.app_split_mode.description())
                .size(12.0)
                .color(pal.text_muted),
        );
        if let Some(st) = cx.status {
            if !st.app_split_status.is_empty() {
                ui.label(
                    RichText::new(format!("Статус фильтра: {}", st.app_split_status))
                        .size(12.0)
                        .color(if st.app_split_active {
                            pal.ok
                        } else {
                            pal.text_muted
                        }),
                );
            }
        }

        if cx.draft_settings.app_split_mode != AppSplitMode::All {
            ui.add_space(8.0);
            if cx.draft_settings.app_split_mode == AppSplitMode::ExcludeSelected {
                let preset_exes = exclusions::winws_preset_exe_names(cx.draft_settings);
                if !preset_exes.is_empty() {
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Автоматически подтянуто из включённых пресетов исключений: {}",
                                preset_exes.join(", ")
                            ))
                            .size(12.0)
                            .color(pal.info),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                }
            }

            ui.horizontal_wrapped(|ui| {
                ui.label("Добавить .exe:");
                let resp = ui.add(
                    egui::TextEdit::singleline(cx.app_split_manual_input)
                        .hint_text("Spotify.exe или полный путь")
                        .desired_width(210.0),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button("Добавить").clicked() || enter {
                    let clean = cx
                        .app_split_manual_input
                        .trim()
                        .replace('/', "\\")
                        .to_ascii_lowercase();
                    if !clean.is_empty()
                        && !cx.draft_settings.app_split_apps.iter().any(|x| x == &clean)
                    {
                        cx.draft_settings.app_split_apps.push(clean);
                        *cx.settings_dirty = true;
                    }
                    cx.app_split_manual_input.clear();
                }
                let picker_label = if *cx.app_split_picker_open {
                    "Скрыть запущенные"
                } else {
                    "Выбрать из запущенных"
                };
                if ui.button(picker_label).clicked() {
                    *cx.app_split_picker_open = !*cx.app_split_picker_open;
                    if *cx.app_split_picker_open {
                        action = SettingsAction::LoadRunningApps;
                    }
                }
            });

            ui.add_space(6.0);
            if cx.draft_settings.app_split_apps.is_empty() {
                ui.label(
                    RichText::new("Пользовательский список программ пуст.")
                        .small()
                        .color(pal.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, app) in cx.draft_settings.app_split_apps.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(app).monospace().size(12.0));
                        if ui.small_button("Удалить").clicked() {
                            remove_idx = Some(idx);
                        }
                    });
                }
                if let Some(idx) = remove_idx {
                    cx.draft_settings.app_split_apps.remove(idx);
                    *cx.settings_dirty = true;
                }
            }

            if *cx.app_split_picker_open {
                ui.add_space(8.0);
                ui.separator();
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new("Запущенные процессы:").strong());
                    ui.add(
                        egui::TextEdit::singleline(cx.app_split_picker_search)
                            .hint_text("Поиск по имени или пути...")
                            .desired_width(180.0),
                    );
                    if ui.button("Обновить список").clicked() {
                        action = SettingsAction::LoadRunningApps;
                    }
                });
                ui.add_space(4.0);
                if cx.running_apps_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(RichText::new("Загрузка процессов...").color(pal.text_muted));
                    });
                } else {
                    let q = cx.app_split_picker_search.trim().to_ascii_lowercase();
                    let matches: Vec<&RunningAppInfo> = cx
                        .running_apps
                        .iter()
                        .filter(|app| {
                            q.is_empty()
                                || app.exe_name.to_ascii_lowercase().contains(&q)
                                || app.full_path.to_ascii_lowercase().contains(&q)
                        })
                        .collect();
                    if matches.is_empty() {
                        ui.label(
                            RichText::new("Подходящих процессов не найдено.")
                                .small()
                                .color(pal.text_muted),
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .id_salt("running_apps_scroll")
                            .max_height(200.0)
                            .show(ui, |ui| {
                                for app in matches {
                                    let name_low = app.exe_name.to_ascii_lowercase();
                                    let path_low = app.full_path.to_ascii_lowercase();
                                    let already = cx.draft_settings.app_split_apps.iter().any(|x| {
                                        x == &name_low || (!path_low.is_empty() && x == &path_low)
                                    });
                                    ui.horizontal(|ui| {
                                        let btn_lbl = if already { "Убрать" } else { "+ Добавить" };
                                        if ui.small_button(btn_lbl).clicked() {
                                            if already {
                                                cx.draft_settings.app_split_apps.retain(|x| {
                                                    x != &name_low
                                                        && (path_low.is_empty() || x != &path_low)
                                                });
                                            } else {
                                                cx.draft_settings
                                                    .app_split_apps
                                                    .push(name_low.clone());
                                            }
                                            *cx.settings_dirty = true;
                                        }
                                        let lbl = format!("{} ({})", app.exe_name, app.pid_count);
                                        let r = ui.label(RichText::new(lbl).strong());
                                        if !app.full_path.is_empty() {
                                            r.on_hover_text(&app.full_path);
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(&app.full_path)
                                                        .small()
                                                        .color(pal.text_muted),
                                                )
                                                .truncate(),
                                            );
                                        }
                                    });
                                }
                            });
                    }
                }
            }
        }
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(RichText::new("Система").size(15.0).strong());
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Автозапуск Windows (задача ZapretLite): {}",
                if autostart_now { "включён" } else { "выключен" }
            ));
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(if autostart_now {
                        "Отключить"
                    } else {
                        "Включить"
                    }),
                )
                .clicked()
            {
                action = SettingsAction::SetAutostart(!autostart_now);
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!cx.busy, egui::Button::new("Починить драйвер WinDivert"))
                .on_hover_text("Останавливает и удаляет службу WinDivert, чтобы движок пересоздал её начисто")
                .clicked()
            {
                action = SettingsAction::RepairDriver;
            }
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(RichText::new("Завершить службу полностью").color(pal.err)),
                )
                .on_hover_text("Останавливает обход и выгружает zapret-lite-svc.exe из трея")
                .clicked()
            {
                action = SettingsAction::RequestShutdownDaemon;
            }
        });
        if let Some(st) = cx.status {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(format!("Каталог: {}", st.app_root))
                        .small()
                        .color(pal.text_muted),
                );
                if ui.small_button("Копировать").clicked() {
                    action = SettingsAction::CopyText(st.app_root.clone(), "Путь скопирован");
                }
            });
        }
        ui.label(
            RichText::new(
                "Закрытие этого окна завершает только GUI (память egui/OpenGL освобождается полностью); обход остаётся работать в трее.",
            )
            .small()
            .color(pal.text_muted),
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
                combo_id: "settings_update_channel",
                compact: false,
            },
            cx.md_cache,
            pal,
        );
        if !matches!(up_act, UpdatesAction::None) {
            action = SettingsAction::UpdateAction(up_act);
        }
    });

    action
}

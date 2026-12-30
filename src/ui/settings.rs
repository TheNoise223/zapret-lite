use eframe::egui::{self, RichText};

use zapret_lite::app_split::RunningAppInfo;
use zapret_lite::config::{AppSplitMode, PresetOverride, Settings, UpdateChannel};
use zapret_lite::exclusions;
use zapret_lite::i18n::{is_en, tr, LangMode};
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
    pub lang_mode: &'a mut LangMode,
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
    pub hidden_warnings_count: usize,
}

pub enum SettingsAction {
    None,
    ThemeChanged(ThemeMode),
    LangChanged(LangMode),
    LoadRunningApps,
    OpenSmartHostsExclude,
    SetAutostart(bool),
    RepairDriver,
    RestoreWarnings,
    RequestShutdownDaemon,
    CopyText(String, &'static str),
    UpdateAction(UpdatesAction),
}

/// Shared collapsed "Special settings" card for niche toggles used in both Simple and Advanced modes.
pub fn render_special_settings_card(
    ui: &mut egui::Ui,
    status: Option<&StatusPayload>,
    draft_settings: &mut Settings,
    settings_dirty: &mut bool,
    simple: bool,
    pal: Palette,
) {
    let has_active_special =
        draft_settings.spotify_rpc_enabled || !draft_settings.auto_hostlist_enabled;
    card(ui, pal, |ui| {
        egui::CollapsingHeader::new(
            RichText::new(tr("Особые настройки", "Special settings"))
                .size(15.0)
                .strong(),
        )
        .id_salt(if simple {
            "special_settings_simple"
        } else {
            "special_settings_advanced"
        })
        .default_open(has_active_special)
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(tr(
                        "Редкие функции, которые нужны не всем. Если всё работает нормально — можно не трогать.",
                        "Niche options most users do not need. If everything works fine, leave them as is.",
                    ))
                    .small()
                    .color(pal.text_muted),
                )
                .wrap(),
            );
            ui.add_space(6.0);

            #[cfg(feature = "spotify-rpc")]
            {
                if ui
                    .checkbox(
                        &mut draft_settings.spotify_rpc_enabled,
                        tr(
                            "Музыка из Spotify в статусе Discord",
                            "Show Spotify track in Discord status",
                        ),
                    )
                    .changed()
                {
                    *settings_dirty = true;
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(
                            "Когда нужно: если хотите, чтобы друзья в Discord видели ваш текущий трек из Spotify без VPN (Windows SMTC → Discord IPC).",
                            "When needed: if you want Discord friends to see your current Spotify track without a VPN (Windows SMTC → Discord IPC).",
                        ))
                        .small()
                        .color(pal.text_muted),
                    )
                    .wrap(),
                );
                if draft_settings.spotify_rpc_enabled || !simple {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label("Discord Application ID:");
                        if ui
                            .add(
                                egui::TextEdit::singleline(
                                    &mut draft_settings.spotify_rpc_client_id,
                                )
                                .hint_text(tr(
                                    "например, 1234567890123456789",
                                    "e.g., 1234567890123456789",
                                ))
                                .desired_width(220.0),
                            )
                            .changed()
                        {
                            *settings_dirty = true;
                        }
                    });
                    let id_trimmed = draft_settings.spotify_rpc_client_id.trim();
                    if !id_trimmed.is_empty() && !id_trimmed.chars().all(|c| c.is_ascii_digit()) {
                        ui.label(
                            RichText::new(tr(
                                "Внимание: Application ID должен содержать только цифры (лишние символы будут удалены при сохранении).",
                                "Note: Application ID must contain digits only (extra characters are stripped on save).",
                            ))
                            .small()
                            .color(pal.warn),
                        );
                    }
                    if let Some(rpc_status) = status
                        .map(|s| s.spotify_rpc_status.as_str())
                        .filter(|s| !s.is_empty())
                    {
                        ui.label(
                            RichText::new(if is_en() {
                                format!("Bridge status: {rpc_status}")
                            } else {
                                format!("Статус моста: {rpc_status}")
                            })
                            .size(12.0)
                            .color(pal.text_muted),
                        );
                    }
                    ui.add_space(4.0);
                    egui::CollapsingHeader::new(
                        RichText::new(tr(
                            "Пошаговая инструкция по настройке (ссылки и схемы)",
                            "Step-by-step setup guide (links & diagrams)",
                        ))
                        .size(12.5)
                        .color(pal.info),
                    )
                    .id_salt("spotify_rpc_guide")
                    .default_open(false)
                    .show(ui, |ui| {
                        render_spotify_rpc_guide(ui, pal);
                    });
                }
            }
            #[cfg(not(feature = "spotify-rpc"))]
            {
                let _ = status;
                let mut disabled_check = false;
                ui.add_enabled(
                    false,
                    egui::Checkbox::new(
                        &mut disabled_check,
                        tr(
                            "Музыка из Spotify в статусе Discord",
                            "Show Spotify track in Discord status",
                        ),
                    ),
                );
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(
                            "Когда нужно: если хотите, чтобы друзья в Discord видели ваш текущий трек из Spotify без VPN (Windows SMTC → Discord IPC).",
                            "When needed: if you want Discord friends to see your current Spotify track without a VPN (Windows SMTC → Discord IPC).",
                        ))
                        .small()
                        .color(pal.text_muted),
                    )
                    .wrap(),
                );
                if !simple {
                    ui.add_space(4.0);
                    let mut empty_id = String::new();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new("Discord Application ID:").color(pal.text_muted),
                        );
                        ui.add_enabled(
                            false,
                            egui::TextEdit::singleline(&mut empty_id)
                                .hint_text(tr(
                                    "недоступно — модуль не установлен",
                                    "unavailable — add-on not installed",
                                ))
                                .desired_width(240.0),
                        );
                    });
                }
                ui.add(
                    egui::Label::new(
                        RichText::new(tr(
                            "Статус моста: функция не установлена (включите «Spotify RPC» при установке через zapret-lite-setup.exe).",
                            "Bridge status: feature is not installed (enable \"Spotify RPC\" in zapret-lite-setup.exe).",
                        ))
                        .size(12.0)
                        .color(pal.warn),
                    )
                    .wrap(),
                );
                ui.add_space(4.0);
                egui::CollapsingHeader::new(
                    RichText::new(tr(
                        "Пошаговая инструкция по настройке (ссылки и схемы)",
                        "Step-by-step setup guide (links & diagrams)",
                    ))
                    .size(12.5)
                    .color(pal.text_muted),
                )
                .id_salt("spotify_rpc_guide")
                .default_open(false)
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(tr(
                                "Инструкция появится после установки модуля Spotify RPC через zapret-lite-setup.exe.",
                                "The setup guide becomes available after installing the Spotify RPC module via zapret-lite-setup.exe.",
                            ))
                            .small()
                            .color(pal.text_muted),
                        )
                        .wrap(),
                    );
                });
            }

            ui.add_space(8.0);
            ui.separator();
            ui.add_space(6.0);
            if ui
                .checkbox(
                    &mut draft_settings.auto_hostlist_enabled,
                    if simple {
                        tr(
                            "Автоматическое запоминание проблемных сайтов",
                            "Automatically learn failing sites",
                        )
                    } else {
                        tr(
                            "Авто-список доменов (--hostlist-auto)",
                            "Auto domain list (--hostlist-auto)",
                        )
                    },
                )
                .changed()
            {
                *settings_dirty = true;
            }
            ui.add(
                egui::Label::new(
                    RichText::new(tr(
                        "Когда нужно: помогает находить и добавлять в обход редкие сайты при сбое. Выключайте, если лишние сайты начинают работать хуже.",
                        "When needed: helps detect and route rare failing sites automatically. Turn off if unrelated sites start misbehaving.",
                    ))
                    .small()
                    .color(pal.text_muted),
                )
                .wrap(),
            );
        });
    });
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
        ui.label(RichText::new(tr("Оформление", "Appearance")).size(15.0).strong());
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Тема интерфейса:", "Theme:"));
            for mode in ThemeMode::ALL {
                if ui
                    .radio_value(cx.theme_mode, mode, mode.label())
                    .changed()
                {
                    action = SettingsAction::ThemeChanged(mode);
                }
            }
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("Язык интерфейса:", "Language:"));
            for mode in LangMode::ALL {
                if ui.radio_value(cx.lang_mode, mode, mode.label()).changed() {
                    action = SettingsAction::LangChanged(mode);
                }
            }
        });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(RichText::new(tr("Параметры работы", "Operation")).size(15.0).strong());
        ui.add_space(6.0);
        if ui
            .checkbox(
                &mut cx.draft_settings.auto_start_bypass,
                tr(
                    "Включать обход автоматически при запуске службы",
                    "Start bypass automatically when the daemon launches",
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
                    "YouTubeThrottle: блокировать замедленные CDN-ноды googlevideo (127.0.0.2 в hosts)",
                    "YouTubeThrottle: block throttled googlevideo CDN nodes (127.0.0.2 in hosts)",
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
                    "SmartHosts: синхронизировать списки переадресации (MALW.link + GeoHide) в hosts",
                    "SmartHosts: sync routing lists (MALW.link + GeoHide) into hosts",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        if let Some(st) = cx.status {
            ui.label(
                RichText::new(if is_en() {
                    format!("SmartHosts status: {}", st.smart_hosts_status)
                } else {
                    format!("Статус SmartHosts: {}", st.smart_hosts_status)
                })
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
                RichText::new(tr(
                    "Точечные исключения для SmartHosts:",
                    "Custom exclusions for SmartHosts:",
                ))
                .size(11.5)
                .color(pal.text_muted),
            );
            if ui
                .button(
                    RichText::new(tr(
                        "Открыть smarthosts-exclude-user.txt",
                        "Open smarthosts-exclude-user.txt",
                    ))
                    .size(12.0),
                )
                .clicked()
            {
                action = SettingsAction::OpenSmartHostsExclude;
            }
        });
        if ui
            .checkbox(
                &mut cx.draft_settings.notifications_enabled,
                tr(
                    "Уведомления в трее (balloon-подсказки)",
                    "Tray notifications (balloon tips)",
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
                    "Фоновый watchdog (проверка YouTube + Discord и автоподбор при сбое)",
                    "Background watchdog (checks YouTube + Discord and auto-tunes on failure)",
                ),
            )
            .changed()
        {
            *cx.settings_dirty = true;
        }
        ui.horizontal(|ui| {
            ui.label(tr("Интервал watchdog (мин):", "Watchdog interval (min):"));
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
    });

    ui.add_space(10.0);
    render_special_settings_card(
        ui,
        cx.status,
        cx.draft_settings,
        cx.settings_dirty,
        false,
        pal,
    );

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new(tr("Пресеты исключений", "Exclusion presets"))
                .size(15.0)
                .strong(),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    "Раздельная защита сторонних сервисов от побочек обхода DPI (winws) и переадресации SmartHosts. Изменения только для SmartHosts применяются без перезапуска движка.",
                    "Separate protection for third-party services from DPI bypass (winws) and SmartHosts redirects. SmartHosts-only changes apply without restarting the engine.",
                ))
                .small()
                .color(pal.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        let table_w = ui.available_width().max(300.0);
        let inner_w = (table_w - 20.0).max(280.0);
        let c1 = 120.0_f32.min((inner_w * 0.25).max(88.0));
        let c2 = 148.0_f32.min((inner_w * 0.30).max(105.0));
        let c0 = (inner_w - c1 - c2).max(120.0);
        let row_h = 26.0;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            egui::Frame::new()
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
                                egui::vec2(c0, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(tr("Сервис", "Service")).color(pal.text_muted),
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(c1, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(tr("Мимо winws", "Bypass winws"))
                                            .color(pal.text_muted),
                                    );
                                },
                            );
                            ui.allocate_ui_with_layout(
                                egui::vec2(c2, row_h),
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    ui.label(
                                        RichText::new(tr("Мимо SmartHosts", "Bypass SmartHosts"))
                                            .color(pal.text_muted),
                                    );
                                },
                            );
                        },
                    );
                });
            for (idx, preset) in exclusions::all_presets().iter().enumerate() {
                let mut ov = exclusions::effective_override(cx.draft_settings, preset);
                let row_bg = if idx % 2 == 0 {
                    pal.bg_card_subtle
                } else {
                    egui::Color32::TRANSPARENT
                };
                egui::Frame::new()
                    .fill(row_bg)
                    .corner_radius(egui::CornerRadius::same(4))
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
                                    egui::vec2(c0, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(preset.display_name()).strong(),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(if is_en() {
                                            format!(
                                                "{}\nDomains: {}",
                                                preset.display_description(),
                                                preset.domains.join(", ")
                                            )
                                        } else {
                                            format!(
                                                "{}\nДомены: {}",
                                                preset.display_description(),
                                                preset.domains.join(", ")
                                            )
                                        });
                                    },
                                );
                                let mut c1_chg = false;
                                let mut c2_chg = false;
                                ui.allocate_ui_with_layout(
                                    egui::vec2(c1, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        c1_chg = ui.checkbox(&mut ov.exclude_winws, "").changed();
                                    },
                                );
                                ui.allocate_ui_with_layout(
                                    egui::vec2(c2, row_h),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        c2_chg =
                                            ui.checkbox(&mut ov.exclude_smart_hosts, "").changed();
                                    },
                                );
                                if c1_chg || c2_chg {
                                    cx.draft_settings.exclusion_presets.insert(
                                        preset.id.to_string(),
                                        PresetOverride {
                                            exclude_winws: ov.exclude_winws,
                                            exclude_smart_hosts: ov.exclude_smart_hosts,
                                        },
                                    );
                                    *cx.settings_dirty = true;
                                }
                            },
                        );
                    });
            }
        });
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new(tr("Фильтрация по программам", "Per-app filtering"))
                .size(15.0)
                .strong(),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(tr(
                    "Применяется до режима фильтрации поверх WinDivert (Dual-Priority Gate, без дополнительных драйверов). В режиме «Все программы» дополнительный перехват не открывается.",
                    "Applied before the filtering mode using WinDivert (Dual-Priority Gate, no extra drivers). In \"All apps\" mode, no extra interception handle is opened.",
                ))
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
                    RichText::new(if is_en() {
                        format!("Filter status: {}", st.app_split_status)
                    } else {
                        format!("Статус фильтра: {}", st.app_split_status)
                    })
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
                            RichText::new(if is_en() {
                                format!(
                                    "Automatically pulled from enabled exclusion presets: {}",
                                    preset_exes.join(", ")
                                )
                            } else {
                                format!(
                                    "Автоматически подтянуто из включённых пресетов исключений: {}",
                                    preset_exes.join(", ")
                                )
                            })
                            .size(12.0)
                            .color(pal.info),
                        )
                        .wrap(),
                    );
                    ui.add_space(4.0);
                }
            }

            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Добавить .exe:", "Add .exe:"));
                let resp = ui.add(
                    egui::TextEdit::singleline(cx.app_split_manual_input)
                        .hint_text(tr(
                            "Spotify.exe или полный путь",
                            "Spotify.exe or full path",
                        ))
                        .desired_width(210.0),
                );
                let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.button(tr("Добавить", "Add")).clicked() || enter {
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
                    tr("Скрыть запущенные", "Hide running")
                } else {
                    tr("Выбрать из запущенных", "Pick running app")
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
                    RichText::new(tr(
                        "Пользовательский список программ пуст.",
                        "Custom app list is empty.",
                    ))
                    .small()
                    .color(pal.text_muted),
                );
            } else {
                let mut remove_idx: Option<usize> = None;
                for (idx, app) in cx.draft_settings.app_split_apps.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(app).monospace().size(12.0));
                        if ui
                            .button(RichText::new(tr("Удалить", "Remove")).size(12.0))
                            .clicked()
                        {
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
                    ui.label(
                        RichText::new(tr("Запущенные процессы:", "Running processes:")).strong(),
                    );
                    ui.add(
                        egui::TextEdit::singleline(cx.app_split_picker_search)
                            .hint_text(tr(
                                "Поиск по имени или пути...",
                                "Search by name or path...",
                            ))
                            .desired_width(180.0),
                    );
                    if ui.button(tr("Обновить список", "Refresh list")).clicked() {
                        action = SettingsAction::LoadRunningApps;
                    }
                });
                ui.add_space(4.0);
                if cx.running_apps_loading {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(
                            RichText::new(tr("Загрузка процессов...", "Loading processes..."))
                                .color(pal.text_muted),
                        );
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
                            RichText::new(tr(
                                "Подходящих процессов не найдено.",
                                "No matching processes found.",
                            ))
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
                                        let btn_lbl = if already {
                                            tr("Убрать", "Remove")
                                        } else {
                                            tr("+ Добавить", "+ Add")
                                        };
                                        if ui.button(RichText::new(btn_lbl).size(12.0)).clicked() {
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
        ui.label(RichText::new(tr("Система", "System")).size(15.0).strong());
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(if is_en() {
                format!(
                    "Start with Windows (ZapretLite task): {}",
                    if autostart_now { "enabled" } else { "disabled" }
                )
            } else {
                format!(
                    "Автозапуск Windows (задача ZapretLite): {}",
                    if autostart_now { "включён" } else { "выключен" }
                )
            });
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(if autostart_now {
                        tr("Отключить", "Disable")
                    } else {
                        tr("Включить", "Enable")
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
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(tr("Починить драйвер WinDivert", "Repair WinDivert driver")),
                )
                .on_hover_text(tr(
                    "Останавливает и удаляет службу WinDivert, чтобы движок пересоздал её начисто",
                    "Stops and removes the WinDivert service so the engine recreates it cleanly",
                ))
                .clicked()
            {
                action = SettingsAction::RepairDriver;
            }
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(
                        RichText::new(tr("Завершить службу полностью", "Shut down daemon"))
                            .color(pal.err),
                    ),
                )
                .on_hover_text(tr(
                    "Останавливает обход и выгружает zapret-lite-svc.exe из трея",
                    "Stops bypass and exits zapret-lite-svc.exe from the system tray",
                ))
                .clicked()
            {
                action = SettingsAction::RequestShutdownDaemon;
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
                    action = SettingsAction::RestoreWarnings;
                }
            }
        });
        if let Some(st) = cx.status {
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if is_en() {
                        format!("Directory: {}", st.app_root)
                    } else {
                        format!("Каталог: {}", st.app_root)
                    })
                    .small()
                    .color(pal.text_muted),
                );
                if ui
                    .button(RichText::new(tr("Копировать", "Copy")).size(12.0))
                    .clicked()
                {
                    action = SettingsAction::CopyText(
                        st.app_root.clone(),
                        tr("Путь скопирован", "Path copied"),
                    );
                }
            });
        }
        ui.label(
            RichText::new(tr(
                "Закрытие этого окна завершает только GUI (память egui/OpenGL освобождается полностью); обход остаётся работать в трее.",
                "Closing this window exits only the GUI (all egui/OpenGL memory is freed); bypass keeps running in the tray.",
            ))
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
                auto_check_updates: cx.draft_settings.auto_check_updates,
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

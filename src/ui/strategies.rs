use eframe::egui::{self, RichText};

use zapret_lite::config::{Settings, SplitTunnelMode};
use zapret_lite::i18n::{is_en, tr};
use zapret_lite::ipc::StatusPayload;
use zapret_lite::probes::StrategyProbeResult;
use zapret_lite::strategies::{StrategyMeta, StrategySource};

use super::overview::status_badge_color;
use super::theme::{badge, card, Palette};

#[derive(Default)]
pub struct StrategyFilterCache {
    last_query: String,
    last_source: Option<StrategySource>,
    last_len: usize,
    pub indices: Vec<usize>,
}

impl StrategyFilterCache {
    pub fn update(
        &mut self,
        strategies: &[StrategyMeta],
        query_raw: &str,
        source: Option<StrategySource>,
    ) -> &[usize] {
        let query = query_raw.trim().to_lowercase();
        if self.last_query != query
            || self.last_source != source
            || self.last_len != strategies.len()
        {
            self.last_query = query;
            self.last_source = source;
            self.last_len = strategies.len();
            self.indices.clear();
            for (idx, m) in strategies.iter().enumerate() {
                if source.map_or(true, |s| m.source == s)
                    && (self.last_query.is_empty()
                        || m.name.to_lowercase().contains(&self.last_query)
                        || m.id.to_lowercase().contains(&self.last_query))
                {
                    self.indices.push(idx);
                }
            }
        }
        &self.indices
    }
}

pub enum StrategiesAction {
    None,
    SetStrategy(String),
    AutoTune(Option<Vec<String>>),
    CancelAutoTune,
    SyncStrategies,
    CopyStrategyId(String),
}

fn split_mode_description(mode: SplitTunnelMode) -> &'static str {
    match mode {
        SplitTunnelMode::Strict => tr(
            "«Строгий» ограничивает обход только узким набором целевых сервисов.",
            "Strict restricts bypass to a narrow set of target services.",
        ),
        SplitTunnelMode::DomainsOnly => tr(
            "«Только домены» применяет обход к спискам доменов и Discord, не затрагивая 33 тыс. общих CDN-подсетей (безопаснее для Spotify, Steam и сторонних программ).",
            "Domains only applies bypass to domain lists and Discord without touching 33k broad CDN subnets (safer for Spotify, Steam, and other apps).",
        ),
        SplitTunnelMode::Full => tr(
            "«Полный» применяет обход к спискам доменов и широкому IP-фильтру (максимальный охват, выше риск побочек).",
            "Full applies bypass to domain lists and the broad IP filter (maximum coverage, higher risk of side effects).",
        ),
        SplitTunnelMode::GameMode => tr(
            "«Игровой» включает полный режим плюс пользовательские диапазоны TCP/UDP-портов.",
            "Game Mode enables Full mode plus custom TCP/UDP game port ranges.",
        ),
    }
}

pub struct StrategiesCtx<'a> {
    pub strategies: &'a [StrategyMeta],
    pub filter_source: &'a mut Option<StrategySource>,
    pub search: &'a mut String,
    pub filter_cache: &'a mut StrategyFilterCache,
    pub focus_search: bool,
    pub draft_settings: &'a mut Settings,
    pub settings_dirty: &'a mut bool,
    pub status: Option<&'a StatusPayload>,
    pub busy: bool,
    pub tune_results: &'a [StrategyProbeResult],
    pub tune_applied: Option<&'a str>,
}

pub fn render_strategies(
    ui: &mut egui::Ui,
    cx: StrategiesCtx<'_>,
    pal: Palette,
) -> StrategiesAction {
    let mut action = StrategiesAction::None;
    let filtered = cx
        .filter_cache
        .update(cx.strategies, cx.search, *cx.filter_source);

    card(ui, pal, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(if is_en() {
                    format!("Strategies ({} / {})", filtered.len(), cx.strategies.len())
                } else {
                    format!("Стратегии ({} / {})", filtered.len(), cx.strategies.len())
                })
                .size(15.0)
                .strong(),
            );
        });
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            let all_count = cx.strategies.len();
            let all_label = if is_en() {
                format!("AutoTune (all {all_count})")
            } else {
                format!("Автоподбор (все {all_count})")
            };
            if ui
                .add_enabled(!cx.busy && all_count > 0, egui::Button::new(all_label))
                .on_hover_text(tr(
                    "Проверить все стратегии из реестра и применить лучшую",
                    "Test every strategy in the registry and apply the best one",
                ))
                .clicked()
            {
                let ids: Vec<String> = cx.strategies.iter().map(|m| m.id.clone()).collect();
                action = StrategiesAction::AutoTune(Some(ids));
            }
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(tr("Автоподбор (быстрый)", "AutoTune (fast)")),
                )
                .on_hover_text(tr(
                    "Проверить рекомендуемый быстрый набор стратегий",
                    "Test the recommended fast subset of strategies",
                ))
                .clicked()
            {
                action = StrategiesAction::AutoTune(None);
            }
            if ui
                .add_enabled(
                    !cx.busy && !filtered.is_empty(),
                    egui::Button::new(tr("Проверить фильтр", "Test filtered")),
                )
                .on_hover_text(tr(
                    "Запустить автоподбор только среди отфильтрованных стратегий",
                    "Run AutoTune only on currently filtered strategies",
                ))
                .clicked()
            {
                let ids: Vec<String> = filtered
                    .iter()
                    .map(|&i| cx.strategies[i].id.clone())
                    .collect();
                action = StrategiesAction::AutoTune(Some(ids));
            }
            if ui
                .add_enabled(
                    !cx.busy,
                    egui::Button::new(tr("Синхронизировать с GitHub", "Sync from GitHub")),
                )
                .on_hover_text(tr(
                    "Обновить реестр стратегий и Lua-скрипты из репозиториев",
                    "Update strategy registry and Lua scripts from upstream repositories",
                ))
                .clicked()
            {
                action = StrategiesAction::SyncStrategies;
            }
        });

        if let Some(st) = cx.status {
            if st.auto_tune_running && st.auto_tune_total > 0 {
                ui.add_space(6.0);
                let frac =
                    (st.auto_tune_done as f32 / st.auto_tune_total as f32).clamp(0.0, 1.0);
                let text = match &st.auto_tune_current {
                    Some(cur) => format!("{} / {} · {cur}", st.auto_tune_done, st.auto_tune_total),
                    None => format!("{} / {}", st.auto_tune_done, st.auto_tune_total),
                };
                ui.horizontal(|ui| {
                    ui.add(
                        egui::ProgressBar::new(frac)
                            .text(text)
                            .desired_width((ui.available_width() - 105.0).max(150.0)),
                    );
                    if ui.button(tr("Остановить", "Stop")).clicked() {
                        action = StrategiesAction::CancelAutoTune;
                    }
                });
            }
        }
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            if ui
                .selectable_label(cx.filter_source.is_none(), tr("Все", "All"))
                .clicked()
            {
                *cx.filter_source = None;
            }
            for src in StrategySource::ALL {
                let count = cx.strategies.iter().filter(|m| m.source == src).count();
                let label = format!("{} ({count})", src.label());
                if ui
                    .selectable_label(*cx.filter_source == Some(src), label)
                    .clicked()
                {
                    *cx.filter_source = Some(src);
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label(tr("Поиск:", "Search:"));
            let clear_w = if cx.search.is_empty() { 0.0 } else { 30.0 };
            let search_w = (ui.available_width() - clear_w).max(120.0);
            let resp = ui.add(
                egui::TextEdit::singleline(cx.search)
                    .hint_text(tr(
                        "Фильтр по названию или ID стратегии...",
                        "Filter by strategy name or ID...",
                    ))
                    .desired_width(search_w),
            );
            if cx.focus_search {
                resp.request_focus();
            }
            if !cx.search.is_empty()
                && ui
                    .small_button("×")
                    .on_hover_text(tr("Очистить поиск", "Clear search"))
                    .clicked()
            {
                cx.search.clear();
            }
        });
        ui.add_space(6.0);

        let list_h = (ui.ctx().screen_rect().height() * 0.42).clamp(180.0, 340.0);
        if filtered.is_empty() {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr(
                        "По заданным фильтрам ничего не найдено.",
                        "No strategies match the current filter.",
                    ))
                    .color(pal.text_muted),
                );
                if ui.button(tr("Сбросить фильтр", "Reset filter")).clicked() {
                    cx.search.clear();
                    *cx.filter_source = None;
                }
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("strategies_scroll")
                .auto_shrink([false, true])
                .max_height(list_h)
                .show(ui, |ui| {
                    for &idx in filtered {
                        let meta = &cx.strategies[idx];
                        let selected = cx.draft_settings.strategy_id == meta.id;
                        ui.horizontal(|ui| {
                            let resp = ui.add_enabled(
                                !cx.busy,
                                egui::RadioButton::new(selected, &meta.name),
                            );
                            if resp.on_hover_text(format!("{}\nID: {}", meta.description, meta.id)).clicked() {
                                cx.draft_settings.strategy_id = meta.id.clone();
                                action = StrategiesAction::SetStrategy(meta.id.clone());
                            }
                            ui.label(
                                RichText::new(format!("[{}]", meta.engine.label()))
                                    .monospace()
                                    .size(11.5)
                                    .color(pal.info),
                            );
                            ui.label(
                                RichText::new(meta.source.label())
                                    .small()
                                    .color(pal.text_muted),
                            );
                            if selected
                                && ui
                                    .small_button(tr("Копировать ID", "Copy ID"))
                                    .on_hover_text(&meta.id)
                                    .clicked()
                            {
                                action = StrategiesAction::CopyStrategyId(meta.id.clone());
                            }
                        });
                    }
                });
        }
    });

    ui.add_space(10.0);
    card(ui, pal, |ui| {
        ui.label(
            RichText::new(tr(
                "Режим фильтрации и игровые порты",
                "Filtering mode and game ports",
            ))
            .size(15.0)
            .strong(),
        );
        ui.add_space(4.0);
        ui.add(
            egui::Label::new(
                RichText::new(split_mode_description(cx.draft_settings.split_tunnel_mode))
                    .small()
                    .color(pal.text_muted),
            )
            .wrap(),
        );
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            for mode in SplitTunnelMode::ALL {
                if ui
                    .radio_value(
                        &mut cx.draft_settings.split_tunnel_mode,
                        mode,
                        mode.label(),
                    )
                    .changed()
                {
                    *cx.settings_dirty = true;
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("TCP порты игр:", "Game TCP ports:"));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut cx.draft_settings.game_filter_tcp)
                        .desired_width(140.0),
                )
                .changed()
            {
                *cx.settings_dirty = true;
            }
            ui.add_space(12.0);
            ui.label(tr("UDP порты игр:", "Game UDP ports:"));
            if ui
                .add(
                    egui::TextEdit::singleline(&mut cx.draft_settings.game_filter_udp)
                        .desired_width(140.0),
                )
                .changed()
            {
                *cx.settings_dirty = true;
            }
        });
        if *cx.settings_dirty {
            ui.add_space(4.0);
            ui.label(
                RichText::new(tr(
                    "Изменения сохраняются кнопкой «Сохранить» на нижней панели.",
                    "Click Save on the bottom bar to apply changes.",
                ))
                .small()
                .color(pal.warn),
            );
        }
    });

    if !cx.tune_results.is_empty() {
        ui.add_space(10.0);
        card(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new(if is_en() {
                        format!("AutoTune results ({})", cx.tune_results.len())
                    } else {
                        format!("Результаты автоподбора ({})", cx.tune_results.len())
                    })
                    .size(15.0)
                    .strong(),
                );
                if let Some(winner_id) = cx.tune_applied {
                    if let Some(w) = cx
                        .tune_results
                        .iter()
                        .find(|r| r.strategy_id == winner_id)
                    {
                        ui.label(
                            RichText::new(if is_en() {
                                format!(
                                    "· Best: {winner_id} ({}/{}, avg {} ms)",
                                    w.score,
                                    w.max_score(),
                                    w.average_ms.unwrap_or(0)
                                )
                            } else {
                                format!(
                                    "· Лучшая: {winner_id} ({}/{}, ср. {} мс)",
                                    w.score,
                                    w.max_score(),
                                    w.average_ms.unwrap_or(0)
                                )
                            })
                            .color(pal.ok),
                        );
                    }
                }
            });
            ui.label(
                RichText::new(tr(
                    "Ранжирование: 0 регрессий канареек → доступность YT + Discord → TG → число OK → минимальный отклик.",
                    "Ranking: 0 canary regressions → YT + Discord reachable → TG → OK count → lowest latency.",
                ))
                .small()
                .color(pal.text_muted),
            );
            ui.add_space(6.0);
            egui::ScrollArea::both()
                .id_salt("tune_results_scroll")
                .max_height(260.0)
                .show(ui, |ui| {
                    egui::Grid::new("tune_grid")
                        .num_columns(7)
                        .striped(true)
                        .spacing([12.0, 4.0])
                        .show(ui, |ui| {
                            ui.label(RichText::new(tr("Стратегия", "Strategy")).color(pal.text_muted));
                            ui.label(RichText::new(tr("Балл", "Score")).color(pal.text_muted));
                            ui.label(RichText::new(tr("Канарейки", "Canaries")).color(pal.text_muted));
                            ui.label(RichText::new("YT").color(pal.text_muted));
                            ui.label(RichText::new("DC").color(pal.text_muted));
                            ui.label(RichText::new("TG").color(pal.text_muted));
                            ui.label(RichText::new(tr("Ср. отклик", "Avg latency")).color(pal.text_muted));
                            ui.end_row();
                            for r in cx.tune_results {
                                let is_winner = cx.tune_applied == Some(r.strategy_id.as_str());
                                if is_winner {
                                    ui.horizontal(|ui| {
                                        badge(ui, tr("ЛУЧШАЯ", "BEST"), pal.ok, pal.ok_bg);
                                        ui.label(RichText::new(&r.strategy_id).strong());
                                    });
                                } else {
                                    ui.label(&r.strategy_id);
                                }
                                ui.label(format!("{}/{}", r.score, r.max_score()));
                                let canary_resp = if r.canaries.is_empty() {
                                    ui.label(RichText::new("—").color(pal.text_muted))
                                } else if r.canary_regressions > 0 {
                                    ui.colored_label(
                                        pal.err,
                                        if is_en() {
                                            format!("Regression ({})", r.canary_regressions)
                                        } else {
                                            format!("Регрессия ({})", r.canary_regressions)
                                        },
                                    )
                                } else if r
                                    .canaries
                                    .iter()
                                    .all(|c| c.message.contains("baseline"))
                                {
                                    ui.label(
                                        RichText::new(tr("Пропущена", "Skipped"))
                                            .color(pal.text_muted),
                                    )
                                } else {
                                    ui.colored_label(pal.ok, "OK")
                                };
                                if !r.canaries.is_empty() {
                                    let details: Vec<String> = r
                                        .canaries
                                        .iter()
                                        .map(|c| format!("{}: {}", c.target, c.message))
                                        .collect();
                                    canary_resp.on_hover_text(details.join("\n"));
                                }
                                ui.colored_label(
                                    status_badge_color(r.youtube.status, pal),
                                    r.youtube.status.label(),
                                );
                                ui.colored_label(
                                    status_badge_color(r.discord.status, pal),
                                    r.discord.status.label(),
                                );
                                match &r.telegram {
                                    Some(m) => {
                                        ui.colored_label(
                                            status_badge_color(m.status, pal),
                                            m.status.label(),
                                        );
                                    }
                                    None => {
                                        ui.label("—");
                                    }
                                }
                                ui.label(
                                    r.average_ms
                                        .map(|m| {
                                            if is_en() {
                                                format!("{m} ms")
                                            } else {
                                                format!("{m} мс")
                                            }
                                        })
                                        .unwrap_or_else(|| "—".into()),
                                );
                                ui.end_row();
                            }
                        });
                });
        });
    }

    action
}

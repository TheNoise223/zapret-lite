use eframe::egui::{self, RichText, Vec2};

use zapret_lite::i18n::tr;
use zapret_lite::lists::ListMeta;

use super::theme::{card, Palette};

pub enum ListsAction {
    None,
    SelectList(String),
    Save,
    Refresh,
    PruneAuto,
    RequestClearAuto,
}

fn list_tooltip<'a>(item: &'a ListMeta) -> &'a str {
    match item.name.as_str() {
        "list-general-user.txt" => tr(
            "Свои домены (включить в обход)",
            "Custom domains (include in bypass)",
        ),
        "list-exclude-user.txt" => tr(
            "Свои исключения (мимо обхода)",
            "Custom exclusions (bypass winws)",
        ),
        "ipset-exclude-user.txt" => tr("Свои IP-исключения", "Custom IP exclusions"),
        "smarthosts-exclude-user.txt" => tr(
            "Исключения для SmartHosts",
            "Exclusions for SmartHosts",
        ),
        "youtube-bad-nodes.txt" => tr(
            "Замедленные ноды YouTube (127.0.0.2)",
            "Throttled YouTube CDN nodes (127.0.0.2)",
        ),
        "list-auto.txt" => tr("Авто-список (--hostlist-auto)", "Auto-list (--hostlist-auto)"),
        "list-general.txt" => tr("Базовый список доменов", "Base domain list"),
        "list-google.txt" => "Google / YouTube",
        "list-exclude.txt" => tr("Базовые исключения", "Base exclusions"),
        "ipset-exclude.txt" => tr("Базовые IP-исключения", "Base IP exclusions"),
        _ => item.label.as_str(),
    }
}

pub fn render_lists(
    ui: &mut egui::Ui,
    lists: &[ListMeta],
    selected_list: &str,
    list_text: &mut String,
    list_editable: bool,
    list_dirty: &mut bool,
    busy: bool,
    pal: Palette,
) -> ListsAction {
    let mut action = ListsAction::None;
    let total_w = ui.available_width();
    let stacked = total_w < 560.0;
    let left_w = 230.0_f32.min((total_w * 0.34).max(165.0));
    let gap = ui.spacing().item_spacing.x;
    let right_w = if stacked {
        total_w
    } else {
        (total_w - left_w - gap).max(200.0)
    };
    let sidebar_max_h = if stacked {
        240.0
    } else {
        (ui.ctx().screen_rect().height() - 210.0).clamp(260.0, 560.0)
    };

    let render_sidebar = |ui: &mut egui::Ui, action: &mut ListsAction| {
        card(ui, pal, |ui| {
            ui.label(RichText::new(tr("Списки (bin/lists)", "Lists (bin/lists)")).strong());
            ui.add_space(4.0);
            if lists.is_empty() {
                ui.label(
                    RichText::new(tr("Загрузка списков...", "Loading lists..."))
                        .small()
                        .color(pal.text_muted),
                );
                return;
            }
            egui::ScrollArea::vertical()
                .id_salt("lists_sidebar_scroll")
                .max_height(sidebar_max_h)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for item in lists {
                        let active = selected_list == item.name;
                        let text = format!(
                            "{} ({}){}",
                            item.name,
                            item.entries,
                            if item.editable { "" } else { " [RO]" }
                        );
                        let resp = ui.add(
                            egui::Button::new(
                                RichText::new(&text).size(12.5).color(if active {
                                    egui::Color32::WHITE
                                } else {
                                    pal.text_primary
                                }),
                            )
                            .fill(if active { pal.accent } else { pal.bg_control })
                            .stroke(egui::Stroke::new(
                                1.0_f32,
                                if active {
                                    pal.accent
                                } else if pal.is_dark {
                                    pal.border
                                } else {
                                    pal.border_strong
                                },
                            ))
                            .corner_radius(egui::CornerRadius::same(5))
                            .truncate(),
                        );
                        if resp.on_hover_text(list_tooltip(item)).clicked() && !active {
                            *action = ListsAction::SelectList(item.name.clone());
                        }
                    }
                });
        });
    };

    let render_editor = |ui: &mut egui::Ui,
                         list_text: &mut String,
                         list_dirty: &mut bool,
                         action: &mut ListsAction| {
        card(ui, pal, |ui| {
            ui.horizontal_wrapped(|ui| {
                let title = if *list_dirty {
                    format!("{selected_list} •")
                } else {
                    selected_list.to_string()
                };
                ui.label(RichText::new(title).strong());
                if !list_editable {
                    ui.label(
                        RichText::new(tr("только чтение", "read-only"))
                            .small()
                            .color(pal.text_muted),
                    );
                }
                if list_editable
                    && ui
                        .add_enabled(!busy && *list_dirty, egui::Button::new(tr("Сохранить", "Save")))
                        .on_hover_text(tr(
                            "Сохранить текущий файл списка (Ctrl+S)",
                            "Save current list file (Ctrl+S)",
                        ))
                        .clicked()
                {
                    *action = ListsAction::Save;
                }
                if ui
                    .button(tr("Обновить", "Refresh"))
                    .on_hover_text(tr("Перечитать список с диска (F5)", "Reload list from disk (F5)"))
                    .clicked()
                {
                    *action = ListsAction::Refresh;
                }
                if selected_list == "list-auto.txt" {
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(tr("Вычистить исключения", "Prune exclusions")),
                        )
                        .on_hover_text(tr(
                            "Удалить из авто-списка домены, входящие в пресеты и исключения",
                            "Remove domains matching presets and exclusions from list-auto.txt",
                        ))
                        .clicked()
                    {
                        *action = ListsAction::PruneAuto;
                    }
                    if ui
                        .add_enabled(
                            !busy,
                            egui::Button::new(tr("Очистить авто-список", "Clear auto-list")),
                        )
                        .on_hover_text(tr(
                            "Полностью очистить list-auto.txt с сохранением комментариев",
                            "Clear all learned entries from list-auto.txt keeping header comments",
                        ))
                        .clicked()
                    {
                        *action = ListsAction::RequestClearAuto;
                    }
                }
            });
            ui.add_space(6.0);
            let rows = ((ui.ctx().screen_rect().height() - 210.0) / 16.0).clamp(12.0, 32.0) as usize;
            let mut editor = egui::TextEdit::multiline(list_text)
                .font(egui::TextStyle::Monospace)
                .desired_width(f32::INFINITY)
                .desired_rows(rows);
            if !list_editable {
                editor = editor.interactive(false);
            }
            if ui.add(editor).changed() {
                *list_dirty = true;
            }
        });
    };

    if stacked {
        render_sidebar(ui, &mut action);
        ui.add_space(8.0);
        render_editor(ui, list_text, list_dirty, &mut action);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                Vec2::new(left_w, sidebar_max_h + 60.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(left_w);
                    ui.set_max_width(left_w);
                    render_sidebar(ui, &mut action);
                },
            );
            ui.allocate_ui_with_layout(
                Vec2::new(right_w, sidebar_max_h + 60.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_min_width(right_w);
                    ui.set_max_width(right_w);
                    render_editor(ui, list_text, list_dirty, &mut action);
                },
            );
        });
    }

    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_sidebar_does_not_collapse_to_min_scrolled_height() {
        let ctx = egui::Context::default();
        super::super::theme::apply_palette(&ctx, Palette::DARK);
        let items: Vec<ListMeta> = (0..10)
            .map(|i| ListMeta {
                name: format!("list-{i}.txt"),
                label: format!("List {i}"),
                editable: i < 5,
                entries: i,
                size_bytes: 100,
            })
            .collect();
        let mut text = String::from("example.com\n");
        let mut dirty = false;
        let mut max_y = 0.0_f32;
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(980.0, 680.0),
            )),
            ..Default::default()
        };
        for _ in 0..2 {
            let _ = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = render_lists(
                        ui,
                        &items,
                        "list-0.txt",
                        &mut text,
                        true,
                        &mut dirty,
                        false,
                        Palette::DARK,
                    );
                });
            });
        }
        let out = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let _ = render_lists(
                    ui,
                    &items,
                    "list-0.txt",
                    &mut text,
                    true,
                    &mut dirty,
                    false,
                    Palette::DARK,
                );
            });
        });
        for cs in &out.shapes {
            let r = cs.shape.visual_bounding_rect();
            if r.left() < 240.0 && r.bottom() > max_y && r.bottom() < 670.0 {
                max_y = r.bottom();
            }
        }
        assert!(
            max_y > 300.0,
            "expected sidebar card to show all 10 items (>300px tall), got bottom={max_y}"
        );
    }
}

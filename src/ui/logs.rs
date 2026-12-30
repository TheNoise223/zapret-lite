use eframe::egui::{self, CornerRadius, FontId, RichText, Stroke};

use zapret_lite::i18n::tr;

use super::theme::Palette;

pub enum LogsAction {
    None,
    Refresh,
    Clear,
    Copy(String),
}

fn line_color(line: &str, pal: Palette) -> egui::Color32 {
    let low = line.to_ascii_lowercase();
    if low.contains("ошибк") || low.contains("error") || low.contains("сбой") || low.contains("fail")
    {
        pal.err
    } else if low.contains("предупрежд") || low.contains("warn") || low.contains("деградац") {
        pal.warn
    } else {
        pal.text_primary
    }
}

pub fn render_logs(
    ui: &mut egui::Ui,
    logs: &[String],
    log_filter: &mut String,
    focus_search: bool,
    pal: Palette,
) -> LogsAction {
    let mut action = LogsAction::None;
    let total_size = ui.available_size();

    egui::Frame::new()
        .fill(pal.bg_card)
        .stroke(Stroke::new(1.0_f32, pal.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            let inner_w = (total_size.x - 26.0).max(180.0);
            let inner_h = (total_size.y - 26.0).max(120.0);
            ui.set_min_size(egui::vec2(inner_w, inner_h));
            ui.set_max_size(egui::vec2(inner_w, inner_h));

            let filter_low = log_filter.trim().to_lowercase();
            let filtered: Vec<&String> = if filter_low.is_empty() {
                logs.iter().collect()
            } else {
                logs.iter()
                    .filter(|line| line.to_lowercase().contains(&filter_low))
                    .collect()
            };

            ui.horizontal_wrapped(|ui| {
                ui.label(tr("Фильтр:", "Filter:"));
                let resp = ui.add(
                    egui::TextEdit::singleline(log_filter)
                        .hint_text(tr("Поиск по логам...", "Search logs..."))
                        .desired_width(180.0),
                );
                if focus_search {
                    resp.request_focus();
                }
                if !log_filter.is_empty()
                    && ui
                        .small_button("×")
                        .on_hover_text(tr("Очистить фильтр", "Clear filter"))
                        .clicked()
                {
                    log_filter.clear();
                }
                ui.label(
                    RichText::new(format!("({} / {})", filtered.len(), logs.len()))
                        .small()
                        .color(pal.text_muted),
                );
                if ui
                    .button(tr("Обновить", "Refresh"))
                    .on_hover_text(tr(
                        "Запросить свежие записи из службы (F5)",
                        "Fetch latest entries from daemon (F5)",
                    ))
                    .clicked()
                {
                    action = LogsAction::Refresh;
                }
                if ui
                    .add_enabled(!filtered.is_empty(), egui::Button::new(tr("Копировать", "Copy")))
                    .on_hover_text(tr(
                        "Скопировать отображаемые (отфильтрованные) строки",
                        "Copy visible (filtered) log lines",
                    ))
                    .clicked()
                {
                    let text: String = filtered
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join("\n");
                    action = LogsAction::Copy(text);
                }
                if ui
                    .add_enabled(!logs.is_empty(), egui::Button::new(tr("Очистить", "Clear")))
                    .on_hover_text(tr(
                        "Очистить кольцевой буфер логов в памяти службы",
                        "Clear in-memory ring buffer in daemon",
                    ))
                    .clicked()
                {
                    action = LogsAction::Clear;
                }
            });

            ui.add_space(6.0);
            if logs.is_empty() {
                ui.label(
                    RichText::new(tr(
                        "Логи пусты. Нажмите «Обновить» или подождите новых событий службы.",
                        "Logs are empty. Click Refresh or wait for new daemon events.",
                    ))
                    .color(pal.text_muted),
                );
                return;
            }
            if filtered.is_empty() {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(
                            "По фильтру ничего не найдено.",
                            "No log entries match the filter.",
                        ))
                        .color(pal.text_muted),
                    );
                    if ui.button(tr("Сбросить фильтр", "Reset filter")).clicked() {
                        log_filter.clear();
                    }
                });
                return;
            }

            let list_h = (ui.available_height() - 2.0).max(80.0);
            let font_id = FontId::monospace(12.0);
            let line_h = ui.fonts(|f| f.row_height(&font_id));

            egui::Frame::new()
                .fill(pal.bg_extreme)
                .stroke(Stroke::new(1.0_f32, pal.border))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let vp_h = (list_h - 14.0).max(60.0);
                    let vp_w = ui.available_width().max(120.0);
                    // Must set item_spacing.y before show_rows so virtual height matches rendered rows.
                    ui.spacing_mut().item_spacing.y = 0.0;
                    egui::ScrollArea::both()
                        .id_salt("logs_virtual_scroll")
                        .max_width(vp_w)
                        .max_height(vp_h)
                        .stick_to_bottom(true)
                        .auto_shrink([false, false])
                        .show_rows(ui, line_h, filtered.len(), |ui, range| {
                            for idx in range {
                                let line = filtered[idx];
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line)
                                            .font(font_id.clone())
                                            .color(line_color(line, pal)),
                                    )
                                    .extend(),
                                );
                            }
                        });
                });
        });

    action
}

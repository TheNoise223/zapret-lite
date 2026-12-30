use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use eframe::egui::{self, Color32, CornerRadius, FontId, RichText, Stroke};

use super::theme::Palette;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdSpan {
    Plain(String),
    Bold(String),
    Code(String),
    Link { text: String, url: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MdBlock {
    Heading { level: u8, text: String },
    Paragraph(Vec<MdSpan>),
    Bullet(Vec<MdSpan>),
    Numbered { index: String, spans: Vec<MdSpan> },
    Quote(Vec<MdSpan>),
    CodeBlock(String),
    Separator,
}

#[derive(Default)]
pub struct MdCache {
    key: u64,
    blocks: Vec<MdBlock>,
}

impl MdCache {
    pub fn get_or_parse(&mut self, notes: &str, latest_tag: &str) -> &[MdBlock] {
        let mut h = DefaultHasher::new();
        latest_tag.hash(&mut h);
        notes.len().hash(&mut h);
        notes.hash(&mut h);
        let key = h.finish();
        if self.key != key || self.blocks.is_empty() && !notes.trim().is_empty() {
            self.key = key;
            self.blocks = parse_release_notes(notes, latest_tag);
        }
        &self.blocks
    }
}

fn is_safe_http_url(url: &str) -> bool {
    url.starts_with("https://") || url.starts_with("http://")
}

fn parse_inline_md(input: &str) -> Vec<MdSpan> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let bytes = input.as_bytes();
    let mut i = 0;

    let flush_plain = |b: &mut String, out: &mut Vec<MdSpan>| {
        if !b.is_empty() {
            out.push(MdSpan::Plain(std::mem::take(b)));
        }
    };

    while i < bytes.len() {
        if bytes[i] == b'`' {
            if let Some(rel) = input[i + 1..].find('`') {
                flush_plain(&mut buf, &mut out);
                out.push(MdSpan::Code(input[i + 1..i + 1 + rel].to_string()));
                i += rel + 2;
                continue;
            }
        }
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel) = input[i + 2..].find("**") {
                flush_plain(&mut buf, &mut out);
                out.push(MdSpan::Bold(input[i + 2..i + 2 + rel].to_string()));
                i += rel + 4;
                continue;
            }
        }
        if bytes[i] == b'[' {
            if let Some(close_br) = input[i + 1..].find(']') {
                let text_end = i + 1 + close_br;
                if input[text_end + 1..].starts_with('(') {
                    if let Some(close_pa) = input[text_end + 2..].find(')') {
                        let url_end = text_end + 2 + close_pa;
                        let link_text = &input[i + 1..text_end];
                        let url = input[text_end + 2..url_end].trim();
                        if !link_text.is_empty() && is_safe_http_url(url) {
                            flush_plain(&mut buf, &mut out);
                            out.push(MdSpan::Link {
                                text: link_text.to_string(),
                                url: url.to_string(),
                            });
                            i = url_end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        if let Some(ch) = input[i..].chars().next() {
            buf.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    flush_plain(&mut buf, &mut out);
    out
}

fn split_numbered_item(trimmed: &str) -> Option<(&str, &str)> {
    let dot = trimmed.find(". ")?;
    if dot == 0 || dot > 4 {
        return None;
    }
    let num = &trimmed[..dot];
    if !num.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((num, trimmed[dot + 2..].trim()))
}

pub fn parse_release_notes(notes: &str, latest_tag: &str) -> Vec<MdBlock> {
    let mut blocks = Vec::new();
    let tag_lower = latest_tag.trim().to_ascii_lowercase();
    let mut first_heading_checked = false;
    let mut in_fence = false;
    let mut fence_buf = String::new();

    for raw_line in notes.lines() {
        let trimmed = raw_line.trim();
        if trimmed.starts_with("```") {
            if in_fence {
                blocks.push(MdBlock::CodeBlock(fence_buf.trim_end().to_string()));
                fence_buf.clear();
                in_fence = false;
            } else {
                in_fence = true;
            }
            continue;
        }
        if in_fence {
            fence_buf.push_str(raw_line);
            fence_buf.push('\n');
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.len() >= 3 && trimmed.chars().all(|c| c == '-' || c == '*' || c == '_') {
            blocks.push(MdBlock::Separator);
            continue;
        }
        if let Some(hashes) = trimmed.strip_prefix("### ") {
            blocks.push(MdBlock::Heading {
                level: 3,
                text: hashes.trim().to_string(),
            });
            first_heading_checked = true;
            continue;
        }
        if let Some(hashes) = trimmed.strip_prefix("## ") {
            blocks.push(MdBlock::Heading {
                level: 2,
                text: hashes.trim().to_string(),
            });
            first_heading_checked = true;
            continue;
        }
        if let Some(hashes) = trimmed.strip_prefix("# ") {
            let text = hashes.trim().to_string();
            let is_dup_title = !first_heading_checked
                && !tag_lower.is_empty()
                && text.to_ascii_lowercase().contains(&tag_lower);
            first_heading_checked = true;
            if !is_dup_title {
                blocks.push(MdBlock::Heading { level: 1, text });
            }
            continue;
        }
        first_heading_checked = true;
        if let Some(rest) = trimmed
            .strip_prefix("- ")
            .or_else(|| trimmed.strip_prefix("* "))
            .or_else(|| trimmed.strip_prefix("• "))
        {
            blocks.push(MdBlock::Bullet(parse_inline_md(rest.trim())));
            continue;
        }
        if let Some((num, rest)) = split_numbered_item(trimmed) {
            blocks.push(MdBlock::Numbered {
                index: num.to_string(),
                spans: parse_inline_md(rest),
            });
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix('>') {
            let clean = rest.trim();
            if !clean.is_empty() {
                blocks.push(MdBlock::Quote(parse_inline_md(clean)));
            }
            continue;
        }
        blocks.push(MdBlock::Paragraph(parse_inline_md(trimmed)));
    }
    if in_fence && !fence_buf.trim().is_empty() {
        blocks.push(MdBlock::CodeBlock(fence_buf.trim_end().to_string()));
    }
    blocks
}

fn spans_to_layout_job(
    spans: &[MdSpan],
    base_size: f32,
    base_color: Color32,
    p: Palette,
) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let prop_font = FontId::proportional(base_size);
    // Match proportional font metrics so inline code shares the exact baseline (consola has extra lineGap).
    let code_fmt = egui::TextFormat {
        font_id: prop_font.clone(),
        color: p.code_fg,
        background: p.code_bg,
        ..Default::default()
    };
    let mut after_code = false;
    for span in spans {
        let lead = if after_code { 1.5 } else { 0.0 };
        match span {
            MdSpan::Plain(t) => {
                job.append(
                    t,
                    lead,
                    egui::TextFormat::simple(prop_font.clone(), base_color),
                );
                after_code = false;
            }
            MdSpan::Bold(t) => {
                job.append(
                    t,
                    lead,
                    egui::TextFormat {
                        font_id: prop_font.clone(),
                        color: p.text_primary,
                        ..Default::default()
                    },
                );
                after_code = false;
            }
            MdSpan::Code(t) => {
                job.append(" ", 1.5, code_fmt.clone());
                job.append(t, 0.0, code_fmt.clone());
                job.append(" ", 0.0, code_fmt.clone());
                after_code = true;
            }
            MdSpan::Link { text, .. } => {
                job.append(
                    text,
                    lead,
                    egui::TextFormat {
                        font_id: prop_font.clone(),
                        color: p.hyperlink,
                        underline: Stroke::new(1.0_f32, p.hyperlink),
                        ..Default::default()
                    },
                );
                after_code = false;
            }
        }
    }
    job
}

fn render_md_spans(
    ui: &mut egui::Ui,
    spans: &[MdSpan],
    base_size: f32,
    base_color: Color32,
    p: Palette,
) {
    let has_links = spans.iter().any(|s| matches!(s, MdSpan::Link { .. }));
    if !has_links {
        let job = spans_to_layout_job(spans, base_size, base_color, p);
        ui.add(egui::Label::new(job).wrap());
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for span in spans {
            match span {
                MdSpan::Plain(t) => {
                    ui.label(RichText::new(t).size(base_size).color(base_color));
                }
                MdSpan::Bold(t) => {
                    ui.label(
                        RichText::new(t)
                            .size(base_size)
                            .strong()
                            .color(p.text_primary),
                    );
                }
                MdSpan::Code(t) => {
                    ui.label(
                        RichText::new(format!(" {t} "))
                            .size(base_size)
                            .background_color(p.code_bg)
                            .color(p.code_fg),
                    );
                }
                MdSpan::Link { text, url } => {
                    ui.hyperlink_to(RichText::new(text).size(base_size).color(p.hyperlink), url);
                }
            }
        }
    });
}

pub fn render_release_notes_cached(
    ui: &mut egui::Ui,
    cache: &mut MdCache,
    notes: &str,
    latest_tag: &str,
    scroll_salt: &str,
    p: Palette,
) {
    render_release_notes_sized(ui, cache, notes, latest_tag, scroll_salt, p, 12.0, 260.0, true);
}

pub fn render_release_notes_sized(
    ui: &mut egui::Ui,
    cache: &mut MdCache,
    notes: &str,
    latest_tag: &str,
    scroll_salt: &str,
    p: Palette,
    base_size: f32,
    max_height: f32,
    auto_shrink_h: bool,
) {
    let trimmed = notes.trim();
    if trimmed.is_empty() {
        return;
    }
    let blocks = cache.get_or_parse(trimmed, latest_tag);
    if blocks.is_empty() {
        return;
    }
    egui::Frame::new()
        .fill(p.bg_card_subtle)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            let inner_w = ui.available_width();
            ui.set_max_width(inner_w);
            egui::ScrollArea::vertical()
                .id_salt(scroll_salt)
                .max_height(max_height)
                .auto_shrink([false, auto_shrink_h])
                .show(ui, |ui| {
                    let scroll_w = (ui.available_width() - 8.0).max(160.0);
                    ui.set_max_width(scroll_w);
                    ui.spacing_mut().item_spacing.y = if base_size >= 13.0 { 6.0 } else { 4.0 };
                    for block in blocks {
                        match block {
                            MdBlock::Heading { level, text } => {
                                ui.add_space(if *level <= 2 { 4.0 } else { 2.0 });
                                let size = match level {
                                    1 => base_size + 2.5,
                                    2 => base_size + 1.5,
                                    _ => base_size,
                                };
                                ui.label(
                                    RichText::new(text)
                                        .size(size)
                                        .strong()
                                        .color(p.text_primary),
                                );
                            }
                            MdBlock::Paragraph(spans) => {
                                render_md_spans(ui, spans, base_size, p.text_primary, p);
                            }
                            MdBlock::Bullet(spans) => {
                                ui.horizontal_top(|ui| {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new("•").size(base_size).color(p.text_muted),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_max_width(ui.available_width());
                                        render_md_spans(ui, spans, base_size, p.text_primary, p);
                                    });
                                });
                            }
                            MdBlock::Numbered { index, spans } => {
                                ui.horizontal_top(|ui| {
                                    ui.add_space(2.0);
                                    ui.label(
                                        RichText::new(format!("{index}."))
                                            .size(base_size)
                                            .color(p.text_muted),
                                    );
                                    ui.vertical(|ui| {
                                        ui.set_max_width(ui.available_width());
                                        render_md_spans(ui, spans, base_size, p.text_primary, p);
                                    });
                                });
                            }
                            MdBlock::Quote(spans) => {
                                egui::Frame::new()
                                    .fill(p.bg_control)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(10, 6))
                                    .show(ui, |ui| {
                                        render_md_spans(
                                            ui,
                                            spans,
                                            (base_size - 0.5).max(11.5),
                                            p.text_muted,
                                            p,
                                        );
                                    });
                            }
                            MdBlock::CodeBlock(code) => {
                                egui::Frame::new()
                                    .fill(p.bg_extreme)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(4))
                                    .inner_margin(egui::Margin::same(6))
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(code)
                                                    .monospace()
                                                    .size((base_size - 1.0).max(11.0))
                                                    .color(p.code_fg),
                                            )
                                            .wrap(),
                                        );
                                    });
                            }
                            MdBlock::Separator => {
                                ui.add_space(2.0);
                                ui.separator();
                                ui.add_space(2.0);
                            }
                        }
                    }
                });
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_release_notes_supports_headings_fences_numbered_and_links() {
        let md = "\
# zapret-lite v1.9.0-beta.2-lite

Вторая бета-версия: `YouTubeThrottle`.

## Что нового

1. Первый пункт.
- Второй пункт с **жирным**.

```powershell
cargo test --lib
```

---

> **AI-Assisted / Vibe-Coded Project**
> Ссылки: [zapret2-gui](https://github.com/mqclass/zapret2-gui)
";
        let mut cache = MdCache::default();
        let blocks = cache.get_or_parse(md, "v1.9.0-beta.2-lite");
        assert!(matches!(blocks[0], MdBlock::Paragraph(_)));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MdBlock::Numbered { index, .. } if index == "1")));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MdBlock::CodeBlock(c) if c.contains("cargo test --lib"))));
        assert!(blocks.iter().any(|b| matches!(b, MdBlock::Separator)));
    }
}

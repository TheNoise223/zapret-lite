use std::path::PathBuf;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Pos2, Rect,
    RichText, Stroke, TextStyle, Vec2,
};

use super::state::ThemeMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub is_dark: bool,
    pub bg_canvas: Color32,
    pub bg_card: Color32,
    pub bg_card_subtle: Color32,
    pub bg_control: Color32,
    pub bg_control_hover: Color32,
    pub bg_control_active: Color32,
    pub bg_extreme: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub ok: Color32,
    pub ok_bg: Color32,
    pub warn: Color32,
    pub warn_bg: Color32,
    pub err: Color32,
    pub err_bg: Color32,
    pub info: Color32,
    pub hyperlink: Color32,
    pub code_bg: Color32,
    pub code_fg: Color32,
}

impl Palette {
    pub const DARK: Palette = Palette {
        is_dark: true,
        bg_canvas: Color32::from_rgb(18, 20, 24),
        bg_card: Color32::from_rgb(26, 29, 35),
        bg_card_subtle: Color32::from_rgb(22, 25, 31),
        bg_control: Color32::from_rgb(33, 37, 45),
        bg_control_hover: Color32::from_rgb(45, 51, 62),
        bg_control_active: Color32::from_rgb(56, 63, 77),
        bg_extreme: Color32::from_rgb(13, 15, 19),
        border: Color32::from_rgb(44, 49, 58),
        border_strong: Color32::from_rgb(64, 71, 84),
        text_primary: Color32::from_rgb(232, 236, 242),
        text_muted: Color32::from_rgb(142, 152, 168),
        accent: Color32::from_rgb(34, 128, 86),
        ok: Color32::from_rgb(52, 211, 153),
        ok_bg: Color32::from_rgb(18, 44, 34),
        warn: Color32::from_rgb(251, 191, 36),
        warn_bg: Color32::from_rgb(50, 38, 16),
        err: Color32::from_rgb(248, 113, 113),
        err_bg: Color32::from_rgb(54, 24, 26),
        info: Color32::from_rgb(147, 197, 253),
        hyperlink: Color32::from_rgb(96, 165, 250),
        code_bg: Color32::from_rgb(38, 43, 54),
        code_fg: Color32::from_rgb(218, 224, 235),
    };

    /// Clean pure-white background with tinted cards, crisp borders, and emerald green accent.
    pub const LIGHT: Palette = Palette {
        is_dark: false,
        bg_canvas: Color32::from_rgb(255, 255, 255),
        bg_card: Color32::from_rgb(238, 241, 245),
        bg_card_subtle: Color32::from_rgb(227, 232, 239),
        bg_control: Color32::from_rgb(255, 255, 255),
        bg_control_hover: Color32::from_rgb(225, 231, 239),
        bg_control_active: Color32::from_rgb(207, 216, 228),
        bg_extreme: Color32::from_rgb(255, 255, 255),
        border: Color32::from_rgb(189, 198, 211),
        border_strong: Color32::from_rgb(142, 155, 176),
        text_primary: Color32::from_rgb(17, 24, 39),
        text_muted: Color32::from_rgb(75, 85, 99),
        accent: Color32::from_rgb(11, 122, 71),
        ok: Color32::from_rgb(11, 122, 71),
        ok_bg: Color32::from_rgb(209, 240, 222),
        warn: Color32::from_rgb(161, 72, 6),
        warn_bg: Color32::from_rgb(254, 240, 199),
        err: Color32::from_rgb(175, 24, 24),
        err_bg: Color32::from_rgb(254, 226, 226),
        info: Color32::from_rgb(29, 78, 216),
        hyperlink: Color32::from_rgb(29, 78, 216),
        code_bg: Color32::from_rgb(226, 231, 238),
        code_fg: Color32::from_rgb(30, 41, 59),
    };

    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::DARK,
            ThemeMode::Light => Self::LIGHT,
            ThemeMode::System => {
                if detect_windows_light_theme().unwrap_or(false) {
                    Self::LIGHT
                } else {
                    Self::DARK
                }
            }
        }
    }
}

#[cfg(windows)]
pub fn detect_windows_light_theme() -> Option<bool> {
    use std::ffi::c_void;
    use std::ptr::null_mut;

    const HKEY_CURRENT_USER: isize = -2147483647;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    const ERROR_SUCCESS: i32 = 0;

    #[link(name = "advapi32")]
    extern "system" {
        fn RegGetValueW(
            hkey: isize,
            subkey: *const u16,
            value: *const u16,
            flags: u32,
            pdw_type: *mut u32,
            pv_data: *mut c_void,
            pcb_data: *mut u32,
        ) -> i32;
    }

    let subkey: Vec<u16> = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let val_name: Vec<u16> = "AppsUseLightTheme"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    let mut val: u32 = 0;
    let mut size: u32 = std::mem::size_of::<u32>() as u32;
    let st = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val_name.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&mut val as *mut u32).cast::<c_void>(),
            &mut size,
        )
    };
    if st == ERROR_SUCCESS {
        Some(val != 0)
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn detect_windows_light_theme() -> Option<bool> {
    None
}

fn fonts_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts")
}

pub fn window_icon_for_palette(is_dark: bool) -> Option<egui::IconData> {
    let bytes: &[u8] = if is_dark {
        include_bytes!("../../app_icon.png")
    } else {
        include_bytes!("../../app_icon_light.png")
    };
    eframe::icon_data::from_png_bytes(bytes).ok()
}

pub fn load_windows_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let dir = fonts_dir();
    if let Ok(bytes) =
        std::fs::read(dir.join("segoeui.ttf")).or_else(|_| std::fs::read(dir.join("arial.ttf")))
    {
        fonts
            .font_data
            .insert("win_ui".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "win_ui".to_owned());
    }
    if let Ok(bytes) = std::fs::read(dir.join("consola.ttf")) {
        fonts
            .font_data
            .insert("win_mono".to_owned(), FontData::from_owned(bytes).into());
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "win_mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub fn apply_palette(ctx: &egui::Context, p: Palette) {
    let mut visuals = if p.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    visuals.window_fill = p.bg_card;
    visuals.panel_fill = p.bg_canvas;
    visuals.extreme_bg_color = p.bg_extreme;
    visuals.faint_bg_color = p.bg_card_subtle;
    visuals.hyperlink_color = p.hyperlink;
    visuals.override_text_color = Some(p.text_primary);
    visuals.widgets.noninteractive.bg_fill = p.bg_card;
    visuals.widgets.noninteractive.weak_bg_fill = p.bg_card;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.inactive.bg_fill = p.bg_control;
    visuals.widgets.inactive.weak_bg_fill = p.bg_control;
    visuals.widgets.inactive.bg_stroke = Stroke::new(
        1.0_f32,
        if p.is_dark { p.border } else { p.border_strong },
    );
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.bg_fill = p.bg_control_hover;
    visuals.widgets.hovered.weak_bg_fill = p.bg_control_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(
        1.2_f32,
        if p.is_dark { p.border_strong } else { p.accent },
    );
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.hovered.expansion = 0.0;
    visuals.widgets.active.bg_fill = p.bg_control_active;
    visuals.widgets.active.weak_bg_fill = p.bg_control_active;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.widgets.active.expansion = 0.0;
    visuals.widgets.open.bg_fill = p.bg_control_active;
    visuals.widgets.open.weak_bg_fill = p.bg_control_active;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.selection.bg_fill = p.accent;
    visuals.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    ctx.set_visuals(visuals);

    ctx.style_mut(|style| {
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.item_spacing = Vec2::new(8.0, 6.0);
        style.spacing.icon_spacing = 7.0;
        style.spacing.button_padding = Vec2::new(10.0, 4.5);
        style.spacing.interact_size = Vec2::new(40.0, 26.0);
        style.text_styles.insert(
            TextStyle::Heading,
            FontId::new(18.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Body,
            FontId::new(13.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Button,
            FontId::new(13.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Small,
            FontId::new(11.5, FontFamily::Proportional),
        );
        style.text_styles.insert(
            TextStyle::Monospace,
            FontId::new(12.5, FontFamily::Monospace),
        );
    });
}

/// Fixed-width table cell that prevents `allocate_ui_with_layout` from shrinking to content width.
pub fn table_cell<R>(
    ui: &mut egui::Ui,
    width: f32,
    height: f32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            add(ui)
        },
    )
    .inner
}

pub fn card<R>(ui: &mut egui::Ui, p: Palette, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let w = ui.available_width();
    egui::Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            let inner_w = (w - 26.0).max(180.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            add(ui)
        })
        .inner
}

/// Full-width alert banner frame matching `card()` width math so right-aligned buttons stay flush.
pub fn alert_frame<R>(
    ui: &mut egui::Ui,
    fg: Color32,
    bg: Color32,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let w = ui.available_width();
    egui::Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(10))
        .show(ui, |ui| {
            let inner_w = (w - 22.0).max(120.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            add(ui)
        })
        .inner
}

/// Alert row with the dismiss button placed first in `right_to_left` so it never shifts inward.
pub fn alert_row_with_hide(
    ui: &mut egui::Ui,
    fg: Color32,
    hide_tooltip: &str,
    body: impl FnOnce(&mut egui::Ui),
) -> bool {
    let mut hide = false;
    ui.horizontal(|ui| {
        warn_triangle(ui, fg);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .button(RichText::new(zapret_lite::i18n::tr("Скрыть", "Hide")).size(12.0))
                .on_hover_text(hide_tooltip)
                .clicked()
            {
                hide = true;
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                body(ui);
            });
        });
    });
    hide
}

/// Vector status dot avoiding missing-glyph boxes across Windows fonts.
pub fn status_dot(ui: &mut egui::Ui, color: Color32, radius: f32) {
    let size = Vec2::splat(radius * 2.0 + 2.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().circle_filled(rect.center(), radius, color);
}

/// Compact vector warning triangle avoiding `⚠` emoji fallback issues.
pub fn warn_triangle(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), egui::Sense::hover());
    let top = Pos2::new(rect.center().x, rect.top() + 1.5);
    let left = Pos2::new(rect.left() + 1.0, rect.bottom() - 1.5);
    let right = Pos2::new(rect.right() - 1.0, rect.bottom() - 1.5);
    let painter = ui.painter();
    painter.add(egui::Shape::convex_polygon(
        vec![top, right, left],
        Color32::TRANSPARENT,
        Stroke::new(1.4_f32, color),
    ));
    let bar_x = rect.center().x;
    painter.line_segment(
        [Pos2::new(bar_x, rect.top() + 5.2), Pos2::new(bar_x, rect.top() + 9.0)],
        Stroke::new(1.4_f32, color),
    );
    painter.circle_filled(Pos2::new(bar_x, rect.bottom() - 3.3), 0.9, color);
}

pub fn badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(11.0).strong().color(fg));
        });
}

/// Consistent rounded toggle button with high-contrast text in both Dark and Light themes
/// (avoids egui's square-cornered `Button::selected` fill and dark-on-accent text).
pub fn toggle_button(
    ui: &mut egui::Ui,
    label: &str,
    selected: bool,
    p: Palette,
) -> egui::Response {
    let text_color = if selected {
        Color32::WHITE
    } else {
        p.text_primary
    };
    let fill = if selected { p.accent } else { p.bg_control };
    let border = if selected {
        p.accent
    } else if p.is_dark {
        p.border
    } else {
        p.border_strong
    };
    ui.add(
        egui::Button::new(RichText::new(label).color(text_color))
            .fill(fill)
            .stroke(Stroke::new(1.0_f32, border))
            .corner_radius(CornerRadius::same(5))
            .min_size(Vec2::new(0.0, 26.0)),
    )
}

pub fn status_pill_sized(
    ui: &mut egui::Ui,
    p: Palette,
    label: &str,
    value: &str,
    dot_color: Color32,
    width: f32,
) {
    egui::Frame::new()
        .fill(p.bg_card_subtle)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            let inner_w = (width - 22.0).max(80.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    status_dot(ui, dot_color, 3.5);
                    ui.label(RichText::new(label).size(11.5).color(p.text_muted));
                });
                ui.add(
                    egui::Label::new(RichText::new(value).size(13.0).strong().color(p.text_primary))
                        .truncate(),
                )
                .on_hover_text(value);
            });
        });
}

/// Checks relative luminance contrast ratio (WCAG) between two colors.
#[cfg(test)]
pub fn contrast_ratio(a: Color32, b: Color32) -> f32 {
    fn lum(c: Color32) -> f32 {
        let ch = |v: u8| {
            let s = v as f32 / 255.0;
            if s <= 0.03928 {
                s / 12.92
            } else {
                ((s + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
    }
    let la = lum(a);
    let lb = lum(b);
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

#[allow(dead_code)]
pub fn _keep_rect(_r: Rect) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_palettes_have_readable_contrast() {
        for p in [Palette::DARK, Palette::LIGHT] {
            assert!(contrast_ratio(p.text_primary, p.bg_card) >= 7.0);
            assert!(contrast_ratio(p.text_muted, p.bg_card) >= 4.0);
            assert!(contrast_ratio(p.err, p.bg_card) >= 4.0);
            assert!(contrast_ratio(p.ok, p.bg_card) >= 3.5);
        }
    }

    #[test]
    fn palette_disables_hover_expansion_and_sets_table_cell_width() {
        let ctx = egui::Context::default();
        apply_palette(&ctx, Palette::DARK);
        let style = ctx.style();
        assert_eq!(style.visuals.widgets.hovered.expansion, 0.0);
        assert_eq!(style.visuals.widgets.active.expansion, 0.0);
        assert!(style.spacing.icon_spacing >= 6.0);

        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
            ..Default::default()
        };
        let mut x0 = 0.0;
        let mut x1 = 0.0;
        let mut x2 = 0.0;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    table_cell(ui, 300.0, 26.0, |ui| {
                        x0 = ui.min_rect().left();
                        ui.label("Spotify");
                    });
                    table_cell(ui, 120.0, 26.0, |ui| {
                        x1 = ui.min_rect().left();
                        let mut b = true;
                        ui.checkbox(&mut b, "");
                    });
                    table_cell(ui, 152.0, 26.0, |ui| {
                        x2 = ui.min_rect().left();
                        let mut b = false;
                        ui.checkbox(&mut b, "");
                    });
                });
            });
        });
        assert!((x1 - x0 - 308.0).abs() < 1.0, "expected x1-x0~=308, got {}", x1 - x0);
        assert!((x2 - x1 - 128.0).abs() < 1.0, "expected x2-x1~=128, got {}", x2 - x1);
    }
}

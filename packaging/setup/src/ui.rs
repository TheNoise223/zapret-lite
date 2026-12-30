use std::collections::BTreeSet;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::Mutex;

use crate::{is_en, set_en, tr, wide, APP_VERSION, CATALOG_ADDONS};

#[derive(Clone, Copy)]
struct SetupPalette {
    is_dark: bool,
    bg_canvas: u32,
    bg_card: u32,
    bg_card_hover: u32,
    bg_control: u32,
    bg_control_hover: u32,
    border: u32,
    border_strong: u32,
    text_primary: u32,
    text_muted: u32,
    accent: u32,
    accent_hover: u32,
    accent_pressed: u32,
    badge_bg: u32,
    badge_fg: u32,
    err: u32,
}

const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    (r as u32) | ((g as u32) << 8) | ((b as u32) << 16)
}

const DARK_PAL: SetupPalette = SetupPalette {
    is_dark: true,
    bg_canvas: rgb(18, 20, 24),
    bg_card: rgb(26, 29, 35),
    bg_card_hover: rgb(32, 37, 45),
    bg_control: rgb(33, 37, 45),
    bg_control_hover: rgb(45, 51, 62),
    border: rgb(44, 49, 58),
    border_strong: rgb(68, 76, 92),
    text_primary: rgb(232, 236, 242),
    text_muted: rgb(142, 152, 168),
    accent: rgb(34, 128, 86),
    accent_hover: rgb(42, 150, 102),
    accent_pressed: rgb(26, 104, 69),
    badge_bg: rgb(18, 44, 34),
    badge_fg: rgb(52, 211, 153),
    err: rgb(248, 113, 113),
};

const LIGHT_PAL: SetupPalette = SetupPalette {
    is_dark: false,
    bg_canvas: rgb(255, 255, 255),
    bg_card: rgb(238, 241, 245),
    bg_card_hover: rgb(228, 233, 240),
    bg_control: rgb(255, 255, 255),
    bg_control_hover: rgb(225, 231, 239),
    border: rgb(189, 198, 211),
    border_strong: rgb(142, 155, 176),
    text_primary: rgb(17, 24, 39),
    text_muted: rgb(75, 85, 99),
    accent: rgb(11, 122, 71),
    accent_hover: rgb(14, 146, 86),
    accent_pressed: rgb(9, 98, 57),
    badge_bg: rgb(209, 240, 222),
    badge_fg: rgb(11, 122, 71),
    err: rgb(175, 24, 24),
};

pub struct DialogResult {
    pub target_dir: PathBuf,
    pub selected_addons: BTreeSet<String>,
    pub create_shortcut: bool,
    pub launch_after: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Hit {
    None,
    Lang,
    Browse,
    Addon(usize),
    Shortcut,
    Launch,
    Install,
    Cancel,
}

#[derive(Clone, Copy, Default)]
struct Rect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl Rect {
    const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
    fn width(&self) -> i32 {
        self.right - self.left
    }
    fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

struct Layout {
    client_w: i32,
    client_h: i32,
    header_h: i32,
    icon_rect: Rect,
    lang_btn: Rect,
    folder_card: Rect,
    edit_frame: Rect,
    edit_inner: Rect,
    browse_btn: Rect,
    addon_title_y: i32,
    addon_cards: Vec<Rect>,
    footer_y: i32,
    shortcut_chk: Rect,
    launch_chk: Rect,
    cancel_btn: Rect,
    install_btn: Rect,
}

impl Layout {
    fn compute(s: impl Fn(i32) -> i32) -> Self {
        let client_w = s(548);
        let pad = s(22);
        let card_w = client_w - pad * 2;
        let header_h = s(76);
        let icon_rect = Rect::new(pad, s(20), s(36), s(36));
        let lang_btn = Rect::new(client_w - pad - s(48), s(24), s(48), s(28));

        let folder_y = header_h + s(16);
        let folder_h = s(98);
        let folder_card = Rect::new(pad, folder_y, card_w, folder_h);
        let browse_w = s(96);
        let browse_h = s(32);
        let edit_h = s(32);
        let row_y = folder_y + s(34);
        let edit_w = card_w - s(28) - browse_w - s(10);
        let edit_frame = Rect::new(pad + s(14), row_y, edit_w, edit_h);
        let edit_inner = Rect::new(
            edit_frame.left + s(9),
            edit_frame.top + s(6),
            (edit_frame.width() - s(18)).max(s(80)),
            edit_frame.height() - s(12),
        );
        let browse_btn = Rect::new(edit_frame.right + s(10), row_y, browse_w, browse_h);

        let addon_title_y = folder_card.bottom + s(16);
        let mut cy = addon_title_y + s(24);
        let addon_h = s(52);
        let addon_gap = s(8);
        let mut addon_cards = Vec::with_capacity(CATALOG_ADDONS.len());
        for _ in CATALOG_ADDONS {
            addon_cards.push(Rect::new(pad, cy, card_w, addon_h));
            cy += addon_h + addon_gap;
        }

        let footer_y = cy + s(8);
        let footer_h = s(92);
        let client_h = footer_y + footer_h;

        let shortcut_chk = Rect::new(pad, footer_y + s(14), s(265), s(22));
        let launch_chk = Rect::new(pad + s(275), footer_y + s(14), s(230), s(22));

        let btn_h = s(34);
        let btn_y = footer_y + s(44);
        let install_w = s(128);
        let cancel_w = s(98);
        let install_btn = Rect::new(client_w - pad - install_w, btn_y, install_w, btn_h);
        let cancel_btn = Rect::new(install_btn.left - s(10) - cancel_w, btn_y, cancel_w, btn_h);

        Self {
            client_w,
            client_h,
            header_h,
            icon_rect,
            lang_btn,
            folder_card,
            edit_frame,
            edit_inner,
            browse_btn,
            addon_title_y,
            addon_cards,
            footer_y,
            shortcut_chk,
            launch_chk,
            cancel_btn,
            install_btn,
        }
    }

    fn hit_test(&self, x: i32, y: i32) -> Hit {
        if self.lang_btn.contains(x, y) {
            return Hit::Lang;
        }
        if self.browse_btn.contains(x, y) {
            return Hit::Browse;
        }
        if self.install_btn.contains(x, y) {
            return Hit::Install;
        }
        if self.cancel_btn.contains(x, y) {
            return Hit::Cancel;
        }
        if self.shortcut_chk.contains(x, y) {
            return Hit::Shortcut;
        }
        if self.launch_chk.contains(x, y) {
            return Hit::Launch;
        }
        for (i, r) in self.addon_cards.iter().enumerate() {
            if r.contains(x, y) {
                return Hit::Addon(i);
            }
        }
        Hit::None
    }
}

struct State {
    pal: SetupPalette,
    dpi: i32,
    layout: Layout,
    hwnd: isize,
    edit_hwnd: isize,
    h_icon: isize,
    font_title: isize,
    font_section: isize,
    font_body: isize,
    font_bold: isize,
    font_small: isize,
    edit_brush: isize,
    hover: Hit,
    pressed: Hit,
    tracking_mouse: bool,
    target_raw: String,
    target_valid: Result<PathBuf, &'static str>,
    is_update: bool,
    selected: BTreeSet<String>,
    create_shortcut: bool,
    launch_after: bool,
    accepted: bool,
    updating_edit: bool,
    explicit_enable: BTreeSet<String>,
    explicit_disable: BTreeSet<String>,
    reload_selection: fn(&Path, &BTreeSet<String>, &BTreeSet<String>) -> BTreeSet<String>,
}

impl State {
    fn s(&self, px: i32) -> i32 {
        (px * self.dpi + 48) / 96
    }

    fn refresh_target_status(&mut self) {
        self.target_valid = validate_install_dir(&self.target_raw);
        self.is_update = match &self.target_valid {
            Ok(p) => p.join("zapret-lite.exe").is_file(),
            Err(_) => false,
        };
    }

    fn apply_dir_from_browse(&mut self, picked: PathBuf) {
        let normalized = normalize_selected_dir(&picked);
        self.target_raw = normalized.to_string_lossy().to_string();
        self.refresh_target_status();
        self.selected = (self.reload_selection)(
            &normalized,
            &self.explicit_enable,
            &self.explicit_disable,
        );
        self.updating_edit = true;
        let w = wide(&self.target_raw);
        unsafe {
            let _ = SetWindowTextW(self.edit_hwnd as *mut c_void, w.as_ptr());
        }
        self.updating_edit = false;
    }
}

static UI_STATE: Mutex<Option<State>> = Mutex::new(None);

/// Validates an installation directory entered by the user.
pub fn validate_install_dir(raw: &str) -> Result<PathBuf, &'static str> {
    let trimmed = raw.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return Err(tr(
            "Укажите папку установки.",
            "Please enter an install folder.",
        ));
    }
    let norm = trimmed.replace('/', "\\");
    let bytes = norm.as_bytes();
    let has_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && bytes[2] == b'\\';
    let is_unc = norm.starts_with(r"\\") && norm.len() > 3;
    if !has_drive && !is_unc {
        return Err(tr(
            "Нужен полный путь (например, C:\\Program Files\\zapret-lite).",
            "Enter a full path (e.g., C:\\Program Files\\zapret-lite).",
        ));
    }
    let tail = if has_drive { &norm[3..] } else { &norm[2..] };
    if tail
        .chars()
        .any(|c| matches!(c, '<' | '>' | '"' | '|' | '?' | '*' | ':') || c.is_control())
    {
        return Err(tr(
            "Путь содержит недопустимые символы.",
            "The path contains invalid characters.",
        ));
    }
    let cleaned = if norm.len() > 3 {
        norm.trim_end_matches('\\').to_string()
    } else {
        norm
    };
    Ok(PathBuf::from(cleaned))
}

/// Appends `zapret-lite` when the user picks a bare drive root like `D:\`.
pub fn normalize_selected_dir(picked: &Path) -> PathBuf {
    let s = picked.to_string_lossy().replace('/', "\\");
    let bytes = s.as_bytes();
    if (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || (bytes.len() == 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\')
    {
        return PathBuf::from(format!("{}\\zapret-lite", s.trim_end_matches('\\')));
    }
    picked.to_path_buf()
}

fn detect_dark_theme() -> bool {
    const HKEY_CURRENT_USER: isize = -2147483647;
    const RRF_RT_REG_DWORD: u32 = 0x0000_0010;
    let subkey = wide(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let val = wide("AppsUseLightTheme");
    let mut data: u32 = 0;
    let mut size: u32 = 4;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            val.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            &mut data as *mut u32 as *mut c_void,
            &mut size,
        )
    };
    if rc == 0 {
        data == 0
    } else {
        true
    }
}

fn get_system_dpi() -> i32 {
    unsafe {
        let hdc = GetDC(null_mut());
        if hdc.is_null() {
            return 96;
        }
        let dpi = GetDeviceCaps(hdc, 90); // LOGPIXELSY
        let _ = ReleaseDC(null_mut(), hdc);
        if dpi >= 96 {
            dpi
        } else {
            96
        }
    }
}

unsafe fn make_font(dpi: i32, pt_x10: i32, weight: i32) -> isize {
    let height = -((pt_x10 * dpi + 360) / 720);
    let face = wide("Segoe UI");
    CreateFontW(
        height,
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        1, // DEFAULT_CHARSET
        0,
        0,
        5, // CLEARTYPE_QUALITY
        0,
        face.as_ptr(),
    ) as isize
}

unsafe fn fill_round_rect(
    hdc: *mut c_void,
    r: Rect,
    radius: i32,
    fill: u32,
    border: u32,
    border_w: i32,
) {
    let brush = CreateSolidBrush(fill);
    let pen = if border_w > 0 {
        CreatePen(0, border_w, border)
    } else {
        CreatePen(5, 0, 0) // PS_NULL
    };
    let old_b = SelectObject(hdc, brush);
    let old_p = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, r.left, r.top, r.right, r.bottom, radius, radius);
    let _ = SelectObject(hdc, old_b);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);
}

unsafe fn fill_rect(hdc: *mut c_void, r: Rect, color: u32) {
    let wr = WinRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    };
    let brush = CreateSolidBrush(color);
    let _ = FillRect(hdc, &wr, brush);
    let _ = DeleteObject(brush);
}

unsafe fn draw_line(hdc: *mut c_void, x1: i32, y1: i32, x2: i32, y2: i32, color: u32, width: i32) {
    let pen = CreatePen(0, width, color);
    let old_p = SelectObject(hdc, pen);
    let _ = MoveToEx(hdc, x1, y1, null_mut());
    let _ = LineTo(hdc, x2, y2);
    let _ = SelectObject(hdc, old_p);
    let _ = DeleteObject(pen);
}

unsafe fn draw_text_rect(
    hdc: *mut c_void,
    text: &str,
    r: Rect,
    font: isize,
    color: u32,
    flags: u32,
) {
    let old_f = SelectObject(hdc, font as *mut c_void);
    let _ = SetTextColor(hdc, color);
    let _ = SetBkMode(hdc, 1); // TRANSPARENT
    let mut wr = WinRect {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    };
    let mut w = text.encode_utf16().collect::<Vec<u16>>();
    let _ = DrawTextW(hdc, w.as_mut_ptr(), w.len() as i32, &mut wr, flags);
    let _ = SelectObject(hdc, old_f);
}

unsafe fn draw_checkbox(
    hdc: *mut c_void,
    x: i32,
    y: i32,
    size: i32,
    checked: bool,
    pal: SetupPalette,
    rad: i32,
    stroke_w: i32,
) {
    let r = Rect::new(x, y, size, size);
    if checked {
        fill_round_rect(hdc, r, rad, pal.accent, pal.accent, 1);
        let p1x = x + size * 24 / 100;
        let p1y = y + size * 52 / 100;
        let p2x = x + size * 43 / 100;
        let p2y = y + size * 71 / 100;
        let p3x = x + size * 77 / 100;
        let p3y = y + size * 31 / 100;
        let pen = CreatePen(0, stroke_w.max(2), rgb(255, 255, 255));
        let old_p = SelectObject(hdc, pen);
        let _ = MoveToEx(hdc, p1x, p1y, null_mut());
        let _ = LineTo(hdc, p2x, p2y);
        let _ = LineTo(hdc, p3x, p3y);
        let _ = SelectObject(hdc, old_p);
        let _ = DeleteObject(pen);
    } else {
        fill_round_rect(hdc, r, rad, pal.bg_control, pal.border_strong, 1);
    }
}

unsafe fn paint(hwnd: *mut c_void, st: &State) {
    let mut ps = PaintStruct::default();
    let dc = BeginPaint(hwnd, &mut ps);
    if dc.is_null() {
        return;
    }

    let w = st.layout.client_w;
    let h = st.layout.client_h;
    let mem_dc = CreateCompatibleDC(dc);
    let mem_bmp = CreateCompatibleBitmap(dc, w, h);
    let old_bmp = SelectObject(mem_dc, mem_bmp);
    let pal = st.pal;
    let s = |px| st.s(px);
    let dt_left_vc = 0x0000_0000 | 0x0000_0004 | 0x0000_0020; // DT_LEFT | DT_VCENTER | DT_SINGLELINE
    let dt_center = 0x0000_0001 | 0x0000_0004 | 0x0000_0020; // DT_CENTER | DT_VCENTER | DT_SINGLELINE
    let dt_ellipsis = dt_left_vc | 0x0000_8000; // DT_END_ELLIPSIS

    // 1. Canvas + Header
    fill_rect(mem_dc, Rect::new(0, 0, w, h), pal.bg_canvas);
    fill_rect(mem_dc, Rect::new(0, 0, w, st.layout.header_h), pal.bg_card);
    draw_line(mem_dc, 0, st.layout.header_h, w, st.layout.header_h, pal.border, 1);

    if st.h_icon != 0 {
        let _ = DrawIconEx(
            mem_dc,
            st.layout.icon_rect.left,
            st.layout.icon_rect.top,
            st.h_icon as *mut c_void,
            st.layout.icon_rect.width(),
            st.layout.icon_rect.height(),
            0,
            null_mut(),
            0x0003, // DI_NORMAL
        );
    }

    let title_x = st.layout.icon_rect.right + s(12);
    let mut title_calc = WinRect {
        left: title_x,
        top: s(16),
        right: title_x + s(240),
        bottom: s(44),
    };
    let mut title_w_buf = "zapret-lite".encode_utf16().collect::<Vec<u16>>();
    let old_f = SelectObject(mem_dc, st.font_title as *mut c_void);
    let _ = DrawTextW(
        mem_dc,
        title_w_buf.as_mut_ptr(),
        title_w_buf.len() as i32,
        &mut title_calc,
        dt_left_vc | 0x0000_0400, // DT_CALCRECT
    );
    let _ = SelectObject(mem_dc, old_f);
    let title_w = (title_calc.right - title_calc.left).max(s(80));
    draw_text_rect(
        mem_dc,
        "zapret-lite",
        Rect::new(title_x, s(16), title_w + s(4), s(28)),
        st.font_title,
        pal.text_primary,
        dt_left_vc,
    );

    let badge_text = format!("v{APP_VERSION}");
    let badge_w = s(56);
    let badge_r = Rect::new(title_x + title_w + s(10), s(20), badge_w, s(21));
    fill_round_rect(mem_dc, badge_r, s(8), pal.badge_bg, pal.badge_bg, 0);
    draw_text_rect(mem_dc, &badge_text, badge_r, st.font_small, pal.badge_fg, dt_center);

    draw_text_rect(
        mem_dc,
        tr("Установка и обновление", "Setup & Update"),
        Rect::new(title_x, s(43), s(280), s(18)),
        st.font_small,
        pal.text_muted,
        dt_left_vc,
    );

    // Language toggle pill
    let lang_fill = if st.hover == Hit::Lang {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };
    fill_round_rect(mem_dc, st.layout.lang_btn, s(8), lang_fill, pal.border_strong, 1);
    draw_text_rect(
        mem_dc,
        if is_en() { "RU" } else { "EN" },
        st.layout.lang_btn,
        st.font_bold,
        pal.text_primary,
        dt_center,
    );

    // 2. Install folder card
    let fc = st.layout.folder_card;
    fill_round_rect(mem_dc, fc, s(10), pal.bg_card, pal.border, 1);
    draw_text_rect(
        mem_dc,
        tr("Папка установки", "Install folder"),
        Rect::new(fc.left + s(14), fc.top + s(10), fc.width() - s(28), s(20)),
        st.font_section,
        pal.text_primary,
        dt_left_vc,
    );

    // Rounded background & border behind native EDIT control
    let ef = st.layout.edit_frame;
    let ef_border = if st.target_valid.is_err() {
        pal.err
    } else {
        pal.border_strong
    };
    fill_round_rect(mem_dc, ef, s(8), pal.bg_control, ef_border, 1);

    // Browse button
    let br_fill = if st.hover == Hit::Browse {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };
    fill_round_rect(mem_dc, st.layout.browse_btn, s(8), br_fill, pal.border_strong, 1);
    draw_text_rect(
        mem_dc,
        tr("Обзор...", "Browse..."),
        st.layout.browse_btn,
        st.font_body,
        pal.text_primary,
        dt_center,
    );

    let (hint_text, hint_color) = match &st.target_valid {
        Err(msg) => (*msg, pal.err),
        Ok(_) if st.is_update => (
            tr(
                "Найдена существующая установка — настройки и списки сохранятся.",
                "Existing installation detected — settings and user lists are preserved.",
            ),
            pal.badge_fg,
        ),
        Ok(_) => (
            tr("Новая установка.", "Fresh installation."),
            pal.text_muted,
        ),
    };
    draw_text_rect(
        mem_dc,
        hint_text,
        Rect::new(fc.left + s(14), ef.bottom + s(6), fc.width() - s(28), s(18)),
        st.font_small,
        hint_color,
        dt_ellipsis,
    );

    // 3. Optional settings & add-ons cards
    draw_text_rect(
        mem_dc,
        tr(
            "Дополнительные настройки и модули",
            "Optional settings & modules",
        ),
        Rect::new(s(22), st.layout.addon_title_y, w - s(44), s(20)),
        st.font_section,
        pal.text_primary,
        dt_left_vc,
    );

    for (idx, addon) in CATALOG_ADDONS.iter().enumerate() {
        let cr = st.layout.addon_cards[idx];
        let checked = st.selected.contains(addon.id);
        let hovered = st.hover == Hit::Addon(idx);
        let fill = if hovered {
            pal.bg_card_hover
        } else {
            pal.bg_card
        };
        let border = if checked {
            pal.accent
        } else if hovered {
            pal.border_strong
        } else {
            pal.border
        };
        fill_round_rect(mem_dc, cr, s(10), fill, border, 1);

        let chk_sz = s(18);
        draw_checkbox(
            mem_dc,
            cr.left + s(14),
            cr.top + (cr.height() - chk_sz) / 2,
            chk_sz,
            checked,
            pal,
            s(6),
            s(2),
        );

        let tx = cr.left + s(14) + chk_sz + s(12);
        let tw = cr.right - s(14) - tx;
        let title = if is_en() { addon.title_en } else { addon.title };
        let desc = if is_en() {
            addon.description_en
        } else {
            addon.description
        };
        draw_text_rect(
            mem_dc,
            title,
            Rect::new(tx, cr.top + s(7), tw, s(20)),
            st.font_bold,
            pal.text_primary,
            dt_ellipsis,
        );
        draw_text_rect(
            mem_dc,
            desc,
            Rect::new(tx, cr.top + s(27), tw, s(18)),
            st.font_small,
            pal.text_muted,
            dt_ellipsis,
        );
    }

    // 4. Footer
    draw_line(mem_dc, 0, st.layout.footer_y, w, st.layout.footer_y, pal.border, 1);
    let chk_sm = s(16);

    draw_checkbox(
        mem_dc,
        st.layout.shortcut_chk.left,
        st.layout.shortcut_chk.top + s(3),
        chk_sm,
        st.create_shortcut,
        pal,
        s(5),
        s(2),
    );
    draw_text_rect(
        mem_dc,
        tr("Ярлык в меню «Пуск»", "Start Menu shortcut"),
        Rect::new(
            st.layout.shortcut_chk.left + chk_sm + s(8),
            st.layout.shortcut_chk.top,
            st.layout.shortcut_chk.width() - chk_sm - s(8),
            st.layout.shortcut_chk.height(),
        ),
        st.font_small,
        pal.text_primary,
        dt_left_vc,
    );

    draw_checkbox(
        mem_dc,
        st.layout.launch_chk.left,
        st.layout.launch_chk.top + s(3),
        chk_sm,
        st.launch_after,
        pal,
        s(5),
        s(2),
    );
    draw_text_rect(
        mem_dc,
        tr("Запустить после установки", "Launch after install"),
        Rect::new(
            st.layout.launch_chk.left + chk_sm + s(8),
            st.layout.launch_chk.top,
            st.layout.launch_chk.width() - chk_sm - s(8),
            st.layout.launch_chk.height(),
        ),
        st.font_small,
        pal.text_primary,
        dt_left_vc,
    );

    // Cancel button
    let cancel_fill = if st.hover == Hit::Cancel {
        pal.bg_control_hover
    } else {
        pal.bg_control
    };
    fill_round_rect(mem_dc, st.layout.cancel_btn, s(8), cancel_fill, pal.border_strong, 1);
    draw_text_rect(
        mem_dc,
        tr("Отмена", "Cancel"),
        st.layout.cancel_btn,
        st.font_body,
        pal.text_primary,
        dt_center,
    );

    // Primary Install/Update button
    let can_install = st.target_valid.is_ok();
    let inst_fill = if !can_install {
        pal.bg_control
    } else if st.pressed == Hit::Install {
        pal.accent_pressed
    } else if st.hover == Hit::Install {
        pal.accent_hover
    } else {
        pal.accent
    };
    let inst_border = if can_install { inst_fill } else { pal.border };
    let inst_fg = if can_install {
        rgb(255, 255, 255)
    } else {
        pal.text_muted
    };
    fill_round_rect(mem_dc, st.layout.install_btn, s(8), inst_fill, inst_border, 1);
    let inst_label = if st.is_update {
        tr("Обновить", "Update")
    } else {
        tr("Установить", "Install")
    };
    draw_text_rect(mem_dc, inst_label, st.layout.install_btn, st.font_bold, inst_fg, dt_center);

    let _ = BitBlt(dc, 0, 0, w, h, mem_dc, 0, 0, 0x00CC_0020); // SRCCOPY
    let _ = SelectObject(mem_dc, old_bmp);
    let _ = DeleteObject(mem_bmp);
    let _ = DeleteDC(mem_dc);
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn browse_callback(
    hwnd: *mut c_void,
    msg: u32,
    _lp: isize,
    data: isize,
) -> i32 {
    if msg == 1 && data != 0 {
        // BFFM_INITIALIZED -> BFFM_SETSELECTIONW (0x467)
        let _ = SendMessageW(hwnd, 0x0467, 1, data);
    }
    0
}

fn browse_for_folder(owner: *mut c_void, initial: &str) -> Option<PathBuf> {
    let init_w = wide(initial.trim().trim_end_matches('\\'));
    let title_w = wide(tr(
        "Выберите папку для установки zapret-lite:",
        "Select installation folder for zapret-lite:",
    ));
    unsafe {
        let _ = CoInitializeEx(null_mut(), 0x2); // COINIT_APARTMENTTHREADED
        let bi = BrowseInfoW {
            hwnd_owner: owner,
            pidl_root: null(),
            psz_display_name: null_mut(),
            lpsz_title: title_w.as_ptr(),
            ul_flags: 0x0001 | 0x0040 | 0x0010, // RETURNONLYFSDIRS | NEWDIALOGSTYLE | EDITBOX
            lpfn: Some(browse_callback),
            l_param: init_w.as_ptr() as isize,
            i_image: 0,
        };
        let pidl = SHBrowseForFolderW(&bi);
        if pidl.is_null() {
            return None;
        }
        let mut buf = [0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, buf.as_mut_ptr()) != 0;
        CoTaskMemFree(pidl);
        if !ok {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let path_str = String::from_utf16_lossy(&buf[..len]);
        if path_str.is_empty() {
            None
        } else {
            Some(PathBuf::from(path_str))
        }
    }
}

fn read_edit_text(edit: *mut c_void) -> String {
    unsafe {
        let len = GetWindowTextLengthW(edit);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let copied = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..copied.max(0) as usize])
    }
}

fn handle_install_click(hwnd: *mut c_void) {
    let valid_or_err = {
        let Ok(mut guard) = UI_STATE.lock() else {
            return;
        };
        let Some(st) = guard.as_mut() else {
            return;
        };
        st.refresh_target_status();
        match &st.target_valid {
            Ok(_) => {
                st.accepted = true;
                Ok(())
            }
            Err(e) => Err(*e),
        }
    };
    match valid_or_err {
        Ok(()) => unsafe {
            let _ = DestroyWindow(hwnd);
        },
        Err(msg) => unsafe {
            let t = wide(msg);
            let c = wide(tr("zapret-lite — папка установки", "zapret-lite — Install folder"));
            let _ = MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), 0x0000_0030);
            let _ = InvalidateRect(hwnd, null(), 0);
        },
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: *mut c_void,
    msg: u32,
    wp: usize,
    lp: isize,
) -> isize {
    const WM_DESTROY: u32 = 0x0002;
    const WM_PAINT: u32 = 0x000F;
    const WM_CLOSE: u32 = 0x0010;
    const WM_ERASEBKGND: u32 = 0x0014;
    const WM_KEYDOWN: u32 = 0x0100;
    const WM_COMMAND: u32 = 0x0111;
    const WM_CTLCOLOREDIT: u32 = 0x0133;
    const WM_MOUSEMOVE: u32 = 0x0200;
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_MOUSELEAVE: u32 = 0x02A3;
    const EN_CHANGE: usize = 0x0300;
    const ID_EDIT_PATH: usize = 3001;

    match msg {
        WM_ERASEBKGND => return 1,
        WM_PAINT => {
            if let Ok(guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_ref() {
                    paint(hwnd, st);
                    return 0;
                }
            }
        }
        WM_CTLCOLOREDIT => {
            if let Ok(guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_ref() {
                    let hdc = wp as *mut c_void;
                    let _ = SetTextColor(hdc, st.pal.text_primary);
                    let _ = SetBkColor(hdc, st.pal.bg_control);
                    return st.edit_brush;
                }
            }
        }
        WM_COMMAND => {
            let id = wp & 0xFFFF;
            let code = (wp >> 16) & 0xFFFF;
            if id == ID_EDIT_PATH && code == EN_CHANGE {
                let text = read_edit_text(lp as *mut c_void);
                let changed = if let Ok(mut guard) = UI_STATE.lock() {
                    if let Some(st) = guard.as_mut() {
                        if st.updating_edit {
                            false
                        } else {
                            st.target_raw = text;
                            st.refresh_target_status();
                            true
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                if changed {
                    let _ = InvalidateRect(hwnd, null(), 0);
                }
                return 0;
            }
        }
        WM_MOUSEMOVE => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let (need_paint, need_track) = if let Ok(mut guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    let h = st.layout.hit_test(x, y);
                    let changed = h != st.hover;
                    st.hover = h;
                    let track = !st.tracking_mouse;
                    st.tracking_mouse = true;
                    (changed, track)
                } else {
                    (false, false)
                }
            } else {
                (false, false)
            };
            if need_track {
                let mut tme = TrackMouseEventStruct {
                    cb_size: std::mem::size_of::<TrackMouseEventStruct>() as u32,
                    dw_flags: 0x0000_0002, // TME_LEAVE
                    hwnd_track: hwnd,
                    dw_hover_time: 0,
                };
                let _ = TrackMouseEvent(&mut tme);
            }
            if need_paint {
                let _ = InvalidateRect(hwnd, null(), 0);
            }
            return 0;
        }
        WM_MOUSELEAVE => {
            let changed = if let Ok(mut guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    st.tracking_mouse = false;
                    let c = st.hover != Hit::None;
                    st.hover = Hit::None;
                    st.pressed = Hit::None;
                    c
                } else {
                    false
                }
            } else {
                false
            };
            if changed {
                let _ = InvalidateRect(hwnd, null(), 0);
            }
            return 0;
        }
        WM_LBUTTONDOWN => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let hit = if let Ok(mut guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    let h = st.layout.hit_test(x, y);
                    st.pressed = h;
                    h
                } else {
                    Hit::None
                }
            } else {
                Hit::None
            };
            if hit != Hit::None {
                let _ = SetFocus(hwnd);
                let _ = InvalidateRect(hwnd, null(), 0);
            }
            return 0;
        }
        WM_LBUTTONUP => {
            let x = (lp & 0xFFFF) as i16 as i32;
            let y = ((lp >> 16) & 0xFFFF) as i16 as i32;
            let action = if let Ok(mut guard) = UI_STATE.lock() {
                if let Some(st) = guard.as_mut() {
                    let up = st.layout.hit_test(x, y);
                    let act = if up == st.pressed { up } else { Hit::None };
                    st.pressed = Hit::None;
                    match act {
                        Hit::Lang => {
                            set_en(!is_en());
                            let t = wide(tr("Установка zapret-lite", "zapret-lite Setup"));
                            let _ = SetWindowTextW(hwnd, t.as_ptr());
                        }
                        Hit::Addon(i) => {
                            if let Some(addon) = CATALOG_ADDONS.get(i) {
                                if !st.selected.remove(addon.id) {
                                    st.selected.insert(addon.id.to_string());
                                }
                            }
                        }
                        Hit::Shortcut => st.create_shortcut = !st.create_shortcut,
                        Hit::Launch => st.launch_after = !st.launch_after,
                        _ => {}
                    }
                    act
                } else {
                    Hit::None
                }
            } else {
                Hit::None
            };

            match action {
                Hit::Browse => {
                    let cur = UI_STATE
                        .lock()
                        .ok()
                        .and_then(|g| g.as_ref().map(|s| s.target_raw.clone()))
                        .unwrap_or_default();
                    if let Some(picked) = browse_for_folder(hwnd, &cur) {
                        if let Ok(mut guard) = UI_STATE.lock() {
                            if let Some(st) = guard.as_mut() {
                                st.apply_dir_from_browse(picked);
                            }
                        }
                    }
                }
                Hit::Install => {
                    handle_install_click(hwnd);
                    return 0;
                }
                Hit::Cancel => {
                    let _ = DestroyWindow(hwnd);
                    return 0;
                }
                _ => {}
            }
            let _ = InvalidateRect(hwnd, null(), 0);
            return 0;
        }
        WM_KEYDOWN => {
            if wp == 0x1B {
                // VK_ESCAPE
                let _ = DestroyWindow(hwnd);
                return 0;
            }
            if wp == 0x0D {
                // VK_RETURN
                handle_install_click(hwnd);
                return 0;
            }
        }
        WM_CLOSE => {
            let _ = DestroyWindow(hwnd);
            return 0;
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

pub fn show_installer_dialog(
    initial_dir: &Path,
    initial_selected: &BTreeSet<String>,
    initial_shortcut: bool,
    initial_launch: bool,
    explicit_enable: &BTreeSet<String>,
    explicit_disable: &BTreeSet<String>,
    reload_selection: fn(&Path, &BTreeSet<String>, &BTreeSet<String>) -> BTreeSet<String>,
) -> Option<DialogResult> {
    let is_dark = detect_dark_theme();
    let pal = if is_dark { DARK_PAL } else { LIGHT_PAL };
    let dpi = get_system_dpi();
    let scale = |px: i32| (px * dpi + 48) / 96;
    let layout = Layout::compute(scale);

    let hinst = unsafe { GetModuleHandleW(null()) };
    let cls_name = wide("ZapretLiteModernSetup");
    let wc = WndClassW {
        style: 0x0002 | 0x0001, // CS_HREDRAW | CS_VREDRAW
        lpfn_wnd_proc: Some(wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: hinst,
        h_icon: unsafe {
            LoadImageW(
                hinst,
                (if is_dark { 1 } else { 2 }) as *const u16,
                1, // IMAGE_ICON
                scale(36),
                scale(36),
                0,
            )
        },
        h_cursor: unsafe { LoadCursorW(null_mut(), 32512 as *const u16) },
        hbr_background: null_mut(),
        lpsz_menu_name: null(),
        lpsz_class_name: cls_name.as_ptr(),
    };
    unsafe {
        let _ = RegisterClassW(&wc);
    }

    let style = 0x0000_0000 | 0x00C0_0000 | 0x0008_0000 | 0x0002_0000; // OVERLAPPED | CAPTION | SYSMENU | MINIMIZEBOX
    let mut adj = WinRect {
        left: 0,
        top: 0,
        right: layout.client_w,
        bottom: layout.client_h,
    };
    unsafe {
        let _ = AdjustWindowRectEx(&mut adj, style, 0, 0);
    }
    let win_w = adj.right - adj.left;
    let win_h = adj.bottom - adj.top;
    let screen_w = unsafe { GetSystemMetrics(0) };
    let screen_h = unsafe { GetSystemMetrics(1) };
    let x = ((screen_w - win_w) / 2).max(0);
    let y = ((screen_h - win_h) / 2).max(0);

    let (font_title, font_section, font_body, font_bold, font_small, edit_brush) = unsafe {
        (
            make_font(dpi, 155, 700),
            make_font(dpi, 100, 600),
            make_font(dpi, 95, 400),
            make_font(dpi, 95, 600),
            make_font(dpi, 85, 400),
            CreateSolidBrush(pal.bg_control) as isize,
        )
    };

    let target_raw = initial_dir.to_string_lossy().to_string();
    let target_valid = validate_install_dir(&target_raw);
    let is_update = target_valid
        .as_ref()
        .map_or(false, |p| p.join("zapret-lite.exe").is_file());

    let title_w = wide(tr("Установка zapret-lite", "zapret-lite Setup"));
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title_w.as_ptr(),
            style,
            x,
            y,
            win_w,
            win_h,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        )
    };
    if hwnd.is_null() {
        return None;
    }

    // Match Windows 10/11 title bar to installer theme.
    let dark_val: i32 = if is_dark { 1 } else { 0 };
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            20, // DWMWA_USE_IMMERSIVE_DARK_MODE
            &dark_val as *const i32 as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
    }

    let edit_cls = wide("EDIT");
    let init_text = wide(&target_raw);
    let edit_hwnd = unsafe {
        CreateWindowExW(
            0,
            edit_cls.as_ptr(),
            init_text.as_ptr(),
            0x4000_0000 | 0x1000_0000 | 0x0001_0000 | 0x0080, // CHILD | VISIBLE | TABSTOP | ES_AUTOHSCROLL
            layout.edit_inner.left,
            layout.edit_inner.top,
            layout.edit_inner.width(),
            layout.edit_inner.height(),
            hwnd,
            3001 as *mut c_void,
            hinst,
            null_mut(),
        )
    };
    unsafe {
        let _ = SendMessageW(edit_hwnd, 0x0030, font_body as usize, 1); // WM_SETFONT
    }

    if let Ok(mut guard) = UI_STATE.lock() {
        *guard = Some(State {
            pal,
            dpi,
            layout,
            hwnd: hwnd as isize,
            edit_hwnd: edit_hwnd as isize,
            h_icon: wc.h_icon as isize,
            font_title,
            font_section,
            font_body,
            font_bold,
            font_small,
            edit_brush,
            hover: Hit::None,
            pressed: Hit::None,
            tracking_mouse: false,
            target_raw,
            target_valid,
            is_update,
            selected: initial_selected.clone(),
            create_shortcut: initial_shortcut,
            launch_after: initial_launch,
            accepted: false,
            updating_edit: false,
            explicit_enable: explicit_enable.clone(),
            explicit_disable: explicit_disable.clone(),
            reload_selection,
        });
    }

    unsafe {
        let _ = ShowWindow(hwnd, 5); // SW_SHOW
        let _ = UpdateWindow(hwnd);
    }

    let mut msg = Msg::default();
    while unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } > 0 {
        unsafe {
            let _ = TranslateMessage(&msg);
            let _ = DispatchMessageW(&msg);
        }
    }

    let result = if let Ok(mut guard) = UI_STATE.lock() {
        guard.take().and_then(|st| {
            unsafe {
                for obj in [
                    st.font_title,
                    st.font_section,
                    st.font_body,
                    st.font_bold,
                    st.font_small,
                    st.edit_brush,
                ] {
                    if obj != 0 {
                        let _ = DeleteObject(obj as *mut c_void);
                    }
                }
                if st.h_icon != 0 {
                    let _ = DestroyIcon(st.h_icon as *mut c_void);
                }
            }
            if st.accepted {
                st.target_valid.ok().map(|target_dir| DialogResult {
                    target_dir,
                    selected_addons: st.selected,
                    create_shortcut: st.create_shortcut,
                    launch_after: st.launch_after,
                })
            } else {
                None
            }
        })
    } else {
        None
    };

    result
}

#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(*mut c_void, u32, usize, isize) -> isize>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: *mut c_void,
    h_icon: *mut c_void,
    h_cursor: *mut c_void,
    hbr_background: *mut c_void,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
#[derive(Default)]
struct Point {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Default)]
struct Msg {
    hwnd: *mut c_void,
    message: u32,
    w_param: usize,
    l_param: isize,
    time: u32,
    pt: Point,
}

#[repr(C)]
struct PaintStruct {
    hdc: *mut c_void,
    f_erase: i32,
    rc_paint: WinRect,
    f_restore: i32,
    f_inc_update: i32,
    rgb_reserved: [u8; 32],
}

impl Default for PaintStruct {
    fn default() -> Self {
        Self {
            hdc: null_mut(),
            f_erase: 0,
            rc_paint: WinRect::default(),
            f_restore: 0,
            f_inc_update: 0,
            rgb_reserved: [0u8; 32],
        }
    }
}

#[repr(C)]
struct TrackMouseEventStruct {
    cb_size: u32,
    dw_flags: u32,
    hwnd_track: *mut c_void,
    dw_hover_time: u32,
}

#[repr(C)]
struct BrowseInfoW {
    hwnd_owner: *mut c_void,
    pidl_root: *const c_void,
    psz_display_name: *mut u16,
    lpsz_title: *const u16,
    ul_flags: u32,
    lpfn: Option<unsafe extern "system" fn(*mut c_void, u32, isize, isize) -> i32>,
    l_param: isize,
    i_image: i32,
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, utype: u32) -> i32;
    fn RegisterClassW(wc: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: *mut c_void,
        menu: *mut c_void,
        instance: *mut c_void,
        param: *mut c_void,
    ) -> *mut c_void;
    fn DefWindowProcW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn SendMessageW(hwnd: *mut c_void, msg: u32, wp: usize, lp: isize) -> isize;
    fn SetWindowTextW(hwnd: *mut c_void, lpstring: *const u16) -> i32;
    fn GetWindowTextW(hwnd: *mut c_void, lpstring: *mut u16, max_count: i32) -> i32;
    fn GetWindowTextLengthW(hwnd: *mut c_void) -> i32;
    fn ShowWindow(hwnd: *mut c_void, cmd: i32) -> i32;
    fn UpdateWindow(hwnd: *mut c_void) -> i32;
    fn GetMessageW(msg: *mut Msg, hwnd: *mut c_void, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const Msg) -> i32;
    fn DispatchMessageW(msg: *const Msg) -> isize;
    fn PostQuitMessage(code: i32);
    fn DestroyWindow(hwnd: *mut c_void) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn LoadCursorW(instance: *mut c_void, name: *const u16) -> *mut c_void;
    fn LoadImageW(
        hinst: *mut c_void,
        name: *const u16,
        typ: u32,
        cx: i32,
        cy: i32,
        load: u32,
    ) -> *mut c_void;
    fn DestroyIcon(hicon: *mut c_void) -> i32;
    fn BeginPaint(hwnd: *mut c_void, ps: *mut PaintStruct) -> *mut c_void;
    fn EndPaint(hwnd: *mut c_void, ps: *const PaintStruct) -> i32;
    fn FillRect(hdc: *mut c_void, r: *const WinRect, hbr: *mut c_void) -> i32;
    fn DrawTextW(
        hdc: *mut c_void,
        text: *mut u16,
        len: i32,
        r: *mut WinRect,
        format: u32,
    ) -> i32;
    fn DrawIconEx(
        hdc: *mut c_void,
        x_left: i32,
        y_top: i32,
        h_icon: *mut c_void,
        cx_width: i32,
        cy_width: i32,
        istep_if_ani_cur: u32,
        hbr_flicker_free_draw: *mut c_void,
        di_flags: u32,
    ) -> i32;
    fn InvalidateRect(hwnd: *mut c_void, r: *const WinRect, erase: i32) -> i32;
    fn AdjustWindowRectEx(r: *mut WinRect, style: u32, menu: i32, ex_style: u32) -> i32;
    fn GetDC(hwnd: *mut c_void) -> *mut c_void;
    fn ReleaseDC(hwnd: *mut c_void, hdc: *mut c_void) -> i32;
    fn TrackMouseEvent(tme: *mut TrackMouseEventStruct) -> i32;
    fn SetFocus(hwnd: *mut c_void) -> *mut c_void;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        height: i32,
        width: i32,
        escapement: i32,
        orientation: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strikeout: u32,
        charset: u32,
        out_precision: u32,
        clip_precision: u32,
        quality: u32,
        pitch_and_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, h: *mut c_void) -> *mut c_void;
    fn DeleteObject(h: *mut c_void) -> i32;
    fn RoundRect(
        hdc: *mut c_void,
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
        width: i32,
        height: i32,
    ) -> i32;
    fn MoveToEx(hdc: *mut c_void, x: i32, y: i32, pt: *mut Point) -> i32;
    fn LineTo(hdc: *mut c_void, x: i32, y: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetBkColor(hdc: *mut c_void, color: u32) -> u32;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn CreateCompatibleBitmap(hdc: *mut c_void, cx: i32, cy: i32) -> *mut c_void;
    fn BitBlt(
        hdc: *mut c_void,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        hdc_src: *mut c_void,
        x1: i32,
        y1: i32,
        rop: u32,
    ) -> i32;
    fn DeleteDC(hdc: *mut c_void) -> i32;
    fn GetDeviceCaps(hdc: *mut c_void, index: i32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> *mut c_void;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegGetValueW(
        hkey: isize,
        subkey: *const u16,
        value: *const u16,
        flags: u32,
        pdtype: *mut u32,
        data: *mut c_void,
        pcbdata: *mut u32,
    ) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(
        hwnd: *mut c_void,
        attr: u32,
        value: *const c_void,
        size: u32,
    ) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    fn SHBrowseForFolderW(bi: *const BrowseInfoW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, path: *mut u16) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, co_init: u32) -> i32;
    fn CoTaskMemFree(pv: *mut c_void);
}

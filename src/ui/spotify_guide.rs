use eframe::egui::{self, Color32, RichText};

use zapret_lite::i18n::tr;

use super::theme::Palette;

pub fn render_spotify_rpc_guide(ui: &mut egui::Ui, pal: Palette) {
    let muted = pal.text_muted;
    let accent = Color32::from_rgb(88, 101, 242); // Discord Blurple
    let highlight = Color32::from_rgb(250, 204, 21);
    let diagram_w = ui.available_width().clamp(280.0, 460.0);

    ui.add_space(4.0);
    ui.label(RichText::new(tr("Шаг 1. Откройте Discord Developer Portal", "Step 1. Open Discord Developer Portal")).strong());
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Перейдите на ", "Go to "));
        ui.hyperlink_to(
            "discord.com/developers/applications",
            "https://discord.com/developers/applications",
        );
        ui.label(tr(" и войдите в свой аккаунт Discord.", " and sign in to your Discord account."));
    });
    ui.label(
        RichText::new(tr(
            "Если сайт не открывается — убедитесь, что обход в zapret-lite запущен.",
            "If the page does not open, make sure zapret-lite bypass is running.",
        ))
        .size(11.5)
        .color(muted),
    );

    ui.add_space(8.0);
    ui.label(RichText::new(tr("Шаг 2. Создайте приложение с именем «Spotify»", "Step 2. Create an application named \"Spotify\"")).strong());
    ui.add(
        egui::Label::new(tr(
            "Нажмите синюю кнопку «New Application» справа вверху, в поле Name введите «Spotify» (именно оно отобразится как «Слушает Spotify»), примите условия и нажмите «Create».",
            "Click the blue \"New Application\" button at the top right, enter \"Spotify\" in the Name field (this is shown as \"Listening to Spotify\"), accept the terms, and click \"Create\".",
        ))
        .wrap(),
    );
    ui.add_space(4.0);

    let (rect1, _) = ui.allocate_exact_size(egui::vec2(diagram_w, 96.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect1, 6.0, Color32::from_rgb(24, 25, 30));
    p.rect_stroke(
        rect1,
        6.0,
        egui::Stroke::new(1.0_f32, Color32::from_rgb(51, 65, 85)),
        egui::StrokeKind::Inside,
    );
    let header1 = egui::Rect::from_min_size(rect1.min, egui::vec2(rect1.width(), 28.0));
    p.rect_filled(header1, 6.0, Color32::from_rgb(32, 34, 42));
    p.text(
        egui::pos2(rect1.left() + 10.0, rect1.top() + 14.0),
        egui::Align2::LEFT_CENTER,
        if diagram_w > 340.0 {
            "Discord Developer Portal / Applications"
        } else {
            "Developer Portal"
        },
        egui::FontId::proportional(11.0),
        Color32::from_rgb(203, 213, 225),
    );
    let btn_new = egui::Rect::from_min_size(
        egui::pos2(rect1.right() - 118.0, rect1.top() + 4.0),
        egui::vec2(110.0, 20.0),
    );
    p.rect_filled(btn_new, 4.0, accent);
    p.rect_stroke(
        btn_new,
        4.0,
        egui::Stroke::new(1.5_f32, highlight),
        egui::StrokeKind::Outside,
    );
    p.text(
        btn_new.center(),
        egui::Align2::CENTER_CENTER,
        "New Application",
        egui::FontId::proportional(10.5),
        Color32::WHITE,
    );
    let modal = egui::Rect::from_min_size(
        egui::pos2(rect1.left() + 12.0, rect1.top() + 36.0),
        egui::vec2(rect1.width() - 24.0, 52.0),
    );
    p.rect_filled(modal, 5.0, Color32::from_rgb(39, 41, 50));
    p.text(
        egui::pos2(modal.left() + 10.0, modal.top() + 14.0),
        egui::Align2::LEFT_CENTER,
        "NAME",
        egui::FontId::proportional(9.5),
        Color32::from_rgb(148, 163, 184),
    );
    let input_w = (modal.width() - 106.0).max(100.0);
    let input_box = egui::Rect::from_min_size(
        egui::pos2(modal.left() + 10.0, modal.top() + 24.0),
        egui::vec2(input_w, 20.0),
    );
    p.rect_filled(input_box, 3.0, Color32::from_rgb(20, 21, 26));
    p.rect_stroke(
        input_box,
        3.0,
        egui::Stroke::new(1.0_f32, Color32::from_rgb(71, 85, 105)),
        egui::StrokeKind::Inside,
    );
    p.text(
        egui::pos2(input_box.left() + 6.0, input_box.center().y),
        egui::Align2::LEFT_CENTER,
        "Spotify",
        egui::FontId::monospace(11.0),
        Color32::WHITE,
    );
    let btn_create = egui::Rect::from_min_size(
        egui::pos2(modal.right() - 78.0, modal.top() + 24.0),
        egui::vec2(68.0, 20.0),
    );
    p.rect_filled(btn_create, 4.0, accent);
    p.text(
        btn_create.center(),
        egui::Align2::CENTER_CENTER,
        "Create",
        egui::FontId::proportional(10.5),
        Color32::WHITE,
    );

    ui.add_space(8.0);
    ui.label(RichText::new(tr("Шаг 3. Скопируйте Application ID", "Step 3. Copy Application ID")).strong());
    ui.add(
        egui::Label::new(tr(
            "На открывшейся странице «General Information» найдите поле «APPLICATION ID» и нажмите кнопку «Copy» (18–19 цифр).",
            "On the \"General Information\" page, find \"APPLICATION ID\" and click \"Copy\" (18–19 digits).",
        ))
        .wrap(),
    );
    ui.add_space(4.0);

    let (rect2, _) = ui.allocate_exact_size(egui::vec2(diagram_w, 82.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect2, 6.0, Color32::from_rgb(24, 25, 30));
    p.rect_stroke(
        rect2,
        6.0,
        egui::Stroke::new(1.0_f32, Color32::from_rgb(51, 65, 85)),
        egui::StrokeKind::Inside,
    );
    let side_w = (diagram_w * 0.30).clamp(96.0, 138.0);
    let side = egui::Rect::from_min_size(rect2.min, egui::vec2(side_w, rect2.height()));
    p.rect_filled(side, 6.0, Color32::from_rgb(32, 34, 42));
    let active_item = egui::Rect::from_min_size(
        egui::pos2(side.left() + 8.0, side.top() + 12.0),
        egui::vec2(side_w - 16.0, 22.0),
    );
    p.rect_filled(active_item, 4.0, Color32::from_rgb(56, 60, 74));
    p.text(
        egui::pos2(active_item.left() + 8.0, active_item.center().y),
        egui::Align2::LEFT_CENTER,
        if side_w > 118.0 {
            "General Info"
        } else {
            "General"
        },
        egui::FontId::proportional(10.5),
        Color32::WHITE,
    );
    p.text(
        egui::pos2(side.left() + 12.0, side.top() + 48.0),
        egui::Align2::LEFT_CENTER,
        "OAuth2 / RPC",
        egui::FontId::proportional(10.0),
        Color32::from_rgb(148, 163, 184),
    );
    let content_x = side.right() + 14.0;
    p.text(
        egui::pos2(content_x, rect2.top() + 18.0),
        egui::Align2::LEFT_CENTER,
        "APPLICATION ID",
        egui::FontId::proportional(9.5),
        Color32::from_rgb(148, 163, 184),
    );
    p.text(
        egui::pos2(content_x, rect2.top() + 36.0),
        egui::Align2::LEFT_CENTER,
        "1234567890123456789",
        egui::FontId::monospace(11.5),
        Color32::WHITE,
    );
    let btn_copy = egui::Rect::from_min_size(
        egui::pos2(content_x, rect2.top() + 50.0),
        egui::vec2(58.0, 20.0),
    );
    p.rect_filled(btn_copy, 4.0, accent);
    p.rect_stroke(
        btn_copy,
        4.0,
        egui::Stroke::new(1.5_f32, highlight),
        egui::StrokeKind::Outside,
    );
    p.text(
        btn_copy.center(),
        egui::Align2::CENTER_CENTER,
        "Copy",
        egui::FontId::proportional(10.5),
        Color32::WHITE,
    );

    ui.add_space(8.0);
    ui.label(RichText::new(tr("Шаг 4. Вставьте ID и проверьте статус в Discord", "Step 4. Paste ID and verify in Discord")).strong());
    ui.add(
        egui::Label::new(tr(
            "Вставьте скопированные цифры в поле «Discord Application ID» выше, отметьте галочку моста и нажмите «Сохранить» на нижней панели.",
            "Paste the copied digits into \"Discord Application ID\" above, check the bridge checkbox, and click Save on the bottom bar.",
        ))
        .wrap(),
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(tr(
            "В самом Discord должна быть включена опция «Делиться информацией о своей активности» (",
            "In Discord itself, make sure \"Share your detected activity\" is enabled (",
        ));
        ui.hyperlink_to(
            tr("справка Discord", "Discord help"),
            tr(
                "https://support.discord.com/hc/ru/articles/7931156448919",
                "https://support.discord.com/hc/en-us/articles/7931156448919",
            ),
        );
        ui.label(").");
    });
    ui.add_space(4.0);
}

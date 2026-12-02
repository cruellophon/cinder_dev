use crate::app_state::SelectableModel;
use crate::icons::{draw_icon, Icon};
use crate::theme::CinderPalette;
use egui::{Color32, CornerRadius, Stroke};

pub(super) fn quota_pill_color(p: &CinderPalette, m: &SelectableModel) -> Color32 {
    if m.is_local {
        if m.quota_badge.starts_with("100%") {
            p.green
        } else if m.quota_badge.starts_with("Hybrid") {
            p.amber
        } else {
            p.muted
        }
    } else if let Some(pct) = m.quota_pct {
        if pct >= 50.0 {
            p.green
        } else if pct >= 20.0 {
            p.amber
        } else {
            p.red
        }
    } else {
        p.green
    }
}

pub(super) fn unified_model_trigger_pill(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    mode_lbl: &str,
    model_lbl: &str,
    quota_badge: Option<&str>,
    quota_col: Color32,
    open: bool,
) -> egui::Response {
    let title = if mode_lbl.is_empty() {
        model_lbl.to_string()
    } else {
        format!("{mode_lbl} · {model_lbl}")
    };
    let title_galley = egui::WidgetText::from(
        egui::RichText::new(&title).small().color(p.text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        220.0,
        egui::TextStyle::Small,
    );
    let q_galley = quota_badge.filter(|s| !s.is_empty()).map(|q_txt| {
        egui::WidgetText::from(
            egui::RichText::new(q_txt)
                .size(11.0)
                .strong()
                .color(quota_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            100.0,
            egui::TextStyle::Small,
        )
    });
    let chev_galley = egui::WidgetText::from(
        egui::RichText::new(if open { "▲" } else { "▾" })
            .size(10.0)
            .color(p.muted),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        24.0,
        egui::TextStyle::Small,
    );

    let q_pad_w = q_galley.as_ref().map(|g| g.size().x + 6.0).unwrap_or(0.0);
    let total_w = 10.0 + title_galley.size().x + 6.0 + q_pad_w + chev_galley.size().x + 10.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if open || resp.hovered() {
            p.bg_hover
        } else {
            p.bg_card
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), fill);
        if open {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0_f32, p.border_strong),
                egui::StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + 10.0;
        let tw = title_galley.size().x;
        let th = title_galley.size().y;
        ui.painter()
            .galley(egui::pos2(x, rect.center().y - th * 0.5), title_galley, p.text);
        x += tw + 6.0;
        if let Some(qg) = q_galley {
            let qw = qg.size().x;
            let qh = qg.size().y;
            ui.painter()
                .galley(egui::pos2(x, rect.center().y - qh * 0.5), qg, quota_col);
            x += qw + 6.0;
        }
        ui.painter().galley(
            egui::pos2(x, rect.center().y - chev_galley.size().y * 0.5),
            chev_galley,
            p.muted,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub(super) fn model_picker_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    m: &SelectableModel,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 29.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_hover
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), fill);
        }
        if selected {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, p.accent),
                egui::StrokeKind::Inside,
            );
        }

        let tag_col = if m.is_local {
            p.accent_hot
        } else if m.vendor == "google" {
            p.green
        } else if m.vendor == "anthropic" {
            p.amber
        } else if m.vendor == "openai" {
            p.accent
        } else {
            p.purple
        };
        let tag_galley = egui::WidgetText::from(
            egui::RichText::new(&m.provider_label)
                .size(10.5)
                .strong()
                .color(tag_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            90.0,
            egui::TextStyle::Small,
        );
        let tag_w = (tag_galley.size().x + 12.0).ceil();
        let tag_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, rect.center().y - 9.0),
            egui::vec2(tag_w, 18.0),
        );
        ui.painter().rect(
            tag_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(tag_col.r(), tag_col.g(), tag_col.b(), 22),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(tag_col.r(), tag_col.g(), tag_col.b(), 64),
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                tag_rect.left() + 6.0,
                tag_rect.center().y - tag_galley.size().y * 0.5,
            ),
            tag_galley,
            tag_col,
        );

        let q_col = quota_pill_color(p, m);
        let q_galley = egui::WidgetText::from(
            egui::RichText::new(&m.quota_badge)
                .size(10.5)
                .strong()
                .color(q_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            90.0,
            egui::TextStyle::Small,
        );
        let q_w = (q_galley.size().x + 12.0).ceil();
        let q_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 8.0 - q_w, rect.center().y - 9.0),
            egui::vec2(q_w, 18.0),
        );
        ui.painter().rect(
            q_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(q_col.r(), q_col.g(), q_col.b(), 22),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(q_col.r(), q_col.g(), q_col.b(), 68),
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                q_rect.left() + 6.0,
                q_rect.center().y - q_galley.size().y * 0.5,
            ),
            q_galley,
            q_col,
        );

        let name_left = tag_rect.right() + 8.0;
        let name_max_w = (q_rect.left() - 8.0 - name_left).max(40.0);
        let name_fg = p.text;
        let name_galley = egui::WidgetText::from(
            egui::RichText::new(&m.display_name)
                .small()
                .color(name_fg),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            name_max_w,
            egui::TextStyle::Small,
        );
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(
            egui::pos2(name_left, rect.center().y - name_galley.size().y * 0.5),
            name_galley,
            name_fg,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let tip = if m.display_name != m.canonical_name {
        format!("Alias: {} (Canonical: {})\n{}", m.display_name, m.canonical_name, m.quota_tooltip)
    } else {
        m.quota_tooltip.clone()
    };
    resp.on_hover_text(tip)
}

pub(super) fn chip_remove_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    icon: Icon,
    label: &str,
) -> egui::Response {
    let txt = format!("{label}  ×");
    let galley = egui::WidgetText::from(egui::RichText::new(&txt).small()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        240.0,
        egui::TextStyle::Small,
    );
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 28.0, 22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            if resp.hovered() { p.bg_hover } else { p.bg_card },
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, p.border),
            egui::StrokeKind::Inside,
        );
        draw_icon(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 11.0, rect.center().y),
                egui::vec2(12.0, 12.0),
            ),
            icon,
            p.muted,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + 21.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            p.text,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub(super) fn image_chip_remove_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    tex: &egui::TextureHandle,
    label: &str,
) -> egui::Response {
    let txt = format!("{label}  ×");
    let galley = egui::WidgetText::from(egui::RichText::new(&txt).small()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        220.0,
        egui::TextStyle::Small,
    );
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 42.0, 28.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            if resp.hovered() { p.bg_hover } else { p.bg_card },
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, p.border_strong),
            egui::StrokeKind::Inside,
        );
        let thumb_rect =
            egui::Rect::from_min_size(egui::pos2(rect.left() + 4.0, rect.top() + 3.0), egui::vec2(26.0, 22.0));
        ui.painter().image(
            tex.id(),
            thumb_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + 35.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            p.text,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub(super) fn autocomplete_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    selected: bool,
    primary_lbl: &str,
    secondary_lbl: &str,
) -> egui::Response {
    let w = ui.available_width().max(160.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if selected || resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.bg_hover);
        }
        let row_clip = rect.intersect(ui.clip_rect());
        let hint_space = if selected { 42.0 } else { 8.0 };
        let key_galley = egui::WidgetText::from(
            egui::RichText::new(primary_lbl)
                .small()
                .strong()
                .color(if selected { p.accent_hot } else { p.text }),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        );
        let key_w = key_galley.size().x;
        let sub_max_w = (w - 16.0 - key_w - 10.0 - hint_space).max(0.0);
        let painter = ui.painter().with_clip_rect(row_clip);
        painter.galley(
            egui::pos2(rect.left() + 8.0, rect.center().y - key_galley.size().y * 0.5),
            key_galley,
            if selected { p.accent_hot } else { p.text },
        );
        if sub_max_w > 24.0 && !secondary_lbl.trim().is_empty() {
            let sub_galley = egui::WidgetText::from(
                egui::RichText::new(secondary_lbl).small().color(p.muted),
            )
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                sub_max_w,
                egui::TextStyle::Small,
            );
            painter.galley(
                egui::pos2(
                    rect.left() + 8.0 + key_w + 10.0,
                    rect.center().y - sub_galley.size().y * 0.5,
                ),
                sub_galley,
                p.muted,
            );
        }
        if selected {
            let tab_galley =
                egui::WidgetText::from(egui::RichText::new("[Tab]").small().color(p.muted))
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Small,
                    );
            painter.galley(
                egui::pos2(
                    rect.right() - 8.0 - tab_galley.size().x,
                    rect.center().y - tab_galley.size().y * 0.5,
                ),
                tab_galley,
                p.muted,
            );
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

use crate::backend::{BackendHandle, UiSnapshot};
use crate::theme::{
    segmented_control, setting_group, setting_row_item, toggle_switch, CinderPalette,
};
use egui::{Color32, CornerRadius, Stroke};
use std::sync::Arc;

pub(super) fn render_appearance_section(
    ui: &mut egui::Ui,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    let mut ui_cfg = snap.settings.ui.clone();
    let mut changed = false;

    setting_group(
        ui,
        p,
        "Theme",
        "Four crafted colorways paired with an optional ember accent glow.",
        |ui| {
            // 4 genuinely distinct miniature-IDE Theme Swatch Cards
            let swatches = [
                (
                    "cinder_forge",
                    "Cinder Slate",
                    Color32::from_rgb(16, 18, 23),
                    Color32::from_rgb(20, 23, 29),
                    Color32::from_rgb(40, 46, 58),
                    Color32::from_rgb(244, 113, 59),
                ),
                (
                    "singularity_obsidian",
                    "Obsidian",
                    Color32::from_rgb(12, 13, 18),
                    Color32::from_rgb(7, 8, 11),
                    Color32::from_rgb(44, 48, 60),
                    Color32::from_rgb(255, 110, 48),
                ),
                (
                    "nordic_slate",
                    "Nordic Slate",
                    Color32::from_rgb(24, 29, 38),
                    Color32::from_rgb(31, 37, 49),
                    Color32::from_rgb(56, 66, 84),
                    Color32::from_rgb(255, 110, 48),
                ),
                (
                    "paper_light",
                    "Paper Light",
                    Color32::from_rgb(255, 255, 255),
                    Color32::from_rgb(244, 241, 238),
                    Color32::from_rgb(218, 212, 206),
                    Color32::from_rgb(228, 86, 28),
                ),
            ];

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                for (k, lbl, sb_col, bg_col, line_col, dot_col) in swatches {
                    let selected = ui_cfg.theme == k;
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(146.0, 76.0), egui::Sense::click());
                    if ui.is_rect_visible(rect) {
                        if selected {
                            ui.painter().rect_stroke(
                                rect.expand(2.0),
                                CornerRadius::same(10),
                                Stroke::new(
                                    3.0_f32,
                                    Color32::from_rgba_unmultiplied(
                                        p.accent.r(),
                                        p.accent.g(),
                                        p.accent.b(),
                                        34,
                                    ),
                                ),
                                egui::StrokeKind::Outside,
                            );
                        }
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(8), bg_col);
                        // Miniature sidebar
                        let sb_rect = egui::Rect::from_min_size(
                            rect.min,
                            egui::vec2(32.0, rect.height() - 20.0),
                        );
                        ui.painter()
                            .rect_filled(sb_rect, CornerRadius::same(6), sb_col);
                        ui.painter().vline(
                            rect.left() + 32.0,
                            rect.top()..=(rect.bottom() - 20.0),
                            Stroke::new(1.0_f32, line_col),
                        );
                        // Miniature 40px header hairline + chat skeleton + composer bar
                        ui.painter().hline(
                            rect.left()..=rect.right(),
                            rect.top() + 14.0,
                            Stroke::new(1.0_f32, line_col),
                        );
                        ui.painter().circle_filled(
                            egui::pos2(rect.right() - 12.0, rect.top() + 7.5),
                            3.5,
                            dot_col,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 42.0, rect.top() + 22.0),
                                egui::vec2(64.0, 5.0),
                            ),
                            CornerRadius::same(2),
                            line_col,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 42.0, rect.top() + 31.0),
                                egui::vec2(44.0, 4.0),
                            ),
                            CornerRadius::same(2),
                            line_col,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 42.0, rect.bottom() - 32.0),
                                egui::vec2(rect.width() - 52.0, 9.0),
                            ),
                            CornerRadius::same(3),
                            sb_col,
                        );

                        // Outer frame + label strip
                        let stroke_col = if selected {
                            p.accent
                        } else if resp.hovered() {
                            p.border_strong
                        } else {
                            p.border
                        };
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::same(8),
                            Stroke::new(if selected { 1.5_f32 } else { 1.0_f32 }, stroke_col),
                            egui::StrokeKind::Inside,
                        );
                        let txt_col = if k == "paper_light" {
                            Color32::from_rgb(27, 22, 20)
                        } else {
                            Color32::from_rgb(233, 237, 244)
                        };
                        ui.painter().text(
                            egui::pos2(rect.left() + 10.0, rect.bottom() - 10.0),
                            egui::Align2::LEFT_CENTER,
                            lbl,
                            egui::FontId::proportional(11.5),
                            txt_col,
                        );
                    }
                    if resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.clicked() {
                        ui_cfg.theme = k.into();
                        changed = true;
                    }
                }
            });

            ui.add_space(14.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Accent Glow").strong().color(p.text));
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        for (k, lbl, col) in [
                            ("cinder", "Ember", Color32::from_rgb(244, 113, 59)),
                            ("amber", "Gold", Color32::from_rgb(229, 153, 62)),
                            ("blue", "Cobalt", Color32::from_rgb(59, 130, 246)),
                            ("emerald", "Emerald", Color32::from_rgb(16, 185, 129)),
                            ("violet", "Violet", Color32::from_rgb(139, 92, 246)),
                            ("mono", "Mono", Color32::from_rgb(200, 204, 212)),
                        ] {
                            let sel = ui_cfg.accent_color == k;
                            let (r, resp) = ui.allocate_exact_size(
                                egui::vec2(26.0, 26.0),
                                egui::Sense::click(),
                            );
                            if ui.is_rect_visible(r) {
                                if sel {
                                    ui.painter().circle_filled(
                                        r.center(),
                                        12.5,
                                        Color32::from_rgba_unmultiplied(
                                            col.r(),
                                            col.g(),
                                            col.b(),
                                            50,
                                        ),
                                    );
                                    ui.painter().circle_stroke(
                                        r.center(),
                                        11.0,
                                        Stroke::new(1.5_f32, p.text),
                                    );
                                }
                                ui.painter().circle_filled(r.center(), 8.0, col);
                            }
                            if resp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            if resp.on_hover_text(lbl).clicked() {
                                ui_cfg.accent_color = k.into();
                                changed = true;
                            }
                        }
                    });
                });

                ui.add_space(28.0);

                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Text Scale").strong().color(p.text));
                    ui.add_space(6.0);
                    let cur_scale = match ui_cfg.font_scale.as_str() {
                        "compact" => "compact",
                        "comfortable" => "comfortable",
                        _ => "default",
                    };
                    if let Some(next_scale) = segmented_control(
                        ui,
                        p,
                        "settings_text_scale_seg",
                        cur_scale,
                        &[
                            ("compact", "Compact"),
                            ("default", "Default"),
                            ("comfortable", "Comfortable"),
                        ],
                    ) {
                        ui_cfg.font_scale = next_scale.into();
                        changed = true;
                    }
                });
            });
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Reading & Chat",
        "Typography and response footer visibility inside the chat canvas.",
        |ui| {
            let mut wrap = ui_cfg.wrap_code_blocks;
            setting_row_item(
                ui,
                p,
                "Wrap long code lines",
                "Soft-wrap long lines inside assistant code blocks.",
                true,
                |ui| {
                    if toggle_switch(ui, p, &mut wrap).changed() {
                        ui_cfg.wrap_code_blocks = wrap;
                        changed = true;
                    }
                },
            );
            let mut metrics = ui_cfg.show_token_metrics;
            setting_row_item(
                ui,
                p,
                "Show latency & token counts",
                "Display response timing and token usage in the message footer.",
                false,
                |ui| {
                    if toggle_switch(ui, p, &mut metrics).changed() {
                        ui_cfg.show_token_metrics = metrics;
                        changed = true;
                    }
                },
            );
        },
    );

    if changed {
        backend.save_ui_and_orch(Some(ui_cfg), None);
    }
}


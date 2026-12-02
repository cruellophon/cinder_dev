use crate::backend::{BackendHandle, UiSnapshot};
use crate::theme::{
    ghost_button, segmented_control, setting_group, setting_row_item, toggle_switch, CinderPalette,
};
use egui::{Color32, CornerRadius, Stroke};
use harness_store::UiCustomization;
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
        "Theme & Colorway",
        "Six crafted colorways paired with an optional accent glow and ambient canvas halo.",
        |ui| {
            // 6 genuinely distinct miniature-IDE Theme Swatch Cards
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
                    "midnight_indigo",
                    "Midnight",
                    Color32::from_rgb(8, 11, 19),
                    Color32::from_rgb(12, 17, 30),
                    Color32::from_rgb(44, 58, 86),
                    Color32::from_rgb(96, 165, 250),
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
                    "evergreen_dark",
                    "Forest",
                    Color32::from_rgb(9, 14, 12),
                    Color32::from_rgb(15, 22, 19),
                    Color32::from_rgb(45, 64, 57),
                    Color32::from_rgb(34, 197, 138),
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
                ui.spacing_mut().item_spacing = egui::vec2(10.0, 10.0);
                for (k, lbl, sb_col, bg_col, line_col, dot_col) in swatches {
                    let selected = ui_cfg.theme == k;
                    let (rect, resp) =
                        ui.allocate_exact_size(egui::vec2(140.0, 74.0), egui::Sense::click());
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
                            egui::vec2(30.0, rect.height() - 20.0),
                        );
                        ui.painter()
                            .rect_filled(sb_rect, CornerRadius::same(6), sb_col);
                        ui.painter().vline(
                            rect.left() + 30.0,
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
                                egui::pos2(rect.left() + 40.0, rect.top() + 22.0),
                                egui::vec2(62.0, 5.0),
                            ),
                            CornerRadius::same(2),
                            line_col,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 40.0, rect.top() + 31.0),
                                egui::vec2(42.0, 4.0),
                            ),
                            CornerRadius::same(2),
                            line_col,
                        );
                        ui.painter().rect_filled(
                            egui::Rect::from_min_size(
                                egui::pos2(rect.left() + 40.0, rect.bottom() - 32.0),
                                egui::vec2(rect.width() - 50.0, 9.0),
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

            ui.add_space(12.0);
            setting_row_item(
                ui,
                p,
                "Accent Glow",
                "Highlight color used for active buttons, badges, and selection borders.",
                true,
                |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        for (k, lbl, col) in [
                            ("cinder", "Ember", Color32::from_rgb(244, 113, 59)),
                            ("amber", "Gold", Color32::from_rgb(229, 153, 62)),
                            ("blue", "Cobalt", Color32::from_rgb(59, 130, 246)),
                            ("cyan", "Cyan", Color32::from_rgb(14, 165, 203)),
                            ("emerald", "Emerald", Color32::from_rgb(16, 185, 129)),
                            ("violet", "Violet", Color32::from_rgb(139, 92, 246)),
                            ("rose", "Rose", Color32::from_rgb(236, 72, 122)),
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
                },
            );

            let cur_glow = match ui_cfg.ambient_glow.as_str() {
                "off" => "off",
                "vibrant" => "vibrant",
                _ => "subtle",
            };
            setting_row_item(
                ui,
                p,
                "Ambient Glow",
                "Control the top accent halo behind the workspace canvas.",
                false,
                |ui| {
                    if let Some(next_glow) = segmented_control(
                        ui,
                        p,
                        "settings_ambient_glow_seg",
                        cur_glow,
                        &[("off", "Off"), ("subtle", "Subtle"), ("vibrant", "Vibrant")],
                    ) {
                        ui_cfg.ambient_glow = next_glow.into();
                        changed = true;
                    }
                },
            );
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Typography & Layout",
        "Fine-tune text sizing, code readability, panel spacing, and corner rounding.",
        |ui| {
            let cur_scale = match ui_cfg.font_scale.as_str() {
                "xs" => "xs",
                "compact" => "compact",
                "comfortable" => "comfortable",
                "xl" => "xl",
                "xxl" => "xxl",
                _ => "default",
            };
            setting_row_item(
                ui,
                p,
                "Interface Font Size",
                &format!("Base UI & chat font ({:.1} px).", p.base_font_size),
                true,
                |ui| {
                    if let Some(next_scale) = segmented_control(
                        ui,
                        p,
                        "settings_text_scale_seg",
                        cur_scale,
                        &[
                            ("xs", "XS"),
                            ("compact", "S"),
                            ("default", "M"),
                            ("comfortable", "L"),
                            ("xl", "XL"),
                            ("xxl", "2XL"),
                        ],
                    ) {
                        ui_cfg.font_scale = next_scale.into();
                        changed = true;
                    }
                },
            );

            let cur_code = match ui_cfg.code_font_scale.as_str() {
                "xs" => "xs",
                "small" => "small",
                "large" => "large",
                "xl" => "xl",
                _ => "default",
            };
            setting_row_item(
                ui,
                p,
                "Code & Monospace Size",
                &format!("Code blocks, diffs & editor ({:.1} px).", p.code_font_size),
                true,
                |ui| {
                    if let Some(next_code) = segmented_control(
                        ui,
                        p,
                        "settings_code_scale_seg",
                        cur_code,
                        &[
                            ("xs", "XS"),
                            ("small", "S"),
                            ("default", "M"),
                            ("large", "L"),
                            ("xl", "XL"),
                        ],
                    ) {
                        ui_cfg.code_font_scale = next_code.into();
                        changed = true;
                    }
                },
            );

            let cur_density = match ui_cfg.ui_density.as_str() {
                "compact" => "compact",
                "spacious" => "spacious",
                _ => "balanced",
            };
            setting_row_item(
                ui,
                p,
                "Interface Density",
                "Adjust spacing and button padding across panels.",
                true,
                |ui| {
                    if let Some(next_density) = segmented_control(
                        ui,
                        p,
                        "settings_ui_density_seg",
                        cur_density,
                        &[
                            ("compact", "Compact"),
                            ("balanced", "Balanced"),
                            ("spacious", "Spacious"),
                        ],
                    ) {
                        ui_cfg.ui_density = next_density.into();
                        changed = true;
                    }
                },
            );

            let cur_corners = match ui_cfg.corner_style.as_str() {
                "sharp" => "sharp",
                "soft" => "soft",
                _ => "rounded",
            };
            setting_row_item(
                ui,
                p,
                "Corner Style",
                "Shape of cards, inputs, and controls.",
                true,
                |ui| {
                    if let Some(next_corners) = segmented_control(
                        ui,
                        p,
                        "settings_corner_style_seg",
                        cur_corners,
                        &[
                            ("sharp", "Sharp"),
                            ("rounded", "Rounded"),
                            ("soft", "Soft"),
                        ],
                    ) {
                        ui_cfg.corner_style = next_corners.into();
                        changed = true;
                    }
                },
            );

            ui.add_space(4.0);
            p.subcard_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    egui::RichText::new(
                        "The quick brown fox inspects local models with crisp vector icons.",
                    )
                    .color(p.text),
                );
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new("fn answer(ctx: usize) -> f32 { ctx as f32 * 0.75 }")
                        .monospace()
                        .color(p.accent_hot),
                );
            });
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Reading & Chat",
        "Reading column width, code wrapping, and response footer visibility inside Chat.",
        |ui| {
            let cur_width = match ui_cfg.chat_width.as_str() {
                "narrow" => "narrow",
                "wide" => "wide",
                "full" => "full",
                _ => "standard",
            };
            setting_row_item(
                ui,
                p,
                "Chat Column Width",
                "Maximum reading width of messages and composer.",
                true,
                |ui| {
                    if let Some(next_w) = segmented_control(
                        ui,
                        p,
                        "settings_chat_width_seg",
                        cur_width,
                        &[
                            ("narrow", "Narrow"),
                            ("standard", "Standard"),
                            ("wide", "Wide"),
                            ("full", "Full"),
                        ],
                    ) {
                        ui_cfg.chat_width = next_w.into();
                        changed = true;
                    }
                },
            );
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

    let def_ui = UiCustomization::default();
    let is_custom_visual = ui_cfg.theme != def_ui.theme
        || ui_cfg.accent_color != def_ui.accent_color
        || ui_cfg.font_scale != def_ui.font_scale
        || ui_cfg.code_font_scale != def_ui.code_font_scale
        || ui_cfg.ui_density != def_ui.ui_density
        || ui_cfg.chat_width != def_ui.chat_width
        || ui_cfg.ambient_glow != def_ui.ambient_glow
        || ui_cfg.corner_style != def_ui.corner_style;
    if is_custom_visual {
        ui.add_space(10.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if ghost_button(ui, p, "Reset visual defaults").clicked() {
                ui_cfg.theme = def_ui.theme;
                ui_cfg.accent_color = def_ui.accent_color;
                ui_cfg.font_scale = def_ui.font_scale;
                ui_cfg.code_font_scale = def_ui.code_font_scale;
                ui_cfg.ui_density = def_ui.ui_density;
                ui_cfg.chat_width = def_ui.chat_width;
                ui_cfg.ambient_glow = def_ui.ambient_glow;
                ui_cfg.corner_style = def_ui.corner_style;
                changed = true;
            }
        });
    }

    if changed {
        backend.save_ui_and_orch(Some(ui_cfg), None);
    }
}


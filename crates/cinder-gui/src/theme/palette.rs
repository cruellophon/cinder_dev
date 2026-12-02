use egui::{Color32, CornerRadius, Frame, Margin, Stroke, Visuals};
use harness_store::UiCustomization;

pub const HEADER_HEIGHT: f32 = 40.0;

#[derive(Debug, Clone, Copy)]
pub struct CinderPalette {
    pub is_light: bool,
    pub bg: Color32,
    pub bg_sidebar: Color32,
    pub bg_elev: Color32,
    pub bg_card: Color32,
    pub bg_hover: Color32,
    pub border: Color32,
    pub border_strong: Color32,
    pub text: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub accent_hot: Color32,
    pub accent_soft: Color32,
    pub green: Color32,
    pub amber: Color32,
    pub red: Color32,
    pub purple: Color32,
    pub base_font_size: f32,
    pub code_font_size: f32,
    pub density_scale: f32,
    pub chat_max_width: f32,
    pub ambient_glow_mult: f32,
    pub card_radius: u8,
    pub control_radius: u8,
}

impl CinderPalette {
    pub fn from_ui(ui: &UiCustomization) -> Self {
        let mut p = match ui.theme.as_str() {
            "singularity_obsidian" => Self {
                is_light: false,
                bg: Color32::from_rgb(7, 8, 11),
                bg_sidebar: Color32::from_rgb(11, 12, 16),
                bg_elev: Color32::from_rgb(16, 18, 24),
                bg_card: Color32::from_rgb(22, 25, 35),
                bg_hover: Color32::from_rgb(29, 33, 46),
                border: Color32::from_rgb(26, 28, 36),
                border_strong: Color32::from_rgb(42, 46, 58),
                text: Color32::from_rgb(236, 238, 242),
                muted: Color32::from_rgb(142, 148, 164),
                accent: Color32::from_rgb(255, 110, 48),
                accent_hot: Color32::from_rgb(255, 163, 72),
                accent_soft: Color32::from_rgba_premultiplied(50, 24, 14, 220),
                green: Color32::from_rgb(61, 214, 140),
                amber: Color32::from_rgb(255, 156, 66),
                red: Color32::from_rgb(240, 82, 87),
                purple: Color32::from_rgb(179, 136, 255),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            "carbon_midnight" => Self {
                is_light: false,
                bg: Color32::from_rgb(7, 8, 11),
                bg_sidebar: Color32::from_rgb(11, 12, 16),
                bg_elev: Color32::from_rgb(16, 18, 24),
                bg_card: Color32::from_rgb(22, 25, 34),
                bg_hover: Color32::from_rgb(31, 35, 48),
                border: Color32::from_rgb(26, 28, 36),
                border_strong: Color32::from_rgb(42, 46, 58),
                text: Color32::from_rgb(236, 238, 242),
                muted: Color32::from_rgb(140, 146, 162),
                accent: Color32::from_rgb(255, 110, 48),
                accent_hot: Color32::from_rgb(255, 163, 72),
                accent_soft: Color32::from_rgba_premultiplied(50, 24, 14, 220),
                green: Color32::from_rgb(61, 214, 140),
                amber: Color32::from_rgb(255, 156, 66),
                red: Color32::from_rgb(240, 82, 87),
                purple: Color32::from_rgb(179, 136, 255),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            "midnight_indigo" => Self {
                is_light: false,
                bg: Color32::from_rgb(10, 14, 24),
                bg_sidebar: Color32::from_rgb(8, 11, 19),
                bg_elev: Color32::from_rgb(15, 21, 35),
                bg_card: Color32::from_rgb(21, 29, 46),
                bg_hover: Color32::from_rgb(28, 38, 60),
                border: Color32::from_rgb(26, 36, 56),
                border_strong: Color32::from_rgb(44, 58, 86),
                text: Color32::from_rgb(235, 240, 250),
                muted: Color32::from_rgb(136, 152, 182),
                accent: Color32::from_rgb(96, 165, 250),
                accent_hot: Color32::from_rgb(147, 197, 253),
                accent_soft: Color32::from_rgb(22, 38, 68),
                green: Color32::from_rgb(61, 214, 140),
                amber: Color32::from_rgb(250, 178, 72),
                red: Color32::from_rgb(240, 86, 94),
                purple: Color32::from_rgb(179, 136, 255),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            "nordic_slate" => Self {
                is_light: false,
                bg: Color32::from_rgb(20, 24, 32),
                bg_sidebar: Color32::from_rgb(24, 29, 38),
                bg_elev: Color32::from_rgb(29, 35, 46),
                bg_card: Color32::from_rgb(35, 43, 56),
                bg_hover: Color32::from_rgb(43, 52, 68),
                border: Color32::from_rgb(38, 46, 60),
                border_strong: Color32::from_rgb(56, 67, 86),
                text: Color32::from_rgb(236, 238, 242),
                muted: Color32::from_rgb(147, 160, 181),
                accent: Color32::from_rgb(255, 110, 48),
                accent_hot: Color32::from_rgb(255, 163, 72),
                accent_soft: Color32::from_rgba_premultiplied(54, 28, 18, 220),
                green: Color32::from_rgb(61, 214, 140),
                amber: Color32::from_rgb(255, 156, 66),
                red: Color32::from_rgb(240, 82, 87),
                purple: Color32::from_rgb(179, 136, 255),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            "evergreen_dark" => Self {
                is_light: false,
                bg: Color32::from_rgb(12, 18, 16),
                bg_sidebar: Color32::from_rgb(9, 14, 12),
                bg_elev: Color32::from_rgb(17, 25, 22),
                bg_card: Color32::from_rgb(23, 33, 29),
                bg_hover: Color32::from_rgb(31, 44, 39),
                border: Color32::from_rgb(28, 41, 36),
                border_strong: Color32::from_rgb(45, 64, 57),
                text: Color32::from_rgb(232, 242, 237),
                muted: Color32::from_rgb(136, 158, 148),
                accent: Color32::from_rgb(34, 197, 138),
                accent_hot: Color32::from_rgb(74, 222, 168),
                accent_soft: Color32::from_rgb(18, 52, 40),
                green: Color32::from_rgb(64, 214, 148),
                amber: Color32::from_rgb(245, 176, 76),
                red: Color32::from_rgb(236, 92, 96),
                purple: Color32::from_rgb(174, 138, 250),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            "paper_light" => Self {
                is_light: true,
                bg: Color32::from_rgb(247, 245, 243),
                bg_sidebar: Color32::from_rgb(239, 236, 232),
                bg_elev: Color32::from_rgb(255, 255, 255),
                bg_card: Color32::from_rgb(242, 238, 234),
                bg_hover: Color32::from_rgb(231, 225, 220),
                border: Color32::from_rgb(228, 223, 218),
                border_strong: Color32::from_rgb(206, 198, 192),
                text: Color32::from_rgb(27, 22, 20),
                muted: Color32::from_rgb(111, 98, 92),
                accent: Color32::from_rgb(228, 86, 28),
                accent_hot: Color32::from_rgb(245, 118, 42),
                accent_soft: Color32::from_rgb(252, 232, 222),
                green: Color32::from_rgb(18, 138, 80),
                amber: Color32::from_rgb(198, 108, 18),
                red: Color32::from_rgb(206, 44, 52),
                purple: Color32::from_rgb(122, 74, 218),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
            // Default: "cinder_forge" — Calm Neutral Obsidian-Charcoal with Warm Cinder Glow
            _ => Self {
                is_light: false,
                bg: Color32::from_rgb(17, 18, 22),
                bg_sidebar: Color32::from_rgb(13, 14, 17),
                bg_elev: Color32::from_rgb(22, 24, 30),
                bg_card: Color32::from_rgb(27, 30, 38),
                bg_hover: Color32::from_rgb(34, 38, 48),
                border: Color32::from_rgb(30, 32, 40),
                border_strong: Color32::from_rgb(44, 48, 59),
                text: Color32::from_rgb(233, 237, 244),
                muted: Color32::from_rgb(138, 147, 165),
                accent: Color32::from_rgb(244, 113, 59),
                accent_hot: Color32::from_rgb(255, 166, 94),
                accent_soft: Color32::from_rgb(52, 32, 24),
                green: Color32::from_rgb(64, 206, 142),
                amber: Color32::from_rgb(245, 168, 72),
                red: Color32::from_rgb(236, 92, 96),
                purple: Color32::from_rgb(174, 138, 250),
                base_font_size: 13.5,
                code_font_size: 12.5,
                density_scale: 1.0,
                chat_max_width: 780.0,
                ambient_glow_mult: 1.0,
                card_radius: 12,
                control_radius: 8,
            },
        };

        let (accent, accent_hot, accent_soft) = match ui.accent_color.as_str() {
            "cinder" => (
                if p.is_light {
                    Color32::from_rgb(228, 86, 28)
                } else {
                    Color32::from_rgb(244, 113, 59)
                },
                if p.is_light {
                    Color32::from_rgb(245, 118, 42)
                } else {
                    Color32::from_rgb(255, 166, 94)
                },
                if p.is_light {
                    Color32::from_rgb(252, 232, 222)
                } else {
                    Color32::from_rgb(52, 32, 24)
                },
            ),
            "amber" => (
                Color32::from_rgb(229, 153, 62),
                Color32::from_rgb(255, 190, 107),
                if p.is_light {
                    Color32::from_rgb(252, 239, 218)
                } else {
                    Color32::from_rgb(56, 40, 20)
                },
            ),
            "blue" => (
                Color32::from_rgb(59, 130, 246),
                Color32::from_rgb(96, 165, 250),
                if p.is_light {
                    Color32::from_rgb(224, 236, 254)
                } else {
                    Color32::from_rgb(22, 38, 66)
                },
            ),
            "cyan" => (
                Color32::from_rgb(14, 165, 203),
                Color32::from_rgb(56, 201, 232),
                if p.is_light {
                    Color32::from_rgb(218, 245, 252)
                } else {
                    Color32::from_rgb(14, 46, 58)
                },
            ),
            "emerald" => (
                Color32::from_rgb(16, 185, 129),
                Color32::from_rgb(52, 211, 153),
                if p.is_light {
                    Color32::from_rgb(218, 248, 236)
                } else {
                    Color32::from_rgb(18, 52, 40)
                },
            ),
            "violet" => (
                Color32::from_rgb(139, 92, 246),
                Color32::from_rgb(167, 139, 250),
                if p.is_light {
                    Color32::from_rgb(236, 228, 254)
                } else {
                    Color32::from_rgb(42, 28, 66)
                },
            ),
            "rose" => (
                Color32::from_rgb(236, 72, 122),
                Color32::from_rgb(251, 113, 155),
                if p.is_light {
                    Color32::from_rgb(253, 226, 236)
                } else {
                    Color32::from_rgb(58, 22, 36)
                },
            ),
            "mono" => (
                if p.is_light {
                    Color32::from_rgb(66, 60, 56)
                } else {
                    Color32::from_rgb(214, 204, 197)
                },
                if p.is_light {
                    Color32::from_rgb(36, 32, 30)
                } else {
                    Color32::from_rgb(243, 236, 231)
                },
                if p.is_light {
                    Color32::from_rgb(226, 222, 218)
                } else {
                    Color32::from_rgb(54, 48, 46)
                },
            ),
            _ => (p.accent, p.accent_hot, p.accent_soft),
        };
        p.accent = accent;
        p.accent_hot = accent_hot;
        p.accent_soft = accent_soft;

        p.base_font_size = match ui.font_scale.as_str() {
            "xs" => 11.5,
            "compact" => 12.5,
            "comfortable" => 15.0,
            "xl" => 16.5,
            "xxl" => 18.0,
            _ => 13.5,
        };
        let code_delta = match ui.code_font_scale.as_str() {
            "xs" => -2.5,
            "small" => -1.75,
            "large" => 0.5,
            "xl" => 2.0,
            _ => -1.0,
        };
        p.code_font_size = (p.base_font_size + code_delta).clamp(10.0, 22.0);
        p.density_scale = match ui.ui_density.as_str() {
            "compact" => 0.82,
            "spacious" => 1.18,
            _ => 1.0,
        };
        p.chat_max_width = match ui.chat_width.as_str() {
            "narrow" => 640.0,
            "wide" => 960.0,
            "full" => 1320.0,
            _ => 780.0,
        };
        p.ambient_glow_mult = match ui.ambient_glow.as_str() {
            "off" => 0.0,
            "vibrant" => 1.75,
            _ => 1.0,
        };
        let (card_r, ctrl_r) = match ui.corner_style.as_str() {
            "sharp" => (6_u8, 4_u8),
            "soft" => (16_u8, 12_u8),
            _ => (12_u8, 8_u8),
        };
        p.card_radius = card_r;
        p.control_radius = ctrl_r;
        p
    }

    pub fn on_accent_fg(&self) -> Color32 {
        let luma = 0.299 * (self.accent.r() as f32)
            + 0.587 * (self.accent.g() as f32)
            + 0.114 * (self.accent.b() as f32);
        if luma < 132.0 {
            Color32::WHITE
        } else {
            Color32::from_rgb(21, 14, 11)
        }
    }

    pub fn card_frame(&self) -> Frame {
        let mx = (16.0 * self.density_scale).round().clamp(10.0, 22.0) as i8;
        let my = (13.0 * self.density_scale).round().clamp(8.0, 18.0) as i8;
        Frame::new()
            .fill(self.bg_elev)
            .stroke(Stroke::new(1.0_f32, self.border))
            .corner_radius(CornerRadius::same(self.card_radius))
            .inner_margin(Margin::symmetric(mx, my))
    }

    pub fn subcard_frame(&self) -> Frame {
        let mx = (12.0 * self.density_scale).round().clamp(8.0, 16.0) as i8;
        let my = (9.0 * self.density_scale).round().clamp(6.0, 13.0) as i8;
        Frame::new()
            .fill(self.bg_card)
            .stroke(Stroke::NONE)
            .corner_radius(CornerRadius::same(self.card_radius.saturating_sub(2).max(4)))
            .inner_margin(Margin::symmetric(mx, my))
    }
}

pub fn paint_spatial_ambient_glow(painter: &egui::Painter, rect: egui::Rect, p: &CinderPalette) {
    if p.ambient_glow_mult <= 0.001 {
        return;
    }
    let center = egui::pos2(rect.center().x, rect.top());
    let rx = rect.width() * 0.44;
    let ry = (rect.height() * 0.27).clamp(170.0, 280.0);
    let peak_a = (if p.is_light { 12.0_f32 } else { 22.0_f32 }) * p.ambient_glow_mult;
    let rings: &[(f32, f32)] = &[
        (0.0, peak_a),
        (0.24, peak_a * 0.65),
        (0.50, peak_a * 0.30),
        (0.76, peak_a * 0.08),
        (1.0, 0.0),
    ];
    let segs = 48usize;
    let mut mesh = egui::epaint::Mesh::default();
    let ring_col = |a: f32| {
        Color32::from_rgba_unmultiplied(
            p.accent.r(),
            p.accent.g(),
            p.accent.b(),
            a.round().clamp(0.0, 255.0) as u8,
        )
    };
    mesh.colored_vertex(center, ring_col(rings[0].1));
    for &(frac, alpha) in &rings[1..] {
        let rx_ring = rx * frac;
        let ry_ring = ry * frac;
        let col = ring_col(alpha);
        for s in 0..segs {
            let ang = (s as f32 / segs as f32) * std::f32::consts::TAU;
            mesh.colored_vertex(
                egui::pos2(center.x + ang.cos() * rx_ring, center.y + ang.sin() * ry_ring),
                col,
            );
        }
    }
    // Innermost fan
    for s in 0..segs {
        let next = (s + 1) % segs;
        mesh.add_triangle(0, 1 + s as u32, 1 + next as u32);
    }
    // Outer ring quads
    for r_idx in 1..(rings.len() - 1) {
        let base_in = 1 + (r_idx - 1) * segs;
        let base_out = 1 + r_idx * segs;
        for s in 0..segs {
            let next = (s + 1) % segs;
            let i0 = (base_in + s) as u32;
            let i1 = (base_in + next) as u32;
            let o0 = (base_out + s) as u32;
            let o1 = (base_out + next) as u32;
            mesh.add_triangle(i0, o0, o1);
            mesh.add_triangle(i0, o1, i1);
        }
    }
    painter.add(egui::Shape::mesh(mesh));
}

pub fn floating_pill_frame(p: &CinderPalette, active: bool) -> Frame {
    Frame::new()
        .fill(if active { p.bg_card } else { p.bg_elev })
        .stroke(Stroke::new(
            1.0_f32,
            if active { p.accent } else { p.border },
        ))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::symmetric(12, 5))
}

pub fn floating_drawer_frame(p: &CinderPalette) -> Frame {
    Frame::new()
        .fill(p.bg_elev)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(14))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 22,
            spread: 0,
            color: Color32::from_black_alpha(if p.is_light { 24 } else { 72 }),
        })
        .inner_margin(Margin::ZERO)
}

pub fn bento_card_frame(p: &CinderPalette, highlighted: bool) -> Frame {
    Frame::new()
        .fill(p.bg_elev)
        .stroke(if highlighted {
            Stroke::new(1.0_f32, p.accent)
        } else if p.is_light {
            Stroke::new(1.0_f32, p.border)
        } else {
            Stroke::NONE
        })
        .corner_radius(CornerRadius::same(14))
        .shadow(egui::epaint::Shadow {
            offset: [0, 4],
            blur: 14,
            spread: 0,
            color: Color32::from_black_alpha(if p.is_light { 10 } else { 28 }),
        })
        .inner_margin(Margin::same(18))
}


pub fn apply_palette(ctx: &egui::Context, p: &CinderPalette) {
    let mut visuals = if p.is_light {
        Visuals::light()
    } else {
        Visuals::dark()
    };

    visuals.window_fill = p.bg_elev;
    visuals.panel_fill = p.bg;
    visuals.faint_bg_color = p.bg_card;
    visuals.extreme_bg_color = p.bg_sidebar;
    visuals.override_text_color = Some(p.text);
    visuals.selection.bg_fill =
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 44);
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent_hot;
    visuals.window_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.window_corner_radius = CornerRadius::same(p.card_radius.saturating_add(2));
    visuals.window_shadow = egui::epaint::Shadow {
        offset: [0, 10],
        blur: 28,
        spread: 0,
        color: Color32::from_black_alpha(if p.is_light { 26 } else { 88 }),
    };
    visuals.menu_corner_radius = CornerRadius::same(p.control_radius.saturating_add(2));

    let ctrl_r = CornerRadius::same(p.control_radius);

    visuals.widgets.noninteractive.bg_fill = p.bg_elev;
    visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.noninteractive.corner_radius = ctrl_r;

    visuals.widgets.inactive.bg_fill = p.bg_card;
    visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.inactive.corner_radius = ctrl_r;

    visuals.widgets.hovered.bg_fill = p.bg_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.hovered.corner_radius = ctrl_r;

    visuals.widgets.active.bg_fill = p.accent_soft;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, p.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text);
    visuals.widgets.active.corner_radius = ctrl_r;

    visuals.widgets.open.bg_fill = p.bg_hover;
    visuals.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    visuals.widgets.open.corner_radius = ctrl_r;

    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(
        (8.0 * p.density_scale).round(),
        (7.0 * p.density_scale).round(),
    );
    style.spacing.button_padding = egui::vec2(
        (10.0 * p.density_scale * 2.0).round() * 0.5,
        (5.5 * p.density_scale * 2.0).round() * 0.5,
    );
    style.spacing.indent = 16.0;
    let mut scroll = egui::style::ScrollStyle::floating();
    scroll.bar_width = 8.0;
    scroll.floating_width = 4.0;
    scroll.handle_min_length = 28.0;
    scroll.dormant_handle_opacity = 0.22;
    scroll.active_handle_opacity = 0.65;
    scroll.interact_handle_opacity = 0.90;
    style.spacing.scroll = scroll;
    style.animation_time = 0.14;
    style.text_styles.insert(
        egui::TextStyle::Body,
        egui::FontId::proportional(p.base_font_size),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        egui::FontId::proportional((p.base_font_size - 0.5).max(10.5)),
    );
    style.text_styles.insert(
        egui::TextStyle::Small,
        egui::FontId::proportional((p.base_font_size - 2.0).max(10.0)),
    );
    style.text_styles.insert(
        egui::TextStyle::Monospace,
        egui::FontId::monospace(p.code_font_size),
    );
    style.text_styles.insert(
        egui::TextStyle::Heading,
        egui::FontId::proportional(p.base_font_size + 4.5),
    );
    ctx.set_style(style);
    ctx.options_mut(|o| {
        o.line_scroll_speed = 56.0;
        o.reduce_texture_memory = true;
    });
}

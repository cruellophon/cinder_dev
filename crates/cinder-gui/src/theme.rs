use crate::icons::{draw_icon, Icon};
use egui::{
    Color32, CornerRadius, FontData, FontDefinitions, FontFamily, Frame, Margin, Stroke, Visuals,
};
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

pub fn install_system_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(windows)]
    {
        let proportional_candidates = [
            r"C:\Windows\Fonts\segoeui.ttf",
            r"C:\Windows\Fonts\arial.ttf",
        ];
        for path in proportional_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("win_ui".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    fam.insert(0, "win_ui".to_owned());
                }
                break;
            }
        }

        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisb.ttf") {
            fonts
                .font_data
                .insert("win_ui_sb".to_owned(), FontData::from_owned(bytes).into());
            let mut sb_fam = fonts
                .families
                .get(&FontFamily::Proportional)
                .cloned()
                .unwrap_or_default();
            sb_fam.insert(0, "win_ui_sb".to_owned());
            fonts
                .families
                .insert(FontFamily::Name("semibold".into()), sb_fam);
        }

        if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
            fonts
                .font_data
                .insert("win_sym".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                let idx = usize::min(1, fam.len());
                fam.insert(idx, "win_sym".to_owned());
            }
            if let Some(sb) = fonts.families.get_mut(&FontFamily::Name("semibold".into())) {
                let idx = usize::min(2, sb.len());
                sb.insert(idx, "win_sym".to_owned());
            }
        }

        let mono_candidates = [
            r"C:\Windows\Fonts\CascadiaMono.ttf",
            r"C:\Windows\Fonts\CascadiaCode.ttf",
            r"C:\Windows\Fonts\consola.ttf",
        ];
        for path in mono_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("win_mono".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                    fam.insert(0, "win_mono".to_owned());
                }
                break;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        let proportional_candidates = [
            "/System/Library/Fonts/SFNS.ttf",
            "/System/Library/Fonts/HelveticaNeue.ttc",
            "/System/Library/Fonts/Supplemental/Arial.ttf",
        ];
        for path in proportional_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("mac_ui".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    fam.insert(0, "mac_ui".to_owned());
                }
                break;
            }
        }

        for path in [
            "/System/Library/Fonts/SFNSRounded.ttf",
            "/System/Library/Fonts/Helvetica.ttc",
        ] {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("mac_ui_sb".to_owned(), FontData::from_owned(bytes).into());
                let mut sb_fam = fonts
                    .families
                    .get(&FontFamily::Proportional)
                    .cloned()
                    .unwrap_or_default();
                sb_fam.insert(0, "mac_ui_sb".to_owned());
                fonts
                    .families
                    .insert(FontFamily::Name("semibold".into()), sb_fam);
                break;
            }
        }

        if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Apple Symbols.ttf") {
            fonts
                .font_data
                .insert("mac_sym".to_owned(), FontData::from_owned(bytes).into());
            if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                let idx = usize::min(1, fam.len());
                fam.insert(idx, "mac_sym".to_owned());
            }
            if let Some(sb) = fonts.families.get_mut(&FontFamily::Name("semibold".into())) {
                let idx = usize::min(2, sb.len());
                sb.insert(idx, "mac_sym".to_owned());
            }
        }

        let mono_candidates = [
            "/System/Library/Fonts/Menlo.ttc",
            "/System/Library/Fonts/Monaco.ttf",
            "/System/Library/Fonts/SFNSMono.ttf",
        ];
        for path in mono_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("mac_mono".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                    fam.insert(0, "mac_mono".to_owned());
                }
                break;
            }
        }
    }

    #[cfg(target_os = "linux")]
    {
        let proportional_candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
        ];
        for path in proportional_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("linux_ui".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    fam.insert(0, "linux_ui".to_owned());
                }
                break;
            }
        }

        let sym_candidates = [
            "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
            "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ];
        for path in sym_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("linux_sym".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
                    let idx = usize::min(1, fam.len());
                    fam.insert(idx, "linux_sym".to_owned());
                }
                break;
            }
        }

        let mono_candidates = [
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/ubuntu/UbuntuMono-R.ttf",
        ];
        for path in mono_candidates {
            if let Ok(bytes) = std::fs::read(path) {
                fonts
                    .font_data
                    .insert("linux_mono".to_owned(), FontData::from_owned(bytes).into());
                if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
                    fam.insert(0, "linux_mono".to_owned());
                }
                break;
            }
        }
    }

    if !fonts.families.contains_key(&FontFamily::Name("semibold".into())) {
        if let Some(prop) = fonts.families.get(&FontFamily::Proportional).cloned() {
            fonts
                .families
                .insert(FontFamily::Name("semibold".into()), prop);
        }
    }

    ctx.set_fonts(fonts);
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

/// Shared exact `40px` pane header ensuring continuous horizontal divider lines across all panes.
pub fn pane_header<R>(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let total_w = ui.available_width();
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(total_w, HEADER_HEIGHT), egui::Sense::hover());
    let inner_rect = rect.shrink2(egui::vec2(12.0, 0.0));
    let inner = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(inner_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
        add_contents,
    );
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(1.0_f32, p.border),
    );
    inner.inner
}

pub fn input_frame(p: &CinderPalette, focused: bool) -> Frame {
    let border = if focused {
        Stroke::new(1.2_f32, p.accent)
    } else {
        Stroke::new(1.0_f32, p.border)
    };
    Frame::new()
        .fill(p.bg_sidebar)
        .stroke(border)
        .corner_radius(CornerRadius::same(p.control_radius))
        .inner_margin(Margin::symmetric(10, 6))
}

pub fn badge(ui: &mut egui::Ui, label: &str, fg: Color32, bg: Color32) {
    let spread = fg.r().max(fg.g()).max(fg.b()) - fg.r().min(fg.g()).min(fg.b());
    let is_light = !ui.style().visuals.dark_mode;
    let (pill_fill, pill_stroke) = if spread > 45 {
        (
            Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), if is_light { 26 } else { 22 }),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    fg.r(),
                    fg.g(),
                    fg.b(),
                    if is_light { 82 } else { 64 },
                ),
            ),
        )
    } else {
        (
            bg,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), if is_light { 50 } else { 36 }),
            ),
        )
    };

    let rt = egui::RichText::new(label).size(11.0).strong().color(fg);
    let galley = egui::WidgetText::from(rt).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let pill_size = egui::vec2(
        (galley.size().x + 14.0).ceil(),
        (galley.size().y + 5.0).ceil().max(19.0),
    );
    let (rect, _) = ui.allocate_exact_size(pill_size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect(
            rect,
            CornerRadius::same(6),
            pill_fill,
            pill_stroke,
            egui::StrokeKind::Inside,
        );
        let text_pos = egui::pos2(
            rect.left() + 7.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
    }
}

pub fn ghost_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let widget_text: egui::WidgetText = text.into();
    let corner = CornerRadius::same(p.control_radius.saturating_sub(1).max(3));
    let resp = ui
        .scope(|ui| {
            let vis = &mut ui.style_mut().visuals;
            vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
            vis.widgets.inactive.bg_stroke = Stroke::NONE;
            vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.muted);
            vis.widgets.hovered.weak_bg_fill = p.bg_hover;
            vis.widgets.hovered.bg_fill = p.bg_hover;
            vis.widgets.hovered.bg_stroke = Stroke::NONE;
            vis.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
            vis.widgets.active.bg_fill = p.bg_card;
            vis.widgets.active.bg_stroke = Stroke::NONE;
            vis.widgets.open.bg_fill = p.bg_hover;
            vis.widgets.open.bg_stroke = Stroke::NONE;
            ui.add(
                egui::Button::new(widget_text)
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .corner_radius(corner)
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
        })
        .inner;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Writes `text` directly to the OS clipboard as well as egui's internal clipboard state.
pub fn copy_to_clipboard(ctx: &egui::Context, text: &str) {
    let owned = text.to_string();
    ctx.copy_text(owned.clone());
    std::thread::spawn(move || {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(owned);
        }
    });
}

/// Records a transient copy confirmation timestamp for a button ID.
pub fn mark_copied_feedback(ctx: &egui::Context, key: egui::Id) {
    let now = std::time::Instant::now();
    ctx.data_mut(|d| {
        d.insert_temp(key, now);
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(1850));
}

/// Returns `true` within 1.8s after `mark_copied_feedback` was called for `key`.
pub fn is_copied_recently(ctx: &egui::Context, key: egui::Id) -> bool {
    ctx.data(|d| {
        d.get_temp::<std::time::Instant>(key)
            .map(|t| t.elapsed() < std::time::Duration::from_millis(1800))
            .unwrap_or(false)
    })
}

pub fn underline_tab(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    active: bool,
    label: &str,
) -> egui::Response {
    let fg = if active { p.text } else { p.muted };
    let text = egui::RichText::new(label).color(fg);
    let text = if active { text.strong() } else { text };
    let resp = ui.scope(|ui| {
        let vis = &mut ui.style_mut().visuals;
        vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
        vis.widgets.inactive.bg_stroke = Stroke::NONE;
        vis.widgets.hovered.weak_bg_fill = p.bg_hover;
        vis.widgets.hovered.bg_fill = p.bg_hover;
        vis.widgets.hovered.bg_stroke = Stroke::NONE;
        vis.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
        ui.add(
            egui::Button::new(text)
                .fill(Color32::TRANSPARENT)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(6)),
        )
    })
    .inner;

    if active {
        ui.painter().hline(
            (resp.rect.left() + 4.0)..=(resp.rect.right() - 4.0),
            resp.rect.bottom() + 2.0,
            Stroke::new(2.0_f32, p.accent),
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn nav_row_with_icon(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    icon: Icon,
    active: bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let widget_text: egui::WidgetText = text.into();
    let desired = egui::vec2(ui.available_width(), 30.0);
    let (rect, resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if active {
            p.bg_card
        } else if resp.hovered() {
            p.bg_hover
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), fill);
        }
        if active {
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 2.0, rect.top() + 6.0),
                egui::vec2(2.5, rect.height() - 12.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), p.accent);
        }
        let icon_col = if active {
            p.accent_hot
        } else if resp.hovered() {
            p.text
        } else {
            p.muted
        };
        let fg = if active || resp.hovered() {
            p.text
        } else {
            p.muted
        };

        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.left() + 17.0, rect.center().y),
            egui::vec2(14.0, 14.0),
        );
        draw_icon(ui.painter(), icon_rect, icon, icon_col);

        let galley = widget_text.into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            (rect.width() - 38.0).max(20.0),
            egui::TextStyle::Button,
        );
        let text_pos = egui::pos2(
            rect.left() + 30.0,
            rect.center().y - galley.size().y * 0.5,
        );
        ui.painter().galley(text_pos, galley, fg);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn segmented_control<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    id_salt: &str,
    current: T,
    items: &[(T, &str)],
) -> Option<T> {
    let colored: Vec<(T, &str, Option<Color32>)> =
        items.iter().map(|&(v, l)| (v, l, None)).collect();
    segmented_control_colored(ui, p, id_salt, current, &colored)
}

pub fn segmented_control_colored<T: Copy + PartialEq>(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    _id_salt: &str,
    current: T,
    items: &[(T, &str, Option<Color32>)],
) -> Option<T> {
    let mut clicked = None;
    let active_bg = p.bg_hover;
    Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                ui.style_mut().spacing.button_padding = egui::vec2(9.0, 3.5);
                let rtl = ui.layout().prefer_right_to_left();
                let mut render_item = |val: T, lbl: &str, active_fg: Option<Color32>| {
                    let active = val == current;
                    let fill = if active {
                        active_bg
                    } else {
                        Color32::TRANSPARENT
                    };
                    let stroke = Stroke::NONE;
                    let fg = if active {
                        active_fg.unwrap_or(p.text)
                    } else {
                        p.muted
                    };
                    let text = if active {
                        egui::RichText::new(lbl).small().strong().color(fg)
                    } else {
                        egui::RichText::new(lbl).small().color(fg)
                    };
                    let resp = ui.scope(|ui| {
                        let vis = &mut ui.style_mut().visuals;
                        vis.widgets.inactive.weak_bg_fill = fill;
                        vis.widgets.inactive.bg_fill = fill;
                        vis.widgets.inactive.bg_stroke = stroke;
                        vis.widgets.hovered.weak_bg_fill = active_bg;
                        vis.widgets.hovered.bg_fill = active_bg;
                        vis.widgets.hovered.bg_stroke = stroke;
                        ui.add(
                            egui::Button::new(text)
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(CornerRadius::same(6)),
                        )
                    });
                    if resp.inner.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if resp.inner.clicked() && !active {
                        clicked = Some(val);
                    }
                };
                if rtl {
                    for &(val, lbl, active_fg) in items.iter().rev() {
                        render_item(val, lbl, active_fg);
                    }
                } else {
                    for &(val, lbl, active_fg) in items.iter() {
                        render_item(val, lbl, active_fg);
                    }
                }
            });
        });
    clicked
}

pub fn setting_group<R>(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    title: &str,
    subtitle: &str,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    if !title.is_empty() {
        ui.label(
            egui::RichText::new(title.to_ascii_uppercase())
                .size(11.5)
                .strong()
                .color(p.muted),
        );
    }
    if !subtitle.is_empty() {
        ui.label(egui::RichText::new(subtitle).small().color(p.muted));
    }
    if !title.is_empty() || !subtitle.is_empty() {
        ui.add_space(7.0);
    }
    Frame::new()
        .fill(p.bg_elev)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::symmetric(16, 13))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

pub fn setting_row_item(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    title: &str,
    subtitle: &str,
    with_divider: bool,
    right_ctrl: impl FnOnce(&mut egui::Ui),
) {
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            right_ctrl(ui);
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).strong().color(p.text));
                    if !subtitle.is_empty() {
                        ui.label(egui::RichText::new(subtitle).small().color(p.muted));
                    }
                });
            });
        });
    });
    ui.add_space(4.0);
    if with_divider {
        let y = ui.cursor().top();
        ui.painter()
            .hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
        ui.add_space(4.0);
    }
}

pub fn empty_state_block(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    icon: Icon,
    title: &str,
    subtitle: &str,
    action_label: Option<&str>,
) -> bool {
    let mut action_clicked = false;
    p.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_space(16.0);
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(42.0, 42.0), egui::Sense::hover());
            ui.painter().circle_filled(r.center(), 20.0, p.bg_card);
            ui.painter()
                .circle_stroke(r.center(), 20.0, Stroke::new(1.0_f32, p.border));
            draw_icon(
                ui.painter(),
                egui::Rect::from_center_size(r.center(), egui::vec2(18.0, 18.0)),
                icon,
                p.muted,
            );
            ui.add_space(8.0);
            ui.label(egui::RichText::new(title).strong().color(p.text));
            if !subtitle.is_empty() {
                ui.label(egui::RichText::new(subtitle).small().color(p.muted));
            }
            if let Some(lbl) = action_label {
                ui.add_space(10.0);
                if secondary_button(ui, p, lbl).clicked() {
                    action_clicked = true;
                }
            }
        });
        ui.add_space(16.0);
    });
    action_clicked
}

pub fn send_glow_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    generating: bool,
    enabled: bool,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let c = rect.center();
        let icon_rect = egui::Rect::from_center_size(c, egui::vec2(14.0, 14.0));
        if generating {
            ui.painter().circle_filled(
                c,
                18.0,
                Color32::from_rgba_unmultiplied(p.red.r(), p.red.g(), p.red.b(), 28),
            );
            ui.painter().circle_filled(c, 14.5, p.red);
            draw_icon(ui.painter(), icon_rect, Icon::Stop, Color32::WHITE);
        } else {
            let hot = enabled || resp.hovered();
            let outer_alpha = if resp.hovered() { 46 } else if hot { 24 } else { 14 };
            let inner_alpha = if resp.hovered() { 70 } else if hot { 42 } else { 26 };
            ui.painter().circle_filled(
                c,
                20.0,
                Color32::from_rgba_unmultiplied(
                    p.accent.r(),
                    p.accent.g(),
                    p.accent.b(),
                    outer_alpha,
                ),
            );
            ui.painter().circle_filled(
                c,
                16.2,
                Color32::from_rgba_unmultiplied(
                    p.accent_hot.r(),
                    p.accent_hot.g(),
                    p.accent_hot.b(),
                    inner_alpha,
                ),
            );
            ui.painter().circle_filled(
                c,
                14.5,
                if resp.hovered() { p.accent_hot } else { p.accent },
            );
            draw_icon(
                ui.painter(),
                icon_rect,
                Icon::ArrowUp,
                p.on_accent_fg(),
            );
        }
    }
    if resp.hovered() && (enabled || generating) {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn toggle_switch(ui: &mut egui::Ui, p: &CinderPalette, on: &mut bool) -> egui::Response {
    let desired = egui::vec2(34.0, 19.0);
    let (rect, mut resp) = ui.allocate_exact_size(desired, egui::Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if ui.is_rect_visible(rect) {
        let radius = rect.height() * 0.5;
        let how_on = ui.ctx().animate_bool_responsive(resp.id, *on);
        let off_fill = if p.is_light {
            p.bg_hover
        } else {
            Color32::from_rgb(40, 45, 58)
        };
        let track_fill = Color32::from_rgb(
            egui::lerp((off_fill.r() as f32)..=(p.accent.r() as f32), how_on) as u8,
            egui::lerp((off_fill.g() as f32)..=(p.accent.g() as f32), how_on) as u8,
            egui::lerp((off_fill.b() as f32)..=(p.accent.b() as f32), how_on) as u8,
        );
        let stroke_col = Color32::from_rgb(
            egui::lerp((p.border_strong.r() as f32)..=(p.accent.r() as f32), how_on) as u8,
            egui::lerp((p.border_strong.g() as f32)..=(p.accent.g() as f32), how_on) as u8,
            egui::lerp((p.border_strong.b() as f32)..=(p.accent.b() as f32), how_on) as u8,
        );
        ui.painter().rect(
            rect,
            CornerRadius::same(10),
            track_fill,
            Stroke::new(1.0_f32, stroke_col),
            egui::StrokeKind::Inside,
        );
        let knob_x = egui::lerp((rect.left() + radius)..=(rect.right() - radius), how_on);
        let knob_col = if *on { p.on_accent_fg() } else { p.text };
        ui.painter()
            .circle_filled(egui::pos2(knob_x, rect.center().y), radius - 3.0, knob_col);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn slim_progress_bar(ui: &mut egui::Ui, p: &CinderPalette, fraction: f32) {
    let w = ui.available_width().max(24.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 5.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let f = fraction.clamp(0.0, 1.0);
        ui.painter()
            .rect_filled(rect, CornerRadius::same(3), p.bg_card);
        if f > 0.0 {
            let fill_w = (rect.width() * f).max(6.0).min(rect.width());
            let fill_rect = egui::Rect::from_min_size(rect.min, egui::vec2(fill_w, rect.height()));
            let bar_col = if f > 0.95 { p.red } else { p.accent };
            ui.painter()
                .rect_filled(fill_rect, CornerRadius::same(3), bar_col);
        }
    }
}

pub fn slim_slider_u32(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    value: &mut u32,
    min: u32,
    max: u32,
) -> bool {
    let mut changed = false;
    let w = ui.available_width().clamp(64.0, 120.0);
    let (rect, mut resp) = ui.allocate_exact_size(egui::vec2(w, 18.0), egui::Sense::click_and_drag());
    let span = (max.saturating_sub(min)).max(1) as f32;
    let track_left = rect.left() + 6.0;
    let track_right = (rect.right() - 6.0).max(track_left + 1.0);
    let track_w = track_right - track_left;

    if resp.clicked() || resp.dragged() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - track_left) / track_w).clamp(0.0, 1.0);
            let next = min + (t * span).round() as u32;
            if next != *value {
                *value = next.clamp(min, max);
                changed = true;
                resp.mark_changed();
            }
        }
    }

    if ui.is_rect_visible(rect) {
        let frac = ((*value).clamp(min, max) - min) as f32 / span;
        let cy = rect.center().y;
        let track_bg = if p.is_light {
            p.bg_hover
        } else {
            Color32::from_rgb(40, 45, 58)
        };
        let track_rect =
            egui::Rect::from_min_max(egui::pos2(track_left, cy - 2.0), egui::pos2(track_right, cy + 2.0));
        ui.painter()
            .rect_filled(track_rect, CornerRadius::same(2), track_bg);
        let knob_x = track_left + track_w * frac;
        let fill_rect =
            egui::Rect::from_min_max(egui::pos2(track_left, cy - 2.0), egui::pos2(knob_x, cy + 2.0));
        ui.painter()
            .rect_filled(fill_rect, CornerRadius::same(2), p.accent);
        let knob_r = if resp.hovered() || resp.dragged() { 6.5 } else { 6.0 };
        ui.painter()
            .circle_filled(egui::pos2(knob_x, cy), knob_r, p.accent);
    }
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    changed
}

pub fn inline_icon(ui: &mut egui::Ui, icon: Icon, size: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        draw_icon(ui.painter(), rect, icon, color);
    }
}

#[allow(clippy::too_many_arguments)]
fn icon_label_button_impl(
    ui: &mut egui::Ui,
    text: impl Into<egui::WidgetText>,
    fg_idle: Color32,
    fg_hover: Color32,
    icon: Icon,
    icon_size: f32,
    icon_idle: Color32,
    icon_hover: Color32,
    trailing: bool,
    fill_idle: Color32,
    fill_hover: Color32,
    stroke_idle: Stroke,
    stroke_hover: Stroke,
    corner_radius: CornerRadius,
    pad: egui::Vec2,
) -> egui::Response {
    let widget_text: egui::WidgetText = text.into();
    let galley = widget_text.into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Button,
    );
    let gap = 5.5_f32;
    let total_w = (pad.x * 2.0 + galley.size().x + gap + icon_size).ceil();
    let total_h = (galley.size().y.max(icon_size) + pad.y * 2.0).ceil();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, total_h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = resp.hovered();
        let fill = if hovered { fill_hover } else { fill_idle };
        let stroke = if hovered { stroke_hover } else { stroke_idle };
        if fill != Color32::TRANSPARENT || stroke != Stroke::NONE {
            ui.painter()
                .rect(rect, corner_radius, fill, stroke, egui::StrokeKind::Inside);
        }
        let icon_col = if hovered { icon_hover } else { icon_idle };
        let fg_col = if hovered { fg_hover } else { fg_idle };
        let cy = rect.center().y;
        let (icon_x, text_x) = if trailing {
            (rect.right() - pad.x - icon_size * 0.5, rect.left() + pad.x)
        } else {
            (
                rect.left() + pad.x + icon_size * 0.5,
                rect.left() + pad.x + icon_size + gap,
            )
        };
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(icon_x, cy),
            egui::vec2(icon_size, icon_size),
        );
        draw_icon(ui.painter(), icon_rect, icon, icon_col);
        let text_pos = egui::pos2(text_x, cy - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, fg_col);
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn pill_button_with_icon(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    icon: Icon,
    label: &str,
    trailing: bool,
) -> egui::Response {
    let radius = if p.card_radius <= 6 {
        CornerRadius::same(p.control_radius.saturating_add(2))
    } else {
        CornerRadius::same(16)
    };
    icon_label_button_impl(
        ui,
        egui::RichText::new(label).small().color(p.text),
        p.text,
        p.text,
        icon,
        13.0,
        p.muted,
        p.text,
        trailing,
        p.bg_elev,
        p.bg_card,
        Stroke::new(1.0_f32, p.border),
        Stroke::new(1.0_f32, p.border_strong),
        radius,
        egui::vec2(12.0, 6.0),
    )
}

pub fn primary_button(ui: &mut egui::Ui, p: &CinderPalette, label: &str) -> egui::Response {
    let text_color = p.on_accent_fg();
    let corner = CornerRadius::same(p.control_radius);
    let resp = ui
        .scope(|ui| {
            let vis = &mut ui.style_mut().visuals;
            vis.widgets.hovered.weak_bg_fill = p.accent_hot;
            vis.widgets.hovered.bg_fill = p.accent_hot;
            vis.widgets.hovered.bg_stroke = Stroke::NONE;
            ui.add(
                egui::Button::new(egui::RichText::new(label).strong().color(text_color))
                    .fill(p.accent)
                    .stroke(Stroke::NONE)
                    .corner_radius(corner)
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
        })
        .inner;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn primary_button_with_icon(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    label: &str,
    icon: Icon,
    trailing: bool,
) -> egui::Response {
    let text_color = p.on_accent_fg();
    let pad = ui.spacing().button_padding;
    icon_label_button_impl(
        ui,
        egui::RichText::new(label).strong().color(text_color),
        text_color,
        text_color,
        icon,
        13.0,
        text_color,
        text_color,
        trailing,
        p.accent,
        p.accent_hot,
        Stroke::NONE,
        Stroke::NONE,
        CornerRadius::same(p.control_radius),
        pad,
    )
}

pub fn secondary_button(ui: &mut egui::Ui, p: &CinderPalette, label: &str) -> egui::Response {
    let corner = CornerRadius::same(p.control_radius);
    let resp = ui
        .scope(|ui| {
            let vis = &mut ui.style_mut().visuals;
            vis.widgets.inactive.weak_bg_fill = p.bg_card;
            vis.widgets.inactive.bg_fill = p.bg_card;
            vis.widgets.inactive.bg_stroke = Stroke::NONE;
            vis.widgets.hovered.weak_bg_fill = p.bg_hover;
            vis.widgets.hovered.bg_fill = p.bg_hover;
            vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
            ui.add(
                egui::Button::new(egui::RichText::new(label).color(p.text))
                    .fill(p.bg_card)
                    .stroke(Stroke::NONE)
                    .corner_radius(corner)
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
        })
        .inner;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn secondary_button_with_icon(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    label: &str,
    icon: Icon,
    trailing: bool,
) -> egui::Response {
    let pad = ui.spacing().button_padding;
    icon_label_button_impl(
        ui,
        egui::RichText::new(label).color(p.text),
        p.text,
        p.text,
        icon,
        13.0,
        p.muted,
        p.text,
        trailing,
        p.bg_card,
        p.bg_hover,
        Stroke::NONE,
        Stroke::new(1.0_f32, p.border_strong),
        CornerRadius::same(p.control_radius),
        pad,
    )
}

pub fn ghost_button_with_icon(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    text: impl Into<egui::WidgetText>,
    icon: Icon,
    icon_color: Color32,
    trailing: bool,
) -> egui::Response {
    icon_label_button_impl(
        ui,
        text,
        p.muted,
        p.text,
        icon,
        12.5,
        icon_color,
        icon_color,
        trailing,
        Color32::TRANSPARENT,
        p.bg_hover,
        Stroke::NONE,
        Stroke::NONE,
        CornerRadius::same(p.control_radius.saturating_sub(1).max(3)),
        egui::vec2(7.0, 4.0),
    )
}

pub fn danger_button(ui: &mut egui::Ui, p: &CinderPalette, label: &str) -> egui::Response {
    let corner = CornerRadius::same(p.control_radius.saturating_sub(1).max(3));
    let resp = ui.add(
        egui::Button::new(egui::RichText::new(label).strong().color(Color32::WHITE))
            .fill(p.red)
            .stroke(Stroke::new(1.0_f32, p.red))
            .corner_radius(corner)
            .wrap_mode(egui::TextWrapMode::Extend),
    );
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

pub fn quench_pill_button(ui: &mut egui::Ui, p: &CinderPalette, label: &str) -> egui::Response {
    let base_fill = Color32::from_rgba_unmultiplied(p.red.r(), p.red.g(), p.red.b(), 44);
    let hover_fill = Color32::from_rgba_unmultiplied(p.red.r(), p.red.g(), p.red.b(), 68);
    let corner = CornerRadius::same(p.control_radius.saturating_sub(2).max(3));
    let resp = ui
        .scope(|ui| {
            let vis = &mut ui.style_mut().visuals;
            vis.widgets.inactive.weak_bg_fill = base_fill;
            vis.widgets.inactive.bg_fill = base_fill;
            vis.widgets.inactive.bg_stroke = Stroke::NONE;
            vis.widgets.hovered.weak_bg_fill = hover_fill;
            vis.widgets.hovered.bg_fill = hover_fill;
            vis.widgets.hovered.bg_stroke = Stroke::NONE;
            ui.style_mut().spacing.button_padding = egui::vec2(9.0, 3.0);
            ui.add(
                egui::Button::new(egui::RichText::new(label).size(11.5).strong().color(p.red))
                    .fill(base_fill)
                    .stroke(Stroke::NONE)
                    .corner_radius(corner)
                    .wrap_mode(egui::TextWrapMode::Extend),
            )
        })
        .inner;
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn mix_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let lerp = |x: u8, y: u8| -> u8 {
        ((x as f32) * (1.0 - t) + (y as f32) * t).round().clamp(0.0, 255.0) as u8
    };
    Color32::from_rgb(lerp(a.r(), b.r()), lerp(a.g(), b.g()), lerp(a.b(), b.b()))
}

pub fn draw_cinder_flame(painter: &egui::Painter, center: egui::Pos2, r: f32, p: &CinderPalette) {
    let t = painter.ctx().input(|i| i.time) as f32;
    let pulse = (t * 2.6).sin() * 0.5 + 0.5;

    let outer_col = mix_color(p.accent, p.bg_sidebar, 0.22);
    let core_col = mix_color(p.accent, p.accent_hot, 0.44);
    let spark_col = mix_color(core_col, Color32::WHITE, 0.34);

    // Rich warm multi-step radial glow retained behind the orbiting arcs
    let glow_steps: &[(f32, u8)] = &[
        (1.92 + pulse * 0.22, 2),
        (1.58 + pulse * 0.16, 4),
        (1.30 + pulse * 0.10, 7),
        (1.06 + pulse * 0.06, 12),
        (0.84, 22),
    ];
    for &(scale, alpha) in glow_steps {
        painter.circle_filled(
            center,
            r * scale,
            Color32::from_rgba_unmultiplied(outer_col.r(), outer_col.g(), outer_col.b(), alpha),
        );
    }

    // Translucent dark-warm orb body + outer orbital track ring
    painter.circle_filled(
        center,
        r * 0.76,
        Color32::from_rgba_unmultiplied(outer_col.r(), outer_col.g(), outer_col.b(), 36),
    );
    painter.circle_stroke(
        center,
        r * 0.80,
        Stroke::new(
            (r * 0.04).clamp(0.8, 1.8),
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 72),
        ),
    );

    // Primary rotating energy arc mirroring the working indicator
    let arc_steps = 18usize;
    let outer_orbit_r = r * 0.80;
    let arc1_start = t * 2.15;
    let arc1_span = 2.15_f32;
    let mut pts1 = Vec::with_capacity(arc_steps + 1);
    for i in 0..=arc_steps {
        let a = arc1_start + (i as f32 / arc_steps as f32) * arc1_span;
        pts1.push(egui::pos2(
            center.x + a.cos() * outer_orbit_r,
            center.y + a.sin() * outer_orbit_r,
        ));
    }
    painter.add(egui::Shape::line(
        pts1,
        Stroke::new(
            (r * 0.095).clamp(1.2, 3.6),
            Color32::from_rgba_unmultiplied(core_col.r(), core_col.g(), core_col.b(), 220),
        ),
    ));
    let tip_angle = arc1_start + arc1_span;
    painter.circle_filled(
        egui::pos2(
            center.x + tip_angle.cos() * outer_orbit_r,
            center.y + tip_angle.sin() * outer_orbit_r,
        ),
        (r * 0.085).clamp(1.1, 3.2),
        Color32::from_rgba_unmultiplied(spark_col.r(), spark_col.g(), spark_col.b(), 235),
    );

    // Secondary counter-rotating inner arc
    let inner_orbit_r = r * 0.56;
    let arc2_start = -t * 2.95 + 1.35;
    let arc2_span = 1.70_f32;
    let mut pts2 = Vec::with_capacity(arc_steps + 1);
    for i in 0..=arc_steps {
        let a = arc2_start + (i as f32 / arc_steps as f32) * arc2_span;
        pts2.push(egui::pos2(
            center.x + a.cos() * inner_orbit_r,
            center.y + a.sin() * inner_orbit_r,
        ));
    }
    painter.add(egui::Shape::line(
        pts2,
        Stroke::new(
            (r * 0.065).clamp(1.0, 2.4),
            Color32::from_rgba_unmultiplied(spark_col.r(), spark_col.g(), spark_col.b(), 170),
        ),
    ));

    // Glowing ember orb core + hot heart + soft specular glint
    painter.circle_filled(
        center,
        r * (0.36 + pulse * 0.035),
        Color32::from_rgba_unmultiplied(core_col.r(), core_col.g(), core_col.b(), 215),
    );
    painter.circle_filled(
        center,
        r * (0.22 + pulse * 0.025),
        Color32::from_rgba_unmultiplied(spark_col.r(), spark_col.g(), spark_col.b(), 235),
    );
    if r >= 7.0 {
        painter.circle_filled(
            egui::pos2(center.x - r * 0.085, center.y - r * 0.085),
            (r * 0.075).max(0.9),
            Color32::from_rgba_unmultiplied(255, 245, 232, 165),
        );
    }
}

/// Request a GPU-friendly ~15 Hz animation cadence while focused (backing off to 4 Hz
/// in the background) so OpenGL SwapBuffers never fights a 100%-saturated local LLM GPU queue.
pub fn request_smooth_anim_repaint(ctx: &egui::Context) {
    if ctx.input(|i| i.focused) {
        ctx.request_repaint_after(std::time::Duration::from_millis(66));
    } else {
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// Draw the Cinder glowing orb animated smoothly at ~15 Hz when focused.
pub fn draw_cinder_orb_animated(
    ui: &mut egui::Ui,
    center: egui::Pos2,
    r: f32,
    p: &CinderPalette,
) {
    request_smooth_anim_repaint(ui.ctx());
    draw_cinder_flame(ui.painter(), center, r, p);
}

/// Draw a compact animated orbiting-arc & pulsing-core working indicator.
pub fn draw_working_indicator(
    ui: &mut egui::Ui,
    center: egui::Pos2,
    radius: f32,
    p: &CinderPalette,
) {
    request_smooth_anim_repaint(ui.ctx());
    let t = ui.input(|i| i.time) as f32;
    let pulse = (t * 3.4).sin() * 0.5 + 0.5;
    let painter = ui.painter();

    // Soft breathing halo
    let halo_alpha = (16.0 + pulse * 30.0) as u8;
    painter.circle_filled(
        center,
        radius * (0.98 + pulse * 0.42),
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), halo_alpha),
    );

    // Subtle track ring
    painter.circle_stroke(
        center,
        radius * 0.85,
        Stroke::new(
            1.1_f32,
            Color32::from_rgba_unmultiplied(p.border.r(), p.border.g(), p.border.b(), 130),
        ),
    );

    // Smooth rotating arc
    let arc_start = t * 4.2;
    let arc_span = 1.95_f32;
    let steps = 8usize;
    let mut pts = Vec::with_capacity(steps + 1);
    let orbit_r = radius * 0.85;
    for i in 0..=steps {
        let a = arc_start + (i as f32 / steps as f32) * arc_span;
        pts.push(egui::pos2(
            center.x + a.cos() * orbit_r,
            center.y + a.sin() * orbit_r,
        ));
    }
    painter.add(egui::Shape::line(
        pts,
        Stroke::new(1.5_f32, mix_color(p.accent, p.accent_hot, 0.5)),
    ));

    // Pulsing core dot
    painter.circle_filled(
        center,
        (radius * (0.30 + 0.08 * pulse)).max(1.4),
        p.accent_hot,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_all_themes_and_accents() {
        for th in [
            "cinder_forge",
            "singularity_obsidian",
            "carbon_midnight",
            "midnight_indigo",
            "nordic_slate",
            "evergreen_dark",
            "paper_light",
        ] {
            for acc in [
                "cinder", "amber", "blue", "cyan", "emerald", "violet", "rose", "mono",
            ] {
                let ui = UiCustomization {
                    theme: th.into(),
                    accent_color: acc.into(),
                    ..Default::default()
                };
                let pal = CinderPalette::from_ui(&ui);
                assert_ne!(pal.bg, pal.text);
                if th == "paper_light" {
                    assert!(pal.is_light);
                } else {
                    assert!(!pal.is_light);
                }
            }
        }
    }

    #[test]
    fn visual_customization_scales_and_presets_resolve_cleanly() {
        let font_sizes: Vec<f32> = ["xs", "compact", "default", "comfortable", "xl", "xxl"]
            .iter()
            .map(|&s| {
                CinderPalette::from_ui(&UiCustomization {
                    font_scale: s.into(),
                    ..Default::default()
                })
                .base_font_size
            })
            .collect();
        for w in font_sizes.windows(2) {
            assert!(w[0] < w[1], "font_scale should strictly increase: {font_sizes:?}");
        }

        let code_sizes: Vec<f32> = ["xs", "small", "default", "large", "xl"]
            .iter()
            .map(|&s| {
                CinderPalette::from_ui(&UiCustomization {
                    code_font_scale: s.into(),
                    ..Default::default()
                })
                .code_font_size
            })
            .collect();
        for w in code_sizes.windows(2) {
            assert!(w[0] < w[1], "code_font_scale should strictly increase: {code_sizes:?}");
        }

        assert!(
            CinderPalette::from_ui(&UiCustomization {
                ui_density: "compact".into(),
                ..Default::default()
            })
            .density_scale
                < CinderPalette::from_ui(&UiCustomization {
                    ui_density: "spacious".into(),
                    ..Default::default()
                })
                .density_scale
        );

        assert_eq!(
            CinderPalette::from_ui(&UiCustomization {
                chat_width: "narrow".into(),
                ..Default::default()
            })
            .chat_max_width,
            640.0
        );
        assert_eq!(
            CinderPalette::from_ui(&UiCustomization {
                chat_width: "full".into(),
                ..Default::default()
            })
            .chat_max_width,
            1320.0
        );

        assert_eq!(
            CinderPalette::from_ui(&UiCustomization {
                ambient_glow: "off".into(),
                ..Default::default()
            })
            .ambient_glow_mult,
            0.0
        );
        assert_eq!(
            CinderPalette::from_ui(&UiCustomization {
                ambient_glow: "vibrant".into(),
                ..Default::default()
            })
            .ambient_glow_mult,
            1.75
        );

        let sharp = CinderPalette::from_ui(&UiCustomization {
            corner_style: "sharp".into(),
            ..Default::default()
        });
        let soft = CinderPalette::from_ui(&UiCustomization {
            corner_style: "soft".into(),
            ..Default::default()
        });
        assert!(sharp.card_radius < soft.card_radius);
        assert!(sharp.control_radius < soft.control_radius);

        let unknown = CinderPalette::from_ui(&UiCustomization {
            font_scale: "mystery".into(),
            code_font_scale: "mystery".into(),
            ui_density: "mystery".into(),
            chat_width: "mystery".into(),
            ambient_glow: "mystery".into(),
            corner_style: "mystery".into(),
            ..Default::default()
        });
        let def = CinderPalette::from_ui(&UiCustomization::default());
        assert_eq!(unknown.base_font_size, def.base_font_size);
        assert_eq!(unknown.code_font_size, def.code_font_size);
        assert_eq!(unknown.density_scale, def.density_scale);
        assert_eq!(unknown.chat_max_width, def.chat_max_width);
        assert_eq!(unknown.ambient_glow_mult, def.ambient_glow_mult);
        assert_eq!(unknown.card_radius, def.card_radius);
        assert_eq!(unknown.control_radius, def.control_radius);
    }

    #[test]
    fn icon_label_buttons_stay_single_line_in_horizontal_wrapped() {
        let ctx = egui::Context::default();
        let pal = CinderPalette::from_ui(&UiCustomization::default());
        apply_palette(&ctx, &pal);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 400.0),
            )),
            ..Default::default()
        };
        let mut rects = Vec::new();
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(260.0, 300.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            rects.push(
                                pill_button_with_icon(
                                    ui,
                                    &pal,
                                    Icon::ArrowLeft,
                                    "Control Hub",
                                    false,
                                )
                                .rect,
                            );
                            rects.push(
                                primary_button_with_icon(
                                    ui,
                                    &pal,
                                    "Next",
                                    Icon::ArrowRight,
                                    true,
                                )
                                .rect,
                            );
                            rects.push(
                                secondary_button_with_icon(
                                    ui,
                                    &pal,
                                    "Open Appearance",
                                    Icon::ArrowRight,
                                    true,
                                )
                                .rect,
                            );
                            rects.push(
                                ghost_button_with_icon(
                                    ui,
                                    &pal,
                                    egui::RichText::new("Latest").small().color(pal.accent_hot),
                                    Icon::ArrowDown,
                                    pal.accent_hot,
                                    false,
                                )
                                .rect,
                            );
                        });
                    },
                );
            });
        });
        assert_eq!(rects.len(), 4);
        for r in rects {
            assert!(r.height() <= 36.0, "icon button wrapped unexpectedly: {r:?}");
            assert!(r.width() > 40.0, "icon button too narrow: {r:?}");
        }
    }

    #[test]
    fn badges_in_horizontal_wrapped_wrap_to_new_row_without_vertical_pillar() {
        let ctx = egui::Context::default();
        let pal = CinderPalette::from_ui(&UiCustomization::default());
        apply_palette(&ctx, &pal);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 500.0),
            )),
            ..Default::default()
        };
        let mut measured_h = 0.0_f32;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(360.0, 400.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let resp = ui.horizontal_wrapped(|ui| {
                            for name in [
                                "git_status",
                                "git_diff_unstaged",
                                "git_diff_staged",
                                "git_diff",
                                "git_commit",
                                "git_add",
                                "git_reset",
                                "git_log",
                                "git_create_branch",
                                "git_checkout",
                                "git_merge",
                                "git_show",
                                "git_branch",
                                "git_remote",
                                "open_nodes",
                            ] {
                                badge(ui, name, pal.green, pal.bg_elev);
                            }
                        });
                        measured_h = resp.response.rect.height();
                    },
                );
            });
        });
        assert!(
            measured_h > 30.0 && measured_h < 130.0,
            "badges stacked vertically or failed to wrap: height={measured_h}"
        );
    }

    #[test]
    fn buttons_in_horizontal_wrapped_never_collapse_into_vertical_pillar() {
        let ctx = egui::Context::default();
        let pal = CinderPalette::from_ui(&UiCustomization::default());
        apply_palette(&ctx, &pal);
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(320.0, 400.0),
            )),
            ..Default::default()
        };
        let mut btn_heights = Vec::new();
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(240.0, 300.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.horizontal_wrapped(|ui| {
                            for lbl in [
                                "/plan · Plan First [Tab]",
                                "/grill-me · Grill Me (Interview)",
                                "/review · Code & Uni Review",
                                "/verify · Verify & Self-Fix",
                            ] {
                                let r = ghost_button(ui, &pal, egui::RichText::new(lbl).small());
                                btn_heights.push(r.rect.height());
                                let r2 = secondary_button(ui, &pal, lbl);
                                btn_heights.push(r2.rect.height());
                            }
                        });
                    },
                );
            });
        });
        assert!(!btn_heights.is_empty());
        for h in btn_heights {
            assert!(
                h <= 34.0,
                "button collapsed into vertical letter pillar: height={h}"
            );
        }
    }

    #[test]
    fn on_accent_fg_preserves_contrast_across_all_themes_and_accents() {
        for theme in [
            "cinder_forge",
            "singularity_obsidian",
            "carbon_midnight",
            "midnight_indigo",
            "nordic_slate",
            "evergreen_dark",
            "paper_light",
        ] {
            for accent in [
                "cinder", "amber", "blue", "cyan", "emerald", "violet", "rose", "mono",
            ] {
                let ui = UiCustomization {
                    theme: theme.into(),
                    accent_color: accent.into(),
                    ..Default::default()
                };
                let pal = CinderPalette::from_ui(&ui);
                let fg = pal.on_accent_fg();
                let lum_a = 0.299 * pal.accent.r() as f32
                    + 0.587 * pal.accent.g() as f32
                    + 0.114 * pal.accent.b() as f32;
                let lum_fg =
                    0.299 * fg.r() as f32 + 0.587 * fg.g() as f32 + 0.114 * fg.b() as f32;
                assert!(
                    (lum_a - lum_fg).abs() >= 75.0,
                    "low foreground contrast for theme={theme}, accent={accent}: acc_lum={lum_a}, fg_lum={lum_fg}"
                );
            }
        }
    }
}

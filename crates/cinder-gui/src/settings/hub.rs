use crate::app_state::{
    resolve_model_display_name, AgentSubTab, ExtensionsSubTab, GuiState, ModelsSubTab, SettingsTab,
};
use crate::backend::{BackendHandle, UiSnapshot};
use crate::icons::{draw_icon, Icon};
use crate::theme::{
    bento_card_frame, inline_icon, quench_pill_button, segmented_control,
    segmented_control_colored, slim_progress_bar, slim_slider_u32, toggle_switch, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_net::PrivacyMode;
use harness_store::{AgentMode, CloudOutsourcingPolicy, FallbackPolicy};
use std::sync::Arc;

fn bento_card_header(ui: &mut egui::Ui, p: &CinderPalette, icon: Icon, title: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (ir, _) = ui.allocate_exact_size(egui::vec2(14.0, 14.0), egui::Sense::hover());
        draw_icon(ui.painter(), ir, icon, p.muted);
        ui.label(
            egui::RichText::new(title)
                .size(11.0)
                .strong()
                .color(p.muted),
        );
    });
}

fn bento_drill_link(ui: &mut egui::Ui, p: &CinderPalette, label: &str) -> egui::Response {
    let clean = label.trim_end_matches(" →");
    let rt = egui::RichText::new(clean).small().color(p.accent_hot);
    let galley = egui::WidgetText::from(rt).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        f32::INFINITY,
        egui::TextStyle::Small,
    );
    let icon_size = 11.5_f32;
    let gap = 4.0_f32;
    let total_size = egui::vec2(
        (galley.size().x + gap + icon_size).ceil(),
        galley.size().y.max(icon_size).ceil(),
    );
    let (rect, resp) = ui.allocate_exact_size(total_size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let text_pos = egui::pos2(rect.left(), rect.center().y - galley.size().y * 0.5);
        ui.painter().galley(text_pos, galley, p.accent_hot);
        let icon_rect = egui::Rect::from_center_size(
            egui::pos2(rect.right() - icon_size * 0.5, rect.center().y),
            egui::vec2(icon_size, icon_size),
        );
        draw_icon(ui.painter(), icon_rect, Icon::ArrowRight, p.accent_hot);
        if resp.hovered() {
            let y = rect.bottom() - 1.0;
            ui.painter()
                .hline(rect.x_range(), y, Stroke::new(1.0_f32, p.accent_hot));
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn clean_gpu_display_name(raw: &str) -> String {
    let trimmed = raw.trim();
    let short = trimmed
        .strip_prefix("NVIDIA GeForce ")
        .or_else(|| trimmed.strip_prefix("NVIDIA "))
        .or_else(|| trimmed.strip_prefix("AMD Radeon "))
        .unwrap_or(trimmed);
    short.trim().to_string()
}

pub(super) fn render_bento_control_hub(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
    col_w: f32,
) {
    let cols = if col_w >= 860.0 {
        3
    } else if col_w >= 560.0 {
        2
    } else {
        1
    };
    let gap = 14.0_f32;
    let card_inner_h = if cols > 1 { 188.0 } else { 0.0 };

    let render_card_slot = |ui: &mut egui::Ui, slot: usize, state: &mut GuiState| {
        let slot_w = ui.available_width();
        match slot {
        // Card 1: Privacy & Trust
        0 => {
            bento_card_frame(p, false).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                let audit = &snap.privacy_audit;
                let is_hybrid = audit.privacy_mode == PrivacyMode::Hybrid;
                ui.horizontal(|ui| {
                    bento_card_header(ui, p, Icon::Shield, "PRIVACY & TRUST");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let dot = if is_hybrid { p.amber } else { p.green };
                        let (dr, dresp) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        if ui.is_rect_visible(dr) {
                            ui.painter().circle_filled(dr.center(), 4.0, dot);
                        }
                        dresp.on_hover_text(if is_hybrid {
                            "Hybrid mode: configured cloud providers allowed"
                        } else {
                            "Strict Local mode: all external traffic blocked"
                        });
                    });
                });
                ui.add_space(12.0);
                if let Some(next_mode) = segmented_control_colored(
                    ui,
                    p,
                    "bento_privacy_mode",
                    audit.privacy_mode,
                    &[
                        (PrivacyMode::StrictLocal, "Strict Local", Some(p.green)),
                        (PrivacyMode::Hybrid, "Hybrid", Some(p.amber)),
                    ],
                ) {
                    backend.set_privacy(next_mode);
                }
                ui.add_space(14.0);
                let active_ws = snap.settings.active_workspace_path.trim();
                if !active_ws.is_empty() {
                    let mut trusted = snap
                        .settings
                        .is_workspace_trusted(std::path::Path::new(active_ws));
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Workspace Rules Trusted")
                                .small()
                                .color(p.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if toggle_switch(ui, p, &mut trusted).changed() {
                                backend.set_workspace_trusted(active_ws.to_string(), trusted);
                            }
                        });
                    });
                } else {
                    ui.label(
                        egui::RichText::new("Standalone mode — no workspace rules loaded")
                            .small()
                            .color(p.muted),
                    );
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if bento_drill_link(
                        ui,
                        p,
                        &format!("{} blocked · Audit Log", audit.external_requests_blocked),
                    )
                    .on_hover_text(format!(
                        "{} loopback requests recorded",
                        audit.total_loopback_requests
                    ))
                    .clicked()
                    {
                        state.open_settings(SettingsTab::PrivacySecurity);
                    }
                });
            });
        }
        // Card 2: Active Brain & Routing
        1 => {
            bento_card_frame(p, false).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                bento_card_header(ui, p, Icon::GitBranch, "BRAIN & ROUTING");
                ui.add_space(12.0);

                let models = state.selectable_models(true);
                let is_orch = snap
                    .active_session
                    .as_ref()
                    .map(|s| s.mode == AgentMode::Orchestrator)
                    .unwrap_or(false);
                let cur_id = if is_orch {
                    snap.settings.orchestrator.planner_model_id.clone()
                } else {
                    snap.settings.active_model_id.clone()
                };
                let cur_lbl = if cur_id.trim().is_empty() || cur_id.eq_ignore_ascii_case("auto") {
                    "Auto (Best Model)".to_string()
                } else {
                    resolve_model_display_name(snap, &cur_id)
                };
                ui.scope(|ui| {
                    let vis = &mut ui.style_mut().visuals;
                    vis.widgets.inactive.weak_bg_fill = p.bg_card;
                    vis.widgets.inactive.bg_fill = p.bg_card;
                    vis.widgets.inactive.bg_stroke = Stroke::NONE;
                    vis.widgets.hovered.weak_bg_fill = p.bg_hover;
                    vis.widgets.hovered.bg_fill = p.bg_hover;
                    vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
                    ui.style_mut().spacing.button_padding = egui::vec2(10.0, 6.0);
                    egui::ComboBox::from_id_salt("bento_active_model_combo")
                        .selected_text(egui::RichText::new(&cur_lbl).small().color(p.text))
                        .width((slot_w - 38.0).max(150.0))
                        .show_ui(ui, |ui| {
                            crate::theme::input_frame(p, false).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.hub_model_search)
                                        .hint_text("Filter models (claude, gpt, gemini)...")
                                        .desired_width(f32::INFINITY)
                                        .frame(false),
                                );
                            });
                            ui.add_space(4.0);
                            let hq = state.hub_model_search.trim().to_ascii_lowercase();
                            let mut any_hub_match = false;
                            for m in &models {
                                if !hq.is_empty()
                                    && !m.display_name.to_ascii_lowercase().contains(&hq)
                                    && !m.canonical_name.to_ascii_lowercase().contains(&hq)
                                    && !m.id.to_ascii_lowercase().contains(&hq)
                                    && !m.provider_label.to_ascii_lowercase().contains(&hq)
                                    && !m.vendor.to_ascii_lowercase().contains(&hq)
                                {
                                    continue;
                                }
                                any_hub_match = true;
                                let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                                if ui.selectable_label(cur_id == m.id, lbl).clicked() {
                                    let chosen = m.id.clone();
                                    if is_orch {
                                        let mut o = snap.settings.orchestrator.clone();
                                        o.planner_model_id = chosen;
                                        backend.save_ui_and_orch(None, Some(o));
                                    } else {
                                        backend.update_settings(move |s| {
                                            s.active_model_id = chosen;
                                        });
                                    }
                                }
                            }
                            if !any_hub_match {
                                ui.label(
                                    egui::RichText::new("No matching models.")
                                        .small()
                                        .color(p.muted),
                                );
                            }
                        });
                });

                ui.add_space(10.0);
                let cur_policy = if !snap.settings.auto_switch_models {
                    FallbackPolicy::Strict
                } else {
                    snap.settings.fallback_policy
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Fallback").small().color(p.muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(next_p) = segmented_control(
                            ui,
                            p,
                            "bento_fallback_seg",
                            cur_policy,
                            &[
                                (FallbackPolicy::Ask, "Ask"),
                                (FallbackPolicy::AutoChain, "Chain"),
                                (FallbackPolicy::Strict, "Never"),
                            ],
                        ) {
                            backend.update_settings(move |s| {
                                s.fallback_policy = next_p;
                                s.auto_switch_models = next_p != FallbackPolicy::Strict;
                            });
                        }
                    });
                });

                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Outsource").small().color(p.muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(next_o) = segmented_control(
                            ui,
                            p,
                            "bento_outsource_seg",
                            snap.settings.cloud_outsourcing_policy,
                            &[
                                (CloudOutsourcingPolicy::Manual, "Manual"),
                                (CloudOutsourcingPolicy::Assisted, "Assist"),
                                (CloudOutsourcingPolicy::Autonomous, "Auto"),
                            ],
                        ) {
                            backend.update_settings(move |s| {
                                s.cloud_outsourcing_policy = next_o;
                            });
                        }
                    });
                });

                ui.add_space(6.0);
                let cur_eff = match snap.settings.ui.thinking_effort.as_str() {
                    "standard" => "standard",
                    "deep" => "deep",
                    _ => "off",
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Effort").small().color(p.muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(next_eff) = segmented_control(
                            ui,
                            p,
                            "bento_effort_seg",
                            cur_eff,
                            &[("off", "Off"), ("standard", "Std"), ("deep", "Deep")],
                        ) {
                            let mut next_ui = snap.settings.ui.clone();
                            next_ui.thinking_effort = next_eff.into();
                            backend.save_ui_and_orch(Some(next_ui), None);
                        }
                    });
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if bento_drill_link(ui, p, "API Keys & Quotas").clicked() {
                        state.open_models_settings(ModelsSubTab::Providers);
                    }
                });
            });
        }
        // Card 3: Look & Feel
        2 => {
            bento_card_frame(p, false).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                bento_card_header(ui, p, Icon::Palette, "LOOK & FEEL");
                ui.add_space(12.0);

                let mut ui_cfg = snap.settings.ui.clone();
                let mut changed = false;

                // 4 separate rounded theme tiles with active orange border
                let themes = [
                    ("cinder_forge", "Slate"),
                    ("singularity_obsidian", "Obsidian"),
                    ("nordic_slate", "Nordic"),
                    ("paper_light", "Light"),
                ];
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let avail = ui.available_width();
                    let tile_w = ((avail - 6.0 * 3.0) / 4.0).max(38.0);
                    for (tid, lbl) in themes {
                        let active = ui_cfg.theme == tid;
                        let fill = if active { p.bg_hover } else { p.bg_card };
                        let stroke = if active {
                            Stroke::new(1.0_f32, p.accent)
                        } else {
                            Stroke::NONE
                        };
                        let text = if active {
                            egui::RichText::new(lbl).small().strong().color(p.text)
                        } else {
                            egui::RichText::new(lbl).small().color(p.muted)
                        };
                        let (r, resp) =
                            ui.allocate_exact_size(egui::vec2(tile_w, 28.0), egui::Sense::click());
                        if ui.is_rect_visible(r) {
                            let bg = if !active && resp.hovered() {
                                p.bg_hover
                            } else {
                                fill
                            };
                            ui.painter().rect(
                                r,
                                CornerRadius::same(7),
                                bg,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                            let galley = egui::WidgetText::from(text).into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                tile_w,
                                egui::TextStyle::Small,
                            );
                            ui.painter().galley(
                                egui::pos2(
                                    r.center().x - galley.size().x * 0.5,
                                    r.center().y - galley.size().y * 0.5,
                                ),
                                galley,
                                p.text,
                            );
                        }
                        if resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if resp.clicked() && !active {
                            ui_cfg.theme = tid.into();
                            changed = true;
                        }
                    }
                });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Accent").small().color(p.muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 7.0;
                        // Rendered right-to-left so left-to-right matches: Ember, Gold, Cobalt, Emerald, Violet
                        for (k, lbl, col) in [
                            ("violet", "Violet", Color32::from_rgb(139, 92, 246)),
                            ("emerald", "Emerald", Color32::from_rgb(16, 185, 129)),
                            ("blue", "Cobalt", Color32::from_rgb(59, 130, 246)),
                            ("amber", "Gold", Color32::from_rgb(229, 153, 62)),
                            ("cinder", "Ember", Color32::from_rgb(244, 113, 59)),
                        ] {
                            let sel = ui_cfg.accent_color == k;
                            let (r, resp) = ui.allocate_exact_size(
                                egui::vec2(24.0, 24.0),
                                egui::Sense::click(),
                            );
                            if ui.is_rect_visible(r) {
                                if sel {
                                    ui.painter().circle_stroke(
                                        r.center(),
                                        11.0,
                                        Stroke::new(2.0_f32, p.text),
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

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Wrap Code").small().color(p.text));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle_switch(ui, p, &mut ui_cfg.wrap_code_blocks).changed() {
                            changed = true;
                        }
                    });
                });

                if changed {
                    backend.save_ui_and_orch(Some(ui_cfg), None);
                }

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if bento_drill_link(ui, p, "Fonts, Themes & Layout")
                        .on_hover_text(
                            "Open Appearance settings (6 colorways, 8 accents, font & code size, density, width, corners)",
                        )
                        .clicked()
                    {
                        state.open_settings(SettingsTab::General);
                    }
                });
            });
        }
        // Card 4: Local GPU Forge
        3 => {
            bento_card_frame(p, false).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                let gpu = snap.hardware.gpus.first();
                let vram_used = gpu.map(|g| g.vram_used_mb).unwrap_or(0);
                let vram_tot = gpu.map(|g| g.vram_total_mb).unwrap_or(0).max(1);
                ui.horizontal(|ui| {
                    bento_card_header(ui, p, Icon::Cpu, "LOCAL GPU FORGE");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if snap.server_status.running || vram_used > 0 {
                            if quench_pill_button(ui, p, "Quench").clicked() {
                                backend.stop_all_local_models();
                            }
                        } else {
                            ui.label(egui::RichText::new("Cold").small().color(p.muted));
                        }
                    });
                });
                ui.add_space(10.0);

                let gpu_name = gpu
                    .map(|g| clean_gpu_display_name(&g.name))
                    .unwrap_or_else(|| "GPU VRAM".to_string());
                let vram_used_gb = vram_used as f32 / 1024.0;
                let vram_tot_gb = (vram_tot as f32 / 1024.0).round().max(1.0);
                ui.horizontal(|ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(gpu_name)
                                .small()
                                .strong()
                                .color(p.text),
                        )
                        .truncate(),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let tps_opt = snap.server_status.telemetry.last_tokens_per_sec;
                        let metrics_txt = if let Some(tps) = tps_opt {
                            format!("{vram_used_gb:.1}/{vram_tot_gb:.0} GB · {tps:.1} tok/s")
                        } else {
                            format!("{vram_used_gb:.1}/{vram_tot_gb:.0} GB")
                        };
                        ui.label(
                            egui::RichText::new(metrics_txt)
                                .small()
                                .monospace()
                                .color(p.muted),
                        );
                    });
                });
                ui.add_space(5.0);
                slim_progress_bar(ui, p, vram_used as f32 / vram_tot as f32);

                ui.add_space(12.0);
                let cur_ctx = snap.settings.local_ctx_size;
                let cur_kv = snap.settings.local_kv_cache_type.as_str();
                let ctx_lbl = if cur_kv.eq_ignore_ascii_case("q8_0") || cur_kv.is_empty() {
                    "Ctx".to_string()
                } else {
                    format!("Ctx · {cur_kv}")
                };
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(ctx_lbl).small().color(p.muted))
                        .on_hover_text(format!("KV-cache quant: {cur_kv}"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(next_ctx) = segmented_control_colored(
                            ui,
                            p,
                            "bento_ctx_seg",
                            cur_ctx,
                            &[
                                (8192_u32, "8k", Some(p.accent_hot)),
                                (16384_u32, "16k", Some(p.accent_hot)),
                                (32768_u32, "32k", Some(p.accent_hot)),
                                (65536_u32, "64k", Some(p.accent_hot)),
                            ],
                        ) {
                            state.ctx_size_draft = next_ctx.to_string();
                            backend.update_settings(move |s| {
                                s.local_ctx_size = next_ctx;
                            });
                        }
                    });
                });

                ui.add_space(10.0);
                let mut unload_after = snap.settings.ui.unload_after_turn;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Auto-quench")
                            .small()
                            .color(p.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle_switch(ui, p, &mut unload_after).changed() {
                            let mut next_ui = snap.settings.ui.clone();
                            next_ui.unload_after_turn = unload_after;
                            backend.save_ui_and_orch(Some(next_ui), None);
                        }
                    });
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if bento_drill_link(ui, p, "GGUF Vault & HF Downloads").clicked() {
                        state.open_models_settings(ModelsSubTab::Vault);
                    }
                });
            });
        }
        // Card 5: Agent & Autonomy
        4 => {
            bento_card_frame(p, false).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                let enabled_rt_cnt = snap
                    .settings
                    .allowed_runtimes
                    .iter()
                    .filter(|r| r.enabled)
                    .count();
                bento_card_header(ui, p, Icon::Sliders, "AGENT & AUTONOMY");
                ui.add_space(12.0);

                let mut auto_edits = snap.settings.auto_approve_edits;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Auto-approve edits")
                            .small()
                            .color(p.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle_switch(ui, p, &mut auto_edits).changed() {
                            backend.update_settings(move |s| {
                                s.auto_approve_edits = auto_edits;
                            });
                        }
                    });
                });

                ui.add_space(10.0);
                let mut auto_cmds = snap.settings.auto_approve_commands;
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("Auto-approve cmds")
                            .small()
                            .color(p.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if toggle_switch(ui, p, &mut auto_cmds).changed() {
                            backend.update_settings(move |s| {
                                s.auto_approve_commands = auto_cmds;
                            });
                        }
                    });
                });

                ui.add_space(10.0);
                let mut orch = snap.settings.orchestrator.clone();
                let mut steps_u32 = orch.max_autonomous_steps as u32;
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Max steps").small().color(p.muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(format!("{steps_u32}"))
                                .small()
                                .monospace()
                                .color(p.text),
                        );
                        if slim_slider_u32(ui, p, &mut steps_u32, 2, 32) {
                            orch.max_autonomous_steps = steps_u32 as usize;
                            backend.save_ui_and_orch(None, Some(orch));
                        }
                    });
                });

                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    if bento_drill_link(
                        ui,
                        p,
                        &format!("Allowed CLI Runtimes ({enabled_rt_cnt})"),
                    )
                    .clicked()
                    {
                        state.open_agent_settings(AgentSubTab::Autonomy);
                    }
                });
            });
        }
        // Card 6: Memory & Extensions
        _ => {
            bento_card_frame(p, snap.unread_inbox_count > 0).show(ui, |ui| {
                ui.set_width((slot_w - 36.0).max(160.0));
                if card_inner_h > 0.0 {
                    ui.set_min_height(card_inner_h);
                }
                bento_card_header(ui, p, Icon::Blocks, "MEMORY & EXTENSIONS");
                ui.add_space(12.0);

                let rows: Vec<(&str, String, Color32, usize)> = vec![
                    (
                        "USER.md & Workspace Rules",
                        if snap.memory.pending_proposals.is_empty() {
                            String::new()
                        } else {
                            format!("{} pending", snap.memory.pending_proposals.len())
                        },
                        if snap.memory.pending_proposals.is_empty() {
                            p.muted
                        } else {
                            p.amber
                        },
                        0,
                    ),
                    (
                        "MCP Servers & Plugins",
                        format!("{} active", snap.mcp_servers.len()),
                        if snap.mcp_servers.is_empty() {
                            p.muted
                        } else {
                            p.green
                        },
                        1,
                    ),
                    (
                        "Slash Skills & Playbooks",
                        if snap.unread_inbox_count > 0 {
                            format!(
                                "{} ready · {} unread",
                                snap.skills.len(),
                                snap.unread_inbox_count
                            )
                        } else {
                            format!("{} ready", snap.skills.len())
                        },
                        if snap.unread_inbox_count > 0 {
                            p.accent_hot
                        } else {
                            p.muted
                        },
                        2,
                    ),
                ];

                for (idx, (title, meta, col, action_id)) in rows.into_iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(8.0);
                    }
                    let row_resp = Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::NONE)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(title).small().color(p.text));
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        inline_icon(ui, Icon::ArrowRight, 12.0, col);
                                        if !meta.is_empty() {
                                            ui.label(
                                                egui::RichText::new(meta).small().color(col),
                                            );
                                        }
                                    },
                                );
                            });
                        })
                        .response
                        .interact(egui::Sense::click());
                    if row_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if row_resp.clicked() {
                        match action_id {
                            0 => state.open_agent_settings(AgentSubTab::Memory),
                            1 => state.open_extensions_settings(ExtensionsSubTab::Mcp),
                            _ => state.open_agent_settings(AgentSubTab::Skills),
                        }
                    }
                }
            });
        }
        }
    };

    for row_start in (0..6).step_by(cols) {
        if row_start > 0 {
            ui.add_space(gap);
        }
        ui.columns(cols, |columns| {
            for (offset, col_ui) in columns.iter_mut().enumerate().take(cols) {
                let slot = row_start + offset;
                if slot < 6 {
                    col_ui.vertical(|ui| {
                        render_card_slot(ui, slot, state);
                    });
                }
            }
        });
    }

    ui.add_space(12.0);
    ui.vertical_centered(|ui| {
        ui.label(
            egui::RichText::new(
                "Keys: 1–6 open section · / search settings · ? shortcuts · Esc return to chat",
            )
            .small()
            .color(p.muted),
        );
    });
}


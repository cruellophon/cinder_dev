mod agent;
mod appearance;
mod hub;
mod memory;
mod models;
mod privacy;
mod search;

use agent::render_agent_section;
use appearance::render_appearance_section;
use hub::render_bento_control_hub;
use memory::render_memory_section;
use models::{render_engine_section, render_models_section};
use privacy::render_privacy_section;
use search::render_search_results;

use crate::app_state::{
    AgentSubTab, AutomationsSubTab, ExtensionsSubTab, GuiState, ModelsSubTab, SettingsTab,
};
use crate::backend::BackendHandle;
use crate::icons::{draw_icon, icon_button, Icon};
use crate::theme::{ghost_button, primary_button, secondary_button, segmented_control, CinderPalette};
use egui::{CornerRadius, Frame, Margin, Stroke};
use std::sync::Arc;

pub fn render_settings_content(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        ui.centered_and_justified(|ui| ui.spinner());
        return;
    };

    let q_raw = state.settings_search.trim().to_string();
    let q = q_raw.to_ascii_lowercase();

    let avail_w = ui.available_width();
    let is_hub = q.is_empty() && state.settings_in_hub;
    let wide_page = !q.is_empty()
        || state.settings_in_hub
        || matches!(
            state.settings_tab,
            SettingsTab::ModelsForge | SettingsTab::Extensions | SettingsTab::Automations
        );
    let max_col = if is_hub {
        980.0
    } else if wide_page {
        1060.0
    } else {
        840.0
    };
    let col_w = (avail_w - 48.0).clamp(340.0, max_col);
    let side_pad = ((avail_w - col_w) * 0.5).max(24.0);

    // Spatial Top Action & Search Bar (no left rail)
    ui.add_space(16.0);
    ui.horizontal(|ui| {
        ui.add_space(side_pad);
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 36.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                let back_lbl = if state.settings_in_hub && q.is_empty() {
                    "← Back to Chat"
                } else {
                    "← Control Hub"
                };
                if ui
                    .scope(|ui| {
                        let vis = &mut ui.style_mut().visuals;
                        vis.widgets.inactive.weak_bg_fill = p.bg_elev;
                        vis.widgets.inactive.bg_fill = p.bg_elev;
                        vis.widgets.inactive.bg_stroke = Stroke::NONE;
                        vis.widgets.hovered.weak_bg_fill = p.bg_card;
                        vis.widgets.hovered.bg_fill = p.bg_card;
                        vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
                        ui.style_mut().spacing.button_padding = egui::vec2(12.0, 6.0);
                        ui.add(
                            egui::Button::new(egui::RichText::new(back_lbl).small().color(p.text))
                                .fill(p.bg_elev)
                                .stroke(Stroke::new(1.0_f32, p.border))
                                .corner_radius(CornerRadius::same(16)),
                        )
                    })
                    .inner
                    .clicked()
                {
                    if !q.is_empty() {
                        state.settings_search.clear();
                        state.settings_in_hub = true;
                    } else if state.settings_in_hub {
                        state.return_to_workspace();
                    } else {
                        state.settings_in_hub = true;
                    }
                }

                if !q.is_empty() {
                    ui.label(
                        egui::RichText::new("Search Results")
                            .size(p.base_font_size + 2.0)
                            .strong()
                            .color(p.text),
                    );
                } else if !state.settings_in_hub {
                    ui.label(
                        egui::RichText::new(state.settings_tab.title())
                            .size(p.base_font_size + 2.0)
                            .strong()
                            .color(p.text),
                    );
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let search_w = (col_w * 0.45).clamp(240.0, 440.0);
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                        .corner_radius(CornerRadius::same(18))
                        .inner_margin(Margin::symmetric(14, 7))
                        .show(ui, |ui| {
                            ui.set_width(search_w);
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    let (ir, _) = ui.allocate_exact_size(
                                        egui::vec2(13.0, 13.0),
                                        egui::Sense::hover(),
                                    );
                                    draw_icon(ui.painter(), ir, Icon::Search, p.muted);
                                    let clear_w = if state.settings_search.is_empty() {
                                        0.0
                                    } else {
                                        20.0
                                    };
                                    let tw = (search_w - clear_w - 28.0).max(80.0);
                                    let search_resp = ui.add(
                                        egui::TextEdit::singleline(&mut state.settings_search)
                                            .hint_text("Search any setting, key, model, or rule...")
                                            .desired_width(tw)
                                            .frame(false),
                                    );
                                    if state.focus_settings_search_next {
                                        search_resp.request_focus();
                                        state.focus_settings_search_next = false;
                                    }
                                    if !state.settings_search.is_empty()
                                        && icon_button(ui, p, Icon::Close, false, "Clear Search")
                                            .clicked()
                                    {
                                        state.settings_search.clear();
                                    }
                                },
                            );
                        });

                    if q.is_empty() && !state.settings_in_hub {
                        if state.settings_tab == SettingsTab::ModelsForge
                            && secondary_button(ui, p, "Rescan").clicked()
                        {
                            backend.refresh_state(true);
                        } else if state.settings_tab == SettingsTab::Extensions {
                            if primary_button(ui, p, "Sync Antigravity").clicked() {
                                backend.sync_antigravity();
                            }
                            if secondary_button(ui, p, "Export MCP").clicked() {
                                backend.export_antigravity_mcp();
                            }
                        }
                    }
                });
            },
        );
    });
    ui.add_space(10.0);

    egui::ScrollArea::vertical()
        .id_salt((
            "settings_page_scroll",
            state.settings_in_hub,
            format!("{:?}", state.settings_tab),
        ))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(side_pad);
                ui.allocate_ui_with_layout(
                    egui::vec2(col_w, 0.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        if !q.is_empty() {
                            render_search_results(ctx, ui, state, backend, &snap, p, &q);
                        } else if state.settings_in_hub {
                            render_bento_control_hub(ui, state, backend, &snap, p, col_w);
                        } else {
                            ui.label(
                                egui::RichText::new(state.settings_tab.subtitle())
                                    .small()
                                    .color(p.muted),
                            );
                            ui.add_space(12.0);
                            match state.settings_tab {
                                SettingsTab::General => {
                                    render_appearance_section(ui, backend, &snap, p);
                                }
                                SettingsTab::ModelsForge => {
                                    if let Some(next_sub) = segmented_control(
                                        ui,
                                        p,
                                        "settings_models_subtab",
                                        state.models_sub_tab,
                                        &[
                                            (ModelsSubTab::Providers, "Providers & Keys"),
                                            (ModelsSubTab::Vault, "Local Vault & GPU"),
                                            (ModelsSubTab::Hub, "Hugging Face"),
                                            (ModelsSubTab::Quotas, "Quotas"),
                                        ],
                                    ) {
                                        state.models_sub_tab = next_sub;
                                    }
                                    ui.add_space(14.0);
                                    match state.models_sub_tab {
                                        ModelsSubTab::Providers => {
                                            render_models_section(ui, state, backend, &snap, p);
                                        }
                                        ModelsSubTab::Vault => {
                                            crate::forge::render_vault_tab(
                                                ui, state, backend, &snap, p,
                                            );
                                            ui.add_space(16.0);
                                            render_engine_section(ui, state, backend, &snap, p);
                                        }
                                        ModelsSubTab::Hub => {
                                            crate::forge::render_hub_tab(
                                                ui, state, backend, &snap, p,
                                            );
                                        }
                                        ModelsSubTab::Quotas => {
                                            crate::forge::render_quotas_tab(
                                                ui, state, backend, &snap, p,
                                            );
                                        }
                                    }
                                }
                                SettingsTab::AgentMemory => {
                                    ui.horizontal(|ui| {
                                        if let Some(next_sub) = segmented_control(
                                            ui,
                                            p,
                                            "settings_agent_subtab",
                                            state.agent_sub_tab,
                                            &[
                                                (AgentSubTab::Autonomy, "Autonomy & Routing"),
                                                (AgentSubTab::Memory, "Memory"),
                                                (AgentSubTab::Skills, "Skills & RAG"),
                                                (AgentSubTab::Rules, "Workspace Rules"),
                                            ],
                                        ) {
                                            state.agent_sub_tab = next_sub;
                                        }
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                let lbl = if snap.unread_inbox_count > 0 {
                                                    format!(
                                                        "Automations & Inbox ({}) →",
                                                        snap.unread_inbox_count
                                                    )
                                                } else {
                                                    "Automations & Inbox →".to_string()
                                                };
                                                if ghost_button(
                                                    ui,
                                                    p,
                                                    egui::RichText::new(lbl)
                                                        .small()
                                                        .color(p.accent_hot),
                                                )
                                                .clicked()
                                                {
                                                    if snap.unread_inbox_count > 0 {
                                                        state.automations_sub_tab =
                                                            AutomationsSubTab::Inbox;
                                                    }
                                                    state.open_settings(SettingsTab::Automations);
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(14.0);
                                    match state.agent_sub_tab {
                                        AgentSubTab::Autonomy => {
                                            render_agent_section(ui, state, backend, &snap, p);
                                        }
                                        AgentSubTab::Memory => {
                                            render_memory_section(ui, state, backend, &snap, p);
                                        }
                                        AgentSubTab::Skills => {
                                            crate::customizations::render_skills_tab(
                                                ui, state, backend, p,
                                            );
                                        }
                                        AgentSubTab::Rules => {
                                            crate::customizations::render_rules_tab(
                                                ui, state, backend, p,
                                            );
                                        }
                                    }
                                }
                                SettingsTab::Extensions => {
                                    if let Some(next_sub) = segmented_control(
                                        ui,
                                        p,
                                        "settings_extensions_subtab",
                                        state.extensions_sub_tab,
                                        &[
                                            (ExtensionsSubTab::Plugins, "Plugins & Deps"),
                                            (ExtensionsSubTab::Mcp, "MCP Servers"),
                                        ],
                                    ) {
                                        state.extensions_sub_tab = next_sub;
                                    }
                                    ui.add_space(14.0);
                                    match state.extensions_sub_tab {
                                        ExtensionsSubTab::Plugins => {
                                            crate::plugins::render_plugins_body(
                                                ctx, ui, state, backend, p,
                                            );
                                        }
                                        ExtensionsSubTab::Mcp => {
                                            crate::customizations::render_mcp_tab(
                                                ui, state, backend, p,
                                            );
                                        }
                                    }
                                }
                                SettingsTab::Automations => {
                                    crate::customizations::render_automations_body(
                                        ctx, ui, state, backend, p,
                                    );
                                }
                                SettingsTab::PrivacySecurity => {
                                    render_privacy_section(ui, backend, &snap, p);
                                }
                            }
                        }
                        ui.add_space(28.0);
                    },
                );
            });
        });
}


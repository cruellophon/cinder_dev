use crate::app_state::{fmt_bytes, GuiState, ModelsSubTab};
use crate::backend::{BackendHandle, FolderPickTarget, KeysPatch, UiSnapshot};
use crate::icons::{icon_button, Icon};
use crate::theme::{
    badge, inline_icon, input_frame, primary_button, secondary_button, secondary_button_with_icon,
    segmented_control, setting_group, setting_row_item, toggle_switch, CinderPalette,
};
use egui::{Color32, Stroke};
use harness_store::{CloudOutsourcingPolicy, FallbackPolicy};
use std::sync::Arc;

pub(super) fn render_models_section(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    setting_group(
        ui,
        p,
        "Model Routing & Failover",
        "Control model filtering and automatic multi-provider switching on quota exhaustion.",
        |ui| {
            let mut only_reach = snap.settings.orchestrator.only_show_reachable_models;
            setting_row_item(
                ui,
                p,
                "Only show reachable models",
                "Hide unconfigured cloud providers or missing local weights from model pickers.",
                true,
                |ui| {
                    if toggle_switch(ui, p, &mut only_reach).changed() {
                        let mut o = snap.settings.orchestrator.clone();
                        o.only_show_reachable_models = only_reach;
                        backend.save_ui_and_orch(None, Some(o));
                    }
                },
            );

            let cur_policy = if !snap.settings.auto_switch_models {
                FallbackPolicy::Strict
            } else {
                snap.settings.fallback_policy
            };
            let cur_policy_key = match cur_policy {
                FallbackPolicy::Ask => "ask",
                FallbackPolicy::AutoChain => "auto_chain",
                FallbackPolicy::Strict => "strict",
            };
            setting_row_item(
                ui,
                p,
                "Fallback policy on failure",
                "Ask before switching models, follow an ordered chain automatically, or fail cleanly without switching.",
                true,
                |ui| {
                    if let Some(next_key) = segmented_control(
                        ui,
                        p,
                        "settings_fallback_policy_seg",
                        cur_policy_key,
                        &[
                            ("ask", "Ask First"),
                            ("auto_chain", "Auto-Chain"),
                            ("strict", "Never"),
                        ],
                    ) {
                        let next_policy = match next_key {
                            "auto_chain" => FallbackPolicy::AutoChain,
                            "strict" => FallbackPolicy::Strict,
                            _ => FallbackPolicy::Ask,
                        };
                        backend.update_settings(move |s| {
                            s.fallback_policy = next_policy;
                            s.auto_switch_models = next_policy != FallbackPolicy::Strict;
                        });
                    }
                },
            );

            let cur_outsource_key = match snap.settings.cloud_outsourcing_policy {
                CloudOutsourcingPolicy::Manual => "manual",
                CloudOutsourcingPolicy::Assisted => "assisted",
                CloudOutsourcingPolicy::Autonomous => "autonomous",
            };
            setting_row_item(
                ui,
                p,
                "Cloud outsourcing policy",
                "In Hybrid Mode on a local model, choose whether Cinder stays Manual, allows Assisted sub-agent delegation/stall rescue, or Autonomously routes heavy tasks (proofs, long PDFs, complex code) to Gemini/cloud.",
                true,
                |ui| {
                    if let Some(next_key) = segmented_control(
                        ui,
                        p,
                        "settings_cloud_outsourcing_seg",
                        cur_outsource_key,
                        &[
                            ("manual", "Manual"),
                            ("assisted", "Assisted"),
                            ("autonomous", "Autonomous"),
                        ],
                    ) {
                        let next_outsource = match next_key {
                            "manual" => CloudOutsourcingPolicy::Manual,
                            "assisted" => CloudOutsourcingPolicy::Assisted,
                            _ => CloudOutsourcingPolicy::Autonomous,
                        };
                        backend.update_settings(move |s| {
                            s.cloud_outsourcing_policy = next_outsource;
                        });
                    }
                },
            );

            setting_row_item(
                ui,
                p,
                "Session spend warning (USD)",
                "Optional soft USD warning threshold shown in the Token Monitor for paid API sessions (leave blank to disable).",
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.spend_warn_draft)
                                    .hint_text("e.g. 1.00")
                                    .desired_width(86.0)
                                    .frame(false),
                            );
                        });
                        if secondary_button(ui, p, "Set").clicked() {
                            let raw = state.spend_warn_draft.trim();
                            if raw.is_empty() {
                                backend.set_session_spend_warn(None);
                                state.set_toast("Cleared session spend warning limit.", false);
                            } else if let Ok(v) = raw.parse::<f64>() {
                                if v.is_finite() && v > 0.0 {
                                    backend.set_session_spend_warn(Some(v));
                                    state.set_toast(
                                        format!("Session spend warning set to ${v:.2}."),
                                        false,
                                    );
                                } else {
                                    state.set_toast("Enter a positive USD amount.", true);
                                }
                            } else {
                                state.set_toast("Invalid USD amount.", true);
                            }
                        }
                        if snap.settings.session_spend_warn_usd.is_some()
                            && secondary_button(ui, p, "Clear").clicked()
                        {
                            state.spend_warn_draft.clear();
                            backend.set_session_spend_warn(None);
                        }
                    });
                },
            );

            setting_row_item(
                ui,
                p,
                "Free / local outsourcing only",
                "Prevent auto-outsourcing and sub-agents from selecting paid cloud or OpenRouter models.",
                true,
                |ui| {
                    let mut free_only = snap.settings.outsource_free_only;
                    if toggle_switch(ui, p, &mut free_only).changed() {
                        backend.update_settings(move |s| {
                            s.outsource_free_only = free_only;
                        });
                    }
                },
            );

            setting_row_item(
                ui,
                p,
                "Hard session spend cap (USD)",
                "Blocks paid cloud/OpenRouter turns and paid auto-outsourcing once estimated session spend reaches this limit.",
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.hard_budget_draft)
                                    .hint_text("e.g. 2.50")
                                    .desired_width(86.0)
                                    .frame(false),
                            );
                        });
                        if secondary_button(ui, p, "Set").clicked() {
                            let raw = state.hard_budget_draft.trim();
                            if raw.is_empty() {
                                backend.update_settings(|s| s.hard_budget_cap_usd = None);
                                state.set_toast("Cleared hard session spend cap.", false);
                            } else if let Ok(v) = raw.parse::<f64>() {
                                if v.is_finite() && v > 0.0 {
                                    backend.update_settings(move |s| s.hard_budget_cap_usd = Some(v));
                                    state.set_toast(
                                        format!("Hard session spend cap set to ${v:.2}."),
                                        false,
                                    );
                                } else {
                                    state.set_toast("Enter a positive USD cap.", true);
                                }
                            } else {
                                state.set_toast("Invalid USD amount.", true);
                            }
                        }
                        if snap.settings.hard_budget_cap_usd.is_some()
                            && secondary_button(ui, p, "Clear").clicked()
                        {
                            state.hard_budget_draft.clear();
                            backend.update_settings(|s| s.hard_budget_cap_usd = None);
                        }
                    });
                },
            );

            setting_row_item(
                ui,
                p,
                "Session token budget",
                "Optional per-session token ceiling (e.g. 250000 or 250k). Disables cloud auto-outsourcing and warns in Token Monitor once exceeded.",
                true,
                |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.token_budget_draft)
                                    .hint_text("e.g. 250k")
                                    .desired_width(86.0)
                                    .frame(false),
                            );
                        });
                        if secondary_button(ui, p, "Set").clicked() {
                            let raw = state.token_budget_draft.trim().to_ascii_lowercase();
                            if raw.is_empty() {
                                backend.update_settings(|s| s.session_token_budget = None);
                                state.set_toast("Cleared session token budget.", false);
                            } else {
                                let parsed = if let Some(n) = raw.strip_suffix('k') {
                                    n.trim().parse::<f64>().ok().map(|v| (v * 1000.0) as u64)
                                } else if let Some(n) = raw.strip_suffix('m') {
                                    n.trim().parse::<f64>().ok().map(|v| (v * 1_000_000.0) as u64)
                                } else {
                                    raw.parse::<u64>().ok()
                                };
                                match parsed {
                                    Some(tok) if tok > 0 => {
                                        backend.update_settings(move |s| {
                                            s.session_token_budget = Some(tok);
                                        });
                                        state.set_toast(
                                            format!("Session token budget set to {tok} tokens."),
                                            false,
                                        );
                                    }
                                    _ => {
                                        state.set_toast("Enter a positive token count (e.g. 250k).", true);
                                    }
                                }
                            }
                        }
                        if snap.settings.session_token_budget.is_some()
                            && secondary_button(ui, p, "Clear").clicked()
                        {
                            state.token_budget_draft.clear();
                            backend.update_settings(|s| s.session_token_budget = None);
                        }
                    });
                },
            );

            if cur_policy != FallbackPolicy::Strict {
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Ordered Fallback Chain")
                        .strong()
                        .color(p.text),
                );
                ui.label(
                    egui::RichText::new(match cur_policy {
                        FallbackPolicy::Ask => "Ask First lists these models first as quick-continue choices. Leave empty to suggest healthy free models automatically.",
                        FallbackPolicy::AutoChain => "Auto-Chain tries only these models in order without jumping elsewhere. Leave empty for automatic healthy-model discovery.",
                        FallbackPolicy::Strict => "",
                    })
                    .small()
                    .color(p.muted),
                );
                ui.add_space(6.0);

                if snap.settings.fallback_chain.is_empty() {
                    ui.label(
                        egui::RichText::new("No custom fallback chain configured (automatic healthy-model discovery active).")
                            .small()
                            .color(p.muted),
                    );
                } else {
                    let chain_len = snap.settings.fallback_chain.len();
                    let all_models = state.selectable_models(false);
                    let mut chain_action: Option<(usize, &str)> = None;
                    for (idx, mid) in snap.settings.fallback_chain.iter().enumerate() {
                        let display = all_models
                            .iter()
                            .find(|m| m.id == *mid)
                            .map(|m| format!("[{}] {}", m.provider_label, m.canonical_name))
                            .unwrap_or_else(|| mid.clone());
                        p.subcard_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                badge(ui, &format!("#{}", idx + 1), p.amber, p.bg_elev);
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(display).strong().color(p.text));
                                    ui.label(
                                        egui::RichText::new(mid)
                                            .monospace()
                                            .small()
                                            .color(p.muted),
                                    );
                                });
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if icon_button(
                                            ui,
                                            p,
                                            Icon::Close,
                                            false,
                                            "Remove from fallback chain",
                                        )
                                        .clicked()
                                        {
                                            chain_action = Some((idx, "remove"));
                                        }
                                        if idx + 1 < chain_len
                                            && icon_button(
                                                ui,
                                                p,
                                                Icon::ArrowDown,
                                                false,
                                                "Move lower",
                                            )
                                            .clicked()
                                        {
                                            chain_action = Some((idx, "down"));
                                        }
                                        if idx > 0
                                            && icon_button(
                                                ui,
                                                p,
                                                Icon::ArrowUp,
                                                false,
                                                "Move higher",
                                            )
                                            .clicked()
                                        {
                                            chain_action = Some((idx, "up"));
                                        }
                                    },
                                );
                            });
                        });
                        ui.add_space(4.0);
                    }
                    if let Some((idx, act)) = chain_action {
                        backend.update_settings(move |s| {
                            match act {
                                "up" if idx > 0 && idx < s.fallback_chain.len() => {
                                    s.fallback_chain.swap(idx, idx - 1);
                                }
                                "down" if idx + 1 < s.fallback_chain.len() => {
                                    s.fallback_chain.swap(idx, idx + 1);
                                }
                                "remove" if idx < s.fallback_chain.len() => {
                                    s.fallback_chain.remove(idx);
                                }
                                _ => {}
                            }
                        });
                    }
                }

                ui.add_space(4.0);
                let selectable: Vec<_> = state
                    .selectable_models(true)
                    .into_iter()
                    .filter(|m| !snap.settings.fallback_chain.contains(&m.id))
                    .collect();
                if !selectable.is_empty()
                    && (state.fallback_chain_add_draft.trim().is_empty()
                        || !selectable
                            .iter()
                            .any(|m| m.id == state.fallback_chain_add_draft))
                {
                    state.fallback_chain_add_draft = selectable[0].id.clone();
                } else if selectable.is_empty() {
                    state.fallback_chain_add_draft.clear();
                }
                let add_lbl = selectable
                    .iter()
                    .find(|m| m.id == state.fallback_chain_add_draft)
                    .map(|m| format!("[{}] {}", m.provider_label, m.canonical_name))
                    .unwrap_or_else(|| "No more models available...".into());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    let combo_w = (ui.available_width() - 138.0).clamp(180.0, 360.0);
                    egui::ComboBox::from_id_salt("settings_fallback_chain_add_combo")
                        .selected_text(add_lbl)
                        .width(combo_w)
                        .show_ui(ui, |ui| {
                            for m in &selectable {
                                let row_lbl = format!("[{}] {}", m.provider_label, m.canonical_name);
                                if ui
                                    .selectable_label(state.fallback_chain_add_draft == m.id, row_lbl)
                                    .clicked()
                                {
                                    state.fallback_chain_add_draft = m.id.clone();
                                }
                            }
                        });
                    let can_add = !state.fallback_chain_add_draft.trim().is_empty()
                        && selectable
                            .iter()
                            .any(|m| m.id == state.fallback_chain_add_draft);
                    if ui
                        .add_enabled_ui(can_add, |ui| primary_button(ui, p, "+ Add Fallback"))
                        .inner
                        .clicked()
                    {
                        let add_id = state.fallback_chain_add_draft.clone();
                        backend.update_settings(move |s| {
                            if !s.fallback_chain.contains(&add_id) {
                                s.fallback_chain.push(add_id);
                            }
                        });
                        state.fallback_chain_add_draft.clear();
                    }
                });
                ui.add_space(6.0);
                let y = ui.cursor().top();
                ui.painter()
                    .hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
                ui.add_space(4.0);
            }

            let mut fb_local = snap.settings.fallback_to_local;
            setting_row_item(
                ui,
                p,
                "Allow local GPU fallback",
                "Fall back to a local GGUF / Ollama model if cloud providers are unavailable.",
                false,
                |ui| {
                    if toggle_switch(ui, p, &mut fb_local).changed() {
                        backend.update_settings(move |s| {
                            s.fallback_to_local = fb_local;
                        });
                    }
                },
            );
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Provider Credentials",
        "Keys stay in local storage and are masked on screen.",
        |ui| {
            if !state.verify_statuses.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    for st in &state.verify_statuses {
                        let col = if st.verified {
                            p.green
                        } else if st.configured {
                            p.amber
                        } else {
                            p.muted
                        };
                        badge(
                            ui,
                            &format!("{}: {}", st.provider, st.message),
                            col,
                            p.bg_card,
                        );
                    }
                });
                ui.add_space(8.0);
            }

            let kf_g = !snap.settings.api_keys.gemini_api_key.trim().is_empty();
            let kf_a = !snap.settings.api_keys.anthropic_api_key.trim().is_empty();
            let kf_o = !snap.settings.api_keys.openrouter_api_key.trim().is_empty();
            let kf_u = !snap.settings.api_keys.openai_compat_base_url.trim().is_empty()
                || !snap.settings.api_keys.openai_compat_api_key.trim().is_empty();
            let kf_h = !snap.settings.api_keys.huggingface_token.trim().is_empty();
            let kf_b = !snap.settings.api_keys.brave_search_api_key.trim().is_empty();

            key_row(
                ui,
                p,
                "Google Gemini",
                kf_g,
                &mut state.key_gemini,
                "gemini",
                backend,
            );
            key_row(
                ui,
                p,
                "Anthropic Claude",
                kf_a,
                &mut state.key_anthropic,
                "anthropic",
                backend,
            );
            key_row(
                ui,
                p,
                "OpenRouter",
                kf_o,
                &mut state.key_openrouter,
                "openrouter",
                backend,
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "OpenAI-Compat", p.text);
                // Combined outer width = (188 + 20) + 7 + (105 + 20) = 340 px, matching key_row exactly
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.key_oai_url)
                            .hint_text("Base URL (127.0.0.1:1234/v1)")
                            .desired_width(188.0)
                            .frame(false),
                    );
                });
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.key_oai_key)
                            .password(true)
                            .hint_text(if kf_u { "Configured" } else { "API Key" })
                            .desired_width(105.0)
                            .frame(false),
                    );
                });
                fixed_status_col(ui, p, kf_u);
                if kf_u && secondary_button(ui, p, "Clear").clicked() {
                    state.key_oai_url.clear();
                    state.key_oai_key.clear();
                    backend.save_keys(
                        KeysPatch {
                            clear_keys: vec!["openai_compat".into()],
                            ..Default::default()
                        },
                        false,
                    );
                }
            });
            ui.add_space(4.0);
            key_row(
                ui,
                p,
                "Hugging Face",
                kf_h,
                &mut state.key_hf,
                "huggingface",
                backend,
            );
            key_row(
                ui,
                p,
                "Brave Search",
                kf_b,
                &mut state.key_brave,
                "brave",
                backend,
            );

            ui.add_space(10.0);
            let build_keys_patch = |st: &GuiState| KeysPatch {
                gemini_api_key: opt(&st.key_gemini),
                anthropic_api_key: opt(&st.key_anthropic),
                openrouter_api_key: opt(&st.key_openrouter),
                openai_compat_base_url: Some(st.key_oai_url.clone()),
                openai_compat_api_key: opt(&st.key_oai_key),
                huggingface_token: opt(&st.key_hf),
                brave_search_api_key: opt(&st.key_brave),
                clear_keys: Vec::new(),
            };
            ui.horizontal(|ui| {
                // Swapped order & colors: Save Keys Offline is primary orange left; Save & Live-Probe Models is secondary grey right
                if primary_button(ui, p, "Save Keys Offline").clicked() {
                    backend.save_keys(build_keys_patch(state), false);
                }
                if secondary_button(ui, p, "Save & Live-Probe Models").clicked() {
                    backend.save_keys(build_keys_patch(state), true);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button_with_icon(ui, p, "View Quotas", Icon::ArrowRight, true)
                        .clicked()
                    {
                        state.models_sub_tab = ModelsSubTab::Quotas;
                    }
                });
            });
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Model Aliases",
        "Assign custom display names to active local or cloud models across Chat, Orchestrator, and Forge.",
        |ui| {
            let active_models = state.selectable_models(true);
            if !active_models.is_empty()
                && (state.alias_target_model_id.trim().is_empty()
                    || !active_models.iter().any(|m| m.id == state.alias_target_model_id))
            {
                state.alias_target_model_id = active_models[0].id.clone();
            }

            let selected_lbl = active_models
                .iter()
                .find(|m| m.id == state.alias_target_model_id)
                .map(|m| format!("[{}] {}", m.provider_label, m.canonical_name))
                .unwrap_or_else(|| "Select an active model...".into());

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                let avail = ui.available_width();
                let combo_w = ((avail - 124.0) * 0.50).clamp(160.0, 280.0);
                let alias_input_w = (avail - combo_w - 140.0).clamp(110.0, 240.0);
                egui::ComboBox::from_id_salt("settings_alias_model_combo")
                    .selected_text(selected_lbl)
                    .width(combo_w)
                    .show_ui(ui, |ui| {
                        for m in &active_models {
                            let row_lbl = format!("[{}] {}", m.provider_label, m.canonical_name);
                            if ui
                                .selectable_label(state.alias_target_model_id == m.id, row_lbl)
                                .clicked()
                            {
                                state.alias_target_model_id = m.id.clone();
                            }
                        }
                    });
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.alias_name_draft)
                            .hint_text("Assign alias (e.g. Fast Coder)")
                            .desired_width(alias_input_w)
                            .frame(false),
                    );
                });
                let can_assign = !state.alias_target_model_id.trim().is_empty()
                    && !state.alias_name_draft.trim().is_empty();
                if ui
                    .add_enabled_ui(can_assign, |ui| primary_button(ui, p, "Assign Alias"))
                    .inner
                    .clicked()
                {
                    let target_id = state.alias_target_model_id.clone();
                    let alias = state.alias_name_draft.trim().to_string();
                    backend.update_settings(move |s| {
                        s.model_aliases.insert(target_id, alias);
                    });
                    state.alias_name_draft.clear();
                    state.set_toast("Assigned model alias.", false);
                }
            });

            ui.add_space(10.0);
            let y = ui.cursor().top();
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
            ui.add_space(8.0);

            ui.label(
                egui::RichText::new(format!(
                    "Assigned Aliases Ledger ({})",
                    snap.settings.model_aliases.len()
                ))
                .small()
                .strong()
                .color(p.text),
            );
            ui.add_space(4.0);

            if snap.settings.model_aliases.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "No model aliases assigned yet. Choose an active model above and give it an alias.",
                    )
                    .small()
                    .color(p.muted),
                );
            } else {
                let mut remove_id: Option<String> = None;
                for (mid, alias) in &snap.settings.model_aliases {
                    let canonical = snap
                        .local_models
                        .iter()
                        .find(|m| m.id == *mid)
                        .map(|m| m.name.as_str())
                        .or_else(|| {
                            snap.cloud_catalog
                                .iter()
                                .find(|m| m.id == *mid)
                                .map(|m| m.display_name.as_str())
                        })
                        .unwrap_or(mid.as_str());
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(canonical).strong().color(p.text));
                                    inline_icon(ui, Icon::ArrowRight, 13.0, p.muted);
                                    ui.label(
                                        egui::RichText::new(alias)
                                            .strong()
                                            .color(p.accent_hot),
                                    );
                                });
                                ui.label(
                                    egui::RichText::new(mid)
                                        .monospace()
                                        .small()
                                        .color(p.muted),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(ui, p, "Remove").clicked() {
                                        remove_id = Some(mid.clone());
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(4.0);
                }
                if let Some(id_to_rm) = remove_id {
                    backend.update_settings(move |s| {
                        s.model_aliases.remove(&id_to_rm);
                    });
                    state.set_toast("Removed model alias.", false);
                }
            }

            ui.add_space(8.0);
            egui::CollapsingHeader::new(
                egui::RichText::new("Register Custom Cloud Model ID (Advanced)")
                    .small()
                    .color(p.muted),
            )
            .id_salt("settings_register_custom_model_collapse")
            .default_open(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    input_frame(p, false).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.custom_model_id)
                                .hint_text("gemini-3-flash-preview")
                                .desired_width(240.0)
                                .frame(false),
                        );
                    });
                    input_frame(p, false).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.custom_model_name)
                                .hint_text("Display alias (optional)")
                                .desired_width(210.0)
                                .frame(false),
                        );
                    });
                    if primary_button(ui, p, "Add & Verify").clicked()
                        && !state.custom_model_id.trim().is_empty()
                    {
                        let alias = opt(&state.custom_model_name);
                        backend.add_custom_model(state.custom_model_id.clone(), alias);
                        state.custom_model_id.clear();
                        state.custom_model_name.clear();
                    }
                });
            });
        },
    );
}

pub(super) fn fixed_label_col(ui: &mut egui::Ui, width: f32, text: &str, color: Color32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(width, 26.0));
            ui.set_max_width(width);
            ui.add(egui::Label::new(egui::RichText::new(text).color(color)).truncate());
        },
    );
}

fn fixed_status_col(ui: &mut egui::Ui, p: &CinderPalette, configured: bool) {
    ui.allocate_ui_with_layout(
        egui::vec2(88.0, 26.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_size(egui::vec2(88.0, 26.0));
            ui.set_max_width(88.0);
            status_chip(ui, p, configured);
        },
    );
}

fn key_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    label: &str,
    configured: bool,
    buf: &mut String,
    clear_name: &str,
    backend: &Arc<BackendHandle>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        fixed_label_col(ui, 128.0, label, p.text);
        input_frame(p, false).show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(buf)
                    .password(true)
                    .hint_text(if configured {
                        "Configured (enter to replace)"
                    } else {
                        "Not set"
                    })
                    .desired_width(320.0)
                    .frame(false),
            );
        });
        fixed_status_col(ui, p, configured);
        if configured && secondary_button(ui, p, "Clear").clicked() {
            buf.clear();
            backend.save_keys(
                KeysPatch {
                    clear_keys: vec![clear_name.to_string()],
                    ..Default::default()
                },
                false,
            );
        }
    });
    ui.add_space(4.0);
}

fn status_chip(ui: &mut egui::Ui, p: &CinderPalette, configured: bool) {
    if configured {
        badge(ui, "Configured", p.green, p.bg_card);
    } else {
        badge(ui, "Not set", p.muted, p.bg_card);
    }
}

pub(super) fn render_engine_section(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    setting_group(
        ui,
        p,
        "GGUF Model Vault",
        "Folder scanned for local GGUF models and Hugging Face downloads.",
        |ui| {
            ui.horizontal(|ui| {
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.vault_dir_draft)
                            .desired_width((ui.available_width() - 196.0).max(200.0))
                            .frame(false),
                    );
                });
                if secondary_button(ui, p, "Browse...").clicked() {
                    backend.open_folder_picker(
                        FolderPickTarget::Vault,
                        "Select GGUF Model Vault Folder",
                    );
                }
                if primary_button(ui, p, "Set Vault").clicked() {
                    backend.set_vault_dir(state.vault_dir_draft.clone());
                }
            });

            if !snap.hardware.drives.is_empty() {
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    for d in &snap.hardware.drives {
                        let lbl = format!(
                            "{} {} free{}",
                            d.name,
                            fmt_bytes(d.free_bytes),
                            if d.is_recommended_for_models {
                                " ★"
                            } else {
                                ""
                            }
                        );
                        if secondary_button(ui, p, &lbl).clicked() {
                            state.vault_dir_draft = std::path::PathBuf::from(&d.mount_point)
                                .join("Cinder_Models")
                                .to_string_lossy()
                                .to_string();
                        }
                    }
                });
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Inference Defaults & Serving Policy",
        "Tune context window, GPU layer offload, idle unloading, and loopback OpenAI API exposure.",
        |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(104.0, 26.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_size(egui::vec2(104.0, 26.0));
                        ui.label(egui::RichText::new("Context Window").small().color(p.muted));
                    },
                );
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.ctx_size_draft)
                            .desired_width(68.0)
                            .frame(false),
                    );
                });
                ui.add_space(6.0);
                ui.label(egui::RichText::new("GPU Layers").small().color(p.muted));
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.ngl_draft)
                            .desired_width(52.0)
                            .frame(false),
                    );
                });
                ui.add_space(6.0);
                ui.label(egui::RichText::new("Idle Unload (m)").small().color(p.muted));
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.idle_mins_draft)
                            .desired_width(48.0)
                            .frame(false),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, p, "Apply").clicked() {
                        let ctx_v = state.ctx_size_draft.trim().parse::<u32>().unwrap_or(16384);
                        let ngl_v = state.ngl_draft.trim().parse::<i32>().unwrap_or(99);
                        let idle_v = state.idle_mins_draft.trim().parse::<u64>().unwrap_or(15);
                        backend.update_settings(move |s| {
                            s.local_ctx_size = ctx_v.clamp(2048, 131072);
                            s.local_gpu_layers = ngl_v.clamp(0, 999);
                            s.idle_unload_minutes = idle_v;
                        });
                        state.set_toast("Applied local forge settings.", false);
                    }
                });
            });

            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("VRAM Presets:").small().color(p.muted));
                let cur_ctx = snap.settings.local_ctx_size;
                for &(val, label) in &[
                    (8192_u32, "8k"),
                    (16384_u32, "16k"),
                    (32768_u32, "32k (3080 Ti ★)"),
                    (49152_u32, "48k"),
                    (65536_u32, "64k"),
                ] {
                    let clicked = if cur_ctx == val {
                        primary_button(ui, p, label).clicked()
                    } else {
                        secondary_button(ui, p, label).clicked()
                    };
                    if clicked {
                        state.ctx_size_draft = val.to_string();
                        backend.update_settings(move |s| {
                            s.local_ctx_size = val;
                        });
                        state.set_toast(
                            format!("Context window set to {val} tokens (effective on next model load)."),
                            false,
                        );
                    }
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("KV-Cache Quant:").small().color(p.muted));
                let cur_kv = snap.settings.local_kv_cache_type.as_str();
                if let Some(next_kv) = segmented_control(
                    ui,
                    p,
                    "settings_kv_quant_seg",
                    cur_kv,
                    &[
                        ("f16", "f16 (Quality)"),
                        ("q8_0", "q8_0 (Rec)"),
                        ("q4_0", "q4_0 (Slim)"),
                    ],
                ) {
                    let kv_str = next_kv.to_string();
                    backend.update_settings(move |s| {
                        s.local_kv_cache_type = kv_str;
                    });
                }
            });
            ui.add_space(4.0);
            let kv_note = match snap.settings.local_kv_cache_type.as_str() {
                "f16" => "llama-server launches with Flash Attention (-fa on) + f16 KV-cache (full precision, ~2× KV VRAM).",
                "q4_0" => "llama-server launches with Flash Attention (-fa on) + q4_0 KV-cache (~70% less KV VRAM for huge 48k–64k contexts).",
                _ => "llama-server launches with Flash Attention (-fa on) + q8_0 KV-cache (~47% less KV VRAM): 12 GB GPUs comfortably run 32k–48k on 12B or 48k–64k on 9B models.",
            };
            ui.label(
                egui::RichText::new(kv_note)
                    .small()
                    .color(p.muted),
            );

            ui.add_space(8.0);
            let y = ui.cursor().top();
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
            ui.add_space(4.0);

            let mut unload_after = snap.settings.ui.unload_after_turn;
            setting_row_item(
                ui,
                p,
                "Auto-quench local model after every reply",
                "Immediately release GPU VRAM when a local response completes.",
                true,
                |ui| {
                    if toggle_switch(ui, p, &mut unload_after).changed() {
                        let mut next_ui = snap.settings.ui.clone();
                        next_ui.unload_after_turn = unload_after;
                        backend.save_ui_and_orch(Some(next_ui), None);
                    }
                },
            );

            let mut expose = snap.settings.expose_local_api;
            setting_row_item(
                ui,
                p,
                "Expose local loopback OpenAI API",
                "Serve OpenAI-compatible HTTP endpoints on 127.0.0.1 without an auth token.",
                false,
                |ui| {
                    if toggle_switch(ui, p, &mut expose).changed() {
                        backend.update_settings(move |s| {
                            s.expose_local_api = expose;
                        });
                    }
                },
            );
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "llama-server Engine Runtime",
        "Manage bundled llama.cpp binaries and detect running Ollama loopback endpoints.",
        |ui| {
            let eng_lbl = if snap.engine_status.llama_server_installed {
                format!(
                    "Installed: {}",
                    snap.engine_status
                        .llama_server_path
                        .as_deref()
                        .unwrap_or("llama-server")
                )
            } else {
                snap.engine_status.install_message.clone()
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&eng_lbl).small().color(p.text));
                    if snap.engine_status.ollama_loopback_detected {
                        ui.label(
                            egui::RichText::new("Ollama loopback endpoint detected on 127.0.0.1:11434")
                                .small()
                                .color(p.green),
                        );
                    }
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_button(ui, p, "Install Vulkan").clicked() {
                        backend.install_engine("vulkan".into());
                    }
                    if primary_button(ui, p, "Install CUDA 12").clicked() {
                        backend.install_engine("cuda".into());
                    }
                });
            });
        },
    );
}


fn opt(s: &str) -> Option<String> {
    let t = s.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

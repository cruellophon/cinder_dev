use super::{
    render_agent_section, render_memory_section, render_models_section, render_privacy_section,
};
use crate::app_state::{
    AgentSubTab, ExtensionsSubTab, GuiState, ModelsSubTab, SettingsTab,
};
use crate::backend::{BackendHandle, UiSnapshot};
use crate::icons::Icon;
use crate::theme::{
    empty_state_block, primary_button, secondary_button, secondary_button_with_icon,
    segmented_control, setting_group, setting_row_item, toggle_switch, CinderPalette,
};
use harness_net::PrivacyMode;
use harness_store::{CloudOutsourcingPolicy, FallbackPolicy};
use std::sync::Arc;

pub(super) fn render_search_results(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
    q: &str,
) {
    let matches_any = |keys: &[&str]| keys.iter().any(|k| k.contains(q) || q.contains(k));
    let mut hits = 0usize;

    // Quick-jump chips for deep editors
    let mut quick_jumps: Vec<(&str, usize)> = Vec::new();
    if matches_any(&[
        "appearance", "theme", "color", "font", "size", "scale", "glow", "density", "width",
        "corner", "radius", "midnight", "forest", "rose", "cyan", "nordic",
    ]) {
        quick_jumps.push(("Open Appearance & Visuals", 11));
    }
    if matches_any(&["key", "api", "gemini", "anthropic", "openrouter", "openai", "provider", "alias"]) {
        quick_jumps.push(("Open API Keys & Aliases", 0));
    }
    if matches_any(&["vault", "gguf", "llama", "cuda", "vulkan", "gpu", "vram"]) {
        quick_jumps.push(("Open Local Vault & Engine", 1));
    }
    if matches_any(&["huggingface", "download", "hf"]) {
        quick_jumps.push(("Open Hugging Face Hub", 2));
    }
    if matches_any(&["quota", "quotas", "rate", "limit"]) {
        quick_jumps.push(("Open Cloud Quotas", 3));
    }
    if matches_any(&["memory", "user.md", "memory.md", "recall"]) {
        quick_jumps.push(("Open Persistent Memory", 4));
    }
    if matches_any(&["skill", "skills", "rag", "index"]) {
        quick_jumps.push(("Open Skills & RAG", 5));
    }
    if matches_any(&["rule", "rules", "agents.md", "instructions"]) {
        quick_jumps.push(("Open Workspace Rules", 6));
    }
    if matches_any(&["plugin", "plugins", "dependency", "npm", "pip", "cargo"]) {
        quick_jumps.push(("Open Plugins & Deps", 7));
    }
    if matches_any(&["mcp", "antigravity", "server"]) {
        quick_jumps.push(("Open MCP Servers", 8));
    }
    if matches_any(&["automation", "automations", "schedule", "cron", "inbox", "playbook"]) {
        quick_jumps.push(("Open Automations & Inbox", 9));
    }
    if matches_any(&["privacy", "audit", "trust", "dpapi", "security", "network"]) {
        quick_jumps.push(("Open Privacy & Audit", 10));
    }

    if !quick_jumps.is_empty() {
        hits += quick_jumps.len();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            for (lbl, target) in quick_jumps {
                if secondary_button_with_icon(ui, p, lbl, Icon::ArrowRight, true).clicked() {
                    state.settings_search.clear();
                    match target {
                        0 => state.open_models_settings(ModelsSubTab::Providers),
                        1 => state.open_models_settings(ModelsSubTab::Vault),
                        2 => state.open_models_settings(ModelsSubTab::Hub),
                        3 => state.open_models_settings(ModelsSubTab::Quotas),
                        4 => state.open_agent_settings(AgentSubTab::Memory),
                        5 => state.open_agent_settings(AgentSubTab::Skills),
                        6 => state.open_agent_settings(AgentSubTab::Rules),
                        7 => state.open_extensions_settings(ExtensionsSubTab::Plugins),
                        8 => state.open_extensions_settings(ExtensionsSubTab::Mcp),
                        9 => state.open_settings(SettingsTab::Automations),
                        11 => state.open_settings(SettingsTab::General),
                        _ => state.open_settings(SettingsTab::PrivacySecurity),
                    }
                }
            }
        });
        ui.add_space(12.0);
    }

    // Row-level interactive setting matches
    let m_theme = matches_any(&[
        "theme", "color", "colorway", "dark", "light", "slate", "obsidian", "midnight", "forest",
        "nordic", "appearance",
    ]);
    let m_font = matches_any(&[
        "font", "size", "scale", "text", "code", "monospace", "appearance",
    ]);
    let m_layout = matches_any(&[
        "glow", "ambient", "density", "spacing", "padding", "width", "corner", "radius",
        "appearance", "chat",
    ]);
    let m_wrap = matches_any(&["wrap", "code", "line", "appearance", "chat"]);
    let m_metrics = matches_any(&["token", "latency", "metric", "metrics", "appearance", "chat"]);
    let m_reach = matches_any(&["reachable", "model", "models", "picker"]);
    let m_fallback = matches_any(&["fallback", "chain", "auto-switch", "quota", "model"]);
    let m_outsource = matches_any(&["outsource", "outsourcing", "cloud", "routing", "gemini", "autonomous", "assisted", "manual"]);
    let m_effort = matches_any(&["effort", "thinking", "reasoning", "deep"]);
    let m_fb_local = matches_any(&["fallback", "local", "gpu"]);
    let m_ctx = matches_any(&["ctx", "context", "vram", "gpu", "32k", "64k", "gguf", "llama"]);
    let m_quench = matches_any(&["quench", "vram", "gpu", "unload", "idle", "forge"]);
    let m_loopback = matches_any(&["loopback", "openai", "api", "local", "server", "127.0.0.1"]);
    let m_app_edits = matches_any(&["approve", "edits", "agent", "autonomy", "safety"]);
    let m_app_cmds = matches_any(&["approve", "command", "commands", "shell", "agent", "autonomy"]);
    let m_steps = matches_any(&["step", "steps", "autonomy", "agent", "max"]);
    let m_local_mem = matches_any(&["memory", "local_only", "user.md", "memory.md", "privacy"]);
    let m_mem_review = matches_any(&["memory", "review", "inbox", "approval", "proposal", "user.md", "memory.md"]);
    let m_rag_embed = matches_any(&["rag", "embedding", "embeddings", "vector", "semantic", "ollama", "llama"]);
    let m_kv_quant = matches_any(&["kv", "cache", "q8_0", "q4_0", "f16", "vram", "quant", "forge"]);
    let m_auto_pause = matches_any(&["automation", "automations", "pause", "cron", "schedule", "toast"]);
    let m_privacy = matches_any(&["privacy", "local", "hybrid", "network", "socket", "security"]);

    let any_row = m_theme
        || m_font
        || m_layout
        || m_wrap
        || m_metrics
        || m_reach
        || m_fallback
        || m_outsource
        || m_effort
        || m_fb_local
        || m_ctx
        || m_quench
        || m_loopback
        || m_app_edits
        || m_app_cmds
        || m_steps
        || m_local_mem
        || m_mem_review
        || m_rag_embed
        || m_kv_quant
        || m_auto_pause
        || m_privacy;

    if any_row {
        hits += 1;
        setting_group(
            ui,
            p,
            "Matching Controls",
            &format!("Direct toggles matching \"{q}\""),
            |ui| {
                let mut ui_cfg = snap.settings.ui.clone();
                let mut ui_changed = false;

                if m_privacy {
                    let mode = snap.privacy_audit.privacy_mode;
                    setting_row_item(
                        ui,
                        p,
                        "Network Posture",
                        "Strict Local blocks all non-loopback sockets; Hybrid enables cloud APIs.",
                        true,
                        |ui| {
                            if let Some(next_mode) = segmented_control(
                                ui,
                                p,
                                "search_privacy_mode_seg",
                                mode,
                                &[
                                    (PrivacyMode::StrictLocal, "Strict Local"),
                                    (PrivacyMode::Hybrid, "Hybrid"),
                                ],
                            ) {
                                backend.set_privacy(next_mode);
                            }
                        },
                    );
                }
                if m_theme {
                    setting_row_item(
                        ui,
                        p,
                        "Theme Colorway",
                        "Switch between Slate, Obsidian, Midnight, Nordic, Forest, and Paper Light.",
                        true,
                        |ui| {
                            ui.horizontal_wrapped(|ui| {
                                for (k, lbl) in [
                                    ("cinder_forge", "Slate"),
                                    ("singularity_obsidian", "Obsidian"),
                                    ("midnight_indigo", "Midnight"),
                                    ("nordic_slate", "Nordic"),
                                    ("evergreen_dark", "Forest"),
                                    ("paper_light", "Light"),
                                ] {
                                    let clicked = if ui_cfg.theme == k {
                                        primary_button(ui, p, lbl).clicked()
                                    } else {
                                        secondary_button(ui, p, lbl).clicked()
                                    };
                                    if clicked {
                                        ui_cfg.theme = k.into();
                                        ui_changed = true;
                                    }
                                }
                            });
                        },
                    );
                }
                if m_font {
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
                            if let Some(next_s) = segmented_control(
                                ui,
                                p,
                                "search_scale_seg",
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
                                ui_cfg.font_scale = next_s.into();
                                ui_changed = true;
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
                                "search_code_scale_seg",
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
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_layout {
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
                        true,
                        |ui| {
                            if let Some(next_glow) = segmented_control(
                                ui,
                                p,
                                "search_glow_seg",
                                cur_glow,
                                &[("off", "Off"), ("subtle", "Subtle"), ("vibrant", "Vibrant")],
                            ) {
                                ui_cfg.ambient_glow = next_glow.into();
                                ui_changed = true;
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
                            if let Some(next_d) = segmented_control(
                                ui,
                                p,
                                "search_density_seg",
                                cur_density,
                                &[
                                    ("compact", "Compact"),
                                    ("balanced", "Balanced"),
                                    ("spacious", "Spacious"),
                                ],
                            ) {
                                ui_cfg.ui_density = next_d.into();
                                ui_changed = true;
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
                            if let Some(next_c) = segmented_control(
                                ui,
                                p,
                                "search_corners_seg",
                                cur_corners,
                                &[
                                    ("sharp", "Sharp"),
                                    ("rounded", "Rounded"),
                                    ("soft", "Soft"),
                                ],
                            ) {
                                ui_cfg.corner_style = next_c.into();
                                ui_changed = true;
                            }
                        },
                    );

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
                                "search_chat_width_seg",
                                cur_width,
                                &[
                                    ("narrow", "Narrow"),
                                    ("standard", "Standard"),
                                    ("wide", "Wide"),
                                    ("full", "Full"),
                                ],
                            ) {
                                ui_cfg.chat_width = next_w.into();
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_wrap {
                    setting_row_item(
                        ui,
                        p,
                        "Wrap long code lines",
                        "Soft-wrap long lines inside assistant code blocks.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut ui_cfg.wrap_code_blocks).changed() {
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_metrics {
                    setting_row_item(
                        ui,
                        p,
                        "Show latency & token counts",
                        "Display response timing and token usage in the message footer.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut ui_cfg.show_token_metrics).changed() {
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_effort {
                    let cur_eff = match ui_cfg.thinking_effort.as_str() {
                        "standard" => "standard",
                        "deep" => "deep",
                        _ => "off",
                    };
                    setting_row_item(
                        ui,
                        p,
                        "Thinking Effort",
                        "Control reasoning depth for supported models.",
                        true,
                        |ui| {
                            if let Some(next_eff) = segmented_control(
                                ui,
                                p,
                                "search_effort_seg",
                                cur_eff,
                                &[("off", "Off"), ("standard", "Standard"), ("deep", "Deep")],
                            ) {
                                ui_cfg.thinking_effort = next_eff.into();
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_quench {
                    setting_row_item(
                        ui,
                        p,
                        "Auto-quench local model after every reply",
                        "Immediately release GPU VRAM when a local response completes.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut ui_cfg.unload_after_turn).changed() {
                                ui_changed = true;
                            }
                        },
                    );
                }
                if m_ctx {
                    let cur_ctx = snap.settings.local_ctx_size;
                    setting_row_item(
                        ui,
                        p,
                        "Local Context Window",
                        "Token context window used when launching llama-server.",
                        true,
                        |ui| {
                            if let Some(next_c) = segmented_control(
                                ui,
                                p,
                                "search_ctx_seg",
                                cur_ctx,
                                &[
                                    (8192_u32, "8k"),
                                    (16384_u32, "16k"),
                                    (32768_u32, "32k"),
                                    (65536_u32, "64k"),
                                ],
                            ) {
                                state.ctx_size_draft = next_c.to_string();
                                backend.update_settings(move |s| s.local_ctx_size = next_c);
                            }
                        },
                    );
                }
                if m_loopback {
                    let mut expose = snap.settings.expose_local_api;
                    setting_row_item(
                        ui,
                        p,
                        "Expose local loopback OpenAI API",
                        "Serve OpenAI-compatible HTTP endpoints on 127.0.0.1.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut expose).changed() {
                                backend.update_settings(move |s| s.expose_local_api = expose);
                            }
                        },
                    );
                }
                if m_reach {
                    let mut only_reach = snap.settings.orchestrator.only_show_reachable_models;
                    setting_row_item(
                        ui,
                        p,
                        "Only show reachable models",
                        "Hide unconfigured providers or missing local weights from pickers.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut only_reach).changed() {
                                let mut o = snap.settings.orchestrator.clone();
                                o.only_show_reachable_models = only_reach;
                                backend.save_ui_and_orch(None, Some(o));
                            }
                        },
                    );
                }
                if m_fallback {
                    let cur_policy = if !snap.settings.auto_switch_models {
                        FallbackPolicy::Strict
                    } else {
                        snap.settings.fallback_policy
                    };
                    setting_row_item(
                        ui,
                        p,
                        "Fallback policy on failure",
                        "Ask before switching, follow an ordered chain, or fail cleanly.",
                        true,
                        |ui| {
                            if let Some(next_p) = segmented_control(
                                ui,
                                p,
                                "search_fb_seg",
                                cur_policy,
                                &[
                                    (FallbackPolicy::Ask, "Ask First"),
                                    (FallbackPolicy::AutoChain, "Auto-Chain"),
                                    (FallbackPolicy::Strict, "Never"),
                                ],
                            ) {
                                backend.update_settings(move |s| {
                                    s.fallback_policy = next_p;
                                    s.auto_switch_models = next_p != FallbackPolicy::Strict;
                                });
                            }
                        },
                    );
                }
                if m_outsource {
                    setting_row_item(
                        ui,
                        p,
                        "Cloud outsourcing policy",
                        "Manual, Assisted (sub-agents & stall rescue), or Autonomous cloud routing in Hybrid Mode.",
                        true,
                        |ui| {
                            if let Some(next_o) = segmented_control(
                                ui,
                                p,
                                "search_outsource_seg",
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
                        },
                    );
                }
                if m_fb_local {
                    let mut fb_local = snap.settings.fallback_to_local;
                    setting_row_item(
                        ui,
                        p,
                        "Allow local GPU fallback",
                        "Fall back to a local GGUF / Ollama model if cloud APIs fail.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut fb_local).changed() {
                                backend.update_settings(move |s| s.fallback_to_local = fb_local);
                            }
                        },
                    );
                }
                if m_app_edits {
                    let mut auto_edits = snap.settings.auto_approve_edits;
                    setting_row_item(
                        ui,
                        p,
                        "Auto-approve workspace edits",
                        "Patch workspace files without pausing for confirmation.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut auto_edits).changed() {
                                backend.update_settings(move |s| s.auto_approve_edits = auto_edits);
                            }
                        },
                    );
                }
                if m_app_cmds {
                    let mut auto_cmds = snap.settings.auto_approve_commands;
                    setting_row_item(
                        ui,
                        p,
                        "Auto-approve workspace commands",
                        "Run safe build/test shell commands inside the workspace.",
                        true,
                        |ui| {
                            if toggle_switch(ui, p, &mut auto_cmds).changed() {
                                backend.update_settings(move |s| s.auto_approve_commands = auto_cmds);
                            }
                        },
                    );
                }
                if m_steps {
                    let mut orch = snap.settings.orchestrator.clone();
                    setting_row_item(
                        ui,
                        p,
                        "Max Autonomous Steps",
                        "Tool steps permitted per turn before pausing to ask.",
                        true,
                        |ui| {
                            if ui
                                .add(egui::Slider::new(&mut orch.max_autonomous_steps, 2..=32))
                                .changed()
                            {
                                backend.save_ui_and_orch(None, Some(orch));
                            }
                        },
                    );
                }
                if m_local_mem {
                    let mut local_only = snap.settings.local_only_memory;
                    setting_row_item(
                        ui,
                        p,
                        "Keep persistent memory local-only",
                        "Omit USER.md and MEMORY.md from cloud model prompts.",
                        false,
                        |ui| {
                            if toggle_switch(ui, p, &mut local_only).changed() {
                                backend.update_settings(move |s| s.local_only_memory = local_only);
                            }
                        },
                    );
                }
                if m_mem_review {
                    let mut require_approval = snap.settings.memory_require_approval;
                    setting_row_item(
                        ui,
                        p,
                        "Review agent memory updates before saving",
                        "Queue agent memory_manage writes in the Memory Review Inbox before applying.",
                        false,
                        |ui| {
                            if toggle_switch(ui, p, &mut require_approval).changed() {
                                backend.update_settings(move |s| {
                                    s.memory_require_approval = require_approval;
                                });
                            }
                        },
                    );
                }
                if m_rag_embed {
                    let mut enable_embed = snap.settings.rag_enable_embeddings;
                    setting_row_item(
                        ui,
                        p,
                        "Enable local RAG dense embeddings",
                        "Augment BM25 with loopback llama-server or Ollama embedding vectors.",
                        false,
                        |ui| {
                            if toggle_switch(ui, p, &mut enable_embed).changed() {
                                backend.update_settings(move |s| {
                                    s.rag_enable_embeddings = enable_embed;
                                });
                            }
                        },
                    );
                }
                if m_kv_quant {
                    let cur_kv = snap.settings.local_kv_cache_type.as_str();
                    setting_row_item(
                        ui,
                        p,
                        "Local KV-Cache Quantization",
                        "Control VRAM footprint vs precision for llama-server context buffers.",
                        false,
                        |ui| {
                            if let Some(next_kv) = segmented_control(
                                ui,
                                p,
                                "search_kv_quant_seg",
                                cur_kv,
                                &[("f16", "f16"), ("q8_0", "q8_0"), ("q4_0", "q4_0")],
                            ) {
                                let kv_str = next_kv.to_string();
                                backend.update_settings(move |s| {
                                    s.local_kv_cache_type = kv_str;
                                });
                            }
                        },
                    );
                }
                if m_auto_pause {
                    let mut paused = snap.settings.automations_paused;
                    setting_row_item(
                        ui,
                        p,
                        "Pause all scheduled automations",
                        "Global kill-switch pausing background cron automations until resumed.",
                        false,
                        |ui| {
                            if toggle_switch(ui, p, &mut paused).changed() {
                                backend.update_settings(move |s| {
                                    s.automations_paused = paused;
                                });
                            }
                        },
                    );
                }

                if ui_changed {
                    backend.save_ui_and_orch(Some(ui_cfg), None);
                }
            },
        );
        ui.add_space(16.0);
    }

    // Deep multi-field editors when specifically searched
    if matches_any(&["key", "gemini", "anthropic", "openrouter", "openai", "alias", "custom"]) {
        hits += 1;
        render_models_section(ui, state, backend, snap, p);
        ui.add_space(16.0);
    }
    if matches_any(&["runtime", "runtimes", "racket", "orchestrator", "planner", "executor", "module", "instructions"]) {
        hits += 1;
        render_agent_section(ui, state, backend, snap, p);
        ui.add_space(16.0);
    }
    if matches_any(&["plugin", "plugins", "mcp", "dependency", "dependencies", "npm", "pip", "cargo", "antigravity"]) {
        hits += 1;
        crate::plugins::render_plugins_body(ctx, ui, state, backend, p);
        ui.add_space(14.0);
        crate::customizations::render_mcp_tab(ui, state, backend, p);
        ui.add_space(16.0);
    }
    if matches_any(&["automation", "automations", "playbook", "schedule", "cron", "inbox", "workflow"]) {
        hits += 1;
        crate::customizations::render_automations_body(ctx, ui, state, backend, p);
        ui.add_space(16.0);
    }
    if matches_any(&["memory", "user.md", "memory.md", "undo"]) {
        hits += 1;
        render_memory_section(ui, state, backend, snap, p);
        ui.add_space(16.0);
    }
    if matches_any(&["audit", "trust", "trusted", "dpapi", "encrypt"]) {
        hits += 1;
        render_privacy_section(ui, backend, snap, p);
    }

    if hits == 0 {
        empty_state_block(
            ui,
            p,
            Icon::Search,
            "No matching settings",
            "Try searching \"theme\", \"api\", \"memory\", \"vram\", \"mcp\", \"racket\", \"automation\", or \"privacy\".",
            Some("Reset Search"),
        )
        .then(|| state.settings_search.clear());
    }
}


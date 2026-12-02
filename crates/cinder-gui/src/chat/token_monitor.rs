use crate::app_state::{resolve_model_display_name, GuiState, ModelsSubTab, SettingsTab};
use crate::backend::BackendHandle;
use crate::icons::{icon_button, Icon};
use crate::theme::{
    danger_button, ghost_button, secondary_button, toggle_switch, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_net::PrivacyMode;
use std::collections::BTreeMap;
use std::sync::Arc;

pub(crate) fn fmt_compact_tok(tok: u64) -> String {
    if tok >= 1_000_000 {
        format!("{:.1}M", tok as f64 / 1_000_000.0)
    } else if tok >= 1_000 {
        format!("{:.1}k", tok as f64 / 1_000.0)
    } else {
        tok.to_string()
    }
}

fn dashboard_card(ui: &mut egui::Ui, p: &CinderPalette, body: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(p.bg_card)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            body(ui);
        });
}

/// Renders the unified Telemetry Dashboard as a clean top-right floating drawer when docked.
pub(crate) fn render_dashboard_drawer(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    if !state.show_token_monitor || state.detached_monitor || (state.show_settings_modal && !state.detached_settings) {
        return;
    }
    let Some(snap) = state.snap.clone() else {
        return;
    };
    let screen = ctx.screen_rect();
    let drawer_w = 392.0_f32.min((screen.width() - 28.0).max(300.0));
    let max_h = (screen.height() - 76.0).max(260.0);

    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        state.show_token_monitor = false;
        return;
    }

    let area_resp = egui::Area::new(egui::Id::new("cinder_unified_dashboard_drawer"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_TOP, [-14.0, 52.0])
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::new(1.0_f32, p.border_strong))
                .corner_radius(CornerRadius::same(12))
                .shadow(egui::epaint::Shadow {
                    offset: [0, 8],
                    blur: 24,
                    spread: 0,
                    color: Color32::from_black_alpha(if p.is_light { 28 } else { 96 }),
                })
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(drawer_w - 24.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new("Telemetry Dashboard")
                                .strong()
                                .color(p.text),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if icon_button(ui, p, Icon::Close, false, "Close Dashboard").clicked() {
                                state.show_token_monitor = false;
                            }
                            if icon_button(
                                ui,
                                p,
                                Icon::PopOut,
                                false,
                                "Pop Out into standalone OS window",
                            )
                            .clicked()
                            {
                                state.detach_monitor();
                            }
                        });
                    });
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("unified_dashboard_drawer_scroll")
                        .animated(false)
                        .auto_shrink([false, true])
                        .max_height((max_h - 46.0).max(180.0))
                        .show(ui, |ui| {
                            render_dashboard_cards(ui, state, backend, &snap, p, false);
                        });
                });
        });

    // Close when clicking outside (excluding topbar trigger region)
    let clicked_outside = ctx.input(|i| {
        i.pointer.primary_pressed()
            && i.pointer.interact_pos().is_some_and(|pos| {
                !area_resp.response.rect.contains(pos) && pos.y > 48.0
            })
    });
    if clicked_outside {
        state.show_token_monitor = false;
    }
}

/// Renders the 4 unified Telemetry Dashboard cards (shared by the docked drawer and detached window).
pub(crate) fn render_dashboard_cards(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &crate::backend::UiSnapshot,
    p: &CinderPalette,
    is_detached: bool,
) {
    let active_id = snap.settings.active_model_id.clone();
    let active_label = resolve_model_display_name(snap, &active_id);
    let is_gen = state.is_busy();
    let is_hybrid = snap.settings.privacy_mode == PrivacyMode::Hybrid;
    let srv_running = snap.server_status.running;

    // ── Card 1: Context Window & Session Actions ───────────────────────────
    if let Some(ref sess) = snap.active_session {
        let ctx_limit = if active_id.starts_with("local::") {
            snap.settings.local_ctx_size as usize
        } else {
            snap.cloud_catalog
                .iter()
                .chain(snap.custom_models.iter())
                .find(|m| m.id == active_id)
                .map(|m| m.context_window as usize)
                .unwrap_or(128_000)
        };
        let mem_chars = snap.memory.user_chars + snap.memory.workspace_chars;
        let budget = harness_core::estimate_session_context_budget(
            sess,
            &snap.workspace_rules,
            mem_chars,
            ctx_limit,
        );
        let pct_num = (budget.pct * 100.0).min(999.0);
        let pct_col = if pct_num >= 85.0 {
            p.red
        } else if pct_num >= 60.0 {
            p.amber
        } else {
            p.green
        };

        dashboard_card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new("Context Window").small().strong().color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "~{} / {} ({:.0}%)",
                            fmt_compact_tok(budget.total_tokens as u64),
                            fmt_compact_tok(budget.limit_tokens as u64),
                            pct_num
                        ))
                        .small()
                        .color(pct_col),
                    );
                });
            });
            ui.add_space(4.0);
            ui.add(egui::ProgressBar::new(budget.pct.clamp(0.0, 1.0)));
            ui.add_space(4.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "Model: {active_label} · Sys {} · Rules {} · Mem {} · Chat {} · Tools {}",
                        fmt_compact_tok(budget.system_tokens as u64),
                        fmt_compact_tok(budget.rules_tokens as u64),
                        fmt_compact_tok(budget.memory_tokens as u64),
                        fmt_compact_tok(budget.chat_tokens as u64),
                        fmt_compact_tok(budget.tool_tokens as u64),
                    ))
                    .small()
                    .color(p.muted),
                )
                .wrap(),
            );
            if budget.archived_tool_tokens > 0 {
                ui.label(
                    egui::RichText::new(format!(
                        "Archived tool logs: ~{} tok (stored locally, off-wire)",
                        fmt_compact_tok(budget.archived_tool_tokens as u64)
                    ))
                    .small()
                    .color(p.muted),
                );
            }
            if active_id.starts_with("local::") && budget.pct >= 0.70 {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new(
                        "High local context fill slows prefill; auto-compacts before overflow.",
                    )
                    .small()
                    .color(p.amber),
                );
            }
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let can_compact = !is_gen && sess.messages.len() >= 2;
                if ui
                    .add_enabled(can_compact, egui::Button::new("Compact Context"))
                    .clicked()
                {
                    backend.compact_context(sess.id.clone());
                }
                if secondary_button(ui, p, "New Chat").clicked() {
                    if sess.workspace_path.trim().is_empty() {
                        backend.create_standalone_session(None);
                    } else {
                        backend.create_session(None, Some(sess.workspace_path.clone()));
                    }
                    if !is_detached {
                        state.show_token_monitor = false;
                    }
                }
                if !sess.messages.is_empty() && secondary_button(ui, p, "Export .md").clicked() {
                    backend.export_session_markdown(sess.id.clone());
                    if !is_detached {
                        state.show_token_monitor = false;
                    }
                }
            });
        });

        ui.add_space(8.0);

        // ── Card 2: Token Ledger, Spend & OpenRouter Budget ────────────────
        let mut sess_prompt_tok = 0u64;
        let mut sess_comp_tok = 0u64;
        let mut per_model: BTreeMap<String, (u64, usize)> = BTreeMap::new();
        for m in &sess.messages {
            let pt = m.prompt_tokens.unwrap_or(0);
            let ct = m.completion_tokens.unwrap_or(0);
            sess_prompt_tok += pt;
            sess_comp_tok += ct;
            if m.role == "assistant" && (pt + ct > 0) {
                let mid = m.model_id.clone().unwrap_or_else(|| "Assistant".into());
                let entry = per_model.entry(mid).or_insert((0, 0));
                entry.0 += pt + ct;
                entry.1 += 1;
            }
        }
        if is_gen && snap.live_activity.session_id.as_deref() == Some(&sess.id) {
            sess_prompt_tok += snap.live_activity.live_prompt_tokens;
            sess_comp_tok += snap.live_activity.live_completion_tokens;
        }
        let mut model_rows: Vec<(String, u64, usize)> = per_model
            .into_iter()
            .map(|(mid, (tok, turns))| (mid, tok, turns))
            .collect();
        model_rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let est_cost = harness_store::estimate_session_cost_usd(sess, &snap.cloud_catalog);
        let spend_warn_lim = snap.settings.session_spend_warn_usd;
        let over_budget = spend_warn_lim.is_some_and(|lim| est_cost >= lim);
        let spend_str = if est_cost <= 0.00001 {
            "$0.00 (local/free)".to_string()
        } else if est_cost < 0.01 {
            format!("${est_cost:.4}")
        } else {
            format!("${est_cost:.2}")
        };

        dashboard_card(ui, p, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Token Ledger & Budget")
                        .small()
                        .strong()
                        .color(p.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} total",
                            fmt_compact_tok(sess_prompt_tok + sess_comp_tok)
                        ))
                        .small()
                        .color(p.text),
                    );
                });
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "In {} · Out {}{}",
                        fmt_compact_tok(sess_prompt_tok),
                        fmt_compact_tok(sess_comp_tok),
                        if is_gen && snap.live_activity.live_tokens_per_sec > 0.1 {
                            format!(" · {:.1} tok/s", snap.live_activity.live_tokens_per_sec)
                        } else {
                            String::new()
                        }
                    ))
                    .small()
                    .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new(format!("Spend: {spend_str}"))
                            .small()
                            .color(if over_budget { p.amber } else { p.muted }),
                    );
                });
            });
            if let Some((rem_usd, total_usd)) = snap.openrouter_credits {
                let low = rem_usd < 1.0;
                ui.label(
                    egui::RichText::new(format!(
                        "OpenRouter Credits: ${rem_usd:.2} remaining (of ${total_usd:.2})"
                    ))
                    .small()
                    .color(if low { p.amber } else { p.green }),
                );
            }
            if over_budget {
                if let Some(lim) = spend_warn_lim {
                    ui.label(
                        egui::RichText::new(format!(
                            "Soft spend warning: ${est_cost:.2} >= ${lim:.2}"
                        ))
                        .small()
                        .strong()
                        .color(p.amber),
                    );
                }
            }
            if let Some(cap) = snap.settings.hard_budget_cap_usd {
                let hit = est_cost >= cap;
                ui.label(
                    egui::RichText::new(if hit {
                        format!("Hard spend cap reached: ${est_cost:.2} / ${cap:.2} (paid calls paused)")
                    } else {
                        format!("Hard spend cap: ${est_cost:.2} / ${cap:.2}")
                    })
                    .small()
                    .color(if hit { p.red } else { p.muted }),
                );
            }
            if let Some(tok_cap) = snap.settings.session_token_budget {
                let total_tok = sess_prompt_tok + sess_comp_tok;
                let hit = total_tok >= tok_cap;
                ui.label(
                    egui::RichText::new(if hit {
                        format!(
                            "Token budget reached: {} / {} (outsource paused)",
                            fmt_compact_tok(total_tok),
                            fmt_compact_tok(tok_cap)
                        )
                    } else {
                        format!(
                            "Token budget: {} / {}",
                            fmt_compact_tok(total_tok),
                            fmt_compact_tok(tok_cap)
                        )
                    })
                    .small()
                    .color(if hit { p.amber } else { p.muted }),
                );
            }
            if snap.settings.outsource_free_only {
                ui.label(
                    egui::RichText::new("Outsourcing: Free / local models only")
                        .small()
                        .color(p.muted),
                );
            }
            if !model_rows.is_empty() {
                ui.add_space(3.0);
                for (mid, tok, turns) in model_rows.iter().take(4) {
                    let m_lbl = resolve_model_display_name(snap, mid);
                    let t_word = if *turns == 1 { "turn" } else { "turns" };
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(format!(
                                "• {m_lbl} — {} ({turns} {t_word})",
                                fmt_compact_tok(*tok)
                            ))
                            .small()
                            .color(p.muted),
                        )
                        .truncate(),
                    );
                }
            }
        });

        ui.add_space(8.0);
    }

    // ── Card 3: GPU, VRAM Sparkline & Local Engine ─────────────────────────
    dashboard_card(ui, p, |ui| {
        let gpu = snap.hardware.gpus.first();
        let vram_used = gpu.map(|g| g.vram_used_mb).unwrap_or(0);
        let vram_tot = gpu.map(|g| g.vram_total_mb).unwrap_or(0).max(1);
        let util_str = gpu
            .and_then(|g| g.utilization_pct)
            .map(|u| format!(" · {u}%"))
            .unwrap_or_default();

        // Zero-collision GPU header: right-to-left allocates stats + refresh first,
        // then left-aligned GPU name truncates gracefully into remaining space.
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, p, Icon::Refresh, false, "Probe GPU & VRAM").clicked() {
                    backend.refresh_state(true);
                }
                ui.label(
                    egui::RichText::new(format!(
                        "{:.1}/{:.1} GB{util_str}",
                        vram_used as f32 / 1024.0,
                        vram_tot as f32 / 1024.0
                    ))
                    .small()
                    .color(p.muted),
                );
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(gpu.map(|g| g.name.as_str()).unwrap_or("GPU VRAM"))
                                .small()
                                .strong()
                                .color(p.text),
                        )
                        .truncate(),
                    );
                });
            });
        });
        ui.add_space(3.0);
        ui.add(egui::ProgressBar::new(vram_used as f32 / vram_tot as f32));

        if !snap.vram_history.is_empty() {
            ui.add_space(5.0);
            let (spark_rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width().max(120.0), 34.0),
                egui::Sense::hover(),
            );
            if ui.is_rect_visible(spark_rect) {
                let painter = ui.painter();
                painter.rect_filled(spark_rect, CornerRadius::same(4), p.bg);
                painter.rect_stroke(
                    spark_rect,
                    CornerRadius::same(4),
                    Stroke::new(1.0_f32, p.border),
                    egui::StrokeKind::Inside,
                );
                let samples = &snap.vram_history;
                let n = samples.len();
                let denom = vram_tot.max(1) as f32;
                let pad = 3.0_f32;
                let w = (spark_rect.width() - pad * 2.0).max(1.0);
                let h = (spark_rect.height() - pad * 2.0).max(1.0);
                let mut pts: Vec<egui::Pos2> = Vec::with_capacity(n.max(2));
                if n == 1 {
                    let frac = (samples[0] as f32 / denom).clamp(0.0, 1.0);
                    let y = spark_rect.bottom() - pad - frac * h;
                    pts.push(egui::pos2(spark_rect.left() + pad, y));
                    pts.push(egui::pos2(spark_rect.right() - pad, y));
                } else {
                    for (idx, &mb) in samples.iter().enumerate() {
                        let t = idx as f32 / (n - 1) as f32;
                        let frac = (mb as f32 / denom).clamp(0.0, 1.0);
                        pts.push(egui::pos2(
                            spark_rect.left() + pad + t * w,
                            spark_rect.bottom() - pad - frac * h,
                        ));
                    }
                }
                if pts.len() >= 2 {
                    let fill_col = Color32::from_rgba_unmultiplied(
                        p.accent.r(),
                        p.accent.g(),
                        p.accent.b(),
                        32,
                    );
                    let bottom_y = spark_rect.bottom() - pad;
                    for win in pts.windows(2) {
                        let a = win[0];
                        let b = win[1];
                        painter.add(egui::Shape::convex_polygon(
                            vec![
                                a,
                                b,
                                egui::pos2(b.x, bottom_y),
                                egui::pos2(a.x, bottom_y),
                            ],
                            fill_col,
                            Stroke::NONE,
                        ));
                    }
                    painter.add(egui::Shape::line(pts, Stroke::new(1.5_f32, p.accent)));
                }
            }
            let min_gb = snap.vram_history.iter().copied().min().unwrap_or(0) as f32 / 1024.0;
            let max_gb = snap.vram_history.iter().copied().max().unwrap_or(0) as f32 / 1024.0;
            ui.label(
                egui::RichText::new(format!(
                    "VRAM trend ({} samples): min {min_gb:.1} · now {:.1} · max {max_gb:.1} GB",
                    snap.vram_history.len(),
                    vram_used as f32 / 1024.0,
                ))
                .size(10.0)
                .color(p.muted),
            );
        }

        ui.add_space(5.0);
        if srv_running {
            ui.horizontal(|ui| {
                let mname = snap
                    .server_status
                    .model_name
                    .as_deref()
                    .unwrap_or("Local Model");
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(format!(
                            "Serving: {mname} · {}k ctx · {}",
                            snap.settings.local_ctx_size / 1024,
                            snap.settings.local_kv_cache_type
                        ))
                        .small()
                        .color(p.accent_hot),
                    )
                    .truncate(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if danger_button(ui, p, "Quench").clicked() {
                        backend.stop_all_local_models();
                    }
                });
            });
        } else {
            ui.label(
                egui::RichText::new(format!(
                    "Local engine cold · {}k ctx · {}",
                    snap.settings.local_ctx_size / 1024,
                    snap.settings.local_kv_cache_type
                ))
                .small()
                .color(p.muted),
            );
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new("Auto-quench after reply")
                    .small()
                    .color(p.text),
            );
            let mut unload_after = snap.settings.ui.unload_after_turn;
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if toggle_switch(ui, p, &mut unload_after).changed() {
                    let mut next_ui = snap.settings.ui.clone();
                    next_ui.unload_after_turn = unload_after;
                    backend.save_ui_and_orch(Some(next_ui), None);
                }
            });
        });

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let eng_lbl = if snap.engine_status.llama_server_installed {
                "llama-server Ready"
            } else {
                "llama-server Missing"
            };
            ui.label(egui::RichText::new(eng_lbl).small().color(p.muted));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, p, egui::RichText::new("Local Forge").small().color(p.accent))
                    .clicked()
                {
                    state.open_models_settings(ModelsSubTab::Vault);
                    if !is_detached {
                        state.show_token_monitor = false;
                    }
                }
                if !snap.engine_status.llama_server_installed
                    && secondary_button(ui, p, "Install CUDA").clicked()
                {
                    backend.install_engine("cuda".into());
                }
            });
        });
    });

    ui.add_space(8.0);

    // ── Card 4: Network Gate & Cloud Quotas ────────────────────────────────
    dashboard_card(ui, p, |ui| {
        ui.horizontal(|ui| {
            let priv_col = if is_hybrid { p.amber } else { p.green };
            let priv_title = if is_hybrid {
                "Hybrid (Cloud + Local)"
            } else {
                "Strict Local Mode"
            };
            ui.label(egui::RichText::new("●").small().color(priv_col));
            ui.label(egui::RichText::new(priv_title).small().strong().color(p.text));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let next_lbl = if is_hybrid { "Go Local" } else { "Allow Hybrid" };
                if secondary_button(ui, p, next_lbl).clicked() {
                    backend.set_privacy(if is_hybrid {
                        PrivacyMode::StrictLocal
                    } else {
                        PrivacyMode::Hybrid
                    });
                }
            });
        });
        ui.add_space(4.0);
        let avg_q = if snap.cloud_quotas.is_empty() {
            100.0
        } else {
            let sum: f64 = snap
                .cloud_quotas
                .iter()
                .map(|q| {
                    let lim = q.daily_token_limit.max(1) as f64;
                    ((lim - q.tokens_today as f64).max(0.0) / lim) * 100.0
                })
                .sum();
            sum / snap.cloud_quotas.len() as f64
        };
        ui.horizontal(|ui| {
            ui.label(
                egui::RichText::new(format!("Cloud Quotas: {:.0}% daily", avg_q))
                    .small()
                    .color(p.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ghost_button(ui, p, egui::RichText::new("Audit Log").small().color(p.muted))
                    .clicked()
                {
                    state.open_settings(SettingsTab::PrivacySecurity);
                    if !is_detached {
                        state.show_token_monitor = false;
                    }
                }
                if ghost_button(ui, p, egui::RichText::new("Quotas").small().color(p.muted))
                    .clicked()
                {
                    state.open_models_settings(ModelsSubTab::Quotas);
                    if !is_detached {
                        state.show_token_monitor = false;
                    }
                }
            });
        });
    });
}

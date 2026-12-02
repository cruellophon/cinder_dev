mod bubble;
mod composer;
mod composer_widgets;
pub(crate) mod token_monitor;
mod trace;

use bubble::render_chat_message_list;
#[cfg(test)]
use composer::composer_return_key_shortcut;
use composer::render_composer;
use trace::{fmt_compact_latency, fmt_thousands, render_activity_and_thought_trace};
#[cfg(test)]
pub(crate) use trace::{
    fmt_worked_header, format_antigravity_tool_step, parse_thought_trace_steps, window_trace_slice,
};
pub(crate) use trace::summarize_tool_activity_group;

use crate::app_state::{
    resolve_model_display_name, GuiState, ModelsSubTab, SettingsTab, StageTab, TurnErrorKind,
};
use crate::backend::BackendHandle;
use crate::icons::Icon;
use crate::markdown::{render_diff, render_markdown};
use crate::theme::{
    badge, copy_to_clipboard, danger_button, draw_cinder_orb_animated, draw_working_indicator,
    ghost_button, ghost_button_with_icon, inline_icon, input_frame, primary_button,
    request_smooth_anim_repaint, secondary_button, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_store::AgentMode;
use std::collections::BTreeSet;
use std::sync::Arc;

fn animated_working_stroke(ui: &egui::Ui, p: &CinderPalette) -> Stroke {
    let t = ui.input(|i| i.time) as f32;
    let pulse = (t * 3.2).sin() * 0.5 + 0.5;
    let alpha = (85.0 + pulse * 105.0) as u8;
    Stroke::new(
        1.0_f32,
        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), alpha),
    )
}

fn draw_working_dots(ui: &mut egui::Ui, p: &CinderPalette) {
    let t = ui.input(|i| i.time) as f32;
    let (dots_rect, _) = ui.allocate_exact_size(egui::vec2(22.0, 12.0), egui::Sense::hover());
    for d in 0..3 {
        let phase = t * 5.0 - (d as f32) * 0.85;
        let lift = phase.sin().max(0.0);
        let a = (90.0 + lift * 160.0) as u8;
        let x = dots_rect.left() + 3.0 + (d as f32) * 6.5;
        let y = dots_rect.center().y + 1.5 - lift * 2.8;
        ui.painter().circle_filled(
            egui::pos2(x, y),
            1.6,
            Color32::from_rgba_unmultiplied(p.accent_hot.r(), p.accent_hot.g(), p.accent_hot.b(), a),
        );
    }
}

fn paint_live_shimmer_bar(ui: &mut egui::Ui, p: &CinderPalette) {
    let avail_w = ui.available_width().max(80.0);
    let (track, _) = ui.allocate_exact_size(egui::vec2(avail_w, 3.5), egui::Sense::hover());
    if !ui.is_rect_visible(track) {
        return;
    }
    let painter = ui.painter();
    painter.rect_filled(track, CornerRadius::same(2), p.bg_hover);

    let t = ui.input(|i| i.time) as f32;
    let cycle = (t * 0.85).fract();
    let glow_w = (avail_w * 0.28).clamp(36.0, 140.0);
    let travel = avail_w + glow_w;
    let x0 = (track.left() - glow_w + cycle * travel).max(track.left());
    let x1 = (track.left() + cycle * travel).min(track.right());
    if x1 > x0 {
        let seg = egui::Rect::from_min_max(
            egui::pos2(x0, track.top()),
            egui::pos2(x1, track.bottom()),
        );
        painter.rect_filled(seg, CornerRadius::same(2), p.accent);
    }
    request_smooth_anim_repaint(ui.ctx());
}

pub fn render_chat_column(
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
    let Some(sess) = snap.active_session.clone() else {
        ui.centered_and_justified(|ui| {
            ui.label(egui::RichText::new("No active conversation.").color(p.muted));
        });
        return;
    };

    state.sync_turn_timer();
    if state.is_busy() {
        request_smooth_anim_repaint(ctx);
    }

    let is_standalone = sess.workspace_path.trim().is_empty();
    let has_messages = !sess.messages.is_empty();

    // Centered readable column metrics; dock bottom banners & composer before message stream
    let panel_w = ui.max_rect().width().max(280.0);
    let col_w = (panel_w - 48.0).clamp(320.0, p.chat_max_width);

    if state.show_chat_find {
        ui.add_space(6.0);
        with_centered_column(ui, panel_w, col_w, |ui| {
            Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::new(1.0_f32, p.accent.gamma_multiply(0.75)))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        ui.label(egui::RichText::new("Find:").small().strong().color(p.text));
                        let find_id = ui.make_persistent_id("chat_find_input");
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut state.chat_find_query)
                                .id(find_id)
                                .hint_text("Search messages in this thread...")
                                .desired_width(220.0),
                        );
                        if state.chat_find_focus_req {
                            resp.request_focus();
                            state.chat_find_focus_req = false;
                        }
                        if resp.changed() {
                            state.chat_find_match_idx = 0;
                        }
                        let q_low = state.chat_find_query.trim().to_ascii_lowercase();
                        let matches: Vec<String> = if q_low.is_empty() {
                            Vec::new()
                        } else {
                            sess.messages
                                .iter()
                                .filter(|m| {
                                    m.content.to_ascii_lowercase().contains(&q_low)
                                        || m.thinking
                                            .as_deref()
                                            .is_some_and(|t| t.to_ascii_lowercase().contains(&q_low))
                                })
                                .map(|m| m.id.clone())
                                .collect()
                        };
                        if !q_low.is_empty() && state.chat_find_match_idx >= matches.len() {
                            state.chat_find_match_idx = 0;
                        }
                        if resp.changed() && !matches.is_empty() {
                            state.chat_find_scroll_to_msg =
                                Some(matches[state.chat_find_match_idx].clone());
                        }
                        let count_lbl = if q_low.is_empty() {
                            String::new()
                        } else if matches.is_empty() {
                            "0 matches".to_string()
                        } else {
                            format!("{} / {}", state.chat_find_match_idx + 1, matches.len())
                        };
                        if !count_lbl.is_empty() {
                            ui.label(egui::RichText::new(count_lbl).small().color(p.muted));
                        }
                        let nav_prev = secondary_button(ui, p, "Prev");
                        let nav_next = secondary_button(ui, p, "Next");
                        let enter_next = resp.has_focus()
                            && ctx.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                        let shift_enter_prev = resp.has_focus()
                            && ctx.input(|i| i.key_pressed(egui::Key::Enter) && i.modifiers.shift);
                        if !matches.is_empty() && (nav_next.clicked() || enter_next) {
                            state.chat_find_match_idx =
                                (state.chat_find_match_idx + 1) % matches.len();
                            state.chat_find_scroll_to_msg =
                                Some(matches[state.chat_find_match_idx].clone());
                        }
                        if !matches.is_empty() && (nav_prev.clicked() || shift_enter_prev) {
                            state.chat_find_match_idx = if state.chat_find_match_idx == 0 {
                                matches.len() - 1
                            } else {
                                state.chat_find_match_idx - 1
                            };
                            state.chat_find_scroll_to_msg =
                                Some(matches[state.chat_find_match_idx].clone());
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ghost_button(ui, p, egui::RichText::new("Close").small()).clicked() {
                                state.show_chat_find = false;
                                state.chat_find_query.clear();
                                state.chat_find_scroll_to_msg = None;
                            }
                            if has_messages
                                && ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new("Export .md").small().color(p.muted),
                                )
                                .on_hover_text("Save this conversation as a Markdown file")
                                .clicked()
                            {
                                backend.export_session_markdown(sess.id.clone());
                            }
                        });
                    });
                });
        });
    }

    if !is_standalone
        && !snap.workspace_instruction_files.is_empty()
        && !snap
            .settings
            .is_workspace_trusted(std::path::Path::new(&sess.workspace_path))
    {
        let preview_files = if snap.workspace_instruction_files.len() <= 3 {
            snap.workspace_instruction_files.join(", ")
        } else {
            format!(
                "{}, +{} more",
                snap.workspace_instruction_files[..3].join(", "),
                snap.workspace_instruction_files.len() - 3
            )
        };
        ui.add_space(6.0);
        with_centered_column(ui, panel_w, col_w, |ui| {
            Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        badge(ui, "UNTRUSTED WORKSPACE RULES", p.amber, p.bg_card);
                        ui.label(
                            egui::RichText::new(format!("Ignored until trusted: {preview_files}"))
                                .small()
                                .color(p.muted),
                        );
                        if primary_button(ui, p, "Trust Folder").clicked() {
                            backend.set_workspace_trusted(sess.workspace_path.clone(), true);
                        }
                    });
                });
        });
    }

    if is_standalone && !snap.scratch_files.is_empty() {
        ui.add_space(6.0);
        with_centered_column(ui, panel_w, col_w, |ui| {
            Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::new(1.0_f32, p.border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(12, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        badge(ui, "SCRATCHPAD", p.amber, p.bg_card);
                        for f in &snap.scratch_files {
                            if ghost_button_with_icon(
                                ui,
                                p,
                                egui::RichText::new(&f.rel_path)
                                    .small()
                                    .monospace()
                                    .color(p.text),
                                Icon::Download,
                                p.muted,
                                true,
                            )
                            .on_hover_text("Save copy of this scratchpad file to disk")
                            .clicked()
                            {
                                backend.save_scratch_file_as(sess.id.clone(), f.rel_path.clone());
                            }
                        }
                        if ghost_button(
                            ui,
                            p,
                            egui::RichText::new("Reveal Folder").small().color(p.muted),
                        )
                        .on_hover_text("Open session scratchpad folder in file manager")
                        .clicked()
                        {
                            backend.reveal_scratch_dir(sess.id.clone());
                        }
                        if ghost_button(
                            ui,
                            p,
                            egui::RichText::new("Export to Folder…")
                                .small()
                                .color(p.amber),
                        )
                        .on_hover_text(
                            "Copy scratchpad files into a folder and attach as project workspace",
                        )
                        .clicked()
                        {
                            backend.export_scratch_to_workspace(sess.id.clone());
                        }
                    });
                });
        });
    }

    let (changed_files, added_lines, removed_lines) = summarize_checkpoints(&sess);
    let has_changes_bar = changed_files > 0;
    let mut clear_pending_question = false;
    let mut clear_pending_approval = false;
    let mut clear_pending_fallback = false;

    egui::TopBottomPanel::bottom(egui::Id::new(("chat_bottom_dock", &sess.id)))
        .frame(Frame::NONE)
        .show_separator_line(false)
        .show_inside(ui, |ui| {
            ui.add_space(4.0);
            with_centered_column(ui, panel_w, col_w, |ui| {
                if let Some(ref pq) = sess.pending_question {
                    if pq.id.starts_with("step_contingent") {
                        Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.2_f32, p.amber))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    badge(ui, "AUTO STEP CONTINGENT", p.amber, p.bg_elev);
                                    ui.label(egui::RichText::new(&pq.question).strong());
                                });
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    for opt in &pq.options {
                                        let clicked = if opt.to_ascii_lowercase().contains("stop") {
                                            danger_button(ui, p, opt).clicked()
                                        } else if opt == "+4 Steps" || opt == "+8 Steps" {
                                            primary_button(ui, p, opt).clicked()
                                        } else {
                                            secondary_button(ui, p, opt).clicked()
                                        };
                                        if clicked {
                                            let note = std::mem::take(&mut state.question_custom_text);
                                            state.selected_question_opts.clear();
                                            state.last_turn_error = None;
                                            state.is_generating = true;
                                            state.turn_started_at = Some(std::time::Instant::now());
                                            clear_pending_question = true;
                                            backend.answer_question(
                                                sess.id.clone(),
                                                vec![opt.clone()],
                                                note,
                                            );
                                        }
                                    }
                                    input_frame(p, false).show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.question_custom_text,
                                            )
                                            .hint_text("Steering note or step count...")
                                            .desired_width(230.0)
                                            .frame(false),
                                        );
                                    });
                                    if !state.question_custom_text.trim().is_empty()
                                        && primary_button(ui, p, "Continue").clicked()
                                    {
                                        let txt = std::mem::take(&mut state.question_custom_text);
                                        state.selected_question_opts.clear();
                                        state.last_turn_error = None;
                                        state.is_generating = true;
                                        state.turn_started_at = Some(std::time::Instant::now());
                                        clear_pending_question = true;
                                        backend.answer_question(sess.id.clone(), Vec::new(), txt);
                                    }
                                });
                            });
                    } else {
                        Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.2_f32, p.purple))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    badge(ui, "INPUT REQUIRED", p.purple, p.bg_elev);
                                    ui.label(egui::RichText::new(&pq.question).strong());
                                });
                                ui.horizontal_wrapped(|ui| {
                                    for opt in &pq.options {
                                        let sel = state.selected_question_opts.contains(opt);
                                        let clicked = if sel {
                                            primary_button(ui, p, opt).clicked()
                                        } else {
                                            secondary_button(ui, p, opt).clicked()
                                        };
                                        if clicked {
                                            if !pq.allow_multiple {
                                                state.selected_question_opts.clear();
                                            }
                                            if sel {
                                                state.selected_question_opts.remove(opt);
                                            } else {
                                                state.selected_question_opts.insert(opt.clone());
                                            }
                                        }
                                    }
                                });
                                ui.horizontal(|ui| {
                                    input_frame(p, false).show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(
                                                &mut state.question_custom_text,
                                            )
                                            .hint_text("Optional custom answer...")
                                            .desired_width(220.0)
                                            .frame(false),
                                        );
                                    });
                                    if primary_button(ui, p, "Submit Answer").clicked() {
                                        let opts: Vec<String> =
                                            state.selected_question_opts.iter().cloned().collect();
                                        let txt = state.question_custom_text.clone();
                                        state.selected_question_opts.clear();
                                        state.question_custom_text.clear();
                                        state.last_turn_error = None;
                                        state.is_generating = true;
                                        state.turn_started_at = Some(std::time::Instant::now());
                                        clear_pending_question = true;
                                        backend.answer_question(sess.id.clone(), opts, txt);
                                    }
                                });
                            });
                    }
                    ui.add_space(4.0);
                }

                if let Some(ref pa) = sess.pending_approval {
                    Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.2_f32, p.amber))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                badge(ui, &format!("{:?}", pa.risk_tier), p.amber, p.bg_elev);
                                ui.label(
                                    egui::RichText::new(format!("Approve `{}`?", pa.tool_name))
                                        .strong(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if danger_button(ui, p, "Reject").clicked() {
                                            state.last_turn_error = None;
                                            state.is_generating = true;
                                            state.turn_started_at = Some(std::time::Instant::now());
                                            clear_pending_approval = true;
                                            backend.approve_tool(sess.id.clone(), false);
                                        }
                                        if primary_button(ui, p, "Approve & Continue").clicked() {
                                            state.last_turn_error = None;
                                            state.is_generating = true;
                                            state.turn_started_at = Some(std::time::Instant::now());
                                            clear_pending_approval = true;
                                            backend.approve_tool(sess.id.clone(), true);
                                        }
                                    },
                                );
                            });
                            if let Some(ref diff) = pa.diff_preview {
                                render_diff(ui, p, diff, &pa.id);
                            } else {
                                ui.label(
                                    egui::RichText::new(&pa.arguments_json)
                                        .monospace()
                                        .small()
                                        .color(p.muted),
                                );
                            }
                        });
                    ui.add_space(4.0);
                }

                if let Some(ref pf) = sess.pending_fallback {
                    let failed_lbl = resolve_model_display_name(&snap, &pf.failed_model_id);
                    Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.2_f32, p.amber))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                badge(ui, "MODEL FALLBACK", p.amber, p.bg_elev);
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{failed_lbl} unavailable ({})",
                                        pf.reason
                                    ))
                                    .strong()
                                    .color(p.text),
                                );
                            });
                            if !pf.error_summary.trim().is_empty() {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(&pf.error_summary)
                                        .small()
                                        .color(p.muted),
                                );
                            }
                            ui.add_space(6.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 6.0;
                                if primary_button(ui, p, &format!("Retry {failed_lbl}")).clicked() {
                                    state.last_turn_error = None;
    state.is_generating = true;
                                    state.turn_started_at = Some(std::time::Instant::now());
                                    clear_pending_fallback = true;
                                    backend.resolve_fallback(
                                        sess.id.clone(),
                                        Some(pf.failed_model_id.clone()),
                                    );
                                }
                                for cand_id in &pf.candidates {
                                    let cand_lbl = resolve_model_display_name(&snap, cand_id);
                                    if secondary_button(
                                        ui,
                                        p,
                                        &format!("Continue with {cand_lbl}"),
                                    )
                                    .on_hover_text(cand_id.as_str())
                                    .clicked()
                                    {
                                        state.last_turn_error = None;
    state.is_generating = true;
                                        state.turn_started_at = Some(std::time::Instant::now());
                                        clear_pending_fallback = true;
                                        backend.resolve_fallback(
                                            sess.id.clone(),
                                            Some(cand_id.clone()),
                                        );
                                    }
                                }
                                if danger_button(ui, p, "Cancel").clicked() {
                                    clear_pending_fallback = true;
                                    backend.resolve_fallback(sess.id.clone(), None);
                                }
                            });
                        });
                    ui.add_space(4.0);
                }

                if state.is_busy() {
                    let elapsed = state.format_elapsed_since_turn_start();
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(animated_working_stroke(ui, p))
                        .corner_radius(CornerRadius::same(10))
                        .inner_margin(Margin::symmetric(12, 6))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                let (ind_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(14.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                draw_working_indicator(ui, ind_rect.center(), 5.2, p);
                                let detail = if snap.live_activity.detail.is_empty() {
                                    "Forging response"
                                } else {
                                    snap.live_activity.detail.trim_end_matches('.')
                                };
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(detail).color(p.accent_hot),
                                    )
                                    .truncate(),
                                );
                                draw_working_dots(ui, p);
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if danger_button(ui, p, "Stop").clicked() {
                                            state.is_generating = false;
                                            backend.abort_turn();
                                        }
                                        if let Some(ref el) = elapsed {
                                            ui.label(
                                                egui::RichText::new(el)
                                                    .small()
                                                    .monospace()
                                                    .color(p.muted),
                                            );
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }

                if has_changes_bar {
                    let file_word = if changed_files == 1 { "file" } else { "files" };
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(9))
                        .inner_margin(Margin::symmetric(12, 5))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{changed_files} {file_word} changed"
                                    ))
                                    .small()
                                    .color(p.text),
                                );
                                ui.label(
                                    egui::RichText::new(format!("+{added_lines}"))
                                        .small()
                                        .color(p.green),
                                );
                                ui.label(
                                    egui::RichText::new(format!("-{removed_lines}"))
                                        .small()
                                        .color(p.red),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if secondary_button(ui, p, "Review").clicked() {
                                            state.open_stage_tab(StageTab::Diffs);
                                        }
                                    },
                                );
                            });
                        });
                    ui.add_space(4.0);
                }

                if !state.is_busy() {
                    if let Some(mut err_card) = state.last_turn_error.take() {
                        let mut dismiss_err = false;
                        let border_col = match err_card.kind {
                            TurnErrorKind::StrictLocalBlocked
                            | TurnErrorKind::RateLimitedOrQuota => p.amber,
                            _ => p.red,
                        };
                        Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.2_f32, border_col))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    badge(ui, "TURN ERROR", border_col, p.bg_elev);
                                    ui.label(
                                        egui::RichText::new(&err_card.title)
                                            .strong()
                                            .color(p.text),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ghost_button(ui, p, "×")
                                                .on_hover_text("Dismiss error")
                                                .clicked()
                                            {
                                                dismiss_err = true;
                                            }
                                            if ghost_button(
                                                ui,
                                                p,
                                                if err_card.show_raw {
                                                    "Hide details"
                                                } else {
                                                    "Details"
                                                },
                                            )
                                            .clicked()
                                            {
                                                err_card.show_raw = !err_card.show_raw;
                                            }
                                        },
                                    );
                                });
                                ui.add_space(3.0);
                                ui.label(
                                    egui::RichText::new(&err_card.guidance)
                                        .small()
                                        .color(p.muted),
                                );
                                if err_card.show_raw && !err_card.raw_detail.is_empty() {
                                    ui.add_space(4.0);
                                    Frame::new()
                                        .fill(p.bg_elev)
                                        .corner_radius(CornerRadius::same(6))
                                        .inner_margin(Margin::symmetric(8, 5))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(
                                                    egui::RichText::new(&err_card.raw_detail)
                                                        .small()
                                                        .monospace()
                                                        .color(p.text),
                                                );
                                            });
                                        });
                                    if ghost_button(ui, p, "Copy Raw Error").clicked() {
                                        copy_to_clipboard(ctx, &err_card.raw_detail);
                                        state.set_toast("Copied error details.", false);
                                    }
                                }
                                ui.add_space(6.0);
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    match &err_card.kind {
                                        TurnErrorKind::StrictLocalBlocked => {
                                            if primary_button(ui, p, "Switch to Hybrid Mode")
                                                .clicked()
                                            {
                                                backend.set_privacy(
                                                    harness_net::PrivacyMode::Hybrid,
                                                );
                                                dismiss_err = true;
                                            }
                                        }
                                        TurnErrorKind::MissingApiKey(_) => {
                                            if primary_button(ui, p, "Open API Keys").clicked() {
                                                state.open_models_settings(ModelsSubTab::Providers);
                                            }
                                        }
                                        TurnErrorKind::ContextOverflow => {
                                            if primary_button(ui, p, "Compact History").clicked() {
                                                backend.compact_context(sess.id.clone());
                                                dismiss_err = true;
                                            }
                                            if secondary_button(ui, p, "Increase Ctx (32k)")
                                                .clicked()
                                            {
                                                backend.update_settings(|s| {
                                                    s.local_ctx_size = 32768;
                                                });
                                            }
                                        }
                                        TurnErrorKind::LocalOomOrCrash => {
                                            if primary_button(ui, p, "Quench VRAM").clicked() {
                                                backend.stop_all_local_models();
                                            }
                                            if secondary_button(ui, p, "Set Ctx 8k").clicked() {
                                                backend.update_settings(|s| {
                                                    s.local_ctx_size = 8192;
                                                });
                                            }
                                            if secondary_button(ui, p, "Open Vault").clicked() {
                                                state.open_models_settings(ModelsSubTab::Vault);
                                            }
                                        }
                                        TurnErrorKind::RateLimitedOrQuota => {
                                            if primary_button(ui, p, "Open Quotas").clicked() {
                                                state.open_models_settings(ModelsSubTab::Quotas);
                                            }
                                            if secondary_button(ui, p, "Open Fallbacks").clicked() {
                                                state.open_settings(SettingsTab::ModelsForge);
                                            }
                                        }
                                        TurnErrorKind::LocalEngineMissing => {
                                            if primary_button(ui, p, "Install llama-server")
                                                .clicked()
                                            {
                                                backend.install_engine("llama_cpp".into());
                                            }
                                            if secondary_button(ui, p, "Open Vault").clicked() {
                                                state.open_models_settings(ModelsSubTab::Vault);
                                            }
                                        }
                                        TurnErrorKind::Generic => {}
                                    }
                                    if let Some(last_u) =
                                        sess.messages.iter().rposition(|m| m.role == "user")
                                    {
                                        if secondary_button(ui, p, "Retry Turn").clicked() {
                                            state.last_turn_error = None;
                                            state.is_generating = true;
                                            state.turn_started_at =
                                                Some(std::time::Instant::now());
                                            dismiss_err = true;
                                            backend.rewind_chat(sess.id.clone(), last_u, false, true);
                                        }
                                    }
                                });
                            });
                        ui.add_space(4.0);
                        if !dismiss_err {
                            state.last_turn_error = Some(err_card);
                        }
                    }
                }

                // Cloud -> Local >=75% context handoff warning banner
                let handoff_active_id = if sess.mode == AgentMode::Orchestrator {
                    snap.settings.orchestrator.planner_model_id.as_str()
                } else {
                    snap.settings.active_model_id.as_str()
                };
                if handoff_active_id.starts_with("local::")
                    && !state.is_busy()
                    && !state.dismissed_handoff_sessions.contains(&sess.id)
                    && sess.messages.len() >= 2
                {
                    let mem_chars = snap.memory.user_chars + snap.memory.workspace_chars;
                    let local_budget = harness_core::estimate_session_context_budget(
                        &sess,
                        &snap.workspace_rules,
                        mem_chars,
                        snap.settings.local_ctx_size as usize,
                    );
                    if local_budget.pct >= 0.75 {
                        let had_cloud = sess.messages.iter().any(|m| {
                            m.role == "assistant"
                                && m.model_id
                                    .as_deref()
                                    .is_some_and(|id| !id.is_empty() && !id.starts_with("local::"))
                        });
                        let pct_i = (local_budget.pct * 100.0).min(999.0).round() as usize;
                        let msg_txt = if had_cloud {
                            format!(
                                "Cloud -> Local context is at {pct_i}% of {}k local ctx — long history will slow prefill or auto-truncate.",
                                snap.settings.local_ctx_size / 1024
                            )
                        } else {
                            format!(
                                "Local context is at {pct_i}% of {}k ctx — compacting or forking keeps local replies fast.",
                                snap.settings.local_ctx_size / 1024
                            )
                        };
                        Frame::new()
                            .fill(p.bg_elev)
                            .stroke(Stroke::new(1.0_f32, p.amber))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    badge(
                                        ui,
                                        &format!("LOCAL CTX {pct_i}%"),
                                        p.amber,
                                        p.bg_card,
                                    );
                                    ui.label(egui::RichText::new(msg_txt).small().color(p.text));
                                    if primary_button(ui, p, "Compact Context").clicked() {
                                        backend.compact_context(sess.id.clone());
                                    }
                                    if secondary_button(ui, p, "Fork Fresh").clicked() {
                                        if sess.workspace_path.trim().is_empty() {
                                            backend.create_standalone_session(None);
                                        } else {
                                            backend.create_session(
                                                None,
                                                Some(sess.workspace_path.clone()),
                                            );
                                        }
                                    }
                                    if ghost_button(
                                        ui,
                                        p,
                                        egui::RichText::new("Dismiss").small().color(p.muted),
                                    )
                                    .clicked()
                                    {
                                        state.dismissed_handoff_sessions.insert(sess.id.clone());
                                    }
                                });
                            });
                        ui.add_space(4.0);
                    }
                }

                render_composer(ctx, ui, state, backend, &snap, &sess, p);
                ui.add_space(10.0);
            });
        });

    if clear_pending_question || clear_pending_approval || clear_pending_fallback {
        if let Some(ref mut snap_arc) = state.snap {
            let snap_mut = Arc::make_mut(snap_arc);
            if let Some(ref mut active_sess) = snap_mut.active_session {
                if active_sess.id == sess.id {
                    if clear_pending_question {
                        active_sess.pending_question = None;
                    }
                    if clear_pending_approval {
                        active_sess.pending_approval = None;
                    }
                    if clear_pending_fallback {
                        active_sess.pending_fallback = None;
                    }
                }
            }
        }
        ctx.request_repaint();
    }

    let stream_max_h = ui.available_height().max(120.0);

    let mut hero_clicked_prompt: Option<String> = None;
    if !has_messages && !state.is_busy() {
        // Calm minimal empty state
        egui::ScrollArea::vertical()
            .id_salt("home_hero_scroll")
            .max_height(stream_max_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.add_space((stream_max_h * 0.14).max(20.0));
                with_centered_column(ui, panel_w, col_w, |ui| {
                    ui.vertical_centered(|ui| {
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(140.0, 140.0), egui::Sense::hover());
                        draw_cinder_orb_animated(ui, rect.center(), 40.0, p);
                        ui.add_space(12.0);
                        ui.label(
                            egui::RichText::new(if is_standalone {
                                "Quick conversation"
                            } else {
                                "What are we building?"
                            })
                            .size(p.base_font_size + 7.5)
                            .strong()
                            .color(p.text),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            egui::RichText::new(if is_standalone {
                                "One-off conversation · No project folder attached"
                            } else {
                                "Drop or Ctrl+V screenshots, type @file or /skill, or right-click anywhere"
                            })
                            .small()
                            .color(p.muted),
                        );
                        ui.add_space(20.0);
                    });

                    // 3 subtle hairline starter prompt chips, centered in balanced rows beneath the orb
                    let starters: &[&str] = if is_standalone {
                        &[
                            "Explain a concept step by step",
                            "Review and refactor a code snippet",
                            "Compare tradeoffs between approaches",
                        ]
                    } else {
                        &[
                            "Summarize workspace architecture",
                            "Find bugs or warnings in this project",
                            "Draft a step-by-step plan",
                        ]
                    };
                    let mut prepared = Vec::with_capacity(starters.len());
                    for &prompt in starters {
                        let rt = egui::RichText::new(prompt).small().color(p.muted);
                        let galley = egui::WidgetText::from(rt).into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Small,
                        );
                        let chip_size = egui::vec2(
                            (galley.size().x + 24.0).ceil(),
                            (galley.size().y + 14.0).ceil().max(26.0),
                        );
                        prepared.push((prompt, galley, chip_size));
                    }

                    let max_row_w = ui.available_width().max(120.0);
                    let chip_gap = 8.0_f32;
                    let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
                    let mut cur_row: Vec<(usize, f32)> = Vec::new();
                    let mut cur_w = 0.0_f32;
                    for (idx, (_, _, sz)) in prepared.iter().enumerate() {
                        let next_w = if cur_row.is_empty() {
                            sz.x
                        } else {
                            cur_w + chip_gap + sz.x
                        };
                        if !cur_row.is_empty() && next_w > max_row_w {
                            rows.push(cur_row);
                            cur_row = vec![(idx, sz.x)];
                            cur_w = sz.x;
                        } else {
                            cur_row.push((idx, sz.x));
                            cur_w = next_w;
                        }
                    }
                    if !cur_row.is_empty() {
                        rows.push(cur_row);
                    }

                    let mut chips_opt: Vec<Option<(&'static str, Arc<egui::Galley>, egui::Vec2)>> =
                        prepared.into_iter().map(Some).collect();

                    for (r_idx, row) in rows.iter().enumerate() {
                        if r_idx > 0 {
                            ui.add_space(6.0);
                        }
                        let row_w: f32 = row.iter().map(|(_, w)| *w).sum::<f32>()
                            + chip_gap * (row.len().saturating_sub(1) as f32);
                        let left_pad = ((max_row_w - row_w) * 0.5).max(0.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = chip_gap;
                            if left_pad > 0.5 {
                                ui.add_space(left_pad - chip_gap.min(left_pad));
                            }
                            for &(idx, _) in row {
                                let Some((prompt, galley, chip_size)) = chips_opt[idx].take()
                                else {
                                    continue;
                                };
                                let (rect, resp) =
                                    ui.allocate_exact_size(chip_size, egui::Sense::click());
                                if ui.is_rect_visible(rect) {
                                    let hovered = resp.hovered();
                                    let stroke = if hovered {
                                        Stroke::new(1.0_f32, p.border_strong)
                                    } else {
                                        Stroke::NONE
                                    };
                                    ui.painter().rect(
                                        rect,
                                        CornerRadius::same(10),
                                        if hovered { p.bg_hover } else { p.bg_elev },
                                        stroke,
                                        egui::StrokeKind::Inside,
                                    );
                                    let text_pos = egui::pos2(
                                        rect.left() + 12.0,
                                        rect.center().y - galley.size().y * 0.5,
                                    );
                                    ui.painter().galley(
                                        text_pos,
                                        galley,
                                        if hovered { p.text } else { p.muted },
                                    );
                                }
                                if resp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                if resp.clicked() {
                                    hero_clicked_prompt = Some(prompt.to_string());
                                }
                            }
                        });
                    }
                });
            });
    } else {
        // Editorial Scrollable Message Stream
        let busy = state.is_busy();
        let live_elapsed = state.format_elapsed_since_turn_start();
        let mut mark_plan_approved = false;
        let force_scroll_frames = state.chat_scroll_to_bottom_frames > 0;
        if state.chat_scroll_to_bottom_frames > 0 {
            state.chat_scroll_to_bottom_frames -= 1;
        }
        let follow_bottom = state.chat_auto_follow || force_scroll_frames;
        let prev_scroll_id = ui.make_persistent_id(("chat_stream_prev_scroll", &sess.id));
        let (prev_off_y, prev_max_y) = ui
            .data(|d| d.get_temp::<(f32, f32)>(prev_scroll_id))
            .unwrap_or((0.0, 0.0));
        let scroll_out = egui::ScrollArea::vertical()
            .id_salt(("chat_stream_scroll", &sess.id))
            .max_height(stream_max_h)
            .auto_shrink([false, false])
            .animated(false)
            .stick_to_bottom(follow_bottom)
            .show(ui, |ui| {
                ui.add_space(14.0);
                with_centered_column(ui, panel_w, col_w, |ui| {
                    render_chat_message_list(
                        ctx,
                        ui,
                        state,
                        backend,
                        &snap,
                        &sess,
                        col_w,
                        busy,
                        p,
                        &mut mark_plan_approved,
                    );

                    // Live streaming turn preview (tokens + thought trace + completed tool steps)
                    let live_for_this_sess = state.is_busy()
                        && snap
                            .live_activity
                            .session_id
                            .as_deref()
                            .unwrap_or(&sess.id)
                            == sess.id;
                    if live_for_this_sess {
                        let act = &snap.live_activity;
                        Frame::new()
                            .fill(Color32::TRANSPARENT)
                            .stroke(Stroke::NONE)
                            .inner_margin(Margin::symmetric(4, 6))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 6.0;
                                    let (orb_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(18.0, 18.0),
                                        egui::Sense::hover(),
                                    );
                                    draw_cinder_orb_animated(ui, orb_rect.center(), 7.5, p);
                                    ui.label(
                                        egui::RichText::new("Cinder")
                                            .small()
                                            .strong()
                                            .color(p.text),
                                    );
                                    let raw_mid = if act.active_model.is_empty() {
                                        &snap.settings.active_model_id
                                    } else {
                                        &act.active_model
                                    };
                                    let live_model_label =
                                        resolve_model_display_name(&snap, raw_mid);
                                    if !live_model_label.is_empty() {
                                        badge(ui, &live_model_label, p.muted, p.bg_card);
                                    }
                                    if act.step > 0 {
                                        let turn_meta = if act.completed_tools.is_empty() {
                                            format!("Turn {}", act.step)
                                        } else {
                                            format!(
                                                "Turn {} · {} steps",
                                                act.step,
                                                act.completed_tools.len()
                                            )
                                        };
                                        ui.label(
                                            egui::RichText::new(turn_meta)
                                                .small()
                                                .color(p.muted),
                                        );
                                    }
                                    if let Some(ref el) = live_elapsed {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    egui::RichText::new(el)
                                                        .small()
                                                        .monospace()
                                                        .color(p.muted),
                                                );
                                            },
                                        );
                                    }
                                });
                                ui.add_space(4.0);

                                let (live_clean_content, live_leaked_th) =
                                    harness_providers::extract_think_tags_streaming(&act.partial_content);
                                let live_combined_th = match (
                                    act.partial_thinking.trim().is_empty(),
                                    live_leaked_th.as_deref(),
                                ) {
                                    (false, Some(b)) if !b.trim().is_empty() => {
                                        format!("{}\n\n{}", act.partial_thinking.trim(), b.trim())
                                    }
                                    (false, _) => act.partial_thinking.clone(),
                                    (true, Some(b)) => b.trim().to_string(),
                                    (true, None) => String::new(),
                                };
                                let has_th = !live_combined_th.trim().is_empty();
                                let has_tools = !act.completed_tools.is_empty();
                                let has_content = !live_clean_content.trim().is_empty();

                                if !has_content {
                                    let stage_caption = act
                                        .detail
                                        .rsplit_once('—')
                                        .or_else(|| act.detail.rsplit_once('·'))
                                        .map(|(_, tail)| tail.trim().trim_end_matches('.'))
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or(match act.phase.as_str() {
                                            "orchestrator_planner" => {
                                                "Inspecting workspace & drafting plan"
                                            }
                                            "orchestrator_executor" => {
                                                "Executing approved steps in workspace"
                                            }
                                            "summarizing" => "Synthesizing response",
                                            _ => "Processing context & generating",
                                        });
                                    Frame::new()
                                        .fill(p.bg_card)
                                        .stroke(Stroke::new(1.0_f32, p.border))
                                        .corner_radius(CornerRadius::same(10))
                                        .inner_margin(Margin::symmetric(12, 9))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal_wrapped(|ui| {
                                                ui.spacing_mut().item_spacing.x = 6.0;
                                                if act.phase.starts_with("orchestrator_") {
                                                    let in_exec =
                                                        act.phase == "orchestrator_executor";
                                                    badge(
                                                        ui,
                                                        if in_exec {
                                                            "✓ 1. Planner"
                                                        } else {
                                                            "● 1. Planner"
                                                        },
                                                        if in_exec { p.green } else { p.accent_hot },
                                                        p.bg_elev,
                                                    );
                                                    inline_icon(ui, Icon::ArrowRight, 12.0, p.muted);
                                                    badge(
                                                        ui,
                                                        if in_exec {
                                                            "● 2. Executor"
                                                        } else {
                                                            "○ 2. Executor"
                                                        },
                                                        if in_exec { p.accent_hot } else { p.muted },
                                                        p.bg_elev,
                                                    );
                                                } else {
                                                    let phase_tag = match act.phase.as_str() {
                                                        "summarizing" => "SUMMARIZING",
                                                        "thinking" => "WORKING",
                                                        "" | "idle" => "STARTING",
                                                        other => other,
                                                    };
                                                    badge(
                                                        ui,
                                                        phase_tag,
                                                        p.accent_hot,
                                                        p.bg_elev,
                                                    );
                                                }
                                                ui.label(
                                                    egui::RichText::new(stage_caption)
                                                        .small()
                                                        .color(p.text),
                                                );
                                                draw_working_dots(ui, p);
                                            });
                                            ui.add_space(6.0);
                                            paint_live_shimmer_bar(ui, p);
                                        });
                                    ui.add_space(6.0);
                                }

                                if has_th || has_tools {
                                    let live_scope = format!("live_{}", sess.id);
                                    if let Some(open_rel) = render_activity_and_thought_trace(
                                        ui,
                                        p,
                                        &live_scope,
                                        None,
                                        true,
                                        act.step,
                                        act.max_steps,
                                        &live_combined_th,
                                        &act.completed_tools,
                                    ) {
                                        backend.load_workspace_file(open_rel);
                                    }
                                    ui.add_space(6.0);
                                }

                                if !act.live_tool_name.trim().is_empty()
                                    || !act.live_tool_output.trim().is_empty()
                                {
                                    Frame::new()
                                        .fill(p.bg_sidebar)
                                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                                        .corner_radius(CornerRadius::same(8))
                                        .inner_margin(Margin::symmetric(10, 7))
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            ui.horizontal(|ui| {
                                                badge(ui, "LIVE SHELL", p.accent_hot, p.bg_elev);
                                                if !act.live_tool_name.trim().is_empty() {
                                                    ui.add(
                                                        egui::Label::new(
                                                            egui::RichText::new(&act.live_tool_name)
                                                                .small()
                                                                .monospace()
                                                                .color(p.text),
                                                        )
                                                        .truncate(),
                                                    );
                                                }
                                            });
                                            if !act.live_tool_output.trim().is_empty() {
                                                ui.add_space(4.0);
                                                egui::ScrollArea::vertical()
                                                    .id_salt(("live_shell_scroll", &sess.id))
                                                    .max_height(150.0)
                                                    .animated(false)
                                                    .stick_to_bottom(true)
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(
                                                                    &act.live_tool_output,
                                                                )
                                                                .size(
                                                                    (p.base_font_size - 1.5)
                                                                        .max(10.5),
                                                                )
                                                                .monospace()
                                                                .color(p.muted),
                                                            )
                                                            .wrap()
                                                            .selectable(true),
                                                        );
                                                    });
                                            }
                                        });
                                    ui.add_space(6.0);
                                }

                                if has_content {
                                    ui.push_id(("live_md", &sess.id), |ui| {
                                        render_markdown(
                                            ui,
                                            p,
                                            &live_clean_content,
                                            snap.settings.ui.wrap_code_blocks,
                                            None,
                                        );
                                    });
                                }
                            });
                        ui.add_space(10.0);
                    }
                    if force_scroll_frames {
                        ui.scroll_to_cursor(Some(egui::Align::BOTTOM));
                    }
                });
            });
        let max_y = (scroll_out.content_size.y - scroll_out.inner_rect.height()).max(0.0);
        let cur_y = scroll_out.state.offset.y.clamp(0.0, max_y);
        let dist_bottom = (max_y - cur_y).max(0.0);
        let hovered_scroll_up = ctx
            .pointer_hover_pos()
            .is_some_and(|pos| scroll_out.inner_rect.contains(pos))
            && ctx.input(|i| i.raw_scroll_delta.y > 1.0);
        let dragged_up = (cur_y + 6.0 < prev_off_y) && (max_y >= prev_max_y - 1.0);
        if !force_scroll_frames && max_y > 24.0 {
            if hovered_scroll_up || dragged_up {
                state.chat_auto_follow = false;
            } else if dist_bottom <= 14.0 {
                state.chat_auto_follow = true;
            }
        }
        ui.data_mut(|d| {
            d.insert_temp(prev_scroll_id, (cur_y, max_y));
        });
        if !state.chat_auto_follow && max_y > 40.0 {
            let pill_pos = scroll_out.inner_rect.right_bottom() + egui::vec2(-18.0, -12.0);
            egui::Area::new(ui.make_persistent_id(("chat_latest_pill", &sess.id)))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::RIGHT_BOTTOM)
                .fixed_pos(pill_pos)
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.accent))
                        .corner_radius(CornerRadius::same(16))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 3],
                            blur: 10,
                            spread: 0,
                            color: Color32::from_black_alpha(if p.is_light { 24 } else { 72 }),
                        })
                        .inner_margin(Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            if ghost_button_with_icon(
                                ui,
                                p,
                                egui::RichText::new("Latest")
                                    .small()
                                    .strong()
                                    .color(p.accent_hot),
                                Icon::ArrowDown,
                                p.accent_hot,
                                false,
                            )
                            .on_hover_text("Jump to latest messages and resume auto-scroll")
                            .clicked()
                            {
                                state.chat_auto_follow = true;
                                state.chat_scroll_to_bottom_frames = 4;
                            }
                        });
                });
        }
        if mark_plan_approved {
            state.approve_active_plan_optimistically(&sess.id);
            ctx.request_repaint();
        }
    }

    if let Some(prompt) = hero_clicked_prompt {
        let files = std::mem::take(&mut state.attached_files);
        let media = std::mem::take(&mut state.attached_media);
        state.prompt_text.clear();
        dispatch_chat_prompt(
            ctx,
            state,
            backend,
            &sess.id,
            sess.mode,
            &snap.settings.active_model_id,
            &snap.settings.compare_model_b_id,
            prompt,
            files,
            media,
        );
    }
}

fn with_centered_column<R>(
    ui: &mut egui::Ui,
    panel_w: f32,
    col_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let pad = ((panel_w - col_w) * 0.5).max(16.0);
    ui.horizontal(|ui| {
        ui.add_space(pad);
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            add_contents,
        )
        .inner
    })
    .inner
}

fn summarize_checkpoints(sess: &harness_store::Session) -> (usize, usize, usize) {
    let mut paths = BTreeSet::new();
    let mut added = 0usize;
    let mut removed = 0usize;
    for cp in &sess.checkpoints {
        for f in &cp.files {
            paths.insert(f.rel_path.clone());
            for line in f.diff.lines() {
                if line.starts_with('+') && !line.starts_with("+++") {
                    added += 1;
                } else if line.starts_with('-') && !line.starts_with("---") {
                    removed += 1;
                }
            }
        }
    }
    (paths.len(), added, removed)
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn dispatch_chat_prompt(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    session_id: &str,
    mode: AgentMode,
    active_model_id: &str,
    compare_model_b_id: &str,
    prompt_text: String,
    files: Vec<String>,
    media: Vec<harness_store::MediaAttachment>,
) {
    let send_msg = if prompt_text.trim().is_empty() {
        "Analyze the attached files/images cleanly.".to_string()
    } else {
        prompt_text.trim().to_string()
    };
    if let Some(ref mut snap_arc) = state.snap {
        let snap_mut = Arc::make_mut(snap_arc);
        if let Some(ref mut active_sess) = snap_mut.active_session {
            if active_sess.id == session_id {
                if active_sess.messages.is_empty() && !send_msg.is_empty() {
                    active_sess.title = send_msg.chars().take(42).collect();
                }
                active_sess.messages.push(harness_store::ChatMessage {
                    id: uuid::Uuid::new_v4().to_string(),
                    role: "user".into(),
                    content: send_msg.clone(),
                    thinking: None,
                    model_id: None,
                    latency_ms: None,
                    prompt_tokens: None,
                    completion_tokens: None,
                    tool_calls: Vec::new(),
                    compare_partner: None,
                    checkpoint_id: None,
                    plan_artifact: None,
                    orchestrator_phases: Vec::new(),
                    attached_files: files.clone(),
                    attachments: media.clone(),
                    artifact_id: None,
                    fallback_from_model_id: None,
                    fallback_reason: None,
                    created_at: chrono::Utc::now(),
                });
            }
        }
        let max_steps = snap_mut
            .settings
            .orchestrator
            .max_autonomous_steps
            .clamp(2, 64);
        let sent_name = resolve_model_display_name(snap_mut, active_model_id);
        snap_mut.live_activity = harness_store::LiveActivityStatus {
            active: true,
            session_id: Some(session_id.to_string()),
            phase: "thinking".into(),
            detail: format!("Sending to {sent_name}..."),
            step: 1,
            max_steps,
            active_model: active_model_id.to_string(),
            ..Default::default()
        };
    }
    state.last_turn_error = None;
    state.is_generating = true;
    state.chat_auto_follow = true;
    state.chat_scroll_to_bottom_frames = 3;
    state.prompt_history_idx = None;
    state.prompt_history_stashed.clear();
    ctx.request_repaint();
    backend.send_prompt(
        session_id.to_string(),
        send_msg,
        mode,
        active_model_id.to_string(),
        if mode == AgentMode::Compare {
            Some(compare_model_b_id.to_string())
        } else {
            None
        },
        files,
        media,
    );
}

pub fn format_session_markdown(sess: &harness_store::Session) -> String {
    let mut out = format!("# {}\n\nWorkspace: `{}`\n\n", sess.title, sess.workspace_path);
    for m in &sess.messages {
        let who = if m.role == "user" { "User" } else { "Cinder" };
        out.push_str(&format!("## {who}\n\n{}\n\n", m.content));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::CinderPalette;

    #[test]
    fn formats_worked_header_and_activity_group_summary() {
        let mk = |name: &str| harness_store::ToolCallRecord {
            id: "1".into(),
            name: name.into(),
            arguments_json: "{}".into(),
            status: "completed".into(),
            output: String::new(),
            diff: None,
            file_path: None,
            risk_tier: None,
            subagent_summary: None,
            subagent_model: None,
        };
        assert_eq!(fmt_worked_header(Some(840), false, 0, 0, &[]), "Thought for 840ms");
        assert_eq!(
            fmt_worked_header(Some(1_800), false, 0, 0, &[mk("read_file"), mk("read_file"), mk("read_file"), mk("read_file")]),
            "Thought for 1.8s · 4 workspace reads"
        );
        assert_eq!(
            fmt_worked_header(Some(480_000), false, 0, 0, &[mk("run_command")]),
            "Thought for 8m · Ran commands"
        );
        assert_eq!(
            fmt_worked_header(Some(135_000), false, 0, 0, &[]),
            "Thought for 2m 15s"
        );
        assert_eq!(
            fmt_worked_header(None, true, 2, 18, &[]),
            "Working · Turn 2"
        );

        let summary = summarize_tool_activity_group(&[
            mk("read_file"),
            mk("run_command"),
            mk("edit_file"),
        ]);
        assert_eq!(summary, "Explored files, ran commands, edited files");
    }

    #[test]
    fn formats_antigravity_tool_steps_and_parses_thought_steps() {
        let p = CinderPalette::from_ui(&harness_store::UiCustomization::default());
        let read_rec = harness_store::ToolCallRecord {
            id: "1".into(),
            name: "read_file".into(),
            arguments_json: serde_json::json!({
                "path": "crates/harness-core/src/lib.rs",
                "start_line": 1400,
                "end_line": 1740
            })
            .to_string(),
            status: "completed".into(),
            output: String::new(),
            diff: None,
            file_path: Some("crates/harness-core/src/lib.rs".into()),
            risk_tier: None,
            subagent_summary: None,
            subagent_model: None,
        };
        let step = format_antigravity_tool_step(&read_rec, &p);
        assert_eq!(step.verb, "Analyzed");
        assert_eq!(step.badge_label, Some("R"));
        assert_eq!(step.subject, "lib.rs");
        assert_eq!(step.suffix, "#L1400-1740");

        let cmd_rec = harness_store::ToolCallRecord {
            id: "2".into(),
            name: "run_command".into(),
            arguments_json: serde_json::json!({ "command": "cargo clippy audit" }).to_string(),
            status: "error".into(),
            output: "Exit code: 1\nSTDERR:\nerror".into(),
            diff: None,
            file_path: None,
            risk_tier: None,
            subagent_summary: None,
            subagent_model: None,
        };
        let cmd_step = format_antigravity_tool_step(&cmd_rec, &p);
        assert_eq!(cmd_step.verb, "Ran");
        assert_eq!(cmd_step.subject, "cargo clippy audit");
        assert_eq!(cmd_step.suffix, "· Exited with code 1");

        let res_rec = harness_store::ToolCallRecord {
            id: "3".into(),
            name: "delegate_research".into(),
            arguments_json: serde_json::json!({ "task": "Look up Langlands" }).to_string(),
            status: "completed".into(),
            output: "[Research Sub-Agent · gemini-3.5-flash]\nSummary".into(),
            diff: None,
            file_path: None,
            risk_tier: None,
            subagent_summary: None,
            subagent_model: Some("gemini-3.5-flash".into()),
        };
        let res_step = format_antigravity_tool_step(&res_rec, &p);
        assert_eq!(res_step.verb, "Delegated");
        assert_eq!(res_step.subject, "Research Sub-Agent → gemini-3.5-flash");

        let web_rec = harness_store::ToolCallRecord {
            id: "4".into(),
            name: "web_search".into(),
            arguments_json: serde_json::json!({ "query": "Langlands program wikipedia" }).to_string(),
            status: "completed".into(),
            output: "[Live Web Search]".into(),
            diff: None,
            file_path: None,
            risk_tier: None,
            subagent_summary: None,
            subagent_model: None,
        };
        let web_step = format_antigravity_tool_step(&web_rec, &p);
        assert_eq!(web_step.verb, "Searched web");
        assert_eq!(web_step.badge_label, Some("WEB"));
        assert_eq!(web_step.subject, "\"Langlands program wikipedia\"");

        let parsed = parse_thought_trace_steps(
            "[Step 1 · search for '*.ico']\nSearching for the embedded icon.\n\n[Step 2 · analyze lib.rs]\nInspecting window icon loader.",
        );
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].0, "Step 1 · search for '*.ico'");
        assert_eq!(parsed[0].1, "Searching for the embedded icon.");
        assert_eq!(parsed[1].0, "Step 2 · analyze lib.rs");

        assert_eq!(window_trace_slice(4, 3, false), (0, 0));
        assert_eq!(window_trace_slice(10, 3, false), (7, 7));
        assert_eq!(window_trace_slice(10, 3, true), (0, 0));

        assert_eq!(
            composer_return_key_shortcut(),
            egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)
        );

        // Failed write_file without a path must render "Failed write" and omit rel_path_to_open
        let failed_tc = harness_store::ToolCallRecord {
            id: "tc_fail".into(),
            name: "write_file".into(),
            arguments_json: r#"{"raw":"truncated"}"#.into(),
            status: "error".into(),
            output: "Tool error (write_file): truncated".into(),
            diff: None,
            file_path: None,
            risk_tier: None,
            subagent_summary: None,
            subagent_model: None,
        };
        let p = CinderPalette::from_ui(&harness_store::UiCustomization::default());
        let fmt_fail = format_antigravity_tool_step(&failed_tc, &p);
        assert_eq!(fmt_fail.verb, "Failed write");
        assert!(fmt_fail.is_error);
        assert!(fmt_fail.rel_path_to_open.is_none());
    }

    #[test]
    fn shift_enter_is_not_stolen_by_bare_enter_guard() {
        let raw = egui::RawInput {
            modifiers: egui::Modifiers::SHIFT,
            events: vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            }],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut bare_enter = false;
        let mut shift_enter_remaining = false;
        let _ = ctx.run(raw, |ctx| {
            bare_enter = ctx.input_mut(|i| {
                if !i.modifiers.any() {
                    i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                } else {
                    false
                }
            });
            shift_enter_remaining = ctx.input_mut(|i| {
                i.consume_shortcut(&composer_return_key_shortcut())
            });
        });
        assert!(!bare_enter, "Shift+Enter must not trigger bare-Enter submit");
        assert!(
            shift_enter_remaining,
            "Shift+Enter must remain available for TextEdit newline insertion"
        );
    }
}

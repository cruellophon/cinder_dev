use super::trace::render_activity_and_thought_trace;
use super::{fmt_compact_latency, fmt_thousands, summarize_tool_activity_group};
use crate::app_state::{
    decode_base64_simple, fmt_rel_age, resolve_model_display_name, AgentSubTab, GuiState,
    PromptModal, StageTab,
};
use crate::backend::{BackendHandle, UiSnapshot};
use crate::markdown::{build_user_inline_job, render_markdown, render_user_inline_text};
use crate::theme::{
    badge, copy_to_clipboard, draw_cinder_flame, draw_cinder_orb_animated, ghost_button,
    is_copied_recently, mark_copied_feedback, primary_button, secondary_button, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_store::{PlanStatus, Session};
use std::sync::Arc;

#[allow(clippy::too_many_arguments)]
pub(super) fn render_chat_message_list(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    sess: &Session,
    col_w: f32,
    busy: bool,
    p: &CinderPalette,
    mark_plan_approved: &mut bool,
) {
    let msg_count = sess.messages.len();
    let find_q_lower = state.chat_find_query.trim().to_ascii_lowercase();
    let active_find_id: Option<String> = if find_q_lower.is_empty() {
        None
    } else {
        let matches: Vec<&str> = sess
            .messages
            .iter()
            .filter(|m| {
                m.content.to_ascii_lowercase().contains(&find_q_lower)
                    || m.thinking
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&find_q_lower))
            })
            .map(|m| m.id.as_str())
            .collect();
        if matches.is_empty() {
            None
        } else {
            let idx = state.chat_find_match_idx.min(matches.len() - 1);
            Some(matches[idx].to_string())
        }
    };

    for (msg_idx, msg) in sess.messages.iter().enumerate() {
        ui.push_id(&msg.id, |ui| {
            let plan_sig = msg.plan_artifact.as_ref().map(|pa| match pa.status {
                PlanStatus::AwaitingReview => 0u8,
                PlanStatus::Approved => 1u8,
                PlanStatus::Executed => 2u8,
                PlanStatus::ChangesRequested => 3u8,
            });
            let h_id = ui.make_persistent_id((
                "chat_msg_h",
                &msg.id,
                col_w.round() as i32,
                (p.base_font_size * 10.0).round() as i32,
                msg.content.len(),
                msg.tool_calls.len(),
                plan_sig,
            ));
            let is_last_msg = msg_idx + 1 == msg_count;
            let force_visible_find = active_find_id.as_deref() == Some(msg.id.as_str())
                || state.chat_find_scroll_to_msg.as_deref() == Some(msg.id.as_str());
            if !is_last_msg && !force_visible_find {
                if let Some(cached_h) = ui.data(|d| d.get_temp::<f32>(h_id)) {
                    let cur_y = ui.cursor().top();
                    let clip = ui.clip_rect();
                    if cur_y + cached_h < clip.top() - 450.0
                        || cur_y > clip.bottom() + 450.0
                    {
                        ui.allocate_space(egui::vec2(col_w, cached_h));
                        ui.add_space(10.0);
                        return;
                    }
                }
            }

            let is_user = msg.role == "user";
            let turn_user_idx = if is_user {
                Some(msg_idx)
            } else {
                sess.messages[..=msg_idx]
                    .iter()
                    .rposition(|m| m.role == "user")
            };
            let has_checkpoints_after = turn_user_idx
                .map(|u_idx| {
                    sess.messages[u_idx..]
                        .iter()
                        .any(|m| m.checkpoint_id.is_some())
                })
                .unwrap_or(false);

            let find_match = !find_q_lower.is_empty()
                && (msg.content.to_ascii_lowercase().contains(&find_q_lower)
                    || msg
                        .thinking
                        .as_deref()
                        .is_some_and(|t| t.to_ascii_lowercase().contains(&find_q_lower)));
            let is_active_find = active_find_id.as_deref() == Some(msg.id.as_str());

            let find_stroke = if is_active_find {
                Stroke::new(1.5_f32, p.accent_hot)
            } else if find_match {
                Stroke::new(1.0_f32, p.amber.gamma_multiply(0.75))
            } else {
                Stroke::NONE
            };

            let msg_frame = if is_user {
                Frame::new()
                    .fill(p.bg_card)
                    .stroke(find_stroke)
                    .corner_radius(CornerRadius::same(16))
                    .inner_margin(Margin::symmetric(16, 10))
            } else {
                Frame::new()
                    .fill(if is_active_find {
                        Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 14)
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(find_stroke)
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::symmetric(4, 4))
            };

            let (align_pad, inner_target_w, margin_x) = if is_user {
                let max_w = (col_w * 0.85).max(240.0);
                let inline_job = build_user_inline_job(
                    p,
                    &msg.content,
                    (max_w - 32.0).max(120.0),
                );
                let text_galley = ui.fonts(|f| f.layout_job(inline_job));
                let min_bubble = if msg.attachments.is_empty() {
                    160.0_f32
                } else {
                    260.0_f32
                };
                let bubble_w = (text_galley.size().x + 36.0)
                    .clamp(min_bubble.min(max_w), max_w);
                ((col_w - bubble_w).max(0.0), bubble_w, 32.0_f32)
            } else {
                (0.0_f32, col_w, 4.0_f32)
            };

            let frame_resp = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if align_pad > 0.0 {
                        ui.add_space(align_pad);
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(inner_target_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            msg_frame.show(ui, |ui| {
                                ui.set_width((inner_target_w - margin_x).max(120.0));

                if !is_user {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (orb_rect, _) = ui.allocate_exact_size(
                            egui::vec2(16.0, 16.0),
                            egui::Sense::hover(),
                        );
                        let is_latest_busy =
                            busy && msg_idx + 1 == sess.messages.len();
                        if is_latest_busy {
                            draw_cinder_orb_animated(
                                ui,
                                orb_rect.center(),
                                7.0,
                                p,
                            );
                        } else {
                            draw_cinder_flame(
                                ui.painter(),
                                orb_rect.center(),
                                7.0,
                                p,
                            );
                        }
                        ui.label(
                            egui::RichText::new("Cinder")
                                .small()
                                .strong()
                                .color(p.text),
                        );
                        if let Some(ref mid) = msg.model_id {
                            let mlabel = resolve_model_display_name(snap, mid);
                            if !mlabel.is_empty() {
                                ui.label(
                                    egui::RichText::new("·").small().color(p.muted),
                                );
                                ui.label(
                                    egui::RichText::new(mlabel)
                                        .small()
                                        .color(p.muted),
                                )
                                .on_hover_text(mid.as_str());
                            }
                        }
                        if snap.settings.ui.show_token_metrics {
                            let mut right_parts = Vec::new();
                            if let Some(ms) = msg.latency_ms {
                                right_parts.push(fmt_compact_latency(ms));
                            }
                            if let (Some(pt), Some(ct)) =
                                (msg.prompt_tokens, msg.completion_tokens)
                            {
                                right_parts.push(format!(
                                    "{} tok",
                                    fmt_thousands(pt + ct)
                                ));
                            }
                            if !right_parts.is_empty() {
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(
                                                right_parts.join(" · "),
                                            )
                                            .small()
                                            .color(p.muted),
                                        );
                                    },
                                );
                            }
                        }
                    });
                    ui.add_space(5.0);
                }

                // Clean leaked <think> / </think> traces out of assistant body
                let (clean_body, leaked_thought) = if is_user {
                    (msg.content.clone(), None)
                } else {
                    harness_providers::extract_think_tags(&msg.content)
                };
                let combined_thinking =
                    match (msg.thinking.as_deref(), leaked_thought.as_deref()) {
                        (Some(a), Some(b))
                            if !a.trim().is_empty() && !b.trim().is_empty() =>
                        {
                            Some(format!("{}\n\n{}", a.trim(), b.trim()))
                        }
                        (Some(a), _) if !a.trim().is_empty() => {
                            Some(a.trim().to_string())
                        }
                        (_, Some(b)) if !b.trim().is_empty() => {
                            Some(b.trim().to_string())
                        }
                        _ => None,
                    };

                // Activity & Thought Trace (hierarchical Antigravity trace view)
                let has_thought = combined_thinking
                    .as_ref()
                    .map(|t| !t.trim().is_empty())
                    .unwrap_or(false);
                let has_tools = !msg.tool_calls.is_empty();
                if has_thought || has_tools {
                    if let Some(open_rel) = render_activity_and_thought_trace(
                        ui,
                        p,
                        &msg.id,
                        msg.latency_ms,
                        false,
                        0,
                        0,
                        combined_thinking.as_deref().unwrap_or(""),
                        &msg.tool_calls,
                    ) {
                        backend.load_workspace_file(open_rel);
                    }
                    ui.add_space(6.0);
                }

                // Attached image thumbnails & file badges
                if !msg.attached_files.is_empty() || !msg.attachments.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for f in &msg.attached_files {
                            badge(ui, f, p.text, p.bg_elev);
                        }
                        for att in &msg.attachments {
                            if let Some(ref b64) = att.data_base64 {
                                if let Some(bytes) = decode_base64_simple(b64) {
                                    let cache_key = format!("att_{}", att.id);
                                    if let Some(tex) = state.get_or_load_texture(
                                        ctx,
                                        &cache_key,
                                        &bytes,
                                    ) {
                                        let thumb = egui::Image::new(&tex)
                                            .max_size(egui::vec2(140.0, 96.0))
                                            .corner_radius(CornerRadius::same(7))
                                            .sense(egui::Sense::click());
                                        if ui
                                            .add(thumb)
                                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                                            .on_hover_text("Click to zoom")
                                            .clicked()
                                        {
                                            state.prompt_modal =
                                                PromptModal::LightboxImage {
                                                    title: att.name.clone(),
                                                    cache_key,
                                                };
                                        }
                                    }
                                }
                            } else {
                                badge(ui, &att.name, p.text, p.bg_elev);
                            }
                        }
                    });
                }

                // Orchestrator phases compact summary if present
                if !msg.orchestrator_phases.is_empty() {
                    let trace: Vec<String> = msg
                        .orchestrator_phases
                        .iter()
                        .map(|ph| {
                            if ph.model_id.trim().is_empty()
                                || ph.model_id == ph.phase
                            {
                                ph.phase.clone()
                            } else {
                                format!("{} ({})", ph.phase, ph.model_id)
                            }
                        })
                        .collect();
                    ui.label(
                        egui::RichText::new(trace.join(" → "))
                            .small()
                            .color(p.muted),
                    );
                }

                // Main Body
                let display_body = if !is_user
                    && clean_body.trim().is_empty()
                    && !msg.tool_calls.is_empty()
                {
                    format!(
                        "Completed {} step(s) ({}).",
                        msg.tool_calls.len(),
                        summarize_tool_activity_group(&msg.tool_calls)
                    )
                } else {
                    clean_body
                };
                if !display_body.trim().is_empty() {
                    if is_user {
                        render_user_inline_text(
                            ui,
                            p,
                            &display_body,
                            (inner_target_w - margin_x).max(120.0),
                        );
                    } else {
                        render_markdown(
                            ui,
                            p,
                            &display_body,
                            snap.settings.ui.wrap_code_blocks,
                            Some(&display_body),
                        );
                    }
                }

                // Compare partner response if present
                if let Some(ref cp) = msg.compare_partner {
                    ui.add_space(6.0);
                    p.subcard_frame().show(ui, |ui| {
                        let cp_label =
                            resolve_model_display_name(snap, &cp.model_id);
                        ui.horizontal(|ui| {
                            badge(
                                ui,
                                &format!("Compare: {cp_label}"),
                                p.purple,
                                p.bg_card,
                            );
                            ui.label(
                                egui::RichText::new(format!(
                                    "{}ms · {} tok",
                                    cp.latency_ms, cp.total_tokens
                                ))
                                .small()
                                .color(p.muted),
                            );
                        });
                        render_markdown(
                            ui,
                            p,
                            &cp.content,
                            snap.settings.ui.wrap_code_blocks,
                            Some(&cp.content),
                        );
                    });
                }

                // Plan card actions if attached
                if let Some(ref plan) = msg.plan_artifact {
                    ui.add_space(6.0);
                    p.subcard_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&plan.title).strong());
                            let pcol = match plan.status {
                                PlanStatus::Approved | PlanStatus::Executed => {
                                    p.green
                                }
                                PlanStatus::AwaitingReview => p.amber,
                                PlanStatus::ChangesRequested => p.red,
                            };
                            badge(
                                ui,
                                &format!("{:?}", plan.status),
                                pcol,
                                p.bg_card,
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(
                                        ui,
                                        p,
                                        "Open in Artifacts",
                                    )
                                    .clicked()
                                    {
                                        state.open_stage_tab(StageTab::Artifacts);
                                    }
                                },
                            );
                        });
                        if plan.status == PlanStatus::AwaitingReview {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if primary_button(
                                    ui,
                                    p,
                                    "Approve & Execute Plan",
                                )
                                .clicked()
                                {
                                    state.is_generating = true;
                                    *mark_plan_approved = true;
                                    backend.plan_action(
                                        sess.id.clone(),
                                        "execute".into(),
                                        None,
                                        None,
                                    );
                                }
                                if secondary_button(ui, p, "Edit Plan").clicked() {
                                    state.prompt_modal = PromptModal::EditPlan {
                                        markdown: plan.markdown.clone(),
                                    };
                                }
                                if secondary_button(ui, p, "Request Changes")
                                    .clicked()
                                {
                                    state.prompt_modal =
                                        PromptModal::RequestPlanChanges {
                                            feedback: String::new(),
                                        };
                                }
                            });
                        }
                    });
                }

                // Persistent non-hover assistant status badges only (keeps message height constant on hover)
                let has_mem_undo = !is_user
                    && msg.tool_calls.iter().any(|tc| {
                        tc.name == "memory_manage"
                            && tc.status == "completed"
                            && tc
                                .file_path
                                .as_deref()
                                .is_some_and(|fp| fp.starts_with("memory:"))
                    });
                let has_mem_proposal = !is_user
                    && msg.tool_calls.iter().any(|tc| {
                        tc.name == "memory_manage"
                            && tc.status == "completed"
                            && tc
                                .file_path
                                .as_deref()
                                .is_some_and(|fp| fp.starts_with("memory_proposal:"))
                    });
                let has_recall_citations = !is_user
                    && msg.tool_calls.iter().any(|tc| {
                        tc.name == "search_past_sessions"
                            && tc.status == "completed"
                            && tc
                                .file_path
                                .as_deref()
                                .is_some_and(|fp| fp.starts_with("recall_sessions:"))
                    });
                if !is_user
                    && (has_mem_undo
                        || has_mem_proposal
                        || has_recall_citations
                        || msg.fallback_from_model_id.is_some())
                {
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        for tc in &msg.tool_calls {
                            if tc.name == "memory_manage" && tc.status == "completed" {
                                if let Some(rev_id) = tc
                                    .file_path
                                    .as_deref()
                                    .and_then(|fp| fp.strip_prefix("memory:"))
                                {
                                    let is_undone = snap
                                        .memory
                                        .recent_revisions
                                        .iter()
                                        .find(|r| r.id == rev_id)
                                        .map(|r| r.undone)
                                        .unwrap_or(false);
                                    if is_undone {
                                        badge(ui, "Memory undone", p.muted, p.bg_elev);
                                    } else if ghost_button(
                                        ui,
                                        p,
                                        egui::RichText::new("Saved to memory · Undo")
                                            .small()
                                            .color(p.accent_hot),
                                    )
                                    .on_hover_text("Revert this automatic persistent memory update")
                                    .clicked()
                                    {
                                        backend.undo_memory_revision(rev_id.to_string());
                                    }
                                } else if let Some(prop_id) = tc
                                    .file_path
                                    .as_deref()
                                    .and_then(|fp| fp.strip_prefix("memory_proposal:"))
                                {
                                    let still_pending = snap
                                        .memory
                                        .pending_proposals
                                        .iter()
                                        .any(|pr| pr.id == prop_id);
                                    if still_pending {
                                        if ghost_button(
                                            ui,
                                            p,
                                            egui::RichText::new("Memory proposal · Review")
                                                .small()
                                                .color(p.amber),
                                        )
                                        .on_hover_text("Open Settings → Memory Review Inbox to approve or edit")
                                        .clicked()
                                        {
                                            state.open_agent_settings(AgentSubTab::Memory);
                                        }
                                    } else {
                                        badge(ui, "Memory proposal resolved", p.muted, p.bg_elev);
                                    }
                                }
                            } else if tc.name == "search_past_sessions"
                                && tc.status == "completed"
                            {
                                if let Some(raw_json) = tc
                                    .file_path
                                    .as_deref()
                                    .and_then(|fp| fp.strip_prefix("recall_sessions:"))
                                {
                                    if let Ok(items) =
                                        serde_json::from_str::<Vec<serde_json::Value>>(raw_json)
                                    {
                                        let mut seen_ids = std::collections::HashSet::new();
                                        let mut rendered = 0usize;
                                        for item in items {
                                            let Some(sid) = item["session_id"].as_str() else {
                                                continue;
                                            };
                                            let title = item["title"].as_str().unwrap_or("Past chat");
                                            if !seen_ids.insert(sid.to_string()) {
                                                continue;
                                            }
                                            if ghost_button(
                                                ui,
                                                p,
                                                egui::RichText::new(format!("from: {title}"))
                                                    .small()
                                                    .color(p.accent),
                                            )
                                            .on_hover_text("Jump to cited past session")
                                            .clicked()
                                            {
                                                backend.select_session(sid.to_string());
                                            }
                                            rendered += 1;
                                            if rendered >= 4 {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(ref orig_mid) = msg.fallback_from_model_id {
                            let orig_lbl =
                                resolve_model_display_name(snap, orig_mid);
                            let actual_lbl = msg
                                .model_id
                                .as_deref()
                                .map(|m| resolve_model_display_name(snap, m))
                                .unwrap_or_else(|| "fallback".into());
                            let reason_str = msg
                                .fallback_reason
                                .as_deref()
                                .unwrap_or("Turn-scoped model fallback");
                            let badge_txt = if reason_str.starts_with("Auto-outsourced") {
                                format!("Outsourced → {actual_lbl}")
                            } else if reason_str.starts_with("Escalated") {
                                format!("Escalated → {actual_lbl}")
                            } else {
                                format!("Fallback: {orig_lbl} → {actual_lbl}")
                            };
                            ui.scope(|ui| {
                                badge(
                                    ui,
                                    &badge_txt,
                                    p.amber,
                                    p.bg_card,
                                );
                            })
                            .response
                            .on_hover_text(reason_str);
                            if !busy {
                                if let Some(u_idx) = turn_user_idx {
                                    if ghost_button(
                                        ui,
                                        p,
                                        egui::RichText::new(format!(
                                            "Retry with {orig_lbl}"
                                        ))
                                        .small()
                                        .color(p.amber),
                                    )
                                    .on_hover_text(format!(
                                        "Rewind this turn and retry on {orig_mid}"
                                    ))
                                    .clicked()
                                    {
                                        state.is_generating = true;
                                        state.turn_started_at =
                                            Some(std::time::Instant::now());
                                        backend.retry_turn_with_model(
                                            sess.id.clone(),
                                            u_idx,
                                            orig_mid.clone(),
                                        );
                                    }
                                }
                            }
                        }
                    });
                }
            })
                        },
                    )
                    .inner
                })
                .inner;

            let measured_h = frame_resp.response.rect.height();
            if measured_h > 0.0 {
                ui.data_mut(|d| d.insert_temp(h_id, measured_h));
            }

            #[cfg(test)]
            ctx.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new(("test_chat_msg_rect", msg.id.as_str())),
                    frame_resp.response.rect,
                );
            });

            // Zero-layout-shift floating hover action pill anchored to message edge
            let msg_rect = frame_resp.response.rect;
            if state.chat_find_scroll_to_msg.as_deref() == Some(msg.id.as_str()) {
                ui.scroll_to_rect(msg_rect, Some(egui::Align::Center));
                state.chat_find_scroll_to_msg = None;
            }
            let scroll_clip = ui.clip_rect();
            let copy_id = ui.make_persistent_id(("chat_msg_copy", &msg.id));
            let copied = is_copied_recently(ctx, copy_id);
            let toolbar_rect_id =
                ui.make_persistent_id(("chat_msg_toolbar_rect", &msg.id));
            let last_toolbar_rect =
                ui.data(|d| d.get_temp::<Option<egui::Rect>>(toolbar_rect_id).flatten());
            let no_overlay_open = !state.show_cmd_palette
                && !state.show_model_popover
                && !state.show_downloads_popover
                && !state.show_status_popover
                && !state.show_token_monitor
                && matches!(state.prompt_modal, PromptModal::None);
            let visible_msg = msg_rect.intersect(scroll_clip);
            let ptr_pos = ctx.pointer_hover_pos();
            let over_msg = ptr_pos
                .is_some_and(|pos| visible_msg.is_positive() && visible_msg.contains(pos));
            let over_bar = last_toolbar_rect.is_some_and(|r| {
                ptr_pos.is_some_and(|pos| r.expand(5.0).contains(pos))
            });
            let can_show_bar = no_overlay_open
                && visible_msg.is_positive()
                && msg_rect.bottom() >= scroll_clip.top() + 12.0
                && msg_rect.top() <= scroll_clip.bottom() - 12.0
                && (over_msg || over_bar || copied);

            if can_show_bar {
                let anchor_y = (msg_rect.top() + 2.0).clamp(
                    scroll_clip.top() + 4.0,
                    (scroll_clip.bottom() - 28.0).max(scroll_clip.top() + 4.0),
                );
                let (pivot, anchor_pos) = (
                    egui::Align2::RIGHT_TOP,
                    egui::pos2(msg_rect.right() - 4.0, anchor_y),
                );
                let area_resp = egui::Area::new(
                    ui.make_persistent_id(("chat_msg_action_pill", &msg.id)),
                )
                .order(egui::Order::Foreground)
                .pivot(pivot)
                .fixed_pos(anchor_pos)
                .show(ctx, |ui| {
                    ui.set_clip_rect(scroll_clip);
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                        .corner_radius(CornerRadius::same(10))
                        .shadow(egui::epaint::Shadow {
                            offset: [0, 4],
                            blur: 12,
                            spread: 0,
                            color: Color32::from_black_alpha(if p.is_light {
                                24
                            } else {
                                72
                            }),
                        })
                        .inner_margin(Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.0;
                                ui.style_mut().spacing.button_padding =
                                    egui::vec2(6.0, 2.0);
                                let copy_rt = if copied {
                                    egui::RichText::new("Copied ✓")
                                        .small()
                                        .color(p.green)
                                } else {
                                    egui::RichText::new("Copy").small()
                                };
                                if ghost_button(ui, p, copy_rt)
                                    .on_hover_text("Copy message to clipboard")
                                    .clicked()
                                {
                                    copy_to_clipboard(ctx, &msg.content);
                                    mark_copied_feedback(ctx, copy_id);
                                    state.set_toast(
                                        "Copied message to clipboard.",
                                        false,
                                    );
                                }
                                if !busy {
                                    if ghost_button(
                                        ui,
                                        p,
                                        egui::RichText::new("Fork").small(),
                                    )
                                    .on_hover_text(
                                        "Branch into a new conversation keeping messages up to here",
                                    )
                                    .clicked()
                                    {
                                        backend.fork_session_at(sess.id.clone(), msg.id.clone());
                                    }
                                    if let Some(u_idx) = turn_user_idx {
                                        if ghost_button(
                                            ui,
                                            p,
                                            egui::RichText::new("Retry").small(),
                                        )
                                        .on_hover_text(
                                            "Rewind to this prompt and regenerate",
                                        )
                                        .clicked()
                                        {
                                            state.is_generating = true;
                                            state.turn_started_at =
                                                Some(std::time::Instant::now());
                                            backend.rewind_chat(
                                                sess.id.clone(),
                                                u_idx,
                                                false,
                                                true,
                                            );
                                        }
                                        if !is_user
                                            && snap.privacy_audit.privacy_mode
                                                == harness_net::PrivacyMode::Hybrid
                                            && msg
                                                .model_id
                                                .as_deref()
                                                .is_some_and(|m| m.starts_with("local::"))
                                        {
                                            if let Some(best_cloud_id) =
                                                harness_core::select_tier_cloud_model(
                                                    &snap.cloud_catalog,
                                                    &snap.cloud_quotas,
                                                    &snap.settings.fallback_chain,
                                                    harness_core::CloudTier::Expert,
                                                )
                                            {
                                                if ghost_button(
                                                    ui,
                                                    p,
                                                    egui::RichText::new("Escalate to Cloud")
                                                        .small()
                                                        .color(p.accent),
                                                )
                                                .on_hover_text(format!(
                                                    "Rewind and run on cloud model {best_cloud_id}"
                                                ))
                                                .clicked()
                                                {
                                                    state.is_generating = true;
                                                    state.turn_started_at =
                                                        Some(std::time::Instant::now());
                                                    backend.retry_turn_with_model(
                                                        sess.id.clone(),
                                                        u_idx,
                                                        best_cloud_id,
                                                    );
                                                }
                                            }
                                        }
                                        if ghost_button(
                                            ui,
                                            p,
                                            egui::RichText::new("Rewind").small(),
                                        )
                                        .on_hover_text(
                                            "Rewind conversation here and restore prompt to composer",
                                        )
                                        .clicked()
                                        {
                                            backend.rewind_chat(
                                                sess.id.clone(),
                                                u_idx,
                                                false,
                                                false,
                                            );
                                        }
                                        if has_checkpoints_after
                                            && ghost_button(
                                                ui,
                                                p,
                                                egui::RichText::new("Revert Files")
                                                    .small()
                                                    .color(p.amber),
                                            )
                                            .on_hover_text(
                                                "Preview affected files before reverting turn edits",
                                            )
                                            .clicked()
                                        {
                                            let cp_ids: Vec<&str> = sess.messages[u_idx..]
                                                .iter()
                                                .filter_map(|m| m.checkpoint_id.as_deref())
                                                .collect();
                                            let mut affected: Vec<(String, bool)> = Vec::new();
                                            for cp in sess
                                                .checkpoints
                                                .iter()
                                                .filter(|c| cp_ids.contains(&c.id.as_str()))
                                            {
                                                for f in &cp.files {
                                                    if !affected
                                                        .iter()
                                                        .any(|(p, _)| p == &f.rel_path)
                                                    {
                                                        affected.push((
                                                            f.rel_path.clone(),
                                                            f.existed_before,
                                                        ));
                                                    }
                                                }
                                            }
                                            state.prompt_modal = PromptModal::ConfirmRevertFiles {
                                                session_id: sess.id.clone(),
                                                user_msg_idx: u_idx,
                                                affected_files: affected,
                                            };
                                        }
                                    }
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "· {}",
                                        fmt_rel_age(msg.created_at)
                                    ))
                                    .small()
                                    .color(p.muted),
                                );
                            });
                        });
                });
                ui.data_mut(|d| {
                    d.insert_temp(toolbar_rect_id, Some(area_resp.response.rect));
                });
                #[cfg(test)]
                ctx.data_mut(|d| {
                    d.insert_temp(
                        egui::Id::new(("test_chat_toolbar_rect", msg.id.as_str())),
                        Some(area_resp.response.rect),
                    );
                });
            } else {
                if last_toolbar_rect.is_some() {
                    ui.data_mut(|d| {
                        d.insert_temp::<Option<egui::Rect>>(toolbar_rect_id, None);
                    });
                }
                #[cfg(test)]
                ctx.data_mut(|d| {
                    d.insert_temp::<Option<egui::Rect>>(
                        egui::Id::new(("test_chat_toolbar_rect", msg.id.as_str())),
                        None,
                    );
                });
            }

            ui.add_space(10.0);
        });
    }
}

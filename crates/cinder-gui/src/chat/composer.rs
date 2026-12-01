use super::dispatch_chat_prompt;
use crate::app_state::{
    decode_base64_simple, fmt_bytes, mode_label, resolve_model_display_name, GuiState,
    ModelsSubTab, SelectableModel,
};
use crate::backend::BackendHandle;
use crate::icons::{draw_icon, icon_button, Icon};
use crate::theme::{
    copy_to_clipboard, ghost_button, input_frame, secondary_button, segmented_control,
    send_glow_button, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_store::AgentMode;
use std::sync::Arc;


pub(crate) fn composer_return_key_shortcut() -> egui::KeyboardShortcut {
    egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_composer(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &crate::backend::UiSnapshot,
    sess: &harness_store::Session,
    p: &CinderPalette,
) {
    let focused = state.composer_focused;
    let composer_stroke = if focused {
        Stroke::new(
            1.2_f32,
            Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 155),
        )
    } else {
        Stroke::new(1.0_f32, p.border_strong)
    };

    // Subtle ember glow halo painted behind composer when focused
    let glow_idx = ui.painter().add(egui::Shape::Noop);
    let mut mode_model_trigger_rect: Option<egui::Rect> = None;
    let models = state.selectable_models(true);
    let active_id = if sess.mode == AgentMode::Orchestrator {
        snap.settings.orchestrator.planner_model_id.clone()
    } else {
        snap.settings.active_model_id.clone()
    };

    let inner_res = Frame::new()
        .fill(p.bg_elev)
        .stroke(composer_stroke)
        .corner_radius(CornerRadius::same(16))
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(if p.is_light { 22 } else { 64 }),
        })
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            // Attached files / media chips
            if !state.attached_files.is_empty() || !state.attached_media.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    let mut remove_file_idx = None;
                    for (idx, f) in state.attached_files.iter().enumerate() {
                        if chip_remove_button(ui, p, Icon::File, f).clicked() {
                            remove_file_idx = Some(idx);
                        }
                    }
                    if let Some(idx) = remove_file_idx {
                        state.attached_files.remove(idx);
                    }

                    let mut remove_media_idx = None;
                    for idx in 0..state.attached_media.len() {
                        let (att_id, att_name, att_mime, att_b64, att_size) = {
                            let m = &state.attached_media[idx];
                            (
                                m.id.clone(),
                                m.name.clone(),
                                m.mime_type.clone(),
                                m.data_base64.clone(),
                                m.size_bytes,
                            )
                        };
                        let lbl = format!("{} ({})", att_name, fmt_bytes(att_size));
                        let tex = if att_mime.starts_with("image/") {
                            att_b64
                                .as_deref()
                                .and_then(decode_base64_simple)
                                .and_then(|bytes| {
                                    state.get_or_load_texture(ctx, &format!("att:{att_id}"), &bytes)
                                })
                        } else {
                            None
                        };
                        if let Some(tex) = tex {
                            if image_chip_remove_button(ui, p, &tex, &lbl).clicked() {
                                remove_media_idx = Some(idx);
                            }
                        } else if chip_remove_button(ui, p, Icon::FileImage, &lbl).clicked() {
                            remove_media_idx = Some(idx);
                        }
                    }
                    if let Some(idx) = remove_media_idx {
                        state.attached_media.remove(idx);
                    }
                });
                ui.add_space(4.0);
            }

            let queued_steering = backend.queued_steering(&sess.id);
            if !queued_steering.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let mut remove_idx: Option<usize> = None;
                    for (idx, note) in queued_steering.iter().enumerate() {
                        let short: String = note.chars().take(42).collect();
                        let lbl = if note.chars().count() > 42 {
                            format!("Steer: {short}…")
                        } else {
                            format!("Steer: {short}")
                        };
                        if chip_remove_button(ui, p, Icon::Flame, &lbl)
                            .on_hover_text("Queued for next agent step — click × to remove")
                            .clicked()
                        {
                            remove_idx = Some(idx);
                        }
                    }
                    if let Some(idx) = remove_idx {
                        backend.remove_steering(&sess.id, idx);
                    }
                });
                ui.add_space(4.0);
            }

            // Autocomplete: `/` Slash Skills and `@` Workspace Files (compact vertical popup, Up/Down + Tab/click)
            let trimmed_prompt = state.prompt_text.trim_start();
            if trimmed_prompt.starts_with('/') && !trimmed_prompt.contains(' ') {
                let needle = trimmed_prompt[1..].to_ascii_lowercase();
                let matches: Vec<_> = snap
                    .skills
                    .iter()
                    .filter(|s| s.slug.to_ascii_lowercase().contains(&needle))
                    .take(8)
                    .collect();
                if !matches.is_empty() {
                    if state.autocomplete_idx >= matches.len() {
                        state.autocomplete_idx = 0;
                    }
                    let (up_p, dn_p, tab_p) = if state.composer_focused {
                        ctx.input_mut(|i| {
                            (
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                            )
                        })
                    } else {
                        (false, false, false)
                    };
                    if dn_p {
                        state.autocomplete_idx = (state.autocomplete_idx + 1) % matches.len();
                    }
                    if up_p {
                        state.autocomplete_idx = if state.autocomplete_idx == 0 {
                            matches.len() - 1
                        } else {
                            state.autocomplete_idx - 1
                        };
                    }
                    let mut chosen_slug: Option<String> = None;
                    if tab_p {
                        chosen_slug = Some(matches[state.autocomplete_idx].slug.clone());
                    }
                    Frame::new()
                        .fill(p.bg_card)
                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(6, 4))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::ScrollArea::vertical()
                                .id_salt("slash_skill_popup_scroll")
                                .max_height(152.0)
                                .show(ui, |ui| {
                                    for (idx, sk) in matches.iter().enumerate() {
                                        let is_sel = idx == state.autocomplete_idx;
                                        let subtitle = if sk.description.trim().is_empty() {
                                            sk.name.as_str()
                                        } else {
                                            sk.description.as_str()
                                        };
                                        let resp = autocomplete_row(
                                            ui,
                                            p,
                                            is_sel,
                                            &format!("/{}", sk.slug),
                                            subtitle,
                                        );
                                        if resp.hovered() {
                                            state.autocomplete_idx = idx;
                                        }
                                        if resp.clicked() {
                                            chosen_slug = Some(sk.slug.clone());
                                        }
                                    }
                                });
                        });
                    ui.add_space(6.0);
                    if let Some(slug) = chosen_slug {
                        state.prompt_text = format!("/{slug} ");
                        state.autocomplete_idx = 0;
                    }
                }
            } else if let Some(at_pos) = state.prompt_text.rfind('@') {
                let after = &state.prompt_text[at_pos + 1..];
                if !after.contains(' ') && !after.contains('\n') {
                    let needle = after.to_ascii_lowercase();
                    let matches: Vec<_> = snap
                        .workspace_tree
                        .iter()
                        .filter(|n| !n.is_dir && n.rel_path.to_ascii_lowercase().contains(&needle))
                        .take(8)
                        .collect();
                    if !matches.is_empty() {
                        if state.autocomplete_idx >= matches.len() {
                            state.autocomplete_idx = 0;
                        }
                        let (up_p, dn_p, tab_p) = if state.composer_focused {
                            ctx.input_mut(|i| {
                                (
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                    i.consume_key(egui::Modifiers::NONE, egui::Key::Tab),
                                )
                            })
                        } else {
                            (false, false, false)
                        };
                        if dn_p {
                            state.autocomplete_idx = (state.autocomplete_idx + 1) % matches.len();
                        }
                        if up_p {
                            state.autocomplete_idx = if state.autocomplete_idx == 0 {
                                matches.len() - 1
                            } else {
                                state.autocomplete_idx - 1
                            };
                        }
                        let mut chosen_path: Option<String> = None;
                        if tab_p {
                            chosen_path = Some(matches[state.autocomplete_idx].rel_path.clone());
                        }
                        Frame::new()
                            .fill(p.bg_card)
                            .stroke(Stroke::new(1.0_f32, p.border_strong))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                egui::ScrollArea::vertical()
                                    .id_salt("at_file_popup_scroll")
                                    .max_height(152.0)
                                    .show(ui, |ui| {
                                        for (idx, n) in matches.iter().enumerate() {
                                            let is_sel = idx == state.autocomplete_idx;
                                            let resp = autocomplete_row(
                                                ui,
                                                p,
                                                is_sel,
                                                &format!("@{}", n.rel_path),
                                                &fmt_bytes(n.size_bytes),
                                            );
                                            if resp.hovered() {
                                                state.autocomplete_idx = idx;
                                            }
                                            if resp.clicked() {
                                                chosen_path = Some(n.rel_path.clone());
                                            }
                                        }
                                    });
                            });
                        ui.add_space(6.0);
                        if let Some(rel) = chosen_path {
                            state.prompt_text.truncate(at_pos);
                            state.prompt_text.push('@');
                            state.prompt_text.push_str(&rel);
                            state.prompt_text.push(' ');
                            if !state.attached_files.iter().any(|f| f == &rel) {
                                state.attached_files.push(rel);
                            }
                            state.autocomplete_idx = 0;
                        }
                    }
                }
            }

            // Borderless multiline prompt input:
            // - Bare Enter sends (or is suppressed when empty)
            // - Shift+Enter inserts a newline cleanly at the cursor
            let is_busy_now = state.is_busy();
            let can_send_now = !state.prompt_text.trim().is_empty()
                || (!is_busy_now
                    && (!state.attached_files.is_empty() || !state.attached_media.is_empty()));
            let bare_enter = state.composer_focused
                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
            let send_pressed = bare_enter && can_send_now;
            let hint_msg = if is_busy_now {
                "Queue a steering note for the next step (Enter)..."
            } else {
                "Ask Cinder anything, type @file or /skill..."
            };
            let text_resp = egui::ScrollArea::vertical()
                .id_salt("composer_input_scroll")
                .max_height(180.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.prompt_text)
                            .hint_text(hint_msg)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .return_key(composer_return_key_shortcut())
                            .frame(false),
                    )
                })
                .inner;
            state.composer_focused = text_resp.has_focus();
            let want_send = send_pressed && can_send_now;

            text_resp.context_menu(|ui| {
                if ui.button("Copy Prompt").clicked() {
                    copy_to_clipboard(ui.ctx(), &state.prompt_text);
                    ui.close_menu();
                }
                if ui.button("Paste from Clipboard").clicked() {
                    let pasted_txt = arboard::Clipboard::new()
                        .and_then(|mut c| c.get_text())
                        .ok()
                        .filter(|t| !t.is_empty());
                    if let Some(txt) = pasted_txt {
                        state.prompt_text.push_str(&txt);
                    } else if !state.attach_clipboard_image() {
                        state.set_toast("Clipboard does not contain text or an image.", true);
                    }
                    ui.close_menu();
                }
                if ui.button("Paste Screenshot / File (Ctrl+V)").clicked() {
                    if !state.attach_clipboard_image() {
                        state.set_toast("No image or file found on clipboard.", true);
                    }
                    ui.close_menu();
                }
                if ui.button("Attach Files or Pictures...").clicked() {
                    backend.open_file_picker();
                    ui.close_menu();
                }
                if ui.button("Clear Prompt").clicked() {
                    state.prompt_text.clear();
                    ui.close_menu();
                }
            });

            ui.add_space(6.0);

            // Single clean frameless controls row
            ui.horizontal(|ui| {
                ui.scope(|ui| {
                    let vis = &mut ui.style_mut().visuals;
                    vis.widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                    vis.widgets.inactive.bg_fill = Color32::TRANSPARENT;
                    vis.widgets.inactive.bg_stroke = Stroke::NONE;
                    vis.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.muted);
                    vis.widgets.hovered.weak_bg_fill = p.bg_hover;
                    vis.widgets.hovered.bg_fill = p.bg_hover;
                    vis.widgets.hovered.bg_stroke = Stroke::NONE;
                    vis.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text);
                    vis.widgets.open.bg_fill = p.bg_card;
                    vis.widgets.open.bg_stroke = Stroke::NONE;

                    // `+` Attach Files / Pictures menu
                    ui.menu_button("+", |ui| {
                        if ui.button("Paste Screenshot / File (Ctrl+V)").clicked() {
                            if !state.attach_clipboard_image() {
                                state.set_toast("No image or file found on clipboard.", true);
                            }
                            ui.close_menu();
                        }
                        if ui.button("Upload Picture / File from PC...").clicked() {
                            backend.open_file_picker();
                            ui.close_menu();
                        }
                        ui.separator();
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.attach_ws_filter)
                                    .hint_text("Filter workspace files...")
                                    .desired_width(220.0)
                                    .frame(false),
                            );
                        });
                        let q = state.attach_ws_filter.to_ascii_lowercase();
                        egui::ScrollArea::vertical()
                            .id_salt("attach_ws_menu_scroll")
                            .max_height(200.0)
                            .show(ui, |ui| {
                                for n in snap
                                    .workspace_tree
                                    .iter()
                                    .filter(|x| {
                                        !x.is_dir
                                            && (q.is_empty()
                                                || x.rel_path.to_ascii_lowercase().contains(&q))
                                    })
                                    .take(40)
                                {
                                    if ui.button(&n.rel_path).clicked() {
                                        if !state.attached_files.iter().any(|f| f == &n.rel_path) {
                                            state.attached_files.push(n.rel_path.clone());
                                        }
                                        ui.close_menu();
                                    }
                                }
                            });
                    });

                    // Direct inline Mode switcher pills (Auto | Plan | Agent | Orch)
                    if let Some(next_mode) = segmented_control(
                        ui,
                        p,
                        "composer_inline_mode_seg",
                        sess.mode,
                        &[
                            (AgentMode::Auto, "Auto"),
                            (AgentMode::Plan, "Plan"),
                            (AgentMode::Agent, "Agent"),
                            (AgentMode::Orchestrator, "Orch"),
                        ],
                    ) {
                        backend.set_session_mode(sess.id.clone(), next_mode);
                    }

                    // Unified Model & Reasoning Popover Trigger with inline Quota indicator
                    let active_entry = models.iter().find(|m| m.id == active_id);
                    let active_label = if active_id.trim().is_empty()
                        || active_id.eq_ignore_ascii_case("auto")
                    {
                        "Auto".to_string()
                    } else {
                        active_entry
                            .map(|m| m.display_name.clone())
                            .unwrap_or_else(|| resolve_model_display_name(snap, &active_id))
                    };
                    let active_quota_badge = active_entry.map(|m| m.quota_badge.as_str());
                    let active_quota_col = active_entry
                        .map(|m| quota_pill_color(p, m))
                        .unwrap_or(p.muted);
                    let inline_mode_lbl = if sess.mode == AgentMode::Compare {
                        mode_label(sess.mode)
                    } else {
                        ""
                    };

                    let trig_resp = unified_model_trigger_pill(
                        ui,
                        p,
                        inline_mode_lbl,
                        &active_label,
                        active_quota_badge,
                        active_quota_col,
                        state.show_model_popover,
                    );
                    mode_model_trigger_rect = Some(trig_resp.rect);
                    let trig_tip = active_entry
                        .map(|m| format!("{} ({})\n{}", m.canonical_name, m.id, m.quota_tooltip))
                        .unwrap_or_else(|| "Select reasoning effort, Compare mode & active model".to_string());
                    if trig_resp.on_hover_text(trig_tip).clicked() {
                        let next = !state.show_model_popover;
                        state.close_transient_popovers();
                        state.show_model_popover = next;
                    }
                });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let is_gen = state.is_busy();
                    let can_send = !state.prompt_text.trim().is_empty()
                        || !state.attached_files.is_empty()
                        || !state.attached_media.is_empty();

                    let send_resp = send_glow_button(ui, p, is_gen, can_send);
                    if is_gen {
                        if send_resp.on_hover_text("Stop Generation").clicked() {
                            state.is_generating = false;
                            backend.abort_turn();
                        }
                        let steer_txt = state.prompt_text.trim().to_string();
                        if !steer_txt.is_empty()
                            && (want_send
                                || secondary_button(ui, p, "Queue")
                                    .on_hover_text("Inject steering note at the next step")
                                    .clicked())
                        {
                            state.prompt_text.clear();
                            backend.enqueue_steering(&sess.id, steer_txt);
                            state.set_toast("Queued steering note for next step.", false);
                        }
                    } else if (send_resp.clicked() || want_send) && can_send {
                        let txt = state.prompt_text.trim().to_string();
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
                            txt,
                            files,
                            media,
                        );
                    }

                    let is_auto =
                        snap.settings.auto_approve_edits && snap.settings.auto_approve_commands;
                    let rev_prefix_galley = egui::WidgetText::from(
                        egui::RichText::new("Review: ").small().color(p.muted),
                    )
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        80.0,
                        egui::TextStyle::Small,
                    );
                    let rev_val_lbl = if is_auto { "Auto" } else { "Ask" };
                    let rev_val_galley = egui::WidgetText::from(
                        egui::RichText::new(rev_val_lbl).small().strong().color(p.text),
                    )
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        60.0,
                        egui::TextStyle::Small,
                    );
                    let rev_dot = if is_auto { p.amber } else { p.green };
                    let rev_w = 10.0
                        + 9.0
                        + rev_prefix_galley.size().x
                        + rev_val_galley.size().x
                        + 10.0;
                    let (rev_rect, rev_resp) =
                        ui.allocate_exact_size(egui::vec2(rev_w, 26.0), egui::Sense::click());
                    if ui.is_rect_visible(rev_rect) {
                        if rev_resp.hovered() {
                            ui.painter().rect_filled(
                                rev_rect,
                                CornerRadius::same(13),
                                p.bg_hover,
                            );
                        }
                        ui.painter().circle_filled(
                            egui::pos2(rev_rect.left() + 11.0, rev_rect.center().y),
                            3.2,
                            rev_dot,
                        );
                        let px = rev_rect.left() + 19.0;
                        let pw = rev_prefix_galley.size().x;
                        let ph = rev_prefix_galley.size().y;
                        ui.painter().galley(
                            egui::pos2(px, rev_rect.center().y - ph * 0.5),
                            rev_prefix_galley,
                            p.muted,
                        );
                        let vh = rev_val_galley.size().y;
                        ui.painter().galley(
                            egui::pos2(px + pw, rev_rect.center().y - vh * 0.5),
                            rev_val_galley,
                            p.text,
                        );
                    }
                    if rev_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if rev_resp
                        .on_hover_text("Toggle manual approval vs auto-approve")
                        .clicked()
                    {
                        let next_auto = !is_auto;
                        backend.update_settings(move |s| {
                            s.auto_approve_edits = next_auto;
                            s.auto_approve_commands = next_auto;
                        });
                    }

                    if !sess.messages.is_empty() && ui.available_width() >= 90.0 {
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
                        let ctx_col = if pct_num >= 85.0 {
                            p.red
                        } else if pct_num >= 60.0 {
                            p.amber
                        } else {
                            p.muted
                        };
                        let tip = format!(
                            "Estimated context window: ~{} / {} tokens ({:.0}%)\nSystem: {} · Rules: {} · Memory: {}\nChat: {} · Tools: {}\nClick to compact older messages (/compact)",
                            budget.total_tokens,
                            budget.limit_tokens,
                            pct_num,
                            budget.system_tokens,
                            budget.rules_tokens,
                            budget.memory_tokens,
                            budget.chat_tokens,
                            budget.tool_tokens,
                        );
                        if ghost_button(
                            ui,
                            p,
                            egui::RichText::new(format!("{pct_num:.0}% ctx"))
                                .size(11.0)
                                .color(ctx_col),
                        )
                        .on_hover_text(tip)
                        .clicked()
                            && !is_gen
                        {
                            if sess.messages.len() <= 5 {
                                state.set_toast("Conversation is already compact.", false);
                            } else {
                                backend.compact_context(sess.id.clone());
                            }
                        }
                    }
                });
            });
        });

    #[cfg(test)]
    ctx.data_mut(|d| {
        d.insert_temp(egui::Id::new("test_composer_rect"), inner_res.response.rect);
    });

    if focused {
        let frect = inner_res.response.rect;
        ui.painter().set(
            glow_idx,
            egui::Shape::rect_stroke(
                frect.expand(2.5),
                CornerRadius::same(20),
                Stroke::new(
                    4.0_f32,
                    Color32::from_rgba_unmultiplied(p.accent.r(), p.accent.g(), p.accent.b(), 22),
                ),
                egui::StrokeKind::Outside,
            ),
        );
    }

    // Floating Mode & Model Popover anchored cleanly above & to the left of the composer
    if state.show_model_popover {
        if let Some(trig_rect) = mode_model_trigger_rect {
            let screen = ctx.screen_rect();
            let composer_rect = inner_res.response.rect;
            let pop_w = 480.0_f32.min(screen.width() - 28.0);
            let left_x = (trig_rect.right() - pop_w)
                .clamp(screen.left() + 14.0, (screen.right() - pop_w - 14.0).max(screen.left() + 14.0));
            let bottom_y = (composer_rect.top() - 12.0)
                .min(screen.bottom() - 36.0)
                .max(screen.top() + 260.0);

            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                state.show_model_popover = false;
            }

            let area_resp = egui::Area::new(egui::Id::new("composer_mode_model_popover"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::LEFT_BOTTOM)
                .fixed_pos(egui::pos2(left_x, bottom_y))
                .show(ctx, |ui| {
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.border_strong))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::same(14))
                        .show(ui, |ui| {
                            ui.set_width(pop_w - 28.0);

                            // Title + Close
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new("Mode & Model")
                                        .strong()
                                        .color(p.text),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if icon_button(ui, p, Icon::Close, false, "Close").clicked() {
                                            state.show_model_popover = false;
                                        }
                                    },
                                );
                            });
                            ui.add_space(6.0);

                            // Aligned 3-row controls grid
                            let label_w = 78.0;
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_size(egui::vec2(label_w, 24.0));
                                        ui.label(egui::RichText::new("Mode").small().color(p.muted));
                                    },
                                );
                                if let Some(next_mode) = segmented_control(
                                    ui,
                                    p,
                                    "composer_mode_seg",
                                    sess.mode,
                                    &[
                                        (AgentMode::Auto, "Auto"),
                                        (AgentMode::Chat, "Chat"),
                                        (AgentMode::Plan, "Plan"),
                                        (AgentMode::Agent, "Agent"),
                                        (AgentMode::Orchestrator, "Orch"),
                                        (AgentMode::Compare, "Compare"),
                                    ],
                                ) {
                                    backend.set_session_mode(sess.id.clone(), next_mode);
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_size(egui::vec2(label_w, 24.0));
                                        ui.label(
                                            egui::RichText::new("Reasoning").small().color(p.muted),
                                        );
                                    },
                                );
                                let cur_eff = match snap.settings.ui.thinking_effort.as_str() {
                                    "standard" => "standard",
                                    "deep" => "deep",
                                    _ => "off",
                                };
                                if let Some(next_eff) = segmented_control(
                                    ui,
                                    p,
                                    "composer_effort_seg",
                                    cur_eff,
                                    &[("off", "Off"), ("standard", "Standard"), ("deep", "Deep")],
                                ) {
                                    let mut next_ui = snap.settings.ui.clone();
                                    next_ui.thinking_effort = next_eff.into();
                                    backend.save_ui_and_orch(Some(next_ui), None);
                                }
                            });

                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(label_w, 24.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.set_min_size(egui::vec2(label_w, 24.0));
                                        ui.label(
                                            egui::RichText::new("Auto Steps")
                                                .small()
                                                .color(p.muted),
                                        );
                                    },
                                );
                                let mut max_steps =
                                    snap.settings.orchestrator.max_autonomous_steps.clamp(2, 32);
                                if ui
                                    .add(egui::Slider::new(&mut max_steps, 2..=32).text("steps"))
                                    .on_hover_text(
                                        "Autonomous tool steps allowed per turn before prompting to continue",
                                    )
                                    .changed()
                                {
                                    let mut orch = snap.settings.orchestrator.clone();
                                    orch.max_autonomous_steps = max_steps;
                                    backend.save_ui_and_orch(None, Some(orch));
                                }
                            });

                            ui.add_space(6.0);
                            let div_y = ui.cursor().top();
                            ui.painter().hline(
                                ui.max_rect().x_range(),
                                div_y,
                                Stroke::new(1.0_f32, p.border),
                            );
                            ui.add_space(8.0);

                            const VENDOR_ORDER: &[(&str, &str)] = &[
                                ("local", "Local"),
                                ("anthropic", "Anthropic"),
                                ("openai", "OpenAI"),
                                ("google", "Google"),
                                ("deepseek", "DeepSeek"),
                                ("xai", "xAI"),
                                ("qwen", "Qwen"),
                                ("meta", "Meta"),
                                ("mistral", "Mistral"),
                                ("other", "Other"),
                            ];
                            let mut vendor_chips: Vec<(&str, &str)> = vec![("all", "All")];
                            for &(vk, vl) in VENDOR_ORDER {
                                if models.iter().any(|m| m.vendor == vk) {
                                    vendor_chips.push((vk, vl));
                                }
                            }
                            if state.model_cat != "all"
                                && !vendor_chips.iter().any(|&(k, _)| k == state.model_cat)
                            {
                                state.model_cat = "all".into();
                            }

                            let q = state.model_search.trim().to_ascii_lowercase();
                            let has_free_and_paid =
                                models.iter().any(|m| m.is_free) && models.iter().any(|m| !m.is_free);
                            let mut filtered: Vec<&SelectableModel> = models
                                .iter()
                                .filter(|m| {
                                    (state.model_cat == "all" || m.vendor == state.model_cat)
                                        && (!state.model_free_only || m.is_free)
                                        && (q.is_empty()
                                            || m.display_name.to_ascii_lowercase().contains(&q)
                                            || m.canonical_name.to_ascii_lowercase().contains(&q)
                                            || m.id.to_ascii_lowercase().contains(&q)
                                            || m.provider_label.to_ascii_lowercase().contains(&q)
                                            || m.vendor.to_ascii_lowercase().contains(&q))
                                })
                                .collect();
                            match state.model_sort.as_str() {
                                "name" => filtered.sort_by(|a, b| {
                                    a.display_name
                                        .to_ascii_lowercase()
                                        .cmp(&b.display_name.to_ascii_lowercase())
                                }),
                                "context" => {
                                    filtered.sort_by_key(|a| std::cmp::Reverse(a.context_window))
                                }
                                _ => {}
                            }

                            // Models header + Manage link + Free pill + Sort cycler
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Models ({}/{})",
                                        filtered.len(),
                                        models.len()
                                    ))
                                    .small()
                                    .strong()
                                    .color(p.text),
                                );
                                if ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new("Manage →")
                                        .small()
                                        .color(p.accent_hot),
                                )
                                .on_hover_text(
                                    "Manage API keys, local GGUF vault, aliases, and Hugging Face downloads",
                                )
                                .clicked()
                                {
                                    state.open_models_settings(ModelsSubTab::Providers);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.x = 5.0;
                                        let sort_lbl = match state.model_sort.as_str() {
                                            "name" => "Sort: A–Z",
                                            "context" => "Sort: Ctx",
                                            _ => "Sort: Featured",
                                        };
                                        if ghost_button(
                                            ui,
                                            p,
                                            egui::RichText::new(sort_lbl)
                                                .size(11.0)
                                                .color(p.muted),
                                        )
                                        .on_hover_text("Cycle model sort order")
                                        .clicked()
                                        {
                                            state.model_sort = match state.model_sort.as_str() {
                                                "featured" => "name".into(),
                                                "name" => "context".into(),
                                                _ => "featured".into(),
                                            };
                                        }
                                        if has_free_and_paid {
                                            let free_active = state.model_free_only;
                                            let free_rt = egui::RichText::new("Free")
                                                .size(11.0)
                                                .color(if free_active { p.text } else { p.muted });
                                            let free_btn = Frame::new()
                                                .fill(if free_active { p.accent_soft } else { p.bg_card })
                                                .stroke(if free_active {
                                                    Stroke::new(1.0_f32, p.accent)
                                                } else {
                                                    Stroke::NONE
                                                })
                                                .corner_radius(CornerRadius::same(6))
                                                .inner_margin(Margin::symmetric(7, 2))
                                                .show(ui, |ui| ui.add(egui::Label::new(free_rt).selectable(false)));
                                            let resp = ui.interact(
                                                free_btn.response.rect,
                                                ui.id().with("composer_free_toggle"),
                                                egui::Sense::click(),
                                            );
                                            if resp.hovered() {
                                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                            }
                                            if resp.on_hover_text("Show only free-tier / local models").clicked() {
                                                state.model_free_only = !state.model_free_only;
                                            }
                                        }
                                    },
                                );
                            });
                            ui.add_space(5.0);

                            input_frame(p, false).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut state.model_search)
                                        .hint_text("Search models or vendors (claude, gpt, gemini)...")
                                        .desired_width(f32::INFINITY)
                                        .frame(false),
                                );
                            });
                            ui.add_space(5.0);

                            // Single-line scrollable vendor filter bar (present vendors only)
                            if vendor_chips.len() > 2 {
                                egui::ScrollArea::horizontal()
                                    .id_salt("composer_vendor_chips")
                                    .scroll_bar_visibility(
                                        egui::scroll_area::ScrollBarVisibility::AlwaysHidden,
                                    )
                                    .show(ui, |ui| {
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            for &(vk, vl) in &vendor_chips {
                                                let active = state.model_cat == vk;
                                                let chip_rt = egui::RichText::new(vl)
                                                    .size(11.0)
                                                    .color(if active { p.text } else { p.muted });
                                                let chip_frame = Frame::new()
                                                    .fill(if active { p.accent_soft } else { p.bg_card })
                                                    .stroke(if active {
                                                        Stroke::new(1.0_f32, p.accent)
                                                    } else {
                                                        Stroke::new(1.0_f32, p.border)
                                                    })
                                                    .corner_radius(CornerRadius::same(6))
                                                    .inner_margin(Margin::symmetric(8, 3))
                                                    .show(ui, |ui| {
                                                        ui.add(egui::Label::new(chip_rt).selectable(false))
                                                    });
                                                let resp = ui.interact(
                                                    chip_frame.response.rect,
                                                    ui.id().with(("vendor_chip", vk)),
                                                    egui::Sense::click(),
                                                );
                                                if resp.hovered() {
                                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                                }
                                                if resp.clicked() {
                                                    state.model_cat = vk.into();
                                                }
                                            }
                                        });
                                    });
                                ui.add_space(5.0);
                            }

                            let list_max_h = (bottom_y - screen.top() - 280.0).clamp(150.0, 260.0);
                            egui::ScrollArea::vertical()
                                .id_salt("unified_model_menu_scroll")
                                .max_height(list_max_h)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    for m in &filtered {
                                        if model_picker_row(ui, p, m, m.id == active_id).clicked()
                                        {
                                            let chosen = m.id.clone();
                                            if sess.mode == AgentMode::Orchestrator {
                                                let mut o = snap.settings.orchestrator.clone();
                                                o.planner_model_id = chosen;
                                                backend.save_ui_and_orch(None, Some(o));
                                            } else {
                                                backend.update_settings(move |s| {
                                                    s.active_model_id = chosen;
                                                });
                                            }
                                            state.show_model_popover = false;
                                        }
                                    }
                                    if filtered.is_empty() {
                                        ui.add_space(8.0);
                                        ui.label(
                                            egui::RichText::new("No matching active models.")
                                                .small()
                                                .color(p.muted),
                                        );
                                    }
                                });
                        });
                });

            let clicked_outside = ctx.input(|i| {
                i.pointer.primary_pressed()
                    && i.pointer
                        .interact_pos()
                        .map(|pos| !area_resp.response.rect.contains(pos) && !trig_rect.contains(pos))
                        .unwrap_or(false)
            });
            if clicked_outside {
                state.show_model_popover = false;
            }
        } else {
            state.show_model_popover = false;
        }
    }
}

fn quota_pill_color(p: &CinderPalette, m: &SelectableModel) -> Color32 {
    if m.is_local {
        if m.quota_badge.starts_with("100%") {
            p.green
        } else if m.quota_badge.starts_with("Hybrid") {
            p.amber
        } else {
            p.muted
        }
    } else if let Some(pct) = m.quota_pct {
        if pct >= 50.0 {
            p.green
        } else if pct >= 20.0 {
            p.amber
        } else {
            p.red
        }
    } else {
        p.green
    }
}

fn unified_model_trigger_pill(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    mode_lbl: &str,
    model_lbl: &str,
    quota_badge: Option<&str>,
    quota_col: Color32,
    open: bool,
) -> egui::Response {
    let title = if mode_lbl.is_empty() {
        model_lbl.to_string()
    } else {
        format!("{mode_lbl} · {model_lbl}")
    };
    let title_galley = egui::WidgetText::from(
        egui::RichText::new(&title).small().color(p.text),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        220.0,
        egui::TextStyle::Small,
    );
    let q_galley = quota_badge.filter(|s| !s.is_empty()).map(|q_txt| {
        egui::WidgetText::from(
            egui::RichText::new(q_txt)
                .size(11.0)
                .strong()
                .color(quota_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            100.0,
            egui::TextStyle::Small,
        )
    });
    let chev_galley = egui::WidgetText::from(
        egui::RichText::new(if open { "▲" } else { "▾" })
            .size(10.0)
            .color(p.muted),
    )
    .into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        24.0,
        egui::TextStyle::Small,
    );

    let q_pad_w = q_galley.as_ref().map(|g| g.size().x + 6.0).unwrap_or(0.0);
    let total_w = 10.0 + title_galley.size().x + 6.0 + q_pad_w + chev_galley.size().x + 10.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(total_w, 26.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if open || resp.hovered() {
            p.bg_hover
        } else {
            p.bg_card
        };
        ui.painter()
            .rect_filled(rect, CornerRadius::same(8), fill);
        if open {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(8),
                Stroke::new(1.0_f32, p.border_strong),
                egui::StrokeKind::Inside,
            );
        }
        let mut x = rect.left() + 10.0;
        let tw = title_galley.size().x;
        let th = title_galley.size().y;
        ui.painter()
            .galley(egui::pos2(x, rect.center().y - th * 0.5), title_galley, p.text);
        x += tw + 6.0;
        if let Some(qg) = q_galley {
            let qw = qg.size().x;
            let qh = qg.size().y;
            ui.painter()
                .galley(egui::pos2(x, rect.center().y - qh * 0.5), qg, quota_col);
            x += qw + 6.0;
        }
        ui.painter().galley(
            egui::pos2(x, rect.center().y - chev_galley.size().y * 0.5),
            chev_galley,
            p.muted,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn model_picker_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    m: &SelectableModel,
    selected: bool,
) -> egui::Response {
    let w = ui.available_width().max(220.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 29.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if selected {
            p.accent_soft
        } else if resp.hovered() {
            p.bg_hover
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), fill);
        }
        if selected {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(6),
                Stroke::new(1.0_f32, p.accent),
                egui::StrokeKind::Inside,
            );
        }

        let tag_col = if m.is_local {
            p.accent_hot
        } else if m.vendor == "google" {
            p.green
        } else if m.vendor == "anthropic" {
            p.amber
        } else if m.vendor == "openai" {
            p.accent
        } else {
            p.purple
        };
        let tag_galley = egui::WidgetText::from(
            egui::RichText::new(&m.provider_label)
                .size(10.5)
                .strong()
                .color(tag_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            90.0,
            egui::TextStyle::Small,
        );
        let tag_w = (tag_galley.size().x + 12.0).ceil();
        let tag_rect = egui::Rect::from_min_size(
            egui::pos2(rect.left() + 8.0, rect.center().y - 9.0),
            egui::vec2(tag_w, 18.0),
        );
        ui.painter().rect(
            tag_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(tag_col.r(), tag_col.g(), tag_col.b(), 22),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(tag_col.r(), tag_col.g(), tag_col.b(), 64),
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                tag_rect.left() + 6.0,
                tag_rect.center().y - tag_galley.size().y * 0.5,
            ),
            tag_galley,
            tag_col,
        );

        let q_col = quota_pill_color(p, m);
        let q_galley = egui::WidgetText::from(
            egui::RichText::new(&m.quota_badge)
                .size(10.5)
                .strong()
                .color(q_col),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            90.0,
            egui::TextStyle::Small,
        );
        let q_w = (q_galley.size().x + 12.0).ceil();
        let q_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - 8.0 - q_w, rect.center().y - 9.0),
            egui::vec2(q_w, 18.0),
        );
        ui.painter().rect(
            q_rect,
            CornerRadius::same(5),
            Color32::from_rgba_unmultiplied(q_col.r(), q_col.g(), q_col.b(), 22),
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(q_col.r(), q_col.g(), q_col.b(), 68),
            ),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(
            egui::pos2(
                q_rect.left() + 6.0,
                q_rect.center().y - q_galley.size().y * 0.5,
            ),
            q_galley,
            q_col,
        );

        let name_left = tag_rect.right() + 8.0;
        let name_max_w = (q_rect.left() - 8.0 - name_left).max(40.0);
        let name_fg = p.text;
        let name_galley = egui::WidgetText::from(
            egui::RichText::new(&m.display_name)
                .small()
                .color(name_fg),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            name_max_w,
            egui::TextStyle::Small,
        );
        ui.painter().with_clip_rect(rect.intersect(ui.clip_rect())).galley(
            egui::pos2(name_left, rect.center().y - name_galley.size().y * 0.5),
            name_galley,
            name_fg,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let tip = if m.display_name != m.canonical_name {
        format!("Alias: {} (Canonical: {})\n{}", m.display_name, m.canonical_name, m.quota_tooltip)
    } else {
        m.quota_tooltip.clone()
    };
    resp.on_hover_text(tip)
}

fn chip_remove_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    icon: Icon,
    label: &str,
) -> egui::Response {
    let txt = format!("{label}  ×");
    let galley = egui::WidgetText::from(egui::RichText::new(&txt).small()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        240.0,
        egui::TextStyle::Small,
    );
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 28.0, 22.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(6),
            if resp.hovered() { p.bg_hover } else { p.bg_card },
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0_f32, p.border),
            egui::StrokeKind::Inside,
        );
        draw_icon(
            ui.painter(),
            egui::Rect::from_center_size(
                egui::pos2(rect.left() + 11.0, rect.center().y),
                egui::vec2(12.0, 12.0),
            ),
            icon,
            p.muted,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + 21.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            p.text,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn image_chip_remove_button(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    tex: &egui::TextureHandle,
    label: &str,
) -> egui::Response {
    let txt = format!("{label}  ×");
    let galley = egui::WidgetText::from(egui::RichText::new(&txt).small()).into_galley(
        ui,
        Some(egui::TextWrapMode::Extend),
        220.0,
        egui::TextStyle::Small,
    );
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(galley.size().x + 42.0, 28.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_filled(
            rect,
            CornerRadius::same(7),
            if resp.hovered() { p.bg_hover } else { p.bg_card },
        );
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(7),
            Stroke::new(1.0_f32, p.border_strong),
            egui::StrokeKind::Inside,
        );
        let thumb_rect =
            egui::Rect::from_min_size(egui::pos2(rect.left() + 4.0, rect.top() + 3.0), egui::vec2(26.0, 22.0));
        ui.painter().image(
            tex.id(),
            thumb_rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + 35.0,
                rect.center().y - galley.size().y * 0.5,
            ),
            galley,
            p.text,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

fn autocomplete_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    selected: bool,
    primary_lbl: &str,
    secondary_lbl: &str,
) -> egui::Response {
    let w = ui.available_width().max(160.0);
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 24.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if selected || resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(5), p.bg_hover);
        }
        let row_clip = rect.intersect(ui.clip_rect());
        let hint_space = if selected { 42.0 } else { 8.0 };
        let key_galley = egui::WidgetText::from(
            egui::RichText::new(primary_lbl)
                .small()
                .strong()
                .color(if selected { p.accent_hot } else { p.text }),
        )
        .into_galley(
            ui,
            Some(egui::TextWrapMode::Extend),
            f32::INFINITY,
            egui::TextStyle::Small,
        );
        let key_w = key_galley.size().x;
        let sub_max_w = (w - 16.0 - key_w - 10.0 - hint_space).max(0.0);
        let painter = ui.painter().with_clip_rect(row_clip);
        painter.galley(
            egui::pos2(rect.left() + 8.0, rect.center().y - key_galley.size().y * 0.5),
            key_galley,
            if selected { p.accent_hot } else { p.text },
        );
        if sub_max_w > 24.0 && !secondary_lbl.trim().is_empty() {
            let sub_galley = egui::WidgetText::from(
                egui::RichText::new(secondary_lbl).small().color(p.muted),
            )
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                sub_max_w,
                egui::TextStyle::Small,
            );
            painter.galley(
                egui::pos2(
                    rect.left() + 8.0 + key_w + 10.0,
                    rect.center().y - sub_galley.size().y * 0.5,
                ),
                sub_galley,
                p.muted,
            );
        }
        if selected {
            let tab_galley =
                egui::WidgetText::from(egui::RichText::new("[Tab]").small().color(p.muted))
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Small,
                    );
            painter.galley(
                egui::pos2(
                    rect.right() - 8.0 - tab_galley.size().x,
                    rect.center().y - tab_galley.size().y * 0.5,
                ),
                tab_galley,
                p.muted,
            );
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

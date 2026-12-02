use super::composer_widgets::{
    autocomplete_row, chip_remove_button, image_chip_remove_button, model_picker_row,
    quota_pill_color, unified_model_trigger_pill,
};
use super::dispatch_chat_prompt;
use crate::app_state::{
    decode_base64_simple, fmt_bytes, mode_label, resolve_model_display_name, GuiState,
    ModelsSubTab, SelectableModel,
};
use crate::backend::BackendHandle;
use crate::icons::{icon_button, Icon};
use crate::theme::{
    copy_to_clipboard, ghost_button, ghost_button_with_icon, input_frame, secondary_button,
    segmented_control, send_glow_button, CinderPalette,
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
    let mut ctx_monitor_trigger_rect: Option<egui::Rect> = None;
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
            // - ArrowUp / ArrowDown walks per-session prompt history on single-line drafts
            if state.composer_focused
                && !state.show_model_popover
                && !state.show_token_monitor
                && !state.show_cmd_palette
                && !state.prompt_text.contains('\n')
            {
                let user_prompts: Vec<&str> = sess
                    .messages
                    .iter()
                    .filter(|m| m.role == "user" && !m.content.trim().is_empty())
                    .map(|m| m.content.as_str())
                    .collect();
                if !user_prompts.is_empty() {
                    let (hist_up, hist_dn) = ctx.input_mut(|i| {
                        (
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                        )
                    });
                    if hist_up {
                        match state.prompt_history_idx {
                            None => {
                                state.prompt_history_stashed = state.prompt_text.clone();
                                let last_i = user_prompts.len() - 1;
                                state.prompt_history_idx = Some(last_i);
                                state.prompt_text = user_prompts[last_i].to_string();
                            }
                            Some(cur) if cur > 0 => {
                                let prev = cur - 1;
                                state.prompt_history_idx = Some(prev);
                                state.prompt_text = user_prompts[prev].to_string();
                            }
                            _ => {}
                        }
                    } else if hist_dn {
                        if let Some(cur) = state.prompt_history_idx {
                            if cur + 1 < user_prompts.len() {
                                let next = cur + 1;
                                state.prompt_history_idx = Some(next);
                                state.prompt_text = user_prompts[next].to_string();
                            } else {
                                state.prompt_history_idx = None;
                                state.prompt_text =
                                    std::mem::take(&mut state.prompt_history_stashed);
                            }
                        }
                    }
                }
            }

            let is_busy_now = state.is_busy();
            let can_send_now = !state.prompt_text.trim().is_empty()
                || (!is_busy_now
                    && (!state.attached_files.is_empty() || !state.attached_media.is_empty()));
            // Note: in egui, `consume_key(Modifiers::NONE, Key::Enter)` uses `matches_logically`,
            // which ignores `shift` when the pattern has `shift == false` — so it would steal
            // `Shift+Enter` before `TextEdit::return_key(SHIFT+Enter)` sees it. Guard explicitly
            // on `!modifiers.any()` so only bare Enter submits and Shift+Enter inserts a newline.
            let bare_enter = state.composer_focused
                && ctx.input_mut(|i| {
                    if !i.modifiers.any() {
                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                    } else {
                        false
                    }
                });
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
                    let ws_root = snap.settings.active_workspace_path.trim();
                    let ws_opt = (!ws_root.is_empty()).then(|| std::path::PathBuf::from(ws_root));
                    backend.ingest_clipboard_for_chat(ws_opt, true, true);
                    ui.close_menu();
                }
                if ui.button("Paste Screenshot / File (Ctrl+V)").clicked() {
                    let ws_root = snap.settings.active_workspace_path.trim();
                    let ws_opt = (!ws_root.is_empty()).then(|| std::path::PathBuf::from(ws_root));
                    backend.ingest_clipboard_for_chat(ws_opt, false, true);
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
                            let ws_root = snap.settings.active_workspace_path.trim();
                            let ws_opt =
                                (!ws_root.is_empty()).then(|| std::path::PathBuf::from(ws_root));
                            backend.ingest_clipboard_for_chat(ws_opt, false, true);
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

                    if ui.available_width() >= 90.0 {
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
                            "Estimated next-turn context: ~{} / {} tokens ({:.0}%)\nSystem: {} · Rules: {} · Memory: {}\nWire Chat: {} · Active Tools: {}\nClick to open Token & Context Monitor",
                            budget.total_tokens,
                            budget.limit_tokens,
                            pct_num,
                            budget.system_tokens,
                            budget.rules_tokens,
                            budget.memory_tokens,
                            budget.chat_tokens,
                            budget.tool_tokens,
                        );
                        let ctx_resp = ghost_button(
                            ui,
                            p,
                            egui::RichText::new(format!("{pct_num:.0}% ctx"))
                                .size(11.0)
                                .color(if state.show_token_monitor {
                                    p.accent_hot
                                } else {
                                    ctx_col
                                }),
                        )
                        .on_hover_text(tip);
                        ctx_monitor_trigger_rect = Some(ctx_resp.rect);
                        if ctx_resp.clicked() {
                            let next = !state.show_token_monitor;
                            state.close_transient_popovers();
                            state.show_token_monitor = next;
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
                                if ghost_button_with_icon(
                                    ui,
                                    p,
                                    egui::RichText::new("Manage")
                                        .small()
                                        .color(p.accent_hot),
                                    Icon::ArrowRight,
                                    p.accent_hot,
                                    true,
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

                            let fav_set: Vec<&str> = snap
                                .settings
                                .favorite_models
                                .iter()
                                .map(|s| s.as_str())
                                .collect();
                            let is_fav_id = |id: &str| {
                                fav_set.iter().any(|f| f.eq_ignore_ascii_case(id))
                            };
                            let mut fav_filtered: Vec<&SelectableModel> = Vec::new();
                            let mut non_fav_filtered: Vec<&SelectableModel> = Vec::new();
                            for &m in &filtered {
                                if is_fav_id(&m.id) {
                                    fav_filtered.push(m);
                                } else {
                                    non_fav_filtered.push(m);
                                }
                            }
                            let ordered_models: Vec<&SelectableModel> = fav_filtered
                                .iter()
                                .copied()
                                .chain(non_fav_filtered.iter().copied())
                                .collect();

                            if ordered_models.is_empty()
                                || state.model_picker_idx >= ordered_models.len()
                            {
                                state.model_picker_idx = 0;
                            }

                            let (kbd_up, kbd_dn, kbd_enter, kbd_mode_prev, kbd_mode_next) =
                                ctx.input_mut(|i| {
                                    (
                                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp),
                                        i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown),
                                        i.consume_key(egui::Modifiers::NONE, egui::Key::Enter),
                                        i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft),
                                        i.consume_key(egui::Modifiers::ALT, egui::Key::ArrowRight),
                                    )
                                });
                            if kbd_mode_prev || kbd_mode_next {
                                let modes = [
                                    AgentMode::Auto,
                                    AgentMode::Chat,
                                    AgentMode::Plan,
                                    AgentMode::Agent,
                                    AgentMode::Orchestrator,
                                    AgentMode::Compare,
                                ];
                                let cur_m = modes
                                    .iter()
                                    .position(|&m| m == sess.mode)
                                    .unwrap_or(state.mode_picker_idx % modes.len());
                                let next_m = if kbd_mode_next {
                                    (cur_m + 1) % modes.len()
                                } else if cur_m == 0 {
                                    modes.len() - 1
                                } else {
                                    cur_m - 1
                                };
                                state.mode_picker_idx = next_m;
                                backend.set_session_mode(sess.id.clone(), modes[next_m]);
                            }
                            if !ordered_models.is_empty() {
                                if kbd_dn {
                                    state.model_picker_idx =
                                        (state.model_picker_idx + 1) % ordered_models.len();
                                }
                                if kbd_up {
                                    state.model_picker_idx = if state.model_picker_idx == 0 {
                                        ordered_models.len() - 1
                                    } else {
                                        state.model_picker_idx - 1
                                    };
                                }
                                if kbd_enter {
                                    let chosen = ordered_models[state.model_picker_idx].id.clone();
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

                            let list_max_h = (bottom_y - screen.top() - 280.0).clamp(150.0, 260.0);
                            egui::ScrollArea::vertical()
                                .id_salt("unified_model_menu_scroll")
                                .max_height(list_max_h)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.y = 3.0;
                                    let fav_count = fav_filtered.len();
                                    if !fav_filtered.is_empty() {
                                        ui.label(
                                            egui::RichText::new("★ Favorites (Ctrl+Shift+M to cycle)")
                                                .size(10.5)
                                                .strong()
                                                .color(p.amber),
                                        );
                                    }
                                    for (render_idx, m) in ordered_models.iter().enumerate() {
                                        if render_idx == fav_count && !fav_filtered.is_empty() {
                                            ui.add_space(3.0);
                                            ui.label(
                                                egui::RichText::new("All Models")
                                                    .size(10.5)
                                                    .strong()
                                                    .color(p.muted),
                                            );
                                        }
                                        let is_cur_row = m.id == active_id
                                            || render_idx == state.model_picker_idx;
                                        let is_fav = is_fav_id(&m.id);
                                        let mut pick_clicked = false;
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 4.0;
                                            let star_rt = egui::RichText::new(if is_fav {
                                                "★"
                                            } else {
                                                "☆"
                                            })
                                            .size(13.0)
                                            .color(if is_fav { p.amber } else { p.muted });
                                            if ghost_button(ui, p, star_rt)
                                                .on_hover_text(if is_fav {
                                                    "Remove from Favorite Models"
                                                } else {
                                                    "Pin to ★ Favorites (Ctrl+Shift+M)"
                                                })
                                                .clicked()
                                            {
                                                backend.toggle_favorite_model(m.id.clone());
                                            }
                                            if model_picker_row(ui, p, m, is_cur_row).clicked() {
                                                pick_clicked = true;
                                            }
                                        });
                                        if pick_clicked {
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
                                    if ordered_models.is_empty() {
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

    let _ = ctx_monitor_trigger_rect;
}


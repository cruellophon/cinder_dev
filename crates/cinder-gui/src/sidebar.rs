use crate::app_state::{
    fmt_bytes, fmt_rel_age, norm_path, AutomationsSubTab, GuiState, ModelsSubTab, PromptModal,
    SettingsTab, SidebarTab, WorkspaceFocus,
};
use crate::backend::{BackendHandle, FolderPickTarget};
use crate::icons::{draw_icon, icon_button, icon_button_enabled, Icon};
use crate::theme::{
    copy_to_clipboard, danger_button, draw_cinder_flame, draw_cinder_orb_animated,
    draw_working_indicator, floating_pill_frame, ghost_button, ghost_button_with_icon,
    input_frame, secondary_button, segmented_control, toggle_switch, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_net::PrivacyMode;
use harness_store::{StudyPosture, WorkspaceEntry};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

const MOD_KEY: &str = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };

pub fn render_topbar(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        return;
    };

    let is_hybrid = snap.privacy_audit.privacy_mode == PrivacyMode::Hybrid;
    let srv_running = snap.server_status.running;
    let dl_active_cnt = snap
        .downloads
        .iter()
        .filter(|d| {
            matches!(
                d.status,
                harness_models::DownloadStatus::Downloading
                    | harness_models::DownloadStatus::Verifying
                    | harness_models::DownloadStatus::Queued
            )
        })
        .count();
    let dl_paused_cnt = snap
        .downloads
        .iter()
        .filter(|d| matches!(d.status, harness_models::DownloadStatus::Paused))
        .count();
    if dl_active_cnt > 0 {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }

    let min_quota_pct = snap
        .cloud_quotas
        .iter()
        .filter(|q| q.reachable)
        .map(|q| q.remaining_daily_pct.round() as i64)
        .min()
        .unwrap_or(100);

    let active_sess = snap.active_session.as_ref();
    let is_standalone = active_sess
        .map(|s| s.workspace_path.trim().is_empty())
        .unwrap_or(false);
    let ws_label = if is_standalone {
        "One-Off".to_string()
    } else if let Some(sess) = active_sess {
        snap.workspaces
            .iter()
            .find(|w| norm_path(&w.path) == norm_path(&sess.workspace_path))
            .map(|w| w.name.clone())
            .unwrap_or_else(|| {
                PathBuf::from(&sess.workspace_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Workspace")
                    .to_string()
            })
    } else {
        "Cinder".to_string()
    };
    let sess_title = active_sess
        .map(|s| s.title.as_str())
        .unwrap_or("New Conversation");
    let gpu = snap.hardware.gpus.first();
    let vram_used_gb = gpu.map(|g| g.vram_used_mb as f32 / 1024.0).unwrap_or(0.0);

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
        ui.style_mut().spacing.button_padding = egui::vec2(8.0, 2.5);

        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            #[cfg(target_os = "macos")]
            ui.add_space(74.0);

            // Floating Workspace & Session Capsule (left-click toggles drawer, right-click opens session actions)
            let capsule_active = state.show_sidebar && !state.show_settings_modal;
            let cap_resp = floating_pill_frame(p, capsule_active)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (orb_rect, _) =
                            ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
                        if state.is_busy() {
                            draw_cinder_orb_animated(ui, orb_rect.center(), 7.0, p);
                        } else {
                            draw_cinder_flame(ui.painter(), orb_rect.center(), 7.0, p);
                        }
                        ui.label(
                            egui::RichText::new(&ws_label)
                                .small()
                                .strong()
                                .color(p.text),
                        );
                        ui.label(egui::RichText::new("·").small().color(p.muted));
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(sess_title)
                                    .small()
                                    .color(p.muted),
                            )
                            .truncate(),
                        );
                        ui.set_max_width(230.0);
                    });
                })
                .response
                .interact(egui::Sense::click());
            if cap_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            let cap_resp = cap_resp.on_hover_text(format!(
                "Toggle Chats & Files Drawer ({MOD_KEY}+B) · Right-click for session actions"
            ));
            cap_resp.context_menu(|ui| {
                if let Some(sess) = active_sess {
                    let has_messages = !sess.messages.is_empty();
                    if has_messages && ui.button("Compact Context (/compact)").clicked() {
                        backend.compact_chat(sess.id.clone());
                        ui.close_menu();
                    }
                    if has_messages && ui.button("Export Markdown transcript").clicked() {
                        copy_to_clipboard(ctx, &crate::chat::format_session_markdown(sess));
                        state.set_toast("Copied Markdown transcript to clipboard.", false);
                        ui.close_menu();
                    }
                    if has_messages {
                        ui.separator();
                    }
                    if is_standalone && !snap.workspaces.is_empty() {
                        ui.menu_button("Attach to Project", |ui| {
                            for ws in &snap.workspaces {
                                if ui.button(&ws.name).clicked() {
                                    backend.move_session_to_workspace(
                                        sess.id.clone(),
                                        Some(ws.path.clone()),
                                    );
                                    ui.close_menu();
                                }
                            }
                        });
                        ui.separator();
                    }
                }
                if ui.button("+ New Conversation").clicked() {
                    backend.create_session(None, None);
                    ui.close_menu();
                }
                if ui.button("New One-Off Conversation").clicked() {
                    backend.create_standalone_session(None);
                    ui.close_menu();
                }
                if ui.button("Open Project Folder...").clicked() {
                    backend.open_folder_picker(
                        FolderPickTarget::Workspace,
                        "Select Project Folder for Cinder",
                    );
                    ui.close_menu();
                }
            });
            if cap_resp.clicked() {
                if state.show_settings_modal {
                    state.return_to_workspace();
                    state.show_sidebar = true;
                } else {
                    state.show_sidebar = !state.show_sidebar;
                }
            }

            if !state.show_settings_modal {
                let can_back = state.nav_idx > 0;
                let can_fwd =
                    state.nav_idx >= 0 && (state.nav_idx + 1) < state.session_history.len() as isize;
                if can_back
                    && icon_button_enabled(ui, p, Icon::ArrowLeft, false, true, "Previous Chat")
                        .clicked()
                {
                    state.navigate_history(-1, backend);
                }
                if can_fwd
                    && icon_button_enabled(ui, p, Icon::ArrowRight, false, true, "Next Chat")
                        .clicked()
                {
                    state.navigate_history(1, backend);
                }

                // Floating Stage Capsule
                let stage_active = state.show_workbench;
                let stage_resp = floating_pill_frame(p, stage_active)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 5.0;
                            let (sr, _) = ui.allocate_exact_size(
                                egui::vec2(13.0, 13.0),
                                egui::Sense::hover(),
                            );
                            draw_icon(
                                ui.painter(),
                                sr,
                                Icon::PanelRight,
                                if stage_active { p.accent_hot } else { p.muted },
                            );
                            ui.label(
                                egui::RichText::new("Stage")
                                    .small()
                                    .color(if stage_active { p.text } else { p.muted }),
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if stage_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if stage_resp
                    .on_hover_text(format!("Toggle Coding Stage ({MOD_KEY}+E)"))
                    .clicked()
                {
                    state.toggle_workbench();
                }

                if state.show_workbench {
                    let focus_lbl = if state.workspace_focus == WorkspaceFocus::Stage {
                        "Chat Focus"
                    } else {
                        "Focus Stage"
                    };
                    if ghost_button(
                        ui,
                        p,
                        egui::RichText::new(focus_lbl).small().color(p.muted),
                    )
                    .on_hover_text(format!(
                        "Swap center canvas between Chat and Stage ({MOD_KEY}+Shift+W)"
                    ))
                    .clicked()
                    {
                        state.toggle_workspace_focus();
                    }
                }

                // Uni Mode & Study Posture pills
                let active_ws_entry = active_sess.and_then(|sess| {
                    let s_norm = norm_path(&sess.workspace_path);
                    (!s_norm.is_empty()).then(|| {
                        snap.workspaces
                            .iter()
                            .find(|w| norm_path(&w.path) == s_norm)
                    })?
                });
                let is_uni_ws = active_ws_entry.map(|w| w.is_uni_project).unwrap_or(false);
                let has_pdf_attached = state
                    .attached_files
                    .iter()
                    .any(|f| f.to_ascii_lowercase().ends_with(".pdf"))
                    || state
                        .attached_media
                        .iter()
                        .any(|m| m.mime_type == "application/pdf");

                let uni_resp = floating_pill_frame(p, is_uni_ws || has_pdf_attached)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                egui::RichText::new("Uni")
                                    .small()
                                    .color(if is_uni_ws || has_pdf_attached {
                                        p.accent_hot
                                    } else {
                                        p.muted
                                    }),
                            );
                        });
                    })
                    .response
                    .interact(egui::Sense::click());
                if uni_resp.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if uni_resp
                    .on_hover_text(if is_standalone {
                        "Attach an exercise PDF in chat to trigger Uni Sheet Mode automatically"
                    } else if is_uni_ws {
                        "Uni & Study Mode active for this folder — click to turn off"
                    } else {
                        "Enable Uni & Study Mode for this course folder"
                    })
                    .clicked()
                {
                    if let Some(ws) = active_ws_entry {
                        backend.set_workspace_uni_mode(ws.path.clone(), !ws.is_uni_project);
                    } else {
                        state.set_toast(
                            "Drop an exercise PDF or open a course folder to activate Uni Mode.",
                            false,
                        );
                    }
                }

                if is_uni_ws || has_pdf_attached {
                    let (posture_lbl, next_posture) = match snap.settings.uni_study_posture {
                        StudyPosture::Adaptive => ("Adaptive", StudyPosture::Tutor),
                        StudyPosture::Tutor => ("Tutor", StudyPosture::CoSolver),
                        StudyPosture::CoSolver => ("Co-Solver", StudyPosture::ExamPrep),
                        StudyPosture::ExamPrep => ("Exam", StudyPosture::Adaptive),
                    };
                    if ghost_button(
                        ui,
                        p,
                        egui::RichText::new(posture_lbl).small().color(p.accent),
                    )
                    .on_hover_text("Click to cycle Uni Study Posture: Adaptive -> Tutor -> Co-Solver -> Exam")
                    .clicked()
                    {
                        backend.update_settings(move |s| {
                            s.uni_study_posture = next_posture;
                        });
                    }
                }
            }

            // Right-side controls + centered Ctrl+K Omni Capsule + OS window drag spacers
            let rest_w = ui.available_width().max(1.0);
            ui.allocate_ui_with_layout(
                egui::vec2(rest_w, 28.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));

                    #[cfg(not(target_os = "macos"))]
                    {
                        // Window Close button
                        let (close_rect, close_resp) =
                            ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
                        if close_resp.hovered() {
                            ui.painter().rect_filled(
                                close_rect,
                                CornerRadius::same(7),
                                Color32::from_rgb(196, 43, 43),
                            );
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        draw_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(close_rect.center(), egui::vec2(14.0, 14.0)),
                            Icon::Close,
                            if close_resp.hovered() {
                                Color32::WHITE
                            } else {
                                p.muted
                            },
                        );
                        if close_resp.on_hover_text("Close Window").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }

                        // Window Maximize / Restore button
                        let (max_rect, max_resp) =
                            ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
                        if max_resp.hovered() {
                            ui.painter()
                                .rect_filled(max_rect, CornerRadius::same(7), p.bg_hover);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        draw_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(max_rect.center(), egui::vec2(14.0, 14.0)),
                            Icon::WindowMaximize,
                            if max_resp.hovered() { p.text } else { p.muted },
                        );
                        if max_resp
                            .on_hover_text(if is_max { "Restore" } else { "Maximize" })
                            .clicked()
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        }

                        // Window Minimize button
                        let (min_rect, min_resp) =
                            ui.allocate_exact_size(egui::vec2(26.0, 22.0), egui::Sense::click());
                        if min_resp.hovered() {
                            ui.painter()
                                .rect_filled(min_rect, CornerRadius::same(7), p.bg_hover);
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        draw_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(min_rect.center(), egui::vec2(14.0, 14.0)),
                            Icon::WindowMinimize,
                            if min_resp.hovered() { p.text } else { p.muted },
                        );
                        if min_resp.on_hover_text("Minimize").clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                        }
                    }

                    // Floating Status Capsule: [● Local · 0G · ⚙] -> opens Control Hub (right-click for telemetry)
                    let dot_col = if is_hybrid { p.amber } else { p.green };
                    let post_lbl = if is_hybrid { "Hybrid" } else { "Local" };
                    let vram_lbl = if vram_used_gb >= 0.05 {
                        format!("{vram_used_gb:.1}G")
                    } else {
                        "0G".to_string()
                    };
                    let post_galley = egui::WidgetText::from(
                        egui::RichText::new(post_lbl).small().strong().color(p.text),
                    )
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Small,
                    );
                    let vram_galley = egui::WidgetText::from(
                        egui::RichText::new(format!("· {vram_lbl} ·"))
                            .small()
                            .color(p.muted),
                    )
                    .into_galley(
                        ui,
                        Some(egui::TextWrapMode::Extend),
                        f32::INFINITY,
                        egui::TextStyle::Small,
                    );
                    let pill_w =
                        (12.0 + 9.0 + 5.0 + post_galley.size().x + 5.0 + vram_galley.size().x + 5.0 + 13.0 + 12.0)
                            .ceil();
                    let (pill_rect, status_resp) =
                        ui.allocate_exact_size(egui::vec2(pill_w, 28.0), egui::Sense::click());
                    if ui.is_rect_visible(pill_rect) {
                        let active = state.show_settings_modal;
                        let fill = if active {
                            p.bg_card
                        } else if status_resp.hovered() {
                            p.bg_hover
                        } else {
                            p.bg_elev
                        };
                        let stroke = Stroke::new(
                            1.0_f32,
                            if active {
                                p.accent
                            } else if status_resp.hovered() {
                                p.border_strong
                            } else {
                                p.border
                            },
                        );
                        ui.painter().rect(
                            pill_rect,
                            CornerRadius::same(14),
                            fill,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                        let mut x = pill_rect.left() + 15.0;
                        ui.painter()
                            .circle_filled(egui::pos2(x, pill_rect.center().y), 3.5, dot_col);
                        x += 8.0;
                        ui.painter().galley(
                            egui::pos2(x, pill_rect.center().y - post_galley.size().y * 0.5),
                            post_galley.clone(),
                            p.text,
                        );
                        x += post_galley.size().x + 5.0;
                        ui.painter().galley(
                            egui::pos2(x, pill_rect.center().y - vram_galley.size().y * 0.5),
                            vram_galley.clone(),
                            p.muted,
                        );
                        x += vram_galley.size().x + 5.0;
                        draw_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                egui::pos2(x + 6.5, pill_rect.center().y),
                                egui::vec2(13.0, 13.0),
                            ),
                            Icon::Gear,
                            if active { p.accent_hot } else { p.muted },
                        );
                    }
                    if status_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    let status_tip = format!(
                        "Control Hub ({MOD_KEY}+,) · Right-click for live GPU & Network telemetry"
                    );
                    let status_resp = status_resp.on_hover_text(status_tip);
                    if status_resp.secondary_clicked() {
                        let next = !state.show_status_popover;
                        state.close_transient_popovers();
                        state.show_status_popover = next;
                    } else if status_resp.clicked() {
                        if ui.input(|i| i.modifiers.shift) {
                            let next = !state.show_status_popover;
                            state.close_transient_popovers();
                            state.show_status_popover = next;
                        } else if state.show_settings_modal {
                            state.return_to_workspace();
                        } else {
                            state.open_settings_hub();
                        }
                    }

                    // Unread Automation Inbox Pill
                    if snap.unread_inbox_count > 0 {
                        let cnt_galley = egui::WidgetText::from(
                            egui::RichText::new(format!("{}", snap.unread_inbox_count))
                                .small()
                                .strong()
                                .color(p.accent_hot),
                        )
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Small,
                        );
                        let inb_w = (10.0 + 14.0 + 4.0 + cnt_galley.size().x + 10.0).ceil();
                        let (inb_rect, inbox_resp) =
                            ui.allocate_exact_size(egui::vec2(inb_w, 26.0), egui::Sense::click());
                        if ui.is_rect_visible(inb_rect) {
                            ui.painter().rect(
                                inb_rect,
                                CornerRadius::same(13),
                                if inbox_resp.hovered() {
                                    p.bg_hover
                                } else {
                                    p.bg_elev
                                },
                                Stroke::new(1.0_f32, p.border),
                                egui::StrokeKind::Inside,
                            );
                            draw_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    egui::pos2(inb_rect.left() + 16.0, inb_rect.center().y),
                                    egui::vec2(13.0, 13.0),
                                ),
                                Icon::Clock,
                                p.accent_hot,
                            );
                            ui.painter().galley(
                                egui::pos2(
                                    inb_rect.left() + 26.0,
                                    inb_rect.center().y - cnt_galley.size().y * 0.5,
                                ),
                                cnt_galley,
                                p.accent_hot,
                            );
                        }
                        if inbox_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if inbox_resp
                            .on_hover_text(format!(
                                "{} unread automation inbox report(s)",
                                snap.unread_inbox_count
                            ))
                            .clicked()
                        {
                            state.automations_sub_tab = AutomationsSubTab::Inbox;
                            state.open_settings(SettingsTab::Automations);
                        }
                    }

                    // Browser-style Download Progress Pill in top-right bar
                    if !snap.downloads.is_empty() {
                        let in_flight: Vec<&harness_models::DownloadJob> = snap
                            .downloads
                            .iter()
                            .filter(|d| {
                                matches!(
                                    d.status,
                                    harness_models::DownloadStatus::Downloading
                                        | harness_models::DownloadStatus::Verifying
                                        | harness_models::DownloadStatus::Queued
                                        | harness_models::DownloadStatus::Paused
                                )
                            })
                            .collect();
                        let (pill_label, pct, bar_col) = if !in_flight.is_empty() {
                            let got: u64 = in_flight.iter().map(|d| d.bytes_downloaded).sum();
                            let tot: u64 = in_flight.iter().map(|d| d.total_bytes).sum();
                            let pct_f = if tot > 0 {
                                (got as f32 / tot as f32).clamp(0.0, 1.0)
                            } else {
                                0.0
                            };
                            let total_mbps: f64 = in_flight
                                .iter()
                                .filter(|d| {
                                    matches!(
                                        d.status,
                                        harness_models::DownloadStatus::Downloading
                                    )
                                })
                                .map(|d| d.speed_mbps)
                                .sum();
                            let lbl = if dl_active_cnt > 0 {
                                if total_mbps > 0.05 {
                                    format!("{}% · {:.1} MB/s", (pct_f * 100.0).round() as u32, total_mbps)
                                } else if tot > 0 {
                                    format!("{}% ({dl_active_cnt})", (pct_f * 100.0).round() as u32)
                                } else {
                                    format!("Downloading ({dl_active_cnt})")
                                }
                            } else {
                                format!("Paused ({dl_paused_cnt}) · {}%", (pct_f * 100.0).round() as u32)
                            };
                            let col = if dl_active_cnt > 0 {
                                p.accent_hot
                            } else {
                                p.amber
                            };
                            (lbl, pct_f, col)
                        } else {
                            let done_cnt = snap
                                .downloads
                                .iter()
                                .filter(|d| {
                                    matches!(d.status, harness_models::DownloadStatus::Completed)
                                })
                                .count();
                            let lbl = if done_cnt > 0 {
                                format!("Downloads ({done_cnt})")
                            } else {
                                "Downloads".to_string()
                            };
                            (lbl, if done_cnt > 0 { 1.0 } else { 0.0 }, p.green)
                        };

                        let galley = egui::WidgetText::from(
                            egui::RichText::new(&pill_label).small().color(p.text),
                        )
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Small,
                        );
                        let pill_w = (galley.size().x + 30.0).clamp(90.0, 200.0).ceil();
                        let (pill_rect, pill_resp) =
                            ui.allocate_exact_size(egui::vec2(pill_w, 24.0), egui::Sense::click());
                        if ui.is_rect_visible(pill_rect) {
                            let active_open = state.show_downloads_popover;
                            let fill = if active_open || pill_resp.hovered() {
                                p.bg_hover
                            } else {
                                p.bg_elev
                            };
                            let stroke = if active_open || dl_active_cnt > 0 {
                                Stroke::new(1.0_f32, p.border_strong)
                            } else {
                                Stroke::new(1.0_f32, p.border)
                            };
                            ui.painter().rect(
                                pill_rect,
                                CornerRadius::same(12),
                                fill,
                                stroke,
                                egui::StrokeKind::Inside,
                            );
                            if pct > 0.0 {
                                let bar_h = 2.0;
                                let bar_bg = egui::Rect::from_min_max(
                                    egui::pos2(pill_rect.left() + 6.0, pill_rect.bottom() - bar_h - 1.5),
                                    egui::pos2(pill_rect.right() - 6.0, pill_rect.bottom() - 1.5),
                                );
                                let bar_fill = egui::Rect::from_min_max(
                                    bar_bg.min,
                                    egui::pos2(
                                        bar_bg.left() + bar_bg.width() * pct,
                                        bar_bg.bottom(),
                                    ),
                                );
                                ui.painter().rect_filled(bar_bg, CornerRadius::same(1), p.border);
                                ui.painter().rect_filled(bar_fill, CornerRadius::same(1), bar_col);
                            }
                            draw_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    egui::pos2(pill_rect.left() + 13.0, pill_rect.center().y - 1.0),
                                    egui::vec2(13.5, 13.5),
                                ),
                                Icon::Download,
                                if dl_active_cnt > 0 { p.accent_hot } else { p.muted },
                            );
                            ui.painter().galley(
                                egui::pos2(
                                    pill_rect.left() + 23.0,
                                    pill_rect.center().y - galley.size().y * 0.5 - 1.0,
                                ),
                                galley,
                                p.text,
                            );
                        }
                        if pill_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if pill_resp
                            .on_hover_text("Toggle Model Downloads manager")
                            .clicked()
                        {
                            let next = !state.show_downloads_popover;
                            state.close_transient_popovers();
                            state.show_downloads_popover = next;
                        }
                    }

                    // Remaining middle bar area: centered Ctrl+K Omni Pill + OS window drag spacers
                    let drag_w = ui.available_width().max(1.0);
                    let drag_h = ui.available_height().max(26.0);
                    let handle_bar_drag = |resp: &egui::Response| {
                        if resp.double_clicked() {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_max));
                        } else if resp.drag_started_by(egui::PointerButton::Primary)
                            || (resp.is_pointer_button_down_on()
                                && ctx.input(|i| {
                                    i.pointer.primary_down()
                                        && !i.pointer.button_double_clicked(egui::PointerButton::Primary)
                                        && i.pointer.delta().length_sq() > 0.0
                                }))
                        {
                            ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                        }
                    };

                    if drag_w >= 210.0 {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        let pill_w = (drag_w - 28.0).clamp(200.0, 276.0);
                        let avail_r = ui.available_rect_before_wrap().right();
                        let avail_l = avail_r - drag_w;
                        let screen_cx = ctx.screen_rect().center().x;
                        let desired_sw_right = (screen_cx + pill_w * 0.5)
                            .clamp(avail_l + pill_w + 8.0, (avail_r - 8.0).max(avail_l + pill_w + 8.0));
                        let side_drag = (avail_r - desired_sw_right).max(8.0);

                        let (_, right_drag) = ui.allocate_exact_size(
                            egui::vec2(side_drag, drag_h),
                            egui::Sense::click_and_drag(),
                        );
                        handle_bar_drag(&right_drag);

                        let (sw_rect, sw_resp) =
                            ui.allocate_exact_size(egui::vec2(pill_w, 28.0), egui::Sense::click());
                        if ui.is_rect_visible(sw_rect) {
                            let fill = if sw_resp.hovered() || state.show_cmd_palette {
                                p.bg_hover
                            } else {
                                p.bg_elev
                            };
                            ui.painter().rect(
                                sw_rect,
                                CornerRadius::same(14),
                                fill,
                                Stroke::new(1.0_f32, p.border),
                                egui::StrokeKind::Inside,
                            );
                            draw_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    egui::pos2(sw_rect.left() + 15.0, sw_rect.center().y),
                                    egui::vec2(12.5, 12.5),
                                ),
                                Icon::Search,
                                p.muted,
                            );
                            ui.painter().text(
                                egui::pos2(sw_rect.left() + 30.0, sw_rect.center().y),
                                egui::Align2::LEFT_CENTER,
                                "Jump or Run...",
                                egui::FontId::proportional(11.5),
                                p.muted,
                            );
                            ui.painter().text(
                                egui::pos2(sw_rect.right() - 14.0, sw_rect.center().y),
                                egui::Align2::RIGHT_CENTER,
                                format!("{MOD_KEY}+K"),
                                egui::FontId::monospace(10.5),
                                p.muted,
                            );
                        }
                        if sw_resp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        if sw_resp
                            .on_hover_text(format!("Quick Switcher & Command Palette ({MOD_KEY}+K)"))
                            .clicked()
                        {
                            state.show_cmd_palette = !state.show_cmd_palette;
                            if state.show_cmd_palette {
                                state.close_transient_popovers();
                            }
                        }

                        let left_drag_w = ui.available_width().max(1.0);
                        let (_, left_drag) = ui.allocate_exact_size(
                            egui::vec2(left_drag_w, drag_h),
                            egui::Sense::click_and_drag(),
                        );
                        handle_bar_drag(&left_drag);
                    } else {
                        let (_, drag_resp) = ui.allocate_exact_size(
                            egui::vec2(drag_w, drag_h),
                            egui::Sense::click_and_drag(),
                        );
                        handle_bar_drag(&drag_resp);
                    }
                },
            );
        });
    });

    // Browser-style anchored Downloads Popover under top-right pill
    if state.show_downloads_popover && !state.show_settings_modal {
        egui::Area::new(egui::Id::new("cinder_downloads_popover_area"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.bg_card)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(10))
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.set_width(360.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("Model Downloads")
                                    .strong()
                                    .color(p.text),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_button(ui, p, Icon::Close, false, "Close").clicked() {
                                    state.show_downloads_popover = false;
                                }
                                if ghost_button(ui, p, egui::RichText::new("Manage in Settings").small())
                                    .clicked()
                                {
                                    state.open_models_settings(ModelsSubTab::Hub);
                                    state.show_downloads_popover = false;
                                }
                            });
                        });
                        ui.add_space(6.0);
                        if snap.downloads.is_empty() {
                            ui.label(
                                egui::RichText::new("No active or recent downloads.")
                                    .small()
                                    .color(p.muted),
                            );
                        } else {
                            for (idx, dl) in snap.downloads.iter().take(6).enumerate() {
                                if idx > 0 {
                                    ui.add_space(6.0);
                                }
                                Frame::new()
                                    .fill(p.bg_elev)
                                    .stroke(Stroke::new(1.0_f32, p.border))
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        let w = ui.available_width();
                                        ui.set_width(w);
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(w, 22.0),
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.spacing_mut().item_spacing.x = 4.0;
                                                if matches!(
                                                    dl.status,
                                                    harness_models::DownloadStatus::Downloading
                                                        | harness_models::DownloadStatus::Queued
                                                        | harness_models::DownloadStatus::Paused
                                                        | harness_models::DownloadStatus::Failed
                                                ) && icon_button(
                                                    ui,
                                                    p,
                                                    Icon::Close,
                                                    false,
                                                    "Cancel & delete partial file",
                                                )
                                                .clicked()
                                                {
                                                    backend.cancel_hf_download(dl.id.clone());
                                                }
                                                match dl.status {
                                                    harness_models::DownloadStatus::Downloading
                                                    | harness_models::DownloadStatus::Queued => {
                                                        if icon_button(
                                                            ui,
                                                            p,
                                                            Icon::Pause,
                                                            false,
                                                            "Pause download",
                                                        )
                                                        .clicked()
                                                        {
                                                            backend.pause_hf_download(dl.id.clone());
                                                        }
                                                    }
                                                    harness_models::DownloadStatus::Paused
                                                    | harness_models::DownloadStatus::Failed
                                                    | harness_models::DownloadStatus::Cancelled => {
                                                        if icon_button(
                                                            ui,
                                                            p,
                                                            Icon::Play,
                                                            false,
                                                            "Resume download",
                                                        )
                                                        .clicked()
                                                        {
                                                            backend.resume_hf_download(dl.id.clone());
                                                        }
                                                    }
                                                    harness_models::DownloadStatus::Verifying
                                                    | harness_models::DownloadStatus::Completed => {}
                                                }
                                                ui.with_layout(
                                                    egui::Layout::left_to_right(egui::Align::Center),
                                                    |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(&dl.filename)
                                                                    .small()
                                                                    .strong()
                                                                    .color(p.text),
                                                            )
                                                            .truncate(),
                                                        );
                                                    },
                                                );
                                            },
                                        );
                                        ui.add_space(4.0);
                                        let pct = if dl.total_bytes > 0 {
                                            (dl.bytes_downloaded as f32 / dl.total_bytes as f32)
                                                .clamp(0.0, 1.0)
                                        } else {
                                            0.0
                                        };
                                        ui.add(egui::ProgressBar::new(pct));
                                        ui.add_space(3.0);
                                        let sub = match dl.status {
                                            harness_models::DownloadStatus::Downloading => {
                                                if dl.speed_mbps > 0.05 {
                                                    format!(
                                                        "{:.1} MB/s · {} / {}",
                                                        dl.speed_mbps,
                                                        fmt_bytes(dl.bytes_downloaded),
                                                        fmt_bytes(dl.total_bytes)
                                                    )
                                                } else {
                                                    format!(
                                                        "Downloading · {} / {}",
                                                        fmt_bytes(dl.bytes_downloaded),
                                                        fmt_bytes(dl.total_bytes)
                                                    )
                                                }
                                            }
                                            harness_models::DownloadStatus::Queued => {
                                                "Queued".into()
                                            }
                                            harness_models::DownloadStatus::Verifying => {
                                                "Verifying SHA-256...".into()
                                            }
                                            harness_models::DownloadStatus::Paused => format!(
                                                "Paused · {} / {}",
                                                fmt_bytes(dl.bytes_downloaded),
                                                fmt_bytes(dl.total_bytes)
                                            ),
                                            harness_models::DownloadStatus::Completed => format!(
                                                "Completed · {}",
                                                fmt_bytes(dl.bytes_downloaded)
                                            ),
                                            harness_models::DownloadStatus::Failed => {
                                                "Failed — click Play to resume".into()
                                            }
                                            harness_models::DownloadStatus::Cancelled => {
                                                "Cancelled".into()
                                            }
                                        };
                                        ui.label(
                                            egui::RichText::new(sub).small().color(p.muted),
                                        );
                                    });
                            }
                        }
                    });
            });
    }

    // Unified Telemetry / Forge / Downloads / Quota Popover anchored under top-right Status Capsule
    if state.show_status_popover && !state.show_settings_modal {
        egui::Area::new(egui::Id::new("cinder_status_popover_area"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::RIGHT_TOP, [-12.0, 48.0])
            .show(ctx, |ui| {
                Frame::new()
                    .fill(p.bg_elev)
                    .stroke(Stroke::new(1.0_f32, p.border_strong))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(340.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new("System & Forge Telemetry")
                                    .strong()
                                    .color(p.text),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_button(ui, p, Icon::Close, false, "Close").clicked() {
                                    state.show_status_popover = false;
                                }
                            });
                        });
                        ui.separator();

                        // Privacy Mode
                        ui.horizontal(|ui| {
                            let priv_col = if is_hybrid { p.amber } else { p.green };
                            let priv_title = if is_hybrid {
                                "Hybrid (Cloud + Local)"
                            } else {
                                "Strict Local Mode"
                            };
                            ui.label(egui::RichText::new("●").color(priv_col));
                            ui.label(egui::RichText::new(priv_title).strong());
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

                        ui.add_space(8.0);

                        // GPU VRAM & Forge Serving
                        let gpu = snap.hardware.gpus.first();
                        let vram_used = gpu.map(|g| g.vram_used_mb).unwrap_or(0);
                        let vram_tot = gpu.map(|g| g.vram_total_mb).unwrap_or(0).max(1);
                        let util_suffix = gpu
                            .and_then(|g| g.utilization_pct)
                            .map(|u| format!(" · {u}% GPU"))
                            .unwrap_or_default();
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(
                                    gpu.map(|g| g.name.as_str()).unwrap_or("GPU VRAM"),
                                )
                                .small()
                                .strong(),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_button(ui, p, Icon::Refresh, false, "Probe GPU & VRAM")
                                    .clicked()
                                {
                                    backend.refresh_state(true);
                                }
                                ui.label(
                                    egui::RichText::new(format!(
                                        "{:.1}/{:.1} GB{util_suffix}",
                                        vram_used as f32 / 1024.0,
                                        vram_tot as f32 / 1024.0
                                    ))
                                    .small()
                                    .color(p.muted),
                                );
                            });
                        });
                        ui.add(egui::ProgressBar::new(vram_used as f32 / vram_tot as f32));

                        if srv_running {
                            ui.horizontal(|ui| {
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Serving: {}",
                                        snap.server_status
                                            .model_name
                                            .as_deref()
                                            .unwrap_or("Local Model")
                                    ))
                                    .small()
                                    .color(p.accent_hot),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if danger_button(ui, p, "Quench").clicked() {
                                            backend.stop_all_local_models();
                                        }
                                    },
                                );
                            });
                        } else {
                            ui.label(
                                egui::RichText::new("Forge is cold — 0 resident local models.")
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
                                if ghost_button_with_icon(
                                    ui,
                                    p,
                                    egui::RichText::new("Token Monitor")
                                        .small()
                                        .color(p.accent_hot),
                                    Icon::ArrowRight,
                                    p.accent_hot,
                                    true,
                                )
                                .clicked()
                                {
                                    state.close_transient_popovers();
                                    state.show_token_monitor = true;
                                }
                            });
                        });

                        ui.separator();

                        // Engine & Downloads
                        let eng_lbl = if snap.engine_status.llama_server_installed {
                            "llama-server Ready"
                        } else {
                            "llama-server Not Installed"
                        };
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(eng_lbl).small().color(p.muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ghost_button(ui, p, egui::RichText::new("Local Forge ->").small())
                                    .clicked()
                                {
                                    state.open_models_settings(ModelsSubTab::Vault);
                                    state.show_status_popover = false;
                                }
                                if !snap.engine_status.llama_server_installed
                                    && secondary_button(ui, p, "Install CUDA").clicked()
                                {
                                    backend.install_engine("cuda".into());
                                }
                            });
                        });

                        if dl_active_cnt > 0 || !snap.downloads.is_empty() {
                            for dl in snap.downloads.iter().take(2) {
                                let pct = if dl.total_bytes > 0 {
                                    (dl.bytes_downloaded as f32 / dl.total_bytes as f32)
                                        .clamp(0.0, 1.0)
                                } else {
                                    0.0
                                };
                                ui.add(egui::ProgressBar::new(pct).text(format!(
                                    "{} ({}/{})",
                                    dl.filename,
                                    fmt_bytes(dl.bytes_downloaded),
                                    fmt_bytes(dl.total_bytes),
                                )));
                                if matches!(dl.status, harness_models::DownloadStatus::Downloading)
                                    && secondary_button(ui, p, "Cancel").clicked()
                                {
                                    backend.cancel_hf_download(dl.id.clone());
                                }
                            }
                        }

                        ui.separator();

                        // Cloud Quotas & Privacy Audit links
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(format!(
                                    "Cloud Quotas: {min_quota_pct}% daily"
                                ))
                                .small()
                                .color(p.muted),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ghost_button(ui, p, egui::RichText::new("Audit Log").small())
                                    .clicked()
                                {
                                    state.open_settings(SettingsTab::PrivacySecurity);
                                }
                                if ghost_button(ui, p, egui::RichText::new("Quotas").small())
                                    .clicked()
                                {
                                    state.open_models_settings(ModelsSubTab::Quotas);
                                    state.show_status_popover = false;
                                }
                            });
                        });
                    });
            });
    }
}

pub fn render_left_sidebar(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        ui.label("Loading...");
        return;
    };
    let active_sid = snap.settings.active_session_id.clone();
    let is_active_standalone = snap
        .active_session
        .as_ref()
        .map(|s| s.workspace_path.trim().is_empty())
        .unwrap_or(false);
    let is_hybrid = snap.privacy_audit.privacy_mode == PrivacyMode::Hybrid;
    let srv_running = snap.server_status.running;
    let dl_active = snap.downloads.iter().any(|d| {
        matches!(
            d.status,
            harness_models::DownloadStatus::Downloading
                | harness_models::DownloadStatus::Verifying
                | harness_models::DownloadStatus::Queued
        )
    });

    let footer_h = 36.0;

    Frame::new()
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            if let Some(next_sb) = segmented_control(
                ui,
                p,
                "sidebar_primary_tab",
                state.sidebar_tab,
                &[(SidebarTab::Chats, "Chats"), (SidebarTab::Files, "Files")],
            ) {
                state.sidebar_tab = next_sb;
            }
            ui.add_space(8.0);

            if state.sidebar_tab == SidebarTab::Files {
                let scroll_h = (ui.available_height() - footer_h - 4.0).max(80.0);
                crate::explorer::render_embedded_explorer(ui, state, backend, p, scroll_h);
                return;
            }

            // Full-width elevated "+ New Conversation" pill button
            let (pill_rect, pill_resp) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::click());
            if ui.is_rect_visible(pill_rect) {
                let fill = if pill_resp.hovered() {
                    p.bg_hover
                } else {
                    p.bg_card
                };
                ui.painter().rect(
                    pill_rect,
                    CornerRadius::same(7),
                    fill,
                    Stroke::new(1.0_f32, p.border),
                    egui::StrokeKind::Inside,
                );
                draw_icon(
                    ui.painter(),
                    egui::Rect::from_center_size(
                        egui::pos2(pill_rect.left() + 14.0, pill_rect.center().y),
                        egui::vec2(13.0, 13.0),
                    ),
                    Icon::Plus,
                    p.text,
                );
                ui.painter().text(
                    egui::pos2(pill_rect.left() + 28.0, pill_rect.center().y),
                    egui::Align2::LEFT_CENTER,
                    "New Conversation",
                    egui::FontId::proportional(p.base_font_size - 0.5),
                    p.text,
                );
            }
            if pill_resp.hovered() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
            }
            if pill_resp.clicked() {
                if is_active_standalone {
                    backend.create_standalone_session(None);
                } else {
                    backend.create_session(None, None);
                }
                state.return_to_workspace();
            }
            pill_resp.context_menu(|ui| {
                if ui.button("New One-Off Chat (No Project)").clicked() {
                    backend.create_standalone_session(None);
                    state.return_to_workspace();
                    ui.close_menu();
                }
                if ui.button("New Chat in Active Project").clicked() {
                    backend.create_session(None, None);
                    state.return_to_workspace();
                    ui.close_menu();
                }
            });

            ui.add_space(10.0);

            // Projects header with quiet Filter + New Folder icons
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if icon_button(
                        ui,
                        p,
                        Icon::NewFolder,
                        false,
                        "Open or Add Project Folder...",
                    )
                    .clicked()
                    {
                        backend.open_folder_picker(
                            FolderPickTarget::Workspace,
                            "Select Project Folder for Cinder",
                        );
                    }
                    if icon_button(
                        ui,
                        p,
                        Icon::Filter,
                        state.show_session_filter,
                        "Search projects, chats & messages (Ctrl+Shift+F)",
                    )
                    .clicked()
                    {
                        state.show_session_filter = !state.show_session_filter;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Projects")
                                    .size(11.5)
                                    .color(p.muted),
                            )
                            .truncate(),
                        );
                    });
                });
            });

            if state.show_session_filter {
                input_frame(p, false).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let clear_w = if state.session_filter.is_empty() { 0.0 } else { 20.0 };
                        ui.add(
                            egui::TextEdit::singleline(&mut state.session_filter)
                                .hint_text("Search chats & messages...")
                                .desired_width((ui.available_width() - clear_w).max(80.0))
                                .frame(false),
                        );
                        if !state.session_filter.is_empty()
                            && ghost_button(ui, p, egui::RichText::new("×").small()).clicked()
                        {
                            state.session_filter.clear();
                        }
                    });
                });
                ui.add_space(4.0);
            }

            let filter_q = state.session_filter.trim().to_ascii_lowercase();
            let archived_count = snap.sessions.iter().filter(|s| s.archived).count();
            if archived_count > 0 || state.show_archived_sessions {
                ui.horizontal(|ui| {
                    let pill_lbl = if state.show_archived_sessions {
                        format!("Viewing Archived ({archived_count}) ×")
                    } else {
                        format!("Archived ({archived_count})")
                    };
                    if ghost_button(
                        ui,
                        p,
                        egui::RichText::new(pill_lbl).small().color(
                            if state.show_archived_sessions {
                                p.accent_hot
                            } else {
                                p.muted
                            },
                        ),
                    )
                    .on_hover_text("Toggle archived conversations view")
                    .clicked()
                    {
                        state.show_archived_sessions = !state.show_archived_sessions;
                    }
                });
                ui.add_space(2.0);
            }
            let active_ws_norm = norm_path(&snap.settings.active_workspace_path);
            let known_ws_norms: HashSet<String> = snap
                .workspaces
                .iter()
                .map(|w| norm_path(&w.path))
                .collect();

            let scroll_h = (ui.available_height() - footer_h - 8.0).max(80.0);

            egui::ScrollArea::vertical()
                .id_salt("sidebar_projects_chats_scroll")
                .min_scrolled_height(scroll_h)
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut assigned = HashSet::new();
                    let mut any_search_hit = false;

                    let bm25_scores = rank_session_scores(&snap.sessions, &filter_q);

                    for ws in &snap.workspaces {
                        let ws_n = norm_path(&ws.path);
                        let is_active_ws = ws_n == active_ws_norm && !is_active_standalone;
                        let mut ws_sessions: Vec<(&crate::backend::SessionSummary, Option<String>)> = snap
                            .sessions
                            .iter()
                            .filter(|s| {
                                !s.workspace_path.trim().is_empty()
                                    && norm_path(&s.workspace_path) == ws_n
                                    && s.archived == state.show_archived_sessions
                            })
                            .filter_map(|s| {
                                assigned.insert(s.id.clone());
                                match_session_search(s, &ws.name, &filter_q)
                                    .map(|snip| (s, snip))
                            })
                            .collect();
                        if !filter_q.is_empty() {
                            ws_sessions.sort_by(|a, b| {
                                let sa = bm25_scores.get(&a.0.id).copied().unwrap_or(0.0);
                                let sb = bm25_scores.get(&b.0.id).copied().unwrap_or(0.0);
                                sb.partial_cmp(&sa)
                                    .unwrap_or(std::cmp::Ordering::Equal)
                                    .then_with(|| b.0.pinned.cmp(&a.0.pinned))
                                    .then_with(|| b.0.updated_at.cmp(&a.0.updated_at))
                            });
                        } else {
                            ws_sessions.sort_by(|a, b| {
                                b.0.pinned
                                    .cmp(&a.0.pinned)
                                    .then_with(|| b.0.updated_at.cmp(&a.0.updated_at))
                            });
                        }

                        let ws_name_matches = !filter_q.is_empty()
                            && ws.name.to_ascii_lowercase().contains(&filter_q);
                        if !filter_q.is_empty() && ws_sessions.is_empty() && !ws_name_matches {
                            continue;
                        }
                        if !filter_q.is_empty() {
                            any_search_hit = true;
                        }

                        let is_open =
                            state.expanded_projects.contains(&ws_n) || !filter_q.is_empty();
                        let (proj_resp, add_clicked) =
                            render_project_row(ui, p, is_active_ws, is_open, &ws.name);
                        if add_clicked {
                            state.expanded_projects.insert(ws_n.clone());
                            backend.create_session(None, Some(ws.path.clone()));
                            state.return_to_workspace();
                        } else if proj_resp.clicked() {
                            if is_open {
                                state.expanded_projects.remove(&ws_n);
                            } else {
                                state.expanded_projects.insert(ws_n.clone());
                            }
                            backend.select_workspace(ws.path.clone());
                        }

                        let ws_path_clone = ws.path.clone();
                        let ws_name_clone = ws.name.clone();
                        let can_remove = snap.workspaces.len() > 1;
                        proj_resp.context_menu(|ui| {
                            if ui.button("New Chat in Project").clicked() {
                                state.expanded_projects.insert(ws_n.clone());
                                backend.create_session(None, Some(ws_path_clone.clone()));
                                state.return_to_workspace();
                                ui.close_menu();
                            }
                            if ui.button("Set Active Project").clicked() {
                                backend.select_workspace(ws_path_clone.clone());
                                ui.close_menu();
                            }
                            ui.separator();
                            if ui.button("Reveal in Explorer").clicked() {
                                backend.reveal_entry(PathBuf::from(&ws_path_clone));
                                ui.close_menu();
                            }
                            if ui.button("Copy Project Path").clicked() {
                                copy_to_clipboard(ui.ctx(), &ws_path_clone);
                                state.set_toast(format!("Copied {ws_name_clone} path"), false);
                                ui.close_menu();
                            }
                            if ui
                                .add_enabled(
                                    can_remove,
                                    egui::Button::new(
                                        egui::RichText::new("Remove Project").color(p.red),
                                    ),
                                )
                                .clicked()
                            {
                                backend.remove_workspace(ws_path_clone.clone());
                                ui.close_menu();
                            }
                        });

                        if is_open {
                            let show_all = state.expanded_project_all.contains(&ws_n)
                                || !filter_q.is_empty();
                            let cap = if show_all { ws_sessions.len() } else { 6 };
                            let visible_sessions = &ws_sessions[..ws_sessions.len().min(cap)];
                            let row_w = ui.available_width();
                            let child_w = (row_w - 18.0).max(40.0);

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                ui.add_space(18.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(child_w, 0.0),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| {
                                        if visible_sessions.is_empty() {
                                            ui.label(
                                                egui::RichText::new("No chats yet")
                                                    .small()
                                                    .color(p.muted),
                                            );
                                        } else {
                                            for (s, snip) in visible_sessions {
                                                render_session_row(
                                                    ui,
                                                    state,
                                                    backend,
                                                    p,
                                                    s,
                                                    snip.as_deref(),
                                                    &active_sid,
                                                    &snap.workspaces,
                                                );
                                            }
                                        }
                                        if ws_sessions.len() > 6 && filter_q.is_empty() {
                                            let more_lbl =
                                                if show_all { "See less" } else { "See more" };
                                            let (m_rect, m_resp) = ui.allocate_exact_size(
                                                egui::vec2(ui.available_width(), 22.0),
                                                egui::Sense::click(),
                                            );
                                            if ui.is_rect_visible(m_rect) {
                                                ui.painter().text(
                                                    egui::pos2(m_rect.left() + 9.0, m_rect.center().y),
                                                    egui::Align2::LEFT_CENTER,
                                                    more_lbl,
                                                    egui::FontId::proportional(12.0),
                                                    if m_resp.hovered() { p.text } else { p.muted },
                                                );
                                            }
                                            if m_resp.hovered() {
                                                ui.ctx().set_cursor_icon(
                                                    egui::CursorIcon::PointingHand,
                                                );
                                            }
                                            if m_resp.clicked() {
                                                if show_all {
                                                    state.expanded_project_all.remove(&ws_n);
                                                } else {
                                                    state.expanded_project_all.insert(ws_n.clone());
                                                }
                                            }
                                        }
                                    },
                                );
                            });
                        }
                    }

                    // Always-visible dedicated segment for standalone / one-off conversations
                    let mut standalone_sessions: Vec<(&crate::backend::SessionSummary, Option<String>)> = snap
                        .sessions
                        .iter()
                        .filter(|s| {
                            let standalone_ws = s.workspace_path.trim().is_empty()
                                || !known_ws_norms.contains(&norm_path(&s.workspace_path));
                            standalone_ws
                                && !assigned.contains(&s.id)
                                && s.archived == state.show_archived_sessions
                        })
                        .filter_map(|s| {
                            match_session_search(s, "", &filter_q).map(|snip| (s, snip))
                        })
                        .collect();
                    if !filter_q.is_empty() {
                        standalone_sessions.sort_by(|a, b| {
                            let sa = bm25_scores.get(&a.0.id).copied().unwrap_or(0.0);
                            let sb = bm25_scores.get(&b.0.id).copied().unwrap_or(0.0);
                            sb.partial_cmp(&sa)
                                .unwrap_or(std::cmp::Ordering::Equal)
                                .then_with(|| b.0.pinned.cmp(&a.0.pinned))
                                .then_with(|| b.0.updated_at.cmp(&a.0.updated_at))
                        });
                    } else {
                        standalone_sessions.sort_by(|a, b| {
                            b.0.pinned
                                .cmp(&a.0.pinned)
                                .then_with(|| b.0.updated_at.cmp(&a.0.updated_at))
                        });
                    }

                    if !standalone_sessions.is_empty() && !filter_q.is_empty() {
                        any_search_hit = true;
                    }

                    if filter_q.is_empty() || !standalone_sessions.is_empty() {
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if icon_button(
                                    ui,
                                    p,
                                    Icon::Plus,
                                    false,
                                    "New One-Off Conversation (Not in any Project)",
                                )
                                .clicked()
                                {
                                    backend.create_standalone_session(None);
                                    state.return_to_workspace();
                                }
                                ui.with_layout(
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        ui.add_space(4.0);
                                        ui.add(
                                            egui::Label::new(
                                                egui::RichText::new("Conversations")
                                                    .size(11.5)
                                                    .color(p.muted),
                                            )
                                            .truncate(),
                                        );
                                    },
                                );
                            });
                        });

                        if standalone_sessions.is_empty() {
                            if ghost_button(
                                ui,
                                p,
                                egui::RichText::new("Start a one-off chat...")
                                    .small()
                                    .color(p.muted),
                            )
                            .clicked()
                            {
                                backend.create_standalone_session(None);
                                state.return_to_workspace();
                            }
                        } else {
                            for (s, snip) in standalone_sessions {
                                render_session_row(
                                    ui,
                                    state,
                                    backend,
                                    p,
                                    s,
                                    snip.as_deref(),
                                    &active_sid,
                                    &snap.workspaces,
                                );
                            }
                        }
                    }

                    if !filter_q.is_empty() && !any_search_hit {
                        ui.add_space(8.0);
                        ui.label(
                            egui::RichText::new("No matching chats or messages.")
                                .small()
                                .color(p.muted),
                        );
                    }
                });
        });

    // Clean pinned bottom footer (right-to-left outer layout guarantees zero overlap at narrow widths)
    let foot_rect = egui::Rect::from_min_size(
        egui::pos2(ui.max_rect().left(), ui.max_rect().bottom() - footer_h),
        egui::vec2(ui.max_rect().width(), footer_h),
    );
    let unread_inbox = state
        .snap
        .as_ref()
        .map(|s| s.unread_inbox_count)
        .unwrap_or(0);
    render_sidebar_footer(
        ui,
        foot_rect,
        state,
        p,
        is_hybrid,
        srv_running,
        dl_active,
        unread_inbox,
    );
}

#[allow(clippy::too_many_arguments)]
fn render_sidebar_footer(
    ui: &mut egui::Ui,
    foot_rect: egui::Rect,
    state: &mut GuiState,
    p: &CinderPalette,
    is_hybrid: bool,
    srv_running: bool,
    dl_active: bool,
    unread_inbox: usize,
) -> (egui::Rect, egui::Rect, egui::Rect) {
    let mut settings_rect = egui::Rect::NOTHING;
    let mut auto_rect = egui::Rect::NOTHING;
    let mut mode_rect = egui::Rect::NOTHING;

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(foot_rect.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let dot_col = if is_hybrid { p.amber } else { p.green };
            let lbl = if is_hybrid { "● Hybrid" } else { "● Local" };
            let live_suffix = if srv_running && dl_active {
                " · Serving & Downloading"
            } else if srv_running {
                " · Local Server Active"
            } else if dl_active {
                " · Download Active"
            } else {
                ""
            };
            let tip = if is_hybrid {
                format!("Network Mode: Hybrid (Cloud + Local){live_suffix} — click for live VRAM & Telemetry")
            } else {
                format!("Network Mode: Strict Local (Offline Only){live_suffix} — click for live VRAM & Telemetry")
            };
            let mode_resp = ghost_button(ui, p, egui::RichText::new(lbl).small().color(dot_col))
                .on_hover_text(tip);
            mode_rect = mode_resp.rect;
            if srv_running || dl_active {
                let badge_pos = egui::pos2(mode_rect.left() + 8.5, mode_rect.center().y);
                ui.painter().circle_stroke(
                    badge_pos,
                    5.2,
                    Stroke::new(1.1_f32, dot_col.linear_multiply(0.7)),
                );
            }
            if mode_resp.clicked() {
                let next = !state.show_status_popover;
                state.close_transient_popovers();
                state.show_status_popover = next;
            }

            let left_w = ui.available_width().max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 26.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (s_rect, s_resp) =
                        ui.allocate_exact_size(egui::vec2(76.0, 26.0), egui::Sense::click());
                    settings_rect = s_rect;
                    if ui.is_rect_visible(s_rect) {
                        if s_resp.hovered() {
                            ui.painter()
                                .rect_filled(s_rect, CornerRadius::same(6), p.bg_hover);
                        }
                        let col = if s_resp.hovered() { p.text } else { p.muted };
                        draw_icon(
                            ui.painter(),
                            egui::Rect::from_center_size(
                                egui::pos2(s_rect.left() + 12.0, s_rect.center().y),
                                egui::vec2(14.0, 14.0),
                            ),
                            Icon::Gear,
                            col,
                        );
                        ui.painter().text(
                            egui::pos2(s_rect.left() + 24.0, s_rect.center().y),
                            egui::Align2::LEFT_CENTER,
                            "Settings",
                            egui::FontId::proportional(p.base_font_size - 0.5),
                            col,
                        );
                    }
                    if s_resp.hovered() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    }
                    if s_resp.on_hover_text("Control Hub & Settings (Ctrl+,)").clicked() {
                        state.open_settings_hub();
                    }

                    let auto_tip = if unread_inbox > 0 {
                        format!("Automations & Inbox ({unread_inbox} unread)")
                    } else {
                        "Automations, Schedules & Inbox".into()
                    };
                    let auto_resp = icon_button(ui, p, Icon::Clock, unread_inbox > 0, &auto_tip);
                    auto_rect = auto_resp.rect;
                    if auto_resp.clicked() {
                        if unread_inbox > 0 {
                            state.automations_sub_tab = crate::app_state::AutomationsSubTab::Inbox;
                        }
                        state.open_settings(SettingsTab::Automations);
                    }
                    if unread_inbox > 0 {
                        crate::theme::badge(
                            ui,
                            &unread_inbox.to_string(),
                            p.accent_hot,
                            p.bg_card,
                        );
                    }
                },
            );
        },
    );

    (settings_rect, auto_rect, mode_rect)
}

fn render_project_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    is_active: bool,
    is_open: bool,
    name: &str,
) -> (egui::Response, bool) {
    let total_w = ui.available_width();
    let plus_w = 24.0;
    let main_w = (total_w - plus_w).max(40.0);

    let mut add_clicked = false;
    let res = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let (main_rect, main_resp) =
            ui.allocate_exact_size(egui::vec2(main_w, 26.0), egui::Sense::click());
        let (plus_rect, plus_resp) =
            ui.allocate_exact_size(egui::vec2(plus_w, 26.0), egui::Sense::click());

        let row_rect = main_rect.union(plus_rect);
        let row_hovered = main_resp.hovered() || plus_resp.hovered();
        if ui.is_rect_visible(row_rect) {
            if row_hovered {
                ui.painter()
                    .rect_filled(row_rect, CornerRadius::same(7), p.bg_hover);
            }

            let fg = if is_active || row_hovered {
                p.text
            } else {
                p.muted
            };
            let folder_icon = if is_open {
                Icon::FolderOpen
            } else {
                Icon::Folder
            };
            draw_icon(
                ui.painter(),
                egui::Rect::from_center_size(
                    egui::pos2(main_rect.left() + 11.0, main_rect.center().y),
                    egui::vec2(13.5, 13.5),
                ),
                folder_icon,
                fg,
            );

            let mut rt = egui::RichText::new(name);
            if is_active {
                rt = rt.strong();
            }
            let title_galley = egui::WidgetText::from(rt).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (main_rect.width() - 28.0).max(20.0),
                egui::TextStyle::Button,
            );
            ui.painter().galley(
                egui::pos2(
                    main_rect.left() + 26.0,
                    main_rect.center().y - title_galley.size().y * 0.5,
                ),
                title_galley,
                fg,
            );

            if row_hovered {
                let plus_col = if plus_resp.hovered() {
                    p.accent_hot
                } else {
                    p.text
                };
                draw_icon(
                    ui.painter(),
                    egui::Rect::from_center_size(plus_rect.center(), egui::vec2(12.0, 12.0)),
                    Icon::Plus,
                    plus_col,
                );
            }
        }

        if row_hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let plus_tipped = plus_resp.on_hover_text(format!("New Chat in {name}"));
        if plus_tipped.clicked() {
            add_clicked = true;
        }
        main_resp
    });
    (res.inner, add_clicked)
}

fn extract_search_snippet(text: &str, match_start_byte: usize, match_len: usize) -> String {
    let mut start = match_start_byte.min(text.len());
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    let mut back_chars = 0usize;
    let mut slice_start = start;
    for (idx, _) in text[..start].char_indices().rev() {
        slice_start = idx;
        back_chars += 1;
        if back_chars >= 20 {
            break;
        }
    }

    let mut end = (match_start_byte + match_len).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let mut fwd_chars = 0usize;
    let mut slice_end = end;
    for (rel_idx, ch) in text[end..].char_indices() {
        slice_end = end + rel_idx + ch.len_utf8();
        fwd_chars += 1;
        if fwd_chars >= 44 {
            break;
        }
    }

    let collapsed = text[slice_start..slice_end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = String::new();
    if slice_start > 0 {
        out.push('…');
    }
    out.push_str(&collapsed);
    if slice_end < text.len() {
        out.push('…');
    }
    out
}

pub(crate) fn rank_session_scores(
    sessions: &[crate::backend::SessionSummary],
    filter_q: &str,
) -> std::collections::HashMap<String, f64> {
    let mut out = std::collections::HashMap::new();
    let q = filter_q.trim().to_ascii_lowercase();
    if q.is_empty() || sessions.is_empty() {
        return out;
    }
    let q_terms = harness_tools::rag::tokenize(&q);
    if q_terms.is_empty() {
        return out;
    }

    let mut docs: Vec<(&str, std::collections::HashMap<String, usize>, usize, bool)> = Vec::new();
    let mut total_len = 0usize;
    let mut df: std::collections::HashMap<String, usize> = std::collections::HashMap::new();

    for s in sessions {
        let mut tf: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut dlen = 0usize;
        for t in harness_tools::rag::tokenize(&s.title) {
            *tf.entry(t).or_insert(0) += 3;
            dlen += 3;
        }
        for m in &s.message_texts {
            for t in harness_tools::rag::tokenize(m) {
                *tf.entry(t).or_insert(0) += 1;
                dlen += 1;
            }
        }
        for qt in &q_terms {
            if tf.contains_key(qt) {
                *df.entry(qt.clone()).or_insert(0) += 1;
            }
        }
        total_len += dlen.max(1);
        let title_hit = s.title.to_ascii_lowercase().contains(&q);
        docs.push((s.id.as_str(), tf, dlen.max(1), title_hit));
    }

    let n_docs = docs.len() as f64;
    let avg_len = (total_len as f64 / n_docs).max(1.0);
    let k1 = 1.5_f64;
    let b = 0.75_f64;

    for (sid, tf, dlen, title_hit) in docs {
        let mut score = if title_hit { 2.0 } else { 0.0 };
        for qt in &q_terms {
            let f = *tf.get(qt).unwrap_or(&0) as f64;
            if f > 0.0 {
                let d_freq = *df.get(qt).unwrap_or(&1) as f64;
                let idf = ((n_docs - d_freq + 0.5) / (d_freq + 0.5) + 1.0).ln().max(0.1);
                let denom = f + k1 * (1.0 - b + b * (dlen as f64 / avg_len));
                score += idf * (f * (k1 + 1.0) / denom);
            }
        }
        out.insert(sid.to_string(), score);
    }
    out
}

pub(crate) fn match_session_search(
    s: &crate::backend::SessionSummary,
    ws_name: &str,
    query_lower: &str,
) -> Option<Option<String>> {
    if query_lower.is_empty() {
        return Some(None);
    }
    if s.title.to_ascii_lowercase().contains(query_lower)
        || (!ws_name.is_empty() && ws_name.to_ascii_lowercase().contains(query_lower))
    {
        return Some(None);
    }
    for msg in &s.message_texts {
        let lower = msg.to_ascii_lowercase();
        if let Some(pos) = lower.find(query_lower) {
            return Some(Some(extract_search_snippet(msg, pos, query_lower.len())));
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn render_session_row(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
    s: &crate::backend::SessionSummary,
    match_snippet: Option<&str>,
    active_sid: &str,
    workspaces: &[WorkspaceEntry],
) {
    let is_current = s.id == active_sid;
    let is_active_chat = is_current && !state.show_settings_modal;
    let age = fmt_rel_age(s.updated_at);
    let (live_active, live_sid) = state
        .snap
        .as_ref()
        .map(|sn| (sn.live_activity.active, sn.live_activity.session_id.clone()))
        .unwrap_or((false, None));
    let is_working = (live_active && live_sid.as_deref() == Some(s.id.as_str()))
        || (state.is_generating && live_sid.as_deref().unwrap_or(active_sid) == s.id);

    let row_h = if match_snippet.is_some() { 40.0 } else { 26.0 };
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if is_active_chat {
            p.bg_card
        } else if is_working {
            p.bg_elev
        } else if resp.hovered() {
            p.bg_hover
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(7), fill);
        }
        if is_working {
            let pulse = ((ui.input(|i| i.time) as f32) * 3.4).sin() * 0.5 + 0.5;
            let a = (150.0 + pulse * 105.0) as u8;
            let tick_col =
                Color32::from_rgba_unmultiplied(p.accent_hot.r(), p.accent_hot.g(), p.accent_hot.b(), a);
            let tick = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 2.0, rect.top() + 5.0),
                egui::vec2(2.0, rect.height() - 10.0),
            );
            ui.painter()
                .rect_filled(tick, CornerRadius::same(1), tick_col);
        }

        let top_y = if match_snippet.is_some() {
            rect.top() + 12.0
        } else {
            rect.center().y
        };
        let age_galley =
            ui.painter()
                .layout_no_wrap(age, egui::FontId::proportional(11.0), p.muted);
        let right_reserve = if is_working {
            28.0
        } else {
            age_galley.size().x + 22.0
        };
        let max_title_w = (rect.width() - right_reserve).max(20.0);
        let fg = if is_active_chat || is_working || resp.hovered() {
            p.text
        } else {
            p.muted
        };
        let title_str = if s.pinned {
            format!("* {}", s.title)
        } else {
            s.title.clone()
        };
        let title_galley = egui::WidgetText::from(title_str.as_str()).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            max_title_w,
            egui::TextStyle::Button,
        );
        ui.painter().galley(
            egui::pos2(rect.left() + 9.0, top_y - title_galley.size().y * 0.5),
            title_galley,
            fg,
        );
        if let Some(snip) = match_snippet {
            let snip_galley = egui::WidgetText::from(
                egui::RichText::new(snip).size(11.0).color(p.muted),
            )
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                (rect.width() - 18.0).max(20.0),
                egui::TextStyle::Small,
            );
            ui.painter().galley(
                egui::pos2(rect.left() + 9.0, rect.top() + 22.0),
                snip_galley,
                p.muted,
            );
        }
        if is_working {
            draw_working_indicator(
                ui,
                egui::pos2(rect.right() - 12.5, top_y),
                4.6,
                p,
            );
        } else {
            ui.painter().galley(
                egui::pos2(
                    rect.right() - age_galley.size().x - 8.0,
                    top_y - age_galley.size().y * 0.5,
                ),
                age_galley,
                p.muted,
            );
        }
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if resp.clicked() {
        backend.select_session(s.id.clone());
        state.record_session_nav(s.id.clone());
        state.return_to_workspace();
    }

    let sid = s.id.clone();
    let stitle = s.title.clone();
    let s_pinned = s.pinned;
    let s_archived = s.archived;
    let is_cur_standalone = s.workspace_path.trim().is_empty();
    let cur_ws_norm = norm_path(&s.workspace_path);
    resp.context_menu(|ui| {
        if ui.button("Open Conversation").clicked() {
            backend.select_session(sid.clone());
            state.record_session_nav(sid.clone());
            state.return_to_workspace();
            ui.close_menu();
        }
        if ui
            .button(if s_pinned {
                "Unpin Conversation"
            } else {
                "Pin Conversation"
            })
            .clicked()
        {
            backend.toggle_session_pinned(sid.clone());
            ui.close_menu();
        }
        if ui
            .button(if s_archived {
                "Unarchive Conversation"
            } else {
                "Archive Conversation"
            })
            .clicked()
        {
            backend.set_session_archived(sid.clone(), !s_archived);
            ui.close_menu();
        }
        if ui.button("Export as Markdown (.md)").clicked() {
            backend.export_session_markdown(sid.clone());
            ui.close_menu();
        }
        if ui.button("Rename Conversation...").clicked() {
            state.prompt_modal = PromptModal::RenameSession {
                session_id: sid.clone(),
                title: stitle.clone(),
            };
            ui.close_menu();
        }
        ui.menu_button("Move to Project", |ui| {
            if ui
                .selectable_label(is_cur_standalone, "Standalone (No Project)")
                .clicked()
            {
                backend.move_session_to_workspace(sid.clone(), None);
                ui.close_menu();
            }
            if !workspaces.is_empty() {
                ui.separator();
            }
            for ws in workspaces {
                let selected = !is_cur_standalone && norm_path(&ws.path) == cur_ws_norm;
                if ui.selectable_label(selected, &ws.name).clicked() {
                    backend.move_session_to_workspace(sid.clone(), Some(ws.path.clone()));
                    ui.close_menu();
                }
            }
        });
        ui.separator();
        if ui
            .button(egui::RichText::new("Delete Conversation").color(p.red))
            .clicked()
        {
            backend.delete_session(sid.clone());
            ui.close_menu();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_session_search_matches_titles_workspaces_and_utf8_message_snippets() {
        let mk_summary = |title: &str, msgs: Vec<&str>| crate::backend::SessionSummary {
            id: "s1".into(),
            title: title.into(),
            workspace_path: "C:/ws/Cinder".into(),
            mode: harness_store::AgentMode::Auto,
            message_count: msgs.len(),
            updated_at: chrono::Utc::now(),
            message_texts: msgs.into_iter().map(String::from).collect(),
            pinned: false,
            archived: false,
            estimated_cost_usd: 0.0,
        };

        let s_title = mk_summary("Fix Cargo Build", vec!["hello"]);
        assert_eq!(match_session_search(&s_title, "Cinder", "cargo"), Some(None));
        assert_eq!(match_session_search(&s_title, "Cinder", "cinder"), Some(None));

        let s_msg = mk_summary(
            "Evening check-in",
            vec!["We configured UTF-8 café routing for OpenRouter fallback chains reliably."],
        );
        let hit = match_session_search(&s_msg, "Proj", "openrouter");
        let snip = hit.expect("should match body").expect("should return snippet");
        assert!(snip.contains("OpenRouter"));

        assert_eq!(match_session_search(&s_msg, "Proj", "nonexistent_xyz"), None);
    }

    #[test]
    fn bm25_session_ranking_orders_higher_relevance_first() {
        let now = chrono::Utc::now();
        let weak = crate::backend::SessionSummary {
            id: "weak".into(),
            title: "Misc cleanup".into(),
            workspace_path: String::new(),
            mode: harness_store::AgentMode::Auto,
            message_count: 1,
            updated_at: now,
            message_texts: vec!["One passing mention of tokio." .into()],
            pinned: false,
            archived: false,
            estimated_cost_usd: 0.0,
        };
        let strong = crate::backend::SessionSummary {
            id: "strong".into(),
            title: "Tokio Scheduler Fix".into(),
            workspace_path: String::new(),
            mode: harness_store::AgentMode::Auto,
            message_count: 2,
            updated_at: now,
            message_texts: vec!["Deep tokio runtime scheduler fix verified with tokio tests.".into()],
            pinned: false,
            archived: false,
            estimated_cost_usd: 0.0,
        };
        let scores = rank_session_scores(&[weak, strong], "tokio scheduler");
        assert!(scores["strong"] > scores["weak"]);
    }

    #[test]
    fn sidebar_footer_has_zero_overlap_at_narrow_width() {
        let ctx = egui::Context::default();
        let mut st = GuiState::new();
        let ui_cfg = harness_store::UiCustomization::default();
        let p = CinderPalette::from_ui(&ui_cfg);
        let mut rects = (egui::Rect::NOTHING, egui::Rect::NOTHING, egui::Rect::NOTHING);

        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(240.0, 200.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let foot_rect = egui::Rect::from_min_size(
                    egui::pos2(0.0, 160.0),
                    egui::vec2(240.0, 36.0),
                );
                rects = render_sidebar_footer(ui, foot_rect, &mut st, &p, true, true, true, 3);
            });
        });

        let (settings_rect, auto_rect, mode_rect) = rects;
        assert!(
            !settings_rect.intersects(mode_rect),
            "Settings {settings_rect:?} should not overlap Mode pill {mode_rect:?}"
        );
        assert!(
            !auto_rect.intersects(mode_rect),
            "Automations clock {auto_rect:?} should not overlap Mode pill {mode_rect:?}"
        );
        assert!(
            auto_rect.right() < mode_rect.left(),
            "Expected left controls (right={}) strictly left of mode pill (left={})",
            auto_rect.right(),
            mode_rect.left()
        );
    }
}

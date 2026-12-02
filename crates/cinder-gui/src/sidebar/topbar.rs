use crate::app_state::{
    fmt_bytes, norm_path, AutomationsSubTab, GuiState, ModelsSubTab, SettingsTab,
};
use crate::backend::{BackendHandle, FolderPickTarget};
use crate::icons::{draw_icon, icon_button, icon_button_enabled, Icon};
use crate::theme::{
    copy_to_clipboard, draw_cinder_flame, draw_cinder_orb_animated, floating_pill_frame,
    ghost_button, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_net::PrivacyMode;
use harness_store::StudyPosture;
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
    let _srv_running = snap.server_status.running;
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

    let _min_quota_pct = snap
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
                        let active = state.show_token_monitor || state.detached_monitor;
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
                        "Telemetry Dashboard (Context, Tokens, Credits, GPU & Privacy) · Right-click for Control Hub ({MOD_KEY}+,)"
                    );
                    let status_resp = status_resp.on_hover_text(status_tip);
                    if status_resp.secondary_clicked() {
                        if state.show_settings_modal {
                            state.return_to_workspace();
                        } else {
                            state.open_settings_hub();
                        }
                    } else if status_resp.clicked() {
                        if state.detached_monitor {
                            state.dock_monitor();
                            state.show_token_monitor = true;
                        } else {
                            let next = !state.show_token_monitor;
                            state.close_transient_popovers();
                            state.show_token_monitor = next;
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

    // Unified Telemetry Dashboard is rendered globally via `chat::token_monitor::render_dashboard_drawer`.
}


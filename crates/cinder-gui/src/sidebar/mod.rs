mod topbar;
pub use topbar::render_topbar;

use crate::app_state::{fmt_rel_age, norm_path, GuiState, PromptModal, SettingsTab, SidebarTab};
use crate::backend::{BackendHandle, FolderPickTarget};
use crate::icons::{draw_icon, icon_button, Icon};
use crate::theme::{
    copy_to_clipboard, draw_working_indicator, ghost_button, input_frame, segmented_control,
    CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use harness_net::PrivacyMode;
use harness_store::WorkspaceEntry;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;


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
    _is_hybrid: bool,
    _srv_running: bool,
    _dl_active: bool,
    unread_inbox: usize,
) -> (egui::Rect, egui::Rect, egui::Rect) {
    let mut settings_rect = egui::Rect::NOTHING;
    let mut auto_rect = egui::Rect::NOTHING;
    let mode_rect = egui::Rect::NOTHING;

    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(foot_rect.shrink2(egui::vec2(8.0, 0.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if unread_inbox > 0 {
                crate::theme::badge(
                    ui,
                    &unread_inbox.to_string(),
                    p.accent_hot,
                    p.bg_card,
                );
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

            let left_w = ui.available_width().max(40.0);
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 26.0),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let (s_rect, s_resp) =
                        ui.allocate_exact_size(egui::vec2(80.0, 26.0), egui::Sense::click());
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

        let (settings_rect, auto_rect, _mode_rect) = rects;
        assert!(
            !settings_rect.intersects(auto_rect),
            "Settings {settings_rect:?} should not overlap Automations {auto_rect:?}"
        );
        assert!(
            settings_rect.right() < auto_rect.left(),
            "Expected Settings (right={}) strictly left of Automations (left={})",
            settings_rect.right(),
            auto_rect.left()
        );
    }
}

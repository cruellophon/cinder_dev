use crate::app_state::{GuiState, MarkdownViewMode, PromptModal, StageTab};
use crate::backend::BackendHandle;
use crate::icons::Icon;
use crate::markdown::{highlight_code_job, render_markdown};
use crate::theme::{
    badge, copy_to_clipboard, empty_state_block, ghost_button, input_frame, primary_button,
    secondary_button, segmented_control, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use std::sync::Arc;

pub fn render_editor_view(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    if !state.editor_tabs.is_empty() {
        ui.horizontal_wrapped(|ui| {
            let mut close_idx = None;
            let mut next_active = None;
            for (idx, tab) in state.editor_tabs.iter().enumerate() {
                let is_active = state.active_tab_path.as_deref() == Some(&tab.rel_path);
                let name = tab
                    .rel_path
                    .split('/')
                    .next_back()
                    .unwrap_or(&tab.rel_path);
                let title = if tab.is_dirty() {
                    format!("{name} *")
                } else {
                    name.to_string()
                };
                Frame::new()
                    .fill(if is_active {
                        p.bg_card
                    } else {
                        Color32::TRANSPARENT
                    })
                    .stroke(if is_active {
                        Stroke::new(1.0_f32, p.border_strong)
                    } else {
                        Stroke::NONE
                    })
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(8, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let lbl_col = if is_active { p.text } else { p.muted };
                            if ui
                                .add(
                                    egui::Label::new(egui::RichText::new(&title).color(lbl_col))
                                        .wrap_mode(egui::TextWrapMode::Extend)
                                        .sense(egui::Sense::click()),
                                )
                                .clicked()
                            {
                                next_active = Some(tab.rel_path.clone());
                            }
                            if ghost_button(ui, p, egui::RichText::new("×").small()).clicked() {
                                close_idx = Some(idx);
                            }
                        });
                    });
            }
            if let Some(p_act) = next_active {
                state.active_tab_path = Some(p_act);
            }
            if let Some(cidx) = close_idx {
                if state.editor_tabs[cidx].is_dirty() {
                    let rp = state.editor_tabs[cidx].rel_path.clone();
                    state.prompt_modal = PromptModal::ConfirmCloseDirtyTab {
                        tab_idx: cidx,
                        rel_path: rp,
                    };
                } else {
                    let removed = state.editor_tabs.remove(cidx);
                    if state.active_tab_path.as_deref() == Some(&removed.rel_path) {
                        state.active_tab_path = state.editor_tabs.last().map(|t| t.rel_path.clone());
                    }
                }
            }
        });
        ui.separator();
    }

    let term_reserve = if state.show_terminal {
        state.terminal_height + 16.0
    } else {
        0.0
    };
    let editor_avail_h = (ui.available_height() - term_reserve).max(160.0);

    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), editor_avail_h),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            let active_idx = state
                .active_tab_path
                .as_ref()
                .and_then(|ap| state.editor_tabs.iter().position(|t| &t.rel_path == ap));

            if let Some(idx) = active_idx {
                let rel_path = state.editor_tabs[idx].rel_path.clone();
                let abs_path = state.editor_tabs[idx].abs_path.clone();
                let kind = state.editor_tabs[idx].kind.clone();
                let is_dirty = state.editor_tabs[idx].is_dirty();
                let mut md_mode = state.editor_tabs[idx].md_mode;
                let is_markdown = {
                    let lower = rel_path.to_ascii_lowercase();
                    lower.ends_with(".md") || lower.ends_with(".markdown")
                };

                let vault_note_meta = if is_markdown {
                    state
                        .snap
                        .as_ref()
                        .and_then(|s| s.vault.notes.iter().find(|n| n.rel_path == rel_path))
                        .cloned()
                } else {
                    None
                };
                let backlink_cnt = vault_note_meta
                    .as_ref()
                    .map(|n| n.backlinks.len())
                    .unwrap_or(0);

                // Toolbar
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.0, 4.0);
                    ui.label(egui::RichText::new(&rel_path).monospace().color(p.muted));
                    if let Some((ref jp, jl, ts)) = state.editor_jump_highlight {
                        if jp == &rel_path && ts.elapsed().as_secs_f32() < 3.0 {
                            badge(ui, &format!("Line {jl}"), p.accent_hot, p.bg_card);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 5.0;
                        if kind == "text" {
                            let save_clicked = if is_dirty {
                                primary_button(ui, p, "Save (Ctrl+S)").clicked()
                            } else {
                                secondary_button(ui, p, "Save (Ctrl+S)").clicked()
                            };
                            if save_clicked {
                                let txt = state.editor_tabs[idx].content.clone();
                                state.editor_tabs[idx].saved_content = txt.clone();
                                backend.save_workspace_file(rel_path.clone(), txt);
                            }
                            if is_markdown {
                                if let Some(next_mode) = segmented_control(
                                    ui,
                                    p,
                                    "md_mode_ctrl",
                                    md_mode,
                                    &[
                                        (MarkdownViewMode::Source, "Source"),
                                        (MarkdownViewMode::SplitLive, "Split"),
                                        (MarkdownViewMode::Reading, "Reading"),
                                    ],
                                ) {
                                    md_mode = next_mode;
                                    state.editor_tabs[idx].md_mode = next_mode;
                                }
                                let bl_lbl = if backlink_cnt > 0 {
                                    format!("Links ({backlink_cnt})")
                                } else {
                                    "Outline".into()
                                };
                                let bl_clicked = if state.show_md_inspector {
                                    primary_button(ui, p, &bl_lbl).clicked()
                                } else {
                                    secondary_button(ui, p, &bl_lbl).clicked()
                                };
                                if bl_clicked {
                                    state.show_md_inspector = !state.show_md_inspector;
                                }
                                if secondary_button(ui, p, "Graph").clicked() {
                                    state.open_stage_tab(StageTab::Graph);
                                }
                            }
                            if secondary_button(ui, p, "Find (Ctrl+F)").clicked() {
                                state.editor_find_open = !state.editor_find_open;
                            }
                            let lines_clicked = if state.editor_line_numbers {
                                primary_button(ui, p, "# Lines").clicked()
                            } else {
                                secondary_button(ui, p, "# Lines").clicked()
                            };
                            if lines_clicked {
                                state.editor_line_numbers = !state.editor_line_numbers;
                            }
                            let wrap_clicked = if state.editor_word_wrap {
                                primary_button(ui, p, "Wrap").clicked()
                            } else {
                                secondary_button(ui, p, "Wrap").clicked()
                            };
                            if wrap_clicked {
                                state.editor_word_wrap = !state.editor_word_wrap;
                            }
                            if let Some((sel_a, sel_b)) = state.editor_selection_chars {
                                if sel_b > sel_a
                                    && primary_button(ui, p, "Send Selection to Chat")
                                        .on_hover_text(
                                            "Insert @file#Lstart-Lend reference into chat prompt",
                                        )
                                        .clicked()
                                {
                                    let s_line = char_offset_to_1based_line(
                                        &state.editor_tabs[idx].content,
                                        sel_a,
                                    );
                                    let e_line = char_offset_to_1based_line(
                                        &state.editor_tabs[idx].content,
                                        sel_b.saturating_sub(1).max(sel_a),
                                    );
                                    let ref_tok = if s_line == e_line {
                                        format!("@{rel_path}#L{s_line} ")
                                    } else {
                                        format!("@{rel_path}#L{s_line}-L{e_line} ")
                                    };
                                    if !state.prompt_text.is_empty()
                                        && !state.prompt_text.ends_with([' ', '\n'])
                                    {
                                        state.prompt_text.push(' ');
                                    }
                                    state.prompt_text.push_str(&ref_tok);
                                    if !abs_path.as_os_str().is_empty()
                                        && !state.attached_files.iter().any(|f| f == &rel_path)
                                    {
                                        state.attached_files.push(rel_path.clone());
                                    }
                                    state.set_toast(
                                        format!("Added {ref_tok} to chat composer."),
                                        false,
                                    );
                                }
                            }
                        } else if secondary_button(ui, p, "Open Externally").clicked() {
                            let _ = harness_tools::open_with_system_default(&abs_path);
                        }
                        if secondary_button(ui, p, "Reveal").clicked() {
                            backend.reveal_entry(abs_path.clone());
                        }
                        let pin_lbl = if is_markdown {
                            "Pin to Chat"
                        } else {
                            "Attach to Chat"
                        };
                        if secondary_button(ui, p, pin_lbl).clicked()
                            && !state.attached_files.iter().any(|f| f == &rel_path)
                        {
                            state.attached_files.push(rel_path.clone());
                            state.set_toast(format!("Pinned {rel_path} to chat context"), false);
                        }
                    });
                });

                if kind == "text" && state.editor_find_open {
                    ui.add_space(4.0);
                    let match_count = if state.editor_find_query.is_empty() {
                        0
                    } else {
                        state.editor_tabs[idx]
                            .content
                            .matches(&state.editor_find_query)
                            .count()
                    };
                    Frame::new()
                        .fill(p.bg_elev)
                        .stroke(Stroke::new(1.0_f32, p.border))
                        .corner_radius(CornerRadius::same(7))
                        .inner_margin(Margin::symmetric(8, 5))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                input_frame(p, false).show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.editor_find_query)
                                            .hint_text("Find...")
                                            .desired_width(140.0)
                                            .frame(false),
                                    );
                                });
                                let cnt_txt = if state.editor_find_query.is_empty() {
                                    "0 matches".to_string()
                                } else {
                                    format!("{match_count} matches")
                                };
                                ui.label(egui::RichText::new(cnt_txt).small().color(p.muted));
                                input_frame(p, false).show(ui, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut state.editor_replace_query)
                                            .hint_text("Replace...")
                                            .desired_width(130.0)
                                            .frame(false),
                                    );
                                });
                                if !state.editor_find_query.is_empty() && match_count > 0 {
                                    if secondary_button(ui, p, "Replace Next").clicked() {
                                        let next = state.editor_tabs[idx].content.replacen(
                                            &state.editor_find_query,
                                            &state.editor_replace_query,
                                            1,
                                        );
                                        state.editor_tabs[idx].content = next;
                                    }
                                    if secondary_button(ui, p, "Replace All").clicked() {
                                        let next = state.editor_tabs[idx].content.replace(
                                            &state.editor_find_query,
                                            &state.editor_replace_query,
                                        );
                                        state.editor_tabs[idx].content = next;
                                    }
                                }
                                if ghost_button(ui, p, "×").clicked() {
                                    state.editor_find_open = false;
                                }
                            });
                        });
                }

                ui.separator();

                if kind == "image" {
                    let bytes = state.editor_tabs[idx].bytes.clone();
                    let tex_key = format!("ed_img_{rel_path}");
                    if let Some(tex) = state.get_or_load_texture(ctx, &tex_key, &bytes) {
                        egui::ScrollArea::both()
                            .id_salt(("ed_img_scroll", &rel_path))
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Image::new(&tex)
                                        .max_width(ui.available_width() - 16.0)
                                        .corner_radius(CornerRadius::same(8)),
                                );
                            });
                    } else {
                        ui.label("Could not decode image preview.");
                    }
                } else if kind == "pdf" {
                    egui::ScrollArea::vertical()
                        .id_salt(("ed_pdf_scroll", &rel_path))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(&state.editor_tabs[idx].content)
                                    .monospace()
                                    .size(12.5),
                            );
                        });
                } else if kind == "text" && is_markdown {
                    let inspector_h = if state.show_md_inspector { 205.0 } else { 0.0 };
                    let main_md_h = (ui.available_height() - inspector_h - 6.0).max(120.0);
                    let vault_notes = state
                        .snap
                        .as_ref()
                        .map(|s| s.vault.notes.clone())
                        .unwrap_or_default();

                    ui.allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), main_md_h),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            let effective_mode = if md_mode == MarkdownViewMode::SplitLive
                                && ui.available_width() < 540.0
                            {
                                MarkdownViewMode::Source
                            } else {
                                md_mode
                            };

                            match effective_mode {
                                MarkdownViewMode::Reading => {
                                    render_markdown_reading_pane(
                                        ui,
                                        state,
                                        idx,
                                        &rel_path,
                                        p,
                                    );
                                }
                                MarkdownViewMode::Source => {
                                    render_markdown_source_pane(
                                        ctx,
                                        ui,
                                        state,
                                        backend,
                                        idx,
                                        &rel_path,
                                        &abs_path,
                                        &vault_notes,
                                        p,
                                    );
                                }
                                MarkdownViewMode::SplitLive => {
                                    ui.columns(2, |cols| {
                                        render_markdown_source_pane(
                                            ctx,
                                            &mut cols[0],
                                            state,
                                            backend,
                                            idx,
                                            &rel_path,
                                            &abs_path,
                                            &vault_notes,
                                            p,
                                        );
                                        render_markdown_reading_pane(
                                            &mut cols[1],
                                            state,
                                            idx,
                                            &rel_path,
                                            p,
                                        );
                                    });
                                }
                            }
                        },
                    );

                    if state.show_md_inspector {
                        ui.separator();
                        render_md_inspector_drawer(
                            ui,
                            state,
                            backend,
                            idx,
                            vault_note_meta.as_ref(),
                            p,
                        );
                    }
                } else if kind == "text" {
                    let ext = rel_path
                        .rsplit('.')
                        .next()
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    render_code_text_edit_with_gutter(
                        ctx,
                        ui,
                        state,
                        backend,
                        p,
                        idx,
                        &rel_path,
                        &abs_path,
                        &ext,
                        None,
                        ("ed_code_scroll", &rel_path),
                    );
                } else {
                    ui.label(&state.editor_tabs[idx].content);
                }
            } else {
                empty_state_block(
                    ui,
                    p,
                    Icon::FileCode,
                    "No file open",
                    "Select a file in the Files sidebar (Ctrl+Shift+E) or drag and drop files anywhere.",
                    if state.show_sidebar && state.sidebar_tab == crate::app_state::SidebarTab::Files {
                        None
                    } else {
                        Some("Show Files")
                    },
                )
                .then(|| state.open_files_sidebar());
            }
        },
    );

    if state.show_terminal {
        ui.separator();
        render_terminal_drawer(ctx, ui, state, backend, p);
    }
}

fn terminal_cwd_arg(state: &GuiState) -> Option<String> {
    let t = state.terminal_cwd.trim();
    if t.is_empty() {
        None
    } else {
        Some(t.to_string())
    }
}

fn format_terminal_cwd_label(ws_root: &str, cwd: &str) -> (String, bool) {
    let ws_norm = ws_root.trim().replace('\\', "/").trim_end_matches('/').to_string();
    let cwd_norm = cwd.trim().replace('\\', "/").trim_end_matches('/').to_string();
    if cwd_norm.is_empty() || cwd_norm.eq_ignore_ascii_case(&ws_norm) {
        return (".".to_string(), true);
    }
    if !ws_norm.is_empty() && cwd_norm.len() > ws_norm.len() {
        let prefix = format!("{ws_norm}/");
        if cwd_norm.to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()) {
            return (cwd_norm[prefix.len()..].to_string(), false);
        }
    }
    (cwd_norm, false)
}

fn render_terminal_drawer(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let ws_root = state
        .snap
        .as_ref()
        .map(|s| s.settings.active_workspace_path.clone())
        .unwrap_or_default();
    let (cwd_label, at_root) = format_terminal_cwd_label(&ws_root, &state.terminal_cwd);

    Frame::new()
        .fill(p.bg_sidebar)
        .stroke(Stroke::new(1.0_f32, p.border_strong))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_height(state.terminal_height);
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new("Workspace Terminal").strong());
                let cwd_resp = ghost_button(
                    ui,
                    p,
                    egui::RichText::new(format!("cwd: {cwd_label}"))
                        .monospace()
                        .small()
                        .color(if at_root { p.muted } else { p.accent_hot }),
                )
                .on_hover_text(if state.terminal_cwd.is_empty() {
                    format!("Working directory: {ws_root}")
                } else if at_root {
                    format!("Working directory: {}", state.terminal_cwd)
                } else {
                    format!("Working directory: {}\nClick to reset to workspace root", state.terminal_cwd)
                });
                if cwd_resp.clicked() && !at_root && !ws_root.is_empty() {
                    state.terminal_cwd = ws_root.clone();
                }
                for qcmd in ["git status", "cargo check", "cargo test", "pytest"] {
                    if secondary_button(ui, p, qcmd).clicked() {
                        state.terminal_cmd = qcmd.into();
                        backend.run_terminal(qcmd.into(), terminal_cwd_arg(state));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, p, "×").clicked() {
                        state.show_terminal = false;
                    }
                    if secondary_button(ui, p, "Send Output to Chat").clicked() {
                        state.prompt_text.push_str(&format!(
                            "\n\n```text\n{}\n```",
                            state.terminal_output
                        ));
                    }
                });
            });

            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("$")
                        .monospace()
                        .strong()
                        .color(p.accent),
                );
                let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                input_frame(p, false).show(ui, |ui| {
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut state.terminal_cmd)
                            .font(egui::TextStyle::Monospace)
                            .hint_text(if cfg!(windows) {
                                "Run PowerShell command in active workspace..."
                            } else {
                                "Run shell command in active workspace..."
                            })
                            .desired_width((ui.available_width() - 96.0).max(140.0))
                            .frame(false),
                    );
                    if resp.lost_focus() && enter {
                        let cmd = state.terminal_cmd.clone();
                        backend.run_terminal(cmd, terminal_cwd_arg(state));
                    }
                });
                if primary_button(ui, p, "Run").clicked() {
                    let cmd = state.terminal_cmd.clone();
                    backend.run_terminal(cmd, terminal_cwd_arg(state));
                }
            });

            ui.add_space(4.0);
            egui::ScrollArea::vertical()
                .id_salt("term_output_scroll")
                .animated(false)
                .stick_to_bottom(true)
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(&state.terminal_output)
                            .monospace()
                            .size(11.5)
                            .color(p.muted),
                    );
                });
        });
}

fn render_markdown_reading_pane(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    idx: usize,
    rel_path: &str,
    p: &CinderPalette,
) {
    let txt = state.editor_tabs[idx].content.clone();
    let fm = harness_tools::vault::parse_frontmatter_and_body(&txt);
    egui::ScrollArea::vertical()
        .id_salt(("ed_md_prev", rel_path))
        .animated(false)
        .show(ui, |ui| {
            if !fm.properties.is_empty() || !fm.tags.is_empty() {
                Frame::new()
                    .fill(p.bg_elev)
                    .stroke(Stroke::new(1.0_f32, p.border))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 6))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 4.0);
                            for tag in &fm.tags {
                                if ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new(format!("#{tag}"))
                                        .small()
                                        .color(p.accent),
                                )
                                .on_hover_text("Filter Knowledge Graph by tag")
                                .clicked()
                                {
                                    state.graph_state.selected_tag = Some(tag.clone());
                                    state.graph_state.scope_hops = 0;
                                    state.open_stage_tab(StageTab::Graph);
                                }
                            }
                            for (k, v) in &fm.properties {
                                let kl = k.to_ascii_lowercase();
                                if kl == "tags" || kl == "tag" {
                                    continue;
                                }
                                badge(ui, &format!("{k}: {v}"), p.muted, p.bg_card);
                            }
                        });
                    });
                ui.add_space(8.0);
            }
            render_markdown(ui, p, &txt, true, None);
        });
}

#[allow(clippy::too_many_arguments)]
fn render_markdown_source_pane(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    idx: usize,
    rel_path: &str,
    abs_path: &std::path::Path,
    vault_notes: &[harness_tools::vault::VaultNote],
    p: &CinderPalette,
) {
    let ed_id = egui::Id::new(("ed_md_source", rel_path));
    let cursor_char_idx = egui::TextEdit::load_state(ctx, ed_id)
        .and_then(|st| st.cursor.char_range().map(|r| r.primary.index));

    if let Some((start_b, end_b, q)) =
        detect_active_wikilink_prefix(&state.editor_tabs[idx].content, cursor_char_idx)
    {
        let mut matches: Vec<&harness_tools::vault::VaultNote> = vault_notes
            .iter()
            .filter(|n| n.rel_path != rel_path)
            .filter(|n| {
                q.is_empty()
                    || n.stem.to_ascii_lowercase().contains(&q)
                    || n.title.to_ascii_lowercase().contains(&q)
                    || n.aliases.iter().any(|a| a.to_ascii_lowercase().contains(&q))
            })
            .take(6)
            .collect();
        matches.sort_by_key(|n| !n.stem.to_ascii_lowercase().starts_with(&q));

        if !matches.is_empty() {
            Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::new(1.0_f32, p.accent))
                .corner_radius(CornerRadius::same(7))
                .inner_margin(Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new("Link note:")
                                .small()
                                .strong()
                                .color(p.accent),
                        );
                        for note in matches {
                            let target_name = note.stem.clone();
                            if secondary_button(ui, p, &format!("[[{target_name}]]")).clicked() {
                                let replacement = format!("[[{target_name}]]");
                                state.editor_tabs[idx]
                                    .content
                                    .replace_range(start_b..end_b, &replacement);
                                ctx.memory_mut(|m| m.request_focus(ed_id));
                            }
                        }
                    });
                });
            ui.add_space(4.0);
        }
    }

    render_code_text_edit_with_gutter(
        ctx,
        ui,
        state,
        backend,
        p,
        idx,
        rel_path,
        abs_path,
        "md",
        Some(ed_id),
        ("ed_md_code_scroll", rel_path),
    );
}

#[allow(clippy::too_many_arguments)]
fn render_code_text_edit_with_gutter(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
    idx: usize,
    rel_path: &str,
    abs_path: &std::path::Path,
    syntax_lang: &str,
    ed_id: Option<egui::Id>,
    scroll_salt: (&'static str, &str),
) {
    let line_count = state.editor_tabs[idx].content.lines().count().max(1);
    let jump_target_line = state.pending_editor_jump_line.as_ref().and_then(|(jp, ln)| {
        let jnorm = jp.replace('\\', "/");
        let rnorm = rel_path.replace('\\', "/");
        if jnorm == rnorm || rnorm.ends_with(&format!("/{jnorm}")) {
            Some(*ln)
        } else {
            None
        }
    });
    if jump_target_line.is_some() {
        state.pending_editor_jump_line = None;
    }

    let gutter = if state.editor_line_numbers {
        let g: String = (1..=line_count)
            .map(|n| format!("{n:>4}"))
            .collect::<Vec<_>>()
            .join("\n");
        Some(g)
    } else {
        None
    };

    let wrap = state.editor_word_wrap;
    let scroll_area = if wrap {
        egui::ScrollArea::vertical()
    } else {
        egui::ScrollArea::both()
    };
    scroll_area
        .id_salt(scroll_salt)
        .animated(false)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.horizontal_top(|ui| {
                if let Some(g) = gutter {
                    ui.label(egui::RichText::new(g).monospace().color(p.muted));
                }
                let mut layouter = |ui: &egui::Ui, string: &str, wrap_width: f32| {
                    let mut j = highlight_code_job(string, syntax_lang, p);
                    j.wrap.max_width = if wrap { wrap_width } else { f32::INFINITY };
                    ui.fonts(|f| f.layout_job(j))
                };
                let desired_w = if wrap {
                    ui.available_width().max(120.0)
                } else {
                    f32::INFINITY
                };
                let mut te = egui::TextEdit::multiline(&mut state.editor_tabs[idx].content)
                    .font(egui::TextStyle::Monospace)
                    .layouter(&mut layouter)
                    .code_editor()
                    .desired_width(desired_w)
                    .frame(false);
                if let Some(id) = ed_id {
                    te = te.id(id);
                }
                let mut output = te.show(ui);
                let ed_resp = output.response.clone();

                if let Some(target_line) = jump_target_line {
                    let char_off = char_offset_of_1based_line(
                        &state.editor_tabs[idx].content,
                        target_line,
                    );
                    let cur = egui::text::CCursor::new(char_off);
                    output
                        .state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(cur)));
                    output.state.store(ctx, ed_resp.id);
                    ed_resp.request_focus();
                    let frac = ((target_line.saturating_sub(1)) as f32
                        / line_count.max(1) as f32)
                        .clamp(0.0, 1.0);
                    let target_y = ed_resp.rect.top() + ed_resp.rect.height() * frac;
                    ui.scroll_to_rect(
                        egui::Rect::from_center_size(
                            egui::pos2(ed_resp.rect.left() + 40.0, target_y),
                            egui::vec2(40.0, 28.0),
                        ),
                        Some(egui::Align::Center),
                    );
                    state.editor_jump_highlight =
                        Some((rel_path.to_string(), target_line, std::time::Instant::now()));
                    state.set_toast(format!("Jumped to line {target_line}"), false);
                }

                if ed_resp.has_focus() {
                    if let Some(cr) = output.cursor_range {
                        let a = cr.primary.ccursor.index;
                        let b = cr.secondary.ccursor.index;
                        state.editor_selection_chars = if a != b {
                            Some((a.min(b), a.max(b)))
                        } else {
                            None
                        };
                    }
                }

                ed_resp.context_menu(|ui| {
                    if ui.button("Copy File Contents").clicked() {
                        copy_to_clipboard(ctx, &state.editor_tabs[idx].content);
                        ui.close_menu();
                    }
                    if ui.button("Cut (Copy + Clear)").clicked() {
                        copy_to_clipboard(ctx, &state.editor_tabs[idx].content);
                        state.editor_tabs[idx].content.clear();
                        ui.close_menu();
                    }
                    if ui.button("Paste from Clipboard").clicked() {
                        backend.ingest_clipboard_text_for_editor(rel_path.to_string());
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Save File (Ctrl+S)").clicked() {
                        let txt = state.editor_tabs[idx].content.clone();
                        state.editor_tabs[idx].saved_content = txt.clone();
                        backend.save_workspace_file(rel_path.to_string(), txt);
                        ui.close_menu();
                    }
                    if ui.button("Attach to Chat").clicked() {
                        if !state.attached_files.iter().any(|f| f == rel_path) {
                            state.attached_files.push(rel_path.to_string());
                        }
                        ui.close_menu();
                    }
                    if ui.button("Reveal in Explorer").clicked() {
                        backend.reveal_entry(abs_path.to_path_buf());
                        ui.close_menu();
                    }
                });
            });
        });
}

fn char_offset_of_1based_line(text: &str, target_line: usize) -> usize {
    if target_line <= 1 {
        return 0;
    }
    let mut cur_line = 1usize;
    for (ci, ch) in text.chars().enumerate() {
        if cur_line >= target_line {
            return ci;
        }
        if ch == '\n' {
            cur_line += 1;
        }
    }
    text.chars().count()
}

fn char_offset_to_1based_line(text: &str, char_idx: usize) -> usize {
    text.chars()
        .take(char_idx)
        .filter(|&c| c == '\n')
        .count()
        + 1
}

fn render_md_inspector_drawer(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    idx: usize,
    note_meta: Option<&harness_tools::vault::VaultNote>,
    p: &CinderPalette,
) {
    let txt = &state.editor_tabs[idx].content;
    let fm = harness_tools::vault::parse_frontmatter_and_body(txt);
    let mut live_headings: Vec<(u8, String)> = Vec::new();
    for line in fm.body.lines() {
        let trimmed = line.trim();
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=4).contains(&hashes) && trimmed.get(hashes..).is_some_and(|r| r.starts_with(' ')) {
            let h = trimmed[hashes..].trim();
            if !h.is_empty() {
                live_headings.push((hashes as u8, h.to_string()));
            }
        }
    }

    Frame::new()
        .fill(p.bg_elev)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.columns(3, |cols| {
                // Outline column
                cols[0].label(egui::RichText::new("Outline").small().strong().color(p.text));
                egui::ScrollArea::vertical()
                    .id_salt("md_insp_outline")
                    .max_height(125.0)
                    .show(&mut cols[0], |ui| {
                        if live_headings.is_empty() {
                            ui.label(egui::RichText::new("No headings yet").small().color(p.muted));
                        } else {
                            for (lvl, h) in live_headings.iter().take(24) {
                                let indent = ((*lvl as usize).saturating_sub(1)) * 8;
                                ui.horizontal(|ui| {
                                    ui.add_space(indent as f32);
                                    ui.label(
                                        egui::RichText::new(h)
                                            .small()
                                            .color(if *lvl <= 2 { p.text } else { p.muted }),
                                    );
                                });
                            }
                        }
                    });

                // Backlinks column
                let bl_cnt = note_meta.map(|n| n.backlinks.len()).unwrap_or(0);
                cols[1].label(
                    egui::RichText::new(format!("Backlinks ({bl_cnt})"))
                        .small()
                        .strong()
                        .color(p.text),
                );
                egui::ScrollArea::vertical()
                    .id_salt("md_insp_backlinks")
                    .max_height(125.0)
                    .show(&mut cols[1], |ui| {
                        let Some(meta) = note_meta else {
                            ui.label(
                                egui::RichText::new("Save note to index backlinks")
                                    .small()
                                    .color(p.muted),
                            );
                            return;
                        };
                        if meta.backlinks.is_empty() {
                            ui.label(egui::RichText::new("No incoming links").small().color(p.muted));
                        } else {
                            for bl in &meta.backlinks {
                                if ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new(format!(
                                        "{} (L{})",
                                        bl.source_title, bl.line
                                    ))
                                    .small()
                                    .color(p.accent),
                                )
                                .on_hover_text(format!("{}: {}", bl.source_rel_path, bl.context_line))
                                .clicked()
                                {
                                    backend.load_workspace_file(bl.source_rel_path.clone());
                                }
                            }
                        }
                    });

                // Outgoing links column
                let out_cnt = note_meta.map(|n| n.outgoing_links.len()).unwrap_or(0);
                cols[2].label(
                    egui::RichText::new(format!("Outgoing ({out_cnt})"))
                        .small()
                        .strong()
                        .color(p.text),
                );
                egui::ScrollArea::vertical()
                    .id_salt("md_insp_outgoing")
                    .max_height(125.0)
                    .show(&mut cols[2], |ui| {
                        let Some(meta) = note_meta else {
                            ui.label(
                                egui::RichText::new("Save note to index links")
                                    .small()
                                    .color(p.muted),
                            );
                            return;
                        };
                        if meta.outgoing_links.is_empty() {
                            ui.label(
                                egui::RichText::new("Use [[Note]] to link")
                                    .small()
                                    .color(p.muted),
                            );
                        } else {
                            for link in &meta.outgoing_links {
                                if let Some(ref resolved) = link.resolved_rel_path {
                                    if ghost_button(
                                        ui,
                                        p,
                                        egui::RichText::new(format!("[[{}]]", link.target_note))
                                            .small()
                                            .color(p.green),
                                    )
                                    .on_hover_text(format!("Open {resolved}"))
                                    .clicked()
                                    {
                                        backend.load_workspace_file(resolved.clone());
                                    }
                                } else if ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new(format!("+ [[{}]]", link.target_note))
                                        .small()
                                        .color(p.amber),
                                )
                                .on_hover_text("Create missing note")
                                .clicked()
                                {
                                    state.navigate_to_wikilink(backend, &link.target_note);
                                }
                            }
                        }
                    });
            });

            // Vault Tag Explorer & Unlinked Mentions strip
            if let Some(vault) = state.snap.as_ref().map(|s| s.vault.clone()) {
                if !vault.tag_counts.is_empty() || note_meta.is_some() {
                    ui.separator();
                }
                if !vault.tag_counts.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 2.0);
                        ui.label(egui::RichText::new("Tags:").small().strong().color(p.muted));
                        for (tag, count) in vault.tag_counts.iter().take(8) {
                            if ghost_button(
                                ui,
                                p,
                                egui::RichText::new(format!("#{tag} ({count})"))
                                    .small()
                                    .color(p.accent),
                            )
                            .on_hover_text("Open Graph filtered to this #tag")
                            .clicked()
                            {
                                state.graph_state.selected_tag = Some(tag.clone());
                                state.graph_state.scope_hops = 0;
                                state.open_stage_tab(StageTab::Graph);
                            }
                        }
                    });
                }
                if let Some(meta) = note_meta {
                    let vault_sig = vault.notes.len().wrapping_mul(131)
                        ^ vault
                            .notes
                            .iter()
                            .map(|n| (n.modified_unix_secs as usize) ^ (n.size_bytes as usize))
                            .fold(0usize, |a, b| a.wrapping_add(b));
                    let cache_key = (meta.rel_path.clone(), vault_sig);
                    if state.unlinked_mentions_key != cache_key {
                        state.unlinked_mentions_key = cache_key;
                        state.unlinked_mentions_cached =
                            vault.find_unlinked_mentions(&meta.rel_path, 6);
                    }
                    if !state.unlinked_mentions_cached.is_empty() {
                        let mentions = state.unlinked_mentions_cached.clone();
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(6.0, 2.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Unlinked mentions ({}):",
                                    mentions.len()
                                ))
                                .small()
                                .strong()
                                .color(p.amber),
                            );
                            for m in mentions {
                                if ghost_button(
                                    ui,
                                    p,
                                    egui::RichText::new(format!(
                                        "{}:L{} \"{}\"",
                                        m.source_title, m.line, m.matched_text
                                    ))
                                    .small()
                                    .color(p.text),
                                )
                                .on_hover_text(m.context_line.clone())
                                .clicked()
                                {
                                    backend.load_workspace_file(m.source_rel_path.clone());
                                }
                                if secondary_button(ui, p, "Link")
                                    .on_hover_text(format!(
                                        "Wrap mention as [[{}]] in {}",
                                        meta.stem, m.source_rel_path
                                    ))
                                    .clicked()
                                {
                                    backend.link_unlinked_mention(
                                        m.source_rel_path.clone(),
                                        m.line,
                                        m.matched_text.clone(),
                                        meta.stem.clone(),
                                    );
                                }
                            }
                        });
                    }
                }
            }
        });
}

pub fn detect_active_wikilink_prefix(
    content: &str,
    cursor_char_idx: Option<usize>,
) -> Option<(usize, usize, String)> {
    let ci = cursor_char_idx?;
    let end_byte = content
        .char_indices()
        .nth(ci)
        .map(|(b, _)| b)
        .unwrap_or(content.len());
    let prefix = &content[..end_byte];
    let open = prefix.rfind("[[")?;
    let after = &prefix[open + 2..];
    if after.contains("]]") || after.contains('\n') || after.contains('\r') || after.contains('|') {
        return None;
    }
    Some((open, end_byte, after.trim().to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_open_wikilink_prefix_at_cursor() {
        let txt = "Review [[Arch";
        let hit = detect_active_wikilink_prefix(txt, Some(txt.chars().count())).unwrap();
        assert_eq!(hit.2, "arch");
        assert_eq!(&txt[hit.0..hit.1], "[[Arch");

        let closed = "Review [[Arch]] next";
        assert!(detect_active_wikilink_prefix(closed, Some(closed.chars().count())).is_none());
    }
}

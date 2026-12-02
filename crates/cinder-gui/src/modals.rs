use crate::app_state::{
    AgentSubTab, ExtensionsSubTab, GuiState, ModelsSubTab, PromptModal, SettingsTab, StageTab,
};
use crate::backend::{BackendHandle, FolderPickTarget};
use crate::chat::format_session_markdown;
use crate::icons::{draw_icon, Icon};
use crate::theme::{
    badge, copy_to_clipboard, danger_button, ghost_button, input_frame, primary_button,
    primary_button_with_icon, secondary_button, secondary_button_with_icon, segmented_control,
    CinderPalette,
};
use egui::{CornerRadius, Frame, Margin, Stroke};
use std::sync::Arc;
use std::time::Duration;

/// Clamp a floating modal window size to fit safely inside the current viewport.
pub(crate) fn compute_modal_bounds(
    screen: egui::Vec2,
    ideal_w: f32,
    ideal_h: f32,
) -> (f32, f32) {
    let avail_w = (screen.x - 48.0).max(200.0);
    let avail_h = (screen.y - 64.0).max(180.0);
    let w = ideal_w.min(avail_w).max(280.0_f32.min(avail_w));
    let h = ideal_h.min(avail_h).max(200.0_f32.min(avail_h));
    (w, h)
}

pub fn render_modals_and_toasts(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    render_command_palette(ctx, state, backend, p);
    render_prompt_modal(ctx, state, backend, p);
    render_onboarding_wizard(ctx, state, backend, p);
    render_shortcuts_modal(ctx, state, p);
    render_toast_overlay(ctx, state, p);
}

fn palette_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    category: &str,
    label: &str,
    selected: bool,
) -> egui::Response {
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        if selected {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), p.bg_card);
            let bar = egui::Rect::from_min_size(
                egui::pos2(rect.left() + 2.0, rect.top() + 5.0),
                egui::vec2(2.5, rect.height() - 10.0),
            );
            ui.painter()
                .rect_filled(bar, CornerRadius::same(2), p.accent);
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), p.bg_hover);
        }
        let cat_galley = ui.painter().layout_no_wrap(
            category.to_string(),
            egui::FontId::proportional(11.0),
            p.muted,
        );
        let max_lbl_w = (rect.width() - cat_galley.size().x - 28.0).max(40.0);
        let lbl_galley = egui::WidgetText::from(label).into_galley(
            ui,
            Some(egui::TextWrapMode::Truncate),
            max_lbl_w,
            egui::TextStyle::Body,
        );
        ui.painter().galley(
            egui::pos2(
                rect.left() + 10.0,
                rect.center().y - lbl_galley.size().y * 0.5,
            ),
            lbl_galley,
            p.text,
        );
        ui.painter().galley(
            egui::pos2(
                rect.right() - cat_galley.size().x - 10.0,
                rect.center().y - cat_galley.size().y * 0.5,
            ),
            cat_galley,
            p.muted,
        );
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteFilterMode {
    All,
    Commands,
    Skills,
}

fn parse_palette_query(raw: &str) -> (PaletteFilterMode, String) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('>') {
        (PaletteFilterMode::Commands, rest.trim().to_ascii_lowercase())
    } else if let Some(rest) = trimmed.strip_prefix('/') {
        (PaletteFilterMode::Skills, rest.trim().to_ascii_lowercase())
    } else {
        (PaletteFilterMode::All, trimmed.to_ascii_lowercase())
    }
}

#[derive(Clone)]
enum PaletteAction {
    Static(&'static str),
    Workspace(String),
    Session(String),
    Model(String),
    File(String),
    Skill(String),
}

fn render_command_palette(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    if !state.show_cmd_palette {
        return;
    }
    let Some(snap) = state.snap.clone() else {
        return;
    };

    let mut open = state.show_cmd_palette;
    egui::Window::new("Command Palette (Ctrl+K)")
        .open(&mut open)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .default_size([580.0, 440.0])
        .anchor(egui::Align2::CENTER_TOP, [0.0, 72.0])
        .show(ctx, |ui| {
            let (down_pressed, up_pressed, enter_pressed) = ctx.input(|i| {
                (
                    i.key_pressed(egui::Key::ArrowDown),
                    i.key_pressed(egui::Key::ArrowUp),
                    i.key_pressed(egui::Key::Enter),
                )
            });

            input_frame(p, false).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (ir, _) =
                        ui.allocate_exact_size(egui::vec2(15.0, 15.0), egui::Sense::hover());
                    draw_icon(ui.painter(), ir, Icon::Search, p.muted);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut state.cmd_query)
                            .hint_text("Jump to file, chat, project, model, >command, or /skill... (↑↓ Enter)")
                            .desired_width((ui.available_width() - 56.0).max(120.0))
                            .frame(false),
                    );
                    if r.changed() {
                        state.cmd_selected_idx = 0;
                    }
                    r.request_focus();
                    if ghost_button(ui, p, egui::RichText::new("Esc").small()).clicked() {
                        state.show_cmd_palette = false;
                    }
                });
            });
            ui.add_space(6.0);
            ui.separator();

            let (filter_mode, q) = parse_palette_query(&state.cmd_query);
            let mut entries: Vec<(String, String, PaletteAction)> = Vec::new();

            if filter_mode != PaletteFilterMode::Skills {
                let static_cmds: Vec<(&str, &'static str)> = vec![
                    ("Focus", "Toggle Focus Stage / Chat (Ctrl+Shift+W)"),
                    ("Workspace", "Browse Workspace Files (Ctrl+Shift+E)"),
                    ("Stage", "Code Editor & Terminal"),
                    ("Stage", "Session Artifacts"),
                    ("Stage", "Workspace Diffs"),
                    ("Vault", "Open Knowledge Graph View (Ctrl+Shift+G)"),
                    ("Vault", "Open Today's Daily Note (Ctrl+Shift+D)"),
                    ("Action", "Open Project Folder..."),
                    ("Action", "New Conversation"),
                    ("Action", "New One-Off Conversation"),
                    ("Action", "Quench Local Models (Free VRAM)"),
                    ("Action", "Sync Antigravity MCP & Skills (~/.gemini)"),
                    ("Action", "Compact Chat Context (/compact)"),
                    ("Action", "Export Session Markdown (.md)"),
                    ("Action", "Benchmark Active Local Model (tok/s & TTFT)"),
                    ("Action", "Toggle Strict Local / Hybrid Privacy Mode"),
                    ("Action", "Open Setup Wizard (3-Step Onboarding)"),
                    ("Help", "Keyboard Shortcuts Cheat Sheet (? / Ctrl+/)"),
                    ("Theme", "Switch Theme: Slate"),
                    ("Theme", "Switch Theme: Obsidian"),
                    ("Theme", "Switch Theme: Nordic"),
                    ("Theme", "Switch Theme: Light"),
                    ("Settings", "General & Appearance (Ctrl+,)"),
                    ("Settings", "Models & API Keys"),
                    ("Settings", "Local Vault & GPU Forge"),
                    ("Settings", "Local KV-Cache Quantization (f16/q8_0/q4_0)"),
                    ("Settings", "Hugging Face GGUF Hub"),
                    ("Settings", "Cloud Quotas & API Reachability"),
                    ("Settings", "Agent & Autonomy Policy"),
                    ("Settings", "Memory Review Inbox & USER.md"),
                    ("Settings", "Skills & Codex RAG"),
                    ("Settings", "Offline RAG Local Embeddings"),
                    ("Settings", "Workspace Rules & Projects"),
                    ("Settings", "Plugins & Dependencies"),
                    ("Settings", "MCP Servers"),
                    ("Settings", "Automations & Playbooks"),
                    ("Settings", "Automation Inbox & Scheduled Cron Jobs"),
                    ("Settings", "Pause / Resume Scheduled Automations"),
                    ("Settings", "Privacy & Security"),
                ];
                for (kind, lbl) in static_cmds {
                    if q.is_empty()
                        || lbl.to_ascii_lowercase().contains(&q)
                        || kind.to_ascii_lowercase().contains(&q)
                    {
                        entries.push((kind.into(), lbl.into(), PaletteAction::Static(lbl)));
                    }
                }
            }

            if filter_mode != PaletteFilterMode::Commands {
                for sk in &snap.skills {
                    if q.is_empty()
                        || sk.slug.to_ascii_lowercase().contains(&q)
                        || sk.name.to_ascii_lowercase().contains(&q)
                    {
                        entries.push((
                            "Skill".into(),
                            format!("/{} — {}", sk.slug, sk.name),
                            PaletteAction::Skill(sk.slug.clone()),
                        ));
                    }
                }
            }

            if filter_mode == PaletteFilterMode::All {
                for ws in &snap.workspaces {
                    if q.is_empty() || ws.name.to_ascii_lowercase().contains(&q) {
                        entries.push((
                            "Project".into(),
                            ws.name.clone(),
                            PaletteAction::Workspace(ws.path.clone()),
                        ));
                    }
                }
                for sess in snap.sessions.iter().take(40) {
                    if q.is_empty() || sess.title.to_ascii_lowercase().contains(&q) {
                        entries.push((
                            "Chat".into(),
                            sess.title.clone(),
                            PaletteAction::Session(sess.id.clone()),
                        ));
                    }
                }
                for m in state.selectable_models(true) {
                    if q.is_empty()
                        || m.display_name.to_ascii_lowercase().contains(&q)
                        || m.canonical_name.to_ascii_lowercase().contains(&q)
                    {
                        entries.push((
                            format!("Model · {}", m.provider_label),
                            m.display_name.clone(),
                            PaletteAction::Model(m.id.clone()),
                        ));
                    }
                }
                let mut file_hits: Vec<&harness_tools::WorkspaceFileNode> = snap
                    .workspace_tree
                    .iter()
                    .filter(|n| !n.is_dir && (q.is_empty() || n.rel_path.to_ascii_lowercase().contains(&q)))
                    .collect();
                file_hits.sort_by_key(|n| {
                    let low = n.rel_path.to_ascii_lowercase();
                    !(low.ends_with(".md") || low.ends_with(".markdown"))
                });
                for f in file_hits.into_iter().take(160) {
                    entries.push((
                        "File".into(),
                        f.rel_path.clone(),
                        PaletteAction::File(f.rel_path.clone()),
                    ));
                }
            }

            if !entries.is_empty() {
                if down_pressed {
                    state.cmd_selected_idx = (state.cmd_selected_idx + 1) % entries.len();
                } else if up_pressed {
                    state.cmd_selected_idx = if state.cmd_selected_idx == 0 {
                        entries.len() - 1
                    } else {
                        state.cmd_selected_idx - 1
                    };
                } else if state.cmd_selected_idx >= entries.len() {
                    state.cmd_selected_idx = 0;
                }
            }

            let mut triggered_action: Option<PaletteAction> = None;

            egui::ScrollArea::vertical()
                .id_salt("cmd_palette_scroll")
                .max_height(350.0)
                .show(ui, |ui| {
                    for (idx, (kind, lbl, action)) in entries.iter().enumerate() {
                        let is_sel = idx == state.cmd_selected_idx;
                        let resp = palette_row(ui, p, kind, lbl, is_sel);
                        if resp.hovered() {
                            state.cmd_selected_idx = idx;
                        }
                        if is_sel && (down_pressed || up_pressed) {
                            resp.scroll_to_me(Some(egui::Align::Center));
                        }
                        if resp.clicked() || (is_sel && enter_pressed) {
                            triggered_action = Some(action.clone());
                        }
                    }
                });

            if let Some(action) = triggered_action {
                match action {
                    PaletteAction::Static(lbl) => match lbl {
                        "Toggle Focus Stage / Chat (Ctrl+Shift+W)" => {
                            state.toggle_workspace_focus()
                        }
                        "Browse Workspace Files (Ctrl+Shift+E)" => state.open_files_sidebar(),
                        "Code Editor & Terminal" => state.open_stage_tab(StageTab::Editor),
                        "Session Artifacts" => state.open_stage_tab(StageTab::Artifacts),
                        "Workspace Diffs" => state.open_stage_tab(StageTab::Diffs),
                        "Open Knowledge Graph View (Ctrl+Shift+G)" => {
                            state.open_stage_tab(StageTab::Graph)
                        }
                        "Open Today's Daily Note (Ctrl+Shift+D)" => {
                            backend.open_daily_note();
                            state.return_to_workspace();
                        }
                        "Open Project Folder..." => backend.open_folder_picker(
                            FolderPickTarget::Workspace,
                            "Select Project Folder for Cinder",
                        ),
                        "New Conversation" => {
                            backend.create_session(None, None);
                            state.return_to_workspace();
                        }
                        "New One-Off Conversation" => {
                            backend.create_standalone_session(None);
                            state.return_to_workspace();
                        }
                        "Quench Local Models (Free VRAM)" => backend.stop_all_local_models(),
                        "Sync Antigravity MCP & Skills (~/.gemini)" => backend.sync_antigravity(),
                        "Compact Chat Context (/compact)" => {
                            if let Some(ref s) = snap.active_session {
                                backend.compact_chat(s.id.clone());
                            }
                        }
                        "Export Session Markdown (.md)" => {
                            if let Some(ref s) = snap.active_session {
                                copy_to_clipboard(ctx, &format_session_markdown(s));
                                state.set_toast("Copied Markdown transcript.", false);
                            }
                        }
                        "Benchmark Active Local Model (tok/s & TTFT)" => {
                            backend.benchmark_local_model();
                        }
                        "Toggle Strict Local / Hybrid Privacy Mode" => {
                            let next_mode = if snap.settings.privacy_mode
                                == harness_net::PrivacyMode::StrictLocal
                            {
                                harness_net::PrivacyMode::Hybrid
                            } else {
                                harness_net::PrivacyMode::StrictLocal
                            };
                            backend.set_privacy(next_mode);
                        }
                        "Open Setup Wizard (3-Step Onboarding)" => {
                            state.onboarding_step = 0;
                            state.onboarding_dismissed_session = false;
                            state.show_onboarding_wizard = true;
                        }
                        "Keyboard Shortcuts Cheat Sheet (? / Ctrl+/)" => {
                            state.show_shortcuts_modal = true;
                        }
                        "Switch Theme: Slate" => {
                            let mut ui_cfg = snap.settings.ui.clone();
                            ui_cfg.theme = "cinder_forge".into();
                            backend.save_ui_and_orch(Some(ui_cfg), None);
                        }
                        "Switch Theme: Obsidian" => {
                            let mut ui_cfg = snap.settings.ui.clone();
                            ui_cfg.theme = "singularity_obsidian".into();
                            backend.save_ui_and_orch(Some(ui_cfg), None);
                        }
                        "Switch Theme: Nordic" => {
                            let mut ui_cfg = snap.settings.ui.clone();
                            ui_cfg.theme = "nordic_slate".into();
                            backend.save_ui_and_orch(Some(ui_cfg), None);
                        }
                        "Switch Theme: Light" => {
                            let mut ui_cfg = snap.settings.ui.clone();
                            ui_cfg.theme = "paper_light".into();
                            backend.save_ui_and_orch(Some(ui_cfg), None);
                        }
                        "General & Appearance (Ctrl+,)" => {
                            state.open_settings(SettingsTab::General)
                        }
                        "Models & API Keys" => state.open_models_settings(ModelsSubTab::Providers),
                        "Local Vault & GPU Forge" => {
                            state.open_models_settings(ModelsSubTab::Vault)
                        }
                        "Local KV-Cache Quantization (f16/q8_0/q4_0)" => {
                            state.open_settings_hub();
                            state.settings_search = "kv".into();
                        }
                        "Hugging Face GGUF Hub" => state.open_models_settings(ModelsSubTab::Hub),
                        "Cloud Quotas & API Reachability" => {
                            state.open_models_settings(ModelsSubTab::Quotas)
                        }
                        "Agent & Autonomy Policy" => {
                            state.open_agent_settings(AgentSubTab::Autonomy)
                        }
                        "Memory Review Inbox & USER.md" => {
                            state.open_agent_settings(AgentSubTab::Memory)
                        }
                        "Skills & Codex RAG" => state.open_agent_settings(AgentSubTab::Skills),
                        "Offline RAG Local Embeddings" => {
                            state.open_settings_hub();
                            state.settings_search = "embedding".into();
                        }
                        "Workspace Rules & Projects" => {
                            state.open_agent_settings(AgentSubTab::Rules)
                        }
                        "Plugins & Dependencies" => {
                            state.open_extensions_settings(ExtensionsSubTab::Plugins)
                        }
                        "MCP Servers" => state.open_extensions_settings(ExtensionsSubTab::Mcp),
                        "Automations & Playbooks" | "Automation Inbox & Scheduled Cron Jobs" => {
                            state.open_settings(SettingsTab::Automations)
                        }
                        "Pause / Resume Scheduled Automations" => {
                            state.open_settings_hub();
                            state.settings_search = "pause".into();
                        }
                        "Privacy & Security" => {
                            state.open_settings(SettingsTab::PrivacySecurity)
                        }
                        _ => {}
                    },
                    PaletteAction::Workspace(path) => {
                        backend.select_workspace(path);
                        state.return_to_workspace();
                    }
                    PaletteAction::Session(sid) => {
                        backend.select_session(sid.clone());
                        state.record_session_nav(sid);
                        state.return_to_workspace();
                    }
                    PaletteAction::Model(id) => {
                        backend.update_settings(move |s| {
                            s.active_model_id = id;
                        });
                    }
                    PaletteAction::File(rel) => {
                        backend.load_workspace_file(rel);
                    }
                    PaletteAction::Skill(slug) => {
                        state.prompt_text = format!("/{slug} ");
                        state.return_to_workspace();
                    }
                }
                state.show_cmd_palette = false;
                state.cmd_query.clear();
                state.cmd_selected_idx = 0;
            }
        });

    if !open {
        state.show_cmd_palette = false;
    }
}

fn render_prompt_modal(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let cur = state.prompt_modal.clone();
    match cur {
        PromptModal::None => {}
        PromptModal::NewFile {
            parent_rel,
            mut name,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("New Workspace File")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(if parent_rel.is_empty() {
                        "Parent: workspace root".to_string()
                    } else {
                        format!("Parent folder: {parent_rel}")
                    });
                    ui.add_space(4.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input_frame(p, false).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut name)
                                .hint_text("e.g. main.rs or helper.py")
                                .desired_width(300.0)
                                .frame(false),
                        );
                        r.request_focus();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Create File").clicked() || enter {
                            let joined = if parent_rel.is_empty() {
                                name.trim().to_string()
                            } else {
                                format!("{}/{}", parent_rel.trim_end_matches('/'), name.trim())
                            };
                            if !joined.is_empty() {
                                backend.create_file(joined);
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::NewFile { parent_rel, name };
            }
        }
        PromptModal::NewFolder {
            parent_rel,
            mut name,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("New Workspace Folder")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(if parent_rel.is_empty() {
                        "Parent: workspace root".to_string()
                    } else {
                        format!("Parent folder: {parent_rel}")
                    });
                    ui.add_space(4.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input_frame(p, false).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut name)
                                .hint_text("folder_name")
                                .desired_width(300.0)
                                .frame(false),
                        );
                        r.request_focus();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Create Folder").clicked() || enter {
                            let joined = if parent_rel.is_empty() {
                                name.trim().to_string()
                            } else {
                                format!("{}/{}", parent_rel.trim_end_matches('/'), name.trim())
                            };
                            if !joined.is_empty() {
                                backend.create_dir(joined);
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::NewFolder { parent_rel, name };
            }
        }
        PromptModal::RenameEntry {
            old_rel,
            mut new_name,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("Rename Workspace Item")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!("Current: {old_rel}"));
                    ui.add_space(4.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input_frame(p, false).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut new_name)
                                .desired_width(300.0)
                                .frame(false),
                        );
                        r.request_focus();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Rename").clicked() || enter {
                            backend.rename_entry(old_rel.clone(), new_name.clone());
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::RenameEntry { old_rel, new_name };
            }
        }
        PromptModal::DeleteEntry { rel_path, is_dir } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("Confirm Delete")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let what = if is_dir {
                        "folder and all its contents"
                    } else {
                        "file"
                    };
                    ui.label(
                        egui::RichText::new(format!("Permanently delete {what} '{rel_path}'?"))
                            .strong(),
                    );
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if danger_button(ui, p, "Delete Permanently").clicked() {
                            backend.delete_entry(rel_path.clone());
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            }
        }
        PromptModal::RenameSession {
            session_id,
            mut title,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("Rename Conversation")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input_frame(p, false).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut title)
                                .desired_width(300.0)
                                .frame(false),
                        );
                        r.request_focus();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Save Title").clicked() || enter {
                            backend.rename_session(session_id.clone(), title.clone());
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::RenameSession { session_id, title };
            }
        }
        PromptModal::NewArtifact {
            mut title,
            mut kind,
            mut content,
        } => {
            let mut open = true;
            let mut done = false;
            let (modal_w, modal_h) =
                compute_modal_bounds(ctx.screen_rect().size(), 580.0, 460.0);
            let editor_h = (modal_h - 124.0).max(110.0);
            egui::Window::new("New Session Artifact")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .fixed_size([modal_w, modal_h])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut title)
                                    .hint_text("Title")
                                    .desired_width((modal_w - 170.0).max(140.0))
                                    .frame(false),
                            );
                        });
                        egui::ComboBox::from_id_salt("new_art_kind")
                            .selected_text(&kind)
                            .show_ui(ui, |ui| {
                                for k in ["report", "task_list", "plan", "walkthrough"] {
                                    ui.selectable_value(&mut kind, k.into(), k);
                                }
                            });
                    });
                    ui.add_space(6.0);
                    input_frame(p, false).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("new_art_scroll")
                            .min_scrolled_height(editor_h)
                            .max_height(editor_h)
                            .show(ui, |ui| {
                                ui.set_min_height((editor_h - 8.0).max(80.0));
                                ui.add(
                                    egui::TextEdit::multiline(&mut content)
                                        .desired_width(f32::INFINITY)
                                        .font(egui::TextStyle::Monospace)
                                        .hint_text("Markdown content...")
                                        .frame(false),
                                );
                            });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Save Artifact").clicked() {
                            if let Some(sid) = state
                                .snap
                                .as_ref()
                                .and_then(|s| s.active_session.as_ref())
                                .map(|s| s.id.clone())
                            {
                                backend.upsert_artifact(
                                    sid,
                                    if title.trim().is_empty() {
                                        "Notes".into()
                                    } else {
                                        title.clone()
                                    },
                                    kind.clone(),
                                    content.clone(),
                                );
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::NewArtifact {
                    title,
                    kind,
                    content,
                };
            }
        }
        PromptModal::EditPlan { mut markdown } => {
            let mut open = true;
            let mut done = false;
            let mut approved_sid: Option<String> = None;
            let (modal_w, modal_h) =
                compute_modal_bounds(ctx.screen_rect().size(), 680.0, 560.0);
            let editor_h = (modal_h - 88.0).max(120.0);
            egui::Window::new("Edit Implementation Plan")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .fixed_size([modal_w, modal_h])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    input_frame(p, false).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("edit_plan_scroll")
                            .min_scrolled_height(editor_h)
                            .max_height(editor_h)
                            .show(ui, |ui| {
                                ui.set_min_height((editor_h - 8.0).max(90.0));
                                ui.add(
                                    egui::TextEdit::multiline(&mut markdown)
                                        .desired_width(f32::INFINITY)
                                        .font(egui::TextStyle::Monospace)
                                        .frame(false),
                                );
                            });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Approve & Execute Edited Plan").clicked() {
                            if let Some(sid) = state
                                .snap
                                .as_ref()
                                .and_then(|s| s.active_session.as_ref())
                                .map(|s| s.id.clone())
                            {
                                state.is_generating = true;
                                approved_sid = Some(sid.clone());
                                backend.plan_action(
                                    sid,
                                    "execute".into(),
                                    Some(markdown.clone()),
                                    None,
                                );
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Open in Artifacts").clicked() {
                            state.open_stage_tab(StageTab::Artifacts);
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if let Some(sid) = approved_sid {
                state.approve_active_plan_optimistically(&sid);
            }
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::EditPlan { markdown };
            }
        }
        PromptModal::RequestPlanChanges { mut feedback } => {
            let mut open = true;
            let mut done = false;
            let (modal_w, modal_h) =
                compute_modal_bounds(ctx.screen_rect().size(), 500.0, 280.0);
            let editor_h = (modal_h - 88.0).max(96.0);
            egui::Window::new("Request Plan Changes")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .fixed_size([modal_w, modal_h])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    input_frame(p, false).show(ui, |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("req_plan_changes_scroll")
                            .min_scrolled_height(editor_h)
                            .max_height(editor_h)
                            .show(ui, |ui| {
                                ui.set_min_height((editor_h - 8.0).max(70.0));
                                ui.add(
                                    egui::TextEdit::multiline(&mut feedback)
                                        .desired_width(f32::INFINITY)
                                        .hint_text("Describe changes to the plan...")
                                        .frame(false),
                                );
                            });
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Send Feedback").clicked() {
                            if let Some(sid) = state
                                .snap
                                .as_ref()
                                .and_then(|s| s.active_session.as_ref())
                                .map(|s| s.id.clone())
                            {
                                state.is_generating = true;
                                backend.plan_action(
                                    sid,
                                    "request_changes".into(),
                                    None,
                                    Some(feedback.clone()),
                                );
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::RequestPlanChanges { feedback };
            }
        }
        PromptModal::LightboxImage { title, cache_key } => {
            let mut open = true;
            let (modal_w, modal_h) =
                compute_modal_bounds(ctx.screen_rect().size(), 760.0, 540.0);
            egui::Window::new(title)
                .open(&mut open)
                .collapsible(false)
                .fixed_size([modal_w, modal_h])
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    if let Some(tex) = state.textures.get(&cache_key) {
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.add(
                                egui::Image::new(tex)
                                    .max_size(egui::vec2(modal_w - 32.0, modal_h - 48.0))
                                    .corner_radius(CornerRadius::same(8)),
                            );
                        });
                    }
                });
            if !open {
                state.prompt_modal = PromptModal::None;
            }
        }
        PromptModal::CreateMissingNote {
            raw_target,
            mut candidate_rel_path,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("Create Missing Vault Note")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(format!(
                        "No note matched [[{raw_target}]]. Create a new Markdown note inside the active workspace?"
                    ));
                    ui.add_space(6.0);
                    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                    input_frame(p, false).show(ui, |ui| {
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut candidate_rel_path)
                                .desired_width(340.0)
                                .frame(false),
                        );
                        r.request_focus();
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if primary_button(ui, p, "Create & Open").clicked() || enter {
                            let clean = candidate_rel_path.trim().to_string();
                            if !clean.is_empty() {
                                let title = raw_target
                                    .rsplit('/')
                                    .next()
                                    .unwrap_or(&raw_target)
                                    .trim();
                                let initial = format!("# {title}\n\n");
                                backend.create_note_with_content(clean, initial);
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            } else {
                state.prompt_modal = PromptModal::CreateMissingNote {
                    raw_target,
                    candidate_rel_path,
                };
            }
        }
        PromptModal::ConfirmRevertFiles {
            session_id,
            user_msg_idx,
            affected_files,
        } => {
            let mut open = true;
            let mut done = false;
            egui::Window::new("Revert Workspace Files?")
                .open(&mut open)
                .collapsible(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(460.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "This will rewind the conversation and restore {} workspace file(s) back to their pre-turn state:",
                            affected_files.len()
                        ))
                        .color(p.text),
                    );
                    ui.add_space(6.0);
                    egui::ScrollArea::vertical()
                        .id_salt("revert_files_preview_scroll")
                        .max_height(180.0)
                        .show(ui, |ui| {
                            for (rel, existed_before) in &affected_files {
                                ui.horizontal(|ui| {
                                    if *existed_before {
                                        badge(ui, "Restore", p.amber, p.bg_card);
                                    } else {
                                        badge(ui, "Delete", p.red, p.bg_card);
                                    }
                                    ui.label(
                                        egui::RichText::new(rel)
                                            .small()
                                            .monospace()
                                            .color(p.text),
                                    );
                                });
                            }
                        });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        if danger_button(ui, p, "Revert Files").clicked() {
                            backend.rewind_chat(session_id.clone(), user_msg_idx, true, false);
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            }
        }
        PromptModal::ConfirmCloseDirtyTab { tab_idx, rel_path } => {
            let mut open = true;
            let mut done = false;
            let fname = rel_path.rsplit('/').next().unwrap_or(&rel_path);
            egui::Window::new("Unsaved Changes")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.set_max_width(420.0);
                    ui.label(
                        egui::RichText::new(format!(
                            "'{fname}' has unsaved changes. Save before closing?"
                        ))
                        .color(p.text),
                    );
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if primary_button(ui, p, "Save & Close").clicked() {
                            if tab_idx < state.editor_tabs.len() {
                                let tab = state.editor_tabs.remove(tab_idx);
                                if tab.abs_path.as_os_str().is_empty() {
                                    let suggested =
                                        tab.rel_path.rsplit('/').next().unwrap_or("snippet.txt");
                                    backend.save_text_as(suggested.to_string(), tab.content);
                                } else {
                                    backend.save_workspace_file(tab.rel_path.clone(), tab.content);
                                }
                                if state.active_tab_path.as_deref() == Some(&tab.rel_path) {
                                    state.active_tab_path =
                                        state.editor_tabs.last().map(|t| t.rel_path.clone());
                                }
                            }
                            done = true;
                        }
                        if danger_button(ui, p, "Discard").clicked() {
                            if tab_idx < state.editor_tabs.len() {
                                let removed = state.editor_tabs.remove(tab_idx);
                                if state.active_tab_path.as_deref() == Some(&removed.rel_path) {
                                    state.active_tab_path =
                                        state.editor_tabs.last().map(|t| t.rel_path.clone());
                                }
                            }
                            done = true;
                        }
                        if secondary_button(ui, p, "Cancel").clicked() {
                            done = true;
                        }
                    });
                });
            if done || !open {
                state.prompt_modal = PromptModal::None;
            }
        }
    }
}

fn render_onboarding_wizard(
    ctx: &egui::Context,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        return;
    };
    let should_open = state.show_onboarding_wizard
        || (!state.onboarding_dismissed_session && !snap.settings.ui.onboarding_completed);
    if !should_open {
        return;
    }

    let (w, h) = compute_modal_bounds(ctx.screen_rect().size(), 560.0, 390.0);
    let mut open = true;
    let mut finish_wizard = false;
    egui::Window::new("Welcome to Cinder v0.8.0")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([w, h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            let step = state.onboarding_step.min(2);
            ui.horizontal(|ui| {
                badge(ui, &format!("Step {} of 3", step + 1), p.accent_hot, p.bg_card);
                let title = match step {
                    0 => "Privacy Posture & Safety",
                    1 => "Models & Look",
                    _ => "Workspace & Quick Shortcuts",
                };
                ui.label(egui::RichText::new(title).strong().color(p.text));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ghost_button(ui, p, "Skip").clicked() {
                        finish_wizard = true;
                    }
                });
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(10.0);

            match step {
                0 => {
                    ui.label(
                        egui::RichText::new(
                            "Choose how Cinder handles network access. You can switch at any time from the top-right status pill.",
                        )
                        .small()
                        .color(p.muted),
                    );
                    ui.add_space(10.0);
                    let mode = snap.privacy_audit.privacy_mode;
                    if let Some(next_mode) = segmented_control(
                        ui,
                        p,
                        "onboard_privacy_seg",
                        mode,
                        &[
                            (harness_net::PrivacyMode::StrictLocal, "Strict Local (Air-Gapped)"),
                            (harness_net::PrivacyMode::Hybrid, "Hybrid (Cloud + Local)"),
                        ],
                    ) {
                        backend.set_privacy(next_mode);
                    }
                    ui.add_space(10.0);
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let desc = if mode == harness_net::PrivacyMode::StrictLocal {
                            "Strict Local blocks all non-loopback network sockets. Only local GGUF / Ollama models and loopback endpoints can be reached."
                        } else {
                            "Hybrid allows cloud models (Gemini, Anthropic, OpenAI/OpenRouter) and web search while honoring Workspace Rules trust and secret guards."
                        };
                        ui.label(egui::RichText::new(desc).small().color(p.text));
                    });
                }
                1 => {
                    ui.label(
                        egui::RichText::new("Pick your preferred palette colorway and review your hardware.")
                            .small()
                            .color(p.muted),
                    );
                    ui.add_space(8.0);
                    let mut ui_cfg = snap.settings.ui.clone();
                    let mut ui_changed = false;
                    ui.horizontal_wrapped(|ui| {
                        for (k, lbl) in [
                            ("cinder_forge", "Slate"),
                            ("singularity_obsidian", "Obsidian"),
                            ("nordic_slate", "Nordic"),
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
                    if ui_changed {
                        backend.save_ui_and_orch(Some(ui_cfg), None);
                    }
                    ui.add_space(10.0);
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let gpu_lbl = snap
                            .hardware
                            .gpus
                            .first()
                            .map(|g| format!("{} ({} MB VRAM)", g.name, g.vram_total_mb))
                            .unwrap_or_else(|| "CPU / No discrete GPU detected".into());
                        ui.label(
                            egui::RichText::new(format!("Hardware: {gpu_lbl}"))
                                .small()
                                .color(p.text),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "Local models ready: {} · Cloud providers: Settings → Models",
                                snap.local_models.len()
                            ))
                            .small()
                            .color(p.muted),
                        );
                        ui.add_space(6.0);
                        if secondary_button(ui, p, "Open API Keys & Local Vault").clicked() {
                            finish_wizard = true;
                            state.open_models_settings(ModelsSubTab::Providers);
                        }
                    });
                }
                _ => {
                    ui.label(
                        egui::RichText::new("Select an active project workspace or Obsidian vault, and learn top shortcuts:")
                            .small()
                            .color(p.muted),
                    );
                    ui.add_space(8.0);
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(&snap.settings.active_workspace_path)
                                    .small()
                                    .monospace()
                                    .color(p.text),
                            );
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if secondary_button(ui, p, "Choose Folder...").clicked() {
                                    backend.open_folder_picker(
                                        FolderPickTarget::Workspace,
                                        "Select Project or Obsidian Vault Folder",
                                    );
                                }
                            });
                        });
                    });
                    ui.add_space(8.0);
                    for (k, desc) in [
                        ("Ctrl+K", "Quick Switcher: files, chats, models, >commands, /skills"),
                        ("Ctrl+,", "Bento Control Hub & unified searchable Settings"),
                        ("? / Ctrl+/", "Open full Keyboard Shortcuts Cheat Sheet anytime"),
                    ] {
                        ui.horizontal(|ui| {
                            badge(ui, k, p.accent, p.bg_card);
                            ui.label(egui::RichText::new(desc).small().color(p.text));
                        });
                    }
                }
            }

            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    if step > 0
                        && secondary_button_with_icon(ui, p, "Back", Icon::ArrowLeft, false)
                            .clicked()
                    {
                        state.onboarding_step = step.saturating_sub(1);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if step < 2 {
                            if primary_button_with_icon(ui, p, "Next", Icon::ArrowRight, true)
                                .clicked()
                            {
                                state.onboarding_step = step + 1;
                            }
                        } else if primary_button(ui, p, "Finish Setup").clicked() {
                            finish_wizard = true;
                        }
                    });
                });
            });
        });

    if !open {
        finish_wizard = true;
    }
    if finish_wizard {
        let mut next_ui = snap.settings.ui.clone();
        next_ui.onboarding_completed = true;
        backend.save_ui_and_orch(Some(next_ui), None);
        state.show_onboarding_wizard = false;
        state.onboarding_dismissed_session = true;
    }
}

fn render_shortcuts_modal(ctx: &egui::Context, state: &mut GuiState, p: &CinderPalette) {
    if !state.show_shortcuts_modal {
        return;
    }
    let (w, h) = compute_modal_bounds(ctx.screen_rect().size(), 640.0, 440.0);
    let mut open = true;
    egui::Window::new("Keyboard Shortcuts (? / Ctrl+/)")
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .fixed_size([w, h])
        .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("shortcuts_modal_scroll")
                .show(ui, |ui| {
                    let sections: &[(&str, &[(&str, &str)])] = &[
                        (
                            "Navigation & Workspace",
                            &[
                                ("Ctrl+K", "Open Command Palette (>commands, /skills, files, settings)"),
                                ("Ctrl+,", "Open / Close Control Hub Settings"),
                                ("Ctrl+B", "Toggle Left Sidebar (Chats & Files)"),
                                ("Ctrl+E", "Toggle Coding & Knowledge Stage"),
                                ("Ctrl+Shift+W", "Toggle Focus Stage / Chat"),
                                ("Ctrl+Shift+E", "Toggle Workspace File Browser"),
                                ("Ctrl+Shift+F", "Search Past Chats (BM25)"),
                                ("? / Ctrl+/", "Show or Hide This Shortcut Sheet"),
                            ],
                        ),
                        (
                            "Vault, Editor & Chat",
                            &[
                                ("Ctrl+Shift+G", "Open Obsidian Knowledge Graph"),
                                ("Ctrl+Shift+D", "Open Today's Daily Note"),
                                ("Ctrl+S", "Save Active Editor File"),
                                ("Ctrl+F / Ctrl+W", "Find in Editor / Close Active Tab"),
                                ("Ctrl+`", "Toggle Integrated Terminal"),
                                ("Ctrl+V", "Attach Clipboard Screenshot / Image or File"),
                                ("Enter (while busy)", "Queue Mid-Turn Steering Note"),
                                ("Esc", "Close Palette / Modal / Drawer"),
                            ],
                        ),
                        (
                            "Control Hub (Settings)",
                            &[
                                ("1 – 6", "Jump directly to Bento Cards 1–6"),
                                ("/", "Focus Settings Search Bar"),
                                ("Esc", "Return from Section to Control Hub"),
                            ],
                        ),
                    ];
                    for (heading, rows) in sections {
                        ui.label(egui::RichText::new(*heading).strong().color(p.accent_hot));
                        ui.add_space(4.0);
                        p.subcard_frame().show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            for (key, desc) in *rows {
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(142.0, 20.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            badge(ui, key, p.accent, p.bg_elev);
                                        },
                                    );
                                    ui.label(egui::RichText::new(*desc).small().color(p.text));
                                });
                            }
                        });
                        ui.add_space(8.0);
                    }
                });
        });
    if !open {
        state.show_shortcuts_modal = false;
    }
}

fn render_toast_overlay(ctx: &egui::Context, state: &mut GuiState, p: &CinderPalette) {
    let Some((ref msg, is_err, created)) = state.toast else {
        return;
    };
    if created.elapsed() > Duration::from_secs(5) {
        state.toast = None;
        return;
    }

    let col = if is_err { p.red } else { p.accent_hot };
    let mut dismiss = false;
    egui::Area::new(egui::Id::new("cinder_toast_area"))
        .order(egui::Order::Tooltip)
        .anchor(egui::Align2::RIGHT_BOTTOM, [-18.0, -18.0])
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.bg_card)
                .stroke(Stroke::new(1.5_f32, col))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 9))
                .show(ui, |ui| {
                    ui.set_max_width(440.0);
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(msg).color(p.text));
                        if ghost_button(ui, p, "×")
                            .on_hover_text("Dismiss")
                            .clicked()
                        {
                            dismiss = true;
                        }
                    });
                });
        });
    if dismiss {
        state.toast = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_modal_bounds, parse_palette_query, PaletteFilterMode};

    #[test]
    fn compute_modal_bounds_clamps_to_small_and_large_viewports() {
        let (lw, lh) = compute_modal_bounds(egui::vec2(1600.0, 1000.0), 680.0, 560.0);
        assert_eq!((lw, lh), (680.0, 560.0));

        let (sw, sh) = compute_modal_bounds(egui::vec2(540.0, 420.0), 680.0, 560.0);
        assert!(sw <= 540.0 - 48.0, "width {sw} should fit within 540px viewport");
        assert!(sh <= 420.0 - 64.0, "height {sh} should fit within 420px viewport");

        let (tw, th) = compute_modal_bounds(egui::vec2(260.0, 220.0), 680.0, 560.0);
        assert!(tw >= 200.0 && th >= 180.0);
    }

    #[test]
    fn palette_query_parser_handles_command_and_skill_prefixes() {
        assert_eq!(
            parse_palette_query("  > Toggle Stage "),
            (PaletteFilterMode::Commands, "toggle stage".into())
        );
        assert_eq!(
            parse_palette_query("/rust-audit"),
            (PaletteFilterMode::Skills, "rust-audit".into())
        );
        assert_eq!(
            parse_palette_query("notes.md"),
            (PaletteFilterMode::All, "notes.md".into())
        );
    }
}

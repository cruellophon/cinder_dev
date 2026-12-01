use crate::app_state::GuiState;
use crate::backend::{BackendHandle, UiSnapshot};
use crate::theme::{
    badge, danger_button, input_frame, primary_button, secondary_button, setting_group,
    toggle_switch, CinderPalette,
};
use std::sync::Arc;

pub(super) fn render_memory_section(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    setting_group(
        ui,
        p,
        "Persistent Memory Privacy",
        "USER.md and workspace MEMORY.md are scrubbed for secrets/prompt-injections and stored privately under AppData/memory/.",
        |ui| {
            let mut local_only = snap.settings.local_only_memory;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Keep persistent memory local-only")
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        egui::RichText::new(
                            "When enabled, USER.md and MEMORY.md are omitted from cloud model prompts.",
                        )
                        .small()
                        .color(p.muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, p, &mut local_only).changed() {
                        backend.update_settings(move |s| {
                            s.local_only_memory = local_only;
                        });
                    }
                });
            });

            ui.add_space(10.0);
            ui.separator();
            ui.add_space(8.0);

            let mut require_approval = snap.settings.memory_require_approval;
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Review agent memory updates before saving")
                            .strong()
                            .color(p.text),
                    );
                    ui.label(
                        egui::RichText::new(
                            "When enabled, agent memory_manage writes queue in the Memory Review Inbox below until you approve or reject them.",
                        )
                        .small()
                        .color(p.muted),
                    );
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if toggle_switch(ui, p, &mut require_approval).changed() {
                        backend.update_settings(move |s| {
                            s.memory_require_approval = require_approval;
                        });
                    }
                });
            });
        },
    );

    ui.add_space(14.0);

    setting_group(
        ui,
        p,
        "Memory Review Inbox",
        "Inspect proposed persistent memory updates before writing them to USER.md or MEMORY.md.",
        |ui| {
            if snap.memory.pending_proposals.is_empty() {
                ui.label(
                    egui::RichText::new("No pending memory proposals waiting for review.")
                        .small()
                        .color(p.muted),
                );
            } else {
                for prop in snap.memory.pending_proposals.iter().take(12) {
                    let (scope_lbl, current_content) = match prop.scope {
                        harness_core::MemoryScope::User => ("USER.md", snap.memory.user_memory.as_str()),
                        harness_core::MemoryScope::Workspace => {
                            ("MEMORY.md", snap.memory.workspace_memory.as_str())
                        }
                    };
                    let is_editing =
                        state.editing_memory_proposal_id.as_deref() == Some(prop.id.as_str());
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, scope_lbl, p.accent, p.bg_elev);
                            badge(ui, &prop.action, p.amber, p.bg_elev);
                            ui.label(egui::RichText::new(&prop.summary).small().strong());
                            ui.label(
                                egui::RichText::new(prop.timestamp.format("%m-%d %H:%M").to_string())
                                    .small()
                                    .color(p.muted),
                            );
                        });
                        if !prop.rationale.is_empty() {
                            ui.label(
                                egui::RichText::new(format!("Why: {}", prop.rationale))
                                    .small()
                                    .color(p.muted),
                            );
                        }
                        ui.add_space(6.0);
                        if is_editing {
                            input_frame(p, false).show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(&mut state.editing_memory_proposal_draft)
                                        .desired_rows(5)
                                        .desired_width(f32::INFINITY)
                                        .frame(false),
                                );
                            });
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if primary_button(ui, p, "Save & Approve").clicked() {
                                    let edited = state.editing_memory_proposal_draft.clone();
                                    backend.approve_memory_proposal(prop.id.clone(), Some(edited));
                                    state.editing_memory_proposal_id = None;
                                    state.editing_memory_proposal_draft.clear();
                                }
                                if secondary_button(ui, p, "Cancel").clicked() {
                                    state.editing_memory_proposal_id = None;
                                    state.editing_memory_proposal_draft.clear();
                                }
                            });
                        } else {
                            let diff_str = harness_tools::compute_unified_diff(
                                scope_lbl,
                                current_content,
                                &prop.proposed_content,
                            );
                            render_compact_diff_preview(ui, p, &diff_str, &prop.proposed_content, 18);
                            ui.add_space(6.0);
                            ui.horizontal(|ui| {
                                if primary_button(ui, p, "Approve").clicked() {
                                    backend.approve_memory_proposal(prop.id.clone(), None);
                                }
                                if secondary_button(ui, p, "Edit").clicked() {
                                    state.editing_memory_proposal_id = Some(prop.id.clone());
                                    state.editing_memory_proposal_draft =
                                        prop.proposed_content.clone();
                                }
                                if danger_button(ui, p, "Reject").clicked() {
                                    backend.reject_memory_proposal(prop.id.clone());
                                }
                            });
                        }
                    });
                    ui.add_space(6.0);
                }
            }
        },
    );

    ui.add_space(14.0);

    setting_group(
        ui,
        p,
        "Global Preferences (USER.md)",
        "Cross-project style, workflow preferences, and personal context (~600 tokens max).",
        |ui| {
            let user_cnt = state.user_memory_draft.chars().count();
            let user_max = snap.memory.user_max_chars.max(1);
            let user_over = user_cnt > user_max;
            ui.horizontal(|ui| {
                badge(
                    ui,
                    &format!("{user_cnt} / {user_max} chars"),
                    if user_over { p.amber } else { p.green },
                    p.bg_elev,
                );
                ui.label(
                    egui::RichText::new("Scrubbed & bounded (~600 tokens)")
                        .small()
                        .color(p.muted),
                );
            });
            ui.add_space(6.0);
            input_frame(p, false).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut state.user_memory_draft)
                        .hint_text("- Prefer concise technical answers\n- Always run cargo test before finishing...")
                        .desired_rows(5)
                        .desired_width(f32::INFINITY)
                        .frame(false),
                );
                if r.changed() {
                    state.user_memory_dirty = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, p, "Save USER.md").clicked() {
                    state.user_memory_dirty = false;
                    backend.save_memory(
                        harness_core::MemoryScope::User,
                        state.user_memory_draft.clone(),
                        "Edited USER.md in Settings".into(),
                    );
                }
                if secondary_button(ui, p, "Clear").clicked() {
                    state.user_memory_draft.clear();
                    state.user_memory_dirty = false;
                    backend.save_memory(
                        harness_core::MemoryScope::User,
                        String::new(),
                        "Cleared USER.md".into(),
                    );
                }
            });
        },
    );

    ui.add_space(14.0);

    setting_group(
        ui,
        p,
        "Workspace Memory (MEMORY.md)",
        "Project conventions and durable debugging discoveries keyed privately to this folder (~1000 tokens max).",
        |ui| {
            let has_ws = !snap.memory.workspace_key.is_empty();
            if !has_ws {
                ui.label(
                    egui::RichText::new(
                        "Open a persistent project workspace folder to edit workspace MEMORY.md (standalone scratchpads do not persist project memory).",
                    )
                    .small()
                    .color(p.muted),
                );
                return;
            }
            let ws_cnt = state.ws_memory_draft.chars().count();
            let ws_max = snap.memory.workspace_max_chars.max(1);
            let ws_over = ws_cnt > ws_max;
            ui.horizontal(|ui| {
                badge(
                    ui,
                    &format!("{ws_cnt} / {ws_max} chars"),
                    if ws_over { p.amber } else { p.green },
                    p.bg_elev,
                );
                badge(
                    ui,
                    &format!("key: {}", snap.memory.workspace_key),
                    p.muted,
                    p.bg_elev,
                );
            });
            ui.add_space(6.0);
            input_frame(p, false).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut state.ws_memory_draft)
                        .hint_text("- Key build/test commands\n- Architectural decisions and invariants...")
                        .desired_rows(6)
                        .desired_width(f32::INFINITY)
                        .frame(false),
                );
                if r.changed() {
                    state.ws_memory_dirty = true;
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if primary_button(ui, p, "Save MEMORY.md").clicked() {
                    state.ws_memory_dirty = false;
                    backend.save_memory(
                        harness_core::MemoryScope::Workspace,
                        state.ws_memory_draft.clone(),
                        "Edited MEMORY.md in Settings".into(),
                    );
                }
                if secondary_button(ui, p, "Clear").clicked() {
                    state.ws_memory_draft.clear();
                    state.ws_memory_dirty = false;
                    backend.save_memory(
                        harness_core::MemoryScope::Workspace,
                        String::new(),
                        "Cleared MEMORY.md".into(),
                    );
                }
            });
        },
    );

    ui.add_space(14.0);

    setting_group(
        ui,
        p,
        "Recent Memory Revisions",
        "Auto-memory and manual edits are reversible with 1-click Undo.",
        |ui| {
            if snap.memory.recent_revisions.is_empty() {
                ui.label(
                    egui::RichText::new("No persistent memory revisions recorded yet.")
                        .small()
                        .color(p.muted),
                );
            } else {
                for rev in snap.memory.recent_revisions.iter().take(12) {
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            let scope_lbl = match rev.scope {
                                harness_core::MemoryScope::User => "USER.md",
                                harness_core::MemoryScope::Workspace => "MEMORY.md",
                            };
                            badge(ui, scope_lbl, p.accent, p.bg_elev);
                            ui.label(egui::RichText::new(&rev.summary).small().strong());
                            ui.label(
                                egui::RichText::new(rev.created_at.format("%m-%d %H:%M").to_string())
                                    .small()
                                    .color(p.muted),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if rev.undone {
                                        badge(ui, "Undone", p.muted, p.bg_elev);
                                    } else if secondary_button(ui, p, "Undo").clicked() {
                                        backend.undo_memory_revision(rev.id.clone());
                                    }
                                },
                            );
                        });
                        let scope_lbl = match rev.scope {
                            harness_core::MemoryScope::User => "USER.md",
                            harness_core::MemoryScope::Workspace => "MEMORY.md",
                        };
                        let diff_str = harness_tools::compute_unified_diff(
                            scope_lbl,
                            &rev.previous_content,
                            &rev.new_content,
                        );
                        egui::CollapsingHeader::new(
                            egui::RichText::new("View diff").small().color(p.muted),
                        )
                        .id_salt(("mem_rev_diff", &rev.id))
                        .show(ui, |ui| {
                            render_compact_diff_preview(ui, p, &diff_str, &rev.new_content, 40);
                        });
                    });
                    ui.add_space(4.0);
                }
            }
        },
    );
}

fn render_compact_diff_preview(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    diff: &str,
    fallback_plain: &str,
    max_lines: usize,
) {
    let text = if diff.trim().is_empty() {
        fallback_plain
    } else {
        diff
    };
    egui::Frame::new()
        .fill(p.bg_elev)
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for (idx, line) in text.lines().take(max_lines).enumerate() {
                let col = if line.starts_with('+') && !line.starts_with("+++") {
                    p.green
                } else if line.starts_with('-') && !line.starts_with("---") {
                    p.red
                } else if line.starts_with("@@") {
                    p.accent
                } else {
                    p.muted
                };
                ui.label(egui::RichText::new(line).monospace().small().color(col));
                if idx + 1 == max_lines && text.lines().nth(max_lines).is_some() {
                    ui.label(egui::RichText::new("... (truncated)").small().color(p.muted));
                }
            }
        });
}


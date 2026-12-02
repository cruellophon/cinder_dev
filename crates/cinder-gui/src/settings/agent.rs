use super::models::fixed_label_col;
use crate::app_state::GuiState;
use crate::backend::{BackendHandle, UiSnapshot};
use crate::customizations::HARNESS_MODULE_DEFS;
use crate::theme::{
    badge, input_frame, primary_button, secondary_button, setting_group, setting_row_item,
    toggle_switch, CinderPalette,
};
use egui::Stroke;
use harness_store::AllowedRuntimeEntry;
use harness_tools::runtime_presets;
use std::sync::Arc;

pub(super) fn render_agent_section(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    setting_group(
        ui,
        p,
        "Tool Approvals",
        "Control automatic approval for workspace edits and safe commands.",
        |ui| {
            let mut auto_edits = snap.settings.auto_approve_edits;
            setting_row_item(
                ui,
                p,
                "Auto-approve workspace edits",
                "Write or patch files inside the active workspace without pausing for confirmation.",
                true,
                |ui| {
                    if toggle_switch(ui, p, &mut auto_edits).changed() {
                        backend.update_settings(move |s| {
                            s.auto_approve_edits = auto_edits;
                        });
                    }
                },
            );

            let mut auto_cmds = snap.settings.auto_approve_commands;
            setting_row_item(
                ui,
                p,
                "Auto-approve workspace commands",
                "Run non-destructive build/test shell commands in the active workspace automatically.",
                false,
                |ui| {
                    if toggle_switch(ui, p, &mut auto_cmds).changed() {
                        backend.update_settings(move |s| {
                            s.auto_approve_commands = auto_cmds;
                        });
                    }
                },
            );
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Allowed CLI Runtimes (Opt-In · Posture 2)",
        "Off by default. Only runtimes you add and enable here can be requested via `run_local_software` — every execution pauses for manual approval inside a scrubbed, timeout-bounded environment and is never shared in cloud system prompts.",
        |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                if secondary_button(ui, p, "Auto-Detect Runtimes").clicked() {
                    let discovered = harness_tools::discover_installed_runtimes();
                    let mut existing_ids: std::collections::HashSet<String> = snap
                        .settings
                        .allowed_runtimes
                        .iter()
                        .map(|r| r.id.to_ascii_lowercase())
                        .collect();
                    let new_entries: Vec<AllowedRuntimeEntry> = discovered
                        .into_iter()
                        .filter(|rt| existing_ids.insert(rt.id.to_ascii_lowercase()))
                        .collect();
                    let added_cnt = new_entries.len();
                    if added_cnt > 0 {
                        backend.update_settings(move |s| {
                            for rt in new_entries {
                                if !s
                                    .allowed_runtimes
                                    .iter()
                                    .any(|e| e.id.eq_ignore_ascii_case(&rt.id))
                                {
                                    s.allowed_runtimes.push(rt);
                                }
                            }
                        });
                        state.set_toast(
                            format!("Detected {added_cnt} installed runtime(s) and enabled them."),
                            false,
                        );
                    } else {
                        state.set_toast("All installed runtimes are already configured.", false);
                    }
                }
            });
            ui.add_space(6.0);
            if snap.settings.allowed_runtimes.is_empty() {
                ui.label(
                    egui::RichText::new(
                        "No local CLI runtimes allowed yet (`run_local_software` tool is completely disabled).",
                    )
                    .small()
                    .color(p.muted),
                );
            } else {
                let mut toggle_idx: Option<(usize, bool)> = None;
                let mut remove_idx: Option<usize> = None;
                for (idx, rt) in snap.settings.allowed_runtimes.iter().enumerate() {
                    let mut enabled = rt.enabled;
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            if toggle_switch(ui, p, &mut enabled).changed() {
                                toggle_idx = Some((idx, enabled));
                            }
                            ui.vertical(|ui| {
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new(&rt.label).strong().color(p.text));
                                    badge(ui, &rt.id, p.amber, p.bg_elev);
                                });
                                ui.label(
                                    egui::RichText::new(&rt.executable)
                                        .monospace()
                                        .small()
                                        .color(p.muted),
                                );
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(ui, p, "Remove").clicked() {
                                        remove_idx = Some(idx);
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(4.0);
                }
                if let Some((idx, next_en)) = toggle_idx {
                    backend.update_settings(move |s| {
                        if let Some(item) = s.allowed_runtimes.get_mut(idx) {
                            item.enabled = next_en;
                        }
                    });
                }
                if let Some(idx) = remove_idx {
                    backend.update_settings(move |s| {
                        if idx < s.allowed_runtimes.len() {
                            s.allowed_runtimes.remove(idx);
                        }
                    });
                }
            }

            ui.add_space(6.0);
            let presets = runtime_presets();
            let selected_preset_lbl = presets
                .iter()
                .find(|(id, _, _)| *id == state.runtime_preset_draft)
                .map(|(_, lbl, _)| *lbl)
                .unwrap_or("Custom Runtime");

            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                egui::ComboBox::from_id_salt("settings_allowed_runtime_preset_combo")
                    .selected_text(selected_preset_lbl)
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for &(id, lbl, exe) in presets {
                            if ui
                                .selectable_label(state.runtime_preset_draft == id, lbl)
                                .clicked()
                            {
                                state.runtime_preset_draft = id.to_string();
                                state.runtime_label_draft = lbl.to_string();
                                state.runtime_exec_draft = exe.to_string();
                            }
                        }
                        if ui
                            .selectable_label(
                                state.runtime_preset_draft == "custom",
                                "Custom Runtime...",
                            )
                            .clicked()
                        {
                            state.runtime_preset_draft = "custom".into();
                            if state.runtime_label_draft.trim().is_empty() {
                                state.runtime_label_draft = "Custom CLI".into();
                            }
                        }
                    });
                if state.runtime_preset_draft == "custom" {
                    input_frame(p, false).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.runtime_label_draft)
                                .hint_text("Label (e.g. Racket)")
                                .desired_width(120.0)
                                .frame(false),
                        );
                    });
                }
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.runtime_exec_draft)
                            .hint_text("Executable name or full path (e.g. racket)")
                            .desired_width(220.0)
                            .frame(false),
                    );
                });
                let can_add_rt = !state.runtime_exec_draft.trim().is_empty()
                    && !state.runtime_label_draft.trim().is_empty();
                if ui
                    .add_enabled_ui(can_add_rt, |ui| primary_button(ui, p, "+ Allow Runtime"))
                    .inner
                    .clicked()
                {
                    let raw_id_src = if state.runtime_preset_draft == "custom" {
                        state.runtime_label_draft.trim()
                    } else {
                        state.runtime_preset_draft.trim()
                    };
                    let clean_id: String = raw_id_src
                        .chars()
                        .map(|c| {
                            if c.is_ascii_alphanumeric() {
                                c.to_ascii_lowercase()
                            } else {
                                '_'
                            }
                        })
                        .collect::<String>()
                        .trim_matches('_')
                        .to_string();
                    let final_id = if clean_id.is_empty() {
                        "runtime".into()
                    } else {
                        clean_id
                    };
                    let lbl = state.runtime_label_draft.trim().to_string();
                    let exe = state.runtime_exec_draft.trim().to_string();
                    backend.update_settings(move |s| {
                        if let Some(existing) =
                            s.allowed_runtimes.iter_mut().find(|r| r.id == final_id)
                        {
                            existing.label = lbl;
                            existing.executable = exe;
                            existing.enabled = true;
                        } else {
                            s.allowed_runtimes.push(AllowedRuntimeEntry {
                                id: final_id,
                                label: lbl,
                                executable: exe,
                                enabled: true,
                            });
                        }
                    });
                    state.set_toast("Added opt-in allowed CLI runtime.", false);
                }
            });
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Orchestrator & Sub-Agent Models",
        "Pair a dedicated Planner, Executor, and Vision Sub-Agent (for OCR, screenshots, and images).",
        |ui| {
            let models = state.selectable_models(true);
            let mut orch = snap.settings.orchestrator.clone();
            let mut orch_changed = false;

            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Planner Model", p.text);
                let cur_planner_lbl = if orch.planner_model_id.trim().is_empty()
                    || orch.planner_model_id.eq_ignore_ascii_case("auto")
                {
                    "Auto (Best Planner Model)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.planner_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_planner")
                    .selected_text(cur_planner_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.planner_model_id.trim().is_empty()
                                    || orch.planner_model_id.eq_ignore_ascii_case("auto"),
                                "Auto (Best Planner Model)",
                            )
                            .clicked()
                        {
                            orch.planner_model_id.clear();
                            orch_changed = true;
                        }
                        for m in &models {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.planner_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.planner_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Executor Model", p.text);
                let cur_exec_lbl = if orch.executor_model_id.trim().is_empty()
                    || orch.executor_model_id.eq_ignore_ascii_case("auto")
                {
                    "Auto (Best Execution Model)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.executor_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_executor")
                    .selected_text(cur_exec_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.executor_model_id.trim().is_empty()
                                    || orch.executor_model_id.eq_ignore_ascii_case("auto"),
                                "Auto (Best Execution Model)",
                            )
                            .clicked()
                        {
                            orch.executor_model_id.clear();
                            orch_changed = true;
                        }
                        for m in &models {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.executor_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.executor_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Vision Sub-Agent", p.text);
                let cur_vision_lbl = if orch.vision_model_id.trim().is_empty() {
                    "Auto (Best Vision Model)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.vision_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_vision")
                    .selected_text(cur_vision_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.vision_model_id.trim().is_empty(),
                                "Auto (Best Vision Model)",
                            )
                            .clicked()
                        {
                            orch.vision_model_id.clear();
                            orch_changed = true;
                        }
                        for m in &models {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.vision_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.vision_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Research Sub-Agent", p.text);
                let cur_research_lbl = if orch.research_model_id.trim().is_empty()
                    || orch.research_model_id.eq_ignore_ascii_case("auto")
                {
                    "Auto (Best Research Model)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.research_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_research")
                    .selected_text(cur_research_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.research_model_id.trim().is_empty()
                                    || orch.research_model_id.eq_ignore_ascii_case("auto"),
                                "Auto (Best Research Model)",
                            )
                            .clicked()
                        {
                            orch.research_model_id.clear();
                            orch_changed = true;
                        }
                        for m in &models {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.research_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.research_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Expert Sub-Agent", p.text);
                let cur_expert_lbl = if orch.expert_model_id.trim().is_empty()
                    || orch.expert_model_id.eq_ignore_ascii_case("auto")
                {
                    "Auto (Best Expert Model)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.expert_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_expert")
                    .selected_text(cur_expert_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.expert_model_id.trim().is_empty()
                                    || orch.expert_model_id.eq_ignore_ascii_case("auto"),
                                "Auto (Best Expert Model)",
                            )
                            .clicked()
                        {
                            orch.expert_model_id.clear();
                            orch_changed = true;
                        }
                        for m in &models {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.expert_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.expert_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Outsource Target", p.text);
                let cur_outsource_lbl = if orch.outsource_model_id.trim().is_empty()
                    || orch.outsource_model_id.eq_ignore_ascii_case("auto")
                {
                    "Auto (Tier-Matched Cloud)".to_string()
                } else {
                    crate::app_state::resolve_model_display_name(snap, &orch.outsource_model_id)
                };
                egui::ComboBox::from_id_salt("settings_orch_outsource")
                    .selected_text(cur_outsource_lbl)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        if ui
                            .selectable_label(
                                orch.outsource_model_id.trim().is_empty()
                                    || orch.outsource_model_id.eq_ignore_ascii_case("auto"),
                                "Auto (Tier-Matched Cloud)",
                            )
                            .clicked()
                        {
                            orch.outsource_model_id.clear();
                            orch_changed = true;
                        }
                        for m in models.iter().filter(|m| !m.id.starts_with("local::")) {
                            let lbl = format!("[{}] {}", m.provider_label, m.display_name);
                            if ui
                                .selectable_label(orch.outsource_model_id == m.id, lbl)
                                .clicked()
                            {
                                orch.outsource_model_id = m.id.clone();
                                orch_changed = true;
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                fixed_label_col(ui, 128.0, "Max Auto Steps", p.text);
                if ui
                    .add(
                        egui::Slider::new(&mut orch.max_autonomous_steps, 2..=32)
                            .text("steps"),
                    )
                    .on_hover_text(
                        "Autonomous tool steps allowed per turn before asking to grant additional contingent",
                    )
                    .changed()
                {
                    orch_changed = true;
                }
            });

            ui.add_space(6.0);
            let y = ui.cursor().top();
            ui.painter()
                .hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, p.border));
            ui.add_space(4.0);

            setting_row_item(
                ui,
                p,
                "Pause for Plan Review before Executor runs",
                "Require approval of the generated plan before applying code edits.",
                true,
                |ui| {
                    if toggle_switch(ui, p, &mut orch.review_before_execute).changed() {
                        orch_changed = true;
                    }
                },
            );
            setting_row_item(
                ui,
                p,
                "Auto-verify workspace after edits",
                "Automatically run workspace build/check hooks when the Executor finishes.",
                false,
                |ui| {
                    if toggle_switch(ui, p, &mut orch.auto_verify_after_edits).changed() {
                        orch_changed = true;
                    }
                },
            );

            if orch_changed {
                backend.save_ui_and_orch(None, Some(orch));
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Enabled Runtime Modules",
        "Control which agent tool capabilities are exposed to models.",
        |ui| {
            let mut enabled = snap.settings.ui.enabled_modules.clone();
            let mut chg = false;
            let len = HARNESS_MODULE_DEFS.len();
            for (idx, (mid, title, desc)) in HARNESS_MODULE_DEFS.iter().enumerate() {
                let mut on = enabled.iter().any(|x| x == mid);
                let with_div = idx + 1 < len;
                setting_row_item(ui, p, title, desc, with_div, |ui| {
                    if toggle_switch(ui, p, &mut on).changed() {
                        chg = true;
                        if on {
                            if !enabled.iter().any(|x| x == mid) {
                                enabled.push((*mid).to_string());
                            }
                        } else {
                            enabled.retain(|x| x != mid);
                        }
                    }
                });
            }
            if chg {
                let mut u = snap.settings.ui.clone();
                u.enabled_modules = enabled;
                backend.save_ui_and_orch(Some(u), None);
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Global Custom Instructions",
        "Appended automatically to every conversation system prompt.",
        |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, p, "Save Instructions").clicked() {
                        let mut u = snap.settings.ui.clone();
                        u.custom_system_prompt = state.custom_sys_draft.clone();
                        backend.save_ui_and_orch(Some(u), None);
                        state.set_toast("Saved custom instructions.", false);
                    }
                });
            });
            ui.add_space(6.0);
            input_frame(p, false).show(ui, |ui| {
                ui.add(
                    egui::TextEdit::multiline(&mut state.custom_sys_draft)
                        .desired_rows(4)
                        .desired_width(f32::INFINITY)
                        .hint_text("Appended to every conversation...")
                        .frame(false),
                );
            });
        },
    );
}


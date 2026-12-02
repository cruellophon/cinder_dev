use crate::app_state::{
    AutomationPlaybook, AutomationsSubTab, ExtensionsSubTab, GuiState, ModelsSubTab,
};
use crate::backend::{BackendHandle, FolderPickTarget};
use crate::icons::Icon;
use crate::theme::{
    badge, danger_button, empty_state_block, ghost_button, input_frame, primary_button,
    secondary_button, secondary_button_with_icon, segmented_control, setting_group, toggle_switch,
    CinderPalette,
};
use harness_store::{AgentMode, SkillDefinition};
use std::path::PathBuf;
use std::sync::Arc;

pub const HARNESS_MODULE_DEFS: &[(&str, &str, &str)] = &[
    ("fs_read", "Filesystem Read", "list_dir, read_file, search_files, PDF extract"),
    ("fs_write", "Filesystem Write", "write_file, edit_file with TurnCheckpoints"),
    ("shell", "Shell & Verification", "run_command & verify_workspace inside project"),
    ("rag", "Offline Codex RAG", "BM25 offline search_knowledge index"),
    ("subagents", "Research Subagents", "delegate_research isolated context helper"),
    ("web", "Brave Web Search", "web_search (blocked under Strict Local mode)"),
];

pub(crate) fn render_skills_tab(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        return;
    };

    setting_group(
        ui,
        p,
        "Offline Knowledge Index (Codex RAG)",
        "BM25 local full-text search across source files inside your active project.",
        |ui| {
            ui.horizontal(|ui| {
                if let Some(ref st) = state.kb_stats {
                    ui.label(
                        egui::RichText::new(format!(
                            "Indexed {} files · {} chunks",
                            st.total_files, st.total_chunks
                        ))
                        .small()
                        .color(p.green),
                    );
                    if st.has_dense_embeddings {
                        badge(
                            ui,
                            &format!(
                                "Hybrid BM25 + {}",
                                st.embedding_model.as_deref().unwrap_or("Local Embed")
                            ),
                            p.green,
                            p.bg_elev,
                        );
                    } else {
                        badge(ui, "BM25 Keyword Index", p.muted, p.bg_elev);
                    }
                } else {
                    ui.label(
                        egui::RichText::new("Build an offline index for fast local retrieval.")
                            .small()
                            .color(p.muted),
                    );
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, p, "Index Active Workspace Offline").clicked() {
                        backend.index_kb();
                    }
                });
            });

            ui.add_space(8.0);
            let mut enable_embed = snap.settings.rag_enable_embeddings;
            ui.horizontal_wrapped(|ui| {
                if toggle_switch(ui, p, &mut enable_embed).changed() {
                    backend.update_settings(move |s| {
                        s.rag_enable_embeddings = enable_embed;
                    });
                }
                ui.label(
                    egui::RichText::new("Local dense embeddings (loopback llama-server / Ollama)")
                        .small()
                        .color(p.text),
                );
                if enable_embed {
                    let mut model_draft = snap.settings.rag_embedding_model.clone();
                    input_frame(p, false).show(ui, |ui| {
                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut model_draft)
                                .hint_text("Optional embed model (e.g. nomic-embed-text)")
                                .desired_width(210.0)
                                .frame(false),
                        );
                        if resp.changed() {
                            backend.update_settings(move |s| {
                                s.rag_embedding_model = model_draft;
                            });
                        }
                    });
                }
            });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.kb_query)
                            .hint_text("Search offline knowledge index...")
                            .desired_width((ui.available_width() - 96.0).max(180.0))
                            .frame(false),
                    );
                });
                if secondary_button(ui, p, "Search").clicked() && !state.kb_query.trim().is_empty()
                {
                    backend.search_kb(state.kb_query.clone());
                }
            });

            for hit in &state.kb_hits {
                ui.add_space(6.0);
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&hit.rel_path).monospace().strong());
                        badge(ui, &hit.location, p.amber, p.bg_elev);
                    });
                    ui.label(egui::RichText::new(&hit.snippet).small().color(p.muted));
                });
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Slash Skills (/skill)",
        "Reusable prompt workflows triggered via `/slug` in the chat composer.",
        |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} installed skills", snap.skills.len()))
                        .small()
                        .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let lbl = if state.show_new_skill_form {
                        "Close Form"
                    } else {
                        "+ New Custom Skill"
                    };
                    if secondary_button(ui, p, lbl).clicked() {
                        state.show_new_skill_form = !state.show_new_skill_form;
                    }
                });
            });

            if state.show_new_skill_form {
                ui.add_space(8.0);
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(egui::RichText::new("Create Custom Workspace Skill").strong());
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.skill_slug)
                                    .hint_text("slug (e.g. proof)")
                                    .desired_width(130.0)
                                    .frame(false),
                            );
                        });
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.skill_name)
                                    .hint_text("Display Name")
                                    .desired_width(160.0)
                                    .frame(false),
                            );
                        });
                        egui::ComboBox::from_id_salt("skill_mode_combo")
                            .selected_text(format!("{:?}", state.skill_mode))
                            .show_ui(ui, |ui| {
                                for m in [
                                    AgentMode::Auto,
                                    AgentMode::Plan,
                                    AgentMode::Agent,
                                    AgentMode::Orchestrator,
                                    AgentMode::Chat,
                                ] {
                                    ui.selectable_value(&mut state.skill_mode, m, format!("{:?}", m));
                                }
                            });
                    });
                    ui.add_space(6.0);
                    input_frame(p, false).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut state.skill_desc)
                                .hint_text("Short description...")
                                .desired_width(f32::INFINITY)
                                .frame(false),
                        );
                    });
                    ui.add_space(6.0);
                    input_frame(p, false).show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(&mut state.skill_prompt)
                                .hint_text("Prompt template (use {input})...")
                                .desired_rows(3)
                                .desired_width(f32::INFINITY)
                                .frame(false),
                        );
                    });
                    ui.add_space(8.0);
                    if primary_button(ui, p, "Save Custom Skill").clicked() {
                        let slug = state.skill_slug.trim().to_string();
                        if !slug.is_empty() {
                            let name = if state.skill_name.trim().is_empty() {
                                slug.clone()
                            } else {
                                state.skill_name.trim().to_string()
                            };
                            backend.save_skill(SkillDefinition {
                                slug,
                                name,
                                description: state.skill_desc.clone(),
                                prompt_template: state.skill_prompt.clone(),
                                recommended_mode: state.skill_mode,
                                is_builtin: false,
                            });
                            state.skill_slug.clear();
                            state.skill_name.clear();
                            state.skill_desc.clear();
                            state.skill_prompt.clear();
                            state.show_new_skill_form = false;
                        }
                    }
                });
            }

            ui.add_space(8.0);
            for sk in &snap.skills {
                let latest_rev = snap
                    .skill_ledger
                    .revisions
                    .iter()
                    .rev()
                    .find(|r| r.slug == sk.slug)
                    .cloned();
                let adv = harness_core::scan_skill_content(&sk.prompt_template);
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            egui::RichText::new(format!("/{}", sk.slug))
                                .monospace()
                                .strong()
                                .color(p.accent_hot),
                        );
                        ui.label(egui::RichText::new(&sk.name).strong());
                        badge(
                            ui,
                            &format!("{:?}", sk.recommended_mode),
                            if sk.is_builtin { p.muted } else { p.amber },
                            p.bg_elev,
                        );
                        if !sk.is_builtin {
                            if adv.is_clean {
                                badge(ui, "Scan Clean", p.green, p.bg_elev);
                            } else {
                                let warn_tip = adv.warnings.join("\n");
                                let lbl = format!("{} advisory", adv.warnings.len());
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(lbl).small().strong().color(p.amber),
                                    )
                                    .sense(egui::Sense::hover()),
                                )
                                .on_hover_text(warn_tip);
                            }
                        }
                        if let Some(ref rev) = latest_rev {
                            let short_sha = &rev.sha256[..rev.sha256.len().min(8)];
                            badge(
                                ui,
                                &format!("v{} · {short_sha}", rev.version),
                                p.purple,
                                p.bg_elev,
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !sk.is_builtin {
                                let del_scope = latest_rev
                                    .as_ref()
                                    .map(|r| r.scope.clone())
                                    .unwrap_or_else(|| "auto".into());
                                if danger_button(ui, p, "Delete").clicked() {
                                    backend.delete_skill(sk.slug.clone(), del_scope);
                                }
                            }
                            if let Some(ref rev) = latest_rev {
                                if secondary_button(ui, p, "Rollback")
                                    .on_hover_text("Restore previous skill revision via SHA-256 ledger")
                                    .clicked()
                                {
                                    backend.rollback_skill(rev.id.clone());
                                }
                            }
                        });
                    });
                    ui.label(egui::RichText::new(&sk.description).small().color(p.muted));
                });
                ui.add_space(4.0);
            }
        },
    );
}

pub(crate) fn render_mcp_tab(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        return;
    };

    setting_group(
        ui,
        p,
        "Registered MCP Servers",
        "Inspect live tool schemas, toggle availability, or import Antigravity servers.",
        |ui| {
            if snap.mcp_servers.is_empty() {
                if empty_state_block(
                    ui,
                    p,
                    Icon::Blocks,
                    "No MCP servers registered",
                    "Install pre-verified MCP servers in Plugins & Deps or add a custom stdio/HTTP server below.",
                    Some("Browse Curated Plugins"),
                ) {
                    state.extensions_sub_tab = ExtensionsSubTab::Plugins;
                }
            } else {
                for (idx, s) in snap.mcp_servers.iter().enumerate() {
                    if idx > 0 {
                        ui.add_space(6.0);
                    }
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&s.name).strong().color(p.text));
                            badge(ui, &s.transport, p.muted, p.bg_elev);
                            badge(ui, &s.source, p.purple, p.bg_elev);
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if danger_button(ui, p, "Remove").clicked() {
                                        backend.remove_mcp(s.id.clone());
                                    }
                                    if secondary_button(ui, p, "Test Tools").clicked() {
                                        backend.probe_mcp(s.id.clone());
                                    }
                                    let mut en = s.enabled;
                                    if toggle_switch(ui, p, &mut en).changed() {
                                        backend.toggle_mcp(s.id.clone(), en);
                                    }
                                },
                            );
                        });
                        ui.label(
                            egui::RichText::new(&s.target)
                                .monospace()
                                .small()
                                .color(p.muted),
                        );
                        if let Some(probe) = state.mcp_probes.get(&s.id) {
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                if probe.ok {
                                    badge(
                                        ui,
                                        &format!("{} · {}ms", probe.server_info, probe.latency_ms),
                                        p.muted,
                                        p.bg_elev,
                                    );
                                    for t in &probe.tools {
                                        badge(ui, &t.tool_name, p.green, p.bg_elev);
                                    }
                                } else {
                                    ui.label(
                                        egui::RichText::new(
                                            probe.error.as_deref().unwrap_or("Error"),
                                        )
                                        .small()
                                        .color(p.red),
                                    );
                                }
                            });
                        }
                    });
                }
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Add Custom MCP Server",
        "Connect a local stdio command or remote Streamable HTTP MCP endpoint.",
        |ui| {
            ui.horizontal(|ui| {
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.mcp_name)
                            .hint_text("Server name")
                            .desired_width(130.0)
                            .frame(false),
                    );
                });
                egui::ComboBox::from_id_salt("cust_mcp_trans")
                    .selected_text(&state.mcp_transport)
                    .width(74.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut state.mcp_transport, "stdio".into(), "stdio");
                        ui.selectable_value(&mut state.mcp_transport, "http".into(), "http");
                    });
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut state.mcp_target)
                            .hint_text("Command or URL...")
                            .desired_width((ui.available_width() - 150.0).max(180.0))
                            .frame(false),
                    );
                });
                if primary_button(ui, p, "Add Server").clicked()
                    && !state.mcp_name.trim().is_empty()
                    && !state.mcp_target.trim().is_empty()
                {
                    backend.save_mcp(
                        state.mcp_name.clone(),
                        state.mcp_transport.clone(),
                        state.mcp_target.clone(),
                    );
                    state.mcp_name.clear();
                    state.mcp_target.clear();
                }
            });
        },
    );

    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if secondary_button_with_icon(
                ui,
                p,
                "Configure Local OpenAI API exposure",
                Icon::ArrowRight,
                true,
            )
            .clicked()
            {
                state.open_models_settings(ModelsSubTab::Vault);
            }
        });
    });
}

pub(crate) fn render_rules_tab(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        return;
    };

    setting_group(
        ui,
        p,
        "Registered Workspaces & Projects",
        "Manage indexed project roots shown in the sidebar.",
        |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!("{} registered projects", snap.workspaces.len()))
                        .small()
                        .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, p, "Browse Folder...").clicked() {
                        backend.open_folder_picker(
                            FolderPickTarget::Workspace,
                            "Select Project Folder for Cinder",
                        );
                    }
                });
            });
            ui.add_space(8.0);
            for (idx, ws) in snap.workspaces.iter().enumerate() {
                if idx > 0 {
                    ui.add_space(4.0);
                }
                let active = ws.path == snap.settings.active_workspace_path;
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&ws.name).strong());
                        if active {
                            badge(ui, "Active", p.green, p.bg_elev);
                        }
                        ui.label(egui::RichText::new(&ws.path).small().color(p.muted));
                        ui.with_layout(
                            egui::Layout::right_to_left(egui::Align::Center),
                            |ui| {
                                if snap.workspaces.len() > 1
                                    && secondary_button(ui, p, "Remove").clicked()
                                {
                                    backend.remove_workspace(ws.path.clone());
                                }
                                if secondary_button(ui, p, "Reveal").clicked() {
                                    backend.reveal_entry(PathBuf::from(&ws.path));
                                }
                                if !active && secondary_button(ui, p, "Open").clicked() {
                                    backend.select_workspace(ws.path.clone());
                                }
                            },
                        );
                    });
                });
            }
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Project System Rules (.cinder/rules.md)",
        "Persistent project conventions automatically included in project conversations.",
        |ui| {
            ui.horizontal(|ui| {
                badge(
                    ui,
                    &snap.settings.active_workspace_path,
                    p.accent_hot,
                    p.accent_soft,
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, p, "Save Rules").clicked() {
                        state.rules_dirty = false;
                        backend.save_rules(state.rules_draft.clone());
                    }
                });
            });
            ui.add_space(6.0);
            input_frame(p, false).show(ui, |ui| {
                let r = ui.add(
                    egui::TextEdit::multiline(&mut state.rules_draft)
                        .desired_rows(7)
                        .desired_width(f32::INFINITY)
                        .hint_text("Add persistent workspace instructions...")
                        .frame(false),
                );
                if r.changed() {
                    state.rules_dirty = true;
                }
            });
        },
    );
}

fn render_automation_subcard_row(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    subtitle: &str,
    hover_prompt: Option<&str>,
    add_top_bar: impl FnOnce(&mut egui::Ui),
) {
    p.subcard_frame().show(ui, |ui| {
        let w = ui.available_width();
        ui.set_width(w);
        ui.allocate_ui_with_layout(
            egui::vec2(w, 26.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                add_top_bar(ui);
            },
        );
        let resp = ui.add(
            egui::Label::new(egui::RichText::new(subtitle).small().color(p.muted)).truncate(),
        );
        if let Some(hp) = hover_prompt {
            resp.on_hover_text(hp);
        }
    });
}

fn render_automation_left_title_and_badges(
    ui: &mut egui::Ui,
    avail_w: f32,
    badge_reserve: f32,
    title: &str,
    p: &CinderPalette,
    add_badges: impl FnOnce(&mut egui::Ui),
) {
    let w = avail_w.max(40.0);
    let max_title_w = (w - badge_reserve).max(72.0);
    ui.allocate_ui_with_layout(
        egui::vec2(w, 22.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            let clip = ui.available_rect_before_wrap().intersect(ui.clip_rect());
            ui.set_clip_rect(clip);
            ui.scope(|ui| {
                ui.set_max_width(max_title_w);
                ui.add(
                    egui::Label::new(egui::RichText::new(title).strong().color(p.text)).truncate(),
                );
            });
            add_badges(ui);
        },
    );
}

pub(crate) fn render_automations_body(
    ctx: &egui::Context,
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    p: &CinderPalette,
) {
    let Some(snap) = state.snap.clone() else {
        ui.centered_and_justified(|ui| ui.spinner());
        return;
    };
    let col_w = ui.available_width().max(340.0);

    let inbox_lbl = if snap.unread_inbox_count > 0 {
        format!("Inbox ({})", snap.unread_inbox_count)
    } else {
        format!("Inbox ({})", snap.automation_runs.len())
    };
    let sched_lbl = format!("Scheduled ({})", snap.scheduled_jobs.len());
    if let Some(next_sub) = segmented_control(
        ui,
        p,
        "automations_subtab",
        state.automations_sub_tab,
        &[
            (AutomationsSubTab::Inbox, &inbox_lbl),
            (AutomationsSubTab::Schedules, &sched_lbl),
            (AutomationsSubTab::Playbooks, "Playbooks"),
        ],
    ) {
        state.automations_sub_tab = next_sub;
    }
    ui.add_space(12.0);

    match state.automations_sub_tab {
        AutomationsSubTab::Inbox => {
            render_automation_inbox_tab(ui, state, backend, &snap, p);
            return;
        }
        AutomationsSubTab::Schedules => {
            render_scheduled_jobs_tab(ui, state, backend, &snap, col_w, p);
            return;
        }
        AutomationsSubTab::Playbooks => {}
    }

    ui.horizontal(|ui| {
        badge(ui, "Playbooks", p.accent_hot, p.bg_card);
        ui.label(
            egui::RichText::new("One-click structured workflows and background conveniences.")
                .small()
                .color(p.muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let form_lbl = if state.show_new_automation_form {
                "Close Form"
            } else {
                "+ New Automation"
            };
            if primary_button(ui, p, form_lbl).clicked() {
                state.show_new_automation_form = !state.show_new_automation_form;
            }
        });
    });
    ui.add_space(10.0);

    if let Some((ref title, ref status)) = state.last_automation_run.clone() {
        p.subcard_frame().show(ui, |ui| {
            let w = ui.available_width();
            ui.set_width(w);
            ui.allocate_ui_with_layout(
                egui::vec2(w, 24.0),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    if ghost_button(ui, p, "Dismiss").clicked() {
                        state.last_automation_run = None;
                    }
                    render_automation_left_title_and_badges(
                        ui,
                        ui.available_width(),
                        110.0,
                        &format!("Last run: {title}"),
                        p,
                        |ui| {
                            badge(ui, status, p.green, p.bg_elev);
                                            },
                                        );
                                    },
                                );
                            });
                            ui.add_space(12.0);
                        }

                        if state.show_new_automation_form {
                            setting_group(
                                ui,
                                p,
                                "Create Custom Automation Playbook",
                                "Define reusable one-click workflows tailored to your courses or repositories.",
                                |ui| {
                                    ui.horizontal(|ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new("Title").small().color(p.muted),
                                            );
                                            input_frame(p, false).show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut state.auto_title_draft,
                                                    )
                                                    .hint_text("e.g. Weekly Lecture Flashcards")
                                                    .desired_width((col_w * 0.48).max(160.0))
                                                    .frame(false),
                                                );
                                            });
                                        });
                                        ui.vertical(|ui| {
                                            ui.label(
                                                egui::RichText::new("Category")
                                                    .small()
                                                    .color(p.muted),
                                            );
                                            input_frame(p, false).show(ui, |ui| {
                                                ui.add(
                                                    egui::TextEdit::singleline(
                                                        &mut state.auto_category_draft,
                                                    )
                                                    .hint_text("Uni Helper / Engineering")
                                                    .desired_width(180.0)
                                                    .frame(false),
                                                );
                                            });
                                        });
                                    });
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new("Short Description")
                                            .small()
                                            .color(p.muted),
                                    );
                                    input_frame(p, false).show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut state.auto_desc_draft)
                                                .hint_text(
                                                    "One-line summary shown on the playbook card...",
                                                )
                                                .desired_width(f32::INFINITY)
                                                .frame(false),
                                        );
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            egui::RichText::new("Execution Mode:")
                                                .small()
                                                .color(p.muted),
                                        );
                                        if let Some(m) = segmented_control(
                                            ui,
                                            p,
                                            "auto_mode_seg",
                                            state.auto_mode_draft,
                                            &[
                                                (AgentMode::Agent, "Agent"),
                                                (AgentMode::Plan, "Plan"),
                                                (AgentMode::Auto, "Auto"),
                                            ],
                                        ) {
                                            state.auto_mode_draft = m;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.label(
                                        egui::RichText::new("Prompt Template")
                                            .small()
                                            .color(p.muted),
                                    );
                                    input_frame(p, false).show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(
                                                &mut state.auto_prompt_draft,
                                            )
                                            .desired_rows(3)
                                            .desired_width(f32::INFINITY)
                                            .hint_text(
                                                "Instructions executed when Run in Active Project is clicked...",
                                            )
                                            .frame(false),
                                        );
                                    });
                                    ui.add_space(8.0);
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if primary_button(ui, p, "Save Automation").clicked() {
                                                let title = state.auto_title_draft.trim().to_string();
                                                let prompt =
                                                    state.auto_prompt_draft.trim().to_string();
                                                if title.is_empty() || prompt.is_empty() {
                                                    state.set_toast(
                                                        "Provide both a title and prompt template.",
                                                        true,
                                                    );
                                                } else {
                                                    let cat = if state
                                                        .auto_category_draft
                                                        .trim()
                                                        .is_empty()
                                                    {
                                                        "Custom".to_string()
                                                    } else {
                                                        state.auto_category_draft.trim().to_string()
                                                    };
                                                    let desc = if state
                                                        .auto_desc_draft
                                                        .trim()
                                                        .is_empty()
                                                    {
                                                        "Custom automation workflow".to_string()
                                                    } else {
                                                        state.auto_desc_draft.trim().to_string()
                                                    };
                                                    state.automations.insert(
                                                        0,
                                                        AutomationPlaybook {
                                                            id: format!(
                                                                "custom_{}",
                                                                uuid::Uuid::new_v4()
                                                            ),
                                                            title: title.clone(),
                                                            category: cat,
                                                            description: desc,
                                                            prompt,
                                                            mode: state.auto_mode_draft,
                                                            is_builtin: false,
                                                        },
                                                    );
                                                    state.auto_title_draft.clear();
                                                    state.auto_desc_draft.clear();
                                                    state.auto_prompt_draft.clear();
                                                    state.show_new_automation_form = false;
                                                    state.set_toast(
                                                        format!("Saved automation '{title}'."),
                                                        false,
                                                    );
                                                }
                                            }
                                        },
                                    );
                                },
                            );
                            ui.add_space(16.0);
                        }

                        // Section 1: Standing Workspace Automations
                        setting_group(
                            ui,
                            p,
                            "Standing Workspace Automations",
                            "Background conveniences active across your projects and local Forge.",
                            |ui| {
                                let kb_sub = if let Some(ref st) = state.kb_stats {
                                    format!(
                                        "Active project: {} ({} files · {} chunks indexed)",
                                        snap.settings.active_workspace_path,
                                        st.total_files,
                                        st.total_chunks
                                    )
                                } else {
                                    format!(
                                        "Builds local BM25 + embedding retrieval index for {}",
                                        snap.settings.active_workspace_path
                                    )
                                };
                                render_automation_subcard_row(ui, p, &kb_sub, None, |ui| {
                                    if secondary_button(ui, p, "Index Now").clicked() {
                                        backend.index_kb();
                                    }
                                    toggle_switch(ui, p, &mut state.auto_index_on_workspace_switch);
                                    render_automation_left_title_and_badges(
                                        ui,
                                        ui.available_width(),
                                        110.0,
                                        "Auto-Index Project Knowledge (Offline Codex RAG)",
                                        p,
                                        |ui| {
                                            badge(ui, "RAG", p.green, p.bg_elev);
                                        },
                                    );
                                });

                                ui.add_space(6.0);

                                let mut unload_after = snap.settings.ui.unload_after_turn;
                                render_automation_subcard_row(
                                    ui,
                                    p,
                                    "Automatically quenches resident GGUF weights after each response to keep GPU VRAM free.",
                                    None,
                                    |ui| {
                                        if toggle_switch(ui, p, &mut unload_after).changed() {
                                            let mut next_ui = snap.settings.ui.clone();
                                            next_ui.unload_after_turn = unload_after;
                                            backend.save_ui_and_orch(Some(next_ui), None);
                                        }
                                        render_automation_left_title_and_badges(
                                            ui,
                                            ui.available_width(),
                                            110.0,
                                            "Auto-Quench Local GPU VRAM After Reply",
                                            p,
                                            |ui| {
                                                badge(ui, "Forge", p.accent_hot, p.bg_elev);
                                            },
                                        );
                                    },
                                );
                            },
                        );

                        ui.add_space(16.0);

                        // Section 2: Uni & Engineering Workflow Playbooks
                        setting_group(
                            ui,
                            p,
                            "Uni & Engineering Workflow Playbooks",
                            &format!(
                                "One-click structured workflows dispatched straight into your active project ({}).",
                                snap.settings.active_workspace_path
                            ),
                            |ui| {
                                let playbooks = state.automations.clone();
                                let mut remove_id: Option<String> = None;
                                let mut trigger_pb: Option<AutomationPlaybook> = None;

                                for (idx, pb) in playbooks.iter().enumerate() {
                                    if idx > 0 {
                                        ui.add_space(6.0);
                                    }
                                    let (mode_lbl, mode_col) = match pb.mode {
                                        AgentMode::Agent | AgentMode::Orchestrator => {
                                            ("AGENT", p.accent_hot)
                                        }
                                        AgentMode::Plan => ("PLAN", p.purple),
                                        _ => ("AUTO", p.green),
                                    };
                                    let cat_col = if pb.category == "Uni Helper" {
                                        p.green
                                    } else if pb.category == "Engineering" {
                                        p.amber
                                    } else {
                                        p.muted
                                    };
                                    render_automation_subcard_row(
                                        ui,
                                        p,
                                        &pb.description,
                                        Some(&pb.prompt),
                                        |ui| {
                                            if primary_button(ui, p, "Run in Active Project")
                                                .clicked()
                                            {
                                                trigger_pb = Some(pb.clone());
                                            }
                                            if !pb.is_builtin
                                                && ghost_button(ui, p, "Delete").clicked()
                                            {
                                                remove_id = Some(pb.id.clone());
                                            }
                                            render_automation_left_title_and_badges(
                                                ui,
                                                ui.available_width(),
                                                180.0,
                                                &pb.title,
                                                p,
                                                |ui| {
                                                    badge(ui, &pb.category, cat_col, p.bg_elev);
                                                    badge(ui, mode_lbl, mode_col, p.bg_elev);
                                                },
                                            );
                                        },
                                    );
                                }

                                if let Some(rid) = remove_id {
                                    state.automations.retain(|a| a.id != rid);
                                }
                                if let Some(pb) = trigger_pb {
                                    let sid = snap.settings.active_session_id.clone();
                                    if sid.is_empty() {
                                        state.set_toast("No active chat session ready.", true);
                                    } else {
                                        crate::chat::dispatch_chat_prompt(
                                            ctx,
                                            state,
                                            backend,
                                            &sid,
                                            pb.mode,
                                            &snap.settings.active_model_id,
                                            &snap.settings.compare_model_b_id,
                                            pb.prompt.clone(),
                                            Vec::new(),
                                            Vec::new(),
                                        );
                                        state.last_automation_run =
                                            Some((pb.title, "Running in Chat".into()));
                                        state.return_to_workspace();
                                    }
                                }
                            },
                        );
}

fn render_automation_inbox_tab(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &crate::backend::UiSnapshot,
    p: &CinderPalette,
) {
    setting_group(
        ui,
        p,
        "Automation Inbox",
        "Outputs captured from scheduled read-only AI briefs and Zero-LLM checks while Cinder runs.",
        |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "{} run(s) recorded · {} unread",
                        snap.automation_runs.len(),
                        snap.unread_inbox_count
                    ))
                    .small()
                    .color(p.muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !snap.automation_runs.is_empty() && ghost_button(ui, p, "Clear Inbox").clicked() {
                        backend.clear_automation_runs();
                    }
                    if snap.unread_inbox_count > 0
                        && secondary_button(ui, p, "Mark All Read").clicked()
                    {
                        backend.mark_all_automation_runs_read();
                    }
                });
            });

            if snap.automation_runs.is_empty() {
                ui.add_space(10.0);
                ui.label(
                    egui::RichText::new("No scheduled automation outputs yet. Create a schedule or click Run Now.")
                        .small()
                        .color(p.muted),
                );
                return;
            }

            ui.add_space(8.0);
            for run in snap.automation_runs.iter().take(25) {
                let is_selected =
                    state.selected_automation_run_id.as_deref() == Some(run.id.as_str());
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        if run.unread {
                            badge(ui, "NEW", p.accent_hot, p.bg_elev);
                        }
                        ui.label(egui::RichText::new(&run.job_title).strong().color(p.text));
                        let (mode_lbl, mode_col) = match run.mode {
                            harness_core::JobMode::AgentReadOnly => ("Agent Read-Only", p.purple),
                            harness_core::JobMode::ZeroLlmScript => ("Zero-LLM Check", p.green),
                        };
                        badge(ui, mode_lbl, mode_col, p.bg_elev);
                        badge(
                            ui,
                            if run.status == "ok" { "OK" } else { "Error" },
                            if run.status == "ok" { p.green } else { p.red },
                            p.bg_elev,
                        );
                        if run.attempt > 1 {
                            badge(
                                ui,
                                &format!("Attempt {}", run.attempt),
                                p.amber,
                                p.bg_elev,
                            );
                        }
                        if run.duration_ms > 0 {
                            let dur_lbl = if run.duration_ms >= 1000 {
                                format!("{:.1}s", run.duration_ms as f64 / 1000.0)
                            } else {
                                format!("{}ms", run.duration_ms)
                            };
                            ui.label(egui::RichText::new(dur_lbl).small().color(p.muted));
                        }
                        ui.label(
                            egui::RichText::new(
                                run.finished_at
                                    .with_timezone(&chrono::Local)
                                    .format("%Y-%m-%d %H:%M")
                                    .to_string(),
                            )
                            .small()
                            .color(p.muted),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ghost_button(
                                ui,
                                p,
                                if is_selected { "Hide" } else { "Inspect" },
                            )
                            .clicked()
                            {
                                state.selected_automation_run_id =
                                    if is_selected { None } else { Some(run.id.clone()) };
                            }
                            if run.unread && ghost_button(ui, p, "Mark Read").clicked() {
                                backend.mark_automation_run_read(run.id.clone());
                            }
                            if let Some(ref rel_dn) = run.delivered_daily_note {
                                if secondary_button(ui, p, "Open Daily Note")
                                    .on_hover_text(rel_dn)
                                    .clicked()
                                {
                                    backend.load_workspace_file(rel_dn.clone());
                                }
                            }
                        });
                    });
                    if is_selected {
                        ui.add_space(6.0);
                        egui::Frame::new()
                            .fill(p.bg_elev)
                            .stroke(egui::Stroke::new(1.0_f32, p.border))
                            .corner_radius(egui::CornerRadius::same(6))
                            .inner_margin(egui::Margin::same(10))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                crate::markdown::render_markdown(
                                    ui,
                                    p,
                                    &run.output_markdown,
                                    true,
                                    None,
                                );
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    if secondary_button(ui, p, "Copy Output").clicked() {
                                        ui.ctx().copy_text(run.output_markdown.clone());
                                        state.set_toast("Copied automation output", false);
                                    }
                                    if secondary_button(ui, p, "Run Again").clicked() {
                                        backend.run_scheduled_job_now(run.job_id.clone());
                                    }
                                });
                            });
                    } else {
                        let first_line = run
                            .output_markdown
                            .lines()
                            .find(|l| !l.trim().is_empty())
                            .unwrap_or("(no output)")
                            .trim();
                        let preview = if first_line.chars().count() > 140 {
                            format!("{}…", first_line.chars().take(140).collect::<String>())
                        } else {
                            first_line.to_string()
                        };
                        ui.label(egui::RichText::new(preview).small().color(p.muted));
                    }
                });
                ui.add_space(6.0);
            }
        },
    );
}

fn render_scheduled_jobs_tab(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
    snap: &crate::backend::UiSnapshot,
    col_w: f32,
    p: &CinderPalette,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 4.0);
        ui.label(
            egui::RichText::new(
                "Runs in-app on cron schedules (with launch catch-up for missed windows). Respects Strict Local Mode.",
            )
            .small()
            .color(p.muted),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let lbl = if state.show_new_schedule_form {
                "Close Form"
            } else {
                "+ New Scheduled Job"
            };
            if primary_button(ui, p, lbl).clicked() {
                state.show_new_schedule_form = !state.show_new_schedule_form;
            }
            let mut paused = snap.settings.automations_paused;
            if toggle_switch(ui, p, &mut paused).changed() {
                backend.update_settings(move |s| {
                    s.automations_paused = paused;
                });
            }
            ui.label(egui::RichText::new("Pause All").small().color(p.muted));
            if paused {
                badge(ui, "ALL PAUSED", p.amber, p.bg_elev);
            }
            #[cfg(windows)]
            {
                let mut win_toast = snap.settings.automations_windows_toast;
                if toggle_switch(ui, p, &mut win_toast).changed() {
                    backend.update_settings(move |s| {
                        s.automations_windows_toast = win_toast;
                    });
                }
                ui.label(egui::RichText::new("Windows Toast").small().color(p.muted));
            }
        });
    });
    ui.add_space(10.0);

    if state.show_new_schedule_form {
        setting_group(
            ui,
            p,
            "Create Scheduled Automation",
            "Target workspace uses your currently active folder; Agent Read-Only never mutates files or bypasses Strict Local.",
            |ui| {
                // 1-Click Starter Templates
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Templates:").small().color(p.muted));
                    for tpl in harness_core::builtin_automation_templates() {
                        if secondary_button(ui, p, tpl.title)
                            .on_hover_text(tpl.description)
                            .clicked()
                        {
                            state.sched_title_draft = tpl.title.into();
                            state.sched_cron_draft = tpl.cron_expr.into();
                            state.sched_mode_draft = tpl.mode;
                            state.sched_delivery_draft = tpl.delivery;
                            state.sched_payload_draft = tpl.prompt_or_command.into();
                            state.sched_builder_freq = 5;
                        }
                    }
                });
                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("Job Title").small().color(p.muted));
                        input_frame(p, false).show(ui, |ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut state.sched_title_draft)
                                    .hint_text("e.g. Morning Vault Digest")
                                    .desired_width((col_w * 0.45).max(160.0))
                                    .frame(false),
                            );
                        });
                    });
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("Cron (5-field or alias)")
                                .small()
                                .color(p.muted),
                        );
                        input_frame(p, false).show(ui, |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(&mut state.sched_cron_draft)
                                        .hint_text("0 9 * * *")
                                        .desired_width(150.0)
                                        .frame(false),
                                )
                                .changed()
                            {
                                state.sched_builder_freq = 5;
                            }
                        });
                    });
                });
                ui.add_space(6.0);

                // Visual Cron Builder
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Schedule:").small().color(p.muted));
                    let old_freq = state.sched_builder_freq;
                    if let Some(f) = segmented_control(
                        ui,
                        p,
                        "sched_builder_freq_seg",
                        state.sched_builder_freq,
                        &[
                            (0u8, "Every N min"),
                            (1u8, "Hourly"),
                            (2u8, "Daily"),
                            (3u8, "Weekdays"),
                            (4u8, "Weekly"),
                            (5u8, "Custom"),
                        ],
                    ) {
                        state.sched_builder_freq = f;
                    }
                    let mut builder_changed = state.sched_builder_freq != old_freq;
                    match state.sched_builder_freq {
                        0 => {
                            let mut mins = state.sched_builder_interval_min;
                            if let Some(next_m) = segmented_control(
                                ui,
                                p,
                                "sched_int_min_seg",
                                mins,
                                &[(5, "5m"), (10, "10m"), (15, "15m"), (30, "30m")],
                            ) {
                                mins = next_m;
                                state.sched_builder_interval_min = mins;
                                builder_changed = true;
                            }
                            if builder_changed {
                                state.sched_cron_draft = format!("*/{mins} * * * *");
                            }
                        }
                        1 => {
                            let mut mn = state.sched_builder_minute as i32;
                            ui.label(egui::RichText::new("at :min").small().color(p.muted));
                            if ui
                                .add(egui::DragValue::new(&mut mn).range(0..=59).fixed_decimals(0))
                                .changed()
                            {
                                state.sched_builder_minute = mn as u8;
                                builder_changed = true;
                            }
                            if builder_changed {
                                state.sched_cron_draft =
                                    format!("{} * * * *", state.sched_builder_minute);
                            }
                        }
                        2 | 3 => {
                            let mut hr = state.sched_builder_hour as i32;
                            let mut mn = state.sched_builder_minute as i32;
                            ui.label(egui::RichText::new("at").small().color(p.muted));
                            if ui.add(egui::DragValue::new(&mut hr).range(0..=23)).changed() {
                                state.sched_builder_hour = hr as u8;
                                builder_changed = true;
                            }
                            ui.label(":");
                            if ui.add(egui::DragValue::new(&mut mn).range(0..=59)).changed() {
                                state.sched_builder_minute = mn as u8;
                                builder_changed = true;
                            }
                            if builder_changed {
                                let dow = if state.sched_builder_freq == 3 { "1-5" } else { "*" };
                                state.sched_cron_draft = format!(
                                    "{} {} * * {dow}",
                                    state.sched_builder_minute, state.sched_builder_hour
                                );
                            }
                        }
                        4 => {
                            if let Some(wd) = segmented_control(
                                ui,
                                p,
                                "sched_wd_seg",
                                state.sched_builder_weekday,
                                &[
                                    (1, "Mon"),
                                    (2, "Tue"),
                                    (3, "Wed"),
                                    (4, "Thu"),
                                    (5, "Fri"),
                                    (6, "Sat"),
                                    (0, "Sun"),
                                ],
                            ) {
                                state.sched_builder_weekday = wd;
                                builder_changed = true;
                            }
                            let mut hr = state.sched_builder_hour as i32;
                            ui.label(egui::RichText::new("hr:").small().color(p.muted));
                            if ui.add(egui::DragValue::new(&mut hr).range(0..=23)).changed() {
                                state.sched_builder_hour = hr as u8;
                                builder_changed = true;
                            }
                            if builder_changed {
                                state.sched_cron_draft = format!(
                                    "{} {} * * {}",
                                    state.sched_builder_minute,
                                    state.sched_builder_hour,
                                    state.sched_builder_weekday
                                );
                            }
                        }
                        _ => {}
                    }
                });

                ui.add_space(4.0);
                let human = harness_core::describe_cron_human(&state.sched_cron_draft);
                match harness_core::compute_next_runs(&state.sched_cron_draft, chrono::Utc::now(), 5)
                {
                    Ok(runs) => {
                        let preview_items: Vec<String> = runs
                            .iter()
                            .map(|dt| {
                                dt.with_timezone(&chrono::Local)
                                    .format("%m-%d %H:%M")
                                    .to_string()
                            })
                            .collect();
                        ui.horizontal_wrapped(|ui| {
                            badge(ui, &human, p.green, p.bg_elev);
                            ui.label(
                                egui::RichText::new(format!("Next 5: {}", preview_items.join(" · ")))
                                    .small()
                                    .color(p.muted),
                            );
                        });
                    }
                    Err(_) => {
                        badge(ui, "Invalid cron expression", p.red, p.bg_elev);
                    }
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(egui::RichText::new("Runner:").small().color(p.muted));
                    if let Some(m) = segmented_control(
                        ui,
                        p,
                        "sched_mode_seg",
                        state.sched_mode_draft,
                        &[
                            (harness_core::JobMode::AgentReadOnly, "Agent Read-Only"),
                            (harness_core::JobMode::ZeroLlmScript, "Zero-LLM Check"),
                        ],
                    ) {
                        state.sched_mode_draft = m;
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Deliver to:").small().color(p.muted));
                    if let Some(d) = segmented_control(
                        ui,
                        p,
                        "sched_deliv_seg",
                        state.sched_delivery_draft,
                        &[
                            (harness_core::DeliveryTarget::InboxOnly, "Inbox Only"),
                            (harness_core::DeliveryTarget::DailyNote, "Inbox + Daily Note"),
                        ],
                    ) {
                        state.sched_delivery_draft = d;
                    }
                    ui.add_space(8.0);
                    ui.label(egui::RichText::new("Max retries:").small().color(p.muted));
                    if let Some(mr) = segmented_control(
                        ui,
                        p,
                        "sched_retries_seg",
                        state.sched_max_retries_draft,
                        &[(0, "0"), (1, "1"), (2, "2"), (3, "3")],
                    ) {
                        state.sched_max_retries_draft = mr;
                    }
                });
                ui.add_space(6.0);
                let hint = match state.sched_mode_draft {
                    harness_core::JobMode::AgentReadOnly => {
                        "Read-only prompt (e.g. Summarize recent commits and open TODOs in this workspace)..."
                    }
                    harness_core::JobMode::ZeroLlmScript => {
                        "Safe check: vault:summary, vault:orphans, rag:reindex, git status, cargo check, pytest, runtime:<id>"
                    }
                };
                input_frame(p, false).show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::multiline(&mut state.sched_payload_draft)
                            .desired_rows(2)
                            .desired_width(f32::INFINITY)
                            .hint_text(hint)
                            .frame(false),
                    );
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    toggle_switch(ui, p, &mut state.sched_catch_up_draft);
                    ui.label(
                        egui::RichText::new("Catch up missed runs on launch")
                            .small()
                            .color(p.text),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if primary_button(ui, p, "Save Schedule").clicked() {
                            let title = state.sched_title_draft.trim().to_string();
                            let payload = state.sched_payload_draft.trim().to_string();
                            if title.is_empty() || payload.is_empty() {
                                state.set_toast("Provide both a title and prompt/command.", true);
                            } else {
                                backend.save_scheduled_job(
                                    title,
                                    state.sched_cron_draft.trim().to_string(),
                                    state.sched_mode_draft,
                                    payload,
                                    state.sched_delivery_draft,
                                    state.sched_catch_up_draft,
                                    state.sched_max_retries_draft,
                                );
                                state.sched_title_draft.clear();
                                state.sched_payload_draft.clear();
                                state.show_new_schedule_form = false;
                            }
                        }
                    });
                });
            },
        );
        ui.add_space(12.0);
    }

    setting_group(
        ui,
        p,
        "Configured Scheduled Jobs",
        "Agents can also propose schedules via the approval-gated `schedule_task` tool.",
        |ui| {
            if snap.scheduled_jobs.is_empty() {
                empty_state_block(
                    ui,
                    p,
                    Icon::Clock,
                    "No scheduled automations yet",
                    "Create a daily digest, periodic vault orphan check, or zero-LLM cargo/git health check.",
                    Some("+ New Scheduled Job"),
                )
                .then(|| state.show_new_schedule_form = true);
                return;
            }
            for job in &snap.scheduled_jobs {
                p.subcard_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        let mut en = job.enabled;
                        if toggle_switch(ui, p, &mut en).changed() {
                            backend.toggle_scheduled_job(job.id.clone(), en);
                        }
                        ui.label(egui::RichText::new(&job.title).strong().color(p.text));
                        let human_sched = harness_core::describe_cron_human(&job.cron_expr);
                        badge(ui, &human_sched, p.accent, p.bg_elev);
                        let mode_lbl = match job.mode {
                            harness_core::JobMode::AgentReadOnly => "Agent Read-Only",
                            harness_core::JobMode::ZeroLlmScript => "Zero-LLM Check",
                        };
                        badge(ui, mode_lbl, p.purple, p.bg_elev);
                        if job.delivery == harness_core::DeliveryTarget::DailyNote {
                            badge(ui, "+ Daily Note", p.green, p.bg_elev);
                        }
                        if job.consecutive_failures > 0 || job.retry_after.is_some() {
                            let fail_lbl = if let Some(ra) = job.retry_after {
                                format!(
                                    "{} fail · retry {}",
                                    job.consecutive_failures,
                                    ra.with_timezone(&chrono::Local).format("%H:%M")
                                )
                            } else {
                                format!("{} fail", job.consecutive_failures)
                            };
                            badge(ui, &fail_lbl, p.red, p.bg_elev);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if danger_button(ui, p, "Delete").clicked() {
                                backend.delete_scheduled_job(job.id.clone());
                            }
                            if secondary_button(ui, p, "Run Now").clicked() {
                                backend.run_scheduled_job_now(job.id.clone());
                            }
                        });
                    });
                    ui.label(
                        egui::RichText::new(&job.prompt_or_command)
                            .small()
                            .color(p.muted),
                    );
                    let next_lbl = job
                        .next_run_at
                        .map(|t| {
                            t.with_timezone(&chrono::Local)
                                .format("Next: %Y-%m-%d %H:%M")
                                .to_string()
                        })
                        .unwrap_or_else(|| "Next: -".into());
                    let last_lbl = job
                        .last_run_at
                        .map(|t| {
                            format!(
                                "Last: {} ({})",
                                t.with_timezone(&chrono::Local).format("%m-%d %H:%M"),
                                job.last_status.as_deref().unwrap_or("ok")
                            )
                        })
                        .unwrap_or_else(|| "Last: never".into());
                    ui.label(
                        egui::RichText::new(format!(
                            "Cron: {} · {next_lbl} · {last_lbl}",
                            job.cron_expr
                        ))
                        .small()
                        .color(p.muted),
                    );
                });
                ui.add_space(6.0);
            }
        },
    );
}

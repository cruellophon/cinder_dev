use crate::backend::{BackendHandle, UiSnapshot};
use crate::icons::Icon;
use crate::theme::{
    badge, copy_to_clipboard, empty_state_block, is_copied_recently, mark_copied_feedback,
    secondary_button, segmented_control, setting_group, setting_row_item, CinderPalette,
};
use egui::Color32;
use harness_net::{AuditOutcome, PrivacyMode};
use std::sync::Arc;

/// Formats a secret-free Markdown diagnostic report for troubleshooting routing, hardware, and local serving.
pub fn build_diagnostic_bundle(snap: &UiSnapshot) -> String {
    let reachable_cloud = snap.cloud_catalog.iter().filter(|m| m.reachable).count();
    let paid_cloud = snap
        .cloud_catalog
        .iter()
        .filter(|m| m.requires_payment)
        .count();
    let log_tail: Vec<String> = snap
        .server_status
        .recent_logs
        .iter()
        .rev()
        .take(15)
        .cloned()
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let log_section = if log_tail.is_empty() {
        "(none)".to_string()
    } else {
        log_tail.join("\n")
    };
    format!(
        "# Cinder Diagnostic Report (v{})\n\
        - **OS / Arch**: {} ({})\n\
        - **CPU**: {} cores · {} MB RAM\n\
        - **Primary GPU**: {} ({} MB VRAM)\n\
        - **Privacy Mode**: {:?} (loopback={}, allowed={}, blocked={})\n\
        - **Active Model**: `{}` · Outsource Policy: {:?}\n\
        - **Local Models**: {} · **Cloud Catalog**: {} total ({} reachable, {} payment-gated)\n\
        - **Local Engine**: llama-server={} · Ollama loopback={}\n\
        - **Server Running**: {} (port={}, model={})\n\n\
        ## Recent Engine Log Lines (last {})\n\
        ```\n{}\n```",
        env!("CARGO_PKG_VERSION"),
        snap.hardware.os,
        std::env::consts::ARCH,
        snap.hardware.cpu_cores,
        snap.hardware.system_ram_mb,
        snap.hardware
            .gpus
            .first()
            .map(|g| g.name.as_str())
            .unwrap_or("none"),
        snap.hardware.primary_vram_mb,
        snap.privacy_audit.privacy_mode,
        snap.privacy_audit.total_loopback_requests,
        snap.privacy_audit.external_requests_allowed,
        snap.privacy_audit.external_requests_blocked,
        snap.settings.active_model_id,
        snap.settings.cloud_outsourcing_policy,
        snap.local_models.len(),
        snap.cloud_catalog.len(),
        reachable_cloud,
        paid_cloud,
        snap.engine_status.llama_server_installed,
        snap.engine_status.ollama_loopback_detected,
        snap.server_status.running,
        snap.server_status.port,
        snap.server_status.model_name.as_deref().unwrap_or("none"),
        log_tail.len(),
        log_section
    )
}

pub(super) fn render_privacy_section(
    ui: &mut egui::Ui,
    backend: &Arc<BackendHandle>,
    snap: &UiSnapshot,
    p: &CinderPalette,
) {
    let audit = &snap.privacy_audit;

    setting_group(
        ui,
        p,
        "Network Boundary & Credential Vault",
        "Control outbound cloud requests and inspect local credential encryption.",
        |ui| {
            let is_hybrid = audit.privacy_mode == PrivacyMode::Hybrid;
            setting_row_item(
                ui,
                p,
                "Network Posture",
                "Strict Local blocks all non-loopback sockets and HTTP redirects; Hybrid allows configured cloud APIs & package installers.",
                true,
                |ui| {
                    if let Some(next_mode) = segmented_control(
                        ui,
                        p,
                        "settings_privacy_mode_seg",
                        audit.privacy_mode,
                        &[
                            (PrivacyMode::StrictLocal, "Strict Local"),
                            (PrivacyMode::Hybrid, "Hybrid (Cloud)"),
                        ],
                    ) {
                        backend.set_privacy(next_mode);
                    }
                },
            );

            let vault_lbl = if cfg!(windows) {
                "Windows DPAPI (dpapi:v1)"
            } else {
                "Authenticated Vault (sealed:v1)"
            };
            setting_row_item(
                ui,
                p,
                "At-Rest Secret Encryption",
                "API keys and MCP environment secrets in state.json are encrypted at rest; legacy plaintext entries migrate automatically.",
                false,
                |ui| {
                    badge(
                        ui,
                        vault_lbl,
                        if is_hybrid { p.green } else { p.accent_hot },
                        p.bg_card,
                    );
                },
            );
        },
    );

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Trusted Workspace Instructions",
        "Repo-local instruction files (.cinder/rules.md, AGENTS.md, CLAUDE.md, GEMINI.md, .agents/rules/*.md) are ignored unless you explicitly trust their folder.",
        |ui| {
            if snap.settings.trusted_workspaces.is_empty() {
                ui.label(
                    egui::RichText::new("No workspace folders trusted yet.")
                        .small()
                        .color(p.muted),
                );
            } else {
                let mut revoke_path: Option<String> = None;
                for ws_key in &snap.settings.trusted_workspaces {
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(ws_key)
                                    .monospace()
                                    .small()
                                    .color(p.text),
                            );
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if secondary_button(ui, p, "Revoke").clicked() {
                                        revoke_path = Some(ws_key.clone());
                                    }
                                },
                            );
                        });
                    });
                    ui.add_space(4.0);
                }
                if let Some(path) = revoke_path {
                    backend.set_workspace_trusted(path, false);
                }
            }
        },
    );

    ui.add_space(12.0);

    p.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let mode_txt = if audit.privacy_mode == PrivacyMode::StrictLocal {
                "Strict Local (0 External Calls)"
            } else {
                "Hybrid (Cloud Allowed)"
            };
            badge(
                ui,
                mode_txt,
                if audit.privacy_mode == PrivacyMode::StrictLocal {
                    p.green
                } else {
                    p.amber
                },
                p.bg_card,
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if secondary_button(ui, p, "Clear Audit Log").clicked() {
                    backend.clear_audit();
                }
                let diag_id = ui.make_persistent_id("privacy_copy_diagnostics_btn");
                let copied_diag = is_copied_recently(ui.ctx(), diag_id);
                let diag_lbl = if copied_diag {
                    "Copied Diagnostics ✓"
                } else {
                    "Copy Diagnostics"
                };
                if secondary_button(ui, p, diag_lbl)
                    .on_hover_text(
                        "Copy secret-free system, routing, GPU & recent engine log diagnostics as Markdown",
                    )
                    .clicked()
                {
                    let bundle = build_diagnostic_bundle(snap);
                    copy_to_clipboard(ui.ctx(), &bundle);
                    mark_copied_feedback(ui.ctx(), diag_id);
                }
            });
        });
    });

    ui.add_space(12.0);

    ui.columns(3, |cols| {
        metric_card(
            &mut cols[0],
            p,
            "Loopback Calls",
            audit.total_loopback_requests,
            p.green,
        );
        metric_card(
            &mut cols[1],
            p,
            "External Allowed",
            audit.external_requests_allowed,
            p.amber,
        );
        metric_card(
            &mut cols[2],
            p,
            "Blocked Outbound",
            audit.external_requests_blocked,
            p.red,
        );
    });

    ui.add_space(16.0);

    setting_group(
        ui,
        p,
        "Network Audit Log",
        "Every outbound and local loopback request mediated by NetworkGate.",
        |ui| {
            if audit.entries.is_empty() {
                empty_state_block(
                    ui,
                    p,
                    Icon::Shield,
                    "No network requests logged yet",
                    "Local inference and outbound HTTP requests will appear here with allow/block verdicts.",
                    None,
                );
            } else {
                for (idx, ent) in audit.entries.iter().take(60).enumerate() {
                    if idx > 0 {
                        ui.add_space(4.0);
                    }
                    let col = match ent.outcome {
                        AuditOutcome::AllowedLoopback => p.green,
                        AuditOutcome::AllowedExternal => p.amber,
                        AuditOutcome::BlockedByStrictLocal => p.red,
                    };
                    p.subcard_frame().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            badge(ui, &format!("{:?}", ent.outcome), col, p.bg_elev);
                            ui.label(egui::RichText::new(&ent.method).strong());
                            ui.label(egui::RichText::new(&ent.purpose).color(p.muted));
                        });
                        ui.label(
                            egui::RichText::new(&ent.url)
                                .monospace()
                                .small()
                                .color(p.muted),
                        );
                    });
                }
            }
        },
    );
}

fn metric_card(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    label: &str,
    count: u64,
    accent_col: Color32,
) {
    p.card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(label).small().color(p.muted));
        ui.add_space(2.0);
        ui.label(
            egui::RichText::new(format!("{count}"))
                .size(p.base_font_size + 7.0)
                .strong()
                .color(accent_col),
        );
    });
}


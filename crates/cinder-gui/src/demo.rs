use crate::app_state::{GuiState, SidebarTab, StageTab};
use crate::backend::BackendHandle;
use chrono::Utc;
use harness_net::PrivacyMode;
use harness_store::{
    normalize_workspace_trust_key, AgentMode, ApiKeys, AppSettings, ChatMessage, FallbackPolicy,
    FileBackup, FileChangeStatus, McpServerEntry, OrchestratorConfig, PersistedState, QuotaTier,
    RiskTier, Session, ToolCallRecord, TurnCheckpoint, UiCustomization, WorkspaceEntry,
};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoPreset {
    Hub,
    Chat,
    Stage,
    Empty,
    LongChat,
}

impl DemoPreset {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "hub" => Some(Self::Hub),
            "chat" => Some(Self::Chat),
            "stage" => Some(Self::Stage),
            "empty" => Some(Self::Empty),
            "long_chat" | "long-chat" => Some(Self::LongChat),
            _ => None,
        }
    }
}

pub fn normalize_theme_arg(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "slate" | "cinder_forge" => Some("cinder_forge"),
        "obsidian" | "singularity_obsidian" => Some("singularity_obsidian"),
        "nordic" | "nordic_slate" => Some("nordic_slate"),
        "light" | "paper_light" => Some("paper_light"),
        "midnight" | "carbon_midnight" => Some("carbon_midnight"),
        _ => None,
    }
}

pub struct DemoDirGuard {
    root: PathBuf,
}

impl DemoDirGuard {
    pub fn data_dir(&self) -> PathBuf {
        self.root.join("data")
    }

    pub fn workspace_dir(&self) -> PathBuf {
        self.root.join("workspace")
    }
}

impl Drop for DemoDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn build_demo_session(preset: DemoPreset, ws_path: &str) -> Session {
    let now = Utc::now();
    let sess_id = "demo-session-main".to_string();
    let model_id = "local::qwen3.5:9b".to_string();

    let (messages, checkpoints) = match preset {
        DemoPreset::Empty => (Vec::new(), Vec::new()),
        DemoPreset::LongChat => {
            let mut msgs = Vec::with_capacity(20);
            for turn in 0..10usize {
                let u_time = now - chrono::Duration::minutes((20 - turn * 2) as i64);
                let a_time = u_time + chrono::Duration::seconds(12);
                msgs.push(ChatMessage {
                    id: format!("demo-long-u-{turn}"),
                    role: "user".into(),
                    content: format!(
                        "Turn {}: Check `crates/cinder-gui/src/theme.rs` spacing tokens and verify contrast.",
                        turn + 1
                    ),
                    thinking: None,
                    model_id: None,
                    latency_ms: None,
                    prompt_tokens: None,
                    completion_tokens: None,
                    tool_calls: Vec::new(),
                    compare_partner: None,
                    checkpoint_id: None,
                    plan_artifact: None,
                    orchestrator_phases: Vec::new(),
                    attached_files: Vec::new(),
                    attachments: Vec::new(),
                    artifact_id: None,
                    fallback_from_model_id: None,
                    fallback_reason: None,
                    created_at: u_time,
                });
                msgs.push(ChatMessage {
                    id: format!("demo-long-a-{turn}"),
                    role: "assistant".into(),
                    content: format!(
                        "Verified turn {} contrast tiers: canvas surface steps stay separated cleanly across cards and hover borders.",
                        turn + 1
                    ),
                    thinking: Some("Checked CinderPalette surface steps.".into()),
                    model_id: Some(model_id.clone()),
                    latency_ms: Some(1120 + (turn as u64) * 90),
                    prompt_tokens: Some(640),
                    completion_tokens: Some(140),
                    tool_calls: Vec::new(),
                    compare_partner: None,
                    checkpoint_id: None,
                    plan_artifact: None,
                    orchestrator_phases: Vec::new(),
                    attached_files: Vec::new(),
                    attachments: Vec::new(),
                    artifact_id: None,
                    fallback_from_model_id: None,
                    fallback_reason: None,
                    created_at: a_time,
                });
            }
            (msgs, Vec::new())
        }
        DemoPreset::Hub | DemoPreset::Chat | DemoPreset::Stage => {
            let cp_id = "cp-demo-1".to_string();
            let user_msg = ChatMessage {
                id: "demo-msg-user-1".into(),
                role: "user".into(),
                content: "Audit `crates/cinder-gui/src/settings/mod.rs` and sketch a cleaner navigation layout without nested sub-tabs.".into(),
                thinking: None,
                model_id: None,
                latency_ms: None,
                prompt_tokens: None,
                completion_tokens: None,
                tool_calls: Vec::new(),
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: now - chrono::Duration::seconds(90),
            };
            let asst_msg = ChatMessage {
                id: "demo-msg-asst-1".into(),
                role: "assistant".into(),
                content: concat!(
                    "Replaced nested left-rail chrome with a calm **6-card Bento Control Hub** backed by calibrated tonal steps:\n\n",
                    "```rust\n",
                    "pub struct SurfaceTokens {\n",
                    "    // Replace 1px nested borders with 4 calibrated luminance steps\n",
                    "    pub canvas: Color32,\n",
                    "    pub panel: Color32,\n",
                    "    pub surface: Color32,\n",
                    "    pub raised: Color32,\n",
                    "}\n",
                    "```\n\n",
                    "All settings remain searchable in one pass from the top search bar."
                ).into(),
                thinking: Some("Scanned theme palette tiers and flattened Settings hub cards into 3x2 responsive grid slots.".into()),
                model_id: Some(model_id.clone()),
                latency_ms: Some(1840),
                prompt_tokens: Some(1120),
                completion_tokens: Some(300),
                tool_calls: vec![
                    ToolCallRecord {
                        id: "tc-demo-1".into(),
                        name: "read_file".into(),
                        arguments_json: r#"{"path":"src/theme.rs"}"#.into(),
                        status: "completed".into(),
                        output: "Read 120 lines".into(),
                        diff: None,
                        file_path: Some("src/theme.rs".into()),
                        risk_tier: Some(RiskTier::SafeReadOnly),
                        subagent_summary: None,
                        subagent_model: None,
                    },
                    ToolCallRecord {
                        id: "tc-demo-2".into(),
                        name: "search_workspace".into(),
                        arguments_json: r#"{"query":"SurfaceTokens"}"#.into(),
                        status: "completed".into(),
                        output: "2 matches found".into(),
                        diff: None,
                        file_path: Some("notes/architecture.md".into()),
                        risk_tier: Some(RiskTier::SafeReadOnly),
                        subagent_summary: None,
                        subagent_model: None,
                    },
                ],
                compare_partner: None,
                checkpoint_id: Some(cp_id.clone()),
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: now - chrono::Duration::seconds(85),
            };
            let checkpoint = TurnCheckpoint {
                id: cp_id,
                session_id: sess_id.clone(),
                title: "Theme token audit".into(),
                created_at: now - chrono::Duration::seconds(85),
                files: vec![FileBackup {
                    rel_path: "src/theme.rs".into(),
                    existed_before: true,
                    previous_content: Some("pub struct SurfaceTokens {\n    pub canvas: [u8; 3],\n}\n".into()),
                    new_content: Some("pub struct SurfaceTokens {\n    pub canvas: [u8; 3],\n    pub raised: [u8; 3],\n}\n".into()),
                    diff: "--- a/src/theme.rs\n+++ b/src/theme.rs\n@@ -1,3 +1,4 @@\n pub struct SurfaceTokens {\n     pub canvas: [u8; 3],\n+    pub raised: [u8; 3],\n }\n".into(),
                    status: FileChangeStatus::PendingReview,
                }],
            };
            (vec![user_msg, asst_msg], vec![checkpoint])
        }
    };

    Session {
        id: sess_id,
        title: "UI Overhaul Demo".into(),
        workspace_path: ws_path.to_string(),
        mode: AgentMode::Agent,
        messages,
        pending_approval: None,
        active_plan: None,
        pending_question: None,
        pending_fallback: None,
        checkpoints,
        artifacts: Vec::new(),
        pinned: false,
        archived: false,
        created_at: now - chrono::Duration::minutes(5),
        updated_at: now,
    }
}

fn build_demo_persisted_state(
    preset: DemoPreset,
    ws_dir: &std::path::Path,
    data_dir: &std::path::Path,
    theme: &str,
) -> PersistedState {
    let ws_path = ws_dir.to_string_lossy().to_string();
    let trust_key = normalize_workspace_trust_key(ws_dir);
    let session = build_demo_session(preset, &ws_path);
    let sess_id = session.id.clone();

    let ui = UiCustomization {
        theme: theme.to_string(),
        ..Default::default()
    };

    PersistedState {
        settings: AppSettings {
            privacy_mode: PrivacyMode::StrictLocal,
            model_vault_dir: data_dir.join("models").to_string_lossy().to_string(),
            quota_tier: QuotaTier::GoogleAiPro,
            active_model_id: "local::qwen3.5:9b".into(),
            compare_model_b_id: "local::gemma4:12b".into(),
            active_workspace_path: ws_path.clone(),
            active_session_id: sess_id,
            auto_approve_edits: false,
            auto_approve_commands: false,
            idle_unload_minutes: 15,
            local_ctx_size: 32768,
            local_gpu_layers: 99,
            expose_local_api: false,
            local_server_port: 18080,
            api_keys: ApiKeys::default(),
            ui,
            orchestrator: OrchestratorConfig::default(),
            auto_switch_models: true,
            fallback_to_local: false,
            fallback_policy: FallbackPolicy::Ask,
            cloud_outsourcing_policy: harness_store::CloudOutsourcingPolicy::Autonomous,
            uni_study_posture: harness_store::StudyPosture::Adaptive,
            fallback_chain: Vec::new(),
            model_aliases: std::collections::BTreeMap::new(),
            allowed_runtimes: Vec::new(),
            trusted_workspaces: if trust_key.is_empty() {
                Vec::new()
            } else {
                vec![trust_key]
            },
            local_only_memory: false,
            memory_require_approval: true,
            rag_enable_embeddings: false,
            rag_embedding_model: String::new(),
            automations_paused: false,
            automations_windows_toast: false,
            local_kv_cache_type: "q8_0".to_string(),
            model_launch_presets: std::collections::BTreeMap::new(),
            session_spend_warn_usd: None,
            hard_budget_cap_usd: None,
            session_token_budget: None,
            outsource_free_only: false,
            favorite_models: Vec::new(),
        },
        workspaces: vec![WorkspaceEntry {
            id: "demo-ws-1".into(),
            name: "Cinder".into(),
            path: ws_path,
            is_uni_project: false,
            uni_course_name: None,
        }],
        sessions: vec![session],
        usage: HashMap::new(),
        custom_quotas: HashMap::new(),
        synced_google_models: Vec::new(),
        verified_provider_models: HashMap::new(),
        blocked_models: HashMap::new(),
        mcp_servers: vec![
            McpServerEntry {
                id: "plugin::mcp-filesystem".into(),
                name: "Filesystem".into(),
                transport: "stdio".into(),
                target: "npx -y @modelcontextprotocol/server-filesystem".into(),
                enabled: true,
                command: "npx".into(),
                args: Vec::new(),
                env: HashMap::new(),
                url: String::new(),
                source: "catalog".into(),
                needs_network: false,
                read_only: true,
            },
            McpServerEntry {
                id: "plugin::mcp-git".into(),
                name: "Git".into(),
                transport: "stdio".into(),
                target: "uvx mcp-server-git".into(),
                enabled: true,
                command: "uvx".into(),
                args: Vec::new(),
                env: HashMap::new(),
                url: String::new(),
                source: "catalog".into(),
                needs_network: false,
                read_only: false,
            },
        ],
        custom_models: Vec::new(),
    }
}

pub fn stage_demo_environment(
    preset: DemoPreset,
    theme_override: Option<&str>,
) -> anyhow::Result<DemoDirGuard> {
    let root = std::env::temp_dir().join(format!("cinder_demo_{}", uuid::Uuid::new_v4().simple()));
    let guard = DemoDirGuard { root };
    let data_dir = guard.data_dir();
    let ws_dir = guard.workspace_dir();

    std::fs::create_dir_all(data_dir.join("models"))?;
    std::fs::create_dir_all(ws_dir.join("src"))?;
    std::fs::create_dir_all(ws_dir.join("notes"))?;

    std::fs::write(
        ws_dir.join("README.md"),
        "# Cinder Demo Workspace\n\nDeterministic workspace for UI and layout verification.\n",
    )?;
    std::fs::write(
        ws_dir.join("src").join("theme.rs"),
        "pub struct SurfaceTokens {\n    pub canvas: [u8; 3],\n    pub panel: [u8; 3],\n    pub surface: [u8; 3],\n    pub raised: [u8; 3],\n}\n",
    )?;
    std::fs::write(
        ws_dir.join("notes").join("architecture.md"),
        "# Spatial Canvas Notes\n\nSee [[README]] for project overview and UI tokens in `src/theme.rs`.\n",
    )?;

    let theme = theme_override.unwrap_or("cinder_forge");
    let state = build_demo_persisted_state(preset, &ws_dir, &data_dir, theme);
    let payload = serde_json::to_string_pretty(&state)?;
    std::fs::write(data_dir.join("state.json"), payload)?;

    Ok(guard)
}

pub fn apply_demo_preset_to_state(
    preset: DemoPreset,
    state: &mut GuiState,
    backend: &Arc<BackendHandle>,
) {
    match preset {
        DemoPreset::Hub => state.open_settings_hub(),
        DemoPreset::Stage => {
            state.show_settings_modal = false;
            state.show_workbench = true;
            state.sidebar_tab = SidebarTab::Files;
            state.open_stage_tab(StageTab::Editor);
            backend.load_workspace_file("src/theme.rs".into());
        }
        DemoPreset::Chat | DemoPreset::Empty | DemoPreset::LongChat => {
            state.show_workbench = false;
            state.show_settings_modal = false;
        }
    }
}

#[cfg(test)]
pub fn build_demo_snapshot(preset: DemoPreset, theme: &str) -> crate::backend::UiSnapshot {
    use crate::backend::{SessionSummary, UiSnapshot};
    use harness_core::{skills::builtin_skills, MemorySnapshot, SkillLedger};
    use harness_models::{
        ActiveServerBackend, EngineStatus, EngineStatusKind, GpuInfo, HardwareReport, ServerStatus,
    };
    use harness_net::AuditSummary;
    use harness_store::LiveActivityStatus;
    use harness_tools::{
        vault::VaultIndex, GitWorkspaceStatus, ProjectDependenciesOverview, WorkspaceFileNode,
    };

    let now = Utc::now();
    let ws_dir = PathBuf::from(r"C:\demo\Cinder");
    let data_dir = PathBuf::from(r"C:\demo\data");
    let persisted = build_demo_persisted_state(preset, &ws_dir, &data_dir, theme);
    let active_session = persisted.sessions.first().cloned();
    let sessions = persisted
        .sessions
        .iter()
        .map(|s| SessionSummary {
            id: s.id.clone(),
            title: s.title.clone(),
            workspace_path: s.workspace_path.clone(),
            mode: s.mode,
            message_count: s.messages.len(),
            updated_at: s.updated_at,
            message_texts: s.messages.iter().map(|m| m.content.clone()).collect(),
            pinned: s.pinned,
            archived: s.archived,
            estimated_cost_usd: 0.0,
        })
        .collect();

    UiSnapshot {
        settings: persisted.settings,
        workspaces: persisted.workspaces,
        sessions,
        active_session,
        workspace_tree: Arc::new(vec![WorkspaceFileNode {
            name: "README.md".into(),
            rel_path: "README.md".into(),
            is_dir: false,
            size_bytes: 96,
            extension: "md".into(),
        }]),
        scratch_files: Vec::new(),
        vault: Arc::new(VaultIndex::default()),
        git_status: GitWorkspaceStatus {
            is_repo: false,
            branch: "main".into(),
            ahead: 0,
            behind: 0,
            file_statuses: Default::default(),
            modified_dirs: Default::default(),
        },
        workspace_rules: String::new(),
        workspace_instruction_files: Vec::new(),
        skills: builtin_skills(),
        skill_ledger: SkillLedger::default(),
        memory: MemorySnapshot::default(),
        hardware: HardwareReport {
            os: "windows".into(),
            arch: "x86_64".into(),
            cpu_cores: 16,
            system_ram_mb: 32768,
            gpus: vec![GpuInfo {
                name: "NVIDIA GeForce RTX 3080 Ti".into(),
                vram_total_mb: 12288,
                vram_used_mb: 4300,
                vram_free_mb: 7988,
                driver_version: "560.94".into(),
                backend: "CUDA".into(),
                utilization_pct: Some(34),
            }],
            primary_vram_mb: 12288,
            drives: Vec::new(),
            probed_at: now,
        },
        local_models: Vec::new(),
        cloud_catalog: Arc::new(Vec::new()),
        cloud_quotas: Vec::new(),
        custom_models: persisted.custom_models,
        mcp_servers: persisted.mcp_servers,
        engine_status: EngineStatus {
            llama_server_installed: true,
            llama_server_path: Some(r"C:\demo\engines\llama-server.exe".into()),
            install_status: EngineStatusKind::Installed,
            install_message: "Ready".into(),
            install_progress_pct: 100.0,
            ollama_loopback_detected: false,
            ollama_models: Vec::new(),
        },
        server_status: ServerStatus {
            running: true,
            backend: ActiveServerBackend::LlamaServer,
            model_id: Some("local::qwen3.5:9b".into()),
            model_name: Some("qwen3.5:9b".into()),
            endpoint_url: Some("http://127.0.0.1:18080".into()),
            port: 18080,
            ctx_size: 32768,
            gpu_layers: 99,
            expose_local_api: false,
            api_token_required: false,
            pid: Some(4242),
            started_at: Some(now),
            last_active_at: Some(now),
            loaded_models: vec!["qwen3.5:9b".into()],
            vram_bytes: 4_300 * 1024 * 1024,
            has_mmproj: false,
            recent_logs: Vec::new(),
            last_error: None,
            kv_cache_type: "q8_0".into(),
            telemetry: harness_models::LocalInferenceTelemetry {
                last_tokens_per_sec: Some(68.4),
                last_prompt_tok_per_sec: Some(540.0),
                last_ttft_ms: Some(42),
                last_completion_tokens: 148,
                last_measured_at: Some(now),
            },
        },
        downloads: Vec::new(),
        privacy_audit: AuditSummary {
            privacy_mode: PrivacyMode::StrictLocal,
            total_loopback_requests: 12,
            external_requests_allowed: 0,
            external_requests_blocked: 0,
            entries: Vec::new(),
        },
        live_activity: LiveActivityStatus::default(),
        toolchains: Arc::new(Vec::new()),
        plugins_catalog: Arc::new(Vec::new()),
        project_deps: Arc::new(ProjectDependenciesOverview {
            workspace_path: ws_dir.to_string_lossy().to_string(),
            detected_ecosystems: Vec::new(),
            installed_by_manager: HashMap::new(),
            allowlist: Vec::new(),
        }),
        install_jobs: Vec::new(),
        scheduled_jobs: Vec::new(),
        automation_runs: Vec::new(),
        unread_inbox_count: 0,
        vram_history: vec![3900, 4100, 4250, 4300],
        openrouter_credits: None,
    }
}

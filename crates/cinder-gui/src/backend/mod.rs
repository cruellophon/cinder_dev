use chrono::Utc;
use harness_core::{
    accept_checkpoint_file, accept_checkpoint_hunk, answer_pending_question,
    approve_memory_proposal, clear_automation_runs, compact_session_context_with_llm,
    compute_next_run, delete_custom_skill_with_ledger, delete_scheduled_job,
    delete_session_artifact, execute_scheduled_job, fork_session_at_message,
    handle_plan_review_action, list_skills_with_global, list_workspace_instruction_files,
    load_automation_runs, load_memory_snapshot, load_scheduled_jobs, load_skill_ledger,
    load_workspace_rules, mark_all_runs_read, mark_run_read, reject_memory_proposal,
    resolve_pending_approval, resolve_pending_fallback, revert_checkpoint_file,
    revert_checkpoint_hunk, rewind_session_to_message, rollback_entire_checkpoint,
    rollback_skill_revision, save_custom_skill_with_ledger, save_memory_direct,
    save_workspace_rules, select_tier_cloud_model, toggle_scheduled_job, undo_memory_revision,
    upsert_scheduled_job, upsert_session_artifact, AutomationRunRecord, CloudTier, DeliveryTarget,
    HarnessContext, JobMode, MemoryScope, MemorySnapshot, ScheduledJob, SkillLedger,
};
use harness_models::{
    assess_vram_fit_with_kv, inspect_hf_repo, probe_hardware, scan_local_models_with_kv,
    search_hf_gguf, DownloadJob, DownloadManager, EngineStatus, GpuInfo, HardwareReport,
    HfModelSummary, HfRepoDetails, KvCacheQuant, LocalModelEntry, ServerManager, ServerStatus,
};
use harness_net::{AuditSummary, NetworkGate, PrivacyMode};
use harness_providers::{
    probe_gemini_model_live, sync_google_models, verify_and_discover_provider_models,
    ProviderVerifyStatus,
};
use harness_store::{
    compute_catalog_and_quotas, provider_key_name, AgentMode, AppSettings, CinderPaths, CinderStore,
    ChatMessage, LocalModelPreset, McpServerEntry, MediaAttachment, ModelCatalogEntry,
    ModelQuotaLimit, ModelQuotaSnapshot, OrchestratorConfig, ProviderKind, QuotaTier, Session,
    SkillDefinition, UiCustomization, WorkspaceEntry,
};
use harness_tools::{
    build_workspace_index_with_config, create_workspace_dir, create_workspace_file,
    delete_workspace_entry, evict_mcp_server_session, export_antigravity_mcp_json,
    inspect_git_diff_head, inspect_git_status, inspect_project_dependencies,
    install_curated_plugin, install_custom_project_dependency, install_project_dependency,
    is_dependency_allowlisted, list_plugin_catalog_with_status, list_workspace_tree, pick_files,
    pick_folder, pick_save_file, probe_mcp_server, probe_toolchains, rename_workspace_entry,
    resolve_workspace_path, reveal_in_file_manager, search_workspace_knowledge,
    sync_from_antigravity, uninstall_curated_plugin, uninstall_project_dependency,
    validate_custom_package_name,
    vault::{create_or_load_daily_note, link_unlinked_mention_in_file, VaultIndex},
    AntigravitySyncReport, GitDiffEntry, GitWorkspaceStatus, IndexStats, InstallJobManager,
    InstallJobRecord, KnowledgeSearchHit, McpProbeResult, PluginCatalogView,
    ProjectDependenciesOverview, RagEmbedConfig, ToolchainStatus, WorkspaceFileNode,
};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use tokio::runtime::Runtime;
use uuid::Uuid;

use crate::app_state::{ingest_external_paths_blocking, IngestedAttachments};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderPickTarget {
    Workspace,
    Vault,
}

#[derive(Debug, Clone)]
pub struct OpenedFilePayload {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub kind: String, // "text" | "image" | "pdf" | "binary"
    pub content: String,
    pub bytes: Vec<u8>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct SessionSummary {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub mode: AgentMode,
    pub message_count: usize,
    pub updated_at: chrono::DateTime<Utc>,
    pub message_texts: Vec<String>,
    pub pinned: bool,
    pub archived: bool,
    pub estimated_cost_usd: f64,
}

#[derive(Debug, Clone)]
pub struct UiSnapshot {
    pub settings: AppSettings,
    pub workspaces: Vec<WorkspaceEntry>,
    pub sessions: Vec<SessionSummary>,
    pub active_session: Option<Session>,
    pub workspace_tree: Arc<Vec<WorkspaceFileNode>>,
    pub scratch_files: Vec<WorkspaceFileNode>,
    pub vault: Arc<VaultIndex>,
    pub git_status: GitWorkspaceStatus,
    pub workspace_rules: String,
    pub workspace_instruction_files: Vec<String>,
    pub skills: Vec<SkillDefinition>,
    pub skill_ledger: SkillLedger,
    pub memory: MemorySnapshot,
    pub hardware: HardwareReport,
    pub local_models: Vec<LocalModelEntry>,
    pub cloud_catalog: Arc<Vec<ModelCatalogEntry>>,
    pub cloud_quotas: Vec<ModelQuotaSnapshot>,
    pub custom_models: Vec<ModelCatalogEntry>,
    pub mcp_servers: Vec<McpServerEntry>,
    pub engine_status: EngineStatus,
    pub server_status: ServerStatus,
    pub downloads: Vec<DownloadJob>,
    pub privacy_audit: AuditSummary,
    pub live_activity: harness_store::LiveActivityStatus,
    pub toolchains: Arc<Vec<ToolchainStatus>>,
    pub plugins_catalog: Arc<Vec<PluginCatalogView>>,
    pub project_deps: Arc<ProjectDependenciesOverview>,
    pub install_jobs: Vec<InstallJobRecord>,
    pub scheduled_jobs: Vec<ScheduledJob>,
    pub automation_runs: Vec<AutomationRunRecord>,
    pub unread_inbox_count: usize,
    pub vram_history: Vec<u64>,
    /// Cached OpenRouter account credit balance `(remaining_usd, total_credits_usd)`.
    pub openrouter_credits: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Default)]
pub struct UiLayoutPrefsPatch {
    pub window_width: Option<f32>,
    pub window_height: Option<f32>,
    pub window_maximized: Option<bool>,
    pub sidebar_width: Option<f32>,
    pub stage_width: Option<f32>,
    pub terminal_height: Option<f32>,
    pub editor_line_numbers: Option<bool>,
    pub editor_word_wrap: Option<bool>,
}

#[derive(Debug, Clone, Default)]
pub struct KeysPatch {
    pub gemini_api_key: Option<String>,
    pub anthropic_api_key: Option<String>,
    pub openrouter_api_key: Option<String>,
    pub openai_compat_base_url: Option<String>,
    pub openai_compat_api_key: Option<String>,
    pub huggingface_token: Option<String>,
    pub brave_search_api_key: Option<String>,
    pub clear_keys: Vec<String>,
}

pub enum BackendEvent {
    FullSnapshot(Box<UiSnapshot>),
    LiveTick {
        live_activity: harness_store::LiveActivityStatus,
        downloads: Vec<DownloadJob>,
        install_jobs: Vec<InstallJobRecord>,
        server_status: ServerStatus,
        privacy_audit: AuditSummary,
        live_gpus: Option<Vec<GpuInfo>>,
        live_vram_history: Option<Vec<u64>>,
        was_downloading_or_installing_finished: bool,
    },
    TurnFinished(Result<Session, String>),
    ChatRewound {
        session: Session,
        prompt_text: String,
        attached_files: Vec<String>,
        attachments: Vec<MediaAttachment>,
    },
    SessionForked {
        new_session_id: String,
        title: String,
    },
    Toast {
        msg: String,
        is_error: bool,
    },
    FolderPicked {
        target: FolderPickTarget,
        path: String,
    },
    FilesPicked(Vec<String>),
    AttachmentsIngested(IngestedAttachments),
    ClipboardTextForChat(String),
    ClipboardTextForEditor {
        rel_path: String,
        text: String,
    },
    FileLoaded(OpenedFilePayload),
    HfSearchResults(Vec<HfModelSummary>),
    HfRepoInspected(HfRepoDetails),
    ProviderVerifyResults(Vec<ProviderVerifyStatus>),
    KnowledgeIndexed(IndexStats),
    KnowledgeHits(Vec<KnowledgeSearchHit>),
    TerminalOutput {
        cmd: String,
        exit_code: i32,
        output: String,
        duration_ms: u64,
        cwd: String,
    },
    GitDiffLoaded(Vec<GitDiffEntry>),
    McpProbed(McpProbeResult),
    AntigravityExported(String),
    EntryRenamed {
        old_rel: String,
        new_rel: String,
    },
    EntryDeleted {
        rel_path: String,
    },
}

type CachedLocalModelsEntry = (
    String,
    u64,
    u32,
    String,
    std::time::Instant,
    Vec<LocalModelEntry>,
);

type CachedWorkspaceScanEntry = (
    String,
    std::time::Instant,
    Arc<Vec<WorkspaceFileNode>>,
    GitWorkspaceStatus,
    Arc<ProjectDependenciesOverview>,
);

pub struct BackendHandle {
    rt: Runtime,
    gate: Arc<NetworkGate>,
    store: Arc<CinderStore>,
    server_mgr: Arc<ServerManager>,
    download_mgr: Arc<DownloadManager>,
    install_jobs: InstallJobManager,
    cached_hardware: tokio::sync::RwLock<Option<HardwareReport>>,
    cached_toolchains: tokio::sync::RwLock<Option<Arc<Vec<ToolchainStatus>>>>,
    cached_vault: tokio::sync::RwLock<Option<Arc<VaultIndex>>>,
    cached_local_models: tokio::sync::RwLock<Option<CachedLocalModelsEntry>>,
    cached_ws_scan: tokio::sync::RwLock<Option<CachedWorkspaceScanEntry>>,
    cached_openrouter_credits: tokio::sync::RwLock<Option<(f64, f64, std::time::Instant)>>,
    vram_history: tokio::sync::RwLock<VecDeque<u64>>,
    scheduler_lock: tokio::sync::Mutex<()>,
    tx: Sender<BackendEvent>,
    ctx: egui::Context,
}

impl BackendHandle {
    pub fn start(ctx: egui::Context) -> anyhow::Result<(Arc<Self>, Receiver<BackendEvent>)> {
        Self::start_with_paths(ctx, CinderPaths::discover())
    }

    pub fn start_with_paths(
        ctx: egui::Context,
        paths: CinderPaths,
    ) -> anyhow::Result<(Arc<Self>, Receiver<BackendEvent>)> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?;
        let store = Arc::new(CinderStore::init(paths.clone())?);
        let initial_privacy = rt.block_on(async { store.snapshot().await.settings.privacy_mode });
        let gate = Arc::new(NetworkGate::new(initial_privacy)?);
        let server_mgr = Arc::new(ServerManager::new(paths.engines_dir.clone()));
        let download_mgr = Arc::new(DownloadManager::new());
        let install_jobs = InstallJobManager::new();

        let (tx, rx) = mpsc::channel();
        let handle = Arc::new(Self {
            rt,
            gate,
            store,
            server_mgr,
            download_mgr,
            install_jobs,
            cached_hardware: tokio::sync::RwLock::new(None),
            cached_toolchains: tokio::sync::RwLock::new(None),
            cached_vault: tokio::sync::RwLock::new(None),
            cached_local_models: tokio::sync::RwLock::new(None),
            cached_ws_scan: tokio::sync::RwLock::new(None),
            cached_openrouter_credits: tokio::sync::RwLock::new(None),
            vram_history: tokio::sync::RwLock::new(VecDeque::with_capacity(64)),
            scheduler_lock: tokio::sync::Mutex::new(()),
            tx,
            ctx,
        });

        // Background 4: debounced vault watcher (3s) so external markdown edits refresh backlinks/graph
        {
            let h = Arc::clone(&handle);
            handle.rt.spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(3));
                interval.tick().await;
                loop {
                    interval.tick().await;
                    let ws = h.store.snapshot().await.settings.active_workspace_path;
                    if ws.trim().is_empty() {
                        continue;
                    }
                    let prev_opt = h.cached_vault.read().await.clone();
                    let Some(prev) = prev_opt else {
                        continue;
                    };
                    if prev.workspace_path != ws {
                        continue;
                    }
                    let prev_sig: Vec<(String, u64, u64)> = prev
                        .notes
                        .iter()
                        .map(|n| (n.rel_path.clone(), n.modified_unix_secs, n.size_bytes))
                        .collect();
                    let ws_clone = ws.clone();
                    let prev_for_scan = Arc::clone(&prev);
                    let next = Arc::new(
                        tokio::task::spawn_blocking(move || {
                            VaultIndex::scan_incremental(Path::new(&ws_clone), Some(&prev_for_scan))
                        })
                        .await
                        .unwrap_or_else(|_| (*prev).clone()),
                    );
                    let next_sig: Vec<(String, u64, u64)> = next
                        .notes
                        .iter()
                        .map(|n| (n.rel_path.clone(), n.modified_unix_secs, n.size_bytes))
                        .collect();
                    if next_sig != prev_sig {
                        *h.cached_vault.write().await = Some(next);
                        h.emit_snapshot(false).await;
                    }
                }
            });
        }

        // Background 3: local cron automation scheduler (with launch catch-up)
        {
            let h = Arc::clone(&handle);
            handle.rt.spawn(async move {
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                let mut is_launch_pass = true;
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(30));
                loop {
                    interval.tick().await;
                    let root_snap = h.store.snapshot().await;
                    if root_snap.settings.automations_paused {
                        is_launch_pass = false;
                        continue;
                    }
                    let now = chrono::Utc::now();
                    let jobs = load_scheduled_jobs(h.store.paths());
                    let due: Vec<ScheduledJob> = jobs
                        .into_iter()
                        .filter(|j| {
                            j.enabled
                                && (!is_launch_pass || j.catch_up_on_launch)
                                && j.next_run_at.is_some_and(|nr| nr <= now)
                        })
                        .collect();
                    is_launch_pass = false;

                    for mut job in due {
                        let _guard = h.scheduler_lock.lock().await;
                        // Advance schedule immediately so repeated errors never tight-loop
                        job.next_run_at = compute_next_run(&job.cron_expr, chrono::Utc::now()).ok();
                        let _ = upsert_scheduled_job(h.store.paths(), job.clone());

                        let snap = h.store.snapshot().await;
                        let hw = h.hardware_snapshot(false).await;
                        let vault_dir = snap.settings.model_vault_dir.clone();
                        let vram = hw.primary_vram_mb;
                        let ctx_sz = snap.settings.local_ctx_size;
                        let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
                        let local_models = tokio::task::spawn_blocking(move || {
                            scan_local_models_with_kv(Path::new(&vault_dir), vram, ctx_sz, kv_q)
                        })
                        .await
                        .unwrap_or_default();

                        let ctx = HarnessContext {
                            gate: &h.gate,
                            store: &h.store,
                            server_mgr: &h.server_mgr,
                            local_models: &local_models,
                        };
                        let run = execute_scheduled_job(&ctx, job.clone()).await;
                        let msg = format!("Automation '{}': {}", run.job_title, run.status);
                        h.toast(msg.clone(), run.status == "error");
                        if snap.settings.automations_windows_toast {
                            send_windows_toast("Cinder Automation", &msg);
                        }
                        h.emit_snapshot(false).await;
                    }
                }
            });
        }

        // Background 1: idle VRAM auto-quench loop
        {
            let h = Arc::clone(&handle);
            handle.rt.spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                loop {
                    interval.tick().await;
                    let mins = h.store.snapshot().await.settings.idle_unload_minutes;
                    if h.server_mgr.check_idle_unload(&h.gate, mins).await {
                        tracing::info!(
                            "Auto-unloaded idle local model after {mins}m to free VRAM"
                        );
                        h.emit_snapshot(false).await;
                    }
                }
            });
        }

        // Background 2: lightweight live activity/download/install + live VRAM poll loop
        {
            let h = Arc::clone(&handle);
            handle.rt.spawn(async move {
                let mut had_bg_work = false;
                let mut last_gpu_poll =
                    std::time::Instant::now() - std::time::Duration::from_secs(10);
                let mut last_vram_used_mb: u64 = u64::MAX;
                let mut last_util_pct: Option<u8> = None;
                loop {
                    let sleep_ms = if had_bg_work { 50 } else { 320 };
                    tokio::time::sleep(std::time::Duration::from_millis(sleep_ms)).await;
                    let act = h.store.get_activity().await;
                    let downloads = h.download_mgr.list_jobs().await;
                    let jobs = h.install_jobs.list().await;

                    let bg_active = act.active
                        || downloads.iter().any(|d| {
                            matches!(
                                d.status,
                                harness_models::DownloadStatus::Downloading
                                    | harness_models::DownloadStatus::Verifying
                                    | harness_models::DownloadStatus::Queued
                            )
                        })
                        || jobs.iter().any(|j| j.status == "running");

                    let srv = h.server_mgr.server_status().await;
                    let gpu_interval = if bg_active || srv.running {
                        std::time::Duration::from_millis(2500)
                    } else {
                        std::time::Duration::from_secs(6)
                    };
                    let mut live_gpus_update: Option<Vec<GpuInfo>> = None;
                    let mut live_vram_history: Option<Vec<u64>> = None;
                    if last_gpu_poll.elapsed() >= gpu_interval {
                        last_gpu_poll = std::time::Instant::now();
                        if let Ok(gpus) =
                            tokio::task::spawn_blocking(harness_models::probe_live_gpus).await
                        {
                            let cur_used = gpus.first().map(|g| g.vram_used_mb).unwrap_or(0);
                            let cur_util = gpus.first().and_then(|g| g.utilization_pct);
                            let vram_changed = last_vram_used_mb == u64::MAX
                                || cur_used.abs_diff(last_vram_used_mb) >= 24
                                || cur_util != last_util_pct;
                            last_vram_used_mb = cur_used;
                            last_util_pct = cur_util;
                            if !gpus.is_empty() {
                                let mut vh = h.vram_history.write().await;
                                if vh.len() >= 60 {
                                    vh.pop_front();
                                }
                                vh.push_back(cur_used);
                                if vram_changed || bg_active || had_bg_work {
                                    live_vram_history = Some(vh.iter().copied().collect());
                                }
                            }
                            let mut hw_guard = h.cached_hardware.write().await;
                            if let Some(ref mut hw) = *hw_guard {
                                hw.gpus = gpus.clone();
                                if let Some(first_tot) = gpus.first().map(|g| g.vram_total_mb) {
                                    if first_tot > 0 {
                                        hw.primary_vram_mb = first_tot;
                                    }
                                }
                            }
                            if vram_changed || bg_active || had_bg_work {
                                live_gpus_update = Some(gpus);
                            }
                        }
                    }

                    if bg_active || had_bg_work || live_gpus_update.is_some() {
                        let finished_now = had_bg_work && !bg_active;
                        had_bg_work = bg_active;
                        h.send(BackendEvent::LiveTick {
                            live_activity: act,
                            downloads,
                            install_jobs: jobs,
                            server_status: srv,
                            privacy_audit: h.gate.audit_summary(),
                            live_gpus: live_gpus_update,
                            live_vram_history,
                            was_downloading_or_installing_finished: finished_now,
                        });
                        if finished_now {
                            h.invalidate_local_models_cache().await;
                            h.invalidate_ws_scan_cache().await;
                            h.emit_snapshot(false).await;
                        }
                    }
                }
            });
        }

        // Emit initial full snapshot immediately
        handle.refresh_state(false);
        Ok((handle, rx))
    }

    #[cfg(test)]
    pub fn new_for_headless_test(ctx: egui::Context, dir: &Path) -> Arc<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("headless test tokio runtime");
        let paths = CinderPaths::from_base_dir(dir.to_path_buf());
        let store = Arc::new(CinderStore::init(paths.clone()).expect("headless test store"));
        let gate = Arc::new(NetworkGate::new(PrivacyMode::StrictLocal).expect("headless gate"));
        let server_mgr = Arc::new(ServerManager::new(paths.engines_dir));
        let download_mgr = Arc::new(DownloadManager::new());
        let install_jobs = InstallJobManager::new();
        let (tx, _rx) = mpsc::channel();
        Arc::new(Self {
            rt,
            gate,
            store,
            server_mgr,
            download_mgr,
            install_jobs,
            cached_hardware: tokio::sync::RwLock::new(None),
            cached_toolchains: tokio::sync::RwLock::new(None),
            cached_vault: tokio::sync::RwLock::new(None),
            cached_local_models: tokio::sync::RwLock::new(None),
            cached_ws_scan: tokio::sync::RwLock::new(None),
            cached_openrouter_credits: tokio::sync::RwLock::new(None),
            vram_history: tokio::sync::RwLock::new(VecDeque::with_capacity(64)),
            scheduler_lock: tokio::sync::Mutex::new(()),
            tx,
            ctx,
        })
    }

    fn send(&self, ev: BackendEvent) {
        let _ = self.tx.send(ev);
        self.ctx.request_repaint();
    }

    fn toast(&self, msg: impl Into<String>, is_error: bool) {
        self.send(BackendEvent::Toast {
            msg: msg.into(),
            is_error,
        });
    }

    pub fn shutdown_local_models(&self) {
        let srv = Arc::clone(&self.server_mgr);
        let gate = Arc::clone(&self.gate);
        self.rt.block_on(async move {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                srv.stop_all_local_models(&gate),
            )
            .await;
        });
    }

}

mod snapshot;
pub use snapshot::estimate_session_cost_usd;
mod chat_ops;
mod workspace_ops;
mod forge_ops;
#[cfg(windows)]
fn send_windows_toast(title: &str, body: &str) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let ps = r#"$null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime]
$null = [Windows.Data.Xml.Dom.XmlDocument, Windows.Data.Xml.Dom.XmlDocument, ContentType = WindowsRuntime]
$t = [System.Security.SecurityElement]::Escape($env:CINDER_TOAST_TITLE)
$b = [System.Security.SecurityElement]::Escape($env:CINDER_TOAST_BODY)
$xml = New-Object Windows.Data.Xml.Dom.XmlDocument
$xml.LoadXml("<toast><visual><binding template='ToastText02'><text id='1'>$t</text><text id='2'>$b</text></binding></visual></toast>")
$toast = [Windows.UI.Notifications.ToastNotification]::new($xml)
[Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('Cinder').Show($toast)"#;
    let mut cmd = std::process::Command::new("powershell");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-WindowStyle",
        "Hidden",
        "-Command",
        ps,
    ])
    .env("CINDER_TOAST_TITLE", title)
    .env("CINDER_TOAST_BODY", body)
    .stdout(std::process::Stdio::null())
    .stderr(std::process::Stdio::null())
    .creation_flags(CREATE_NO_WINDOW);
    let _ = cmd.spawn();
}

#[cfg(target_os = "macos")]
fn send_windows_toast(title: &str, body: &str) {
    let script = r#"display notification (system attribute "CINDER_TOAST_BODY") with title (system attribute "CINDER_TOAST_TITLE")"#;
    let mut cmd = std::process::Command::new("osascript");
    cmd.args(["-e", script])
        .env("CINDER_TOAST_TITLE", title)
        .env("CINDER_TOAST_BODY", body)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let _ = cmd.spawn();
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn send_windows_toast(_title: &str, _body: &str) {}

const TERMINAL_CWD_MARKER: &str = "__CINDER_CWD_MARKER__:";

fn truncate_chars(s: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in s.char_indices().enumerate() {
        if count == max_chars {
            return format!("{}…", &s[..idx]);
        }
    }
    s.to_string()
}

pub(crate) fn parse_terminal_cwd_marker(stdout: &str) -> (String, Option<String>) {
    let mut kept: Vec<&str> = Vec::new();
    let mut found_cwd: Option<String> = None;
    for line in stdout.lines() {
        let trimmed_cr = line.trim_end_matches('\r');
        if let Some(rest) = trimmed_cr.strip_prefix(TERMINAL_CWD_MARKER) {
            let p = rest.trim();
            if !p.is_empty() {
                found_cwd = Some(p.to_string());
            }
        } else {
            kept.push(trimmed_cr);
        }
    }
    (kept.join("\n").trim().to_string(), found_cwd)
}

fn clean_verbatim(p: String) -> String {
    p.strip_prefix(r"\\?\").unwrap_or(&p).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_terminal_cwd_marker_strips_marker_and_extracts_path() {
        let raw = "cargo check ok\nFinished in 0.4s\n__CINDER_CWD_MARKER__:C:\\Projects\\Cinder\\crates\n";
        let (out, cwd) = parse_terminal_cwd_marker(raw);
        assert_eq!(out, "cargo check ok\nFinished in 0.4s");
        assert_eq!(cwd.as_deref(), Some("C:\\Projects\\Cinder\\crates"));

        let no_marker = "only output\n";
        let (out2, cwd2) = parse_terminal_cwd_marker(no_marker);
        assert_eq!(out2, "only output");
        assert_eq!(cwd2, None);
    }
}

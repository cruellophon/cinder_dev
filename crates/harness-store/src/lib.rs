pub mod drives;
mod secret_vault;
pub mod types;
pub mod usage;

pub use drives::{probe_storage_drives, CinderPaths, DriveInfo};
pub use types::*;
pub use usage::{
    compute_catalog_and_quotas, default_google_pro_catalog, gemini_model_priority_rank,
    has_provider_key, is_viable_gemini_chat_model, provider_key_name,
    sort_gemini_models_by_priority,
};

use chrono::Utc;
use harness_net::PrivacyMode;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::RwLock;
use uuid::Uuid;

fn default_workspaces() -> Vec<WorkspaceEntry> {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let name = cwd
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Current Workspace")
        .to_string();
    vec![WorkspaceEntry {
        id: Uuid::new_v4().to_string(),
        name,
        path: cwd.to_string_lossy().to_string(),
        is_uni_project: false,
        uni_course_name: None,
    }]
}

struct HashWriter(std::collections::hash_map::DefaultHasher);

impl std::io::Write for HashWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        std::hash::Hasher::write(&mut self.0, buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn sanitize_session_filename_id(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(96)
        .collect();
    if clean.is_empty() {
        "session".to_string()
    } else {
        clean
    }
}

fn session_file_path(sessions_dir: &Path, session_id: &str) -> PathBuf {
    sessions_dir.join(format!("{}.json", sanitize_session_filename_id(session_id)))
}

fn session_content_hash(sess: &Session) -> u64 {
    let mut hw = HashWriter(std::collections::hash_map::DefaultHasher::new());
    let _ = serde_json::to_writer(&mut hw, sess);
    std::hash::Hasher::finish(&hw.0)
}

fn atomic_write_json_bytes(path: &Path, payload: &[u8]) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("json.{}.tmp", Uuid::new_v4().simple()));
    #[cfg(unix)]
    {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        f.write_all(payload)?;
    }
    #[cfg(not(unix))]
    std::fs::write(&tmp, payload)?;

    let mut last_err = None;
    for attempt in 0..4 {
        match std::fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt < 3 {
                    std::thread::sleep(std::time::Duration::from_millis(15));
                }
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    Err(last_err
        .map(anyhow::Error::from)
        .unwrap_or_else(|| anyhow::anyhow!("Failed to persist {}", path.display())))
}

pub struct CinderStore {
    paths: CinderPaths,
    state: RwLock<PersistedState>,
    live_activity: RwLock<LiveActivityStatus>,
    abort_flag: AtomicBool,
    steering_queue: std::sync::Mutex<HashMap<String, Vec<String>>>,
    persisted_session_hashes: std::sync::Mutex<HashMap<String, u64>>,
}

impl CinderStore {
    pub fn init(paths: CinderPaths) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&paths.app_data_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(
                &paths.app_data_dir,
                std::fs::Permissions::from_mode(0o700),
            );
        }
        std::fs::create_dir_all(&paths.engines_dir)?;

        let mut state = if paths.state_file.exists() {
            let raw = std::fs::read_to_string(&paths.state_file)?;
            serde_json::from_str::<PersistedState>(&raw)
                .unwrap_or_else(|_| Self::default_state(&paths))
        } else {
            Self::default_state(&paths)
        };

        let sessions_dir = paths.sessions_dir();
        if sessions_dir.is_dir() {
            let mut merged: HashMap<String, Session> = HashMap::new();
            for s in state.sessions.drain(..) {
                merged.insert(s.id.clone(), s);
            }
            if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
                for entry in rd.flatten() {
                    let p = entry.path();
                    if p.is_file()
                        && p.extension()
                            .and_then(|e| e.to_str())
                            .map(|e| e.eq_ignore_ascii_case("json"))
                            .unwrap_or(false)
                    {
                        if let Ok(raw_s) = std::fs::read_to_string(&p) {
                            if let Ok(disk_sess) = serde_json::from_str::<Session>(&raw_s) {
                                let replace = merged
                                    .get(&disk_sess.id)
                                    .map(|cur| disk_sess.updated_at >= cur.updated_at)
                                    .unwrap_or(true);
                                if replace {
                                    merged.insert(disk_sess.id.clone(), disk_sess);
                                }
                            }
                        }
                    }
                }
            }
            let mut combined: Vec<Session> = merged.into_values().collect();
            combined.sort_by_key(|a| std::cmp::Reverse(a.updated_at));
            state.sessions = combined;
        }

        secret_vault::unseal_state_in_place(&mut state, &paths.state_file);
        Self::migrate_legacy_data_paths(&paths, &mut state);
        Self::sanitize_loaded_state(&mut state);
        let _ = std::fs::create_dir_all(&state.settings.model_vault_dir);

        let hashes = std::sync::Mutex::new(HashMap::new());
        Self::write_split_atomic(&paths, &state, &hashes)?;

        Ok(Self {
            paths,
            state: RwLock::new(state),
            live_activity: RwLock::new(LiveActivityStatus::default()),
            abort_flag: AtomicBool::new(false),
            steering_queue: std::sync::Mutex::new(HashMap::new()),
            persisted_session_hashes: hashes,
        })
    }

    pub fn request_abort(&self) {
        self.abort_flag.store(true, Ordering::SeqCst);
        self.clear_all_steering();
    }

    pub fn clear_abort(&self) {
        self.abort_flag.store(false, Ordering::SeqCst);
    }

    pub fn is_aborted(&self) -> bool {
        self.abort_flag.load(Ordering::SeqCst)
    }

    pub fn enqueue_steering(&self, session_id: &str, message: String) {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.steering_queue.lock() {
            let entry = guard.entry(session_id.to_string()).or_default();
            if entry.len() < 8 {
                entry.push(trimmed.to_string());
            }
        }
    }

    pub fn list_steering(&self, session_id: &str) -> Vec<String> {
        self.steering_queue
            .lock()
            .map(|guard| guard.get(session_id).cloned().unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn drain_steering(&self, session_id: &str) -> Vec<String> {
        self.steering_queue
            .lock()
            .map(|mut guard| guard.remove(session_id).unwrap_or_default())
            .unwrap_or_default()
    }

    pub fn remove_steering(&self, session_id: &str, idx: usize) {
        if let Ok(mut guard) = self.steering_queue.lock() {
            if let Some(list) = guard.get_mut(session_id) {
                if idx < list.len() {
                    list.remove(idx);
                }
                if list.is_empty() {
                    guard.remove(session_id);
                }
            }
        }
    }

    pub fn clear_all_steering(&self) {
        if let Ok(mut guard) = self.steering_queue.lock() {
            guard.clear();
        }
    }

    fn default_state(paths: &CinderPaths) -> PersistedState {
        let workspaces = default_workspaces();
        let active_workspace_path = workspaces
            .first()
            .map(|w| w.path.clone())
            .unwrap_or_else(|| ".".to_string());

        let now = Utc::now();
        let initial_session = Session {
            id: Uuid::new_v4().to_string(),
            title: "Workbench Session".into(),
            workspace_path: active_workspace_path.clone(),
            mode: AgentMode::Auto,
            messages: Vec::new(),
            pending_approval: None,
            active_plan: None,
            pending_question: None,
            pending_fallback: None,
            checkpoints: Vec::new(),
            artifacts: Vec::new(),
            pinned: false,
            archived: false,
            created_at: now,
            updated_at: now,
        };
        let active_session_id = initial_session.id.clone();

        PersistedState {
            settings: AppSettings {
                privacy_mode: PrivacyMode::StrictLocal,
                model_vault_dir: paths.default_vault_dir.to_string_lossy().to_string(),
                quota_tier: QuotaTier::GoogleAiPro,
                active_model_id: "local::qwen3.5:9b".into(),
                compare_model_b_id: "local::gemma4:12b".into(),
                active_workspace_path,
                active_session_id,
                auto_approve_edits: false,
                auto_approve_commands: false,
                idle_unload_minutes: 15,
                local_ctx_size: 16384,
                local_gpu_layers: 99,
                expose_local_api: false,
                local_server_port: 18080,
                api_keys: ApiKeys::default(),
                ui: UiCustomization {
                    onboarding_completed: false,
                    ..UiCustomization::default()
                },
                orchestrator: OrchestratorConfig::default(),
                auto_switch_models: true,
                fallback_to_local: false,
                fallback_policy: FallbackPolicy::Ask,
                cloud_outsourcing_policy: CloudOutsourcingPolicy::Autonomous,
                uni_study_posture: StudyPosture::Adaptive,
                fallback_chain: Vec::new(),
                model_aliases: std::collections::BTreeMap::new(),
                allowed_runtimes: Vec::new(),
                trusted_workspaces: Vec::new(),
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
            workspaces,
            sessions: vec![initial_session],
            usage: HashMap::new(),
            custom_quotas: HashMap::new(),
            synced_google_models: Vec::new(),
            verified_provider_models: HashMap::new(),
            blocked_models: HashMap::new(),
            mcp_servers: Vec::new(),
            custom_models: Vec::new(),
        }
    }

    fn migrate_legacy_data_paths(paths: &CinderPaths, state: &mut PersistedState) {
        if paths.app_data_dir.file_name().and_then(|n| n.to_str()) != Some("Cinder") {
            return;
        }
        let Some(parent) = paths.app_data_dir.parent() else {
            return;
        };
        let legacy_root = parent.join(drives::LEGACY_APP_DATA_DIR_NAME);
        let legacy_norm = legacy_root.to_string_lossy().replace('\\', "/");
        let legacy_norm_trimmed = legacy_norm.trim_end_matches('/');

        let rewrite_if_missing_legacy = |raw: &mut String| {
            let trimmed = raw.trim();
            if trimmed.is_empty() || Path::new(trimmed).exists() {
                return;
            }
            let cand_norm = trimmed.replace('\\', "/");
            let matches_prefix = if cfg!(windows) {
                cand_norm.len() >= legacy_norm_trimmed.len()
                    && cand_norm.is_char_boundary(legacy_norm_trimmed.len())
                    && cand_norm[..legacy_norm_trimmed.len()]
                        .eq_ignore_ascii_case(legacy_norm_trimmed)
            } else {
                cand_norm.starts_with(legacy_norm_trimmed)
            };
            if !matches_prefix {
                return;
            }
            let suffix = cand_norm[legacy_norm_trimmed.len()..].trim_start_matches('/');
            if cand_norm.len() > legacy_norm_trimmed.len()
                && !cand_norm[legacy_norm_trimmed.len()..].starts_with('/')
            {
                return;
            }
            let updated = if suffix.is_empty() {
                paths.app_data_dir.clone()
            } else {
                paths.app_data_dir.join(suffix)
            };
            *raw = updated.to_string_lossy().to_string();
        };

        rewrite_if_missing_legacy(&mut state.settings.model_vault_dir);
        rewrite_if_missing_legacy(&mut state.settings.active_workspace_path);
        for ws in &mut state.workspaces {
            rewrite_if_missing_legacy(&mut ws.path);
        }
        for sess in &mut state.sessions {
            rewrite_if_missing_legacy(&mut sess.workspace_path);
        }
    }

    fn sanitize_loaded_state(state: &mut PersistedState) {
        if state.settings.ui.theme == "antigravity_dark" && state.settings.ui.accent_color == "blue"
        {
            state.settings.ui.theme = "singularity_obsidian".into();
            state.settings.ui.accent_color = "amber".into();
            state.settings.ui.show_right_workbench = false;
        }
        if state.settings.ui.thinking_effort.trim().is_empty() {
            state.settings.ui.thinking_effort = "standard".into();
        }
        for srv in &mut state.mcp_servers {
            if matches!(srv.id.as_str(), "plugin::mcp-git" | "plugin::mcp-fetch") {
                srv.read_only = false;
            }
        }
        if state.synced_google_models.len() > 12 {
            // Legacy unprobed `/v1beta/models` catalog dump (e.g. contains `gemini-4-neon` with limit: 0).
            state.synced_google_models.clear();
            state.verified_provider_models.remove("google_gemini");
        }

        state.synced_google_models.retain(|m| {
            usage::is_viable_gemini_chat_model(&m.id)
                && !m.id.contains("nonexistent-")
                && !state.blocked_models.contains_key(&m.id)
        });
        usage::sort_gemini_models_by_priority(&mut state.synced_google_models);

        state.custom_models.retain(|m| {
            !m.id.contains("nonexistent-")
                && !m.id.to_ascii_lowercase().contains(":batch")
                && has_provider_key(&state.settings.api_keys, m.provider)
        });

        let api_keys = state.settings.api_keys.clone();
        state.verified_provider_models.retain(|prov_key, list| {
            let key_configured = match prov_key.as_str() {
                "google_gemini" => has_provider_key(&api_keys, ProviderKind::GoogleGemini),
                "anthropic" => has_provider_key(&api_keys, ProviderKind::Anthropic),
                "open_router" => has_provider_key(&api_keys, ProviderKind::OpenRouter),
                "open_ai_compat" => has_provider_key(&api_keys, ProviderKind::OpenAiCompat),
                _ => true,
            };
            if !key_configured {
                return false;
            }
            list.retain(|m| {
                !m.id.contains("nonexistent-")
                    && !m.id.to_ascii_lowercase().contains(":batch")
                    && has_provider_key(&api_keys, m.provider)
                    && (m.provider != ProviderKind::GoogleGemini
                        || (usage::is_viable_gemini_chat_model(&m.id)
                            && !state.blocked_models.contains_key(&m.id)))
            });
            if prov_key == "google_gemini" {
                usage::sort_gemini_models_by_priority(list);
            }
            !list.is_empty()
        });

        state.workspaces.retain(|w| {
            !w.name.starts_with("cinder_ws_verify_") && Path::new(&w.path).exists()
        });
        if state.workspaces.is_empty() {
            state.workspaces = default_workspaces();
        }
        if !state
            .workspaces
            .iter()
            .any(|w| w.path.eq_ignore_ascii_case(&state.settings.active_workspace_path))
        {
            state.settings.active_workspace_path = state
                .workspaces
                .first()
                .map(|w| w.path.clone())
                .unwrap_or_else(|| ".".into());
        }

        let (catalog, _) = compute_catalog_and_quotas(state);
        let active_id = state.settings.active_model_id.clone();
        let active_valid = active_id.starts_with("local::")
            || catalog.iter().any(|c| c.id == active_id && c.reachable);
        if !active_valid {
            state.settings.active_model_id = if !state.settings.api_keys.gemini_api_key.trim().is_empty() {
                catalog
                    .iter()
                    .find(|c| c.reachable && c.provider == ProviderKind::GoogleGemini)
                    .map(|c| c.id.clone())
                    .unwrap_or_else(|| "gemini-3-flash-preview".into())
            } else {
                "local::qwen3.5:9b".into()
            };
        }
    }

    pub fn paths(&self) -> &CinderPaths {
        &self.paths
    }

    pub async fn save(&self) -> anyhow::Result<()> {
        let guard = self.state.read().await;
        self.write_atomic(&guard)
    }

    fn write_atomic(&self, state: &PersistedState) -> anyhow::Result<()> {
        Self::write_split_atomic(&self.paths, state, &self.persisted_session_hashes)
    }

    fn write_split_atomic(
        paths: &CinderPaths,
        state: &PersistedState,
        cached_hashes: &std::sync::Mutex<HashMap<String, u64>>,
    ) -> anyhow::Result<()> {
        let meta_only = PersistedState {
            settings: state.settings.clone(),
            workspaces: state.workspaces.clone(),
            sessions: Vec::new(),
            usage: state.usage.clone(),
            custom_quotas: state.custom_quotas.clone(),
            synced_google_models: state.synced_google_models.clone(),
            verified_provider_models: state.verified_provider_models.clone(),
            blocked_models: state.blocked_models.clone(),
            mcp_servers: state.mcp_servers.clone(),
            custom_models: state.custom_models.clone(),
        };
        let disk_state = secret_vault::seal_state_for_disk(&meta_only, &paths.state_file)?;
        let meta_payload = serde_json::to_vec_pretty(&disk_state)?;
        atomic_write_json_bytes(&paths.state_file, &meta_payload)?;

        let sessions_dir = paths.sessions_dir();
        std::fs::create_dir_all(&sessions_dir)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&sessions_dir, std::fs::Permissions::from_mode(0o700));
        }
        let mut active_files = std::collections::HashSet::with_capacity(state.sessions.len());
        let mut next_hashes = HashMap::with_capacity(state.sessions.len());
        let prev_hashes = cached_hashes
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();

        for sess in &state.sessions {
            let file_path = session_file_path(&sessions_dir, &sess.id);
            if let Some(fname) = file_path.file_name().and_then(|n| n.to_str()) {
                active_files.insert(fname.to_string());
            }
            let h = session_content_hash(sess);
            next_hashes.insert(sess.id.clone(), h);
            let unchanged = prev_hashes.get(&sess.id) == Some(&h) && file_path.is_file();
            if !unchanged {
                let sess_bytes = serde_json::to_vec_pretty(sess)?;
                atomic_write_json_bytes(&file_path, &sess_bytes)?;
            }
        }

        if let Ok(rd) = std::fs::read_dir(&sessions_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                if p.is_file()
                    && p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("json"))
                        .unwrap_or(false)
                {
                    if let Some(fname) = p.file_name().and_then(|n| n.to_str()) {
                        if !active_files.contains(fname) {
                            let _ = std::fs::remove_file(&p);
                        }
                    }
                }
            }
        }

        if let Ok(mut guard) = cached_hashes.lock() {
            *guard = next_hashes;
        }
        Ok(())
    }

    pub async fn snapshot(&self) -> PersistedState {
        self.state.read().await.clone()
    }

    pub async fn update<F, R>(&self, f: F) -> anyhow::Result<R>
    where
        F: FnOnce(&mut PersistedState) -> R,
    {
        let result = {
            let mut guard = self.state.write().await;
            let res = f(&mut guard);
            self.write_atomic(&guard)?;
            res
        };
        Ok(result)
    }

    pub async fn set_activity(
        &self,
        session_id: Option<&str>,
        phase: &str,
        detail: &str,
        step: usize,
        max_steps: usize,
    ) {
        let mut guard = self.live_activity.write().await;
        guard.active = true;
        guard.session_id = session_id.map(|s| s.to_string());
        guard.phase = phase.to_string();
        guard.detail = detail.to_string();
        guard.step = step;
        guard.max_steps = max_steps;
        guard.updated_at = Utc::now();
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn set_activity_stream(
        &self,
        session_id: Option<&str>,
        phase: &str,
        detail: &str,
        step: usize,
        max_steps: usize,
        active_model: &str,
        partial_thinking: &str,
        partial_content: &str,
        completed_tools: &[ToolCallRecord],
    ) {
        let mut guard = self.live_activity.write().await;
        let same_sess = guard.session_id.as_deref() == session_id;
        let prev_prompt_tok = if same_sess { guard.live_prompt_tokens } else { 0 };
        let prev_comp_tok = if same_sess {
            guard.live_completion_tokens
        } else {
            0
        };
        let prev_tps = if same_sess {
            guard.live_tokens_per_sec
        } else {
            0.0
        };
        *guard = LiveActivityStatus {
            active: true,
            session_id: session_id.map(|s| s.to_string()),
            phase: phase.to_string(),
            detail: detail.to_string(),
            step,
            max_steps,
            partial_content: partial_content.to_string(),
            partial_thinking: partial_thinking.to_string(),
            base_thinking: partial_thinking.to_string(),
            active_model: active_model.to_string(),
            completed_tools: completed_tools.to_vec(),
            live_tool_name: String::new(),
            live_tool_output: String::new(),
            live_prompt_tokens: prev_prompt_tok,
            live_completion_tokens: prev_comp_tok,
            live_tokens_per_sec: prev_tps,
            updated_at: Utc::now(),
        };
    }

    pub async fn set_activity_tokens(&self, prompt_tokens: u64, completion_tokens: u64, tps: f32) {
        let mut guard = self.live_activity.write().await;
        if guard.active {
            guard.live_prompt_tokens = prompt_tokens;
            guard.live_completion_tokens = completion_tokens;
            guard.live_tokens_per_sec = tps;
            guard.updated_at = Utc::now();
        }
    }

    pub async fn set_live_tool_output(&self, tool_label: &str, output_tail: &str) {
        let mut guard = self.live_activity.write().await;
        if guard.active {
            guard.live_tool_name = tool_label.to_string();
            guard.live_tool_output = output_tail.to_string();
            guard.updated_at = Utc::now();
        }
    }

    pub async fn clear_live_tool_output(&self) {
        let mut guard = self.live_activity.write().await;
        guard.live_tool_name.clear();
        guard.live_tool_output.clear();
        guard.updated_at = Utc::now();
    }

    pub async fn update_activity_deltas(&self, partial_thinking: &str, partial_content: &str) {
        let mut guard = self.live_activity.write().await;
        if guard.active {
            guard.partial_thinking = match (
                guard.base_thinking.trim().is_empty(),
                partial_thinking.trim().is_empty(),
            ) {
                (true, _) => partial_thinking.to_string(),
                (false, true) => guard.base_thinking.clone(),
                (false, false) => {
                    format!("{}\n\n{}", guard.base_thinking.trim(), partial_thinking.trim())
                }
            };
            guard.partial_content = partial_content.to_string();
            guard.updated_at = Utc::now();
        }
    }

    pub async fn update_activity_stream_metrics(
        &self,
        partial_thinking: &str,
        partial_content: &str,
        est_completion_tokens: u64,
        live_tps: f32,
    ) {
        let mut guard = self.live_activity.write().await;
        if guard.active {
            guard.partial_thinking = match (
                guard.base_thinking.trim().is_empty(),
                partial_thinking.trim().is_empty(),
            ) {
                (true, _) => partial_thinking.to_string(),
                (false, true) => guard.base_thinking.clone(),
                (false, false) => {
                    format!("{}\n\n{}", guard.base_thinking.trim(), partial_thinking.trim())
                }
            };
            guard.partial_content = partial_content.to_string();
            guard.live_completion_tokens = guard.live_completion_tokens.max(est_completion_tokens);
            if live_tps > 0.0 && live_tps.is_finite() {
                guard.live_tokens_per_sec = live_tps;
            }
            guard.updated_at = Utc::now();
        }
    }

    pub async fn clear_activity(&self) {
        let mut guard = self.live_activity.write().await;
        *guard = LiveActivityStatus::default();
    }

    pub async fn get_activity(&self) -> LiveActivityStatus {
        self.live_activity.read().await.clone()
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn record_usage(
        &self,
        model_id: &str,
        prompt_tokens: u64,
        completion_tokens: u64,
        thinking_tokens: u64,
        provider_remaining_requests: Option<u64>,
        provider_limit_requests: Option<u64>,
        provider_remaining_tokens: Option<u64>,
        provider_limit_tokens: Option<u64>,
    ) -> anyhow::Result<()> {
        let now = Utc::now();
        let today = now.date_naive();
        let total = prompt_tokens + completion_tokens + thinking_tokens;

        self.update(|s| {
            let entry = s
                .usage
                .entry(model_id.to_string())
                .or_insert_with(|| ModelUsageState::new(model_id, today));
            entry.roll_day_if_needed(today, now);
            entry.rpd_used += 1;
            entry.tokens_today += total;
            entry.prompt_tokens_today += prompt_tokens;
            entry.completion_tokens_today += completion_tokens;
            entry.thinking_tokens_today += thinking_tokens;
            entry.recent_events.push_back(TokenEvent {
                timestamp: now,
                total_tokens: total,
            });
            if provider_remaining_requests.is_some() {
                entry.provider_remaining_requests = provider_remaining_requests;
            }
            if provider_limit_requests.is_some() {
                entry.provider_limit_requests = provider_limit_requests;
            }
            if provider_remaining_tokens.is_some() {
                entry.provider_remaining_tokens = provider_remaining_tokens;
            }
            if provider_limit_tokens.is_some() {
                entry.provider_limit_tokens = provider_limit_tokens;
            }
            entry.last_used_at = Some(now);
        })
        .await
    }

    pub async fn mark_model_blocked(&self, model_id: &str, reason: &str) -> anyhow::Result<()> {
        self.update(|s| {
            s.blocked_models
                .insert(model_id.to_string(), reason.to_string());
            s.synced_google_models.retain(|m| m.id != model_id);
            for list in s.verified_provider_models.values_mut() {
                list.retain(|m| m.id != model_id);
            }
        })
        .await
    }

    pub async fn build_cloud_catalog_and_quotas(
        &self,
    ) -> (Vec<ModelCatalogEntry>, Vec<ModelQuotaSnapshot>) {
        let state = self.state.read().await;
        compute_catalog_and_quotas(&state)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_pct_updates_after_usage() {
        let dir = std::env::temp_dir().join(format!("cinder_store_test_{}", Uuid::new_v4()));
        let paths = CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let store = CinderStore::init(paths).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            store
                .record_usage(
                    "gemini-3-flash-preview",
                    1_250_000,
                    1_250_000,
                    0,
                    None,
                    None,
                    None,
                    None,
                )
                .await
                .unwrap();
            let (_, snaps) = store.build_cloud_catalog_and_quotas().await;
            let pro = snaps
                .iter()
                .find(|s| s.model_id == "gemini-3-flash-preview")
                .unwrap();
            assert_eq!(pro.tokens_today, 2_500_000);
            assert!((pro.remaining_daily_pct - 90.0).abs() < 0.01);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reachability_respects_configured_api_keys() {
        let dir = std::env::temp_dir().join(format!("cinder_reach_test_{}", Uuid::new_v4()));
        let paths = CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let store = CinderStore::init(paths).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let (cat_empty, _) = store.build_cloud_catalog_and_quotas().await;
            assert!(cat_empty.iter().all(|m| !m.reachable));

            store
                .update(|s| {
                    s.settings.api_keys.gemini_api_key = "test-gemini-key".into();
                })
                .await
                .unwrap();

            let (cat_with_gem, _) = store.build_cloud_catalog_and_quotas().await;
            let gem = cat_with_gem
                .iter()
                .find(|m| m.id == "gemini-3-flash-preview")
                .unwrap();
            let claude = cat_with_gem
                .iter()
                .find(|m| m.id == "claude-sonnet-4-5")
                .unwrap();
            assert!(gem.reachable);
            assert!(!claude.reachable);

            store
                .mark_model_blocked("gemini-3-flash-preview", "0 quota limit")
                .await
                .unwrap();
            let (cat_blocked, snaps_blocked) = store.build_cloud_catalog_and_quotas().await;
            let gem_blocked = cat_blocked
                .iter()
                .find(|m| m.id == "gemini-3-flash-preview")
                .unwrap();
            assert!(!gem_blocked.reachable);
            let snap_blocked = snaps_blocked
                .iter()
                .find(|s| s.model_id == "gemini-3-flash-preview")
                .unwrap();
            assert_eq!(snap_blocked.remaining_daily_pct, 0.0);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_filters_unstable_models_and_resets_active() {
        assert!(!is_viable_gemini_chat_model("gemini-3.7-flash"));
        assert!(!is_viable_gemini_chat_model("gemini-3.8-flash"));
        assert!(!is_viable_gemini_chat_model("gemini-3.5-flash"));
        assert!(!is_viable_gemini_chat_model("gemma-4-31b-it"));
        assert!(is_viable_gemini_chat_model("gemini-3-flash-preview"));
        assert!(is_viable_gemini_chat_model("gemini-3.5-flash-lite"));
        assert!(is_viable_gemini_chat_model("gemini-3.1-flash-lite"));
        assert!(is_viable_gemini_chat_model("gemini-3.6-flash"));

        let dir = std::env::temp_dir().join(format!("cinder_sanitize_test_{}", Uuid::new_v4()));
        let paths = CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let store = CinderStore::init(paths.clone()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let mk = |id: &str, prov: ProviderKind| ModelCatalogEntry {
                id: id.into(),
                display_name: id.into(),
                provider: prov,
                context_window: 128_000,
                supports_thinking: false,
                supports_tools: true,
                supports_vision: true,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            };
            store
                .update(|s| {
                    s.settings.api_keys.gemini_api_key = "test-gem".into();
                    s.settings.active_model_id = "gemini-3.7-flash".into();
                    s.synced_google_models = vec![
                        mk("gemini-3.7-flash", ProviderKind::GoogleGemini),
                        mk("gemini-3.5-flash-lite", ProviderKind::GoogleGemini),
                        mk("gemini-3-flash-preview", ProviderKind::GoogleGemini),
                    ];
                    s.verified_provider_models.insert(
                        "google_gemini".into(),
                        s.synced_google_models.clone(),
                    );
                    s.verified_provider_models.insert(
                        "open_ai_compat".into(),
                        vec![mk("nonexistent-model-xyz", ProviderKind::OpenAiCompat)],
                    );
                })
                .await
                .unwrap();
        });
        drop(store);

        let reloaded = CinderStore::init(paths).unwrap();
        rt.block_on(async {
            let snap = reloaded.snapshot().await;
            assert_eq!(snap.settings.active_model_id, "gemini-3-flash-preview");
            assert!(!snap
                .verified_provider_models
                .contains_key("open_ai_compat"));
            let gem_list = &snap.verified_provider_models["google_gemini"];
            assert_eq!(gem_list[0].id, "gemini-3-flash-preview");
            assert!(!gem_list.iter().any(|m| m.id == "gemini-3.7-flash"));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sanitize_downgrades_mutating_and_network_mcp_readonly_flags() {
        let dir = std::env::temp_dir().join(format!("cinder_mcp_sanitize_{}", Uuid::new_v4()));
        let paths = CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let store = CinderStore::init(paths.clone()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            store
                .update(|s| {
                    s.mcp_servers.push(McpServerEntry {
                        id: "plugin::mcp-git".into(),
                        name: "Git Repository Inspector MCP".into(),
                        transport: "stdio".into(),
                        target: "python -m mcp_server_git".into(),
                        enabled: true,
                        command: "python".into(),
                        args: vec!["-m".into(), "mcp_server_git".into()],
                        env: HashMap::new(),
                        url: String::new(),
                        source: "catalog".into(),
                        needs_network: false,
                        read_only: true,
                    });
                    s.mcp_servers.push(McpServerEntry {
                        id: "plugin::mcp-fetch".into(),
                        name: "Web Fetch & Markdown MCP".into(),
                        transport: "stdio".into(),
                        target: "python -m mcp_server_fetch".into(),
                        enabled: true,
                        command: "python".into(),
                        args: vec!["-m".into(), "mcp_server_fetch".into()],
                        env: HashMap::new(),
                        url: String::new(),
                        source: "catalog".into(),
                        needs_network: true,
                        read_only: true,
                    });
                })
                .await
                .unwrap();
        });
        drop(store);

        let reloaded = CinderStore::init(paths).unwrap();
        rt.block_on(async {
            let snap = reloaded.snapshot().await;
            assert!(snap.mcp_servers.iter().all(|m| !m.read_only));
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn state_persists_encrypted_secrets_and_migrates_legacy_plaintext() {
        let dir = std::env::temp_dir().join(format!("cinder_vault_test_{}", Uuid::new_v4()));
        let paths = CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let secret_gem = "AIzaSy-very-secret-gemini-token";
        let secret_ant = "sk-ant-very-secret-token";
        let secret_mcp = "mcp-secret-bearer-token";

        let store = CinderStore::init(paths.clone()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            store
                .update(|s| {
                    s.settings.api_keys.gemini_api_key = secret_gem.into();
                    s.settings.api_keys.anthropic_api_key = secret_ant.into();
                    let mut env = HashMap::new();
                    env.insert("API_TOKEN".into(), secret_mcp.into());
                    s.mcp_servers.push(McpServerEntry {
                        id: "test-srv".into(),
                        name: "Test".into(),
                        transport: "stdio".into(),
                        target: "echo".into(),
                        enabled: false,
                        command: "echo".into(),
                        args: Vec::new(),
                        env,
                        url: String::new(),
                        source: "manual".into(),
                        needs_network: false,
                        read_only: false,
                    });
                })
                .await
                .unwrap();
        });
        drop(store);

        let disk_raw = std::fs::read_to_string(&paths.state_file).unwrap();
        assert!(!disk_raw.contains(secret_gem));
        assert!(!disk_raw.contains(secret_ant));
        assert!(!disk_raw.contains(secret_mcp));
        let disk_parsed: PersistedState = serde_json::from_str(&disk_raw).unwrap();
        let expected_prefix = if cfg!(windows) { "dpapi:v1:" } else { "sealed:v1:" };
        assert!(disk_parsed
            .settings
            .api_keys
            .gemini_api_key
            .starts_with(expected_prefix));
        assert!(disk_parsed.mcp_servers[0].env["API_TOKEN"].starts_with(expected_prefix));

        let reloaded = CinderStore::init(paths.clone()).unwrap();
        rt.block_on(async {
            let snap = reloaded.snapshot().await;
            assert_eq!(snap.settings.api_keys.gemini_api_key, secret_gem);
            assert_eq!(snap.settings.api_keys.anthropic_api_key, secret_ant);
            assert_eq!(snap.mcp_servers[0].env["API_TOKEN"], secret_mcp);
        });
        drop(reloaded);

        // Simulate a legacy plaintext state.json and verify automatic migration on load
        let legacy_secret = "AIzaSy-legacy-plaintext-key";
        let mut legacy = disk_parsed;
        legacy.settings.api_keys.gemini_api_key = legacy_secret.into();
        std::fs::write(&paths.state_file, serde_json::to_string_pretty(&legacy).unwrap()).unwrap();

        let migrated = CinderStore::init(paths.clone()).unwrap();
        rt.block_on(async {
            let snap = migrated.snapshot().await;
            assert_eq!(snap.settings.api_keys.gemini_api_key, legacy_secret);
        });
        let migrated_raw = std::fs::read_to_string(&paths.state_file).unwrap();
        assert!(!migrated_raw.contains(legacy_secret));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persists_sessions_individually_and_migrates_legacy_monolithic_state() {
        let dir = std::env::temp_dir().join(format!(
            "cinder_split_sessions_{}",
            Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let paths = CinderPaths::from_base_dir(dir.clone());

        let legacy_sid = "legacy-session-1".to_string();
        let now = Utc::now();
        let mut legacy = CinderStore::default_state(&paths);
        legacy.sessions = vec![Session {
            id: legacy_sid.clone(),
            title: "Legacy Uni Session".into(),
            workspace_path: ".".into(),
            mode: AgentMode::Agent,
            messages: vec![ChatMessage {
                id: "m1".into(),
                role: "user".into(),
                content: "Prove theorem 1".into(),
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
                created_at: now,
            }],
            pending_approval: None,
            active_plan: None,
            pending_question: None,
            pending_fallback: None,
            checkpoints: Vec::new(),
            artifacts: Vec::new(),
            pinned: false,
            archived: false,
            created_at: now,
            updated_at: now,
        }];
        std::fs::write(&paths.state_file, serde_json::to_string_pretty(&legacy).unwrap()).unwrap();

        let store = CinderStore::init(paths.clone()).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let snap = store.snapshot().await;
            assert_eq!(snap.sessions.len(), 1);
            assert_eq!(snap.sessions[0].id, legacy_sid);
            assert_eq!(snap.sessions[0].messages.len(), 1);
        });

        // Verify state.json no longer holds inline sessions and sessions/<id>.json exists
        let state_disk: PersistedState =
            serde_json::from_str(&std::fs::read_to_string(&paths.state_file).unwrap()).unwrap();
        assert!(state_disk.sessions.is_empty());
        assert!(paths.sessions_dir().join("legacy-session-1.json").is_file());

        // Add a second session, reload, then delete it and verify file pruning
        let sid2 = "second-session-2".to_string();
        rt.block_on(async {
            store
                .update(|s| {
                    let mut s2 = s.sessions[0].clone();
                    s2.id = sid2.clone();
                    s2.title = "Second".into();
                    s.sessions.push(s2);
                })
                .await
                .unwrap();
        });
        assert!(paths.sessions_dir().join("second-session-2.json").is_file());

        rt.block_on(async {
            store
                .update(|s| {
                    s.sessions.retain(|x| x.id != sid2);
                })
                .await
                .unwrap();
        });
        assert!(!paths.sessions_dir().join("second-session-2.json").is_file());
        assert!(paths.sessions_dir().join("legacy-session-1.json").is_file());

        let reloaded = CinderStore::init(paths.clone()).unwrap();
        rt.block_on(async {
            let snap = reloaded.snapshot().await;
            assert_eq!(snap.sessions.len(), 1);
            assert_eq!(snap.sessions[0].id, legacy_sid);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}

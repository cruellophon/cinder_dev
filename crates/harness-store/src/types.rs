use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use harness_net::PrivacyMode;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuotaTier {
    #[default]
    GoogleAiPro,
    FreeTier,
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    LocalLlama,
    LocalOllama,
    GoogleGemini,
    Anthropic,
    OpenRouter,
    OpenAiCompat,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelQuotaLimit {
    pub rpm_limit: u64,
    pub tpm_limit: u64,
    pub rpd_limit: u64,
    pub daily_token_limit: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub provider: ProviderKind,
    pub context_window: u64,
    pub supports_thinking: bool,
    pub supports_tools: bool,
    pub supports_vision: bool,
    pub tier_note: String,
    pub quota_limit: Option<ModelQuotaLimit>,
    #[serde(default)]
    pub reachable: bool,
    #[serde(default)]
    pub reachability_reason: String,
    #[serde(default)]
    pub antigravity_alias: Option<String>,
    #[serde(default)]
    pub requires_payment: bool,
    #[serde(default)]
    pub prompt_price_per_token: Option<f64>,
    #[serde(default)]
    pub completion_price_per_token: Option<f64>,
}

impl ModelCatalogEntry {
    /// Returns true if this model incurs per-token or payment-required cloud costs.
    pub fn is_paid_model(&self) -> bool {
        if self.id.starts_with("local::") || self.id.ends_with(":free") {
            return false;
        }
        self.requires_payment
            || self.prompt_price_per_token.is_some_and(|p| p > 0.0)
            || self.completion_price_per_token.is_some_and(|p| p > 0.0)
    }
}

/// Canonical per-session USD spend estimator shared across the Token Monitor, session sidebar,
/// and hard spend-cap enforcement so UI and backend always agree to the exact cent.
pub fn estimate_session_cost_usd(session: &Session, catalog: &[ModelCatalogEntry]) -> f64 {
    let mut total = 0.0f64;
    for msg in &session.messages {
        if msg.role != "assistant" {
            continue;
        }
        let Some(ref raw_id) = msg.model_id else {
            continue;
        };
        let stripped = raw_id
            .strip_prefix("openrouter/")
            .or_else(|| raw_id.strip_prefix("local::"))
            .unwrap_or(raw_id.as_str());
        let matched = catalog.iter().find(|c| {
            c.id.eq_ignore_ascii_case(raw_id)
                || c.id.eq_ignore_ascii_case(stripped)
                || c.id
                    .strip_prefix("openrouter/")
                    .is_some_and(|s| s.eq_ignore_ascii_case(stripped))
        });
        let Some(entry) = matched else {
            continue;
        };
        let p_in = entry.prompt_price_per_token.unwrap_or(0.0);
        let p_out = entry.completion_price_per_token.unwrap_or(0.0);
        if p_in > 0.0 || p_out > 0.0 {
            total += (msg.prompt_tokens.unwrap_or(0) as f64) * p_in
                + (msg.completion_tokens.unwrap_or(0) as f64) * p_out;
        }
    }
    total
}

/// Sum total prompt + completion tokens across all messages in a session.
pub fn estimate_session_total_tokens(session: &Session) -> u64 {
    session
        .messages
        .iter()
        .fold(0u64, |acc, m| {
            acc.saturating_add(m.prompt_tokens.unwrap_or(0))
                .saturating_add(m.completion_tokens.unwrap_or(0))
        })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TokenEvent {
    pub timestamp: DateTime<Utc>,
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelUsageState {
    pub model_id: String,
    pub date: NaiveDate,
    pub rpd_used: u64,
    pub tokens_today: u64,
    pub prompt_tokens_today: u64,
    pub completion_tokens_today: u64,
    pub thinking_tokens_today: u64,
    pub recent_events: VecDeque<TokenEvent>,
    pub provider_remaining_requests: Option<u64>,
    pub provider_limit_requests: Option<u64>,
    pub provider_remaining_tokens: Option<u64>,
    pub provider_limit_tokens: Option<u64>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl ModelUsageState {
    pub fn new(model_id: &str, today: NaiveDate) -> Self {
        Self {
            model_id: model_id.to_string(),
            date: today,
            rpd_used: 0,
            tokens_today: 0,
            prompt_tokens_today: 0,
            completion_tokens_today: 0,
            thinking_tokens_today: 0,
            recent_events: VecDeque::new(),
            provider_remaining_requests: None,
            provider_limit_requests: None,
            provider_remaining_tokens: None,
            provider_limit_tokens: None,
            last_used_at: None,
        }
    }

    pub fn roll_day_if_needed(&mut self, today: NaiveDate, now: DateTime<Utc>) {
        if self.date != today {
            self.date = today;
            self.rpd_used = 0;
            self.tokens_today = 0;
            self.prompt_tokens_today = 0;
            self.completion_tokens_today = 0;
            self.thinking_tokens_today = 0;
            self.provider_remaining_requests = None;
            self.provider_remaining_tokens = None;
        }
        let cutoff = now - ChronoDuration::seconds(60);
        while let Some(front) = self.recent_events.front() {
            if front.timestamp < cutoff {
                self.recent_events.pop_front();
            } else {
                break;
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelQuotaSnapshot {
    pub model_id: String,
    pub display_name: String,
    pub provider: ProviderKind,
    pub context_window: u64,
    pub supports_thinking: bool,
    pub supports_tools: bool,
    pub remaining_daily_pct: f64,
    pub rpm_used: u64,
    pub rpm_limit: u64,
    pub tpm_used: u64,
    pub tpm_limit: u64,
    pub rpd_used: u64,
    pub rpd_limit: u64,
    pub tokens_today: u64,
    pub daily_token_limit: u64,
    pub prompt_tokens_today: u64,
    pub completion_tokens_today: u64,
    pub thinking_tokens_today: u64,
    pub reset_in_seconds: i64,
    pub header_source: bool,
    #[serde(default)]
    pub reachable: bool,
    #[serde(default)]
    pub reachability_reason: String,
    #[serde(default)]
    pub antigravity_alias: Option<String>,
    #[serde(default)]
    pub requires_payment: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ApiKeys {
    pub gemini_api_key: String,
    pub anthropic_api_key: String,
    pub openrouter_api_key: String,
    pub openai_compat_base_url: String,
    pub openai_compat_api_key: String,
    pub huggingface_token: String,
    pub brave_search_api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub is_uni_project: bool,
    #[serde(default)]
    pub uni_course_name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyPosture {
    #[default]
    Adaptive,
    Tutor,
    CoSolver,
    ExamPrep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentMode {
    #[default]
    Auto,
    Chat,
    Plan,
    Agent,
    Orchestrator,
    Compare,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskTier {
    SafeReadOnly,
    #[default]
    WorkspaceMutation,
    HighRiskDestructive,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanStep {
    pub step_number: usize,
    pub description: String,
    pub files_touched: Vec<String>,
    pub verification: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanStatus {
    AwaitingReview,
    Approved,
    ChangesRequested,
    Executed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanArtifact {
    pub id: String,
    pub title: String,
    pub summary: String,
    pub steps: Vec<PlanStep>,
    pub markdown: String,
    pub status: PlanStatus,
    pub model_id: String,
    #[serde(default)]
    pub executor_model_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FallbackPolicy {
    #[default]
    Ask,
    AutoChain,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudOutsourcingPolicy {
    Manual,
    Assisted,
    #[default]
    Autonomous,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingModelFallback {
    pub id: String,
    pub failed_model_id: String,
    pub error_summary: String,
    pub reason: String,
    pub candidates: Vec<String>,
    pub mode: AgentMode,
    pub agent_history_json: String,
    pub step_index: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingUserQuestion {
    pub id: String,
    pub question: String,
    pub options: Vec<String>,
    pub allow_multiple: bool,
    pub model_id: String,
    pub agent_history_json: String,
    pub step_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileChangeStatus {
    PendingReview,
    Accepted,
    Reverted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileBackup {
    pub rel_path: String,
    pub existed_before: bool,
    pub previous_content: Option<String>,
    pub new_content: Option<String>,
    pub diff: String,
    pub status: FileChangeStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TurnCheckpoint {
    pub id: String,
    pub session_id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
    pub files: Vec<FileBackup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillDefinition {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub prompt_template: String,
    pub recommended_mode: AgentMode,
    pub is_builtin: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveActivityStatus {
    pub active: bool,
    pub session_id: Option<String>,
    pub phase: String,
    pub detail: String,
    pub step: usize,
    pub max_steps: usize,
    #[serde(default)]
    pub partial_content: String,
    #[serde(default)]
    pub partial_thinking: String,
    #[serde(default)]
    pub base_thinking: String,
    #[serde(default)]
    pub active_model: String,
    #[serde(default)]
    pub completed_tools: Vec<ToolCallRecord>,
    #[serde(default)]
    pub live_tool_name: String,
    #[serde(default)]
    pub live_tool_output: String,
    #[serde(default)]
    pub live_prompt_tokens: u64,
    #[serde(default)]
    pub live_completion_tokens: u64,
    #[serde(default)]
    pub live_tokens_per_sec: f32,
    pub updated_at: DateTime<Utc>,
}

impl Default for LiveActivityStatus {
    fn default() -> Self {
        Self {
            active: false,
            session_id: None,
            phase: "idle".into(),
            detail: String::new(),
            step: 0,
            max_steps: 0,
            partial_content: String::new(),
            partial_thinking: String::new(),
            base_thinking: String::new(),
            active_model: String::new(),
            completed_tools: Vec::new(),
            live_tool_name: String::new(),
            live_tool_output: String::new(),
            live_prompt_tokens: 0,
            live_completion_tokens: 0,
            live_tokens_per_sec: 0.0,
            updated_at: Utc::now(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OrchestratorPhaseRecord {
    pub phase: String,
    pub model_id: String,
    pub summary: String,
    pub latency_ms: u64,
    pub tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRecord {
    pub id: String,
    pub name: String,
    pub arguments_json: String,
    pub status: String,
    pub output: String,
    pub diff: Option<String>,
    pub file_path: Option<String>,
    #[serde(default)]
    pub risk_tier: Option<RiskTier>,
    #[serde(default)]
    pub subagent_summary: Option<String>,
    #[serde(default)]
    pub subagent_model: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaAttachment {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    #[serde(default)]
    pub data_base64: Option<String>,
    #[serde(default)]
    pub text_content: Option<String>,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionArtifact {
    pub id: String,
    pub title: String,
    pub kind: String, // "task_list" | "plan" | "walkthrough" | "report" | "html_widget"
    pub content: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    pub content: String,
    pub thinking: Option<String>,
    pub model_id: Option<String>,
    pub latency_ms: Option<u64>,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub tool_calls: Vec<ToolCallRecord>,
    pub compare_partner: Option<CompareResult>,
    #[serde(default)]
    pub checkpoint_id: Option<String>,
    #[serde(default)]
    pub plan_artifact: Option<PlanArtifact>,
    #[serde(default)]
    pub orchestrator_phases: Vec<OrchestratorPhaseRecord>,
    #[serde(default)]
    pub attached_files: Vec<String>,
    #[serde(default)]
    pub attachments: Vec<MediaAttachment>,
    #[serde(default)]
    pub artifact_id: Option<String>,
    #[serde(default)]
    pub fallback_from_model_id: Option<String>,
    #[serde(default)]
    pub fallback_reason: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompareResult {
    pub model_id: String,
    pub content: String,
    pub thinking: Option<String>,
    pub latency_ms: u64,
    pub total_tokens: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingToolApproval {
    pub id: String,
    pub tool_name: String,
    pub arguments_json: String,
    pub reason: String,
    pub diff_preview: Option<String>,
    pub target_path: Option<String>,
    pub model_id: String,
    pub agent_history_json: String,
    pub step_index: usize,
    #[serde(default)]
    pub risk_tier: RiskTier,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub mode: AgentMode,
    pub messages: Vec<ChatMessage>,
    pub pending_approval: Option<PendingToolApproval>,
    #[serde(default)]
    pub active_plan: Option<PlanArtifact>,
    #[serde(default)]
    pub pending_question: Option<PendingUserQuestion>,
    #[serde(default)]
    pub pending_fallback: Option<PendingModelFallback>,
    #[serde(default)]
    pub checkpoints: Vec<TurnCheckpoint>,
    #[serde(default)]
    pub artifacts: Vec<SessionArtifact>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub archived: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

fn default_enabled_modules() -> Vec<String> {
    vec![
        "fs_read".into(),
        "fs_write".into(),
        "shell".into(),
        "rag".into(),
        "subagents".into(),
        "web".into(),
    ]
}

fn default_thinking_effort() -> String {
    "standard".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpServerEntry {
    pub id: String,
    pub name: String,
    pub transport: String,
    /// Display string: the command line (stdio) or URL (http). Kept for older state files.
    pub target: String,
    pub enabled: bool,
    /// Executable for stdio servers (resolved at install time).
    #[serde(default)]
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: std::collections::HashMap<String, String>,
    /// Remote Streamable-HTTP endpoint for http servers.
    #[serde(default)]
    pub url: String,
    /// "catalog" (curated one-click install), "antigravity" (imported), or "manual".
    #[serde(default = "default_mcp_source")]
    pub source: String,
    /// Server reaches the internet itself; blocked while Strict Local mode is on.
    #[serde(default)]
    pub needs_network: bool,
    /// Every tool on this server is read-only, so calls never need approval.
    #[serde(default)]
    pub read_only: bool,
}

fn default_mcp_source() -> String {
    "manual".into()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UiCustomization {
    pub theme: String,
    pub accent_color: String,
    pub font_scale: String,
    pub show_right_workbench: bool,
    pub wrap_code_blocks: bool,
    pub show_token_metrics: bool,
    #[serde(default)]
    pub unload_after_turn: bool,
    pub custom_system_prompt: String,
    #[serde(default = "default_enabled_modules")]
    pub enabled_modules: Vec<String>,
    #[serde(default = "default_thinking_effort")]
    pub thinking_effort: String,
    /// Whether the 3-step first-run onboarding wizard has been completed or dismissed.
    #[serde(default = "default_true")]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub window_width: Option<f32>,
    #[serde(default)]
    pub window_height: Option<f32>,
    #[serde(default)]
    pub window_maximized: bool,
    #[serde(default)]
    pub sidebar_width: Option<f32>,
    #[serde(default)]
    pub stage_width: Option<f32>,
    #[serde(default)]
    pub terminal_height: Option<f32>,
    #[serde(default = "default_true")]
    pub editor_line_numbers: bool,
    #[serde(default = "default_true")]
    pub editor_word_wrap: bool,
    #[serde(default = "default_code_font_scale")]
    pub code_font_scale: String,
    #[serde(default = "default_ui_density")]
    pub ui_density: String,
    #[serde(default = "default_chat_width")]
    pub chat_width: String,
    #[serde(default = "default_ambient_glow")]
    pub ambient_glow: String,
    #[serde(default = "default_corner_style")]
    pub corner_style: String,
}

fn default_code_font_scale() -> String {
    "default".into()
}

fn default_ui_density() -> String {
    "balanced".into()
}

fn default_chat_width() -> String {
    "standard".into()
}

fn default_ambient_glow() -> String {
    "subtle".into()
}

fn default_corner_style() -> String {
    "rounded".into()
}

impl Default for UiCustomization {
    fn default() -> Self {
        Self {
            theme: "cinder_forge".into(),
            accent_color: "cinder".into(),
            font_scale: "default".into(),
            show_right_workbench: false,
            wrap_code_blocks: true,
            show_token_metrics: true,
            unload_after_turn: false,
            custom_system_prompt: String::new(),
            enabled_modules: default_enabled_modules(),
            thinking_effort: default_thinking_effort(),
            onboarding_completed: true,
            window_width: None,
            window_height: None,
            window_maximized: false,
            sidebar_width: None,
            stage_width: None,
            terminal_height: None,
            editor_line_numbers: true,
            editor_word_wrap: true,
            code_font_scale: default_code_font_scale(),
            ui_density: default_ui_density(),
            chat_width: default_chat_width(),
            ambient_glow: default_ambient_glow(),
            corner_style: default_corner_style(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct OrchestratorConfig {
    pub planner_model_id: String,
    pub executor_model_id: String,
    #[serde(default)]
    pub vision_model_id: String,
    /// Optional explicit model override for `delegate_research` sub-agent (empty = Auto).
    #[serde(default)]
    pub research_model_id: String,
    /// Optional explicit model override for `delegate_expert` sub-agent (empty = Auto).
    #[serde(default)]
    pub expert_model_id: String,
    /// Optional explicit cloud model override for pre-turn auto-outsourcing (empty = Auto).
    #[serde(default)]
    pub outsource_model_id: String,
    pub review_before_execute: bool,
    pub auto_verify_after_edits: bool,
    pub max_autonomous_steps: usize,
    pub only_show_reachable_models: bool,
}

impl Default for OrchestratorConfig {
    fn default() -> Self {
        Self {
            planner_model_id: "local::gemma4:12b".into(),
            executor_model_id: "local::qwen3.5:9b".into(),
            vision_model_id: String::new(),
            research_model_id: String::new(),
            expert_model_id: String::new(),
            outsource_model_id: String::new(),
            review_before_execute: true,
            auto_verify_after_edits: true,
            max_autonomous_steps: 8,
            only_show_reachable_models: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AllowedRuntimeEntry {
    pub id: String,
    pub label: String,
    pub executable: String,
    #[serde(default)]
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSettings {
    pub privacy_mode: PrivacyMode,
    pub model_vault_dir: String,
    pub quota_tier: QuotaTier,
    pub active_model_id: String,
    pub compare_model_b_id: String,
    pub active_workspace_path: String,
    pub active_session_id: String,
    pub auto_approve_edits: bool,
    pub auto_approve_commands: bool,
    pub idle_unload_minutes: u64,
    pub local_ctx_size: u32,
    pub local_gpu_layers: i32,
    pub expose_local_api: bool,
    pub local_server_port: u16,
    pub api_keys: ApiKeys,
    #[serde(default)]
    pub ui: UiCustomization,
    #[serde(default)]
    pub orchestrator: OrchestratorConfig,
    /// Automatically retry on another reachable model when one is rate-limited,
    /// out of quota, overloaded, or unavailable.
    #[serde(default = "default_true")]
    pub auto_switch_models: bool,
    /// Allow automatic switching to fall back to local GGUF / Ollama models
    /// (off by default because it loads the GPU without asking).
    #[serde(default)]
    pub fallback_to_local: bool,
    /// Controls fallback behavior on model failure / rate limits:
    /// Ask before switching (default), Auto-switch along user's chain, or Strict (never switch).
    #[serde(default)]
    pub fallback_policy: FallbackPolicy,
    /// Controls when local models automatically outsource heavy/stalled work to cloud models in Hybrid Mode.
    #[serde(default)]
    pub cloud_outsourcing_policy: CloudOutsourcingPolicy,
    /// Preferred study behavior inside Uni workspaces or attached exercise PDFs.
    #[serde(default)]
    pub uni_study_posture: StudyPosture,
    /// User-ordered fallback model IDs tried in order when a primary model fails.
    #[serde(default)]
    pub fallback_chain: Vec<String>,
    /// User-assigned custom display aliases mapped by model ID.
    #[serde(default)]
    pub model_aliases: std::collections::BTreeMap<String, String>,
    /// Explicit user opt-in CLI runtimes (Posture 2: disabled unless added and toggled on).
    #[serde(default)]
    pub allowed_runtimes: Vec<AllowedRuntimeEntry>,
    /// Normalized workspace folder paths explicitly trusted for automatic repo instruction loading.
    #[serde(default)]
    pub trusted_workspaces: Vec<String>,
    /// Keep persistent memory (`USER.md` & `MEMORY.md`) local-only (omit from cloud models).
    #[serde(default)]
    pub local_only_memory: bool,
    /// Require user review in Memory Inbox before agent memory writes apply to disk (ON by default).
    #[serde(default = "default_true")]
    pub memory_require_approval: bool,
    /// Opt-in dense local embedding vectors for workspace RAG (loopback llama-server / Ollama).
    #[serde(default)]
    pub rag_enable_embeddings: bool,
    /// Preferred local embedding model ID when `rag_enable_embeddings` is enabled.
    #[serde(default)]
    pub rag_embedding_model: String,
    /// Global kill-switch / pause toggle for scheduled background automations.
    #[serde(default)]
    pub automations_paused: bool,
    /// Fire an optional Windows desktop toast when a scheduled automation finishes.
    #[serde(default)]
    pub automations_windows_toast: bool,
    /// KV-cache quantization passed to local llama-server ("f16", "q8_0", or "q4_0").
    #[serde(default = "default_kv_cache_type")]
    pub local_kv_cache_type: String,
    /// Per-model local launch parameter overrides keyed by model ID.
    #[serde(default)]
    pub model_launch_presets: std::collections::BTreeMap<String, LocalModelPreset>,
    /// Optional soft USD warning threshold per session inside the Token & Context Monitor.
    #[serde(default)]
    pub session_spend_warn_usd: Option<f64>,
    /// Optional hard USD spend cap per session — blocks paid cloud/OpenRouter calls once reached.
    #[serde(default)]
    pub hard_budget_cap_usd: Option<f64>,
    /// Optional per-session token ceiling — disables automatic cloud outsourcing once exceeded.
    #[serde(default)]
    pub session_token_budget: Option<u64>,
    /// When true, automatic outsourcing and sub-agent selection never pick paid cloud/OpenRouter models.
    #[serde(default)]
    pub outsource_free_only: bool,
    /// User-starred model IDs pinned to the top of Mode & Model and cycled via Ctrl+Shift+M.
    #[serde(default)]
    pub favorite_models: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalModelPreset {
    pub ctx_size: u32,
    pub gpu_layers: i32,
    pub kv_cache_type: String,
    pub temperature: f32,
}

fn default_kv_cache_type() -> String {
    "q8_0".to_string()
}

pub fn normalize_workspace_trust_key(path: &Path) -> String {
    let raw = path.as_os_str().to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let resolved =
        std::fs::canonicalize(Path::new(trimmed)).unwrap_or_else(|_| PathBuf::from(trimmed));
    let mut s = resolved.to_string_lossy().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    let mut s = s.replace('\\', "/");
    while s.len() > 1 && s.ends_with('/') {
        if cfg!(windows) && s.len() == 3 && s.as_bytes()[1] == b':' {
            break;
        }
        s.pop();
    }
    if cfg!(windows) {
        s = s.to_ascii_lowercase();
    }
    s
}

impl AppSettings {
    /// Returns the user-assigned alias for `model_id` if present and non-empty,
    /// otherwise returns `fallback`.
    pub fn resolve_model_alias<'a>(&'a self, model_id: &str, fallback: &'a str) -> &'a str {
        self.model_aliases
            .get(model_id)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .unwrap_or(fallback)
    }

    pub fn is_workspace_trusted(&self, workspace_root: &Path) -> bool {
        let key = normalize_workspace_trust_key(workspace_root);
        !key.is_empty() && self.trusted_workspaces.iter().any(|w| w == &key)
    }

    pub fn trust_workspace(&mut self, workspace_root: &Path) {
        let key = normalize_workspace_trust_key(workspace_root);
        if !key.is_empty() && !self.trusted_workspaces.iter().any(|w| w == &key) {
            self.trusted_workspaces.push(key);
        }
    }

    pub fn untrust_workspace(&mut self, workspace_root: &Path) {
        let key = normalize_workspace_trust_key(workspace_root);
        if !key.is_empty() {
            self.trusted_workspaces.retain(|w| w != &key);
        }
    }
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PersistedState {
    pub settings: AppSettings,
    pub workspaces: Vec<WorkspaceEntry>,
    pub sessions: Vec<Session>,
    pub usage: HashMap<String, ModelUsageState>,
    pub custom_quotas: HashMap<String, ModelQuotaLimit>,
    pub synced_google_models: Vec<ModelCatalogEntry>,
    #[serde(default)]
    pub verified_provider_models: HashMap<String, Vec<ModelCatalogEntry>>,
    #[serde(default)]
    pub blocked_models: HashMap<String, String>,
    #[serde(default)]
    pub mcp_servers: Vec<McpServerEntry>,
    #[serde(default)]
    pub custom_models: Vec<ModelCatalogEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_customization_deserializes_legacy_json_with_defaults() {
        let raw = r#"{"theme":"cinder_forge","accent_color":"cinder","font_scale":"default"}"#;
        let ui: UiCustomization = serde_json::from_str(raw).expect("legacy json should parse");
        assert_eq!(ui.code_font_scale, "default");
        assert_eq!(ui.ui_density, "balanced");
        assert_eq!(ui.chat_width, "standard");
        assert_eq!(ui.ambient_glow, "subtle");
        assert_eq!(ui.corner_style, "rounded");
    }

    #[test]
    fn canonical_session_cost_and_paid_model_detection_work() {
        let catalog = vec![
            ModelCatalogEntry {
                id: "openai/gpt-4o".into(),
                display_name: "GPT-4o".into(),
                provider: ProviderKind::OpenRouter,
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
                prompt_price_per_token: Some(0.0000025),
                completion_price_per_token: Some(0.00001),
            },
            ModelCatalogEntry {
                id: "google/gemini-2.0-flash:free".into(),
                display_name: "Gemini Free".into(),
                provider: ProviderKind::OpenRouter,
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
                prompt_price_per_token: Some(0.0),
                completion_price_per_token: Some(0.0),
            },
        ];
        assert!(catalog[0].is_paid_model());
        assert!(!catalog[1].is_paid_model());

        let sess = Session {
            id: "s1".into(),
            title: "Test".into(),
            workspace_path: String::new(),
            mode: AgentMode::Chat,
            checkpoints: Vec::new(),
            messages: vec![ChatMessage {
                id: "m1".into(),
                role: "assistant".into(),
                content: "ok".into(),
                thinking: None,
                model_id: Some("openrouter/openai/gpt-4o".into()),
                latency_ms: Some(100),
                prompt_tokens: Some(100_000),
                completion_tokens: Some(10_000),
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
                created_at: Utc::now(),
            }],
            created_at: Utc::now(),
            updated_at: Utc::now(),
            active_plan: None,
            pending_question: None,
            pending_approval: None,
            pending_fallback: None,
            artifacts: Vec::new(),
            pinned: false,
            archived: false,
        };
        let cost = estimate_session_cost_usd(&sess, &catalog);
        // 100k * 2.5e-6 = 0.25, 10k * 1e-5 = 0.10 => 0.35
        assert!((cost - 0.35).abs() < 1e-9, "unexpected cost: {cost}");
        assert_eq!(estimate_session_total_tokens(&sess), 110_000);
    }
}

use crate::backend::{BackendHandle, OpenedFilePayload, UiSnapshot};
use harness_models::{HfModelSummary, HfRepoDetails};
use harness_providers::ProviderVerifyStatus;
use harness_store::{AgentMode, PlanStatus, ProviderKind};
use harness_tools::{GitDiffEntry, IndexStats, KnowledgeSearchHit, McpProbeResult, WorkspaceFileNode};
use image::GenericImageView;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotasTabFilter {
    Available,
    Paid,
    Unreachable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Chats,
    Files,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceFocus {
    Chat,
    Stage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelsSubTab {
    Providers,
    Vault,
    Hub,
    Quotas,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentSubTab {
    Autonomy,
    Memory,
    Skills,
    Rules,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionsSubTab {
    Plugins,
    Mcp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutomationsSubTab {
    Inbox,
    Schedules,
    Playbooks,
}

#[derive(Debug, Clone)]
pub struct AutomationPlaybook {
    pub id: String,
    pub title: String,
    pub category: String,
    pub description: String,
    pub prompt: String,
    pub mode: AgentMode,
    pub is_builtin: bool,
}

fn default_automation_playbooks() -> Vec<AutomationPlaybook> {
    vec![
        AutomationPlaybook {
            id: "uni_lecture_digest".into(),
            title: "Uni Lecture & PDF Study Digest".into(),
            category: "Uni Helper".into(),
            description: "Scans markdown notes and PDFs in the active project and creates a structured study summary.".into(),
            prompt: "Inspect the markdown files and PDFs in this workspace, then generate a structured study digest highlighting definitions, formulas, and key exam takeaways.".into(),
            mode: AgentMode::Agent,
            is_builtin: true,
        },
        AutomationPlaybook {
            id: "uni_exam_quiz".into(),
            title: "Exam Quiz & Flashcard Generator".into(),
            category: "Uni Helper".into(),
            description: "Builds spaced-repetition Q&A flashcards and sample exam problems from course materials.".into(),
            prompt: "Review the active project's notes and lecture PDFs, then generate 10 exam-style practice questions with concise worked solutions and Anki-ready flashcards.".into(),
            mode: AgentMode::Agent,
            is_builtin: true,
        },
        AutomationPlaybook {
            id: "workspace_md_arch".into(),
            title: "Workspace Markdown & Architecture Map".into(),
            category: "Documentation".into(),
            description: "Maps modules, key folders, and existing documentation into a crisp overview.".into(),
            prompt: "Explore the active project's directory structure, markdown docs, and core files, and produce an accurate module architecture map citing only verified paths and symbols.".into(),
            mode: AgentMode::Agent,
            is_builtin: true,
        },
        AutomationPlaybook {
            id: "codebase_audit".into(),
            title: "Codebase Warning, Test & Bug Audit".into(),
            category: "Engineering".into(),
            description: "Runs project verification, inspects warnings or failing tests, and prioritizes concrete fixes.".into(),
            prompt: "Run workspace verification/tests, inspect any warnings, errors, or edge-case risks in changed files, and summarize actionable fixes with exact file references.".into(),
            mode: AgentMode::Agent,
            is_builtin: true,
        },
        AutomationPlaybook {
            id: "daily_study_plan".into(),
            title: "Daily Study & Sprint Plan".into(),
            category: "Planning".into(),
            description: "Creates an actionable milestone plan tailored to deadlines and files in the active workspace.".into(),
            prompt: "Review the current workspace files and draft a prioritized, step-by-step Plan Artifact for today's study or coding sprint.".into(),
            mode: AgentMode::Plan,
            is_builtin: true,
        },
        AutomationPlaybook {
            id: "deep_concept_breakdown".into(),
            title: "Deep Concept & Formula Breakdown".into(),
            category: "Uni Helper".into(),
            description: "Explains complex theorems, proofs, and worked examples step by step.".into(),
            prompt: "Identify the core theoretical concepts and formulas in the current project materials and explain each intuitively with worked examples and common pitfalls.".into(),
            mode: AgentMode::Auto,
            is_builtin: true,
        },
    ]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageTab {
    Editor,
    Artifacts,
    Diffs,
    Graph,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkdownViewMode {
    Source,
    SplitLive,
    Reading,
}

#[derive(Debug, Clone, Copy)]
pub struct GraphNodePhysics {
    pub pos: egui::Vec2,
    pub vel: egui::Vec2,
}

#[derive(Debug, Clone)]
pub struct GraphViewState {
    /// 0 = Full Vault, 1 = Local 1-hop, 2 = Local 2-hop
    pub scope_hops: u8,
    pub selected_folder: Option<String>,
    pub hide_orphans: bool,
    pub filter_query: String,
    pub selected_tag: Option<String>,
    pub zoom: f32,
    pub pan: egui::Vec2,
    pub nodes: HashMap<String, GraphNodePhysics>,
    pub dragging_node: Option<String>,
    pub settled_steps: u32,
    pub last_vault_sig: usize,
}

impl Default for GraphViewState {
    fn default() -> Self {
        Self {
            scope_hops: 0,
            selected_folder: None,
            hide_orphans: false,
            filter_query: String::new(),
            selected_tag: None,
            zoom: 1.0,
            pan: egui::Vec2::ZERO,
            nodes: HashMap::new(),
            dragging_node: None,
            settled_steps: 0,
            last_vault_sig: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffsViewMode {
    Checkpoints,
    GitHead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsTab {
    General,
    ModelsForge,
    AgentMemory,
    Extensions,
    Automations,
    PrivacySecurity,
}

impl SettingsTab {
    pub fn title(self) -> &'static str {
        match self {
            Self::General => "General & Appearance",
            Self::ModelsForge => "Models & Local Forge",
            Self::AgentMemory => "Agent, Rules & Skills",
            Self::Extensions => "Extensions (Plugins & MCP)",
            Self::Automations => "Automations & Playbooks",
            Self::PrivacySecurity => "Privacy & Security",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::General => "Theme colorways, accent glow, readability, and message metrics.",
            Self::ModelsForge => "API keys, local GGUF vault, GPU engine, Hugging Face downloads, and quotas.",
            Self::AgentMemory => "Tool approvals, Posture 2 runtimes, orchestrator, workspace rules, skills, and RAG.",
            Self::Extensions => "Curated plugins, MCP servers, project dependencies, and Antigravity sync.",
            Self::Automations => "Standing workspace routines, workflow playbooks, and scheduled tasks.",
            Self::PrivacySecurity => "Strict Local / Hybrid network posture, encrypted credential vault, workspace trust, and audit log.",
        }
    }
}

#[derive(Debug, Clone)]
pub struct EditorTab {
    pub rel_path: String,
    pub abs_path: PathBuf,
    pub kind: String, // "text" | "image" | "pdf" | "binary"
    pub content: String,
    pub saved_content: String,
    pub md_mode: MarkdownViewMode,
    pub bytes: Vec<u8>,
    pub size_bytes: u64,
}

impl EditorTab {
    pub fn from_payload(p: OpenedFilePayload) -> Self {
        let lower = p.rel_path.to_ascii_lowercase();
        let is_md = lower.ends_with(".md") || lower.ends_with(".markdown");
        let md_mode = if p.kind != "text" {
            MarkdownViewMode::Reading
        } else if is_md {
            MarkdownViewMode::SplitLive
        } else {
            MarkdownViewMode::Source
        };
        Self {
            rel_path: p.rel_path,
            abs_path: p.abs_path,
            kind: p.kind,
            content: p.content.clone(),
            saved_content: p.content,
            md_mode,
            bytes: p.bytes,
            size_bytes: p.size_bytes,
        }
    }

    pub fn is_dirty(&self) -> bool {
        self.kind == "text" && self.content != self.saved_content
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnErrorKind {
    StrictLocalBlocked,
    MissingApiKey(String),
    ContextOverflow,
    LocalOomOrCrash,
    RateLimitedOrQuota,
    LocalEngineMissing,
    Generic,
}

#[derive(Debug, Clone)]
pub struct StructuredTurnError {
    pub kind: TurnErrorKind,
    pub title: String,
    pub guidance: String,
    pub raw_detail: String,
    pub show_raw: bool,
}

pub fn classify_turn_error(raw: &str) -> StructuredTurnError {
    let low = raw.to_ascii_lowercase();
    let (kind, title, guidance) = if low.contains("strict local mode blocked")
        || low.contains("strict local")
            && (low.contains("blocked") || low.contains("external"))
    {
        (
            TurnErrorKind::StrictLocalBlocked,
            "Blocked by Strict Local Mode".to_string(),
            "Outbound requests are disabled while Strict Local Mode is active. Switch to Hybrid Mode to call cloud models, or pick a local GGUF/Ollama model.".to_string(),
        )
    } else if low.contains("api key")
        || low.contains("no configured key")
        || low.contains("not configured")
        || (low.contains("401") && (low.contains("unauthorized") || low.contains("invalid")))
        || low.contains("invalid x-api-key")
    {
        let provider = if low.contains("anthropic") || low.contains("claude") {
            "Anthropic"
        } else if low.contains("openrouter") {
            "OpenRouter"
        } else if low.contains("gemini") || low.contains("google") {
            "Google Gemini"
        } else {
            "Provider"
        };
        (
            TurnErrorKind::MissingApiKey(provider.to_string()),
            format!("{provider} API Key Required"),
            format!("Add or verify your {provider} credential in Models -> Providers before sending requests to this model."),
        )
    } else if low.contains("exceeds the available context size")
        || low.contains("context_length_exceeded")
        || low.contains("maximum context length")
        || low.contains("too many tokens")
        || low.contains("prompt is too long")
    {
        (
            TurnErrorKind::ContextOverflow,
            "Context Window Full".to_string(),
            "This conversation exceeded the model's context limit. Compact older messages with /compact or increase the local context size.".to_string(),
        )
    } else if low.contains("llama-server")
        && (low.contains("not installed") || low.contains("missing") || low.contains("not found"))
        || low.contains("local engine is not installed")
    {
        (
            TurnErrorKind::LocalEngineMissing,
            "Local Inference Engine Missing".to_string(),
            "Install llama-server or start Ollama on 127.0.0.1:11434 from Models -> Vault before running local GGUF models.".to_string(),
        )
    } else if low.contains("out of memory")
        || low.contains("cuda") && (low.contains("oom") || low.contains("alloc") || low.contains("memory"))
        || low.contains("ggml_assert")
        || low.contains("llama") && (low.contains("crashed") || low.contains("exited") || low.contains("reset"))
        || low.contains("connection reset")
    {
        (
            TurnErrorKind::LocalOomOrCrash,
            "Local Model Engine Stopped / Out of VRAM".to_string(),
            "Quench unused VRAM, drop the local context length to 8k/16k, or pick a smaller quant in Models -> Vault.".to_string(),
        )
    } else if low.contains("429")
        || low.contains("rate limit")
        || low.contains("quota")
        || low.contains("resource_exhausted")
        || low.contains("insufficient") && low.contains("credit")
    {
        (
            TurnErrorKind::RateLimitedOrQuota,
            "Provider Quota or Rate Limit Reached".to_string(),
            "Wait briefly before retrying, configure a Fallback Chain, or inspect your provider limits in Models -> Quotas.".to_string(),
        )
    } else {
        (
            TurnErrorKind::Generic,
            "Model Turn Failed".to_string(),
            "The model could not complete this turn. Inspect the technical details below or retry.".to_string(),
        )
    };

    StructuredTurnError {
        kind,
        title,
        guidance,
        raw_detail: raw.trim().to_string(),
        show_raw: false,
    }
}

#[derive(Debug, Clone)]
pub enum PromptModal {
    None,
    NewFile {
        parent_rel: String,
        name: String,
    },
    NewFolder {
        parent_rel: String,
        name: String,
    },
    RenameEntry {
        old_rel: String,
        new_name: String,
    },
    DeleteEntry {
        rel_path: String,
        is_dir: bool,
    },
    RenameSession {
        session_id: String,
        title: String,
    },
    NewArtifact {
        title: String,
        kind: String,
        content: String,
    },
    EditPlan {
        markdown: String,
    },
    RequestPlanChanges {
        feedback: String,
    },
    LightboxImage {
        title: String,
        cache_key: String,
    },
    CreateMissingNote {
        raw_target: String,
        candidate_rel_path: String,
    },
    ConfirmRevertFiles {
        session_id: String,
        user_msg_idx: usize,
        affected_files: Vec<(String, bool)>,
    },
    ConfirmCloseDirtyTab {
        tab_idx: usize,
        rel_path: String,
    },
}

/// Groups direct and OpenRouter-proxied model IDs under a canonical lab vendor key + display label.
pub fn classify_model_vendor(id: &str, provider: ProviderKind) -> (&'static str, &'static str) {
    let lower = id.to_ascii_lowercase();
    if matches!(provider, ProviderKind::LocalLlama | ProviderKind::LocalOllama)
        || lower.starts_with("local::")
    {
        return ("local", "Local");
    }
    if provider == ProviderKind::Anthropic
        || lower.starts_with("anthropic/")
        || lower.contains("claude")
    {
        return ("anthropic", "Anthropic");
    }
    if lower.starts_with("openai/")
        || lower.starts_with("gpt-")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.starts_with("chatgpt-")
    {
        return ("openai", "OpenAI");
    }
    if provider == ProviderKind::GoogleGemini
        || lower.starts_with("google/")
        || lower.starts_with("gemini-")
        || lower.starts_with("gemma-")
    {
        return ("google", "Google");
    }
    if lower.starts_with("deepseek/") || lower.contains("deepseek") {
        return ("deepseek", "DeepSeek");
    }
    if lower.starts_with("x-ai/") || lower.contains("grok") {
        return ("xai", "xAI");
    }
    if lower.starts_with("meta-llama/") || lower.contains("llama") {
        return ("meta", "Meta");
    }
    if lower.starts_with("qwen/") || lower.contains("qwen") || lower.contains("qwq") {
        return ("qwen", "Qwen");
    }
    if lower.starts_with("mistralai/")
        || lower.contains("mistral")
        || lower.contains("codestral")
        || lower.contains("pixtral")
    {
        return ("mistral", "Mistral");
    }
    ("other", "Other")
}

#[derive(Debug, Clone)]
pub struct SelectableModel {
    pub id: String,
    pub display_name: String,
    pub canonical_name: String,
    pub badge: String,
    pub provider_label: String,
    pub category: String, // "local" | "google" | "cloud"
    pub vendor: String,   // "local" | "anthropic" | "openai" | "google" | "deepseek" | "xai" | "meta" | "qwen" | "mistral" | "other"
    pub is_free: bool,
    pub context_window: u64,
    pub reachable: bool,
    pub requires_payment: bool,
    pub is_local: bool,
    pub quota_pct: Option<f64>,
    pub quota_badge: String,
    pub quota_tooltip: String,
}

#[derive(Debug, Clone, Default)]
pub struct SessionDraft {
    pub prompt_text: String,
    pub attached_files: Vec<String>,
    pub attached_media: Vec<harness_store::MediaAttachment>,
}

pub fn next_favorite_model(favorites: &[String], current: &str) -> Option<String> {
    if favorites.is_empty() {
        return None;
    }
    let idx = favorites
        .iter()
        .position(|m| m.eq_ignore_ascii_case(current));
    let next_idx = match idx {
        Some(i) => (i + 1) % favorites.len(),
        None => 0,
    };
    Some(favorites[next_idx].clone())
}

pub struct GuiState {
    pub snap: Option<Arc<UiSnapshot>>,

    // Layout toggles & resizable widths
    pub show_sidebar: bool,
    pub sidebar_tab: SidebarTab,
    pub show_workbench: bool,
    pub workspace_focus: WorkspaceFocus,
    pub dock_chat_when_stage_focused: bool,
    pub sidebar_width: f32,
    pub stage_width: f32,
    pub show_terminal: bool,
    pub terminal_height: f32,

    // Active views & unified settings sub-tabs
    pub stage_tab: StageTab,
    pub settings_tab: SettingsTab,
    pub models_sub_tab: ModelsSubTab,
    pub agent_sub_tab: AgentSubTab,
    pub extensions_sub_tab: ExtensionsSubTab,
    pub show_settings_modal: bool,
    pub settings_in_hub: bool,
    pub settings_search: String,
    pub show_cmd_palette: bool,
    pub show_status_popover: bool,
    pub show_downloads_popover: bool,
    pub composer_focused: bool,
    pub last_ctrl_down_at: Option<Instant>,
    pub ctrl_v_latch: bool,
    pub dragging_explorer_item: Option<(String, bool)>,

    // Session navigation history
    pub session_history: Vec<String>,
    pub nav_idx: isize,

    // Sidebar / Projects / Explorer state
    pub expanded_projects: HashSet<String>,
    pub expanded_project_all: HashSet<String>,
    pub did_init_projects: bool,
    pub show_session_filter: bool,
    pub session_filter: String,
    pub explorer_filter: String,
    pub explorer_expanded: HashSet<String>,

    // Chat composer state
    pub prompt_text: String,
    pub attached_files: Vec<String>,
    pub attached_media: Vec<harness_store::MediaAttachment>,
    pub selected_question_opts: HashSet<String>,
    pub question_custom_text: String,
    pub model_search: String,
    pub model_cat: String, // "all" | "local" | "anthropic" | "openai" | "google" | "deepseek" | "xai" | "meta" | "qwen" | "mistral" | "other"
    pub model_free_only: bool,
    pub model_sort: String, // "featured" | "name" | "context"
    pub hub_model_search: String,
    pub show_model_popover: bool,
    pub show_token_monitor: bool,
    pub detached_stage: bool,
    pub detached_settings: bool,
    pub detached_monitor: bool,
    pub attach_ws_filter: String,
    pub is_generating: bool,
    pub turn_started_at: Option<Instant>,
    pub chat_auto_follow: bool,
    pub chat_scroll_to_bottom_frames: u8,
    pub session_drafts: HashMap<String, SessionDraft>,
    pub last_draft_session_id: Option<String>,
    pub prompt_history_idx: Option<usize>,
    pub prompt_history_stashed: String,
    pub model_picker_idx: usize,
    pub mode_picker_idx: usize,
    pub show_chat_find: bool,
    pub chat_find_query: String,
    pub chat_find_match_idx: usize,
    pub chat_find_focus_req: bool,
    pub chat_find_scroll_to_msg: Option<String>,
    pub dismissed_handoff_sessions: HashSet<String>,
    pub spend_warn_draft: String,
    pub hard_budget_draft: String,
    pub token_budget_draft: String,
    pub show_archived_sessions: bool,
    pub layout_prefs_hydrated: bool,
    pub layout_save_dirty_since: Option<Instant>,
    pub last_saved_layout_sig: (f32, f32, f32, bool, bool),

    // Editor, Terminal & Knowledge Vault
    pub editor_tabs: Vec<EditorTab>,
    pub active_tab_path: Option<String>,
    pub pending_editor_jump_line: Option<(String, usize)>,
    pub editor_line_numbers: bool,
    pub editor_word_wrap: bool,
    pub editor_selection_chars: Option<(usize, usize)>,
    pub editor_jump_highlight: Option<(String, usize, Instant)>,
    pub editor_find_open: bool,
    pub editor_find_query: String,
    pub editor_replace_query: String,
    pub show_md_inspector: bool,
    pub graph_state: GraphViewState,
    pub terminal_cmd: String,
    pub terminal_output: String,
    pub terminal_cwd: String,
    pub terminal_workspace_root: String,

    // Inspector & Diffs
    pub editing_artifact_id: Option<String>,
    pub artifact_edit_buf: String,
    pub diffs_view_mode: DiffsViewMode,
    pub git_diff_entries: Vec<GitDiffEntry>,
    pub git_diff_filter: Option<String>,
    pub git_diff_loaded_for_ws: String,
    pub git_diff_loading: bool,

    // Forge drafts
    pub vault_dir_draft: String,
    pub ctx_size_draft: String,
    pub ngl_draft: String,
    pub idle_mins_draft: String,
    pub hf_query: String,
    pub hf_results: Vec<HfModelSummary>,
    pub hf_repo_details: Option<HfRepoDetails>,
    pub key_gemini: String,
    pub key_anthropic: String,
    pub key_openrouter: String,
    pub key_oai_url: String,
    pub key_oai_key: String,
    pub key_hf: String,
    pub key_brave: String,
    pub verify_statuses: Vec<ProviderVerifyStatus>,
    pub quotas_filter: QuotasTabFilter,
    pub quotas_search: String,
    pub quotas_vendor_filter: String,
    pub alias_target_model_id: String,
    pub alias_name_draft: String,
    pub fallback_chain_add_draft: String,
    pub runtime_preset_draft: String,
    pub runtime_label_draft: String,
    pub runtime_exec_draft: String,
    pub custom_model_id: String,
    pub custom_model_name: String,

    // Plugins & Deps
    pub plugin_cat_filter: String, // "all" | "mcp" | "skill_pack" | "toolchain"
    pub dep_mgr_filter: Option<String>,
    pub last_dep_workspace: String,
    pub dep_search: String,
    pub custom_dep_input: String,
    pub agy_export_json: Option<String>,
    pub mcp_probes: HashMap<String, McpProbeResult>,

    // Customizations & Rules
    pub rules_draft: String,
    pub rules_dirty: bool,
    pub user_memory_draft: String,
    pub user_memory_dirty: bool,
    pub ws_memory_draft: String,
    pub ws_memory_dirty: bool,
    pub memory_synced_ws: String,
    pub editing_memory_proposal_id: Option<String>,
    pub editing_memory_proposal_draft: String,
    pub unlinked_mentions_key: (String, usize),
    pub unlinked_mentions_cached: Vec<harness_tools::vault::UnlinkedMention>,
    pub custom_sys_draft: String,
    pub kb_stats: Option<IndexStats>,
    pub kb_query: String,
    pub kb_hits: Vec<KnowledgeSearchHit>,
    pub show_new_skill_form: bool,
    pub skill_slug: String,
    pub skill_name: String,
    pub skill_desc: String,
    pub skill_prompt: String,
    pub skill_mode: AgentMode,
    pub mcp_name: String,
    pub mcp_transport: String,
    pub mcp_target: String,

    // Automations & Scheduler
    pub automations: Vec<AutomationPlaybook>,
    pub auto_index_on_workspace_switch: bool,
    pub automations_sub_tab: AutomationsSubTab,
    pub show_new_schedule_form: bool,
    pub sched_title_draft: String,
    pub sched_cron_draft: String,
    pub sched_mode_draft: harness_core::JobMode,
    pub sched_delivery_draft: harness_core::DeliveryTarget,
    pub sched_payload_draft: String,
    pub sched_catch_up_draft: bool,
    pub sched_max_retries_draft: u8,
    pub sched_builder_freq: u8,
    pub sched_builder_hour: u8,
    pub sched_builder_minute: u8,
    pub sched_builder_interval_min: u8,
    pub sched_builder_weekday: u8,
    pub selected_automation_run_id: Option<String>,
    pub editing_model_preset_id: Option<String>,
    pub preset_ctx_draft: u32,
    pub preset_ngl_draft: i32,
    pub preset_kv_draft: String,
    pub preset_temp_draft: f32,
    pub show_new_automation_form: bool,
    pub auto_title_draft: String,
    pub auto_category_draft: String,
    pub auto_desc_draft: String,
    pub auto_prompt_draft: String,
    pub auto_mode_draft: AgentMode,
    pub last_automation_run: Option<(String, String)>,

    // Command palette & Modals
    pub cmd_query: String,
    pub cmd_selected_idx: usize,
    pub autocomplete_idx: usize,
    pub prompt_modal: PromptModal,
    pub show_shortcuts_modal: bool,
    pub show_onboarding_wizard: bool,
    pub onboarding_step: u8,
    pub onboarding_dismissed_session: bool,
    pub focus_settings_search_next: bool,

    // Toasts, Errors & Image Texture Cache
    pub toast: Option<(String, bool, Instant)>,
    pub last_turn_error: Option<StructuredTurnError>,
    pub textures: HashMap<String, egui::TextureHandle>,
}

impl Default for GuiState {
    fn default() -> Self {
        Self::new()
    }
}

impl GuiState {
    pub fn new() -> Self {
        Self {
            snap: None,
            show_sidebar: false,
            sidebar_tab: SidebarTab::Chats,
            show_workbench: false,
            workspace_focus: WorkspaceFocus::Chat,
            dock_chat_when_stage_focused: true,
            sidebar_width: 248.0,
            stage_width: 420.0,
            show_terminal: false,
            terminal_height: 190.0,
            stage_tab: StageTab::Artifacts,
            settings_tab: SettingsTab::General,
            models_sub_tab: ModelsSubTab::Providers,
            agent_sub_tab: AgentSubTab::Autonomy,
            extensions_sub_tab: ExtensionsSubTab::Plugins,
            show_settings_modal: false,
            settings_in_hub: true,
            settings_search: String::new(),
            show_cmd_palette: false,
            show_status_popover: false,
            show_downloads_popover: false,
            composer_focused: false,
            last_ctrl_down_at: None,
            ctrl_v_latch: false,
            dragging_explorer_item: None,
            session_history: Vec::new(),
            nav_idx: -1,
            expanded_projects: HashSet::new(),
            expanded_project_all: HashSet::new(),
            did_init_projects: false,
            show_session_filter: false,
            session_filter: String::new(),
            explorer_filter: String::new(),
            explorer_expanded: HashSet::new(),
            prompt_text: String::new(),
            attached_files: Vec::new(),
            attached_media: Vec::new(),
            selected_question_opts: HashSet::new(),
            question_custom_text: String::new(),
            model_search: String::new(),
            model_cat: "all".into(),
            model_free_only: false,
            model_sort: "featured".into(),
            hub_model_search: String::new(),
            show_model_popover: false,
            show_token_monitor: false,
            detached_stage: false,
            detached_settings: false,
            detached_monitor: false,
            attach_ws_filter: String::new(),
            is_generating: false,
            turn_started_at: None,
            chat_auto_follow: true,
            chat_scroll_to_bottom_frames: 0,
            session_drafts: HashMap::new(),
            last_draft_session_id: None,
            prompt_history_idx: None,
            prompt_history_stashed: String::new(),
            model_picker_idx: 0,
            mode_picker_idx: 0,
            show_chat_find: false,
            chat_find_query: String::new(),
            chat_find_match_idx: 0,
            chat_find_focus_req: false,
            chat_find_scroll_to_msg: None,
            dismissed_handoff_sessions: HashSet::new(),
            spend_warn_draft: String::new(),
            hard_budget_draft: String::new(),
            token_budget_draft: String::new(),
            show_archived_sessions: false,
            layout_prefs_hydrated: false,
            layout_save_dirty_since: None,
            last_saved_layout_sig: (248.0, 420.0, 190.0, true, true),
            editor_tabs: Vec::new(),
            active_tab_path: None,
            pending_editor_jump_line: None,
            editor_line_numbers: true,
            editor_word_wrap: true,
            editor_selection_chars: None,
            editor_jump_highlight: None,
            editor_find_open: false,
            editor_find_query: String::new(),
            editor_replace_query: String::new(),
            show_md_inspector: true,
            graph_state: GraphViewState::default(),
            terminal_cmd: String::new(),
            terminal_output: "Ready. Run any command inside your active workspace.".into(),
            terminal_cwd: String::new(),
            terminal_workspace_root: String::new(),
            editing_artifact_id: None,
            artifact_edit_buf: String::new(),
            diffs_view_mode: DiffsViewMode::Checkpoints,
            git_diff_entries: Vec::new(),
            git_diff_filter: None,
            git_diff_loaded_for_ws: String::new(),
            git_diff_loading: false,
            vault_dir_draft: String::new(),
            ctx_size_draft: "16384".into(),
            ngl_draft: "99".into(),
            idle_mins_draft: "15".into(),
            hf_query: String::new(),
            hf_results: Vec::new(),
            hf_repo_details: None,
            key_gemini: String::new(),
            key_anthropic: String::new(),
            key_openrouter: String::new(),
            key_oai_url: String::new(),
            key_oai_key: String::new(),
            key_hf: String::new(),
            key_brave: String::new(),
            verify_statuses: Vec::new(),
            quotas_filter: QuotasTabFilter::Available,
            quotas_search: String::new(),
            quotas_vendor_filter: "all".into(),
            alias_target_model_id: String::new(),
            alias_name_draft: String::new(),
            fallback_chain_add_draft: String::new(),
            runtime_preset_draft: "racket".into(),
            runtime_label_draft: "Racket".into(),
            runtime_exec_draft: "racket".into(),
            custom_model_id: String::new(),
            custom_model_name: String::new(),
            plugin_cat_filter: "all".into(),
            dep_mgr_filter: None,
            last_dep_workspace: String::new(),
            dep_search: String::new(),
            custom_dep_input: String::new(),
            agy_export_json: None,
            mcp_probes: HashMap::new(),
            rules_draft: String::new(),
            rules_dirty: false,
            user_memory_draft: String::new(),
            user_memory_dirty: false,
            ws_memory_draft: String::new(),
            ws_memory_dirty: false,
            memory_synced_ws: String::new(),
            editing_memory_proposal_id: None,
            editing_memory_proposal_draft: String::new(),
            unlinked_mentions_key: (String::new(), 0),
            unlinked_mentions_cached: Vec::new(),
            custom_sys_draft: String::new(),
            kb_stats: None,
            kb_query: String::new(),
            kb_hits: Vec::new(),
            show_new_skill_form: false,
            skill_slug: String::new(),
            skill_name: String::new(),
            skill_desc: String::new(),
            skill_prompt: String::new(),
            skill_mode: AgentMode::Auto,
            mcp_name: String::new(),
            mcp_transport: "stdio".into(),
            mcp_target: String::new(),
            automations: default_automation_playbooks(),
            auto_index_on_workspace_switch: true,
            automations_sub_tab: AutomationsSubTab::Schedules,
            show_new_schedule_form: false,
            sched_title_draft: String::new(),
            sched_cron_draft: "0 9 * * *".into(),
            sched_mode_draft: harness_core::JobMode::AgentReadOnly,
            sched_delivery_draft: harness_core::DeliveryTarget::InboxOnly,
            sched_payload_draft: String::new(),
            sched_catch_up_draft: true,
            sched_max_retries_draft: 1,
            sched_builder_freq: 2,
            sched_builder_hour: 9,
            sched_builder_minute: 0,
            sched_builder_interval_min: 15,
            sched_builder_weekday: 1,
            selected_automation_run_id: None,
            editing_model_preset_id: None,
            preset_ctx_draft: 32768,
            preset_ngl_draft: 99,
            preset_kv_draft: "q8_0".into(),
            preset_temp_draft: 0.2,
            show_new_automation_form: false,
            auto_title_draft: String::new(),
            auto_category_draft: "Uni Helper".into(),
            auto_desc_draft: String::new(),
            auto_prompt_draft: String::new(),
            auto_mode_draft: AgentMode::Agent,
            last_automation_run: None,
            cmd_query: String::new(),
            cmd_selected_idx: 0,
            autocomplete_idx: 0,
            prompt_modal: PromptModal::None,
            show_shortcuts_modal: false,
            show_onboarding_wizard: false,
            onboarding_step: 0,
            onboarding_dismissed_session: false,
            focus_settings_search_next: false,
            toast: None,
            last_turn_error: None,
            textures: HashMap::new(),
        }
    }

    pub fn set_toast(&mut self, msg: impl Into<String>, is_error: bool) {
        self.toast = Some((msg.into(), is_error, Instant::now()));
    }

    pub fn close_transient_popovers(&mut self) {
        self.show_model_popover = false;
        self.show_token_monitor = false;
        self.show_status_popover = false;
        self.show_downloads_popover = false;
    }

    pub fn is_busy(&self) -> bool {
        self.is_generating
            || self
                .snap
                .as_ref()
                .map(|s| s.live_activity.active)
                .unwrap_or(false)
    }

    pub fn sync_turn_timer(&mut self) {
        if self.is_busy() {
            if self.turn_started_at.is_none() {
                self.turn_started_at = Some(Instant::now());
            }
        } else {
            self.turn_started_at = None;
        }
    }

    pub fn format_elapsed_since_turn_start(&self) -> Option<String> {
        let secs = self.turn_started_at?.elapsed().as_secs();
        if secs < 60 {
            Some(format!("{secs}s"))
        } else {
            Some(format!("{}m {:02}s", secs / 60, secs % 60))
        }
    }

    pub fn approve_active_plan_optimistically(&mut self, session_id: &str) {
        if let Some(ref mut snap_arc) = self.snap {
            let snap_mut = Arc::make_mut(snap_arc);
            if let Some(ref mut sess_mut) = snap_mut.active_session {
                if sess_mut.id == session_id {
                    if let Some(ref mut ap) = sess_mut.active_plan {
                        ap.status = PlanStatus::Approved;
                    }
                    for msg in &mut sess_mut.messages {
                        if let Some(ref mut pa) = msg.plan_artifact {
                            if pa.status == PlanStatus::AwaitingReview {
                                pa.status = PlanStatus::Approved;
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn return_to_workspace(&mut self) {
        self.show_settings_modal = false;
        self.detached_settings = false;
        self.close_transient_popovers();
    }

    pub fn detach_stage(&mut self) {
        self.detached_stage = true;
        self.show_workbench = true;
        self.workspace_focus = WorkspaceFocus::Chat;
    }

    pub fn dock_stage(&mut self) {
        self.detached_stage = false;
        self.show_workbench = true;
    }

    pub fn detach_settings(&mut self) {
        self.show_settings_modal = true;
        self.detached_settings = true;
    }

    pub fn dock_settings(&mut self) {
        self.detached_settings = false;
        self.show_settings_modal = true;
    }

    pub fn detach_monitor(&mut self) {
        self.detached_monitor = true;
        self.show_token_monitor = false;
    }

    pub fn dock_monitor(&mut self) {
        self.detached_monitor = false;
    }

    pub fn record_session_nav(&mut self, sid: String) {
        if sid.is_empty() {
            return;
        }
        let already = self
            .session_history
            .get(self.nav_idx.max(0) as usize)
            .map(|prev| prev == &sid)
            .unwrap_or(false);
        if !already {
            let cut = (self.nav_idx + 1).max(0) as usize;
            self.session_history.truncate(cut);
            self.session_history.push(sid);
            if self.session_history.len() > 30 {
                self.session_history.remove(0);
            }
            self.nav_idx = self.session_history.len() as isize - 1;
        }
    }

    pub fn open_stage_tab(&mut self, tab: StageTab) {
        self.show_settings_modal = false;
        self.close_transient_popovers();
        self.stage_tab = tab;
        self.show_workbench = true;
    }

    pub fn navigate_to_wikilink(&mut self, backend: &Arc<BackendHandle>, raw_target: &str) {
        let trimmed = raw_target.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(snap) = self.snap.as_ref() {
            if let Some(note) = snap.vault.find_note(trimmed) {
                backend.load_workspace_file(note.rel_path.clone());
                return;
            }
            let candidate_rel_path = snap.vault.suggest_note_rel_path(trimmed);
            self.prompt_modal = PromptModal::CreateMissingNote {
                raw_target: trimmed.to_string(),
                candidate_rel_path,
            };
        } else {
            let mut candidate = trimmed.replace('\\', "/");
            if !candidate.to_ascii_lowercase().ends_with(".md") {
                candidate.push_str(".md");
            }
            self.prompt_modal = PromptModal::CreateMissingNote {
                raw_target: trimmed.to_string(),
                candidate_rel_path: candidate,
            };
        }
    }

    pub fn close_workbench(&mut self) {
        self.show_workbench = false;
        self.workspace_focus = WorkspaceFocus::Chat;
    }

    pub fn toggle_workbench(&mut self) {
        if self.show_workbench {
            self.close_workbench();
        } else {
            self.show_settings_modal = false;
            self.show_workbench = true;
        }
    }

    pub fn toggle_workspace_focus(&mut self) {
        self.show_settings_modal = false;
        self.close_transient_popovers();
        match self.workspace_focus {
            WorkspaceFocus::Chat => {
                self.show_workbench = true;
                self.workspace_focus = WorkspaceFocus::Stage;
            }
            WorkspaceFocus::Stage => {
                self.workspace_focus = WorkspaceFocus::Chat;
            }
        }
    }

    pub fn open_files_sidebar(&mut self) {
        self.show_settings_modal = false;
        self.show_sidebar = true;
        self.sidebar_tab = SidebarTab::Files;
    }

    pub fn toggle_files_sidebar(&mut self) {
        self.show_settings_modal = false;
        if self.show_sidebar && self.sidebar_tab == SidebarTab::Files {
            self.sidebar_tab = SidebarTab::Chats;
        } else {
            self.open_files_sidebar();
        }
    }

    pub fn open_settings_hub(&mut self) {
        self.settings_search.clear();
        self.settings_in_hub = true;
        self.show_settings_modal = true;
        self.close_transient_popovers();
    }

    pub fn open_settings(&mut self, tab: SettingsTab) {
        self.settings_search.clear();
        self.settings_tab = tab;
        self.settings_in_hub = false;
        self.show_settings_modal = true;
        self.close_transient_popovers();
    }

    pub fn open_models_settings(&mut self, sub: ModelsSubTab) {
        self.models_sub_tab = sub;
        self.open_settings(SettingsTab::ModelsForge);
    }

    pub fn open_agent_settings(&mut self, sub: AgentSubTab) {
        self.agent_sub_tab = sub;
        self.open_settings(SettingsTab::AgentMemory);
    }

    pub fn open_extensions_settings(&mut self, sub: ExtensionsSubTab) {
        self.extensions_sub_tab = sub;
        self.open_settings(SettingsTab::Extensions);
    }

    pub fn navigate_history(&mut self, delta: isize, backend: &Arc<BackendHandle>) {
        let target = self.nav_idx + delta;
        if target < 0 || (target as usize) >= self.session_history.len() {
            return;
        }
        self.nav_idx = target;
        self.return_to_workspace();
        let sid = self.session_history[target as usize].clone();
        if !sid.is_empty()
            && self
                .snap
                .as_ref()
                .map(|s| s.settings.active_session_id != sid)
                .unwrap_or(false)
        {
            backend.select_session(sid);
        }
    }

    pub fn sync_from_snapshot(&mut self, snap: &UiSnapshot) {
        self.vault_dir_draft = snap.settings.model_vault_dir.clone();
        self.ctx_size_draft = snap.settings.local_ctx_size.to_string();
        self.ngl_draft = snap.settings.local_gpu_layers.to_string();
        self.idle_mins_draft = snap.settings.idle_unload_minutes.to_string();
        if self.key_oai_url.is_empty() {
            self.key_oai_url = snap.settings.api_keys.openai_compat_base_url.clone();
        }
        if !self.rules_dirty {
            self.rules_draft = snap.workspace_rules.clone();
        }
        if !self.user_memory_dirty {
            self.user_memory_draft = snap.memory.user_memory.clone();
        }
        if self.memory_synced_ws != snap.settings.active_workspace_path || !self.ws_memory_dirty {
            self.memory_synced_ws = snap.settings.active_workspace_path.clone();
            self.ws_memory_draft = snap.memory.workspace_memory.clone();
            self.ws_memory_dirty = false;
        }
        if self.custom_sys_draft.is_empty() {
            self.custom_sys_draft = snap.settings.ui.custom_system_prompt.clone();
        }
        if self.dep_mgr_filter.is_none()
            || self.last_dep_workspace != snap.settings.active_workspace_path
        {
            self.last_dep_workspace = snap.settings.active_workspace_path.clone();
            self.dep_mgr_filter = Some(
                snap.project_deps
                    .detected_ecosystems
                    .first()
                    .cloned()
                    .unwrap_or_else(|| "cargo".into()),
            );
        }
        if self.terminal_workspace_root != snap.settings.active_workspace_path {
            self.terminal_workspace_root = snap.settings.active_workspace_path.clone();
            self.terminal_cwd = snap.settings.active_workspace_path.clone();
            self.git_diff_entries.clear();
            self.git_diff_loaded_for_ws.clear();
            self.git_diff_filter = None;
            self.git_diff_loading = false;
        }
        if !self.did_init_projects {
            self.expanded_projects
                .insert(norm_path(&snap.settings.active_workspace_path));
            self.did_init_projects = true;
        }
        if self.session_history.is_empty() && !snap.settings.active_session_id.is_empty() {
            self.record_session_nav(snap.settings.active_session_id.clone());
        }
        self.sync_session_draft(&snap.settings.active_session_id);
        if self.spend_warn_draft.is_empty() {
            if let Some(lim) = snap.settings.session_spend_warn_usd {
                self.spend_warn_draft = format!("{lim:.2}");
            }
        }
        if self.hard_budget_draft.is_empty() {
            if let Some(cap) = snap.settings.hard_budget_cap_usd {
                self.hard_budget_draft = format!("{cap:.2}");
            }
        }
        if self.token_budget_draft.is_empty() {
            if let Some(tok) = snap.settings.session_token_budget {
                self.token_budget_draft = tok.to_string();
            }
        }
    }

    pub fn sync_session_draft(&mut self, active_session_id: &str) {
        let target = active_session_id.trim();
        if target.is_empty() || self.last_draft_session_id.as_deref() == Some(target) {
            return;
        }
        if let Some(prev_id) = self.last_draft_session_id.take() {
            let has_draft = !self.prompt_text.is_empty()
                || !self.attached_files.is_empty()
                || !self.attached_media.is_empty();
            if has_draft {
                self.session_drafts.insert(
                    prev_id,
                    SessionDraft {
                        prompt_text: std::mem::take(&mut self.prompt_text),
                        attached_files: std::mem::take(&mut self.attached_files),
                        attached_media: std::mem::take(&mut self.attached_media),
                    },
                );
            } else {
                self.session_drafts.remove(&prev_id);
                self.prompt_text.clear();
                self.attached_files.clear();
                self.attached_media.clear();
            }
            if let Some(restored) = self.session_drafts.remove(target) {
                self.prompt_text = restored.prompt_text;
                self.attached_files = restored.attached_files;
                self.attached_media = restored.attached_media;
            } else {
                self.prompt_text.clear();
                self.attached_files.clear();
                self.attached_media.clear();
            }
        } else if let Some(restored) = self.session_drafts.remove(target) {
            self.prompt_text = restored.prompt_text;
            self.attached_files = restored.attached_files;
            self.attached_media = restored.attached_media;
        }
        self.prompt_history_idx = None;
        self.prompt_history_stashed.clear();
        self.chat_auto_follow = true;
        self.chat_scroll_to_bottom_frames = 2;
        self.last_draft_session_id = Some(target.to_string());
    }

    pub fn selectable_models(&self, respect_only_reachable: bool) -> Vec<SelectableModel> {
        let Some(snap) = self.snap.as_ref() else {
            return Vec::new();
        };
        let only_reach =
            respect_only_reachable && snap.settings.orchestrator.only_show_reachable_models;
        let mut out = Vec::new();

        for m in &snap.local_models {
            if m.is_embedding {
                continue;
            }
            let resolved_name = snap
                .settings
                .resolve_model_alias(&m.id, &m.name)
                .to_string();
            let vram_short = match m.vram_fit.tier {
                harness_models::FitTier::FitsInVram => "100% GPU".to_string(),
                harness_models::FitTier::PartialOffload => "Hybrid GPU".to_string(),
                harness_models::FitTier::CpuHeavy => "CPU Heavy".to_string(),
            };
            out.push(SelectableModel {
                id: m.id.clone(),
                display_name: resolved_name,
                canonical_name: m.name.clone(),
                badge: m.vram_fit.label.clone(),
                provider_label: "Local".into(),
                category: "local".into(),
                vendor: "local".into(),
                is_free: true,
                context_window: snap.settings.local_ctx_size as u64,
                reachable: true,
                requires_payment: false,
                is_local: true,
                quota_pct: None,
                quota_badge: vram_short,
                quota_tooltip: format!(
                    "{} · {} (est. {} MB)",
                    m.vram_fit.label,
                    fmt_bytes(m.size_bytes),
                    m.vram_fit.estimated_total_mb
                ),
            });
        }

        for m in snap.cloud_catalog.iter() {
            if respect_only_reachable && m.requires_payment {
                continue;
            }
            if only_reach && !m.reachable {
                continue;
            }
            let (vendor_key, vendor_lbl) = classify_model_vendor(&m.id, m.provider);
            let (prov_label, cat) = match m.provider {
                ProviderKind::GoogleGemini => ("Google", "google"),
                ProviderKind::Anthropic => ("Anthropic", "cloud"),
                ProviderKind::OpenRouter => {
                    let lbl = if vendor_key == "other" {
                        "OpenRouter"
                    } else {
                        vendor_lbl
                    };
                    (lbl, if vendor_key == "google" { "google" } else { "cloud" })
                }
                ProviderKind::OpenAiCompat => ("Custom", "cloud"),
                _ => ("Cloud", "cloud"),
            };
            let is_free = m.id.ends_with(":free")
                || m.tier_note.to_ascii_lowercase().contains("free")
                || (m.provider == ProviderKind::GoogleGemini && !m.requires_payment);
            let resolved_name = snap
                .settings
                .resolve_model_alias(&m.id, &m.display_name)
                .to_string();
            let quota_snap = snap.cloud_quotas.iter().find(|q| q.model_id == m.id);
            let quota_pct = quota_snap.map(|q| q.remaining_daily_pct);
            let quota_badge = if m.requires_payment {
                "Paid".to_string()
            } else if !m.reachable {
                "Offline".to_string()
            } else if let Some(pct) = quota_pct {
                format!("{pct:.0}%")
            } else {
                "Ready".to_string()
            };
            let route_note = if m.provider == ProviderKind::OpenRouter {
                " (via OpenRouter)"
            } else {
                ""
            };
            let quota_tooltip = if let Some(q) = quota_snap {
                format!(
                    "ID: {}{}\nDaily quota: {:.0}% remaining\nToday: {} reqs · {} tok · RPM {}/{}",
                    m.id,
                    route_note,
                    q.remaining_daily_pct,
                    q.rpd_used,
                    q.tokens_today,
                    q.rpm_used,
                    q.rpm_limit
                )
            } else {
                format!("ID: {}{}\n{}", m.id, route_note, m.reachability_reason)
            };
            out.push(SelectableModel {
                id: m.id.clone(),
                display_name: resolved_name,
                canonical_name: m.display_name.clone(),
                badge: if m.requires_payment {
                    "Paid".into()
                } else if m.reachable {
                    "Ready".into()
                } else {
                    "Unavailable".into()
                },
                provider_label: prov_label.into(),
                category: cat.into(),
                vendor: vendor_key.into(),
                is_free,
                context_window: m.context_window,
                reachable: m.reachable,
                requires_payment: m.requires_payment,
                is_local: false,
                quota_pct,
                quota_badge,
                quota_tooltip,
            });
        }
        out
    }

    pub fn get_or_load_texture(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        bytes: &[u8],
    ) -> Option<egui::TextureHandle> {
        if let Some(h) = self.textures.get(key) {
            return Some(h.clone());
        }
        let img = image::load_from_memory(bytes).ok()?;
        let (w, h) = img.dimensions();
        let rgba = img.to_rgba8();
        let color_img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
        let handle = ctx.load_texture(key, color_img, egui::TextureOptions::LINEAR);
        self.textures.insert(key.to_string(), handle.clone());
        Some(handle)
    }

    fn push_rgba_image_attachment(
        &mut self,
        w: u32,
        h: u32,
        rgba: Vec<u8>,
        name_override: Option<String>,
    ) -> bool {
        let Some(media) = encode_rgba_png_attachment(w, h, rgba, name_override) else {
            return false;
        };
        let size_bytes = media.size_bytes;
        self.attached_media.push(media);
        self.set_toast(
            format!("Pasted screenshot {}×{} ({}) into chat.", w, h, fmt_bytes(size_bytes)),
            false,
        );
        true
    }

    pub fn attach_clipboard_image(&mut self) -> bool {
        if let Ok(mut cb) = arboard::Clipboard::new() {
            if let Ok(img) = cb.get_image() {
                if self.push_rgba_image_attachment(
                    img.width as u32,
                    img.height as u32,
                    img.bytes.into_owned(),
                    None,
                ) {
                    return true;
                }
            }
            #[cfg(windows)]
            if let Some((w, h, rgba)) = try_read_win32_cf_dib() {
                if self.push_rgba_image_attachment(w, h, rgba, None) {
                    return true;
                }
            }
            if let Ok(files) = cb.get().file_list() {
                if !files.is_empty() {
                    self.attach_external_paths(&files);
                    return true;
                }
            }
        } else {
            #[cfg(windows)]
            if let Some((w, h, rgba)) = try_read_win32_cf_dib() {
                if self.push_rgba_image_attachment(w, h, rgba, None) {
                    return true;
                }
            }
        }
        false
    }

    pub fn attach_dropped_bytes(&mut self, name: String, bytes: &[u8]) {
        let ingested = ingest_dropped_bytes_blocking(name, bytes);
        self.apply_ingested_attachments(ingested);
    }

    pub fn apply_ingested_attachments(&mut self, ingested: IngestedAttachments) -> Option<String> {
        for rel in ingested.attached_files {
            if !self.attached_files.iter().any(|f| f == &rel) {
                self.attached_files.push(rel);
            }
        }
        for media in ingested.media {
            if !self
                .attached_media
                .iter()
                .any(|m| m.name == media.name && m.size_bytes == media.size_bytes)
            {
                self.attached_media.push(media);
            }
        }
        for (msg, is_err) in ingested.toasts {
            self.set_toast(msg, is_err);
        }
        ingested.external_dir_to_open
    }

    pub fn attach_external_paths(&mut self, paths: &[PathBuf]) -> Option<String> {
        let ws_root: Option<PathBuf> = self
            .snap
            .as_ref()
            .map(|s| s.settings.active_workspace_path.trim())
            .filter(|p| !p.is_empty())
            .map(PathBuf::from);
        let ingested = ingest_external_paths_blocking(ws_root.as_deref(), paths);
        self.apply_ingested_attachments(ingested)
    }
}

#[derive(Debug, Clone, Default)]
pub struct IngestedAttachments {
    pub attached_files: Vec<String>,
    pub media: Vec<harness_store::MediaAttachment>,
    pub external_dir_to_open: Option<String>,
    pub toasts: Vec<(String, bool)>,
}

pub fn encode_rgba_png_attachment(
    w: u32,
    h: u32,
    rgba: Vec<u8>,
    name_override: Option<String>,
) -> Option<harness_store::MediaAttachment> {
    use image::ImageEncoder;
    if w == 0 || h == 0 {
        return None;
    }
    let rgba_buf = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(w, h, rgba)?;
    let mut png_bytes = Vec::new();
    let encoder = image::codecs::png::PngEncoder::new(&mut png_bytes);
    if encoder
        .write_image(
            rgba_buf.as_raw(),
            w,
            h,
            image::ExtendedColorType::Rgba8,
        )
        .is_err()
        || png_bytes.is_empty()
    {
        return None;
    }
    let size_bytes = png_bytes.len() as u64;
    let name = name_override.unwrap_or_else(|| {
        format!("screenshot-{}.png", chrono::Local::now().format("%H%M%S"))
    });
    let b64 = encode_base64(&png_bytes);
    Some(harness_store::MediaAttachment {
        id: uuid::Uuid::new_v4().to_string(),
        name,
        mime_type: "image/png".into(),
        data_base64: Some(b64),
        text_content: None,
        size_bytes,
    })
}

pub fn ingest_dropped_bytes_blocking(name: String, bytes: &[u8]) -> IngestedAttachments {
    let mut out = IngestedAttachments::default();
    if bytes.is_empty() {
        return out;
    }
    let size_bytes = bytes.len() as u64;
    let lower_name = name.to_ascii_lowercase();

    if let Ok(fmt) = image::guess_format(bytes) {
        let direct_mime = match fmt {
            image::ImageFormat::Png => Some("image/png"),
            image::ImageFormat::Jpeg => Some("image/jpeg"),
            image::ImageFormat::WebP => Some("image/webp"),
            image::ImageFormat::Gif => Some("image/gif"),
            _ => None,
        };
        if let Some(mime) = direct_mime {
            out.media.push(harness_store::MediaAttachment {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                mime_type: mime.into(),
                data_base64: Some(encode_base64(bytes)),
                text_content: None,
                size_bytes,
            });
            out.toasts
                .push((format!("Attached image {name} for Vision."), false));
            return out;
        }
        if let Ok(dyn_img) = image::load_from_memory(bytes) {
            let rgba = dyn_img.to_rgba8();
            let (w, h) = rgba.dimensions();
            if let Some(media) =
                encode_rgba_png_attachment(w, h, rgba.into_raw(), Some(format!("{name}.png")))
            {
                let sb = media.size_bytes;
                let mname = media.name.clone();
                out.media.push(media);
                out.toasts.push((
                    format!("Attached image {mname} ({}) for Vision.", fmt_bytes(sb)),
                    false,
                ));
                return out;
            }
        }
    }

    if lower_name.ends_with(".pdf") {
        let tmp = std::env::temp_dir()
            .join(format!("cinder_drop_{}.pdf", uuid::Uuid::new_v4().simple()));
        let extracted = if std::fs::write(&tmp, bytes).is_ok() {
            let res = harness_tools::extract_pdf_file_text(&tmp, 20).ok();
            let _ = std::fs::remove_file(&tmp);
            res
        } else {
            None
        };
        let text_content = extracted.unwrap_or_else(|| {
            format!(
                "[PDF file attached: {name} ({}) — text extraction yielded no selectable text]",
                fmt_bytes(size_bytes)
            )
        });
        out.media.push(harness_store::MediaAttachment {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.clone(),
            mime_type: "application/pdf".into(),
            data_base64: None,
            text_content: Some(text_content),
            size_bytes,
        });
        out.toasts.push((format!("Attached PDF {name}."), false));
        return out;
    }

    if let Some(txt) = decode_dropped_text(bytes) {
        let capped: String = txt.chars().take(24_000).collect();
        out.media.push(harness_store::MediaAttachment {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.clone(),
            mime_type: "text/plain".into(),
            data_base64: None,
            text_content: Some(capped),
            size_bytes,
        });
        out.toasts.push((format!("Attached file {name}."), false));
    } else {
        out.media.push(harness_store::MediaAttachment {
            id: uuid::Uuid::new_v4().to_string(),
            name: name.clone(),
            mime_type: "application/octet-stream".into(),
            data_base64: None,
            text_content: Some(format!(
                "[Binary file attached: {name} ({})]",
                fmt_bytes(size_bytes)
            )),
            size_bytes,
        });
        out.toasts
            .push((format!("Attached binary file {name}."), false));
    }
    out
}

pub fn ingest_external_paths_blocking(
    ws_root: Option<&Path>,
    paths: &[PathBuf],
) -> IngestedAttachments {
    let mut out = IngestedAttachments::default();
    for path in paths {
        if path.is_dir() {
            if let Some(root) = ws_root {
                if let Some(rel) = harness_tools::relative_to_workspace(root, path) {
                    if !rel.is_empty() && !out.attached_files.iter().any(|f| f == &rel) {
                        out.attached_files.push(rel.clone());
                        out.toasts
                            .push((format!("Attached folder {rel} to chat."), false));
                    }
                    continue;
                }
            }
            let dir_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("folder");
            out.external_dir_to_open = Some(path.to_string_lossy().to_string());
            out.toasts.push((
                format!("Opening folder {dir_name} as active project..."),
                false,
            ));
            continue;
        }
        if !path.is_file() {
            continue;
        }

        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("attachment")
            .to_string();
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_img_ext = matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "ico" | "jfif"
        );

        if let Some(root) = ws_root {
            if let Some(rel) = harness_tools::relative_to_workspace(root, path) {
                if !rel.is_empty() {
                    if !out.attached_files.iter().any(|f| f == &rel) {
                        out.attached_files.push(rel.clone());
                    }
                    if !is_img_ext {
                        out.toasts
                            .push((format!("Attached workspace file {rel}."), false));
                        continue;
                    }
                }
            }
        }

        let size_bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
        if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif") {
            if let Ok(bytes) = std::fs::read(path) {
                if !out
                    .media
                    .iter()
                    .any(|m| m.name == name && m.size_bytes == size_bytes)
                {
                    let b64 = encode_base64(&bytes);
                    let mime = match ext.as_str() {
                        "png" => "image/png",
                        "webp" => "image/webp",
                        "gif" => "image/gif",
                        _ => "image/jpeg",
                    };
                    out.media.push(harness_store::MediaAttachment {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: name.clone(),
                        mime_type: mime.into(),
                        data_base64: Some(b64),
                        text_content: None,
                        size_bytes,
                    });
                    out.toasts
                        .push((format!("Attached image {name} for Vision."), false));
                }
            }
        } else if ext == "pdf" {
            let text_content = match harness_tools::extract_pdf_file_text(path, 20) {
                Ok(txt) if !txt.trim().is_empty() => txt,
                _ => format!(
                    "[PDF file attached: {name} ({}) — no selectable text extracted]",
                    fmt_bytes(size_bytes)
                ),
            };
            let pdf_b64 = if size_bytes <= 12 * 1024 * 1024 {
                std::fs::read(path).ok().map(|bytes| encode_base64(&bytes))
            } else {
                None
            };
            out.media.push(harness_store::MediaAttachment {
                id: uuid::Uuid::new_v4().to_string(),
                name: name.clone(),
                mime_type: "application/pdf".into(),
                data_base64: pdf_b64,
                text_content: Some(text_content),
                size_bytes,
            });
            out.toasts.push((format!("Attached PDF {name}."), false));
        } else if let Ok(bytes) = std::fs::read(path) {
            if is_img_ext || image::guess_format(&bytes).is_ok() {
                if let Ok(dyn_img) = image::load_from_memory(&bytes) {
                    let rgba = dyn_img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    let out_name = if ext == "png" {
                        name.clone()
                    } else {
                        format!("{name}.png")
                    };
                    if let Some(media) =
                        encode_rgba_png_attachment(w, h, rgba.into_raw(), Some(out_name))
                    {
                        let sb = media.size_bytes;
                        let mname = media.name.clone();
                        out.media.push(media);
                        out.toasts.push((
                            format!("Attached image {mname} ({}) for Vision.", fmt_bytes(sb)),
                            false,
                        ));
                        continue;
                    }
                }
            }
            if let Some(txt) = decode_dropped_text(&bytes) {
                let capped: String = txt.chars().take(24_000).collect();
                out.media.push(harness_store::MediaAttachment {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: name.clone(),
                    mime_type: "text/plain".into(),
                    data_base64: None,
                    text_content: Some(capped),
                    size_bytes,
                });
                out.toasts.push((format!("Attached file {name}."), false));
            } else {
                out.media.push(harness_store::MediaAttachment {
                    id: uuid::Uuid::new_v4().to_string(),
                    name: name.clone(),
                    mime_type: "application/octet-stream".into(),
                    data_base64: None,
                    text_content: Some(format!(
                        "[Binary file attached: {name} ({})]",
                        fmt_bytes(size_bytes)
                    )),
                    size_bytes,
                });
                out.toasts
                    .push((format!("Attached binary file {name}."), false));
            }
        }
    }
    out
}

pub fn resolve_model_display_name(snap: &UiSnapshot, model_id: &str) -> String {
    let trimmed = model_id.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
        return "Auto".to_string();
    }
    if let Some(alias) = snap
        .settings
        .model_aliases
        .get(trimmed)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
    {
        return alias.to_string();
    }
    if let Some(loc) = snap.local_models.iter().find(|m| m.id == trimmed) {
        return loc.name.clone();
    }
    if let Some(cloud) = snap.cloud_catalog.iter().find(|m| m.id == trimmed) {
        return cloud.display_name.clone();
    }
    trimmed.rsplit('/').next().unwrap_or(trimmed).to_string()
}

fn decode_dropped_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return Some(String::new());
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(
            String::from_utf16_lossy(&units)
                .trim_start_matches('\u{FEFF}')
                .to_string(),
        );
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(
            String::from_utf16_lossy(&units)
                .trim_start_matches('\u{FEFF}')
                .to_string(),
        );
    }
    let slice = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(s) = std::str::from_utf8(slice) {
        return Some(s.trim_start_matches('\u{FEFF}').to_string());
    }
    if slice.iter().take(512).filter(|&&b| b == 0).count() > 2 {
        return None;
    }
    Some(slice.iter().map(|&b| b as char).collect())
}

#[cfg(windows)]
pub(crate) fn try_read_win32_cf_dib() -> Option<(u32, u32, Vec<u8>)> {
    use image::ImageDecoder;
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn OpenClipboard(hwnd: *mut c_void) -> i32;
        fn CloseClipboard() -> i32;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalLock(hmem: *mut c_void) -> *const u8;
        fn GlobalUnlock(hmem: *mut c_void) -> i32;
        fn GlobalSize(hmem: *mut c_void) -> usize;
    }

    const CF_DIB: u32 = 8;
    const CF_DIBV5: u32 = 17;

    let mut opened = false;
    for _ in 0..4 {
        if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
            opened = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(4));
    }
    if !opened {
        return None;
    }

    let mut raw: Option<Vec<u8>> = None;
    for fmt in [CF_DIB, CF_DIBV5] {
        if unsafe { IsClipboardFormatAvailable(fmt) } == 0 {
            continue;
        }
        let handle = unsafe { GetClipboardData(fmt) };
        if handle.is_null() {
            continue;
        }
        let size = unsafe { GlobalSize(handle) };
        if size > 0 {
            let ptr = unsafe { GlobalLock(handle) };
            if !ptr.is_null() {
                let slice = unsafe { std::slice::from_raw_parts(ptr, size) };
                raw = Some(slice.to_vec());
                unsafe {
                    GlobalUnlock(handle);
                }
                break;
            }
        }
    }
    unsafe {
        CloseClipboard();
    }

    let bytes = raw?;
    let decoder =
        image::codecs::bmp::BmpDecoder::new_without_file_header(std::io::Cursor::new(&bytes)).ok()?;
    let (w, h) = decoder.dimensions();
    let rgba = image::DynamicImage::from_decoder(decoder).ok()?.into_rgba8();
    Some((w, h, rgba.into_raw()))
}

pub fn norm_path(p: &str) -> String {
    p.replace('\\', "/")
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

pub fn fmt_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else if bytes < 1024 * 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", bytes as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn fmt_rel_age(dt: chrono::DateTime<chrono::Utc>) -> String {
    let mins = (chrono::Utc::now() - dt).num_minutes();
    if mins < 1 {
        "now".into()
    } else if mins < 60 {
        format!("{mins}m")
    } else if mins < 60 * 24 {
        format!("{}h", mins / 60)
    } else {
        format!("{}d", mins / (60 * 24))
    }
}

pub fn mode_label(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::Auto => "Auto",
        AgentMode::Plan => "Plan",
        AgentMode::Agent => "Agent",
        AgentMode::Orchestrator => "Orchestrator",
        AgentMode::Chat => "Chat",
        AgentMode::Compare => "Compare",
    }
}

pub fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((n >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(n & 63) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn decode_base64_simple(s: &str) -> Option<Vec<u8>> {
    harness_tools::decode_base64(s).ok()
}

/// Hierarchical folder tree node built from flat `WorkspaceFileNode`s.
#[derive(Debug, Clone)]
pub struct FsTreeNode {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size_bytes: u64,
    pub extension: String,
    pub children: BTreeMap<String, FsTreeNode>,
}

impl FsTreeNode {
    pub fn build_tree(nodes: &[WorkspaceFileNode]) -> Vec<FsTreeNode> {
        let mut root_map: BTreeMap<String, FsTreeNode> = BTreeMap::new();
        for n in nodes {
            let parts: Vec<&str> = n.rel_path.split('/').filter(|s| !s.is_empty()).collect();
            if parts.is_empty() {
                continue;
            }
            let mut cur = &mut root_map;
            for (idx, seg) in parts.iter().enumerate() {
                let is_last = idx + 1 == parts.len();
                let rel_here = parts[..=idx].join("/");
                let entry = cur.entry((*seg).to_string()).or_insert_with(|| FsTreeNode {
                    name: (*seg).to_string(),
                    rel_path: rel_here,
                    is_dir: if is_last { n.is_dir } else { true },
                    size_bytes: if is_last { n.size_bytes } else { 0 },
                    extension: if is_last {
                        n.extension.clone()
                    } else {
                        String::new()
                    },
                    children: BTreeMap::new(),
                });
                if is_last {
                    entry.is_dir = n.is_dir;
                    entry.size_bytes = n.size_bytes;
                    entry.extension = n.extension.clone();
                }
                cur = &mut entry.children;
            }
        }
        Self::sorted_vec(root_map)
    }

    pub fn sorted_children(&self) -> Vec<&FsTreeNode> {
        let mut items: Vec<&FsTreeNode> = self.children.values().collect();
        items.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        items
    }

    fn sorted_vec(map: BTreeMap<String, FsTreeNode>) -> Vec<FsTreeNode> {
        let mut items: Vec<FsTreeNode> = map.into_values().collect();
        items.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
        });
        items
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_sorts_filesystem_tree_dirs_first() {
        let flat = vec![
            WorkspaceFileNode {
                name: "z.rs".into(),
                rel_path: "z.rs".into(),
                is_dir: false,
                size_bytes: 10,
                extension: "rs".into(),
            },
            WorkspaceFileNode {
                name: "a.rs".into(),
                rel_path: "src/a.rs".into(),
                is_dir: false,
                size_bytes: 20,
                extension: "rs".into(),
            },
            WorkspaceFileNode {
                name: "src".into(),
                rel_path: "src".into(),
                is_dir: true,
                size_bytes: 0,
                extension: String::new(),
            },
        ];
        let tree = FsTreeNode::build_tree(&flat);
        assert_eq!(tree.len(), 2);
        assert!(tree[0].is_dir);
        assert_eq!(tree[0].name, "src");
        let children = tree[0].sorted_children();
        assert_eq!(children.len(), 1);
        assert_eq!(children[0].name, "a.rs");
        assert_eq!(tree[1].name, "z.rs");
    }

    #[test]
    fn default_playbooks_are_unique_and_nonempty() {
        let state = GuiState::new();
        assert_eq!(state.automations.len(), 6);
        assert!(state.auto_index_on_workspace_switch);
        let mut ids = HashSet::new();
        for pb in &state.automations {
            assert!(!pb.title.trim().is_empty());
            assert!(!pb.prompt.trim().is_empty());
            assert!(ids.insert(pb.id.clone()), "duplicate id {}", pb.id);
        }
    }

    #[test]
    fn attach_external_paths_handles_images_utf16_and_folders() {
        let dir = std::env::temp_dir().join(format!("cinder_dnd_test_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();

        // 1x1 PNG bytes via image encoder
        let mut img_bytes = Vec::new();
        {
            use image::ImageEncoder;
            let enc = image::codecs::png::PngEncoder::new(&mut img_bytes);
            enc.write_image(&[255, 110, 48, 255], 1, 1, image::ExtendedColorType::Rgba8)
                .unwrap();
        }
        let img_path = dir.join("shot.png");
        std::fs::write(&img_path, &img_bytes).unwrap();

        // UTF-16LE BOM text file
        let mut utf16_bytes = vec![0xFFu8, 0xFEu8];
        for cu in "Hello Cinder".encode_utf16() {
            utf16_bytes.extend_from_slice(&cu.to_le_bytes());
        }
        let note_path = dir.join("note.txt");
        std::fs::write(&note_path, &utf16_bytes).unwrap();

        // Subfolder outside workspace -> returns external folder path
        let sub_dir = dir.join("dropped_repo");
        std::fs::create_dir_all(&sub_dir).unwrap();

        let mut st = GuiState::new();
        let open_dir = st.attach_external_paths(&[img_path, note_path, sub_dir.clone()]);
        assert_eq!(
            open_dir.as_deref(),
            Some(sub_dir.to_string_lossy().as_ref())
        );
        assert_eq!(st.attached_media.len(), 2);
        assert_eq!(st.attached_media[0].mime_type, "image/png");
        assert_eq!(
            st.attached_media[1].text_content.as_deref(),
            Some("Hello Cinder")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn close_transient_popovers_and_is_busy_consolidate_ui_state() {
        let mut st = GuiState::new();
        st.show_model_popover = true;
        st.show_token_monitor = true;
        st.show_status_popover = true;
        st.show_downloads_popover = true;
        st.close_transient_popovers();
        assert!(!st.show_model_popover);
        assert!(!st.show_token_monitor);
        assert!(!st.show_status_popover);
        assert!(!st.show_downloads_popover);

        assert!(!st.is_busy());
        st.is_generating = true;
        assert!(st.is_busy());
    }

    #[test]
    fn workspace_focus_sidebar_and_unified_settings_helpers_work() {
        let mut st = GuiState::new();
        assert_eq!(st.sidebar_tab, SidebarTab::Chats);
        assert_eq!(st.workspace_focus, WorkspaceFocus::Chat);
        assert!(!st.show_workbench);

        st.toggle_files_sidebar();
        assert!(st.show_sidebar);
        assert_eq!(st.sidebar_tab, SidebarTab::Files);
        st.toggle_files_sidebar();
        assert_eq!(st.sidebar_tab, SidebarTab::Chats);

        st.toggle_workspace_focus();
        assert_eq!(st.workspace_focus, WorkspaceFocus::Stage);
        assert!(st.show_workbench);

        st.close_workbench();
        assert!(!st.show_workbench);
        assert_eq!(st.workspace_focus, WorkspaceFocus::Chat);

        st.open_models_settings(ModelsSubTab::Hub);
        assert!(st.show_settings_modal);
        assert!(!st.settings_in_hub);
        assert_eq!(st.settings_tab, SettingsTab::ModelsForge);
        assert_eq!(st.models_sub_tab, ModelsSubTab::Hub);

        st.open_settings_hub();
        assert!(st.show_settings_modal);
        assert!(st.settings_in_hub);

        st.open_settings(SettingsTab::Automations);
        assert!(st.show_settings_modal);
        assert!(!st.settings_in_hub);
        assert_eq!(st.settings_tab, SettingsTab::Automations);

        st.open_extensions_settings(ExtensionsSubTab::Mcp);
        assert_eq!(st.settings_tab, SettingsTab::Extensions);
        assert_eq!(st.extensions_sub_tab, ExtensionsSubTab::Mcp);

        st.record_session_nav("s1".into());
        st.record_session_nav("s2".into());
        assert_eq!(st.session_history, vec!["s1".to_string(), "s2".to_string()]);
        assert_eq!(st.nav_idx, 1);

        // Multi-viewport dock/undock transitions
        st.detach_stage();
        assert!(st.detached_stage);
        assert_eq!(st.workspace_focus, WorkspaceFocus::Chat);
        st.dock_stage();
        assert!(!st.detached_stage);
        assert!(st.show_workbench);

        st.detach_settings();
        assert!(st.detached_settings);
        assert!(st.show_settings_modal);
        st.dock_settings();
        assert!(!st.detached_settings);
        assert!(st.show_settings_modal);
        st.detach_settings();
        st.return_to_workspace();
        assert!(!st.detached_settings);
        assert!(!st.show_settings_modal);

        st.show_token_monitor = true;
        st.detach_monitor();
        assert!(st.detached_monitor);
        assert!(!st.show_token_monitor);
        st.dock_monitor();
        assert!(!st.detached_monitor);
    }

    #[test]
    fn classifies_turn_errors_into_structured_actionable_cards() {
        assert_eq!(
            classify_turn_error("Strict Local Mode blocked outbound POST request to api.anthropic.com").kind,
            TurnErrorKind::StrictLocalBlocked
        );
        assert_eq!(
            classify_turn_error("Google Gemini API key is not configured").kind,
            TurnErrorKind::MissingApiKey("Google Gemini".into())
        );
        assert_eq!(
            classify_turn_error("request (400): exceeds the available context size").kind,
            TurnErrorKind::ContextOverflow
        );
        assert_eq!(
            classify_turn_error("llama-server CUDA out of memory alloc failed").kind,
            TurnErrorKind::LocalOomOrCrash
        );
        assert_eq!(
            classify_turn_error("HTTP 429 RESOURCE_EXHAUSTED quota exceeded").kind,
            TurnErrorKind::RateLimitedOrQuota
        );
        assert_eq!(
            classify_turn_error("llama-server is not installed on this system").kind,
            TurnErrorKind::LocalEngineMissing
        );
        assert_eq!(
            classify_turn_error("unexpected TLS EOF").kind,
            TurnErrorKind::Generic
        );
    }

    #[test]
    fn classify_model_vendor_groups_direct_and_openrouter_models() {
        assert_eq!(
            classify_model_vendor("anthropic/claude-sonnet-4", ProviderKind::OpenRouter),
            ("anthropic", "Anthropic")
        );
        assert_eq!(
            classify_model_vendor("claude-opus-4-5", ProviderKind::Anthropic),
            ("anthropic", "Anthropic")
        );
        assert_eq!(
            classify_model_vendor("openai/gpt-4.1", ProviderKind::OpenRouter),
            ("openai", "OpenAI")
        );
        assert_eq!(
            classify_model_vendor("google/gemini-2.5-pro", ProviderKind::OpenRouter),
            ("google", "Google")
        );
        assert_eq!(
            classify_model_vendor("gemini-3-flash-preview", ProviderKind::GoogleGemini),
            ("google", "Google")
        );
        assert_eq!(
            classify_model_vendor("deepseek/deepseek-r1", ProviderKind::OpenRouter),
            ("deepseek", "DeepSeek")
        );
        assert_eq!(
            classify_model_vendor("x-ai/grok-3", ProviderKind::OpenRouter),
            ("xai", "xAI")
        );
        assert_eq!(
            classify_model_vendor("local::qwen3.5:9b", ProviderKind::LocalLlama),
            ("local", "Local")
        );
    }

    #[test]
    fn session_drafts_preserve_per_session_text_and_media() {
        let mut st = GuiState::new();
        st.sync_session_draft("sess-a");
        st.prompt_text = "Draft for A".into();
        st.attached_files.push("src/lib.rs".into());
        st.attached_media.push(harness_store::MediaAttachment {
            id: "m1".into(),
            name: "shot.png".into(),
            mime_type: "image/png".into(),
            data_base64: Some("abc".into()),
            text_content: None,
            size_bytes: 3,
        });

        st.sync_session_draft("sess-b");
        assert!(st.prompt_text.is_empty());
        assert!(st.attached_files.is_empty());
        assert!(st.attached_media.is_empty());

        st.prompt_text = "Draft for B".into();
        st.sync_session_draft("sess-a");
        assert_eq!(st.prompt_text, "Draft for A");
        assert_eq!(st.attached_files, vec!["src/lib.rs".to_string()]);
        assert_eq!(st.attached_media.len(), 1);
        assert_eq!(st.attached_media[0].name, "shot.png");

        st.sync_session_draft("sess-b");
        assert_eq!(st.prompt_text, "Draft for B");
    }

    #[test]
    fn next_favorite_model_cycles_and_wraps() {
        assert_eq!(next_favorite_model(&[], "local::a"), None);
        let favs = vec![
            "local::qwen".to_string(),
            "anthropic/claude-sonnet-4".to_string(),
            "google/gemini-2.5-pro".to_string(),
        ];
        assert_eq!(
            next_favorite_model(&favs, "unknown"),
            Some("local::qwen".into())
        );
        assert_eq!(
            next_favorite_model(&favs, "local::qwen"),
            Some("anthropic/claude-sonnet-4".into())
        );
        assert_eq!(
            next_favorite_model(&favs, "google/gemini-2.5-pro"),
            Some("local::qwen".into())
        );
    }
}

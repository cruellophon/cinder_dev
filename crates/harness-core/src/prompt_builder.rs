use crate::router;
use crate::rules::{
    append_allowed_runtimes_guidance, append_continuity_guidance, append_hybrid_guidance,
    append_scratchpad_guidance, append_uni_guidance, build_system_prompt,
};
use harness_providers::ToolSpec;
use harness_store::{AgentMode, CinderStore, PlanArtifact};
use harness_tools::{filter_tools_by_modules, tool_specs};
use std::path::Path;

pub(crate) fn is_tool_declared(tool_name: &str, specs: &[ToolSpec]) -> bool {
    specs.iter().any(|s| s.name == tool_name)
}

pub(crate) fn is_readonly_subagent_tool(tool_name: &str) -> bool {
    matches!(
        tool_name,
        "list_dir"
            | "read_file"
            | "search_files"
            | "extract_pdf_text"
            | "search_knowledge"
            | "vault_query"
            | "search_past_sessions"
            | "web_search"
            | "fetch_url"
    )
}

pub(crate) fn is_readonly_planner_tool(tool_name: &str) -> bool {
    is_readonly_subagent_tool(tool_name) || tool_name == "propose_edit"
}

pub(crate) fn active_tools_for_mode(
    mode: AgentMode,
    allow_web: bool,
    enabled_modules: &[String],
) -> Vec<ToolSpec> {
    filter_tools_by_modules(tool_specs(mode, allow_web), enabled_modules)
}

pub(crate) fn active_tools_for_context(
    mode: AgentMode,
    allow_web: bool,
    enabled_modules: &[String],
    has_workspace: bool,
) -> Vec<ToolSpec> {
    let mut specs = active_tools_for_mode(mode, allow_web, enabled_modules);
    if !has_workspace {
        specs.retain(|t| {
            matches!(
                t.name.as_str(),
                "delegate_vision"
                    | "write_artifact"
                    | "ask_user"
                    | "memory_manage"
                    | "search_past_sessions"
                    | "web_search"
                    | "fetch_url"
            ) || (allow_web && matches!(t.name.as_str(), "delegate_research" | "delegate_expert"))
        });
    }
    specs
}

pub(crate) fn focus_tools_for_local_model(
    specs: Vec<ToolSpec>,
    user_text: &str,
    is_local: bool,
) -> Vec<ToolSpec> {
    if !is_local {
        return specs;
    }
    let lower = user_text.to_ascii_lowercase();
    let wants_schedule = [
        "cron",
        "schedule",
        "automation",
        "zeitplan",
        "täglich",
        "taeglich",
        "wöchentlich",
        "woechentlich",
        "every ",
        "jeden ",
    ]
    .iter()
    .any(|k| lower.contains(k));
    let wants_skill = ["skill", "playbook", "slash "]
        .iter()
        .any(|k| lower.contains(k))
        || lower.trim_start().starts_with('/');
    let wants_memory = [
        "memory",
        "remember",
        "merke",
        "user.md",
        "preference",
        "präferenz",
    ]
    .iter()
    .any(|k| lower.contains(k));

    specs
        .into_iter()
        .filter(|t| match t.name.as_str() {
            "schedule_task" => wants_schedule,
            "manage_skill" => wants_skill,
            "memory_manage" => wants_memory,
            _ => true,
        })
        .collect()
}

pub(crate) fn apply_thinking_effort(
    base_sys_prompt: &str,
    effort: &str,
) -> (bool, String) {
    match effort {
        "off" => (false, base_sys_prompt.to_string()),
        "deep" => (
            true,
            format!(
                "{base_sys_prompt}\n\nReasoning Depth: DEEP. Carefully analyze dependencies, edge cases, and verification steps before taking action."
            ),
        ),
        _ => (true, base_sys_prompt.to_string()),
    }
}

pub(crate) struct LoopPromptParams<'a> {
    pub(crate) store: &'a CinderStore,
    pub(crate) workspace_root: &'a Path,
    pub(crate) mode: AgentMode,
    pub(crate) model_id: &'a str,
    pub(crate) active_plan: Option<&'a PlanArtifact>,
    pub(crate) custom_sys_prompt: &'a str,
    pub(crate) trust_ws_instructions: bool,
    pub(crate) is_scratchpad: bool,
    pub(crate) is_uni_active: bool,
    pub(crate) uni_course_name: Option<&'a str>,
    pub(crate) settings: &'a harness_store::AppSettings,
    pub(crate) allow_web: bool,
    pub(crate) allow_tools: bool,
    pub(crate) enabled_modules: &'a [String],
    pub(crate) has_workspace: bool,
    pub(crate) mcp_specs: &'a [ToolSpec],
    pub(crate) runtime_spec: Option<&'a ToolSpec>,
    pub(crate) thinking_effort: &'a str,
    pub(crate) last_user_text: &'a str,
    pub(crate) delegate_cloud_hint: Option<&'a str>,
}

pub(crate) fn build_loop_prompt_and_specs(
    p: &LoopPromptParams<'_>,
) -> (bool, String, Vec<ToolSpec>) {
    let is_local = p.model_id.starts_with("local::");
    let mut base_prompt = build_system_prompt(
        p.workspace_root,
        p.mode,
        is_local,
        p.active_plan,
        p.custom_sys_prompt,
        p.trust_ws_instructions,
    );
    append_scratchpad_guidance(&mut base_prompt, p.is_scratchpad, p.workspace_root);
    append_uni_guidance(
        &mut base_prompt,
        p.is_uni_active,
        p.uni_course_name,
        p.settings.uni_study_posture,
        p.last_user_text,
    );
    append_allowed_runtimes_guidance(&mut base_prompt, is_local, &p.settings.allowed_runtimes);
    append_hybrid_guidance(&mut base_prompt, p.allow_web, p.model_id, p.delegate_cloud_hint);
    append_continuity_guidance(
        &mut base_prompt,
        p.store,
        p.workspace_root,
        is_local,
        p.settings.local_only_memory,
    );
    if !is_local && !router::is_top_tier_expert_cloud_model(p.model_id) {
        // Non-flagship cloud models can still escalate via delegate_expert when appropriate.
    }
    let (enable_thinking, mut sys_prompt) = apply_thinking_effort(&base_prompt, p.thinking_effort);
    if !is_local {
        sys_prompt.push_str(
            "\nAttached User Images: If you already have vision capability and the user attached images in this conversation, inspect them directly instead of calling `delegate_vision`; reserve `delegate_vision` for unattached image files on disk.",
        );
    }

    let specs = if p.allow_tools {
        let mut s =
            active_tools_for_context(p.mode, p.allow_web, p.enabled_modules, p.has_workspace);
        if router::is_top_tier_expert_cloud_model(p.model_id) {
            s.retain(|t| t.name != "delegate_expert");
        }
        if p.has_workspace && !matches!(p.mode, AgentMode::Chat | AgentMode::Compare) {
            s.extend(p.mcp_specs.iter().cloned());
            if let Some(rt_spec) = p.runtime_spec {
                s.push(rt_spec.clone());
            }
        }
        focus_tools_for_local_model(s, p.last_user_text, is_local)
    } else {
        Vec::new()
    };

    (enable_thinking, sys_prompt, specs)
}

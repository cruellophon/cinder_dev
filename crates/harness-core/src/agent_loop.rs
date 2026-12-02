use crate::compaction::{
    compact_provider_history_in_place, compact_session_context, estimate_provider_history_chars,
    is_context_overflow_error,
};
use crate::plan::{
    build_fallback_plan_from_notes, build_plan_artifact, sanitize_plan_markdown,
    snapshot_history_for_paused_tool, try_parse_inline_submit_plan,
};
use crate::prompt_builder::{build_loop_prompt_and_specs, is_tool_declared, LoopPromptParams};
use crate::router::{select_tier_cloud_model, touches_sensitive_context, CloudTier};
use crate::rules::{is_privacy_mode_keyword, mode_label, parse_target_mode};
use crate::subagent::resolve_research_model;
use crate::tool_dispatch::{
    build_pending_tool_approval, build_pending_user_question, build_structured_work_summary,
    describe_tool_intent_short, execute_tool_with_checkpoint, format_step_thought_trace,
    handle_delegate_expert_tool, handle_delegate_research_tool, handle_delegate_vision_tool,
    looks_like_unexecuted_tool_intent,
};
use crate::turn::build_step_contingent_question;
use crate::{
    complete_cancellable, complete_cancellable_interactive, upsert_artifact_from_tool,
    upsert_session_artifact, HarnessContext,
};
use chrono::Utc;
use harness_providers::{CompletionOutcome, CompletionRequest, ProviderMessage};
use harness_store::{
    AgentMode, ChatMessage, OrchestratorPhaseRecord, PendingModelFallback, PendingToolApproval,
    PlanArtifact, PlanStatus, RiskTier, Session, ToolCallRecord,
};
use harness_tools::{
    classify_tool_risk_with_context, discover_enabled_mcp_tools, mcp_tools_to_specs,
    run_local_software_spec,
};
use std::path::Path;
use uuid::Uuid;

#[allow(clippy::too_many_arguments)]
async fn try_stall_escalate_to_cloud(
    ctx: &HarnessContext<'_>,
    policy: harness_store::CloudOutsourcingPolicy,
    allow_web: bool,
    escalated_mid_turn: &mut bool,
    last_user_text: &str,
    fallback_chain: &[String],
    active_model_id: &mut String,
    mode_phases: &mut Vec<OrchestratorPhaseRecord>,
    fallback_from: &mut Option<(String, String)>,
    reason: &str,
) -> bool {
    if !active_model_id.starts_with("local::")
        || !allow_web
        || policy == harness_store::CloudOutsourcingPolicy::Manual
        || *escalated_mid_turn
        || touches_sensitive_context(last_user_text, &[])
    {
        return false;
    }
    let (catalog, quotas) = ctx.store.build_cloud_catalog_and_quotas().await;
    let Some(cloud_id) =
        select_tier_cloud_model(&catalog, &quotas, fallback_chain, CloudTier::Expert)
    else {
        return false;
    };
    let prev = active_model_id.clone();
    *active_model_id = cloud_id.clone();
    *escalated_mid_turn = true;
    mode_phases.push(OrchestratorPhaseRecord {
        phase: "escalated".into(),
        model_id: cloud_id.clone(),
        summary: format!("Escalated {prev} → {cloud_id} ({reason})"),
        latency_ms: 0,
        tokens: 0,
    });
    if fallback_from.is_none() {
        *fallback_from = Some((prev, format!("Escalated: {reason}")));
    }
    true
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn run_agent_loop(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    model_id: &str,
    initial_mode: AgentMode,
    allow_web: bool,
    allow_tools: bool,
    custom_sys_prompt: String,
    mut history: Vec<ProviderMessage>,
    start_step: usize,
    max_steps: usize,
    effort_override: Option<String>,
    mut collected_tools: Vec<ToolCallRecord>,
    mut mode_phases: Vec<OrchestratorPhaseRecord>,
    initial_fallback: Option<(String, String)>,
    checkpoint_id: String,
    checkpoint_title: String,
) -> anyhow::Result<Session> {
    let snapshot = ctx.store.snapshot().await;
    let settings = snapshot.settings.clone();
    let active_plan = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .and_then(|s| s.active_plan.clone());
    let has_approved_plan = active_plan
        .as_ref()
        .map(|p| p.status == PlanStatus::Approved)
        .unwrap_or(false);

    let mut current_mode = initial_mode;
    let mut active_model_id = model_id.to_string();
    let mut fallback_from: Option<(String, String)> = initial_fallback;
    let enabled_modules = settings.ui.enabled_modules.clone();
    let thinking_effort = effort_override.unwrap_or_else(|| settings.ui.thinking_effort.clone());
    let delegate_cloud_hint: Option<String> = if allow_web {
        let resolved = resolve_research_model(ctx, &active_model_id, true).await;
        (!resolved.starts_with("local::")).then_some(resolved)
    } else {
        None
    };
    let is_scratchpad = ctx.store.paths().is_scratch_path(workspace_root);
    let trust_ws_instructions = settings.is_workspace_trusted(workspace_root);
    let runtime_spec = run_local_software_spec(&settings.allowed_runtimes);

    // Discover live tools from enabled MCP servers once per turn
    let has_workspace = !workspace_root.as_os_str().is_empty() && workspace_root.is_dir();
    let mcp_tools = if !has_workspace || !snapshot.mcp_servers.iter().any(|s| s.enabled) {
        Vec::new()
    } else {
        discover_enabled_mcp_tools(ctx.gate, &snapshot.mcp_servers).await
    };
    let mcp_specs = mcp_tools_to_specs(&mcp_tools);

    let ws_match = snapshot.workspaces.iter().find(|w| {
        Path::new(&w.path) == workspace_root
            || w.path.eq_ignore_ascii_case(&workspace_root.to_string_lossy())
    });
    let sess_has_uni_pdf = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .map(|s| {
            s.artifacts
                .iter()
                .any(|a| a.title == "Exercise Sheet Checklist")
                || s.messages.iter().any(|m| {
                    m.attached_files
                        .iter()
                        .any(|p| p.to_ascii_lowercase().ends_with(".pdf"))
                        || m.attachments
                            .iter()
                            .any(|a| a.mime_type.eq_ignore_ascii_case("application/pdf"))
                })
        })
        .unwrap_or(false);
    let is_uni_active = ws_match.map(|w| w.is_uni_project).unwrap_or(false) || sess_has_uni_pdf;
    let uni_course_name: Option<String> = ws_match.and_then(|w| w.uni_course_name.clone());

    let last_user_text: String = history
        .iter()
        .rev()
        .find(|m| m.role == "user")
        .map(|m| m.content.clone())
        .unwrap_or_default();
    let (mut enable_thinking, mut current_sys_prompt, mut current_specs) =
        build_loop_prompt_and_specs(&LoopPromptParams {
            store: ctx.store,
            workspace_root,
            mode: current_mode,
            model_id: &active_model_id,
            active_plan: active_plan.as_ref(),
            custom_sys_prompt: &custom_sys_prompt,
            trust_ws_instructions,
            is_scratchpad,
            is_uni_active,
            uni_course_name: uni_course_name.as_deref(),
            settings: &settings,
            allow_web,
            allow_tools,
            enabled_modules: &enabled_modules,
            has_workspace,
            mcp_specs: &mcp_specs,
            runtime_spec: runtime_spec.as_ref(),
            thinking_effort: &thinking_effort,
            last_user_text: &last_user_text,
            delegate_cloud_hint: delegate_cloud_hint.as_deref(),
        });

    let mut last_signature: Option<String> = None;
    let mut repeat_count: usize = 0;
    let mut self_correction_retries: usize = 0;
    let mut consecutive_error_steps: usize = 0;
    let mut schema_repair_retries: usize = 0;
    let mut nudged_unexecuted_intent = false;
    let mut escalated_mid_turn = false;

    let mut total_prompt = 0u64;
    let mut total_completion = 0u64;
    let mut total_latency = 0u64;
    let mut accumulated_thoughts = Vec::new();
    let mut final_content = String::new();
    let mut last_artifact_id: Option<String> = None;
    let mut produced_checkpoint = !collected_tools.is_empty()
        && snapshot
            .sessions
            .iter()
            .find(|s| s.id == session_id)
            .map(|s| s.checkpoints.iter().any(|c| c.id == checkpoint_id))
            .unwrap_or(false);

    for step in start_step..max_steps {
        if ctx.store.is_aborted() {
            final_content = if final_content.trim().is_empty() {
                "[Generation stopped by user]".into()
            } else {
                format!("{final_content}\n\n[Generation stopped by user]")
            };
            break;
        }

        let drain_and_inject_steering =
            |history_buf: &mut Vec<ProviderMessage>, tools_buf: &mut Vec<ToolCallRecord>| -> Option<String> {
                let notes = ctx.store.drain_steering(session_id);
                if notes.is_empty() {
                    return None;
                }
                let joined = notes.join("\n");
                history_buf.push(ProviderMessage {
                    role: "user".into(),
                    content: format!(
                        "[User steering update while working — incorporate immediately]:\n{joined}"
                    ),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                let preview = notes.join(" | ");
                tools_buf.push(ToolCallRecord {
                    id: Uuid::new_v4().to_string(),
                    name: "user_steer".into(),
                    arguments_json: "{}".into(),
                    status: "completed".into(),
                    output: preview.clone(),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });
                Some(preview)
            };

        if drain_and_inject_steering(&mut history, &mut collected_tools).is_some() {
            ctx.store
                .set_activity_stream(
                    Some(session_id),
                    "thinking",
                    "Applying user steering note...",
                    step + 1,
                    max_steps,
                    &active_model_id,
                    &accumulated_thoughts.join("\n\n"),
                    &final_content,
                    &collected_tools,
                )
                .await;
        }

        let display_model = snapshot
            .settings
            .resolve_model_alias(&active_model_id, &active_model_id)
            .to_string();
        ctx.store
            .set_activity_stream(
                Some(session_id),
                "thinking",
                &format!(
                    "[{}] Waiting for {} (Turn {})...",
                    mode_label(current_mode).to_ascii_uppercase(),
                    display_model,
                    step + 1
                ),
                step + 1,
                max_steps,
                &active_model_id,
                &accumulated_thoughts.join("\n\n"),
                &final_content,
                &collected_tools,
            )
            .await;

        let ctx_token_budget = if active_model_id.starts_with("local::") {
            (snapshot.settings.local_ctx_size as usize)
                .saturating_sub(1536)
                .max(1536)
        } else {
            48_000
        };
        let char_budget = ctx_token_budget * 3;
        let total_chars = current_sys_prompt.len() + estimate_provider_history_chars(&history);
        if total_chars > char_budget {
            let target_hist = char_budget
                .saturating_sub(current_sys_prompt.len())
                .max(1800);
            let before_chars = estimate_provider_history_chars(&history);
            if compact_provider_history_in_place(
                &mut history,
                (target_hist * 7) / 10,
                &collected_tools,
            ) {
                let after_chars = estimate_provider_history_chars(&history);
                let _ = compact_session_context(ctx.store, session_id).await;
                collected_tools.push(ToolCallRecord {
                    id: Uuid::new_v4().to_string(),
                    name: "auto_compact".into(),
                    arguments_json: "{}".into(),
                    status: "completed".into(),
                    output: format!(
                        "Compacted conversation context (~{}k → ~{}k tokens) to stay within window.",
                        before_chars.div_ceil(4000),
                        after_chars.div_ceil(4000)
                    ),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });
                mode_phases.push(OrchestratorPhaseRecord {
                    phase: "auto-compact".into(),
                    model_id: active_model_id.clone(),
                    summary: format!(
                        "Proactively compacted context (~{}k chars -> budget {}k)",
                        total_chars / 1000,
                        char_budget / 1000
                    ),
                    latency_ms: 0,
                    tokens: 0,
                });
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Auto-compacted context mid-task to fit context window...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
            }
        }

        let req = CompletionRequest {
            model_id: active_model_id.clone(),
            system_prompt: current_sys_prompt.clone(),
            messages: history.clone(),
            tools: current_specs.clone(),
            enable_thinking,
            max_tokens: 4096,
            temperature: 0.25,
        };

        let completion_res = match complete_cancellable_interactive(ctx, req).await {
            Ok(v) => Ok(v),
            Err(e) if is_context_overflow_error(&e.to_string()) => {
                let before_chars = estimate_provider_history_chars(&history);
                for m in &mut history {
                    if !m.images.is_empty() {
                        m.images.clear();
                        m.content
                            .push_str("\n[Image omitted after mid-task context compaction]");
                    }
                }
                let emergency_budget = (char_budget / 2)
                    .saturating_sub(current_sys_prompt.len() / 2)
                    .max(1600);
                compact_provider_history_in_place(&mut history, emergency_budget, &collected_tools);
                let after_chars = estimate_provider_history_chars(&history);
                let _ = compact_session_context(ctx.store, session_id).await;
                collected_tools.push(ToolCallRecord {
                    id: Uuid::new_v4().to_string(),
                    name: "auto_compact".into(),
                    arguments_json: "{}".into(),
                    status: "completed".into(),
                    output: format!(
                        "Compacted conversation context (~{}k → ~{}k tokens) to recover from context limit.",
                        before_chars.div_ceil(4000),
                        after_chars.div_ceil(4000)
                    ),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });
                mode_phases.push(OrchestratorPhaseRecord {
                    phase: "auto-compact".into(),
                    model_id: active_model_id.clone(),
                    summary: "Context limit reached — compacted history mid-task & continued".into(),
                    latency_ms: 0,
                    tokens: 0,
                });
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Context window full — auto-compacted mid-task and continuing...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
                let retry_req = CompletionRequest {
                    model_id: active_model_id.clone(),
                    system_prompt: current_sys_prompt.clone(),
                    messages: history.clone(),
                    tools: current_specs.clone(),
                    enable_thinking,
                    max_tokens: 4096,
                    temperature: 0.25,
                };
                complete_cancellable_interactive(ctx, retry_req).await
            }
            Err(e)
                if {
                    let low = e.to_string().to_ascii_lowercase();
                    low.contains("error decoding response body")
                        || low.contains("unexpected eof")
                        || low.contains("connection reset")
                        || low.contains("incomplete message")
                } =>
            {
                tracing::warn!(
                    error = %e,
                    model = %active_model_id,
                    step = step + 1,
                    "Transient stream decode error; retrying step once"
                );
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Stream interrupted — retrying step...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                let retry_req = CompletionRequest {
                    model_id: active_model_id.clone(),
                    system_prompt: current_sys_prompt.clone(),
                    messages: history.clone(),
                    tools: current_specs.clone(),
                    enable_thinking,
                    max_tokens: 4096,
                    temperature: 0.25,
                };
                complete_cancellable_interactive(ctx, retry_req).await
            }
            Err(e) => Err(e),
        };

        let outcome_opt = match completion_res {
            Ok(v) => v,
            Err(e) => {
                let has_progress = step > 0
                    || !collected_tools.is_empty()
                    || !accumulated_thoughts.is_empty()
                    || !final_content.trim().is_empty()
                    || produced_checkpoint
                    || total_prompt > 0
                    || total_completion > 0;
                if has_progress {
                    let err_callout = format!(
                        "> [!WARNING]\n> **Request failed ({active_model_id})**\n>\n> {e}"
                    );
                    if final_content.trim().is_empty() {
                        final_content = err_callout;
                    } else {
                        final_content =
                            format!("{}\n\n{err_callout}", final_content.trim_end());
                    }
                    mode_phases.push(OrchestratorPhaseRecord {
                        phase: "error-preserved".into(),
                        model_id: active_model_id.clone(),
                        summary: format!("Preserved partial turn progress after error: {e}"),
                        latency_ms: 0,
                        tokens: 0,
                    });
                    break;
                }
                return Err(e);
            }
        };

        let Some(outcome) = outcome_opt else {
            final_content = if final_content.trim().is_empty() {
                "[Generation stopped by user]".into()
            } else {
                format!("{final_content}\n\n[Generation stopped by user]")
            };
            break;
        };
        let resp = match outcome {
            CompletionOutcome::Completed(r) => r,
            CompletionOutcome::NeedsFallbackChoice(prompt) => {
                let pending = PendingModelFallback {
                    id: Uuid::new_v4().to_string(),
                    failed_model_id: prompt.failed_model_id.clone(),
                    error_summary: prompt.error_summary,
                    reason: prompt.reason,
                    candidates: prompt.candidates,
                    mode: current_mode,
                    agent_history_json: serde_json::to_string(&history)?,
                    step_index: step,
                };
                let partial_msg = if !collected_tools.is_empty()
                    || !accumulated_thoughts.is_empty()
                    || !final_content.trim().is_empty()
                {
                    Some(ChatMessage {
                        id: Uuid::new_v4().to_string(),
                        role: "assistant".into(),
                        content: if final_content.trim().is_empty() {
                            format!(
                                "Paused on `{}` ({}) — select how to continue below.",
                                pending.failed_model_id, pending.reason
                            )
                        } else {
                            final_content.clone()
                        },
                        thinking: if accumulated_thoughts.is_empty() {
                            None
                        } else {
                            Some(accumulated_thoughts.join("\n\n"))
                        },
                        model_id: Some(active_model_id.clone()),
                        latency_ms: Some(total_latency),
                        prompt_tokens: Some(total_prompt),
                        completion_tokens: Some(total_completion),
                        tool_calls: collected_tools,
                        compare_partner: None,
                        checkpoint_id: if produced_checkpoint {
                            Some(checkpoint_id)
                        } else {
                            None
                        },
                        plan_artifact: None,
                        orchestrator_phases: mode_phases,
                        attached_files: Vec::new(),
                        attachments: Vec::new(),
                        artifact_id: last_artifact_id,
                        fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
                        fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
                        created_at: Utc::now(),
                    })
                } else {
                    None
                };
                let updated = ctx
                    .store
                    .update(|s| {
                        if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                            if let Some(msg) = partial_msg {
                                sess.messages.push(msg);
                            }
                            sess.pending_fallback = Some(pending);
                            sess.updated_at = Utc::now();
                            return Some(sess.clone());
                        }
                        None
                    })
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
                return Ok(updated);
            }
        };
        if let Some(prev_model) = resp.switched_from.as_ref() {
            if !resp.actual_model_id.is_empty() {
                active_model_id = resp.actual_model_id.clone();
            }
            let reason = resp
                .switch_reason
                .as_deref()
                .unwrap_or("unavailable / quota exhausted");
            if fallback_from.is_none() {
                fallback_from = Some((prev_model.clone(), reason.to_string()));
            }
            mode_phases.push(OrchestratorPhaseRecord {
                phase: "auto-switch".into(),
                model_id: active_model_id.clone(),
                summary: format!("Switched {prev_model} → {active_model_id} ({reason})"),
                latency_ms: resp.latency_ms,
                tokens: resp.prompt_tokens + resp.completion_tokens,
            });
        }
        total_prompt += resp.prompt_tokens;
        total_completion += resp.completion_tokens;
        total_latency += resp.latency_ms;
        let step_tps = if resp.latency_ms > 0 && resp.completion_tokens > 0 {
            (resp.completion_tokens as f32 * 1000.0) / (resp.latency_ms as f32)
        } else {
            0.0
        };
        ctx.store
            .set_activity_tokens(total_prompt, total_completion, step_tps)
            .await;

        if resp.tool_calls.is_empty() {
            let (clean_resp_content, leaked_th) =
                harness_providers::extract_think_tags(&resp.content);
            let combined_th = match (resp.thinking.as_deref(), leaked_th.as_deref()) {
                (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
                    Some(format!("{}\n\n{}", a.trim(), b.trim()))
                }
                (Some(a), _) if !a.trim().is_empty() => Some(a.trim().to_string()),
                (_, Some(b)) if !b.trim().is_empty() => Some(b.trim().to_string()),
                _ => None,
            };

            if allow_tools
                && active_model_id.starts_with("local::")
                && harness_providers::has_unparsed_tool_call_markup(&resp.content)
                && schema_repair_retries < 2
            {
                schema_repair_retries += 1;
                let tool_names: Vec<&str> = current_specs.iter().map(|s| s.name.as_str()).collect();
                collected_tools.push(ToolCallRecord {
                    id: Uuid::new_v4().to_string(),
                    name: "schema_repair".into(),
                    arguments_json: "{}".into(),
                    status: "completed".into(),
                    output: "Detected malformed local tool-call syntax — requested automatic schema-guided retry.".into(),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });
                history.push(ProviderMessage {
                    role: "assistant".into(),
                    content: resp.content,
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                history.push(ProviderMessage {
                    role: "user".into(),
                    content: format!(
                        "[Schema Repair Retry {schema_repair_retries}/2]: Your previous message contained tool markup that could not be parsed cleanly. Re-emit ONLY a valid tool call wrapped in <tool_call>{{\"name\":\"...\",\"arguments\":{{...}}}}</tool_call> using one of: [{}].",
                        tool_names.join(", ")
                    ),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                final_content.clear();
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Repairing malformed tool call syntax...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
                continue;
            }

            if !nudged_unexecuted_intent
                && allow_tools
                && has_workspace
                && !matches!(current_mode, AgentMode::Chat | AgentMode::Compare)
                && collected_tools.is_empty()
                && looks_like_unexecuted_tool_intent(&clean_resp_content)
            {
                nudged_unexecuted_intent = true;
                let th = combined_th.as_deref().unwrap_or("").trim();
                let ic = clean_resp_content.trim();
                let combined_plan = match (th.is_empty(), ic.is_empty()) {
                    (false, false) if !th.contains(ic) => format!("{th}\n{ic}"),
                    (false, _) => th.to_string(),
                    (true, _) => ic.to_string(),
                };
                if !combined_plan.is_empty() {
                    accumulated_thoughts.push(format!(
                        "[Step {} · Initial plan]\n{}",
                        step + 1,
                        combined_plan
                    ));
                }
                history.push(ProviderMessage {
                    role: "assistant".into(),
                    content: resp.content,
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                history.push(ProviderMessage {
                    role: "user".into(),
                    content: "[System: You stated your plan above without invoking a tool. Invoke the planned tool call now.]".into(),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                final_content.clear();
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Planning complete — executing tool step...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
                continue;
            }

            if step + 1 < max_steps && !ctx.store.list_steering(session_id).is_empty() {
                history.push(ProviderMessage {
                    role: "assistant".into(),
                    content: resp.content,
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                drain_and_inject_steering(&mut history, &mut collected_tools);
                final_content.clear();
                ctx.store
                    .set_activity_stream(
                        Some(session_id),
                        "thinking",
                        "Applying user steering note...",
                        step + 1,
                        max_steps,
                        &active_model_id,
                        &accumulated_thoughts.join("\n\n"),
                        &final_content,
                        &collected_tools,
                    )
                    .await;
                continue;
            }

            if let Some(th) =
                format_step_thought_trace(step + 1, combined_th.as_deref(), "", &[])
            {
                accumulated_thoughts.push(th);
            }
            final_content = clean_resp_content;
            let display_model = snapshot
                .settings
                .resolve_model_alias(&active_model_id, &active_model_id)
                .to_string();
            ctx.store
                .set_activity_stream(
                    Some(session_id),
                    "streaming",
                    &format!(
                        "[{}] {} responded (Turn {})",
                        mode_label(current_mode).to_ascii_uppercase(),
                        display_model,
                        step + 1
                    ),
                    step + 1,
                    max_steps,
                    &active_model_id,
                    &accumulated_thoughts.join("\n\n"),
                    &final_content,
                    &collected_tools,
                )
                .await;
            break;
        }

        let (clean_inter_content, leaked_inter_th) =
            harness_providers::extract_think_tags(&resp.content);
        let merged_inter_th = match (resp.thinking.as_deref(), leaked_inter_th.as_deref()) {
            (Some(a), Some(b)) if !a.trim().is_empty() && !b.trim().is_empty() => {
                Some(format!("{}\n\n{}", a.trim(), b.trim()))
            }
            (Some(a), _) if !a.trim().is_empty() => Some(a.trim().to_string()),
            (_, Some(b)) if !b.trim().is_empty() => Some(b.trim().to_string()),
            _ => None,
        };
        if let Some(th) = format_step_thought_trace(
            step + 1,
            merged_inter_th.as_deref(),
            &clean_inter_content,
            &resp.tool_calls,
        ) {
            accumulated_thoughts.push(th);
        }
        final_content.clear();

        let display_model = snapshot
            .settings
            .resolve_model_alias(&active_model_id, &active_model_id)
            .to_string();
        ctx.store
            .set_activity_stream(
                Some(session_id),
                "streaming",
                &format!(
                    "[{}] {} planned tool action (Turn {})",
                    mode_label(current_mode).to_ascii_uppercase(),
                    display_model,
                    step + 1
                ),
                step + 1,
                max_steps,
                &active_model_id,
                &accumulated_thoughts.join("\n\n"),
                &final_content,
                &collected_tools,
            )
            .await;

        // Small-model loop detection
        let step_sig = resp
            .tool_calls
            .iter()
            .map(|t| format!("{}:{}", t.name, t.arguments))
            .collect::<Vec<_>>()
            .join("|");
        if last_signature.as_deref() == Some(&step_sig) {
            repeat_count += 1;
        } else {
            last_signature = Some(step_sig);
            repeat_count = 0;
        }

        if repeat_count == 1 {
            // Give the model one self-correction turn instead of aborting on the first repeat.
            history.push(ProviderMessage {
                role: "assistant".into(),
                content: resp.content.clone(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: resp.tool_calls.clone(),
                images: Vec::new(),
            });
            for tc in &resp.tool_calls {
                history.push(ProviderMessage {
                    role: "tool".into(),
                    content: "Duplicate tool call skipped: you already called this tool with identical arguments. Use the previous result above and proceed to your next action or final response.".into(),
                    tool_call_id: Some(tc.id.clone()),
                    tool_name: Some(tc.name.clone()),
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
            }
            continue;
        }

        if repeat_count >= 2 {
            if try_stall_escalate_to_cloud(
                ctx,
                settings.cloud_outsourcing_policy,
                allow_web,
                &mut escalated_mid_turn,
                &last_user_text,
                &settings.fallback_chain,
                &mut active_model_id,
                &mut mode_phases,
                &mut fallback_from,
                "repeated identical tool calls",
            )
            .await
            {
                repeat_count = 0;
                consecutive_error_steps = 0;
                schema_repair_retries = 0;
                last_signature = None;
                let (et, sp, spcs) = build_loop_prompt_and_specs(&LoopPromptParams {
                    store: ctx.store,
                    workspace_root,
                    mode: current_mode,
                    model_id: &active_model_id,
                    active_plan: active_plan.as_ref(),
                    custom_sys_prompt: &custom_sys_prompt,
                    trust_ws_instructions,
                    is_scratchpad,
                    is_uni_active,
                    uni_course_name: uni_course_name.as_deref(),
                    settings: &settings,
                    allow_web,
                    allow_tools,
                    enabled_modules: &enabled_modules,
                    has_workspace,
                    mcp_specs: &mcp_specs,
                    runtime_spec: runtime_spec.as_ref(),
                    thinking_effort: &thinking_effort,
                    last_user_text: &last_user_text,
                    delegate_cloud_hint: delegate_cloud_hint.as_deref(),
                });
                enable_thinking = et;
                current_sys_prompt = sp;
                current_specs = spcs;
                history.push(ProviderMessage {
                    role: "user".into(),
                    content: "[System Escalation]: The local model stalled repeating identical tool calls. Continue on the cloud expert model cleanly from the observations above and finish the task.".into(),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                continue;
            }
            let summary_req = CompletionRequest {
                model_id: active_model_id.clone(),
                system_prompt: current_sys_prompt.clone(),
                messages: history.clone(),
                tools: Vec::new(),
                enable_thinking,
                max_tokens: 2048,
                temperature: 0.2,
            };
            if let Ok(Some(fin)) = complete_cancellable(ctx, summary_req).await {
                if !fin.content.trim().is_empty() {
                    final_content = fin.content;
                }
            }
            if final_content.trim().is_empty() {
                let (clean_repeat, _) = harness_providers::extract_think_tags(&resp.content);
                final_content = if !clean_repeat.trim().is_empty() {
                    clean_repeat
                } else if !collected_tools.is_empty() {
                    build_structured_work_summary(&collected_tools)
                } else {
                    "Paused agent loop: detected repeated identical tool calls. Please refine the prompt or switch to a larger model.".into()
                };
            }
            break;
        }

        history.push(ProviderMessage {
            role: "assistant".into(),
            content: resp.content.clone(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: resp.tool_calls.clone(),
            images: Vec::new(),
        });

        let mut paused_for_approval: Option<PendingToolApproval> = None;
        let mut step_executed_any = false;
        let mut step_all_errored = true;

        for tc in &resp.tool_calls {
            // -1. Reject undeclared tools or any tool call when tools are disabled for this turn/step
            if !allow_tools || !is_tool_declared(&tc.name, &current_specs) {
                step_executed_any = true;
                let msg = format!(
                    "Security Guard: tool '{}' is not enabled in the current mode or module configuration.",
                    tc.name
                );
                collected_tools.push(ToolCallRecord {
                    id: tc.id.clone(),
                    name: tc.name.clone(),
                    arguments_json: tc.arguments.to_string(),
                    status: "error".into(),
                    output: msg.clone(),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::HighRiskDestructive),
                    subagent_summary: None,
                    subagent_model: None,
                });
                history.push(ProviderMessage {
                    role: "tool".into(),
                    content: msg,
                    tool_call_id: Some(tc.id.clone()),
                    tool_name: Some(tc.name.clone()),
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                continue;
            }

            // 0. Intercept `switch_mode`
            if tc.name == "switch_mode" {
                let target_str = tc.arguments["target_mode"].as_str().unwrap_or("").trim();
                let Some(new_mode) = parse_target_mode(target_str) else {
                    step_executed_any = true;
                    let msg = if is_privacy_mode_keyword(target_str) {
                        "Permission denied: models cannot switch network privacy mode (Strict Local vs Hybrid). Only the user can change network privacy mode in the sidebar or Settings. `switch_mode` only changes work mode ('chat', 'plan', 'agent', 'orchestrator').".to_string()
                    } else {
                        format!(
                            "Invalid target_mode '{target_str}'. `switch_mode` only accepts work modes: 'chat', 'plan', 'agent', or 'orchestrator'."
                        )
                    };
                    collected_tools.push(ToolCallRecord {
                        id: tc.id.clone(),
                        name: tc.name.clone(),
                        arguments_json: tc.arguments.to_string(),
                        status: "error".into(),
                        output: msg.clone(),
                        diff: None,
                        file_path: None,
                        risk_tier: Some(RiskTier::SafeReadOnly),
                        subagent_summary: None,
                        subagent_model: None,
                    });
                    history.push(ProviderMessage {
                        role: "tool".into(),
                        content: msg,
                        tool_call_id: Some(tc.id.clone()),
                        tool_name: Some(tc.name.clone()),
                        tool_calls: Vec::new(),
                        images: Vec::new(),
                    });
                    continue;
                };
                let reason = tc.arguments["reason"]
                    .as_str()
                    .unwrap_or("Switching mode to fulfill task")
                    .to_string();

                if !has_workspace && new_mode != AgentMode::Chat {
                    step_executed_any = true;
                    let msg = "Cannot switch into a workspace mode because this is a standalone one-off conversation with no project folder attached. Do not run workspace or shell tools; answer directly or advise the user to open a project folder in the left sidebar.";
                    collected_tools.push(ToolCallRecord {
                        id: tc.id.clone(),
                        name: tc.name.clone(),
                        arguments_json: tc.arguments.to_string(),
                        status: "error".into(),
                        output: msg.into(),
                        diff: None,
                        file_path: None,
                        risk_tier: Some(RiskTier::SafeReadOnly),
                        subagent_summary: None,
                        subagent_model: None,
                    });
                    history.push(ProviderMessage {
                        role: "tool".into(),
                        content: msg.into(),
                        tool_call_id: Some(tc.id.clone()),
                        tool_name: Some(tc.name.clone()),
                        tool_calls: Vec::new(),
                        images: Vec::new(),
                    });
                    continue;
                }

                step_executed_any = true;
                step_all_errored = false;
                current_mode = new_mode;
                let (et, sp, spcs) = build_loop_prompt_and_specs(&LoopPromptParams {
                    store: ctx.store,
                    workspace_root,
                    mode: current_mode,
                    model_id: &active_model_id,
                    active_plan: active_plan.as_ref(),
                    custom_sys_prompt: &custom_sys_prompt,
                    trust_ws_instructions,
                    is_scratchpad,
                    is_uni_active,
                    uni_course_name: uni_course_name.as_deref(),
                    settings: &settings,
                    allow_web,
                    allow_tools,
                    enabled_modules: &enabled_modules,
                    has_workspace,
                    mcp_specs: &mcp_specs,
                    runtime_spec: runtime_spec.as_ref(),
                    thinking_effort: &thinking_effort,
                    last_user_text: &last_user_text,
                    delegate_cloud_hint: delegate_cloud_hint.as_deref(),
                });
                enable_thinking = et;
                current_sys_prompt = sp;
                current_specs = spcs;

                let _ = ctx
                    .store
                    .update(|s| {
                        if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                            sess.mode = current_mode;
                            sess.updated_at = Utc::now();
                        }
                    })
                    .await;

                let phase_label = format!("mode → {}", mode_label(current_mode));
                let out_msg = format!("Switched mode to {:?}: {reason}", current_mode);
                mode_phases.push(OrchestratorPhaseRecord {
                    phase: phase_label,
                    model_id: model_id.to_string(),
                    summary: reason,
                    latency_ms: resp.latency_ms,
                    tokens: resp.prompt_tokens + resp.completion_tokens,
                });
                collected_tools.push(ToolCallRecord {
                    id: tc.id.clone(),
                    name: tc.name.clone(),
                    arguments_json: tc.arguments.to_string(),
                    status: "completed".into(),
                    output: out_msg,
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });
                let canon_label = mode_label(current_mode);
                history.push(ProviderMessage {
                    role: "tool".into(),
                    content: format!(
                        "Work mode switched to '{canon_label}'. Tools for {canon_label} mode are now active; proceed with the task."
                    ),
                    tool_call_id: Some(tc.id.clone()),
                    tool_name: Some(tc.name.clone()),
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                continue;
            }

            // 0b. Intercept `write_artifact`
            if tc.name == "write_artifact" {
                let (rec, msg_txt) = upsert_artifact_from_tool(ctx.store, session_id, tc).await;
                if let Some(art_id) = msg_txt.split("id=").nth(1).and_then(|s| s.strip_suffix(").")) {
                    last_artifact_id = Some(art_id.to_string());
                }
                step_executed_any = true;
                if rec.status != "error" {
                    step_all_errored = false;
                }
                collected_tools.push(rec);
                history.push(ProviderMessage {
                    role: "tool".into(),
                    content: msg_txt,
                    tool_call_id: Some(tc.id.clone()),
                    tool_name: Some(tc.name.clone()),
                    tool_calls: Vec::new(),
                    images: Vec::new(),
                });
                continue;
            }

            // 1. Intercept `submit_plan`
            if tc.name == "submit_plan" {
                let plan = build_plan_artifact(model_id, &tc.arguments);
                let plan_art_id = upsert_session_artifact(
                    ctx.store,
                    session_id,
                    &plan.title,
                    "plan",
                    &plan.markdown,
                )
                .await
                .ok()
                .map(|a| a.id);
                let plan_summary = if resp.content.trim().is_empty() {
                    format!("Submitted implementation plan **{}** for review.", plan.title)
                } else {
                    resp.content.clone()
                };
                collected_tools.push(ToolCallRecord {
                    id: tc.id.clone(),
                    name: tc.name.clone(),
                    arguments_json: tc.arguments.to_string(),
                    status: "completed".into(),
                    output: format!("Plan '{}' awaits user review.", plan.title),
                    diff: None,
                    file_path: None,
                    risk_tier: Some(RiskTier::SafeReadOnly),
                    subagent_summary: None,
                    subagent_model: None,
                });

                let msg = ChatMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content: plan_summary,
                    thinking: if accumulated_thoughts.is_empty() {
                        None
                    } else {
                        Some(accumulated_thoughts.join("\n\n"))
                    },
                    model_id: Some(model_id.to_string()),
                    latency_ms: Some(total_latency),
                    prompt_tokens: Some(total_prompt),
                    completion_tokens: Some(total_completion),
                    tool_calls: collected_tools,
                    compare_partner: None,
                    checkpoint_id: None,
                    plan_artifact: Some(plan.clone()),
                    orchestrator_phases: mode_phases,
                    attached_files: Vec::new(),
                    attachments: Vec::new(),
                    artifact_id: plan_art_id.or(last_artifact_id),
                    fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
                    fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
                    created_at: Utc::now(),
                };

                let updated = ctx
                    .store
                    .update(|s| {
                        if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                            sess.active_plan = Some(plan);
                            sess.messages.push(msg);
                            sess.updated_at = Utc::now();
                            return Some(sess.clone());
                        }
                        None
                    })
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
                return Ok(updated);
            }

            // 2. Intercept `ask_user`
            if tc.name == "ask_user" {
                let snap_hist = snapshot_history_for_paused_tool(&history, &tc.id);
                let history_json = serde_json::to_string(&snap_hist)?;
                let pq = build_pending_user_question(
                    &tc.id,
                    &tc.arguments,
                    model_id,
                    history_json,
                    step,
                );
                let question = pq.question.clone();

                let msg = ChatMessage {
                    id: Uuid::new_v4().to_string(),
                    role: "assistant".into(),
                    content: if resp.content.trim().is_empty() {
                        format!("Clarification needed: {question}")
                    } else {
                        resp.content
                    },
                    thinking: if accumulated_thoughts.is_empty() {
                        None
                    } else {
                        Some(accumulated_thoughts.join("\n\n"))
                    },
                    model_id: Some(model_id.to_string()),
                    latency_ms: Some(total_latency),
                    prompt_tokens: Some(total_prompt),
                    completion_tokens: Some(total_completion),
                    tool_calls: collected_tools,
                    compare_partner: None,
                    checkpoint_id: None,
                    plan_artifact: None,
                    orchestrator_phases: mode_phases,
                    attached_files: Vec::new(),
                    attachments: Vec::new(),
                    artifact_id: last_artifact_id,
                    fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
                    fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
                    created_at: Utc::now(),
                };

                let updated = ctx
                    .store
                    .update(|s| {
                        if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                            sess.pending_question = Some(pq);
                            sess.messages.push(msg);
                            sess.updated_at = Utc::now();
                            return Some(sess.clone());
                        }
                        None
                    })
                    .await?
                    .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
                return Ok(updated);
            }

            // 3. Intercept `delegate_research`
            if tc.name == "delegate_research" {
                let (rec, tool_msg, phase) = handle_delegate_research_tool(
                    ctx,
                    session_id,
                    workspace_root,
                    &active_model_id,
                    tc,
                )
                .await;
                step_executed_any = true;
                if rec.status != "error" {
                    step_all_errored = false;
                }
                collected_tools.push(rec);
                mode_phases.push(phase);
                history.push(tool_msg);
                continue;
            }

            // 3a. Intercept `delegate_expert`
            if tc.name == "delegate_expert" {
                let (rec, tool_msg, phase) = handle_delegate_expert_tool(
                    ctx,
                    session_id,
                    workspace_root,
                    &active_model_id,
                    tc,
                )
                .await;
                step_executed_any = true;
                if rec.status != "error" {
                    step_all_errored = false;
                }
                collected_tools.push(rec);
                mode_phases.push(phase);
                history.push(tool_msg);
                continue;
            }

            // 3b. Intercept `delegate_vision`
            if tc.name == "delegate_vision" {
                let (rec, tool_msg, phase) =
                    handle_delegate_vision_tool(ctx, session_id, workspace_root, tc).await;
                step_executed_any = true;
                if rec.status != "error" {
                    step_all_errored = false;
                }
                collected_tools.push(rec);
                mode_phases.push(phase);
                history.push(tool_msg);
                continue;
            }

            // 4. Smart Risk-Tier Classification (including live MCP tools & Cloud Secret Guard)
            let is_cloud_model = !active_model_id.starts_with("local::");
            let (risk_tier, risk_reason) = if tc.name.starts_with("mcp__") {
                let is_ro = mcp_tools
                    .iter()
                    .find(|m| m.namespaced_name == tc.name)
                    .map(|m| m.read_only)
                    .unwrap_or(false);
                if is_ro {
                    (RiskTier::SafeReadOnly, "Read-only MCP tool".into())
                } else {
                    (
                        RiskTier::WorkspaceMutation,
                        "External MCP tool with potential side effects".into(),
                    )
                }
            } else {
                classify_tool_risk_with_context(&tc.name, &tc.arguments, is_cloud_model)
            };
            let needs_approval = match risk_tier {
                RiskTier::SafeReadOnly => false,
                RiskTier::HighRiskDestructive => true,
                RiskTier::WorkspaceMutation => match tc.name.as_str() {
                    "write_file" | "edit_file" => !(settings.auto_approve_edits || has_approved_plan),
                    "run_command" | "verify_workspace" => {
                        is_scratchpad || !settings.auto_approve_commands
                    }
                    name if name.starts_with("mcp__") => !settings.auto_approve_commands,
                    _ => false,
                },
            };

            if needs_approval {
                let snap_hist = snapshot_history_for_paused_tool(&history, &tc.id);
                let history_json = serde_json::to_string(&snap_hist)?;
                paused_for_approval = Some(build_pending_tool_approval(
                    workspace_root,
                    &tc.id,
                    &tc.name,
                    &tc.arguments,
                    risk_tier,
                    &risk_reason,
                    &active_model_id,
                    history_json,
                    step,
                ));
                break;
            }

            let intent_detail = describe_tool_intent_short(&tc.name, &tc.arguments);
            ctx.store
                .set_activity_stream(
                    Some(session_id),
                    "tool",
                    &format!("Running: {intent_detail}..."),
                    step + 1,
                    max_steps,
                    &active_model_id,
                    &accumulated_thoughts.join("\n\n"),
                    &final_content,
                    &collected_tools,
                )
                .await;

            let mut exec_res = execute_tool_with_checkpoint(
                ctx,
                session_id,
                &checkpoint_id,
                &checkpoint_title,
                &tc.arguments,
                workspace_root,
                &settings.api_keys.brave_search_api_key,
                &tc.name,
                is_cloud_model,
            )
            .await;

            if (tc.name == "write_file" || tc.name == "edit_file") && !exec_res.is_error {
                produced_checkpoint = true;
            }

            // Self-correction hint when verification/command fails (skip when blocked by missing workspace / sandbox)
            let is_env_block = exec_res.output.contains("No project workspace")
                || exec_res.output.contains("No valid project workspace")
                || exec_res.output.contains("Sandbox policy blocked")
                || exec_res.output.contains("os error 123");
            if (tc.name == "verify_workspace" || tc.name == "run_command")
                && exec_res.is_error
                && !is_env_block
                && self_correction_retries < 2
            {
                self_correction_retries += 1;
                exec_res.output.push_str(&format!(
                    "\n\n[Auto-Verify Notice (retry {self_correction_retries}/2): inspect the error above, fix the issue in the workspace, and re-run verification.]"
                ));
            } else if exec_res.is_error
                && active_model_id.starts_with("local::")
                && schema_repair_retries < 2
            {
                if let Some(spec) = current_specs.iter().find(|s| s.name == tc.name) {
                    let missing_required = spec
                        .parameters_schema
                        .get("required")
                        .and_then(|r| r.as_array())
                        .is_some_and(|req| {
                            req.iter().any(|k| {
                                k.as_str()
                                    .is_some_and(|key| tc.arguments.get(key).is_none())
                            })
                        });
                    let low_err = exec_res.output.to_ascii_lowercase();
                    if missing_required
                        || low_err.contains("missing ")
                        || low_err.contains("required")
                        || low_err.contains("invalid argument")
                    {
                        schema_repair_retries += 1;
                        exec_res.output.push_str(&format!(
                            "\n\n[Schema Repair Hint ({schema_repair_retries}/2): Retry `{}` with valid JSON matching schema: {}]",
                            tc.name, spec.parameters_schema
                        ));
                    }
                }
            }

            step_executed_any = true;
            if !exec_res.is_error {
                step_all_errored = false;
            }

            collected_tools.push(ToolCallRecord {
                id: tc.id.clone(),
                name: tc.name.clone(),
                arguments_json: tc.arguments.to_string(),
                status: if exec_res.is_error {
                    "error".into()
                } else {
                    "completed".into()
                },
                output: exec_res.output.clone(),
                diff: exec_res.diff.clone(),
                file_path: exec_res.file_path.clone(),
                risk_tier: Some(risk_tier),
                subagent_summary: None,
                subagent_model: None,
            });

            history.push(ProviderMessage {
                role: "tool".into(),
                content: exec_res.output,
                tool_call_id: Some(tc.id.clone()),
                tool_name: Some(tc.name.clone()),
                tool_calls: Vec::new(),
                images: Vec::new(),
            });
            ctx.store
                .set_activity_stream(
                    Some(session_id),
                    "tool",
                    &format!("Finished tool `{}`", tc.name),
                    step + 1,
                    max_steps,
                    model_id,
                    &accumulated_thoughts.join("\n\n"),
                    &final_content,
                    &collected_tools,
                )
                .await;
        }

        if let Some(pending) = paused_for_approval {
            let partial_msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".into(),
                content: if resp.content.trim().is_empty() {
                    format!("Waiting for your review to execute `{}`.", pending.tool_name)
                } else {
                    resp.content
                },
                thinking: if accumulated_thoughts.is_empty() {
                    None
                } else {
                    Some(accumulated_thoughts.join("\n\n"))
                },
                model_id: Some(active_model_id.clone()),
                latency_ms: Some(total_latency),
                prompt_tokens: Some(total_prompt),
                completion_tokens: Some(total_completion),
                tool_calls: collected_tools,
                compare_partner: None,
                checkpoint_id: if produced_checkpoint {
                    Some(checkpoint_id)
                } else {
                    None
                },
                plan_artifact: None,
                orchestrator_phases: mode_phases.clone(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: last_artifact_id,
                fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
                fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
                created_at: Utc::now(),
            };

            let updated = ctx
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.messages.push(partial_msg);
                        sess.pending_approval = Some(pending);
                        sess.updated_at = Utc::now();
                        return Some(sess.clone());
                    }
                    None
                })
                .await?
                .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
            return Ok(updated);
        }

        if step_executed_any && step_all_errored {
            consecutive_error_steps += 1;
        } else if step_executed_any {
            consecutive_error_steps = 0;
        }
        if consecutive_error_steps >= 2
            && step + 1 < max_steps
            && try_stall_escalate_to_cloud(
                ctx,
                settings.cloud_outsourcing_policy,
                allow_web,
                &mut escalated_mid_turn,
                &last_user_text,
                &settings.fallback_chain,
                &mut active_model_id,
                &mut mode_phases,
                &mut fallback_from,
                "consecutive tool errors",
            )
            .await
        {
            repeat_count = 0;
            consecutive_error_steps = 0;
            schema_repair_retries = 0;
            last_signature = None;
            let (et, sp, spcs) = build_loop_prompt_and_specs(&LoopPromptParams {
                store: ctx.store,
                workspace_root,
                mode: current_mode,
                model_id: &active_model_id,
                active_plan: active_plan.as_ref(),
                custom_sys_prompt: &custom_sys_prompt,
                trust_ws_instructions,
                is_scratchpad,
                is_uni_active,
                uni_course_name: uni_course_name.as_deref(),
                settings: &settings,
                allow_web,
                allow_tools,
                enabled_modules: &enabled_modules,
                has_workspace,
                mcp_specs: &mcp_specs,
                runtime_spec: runtime_spec.as_ref(),
                thinking_effort: &thinking_effort,
                last_user_text: &last_user_text,
                delegate_cloud_hint: delegate_cloud_hint.as_deref(),
            });
            enable_thinking = et;
            current_sys_prompt = sp;
            current_specs = spcs;
            history.push(ProviderMessage {
                role: "user".into(),
                content: "[System Escalation]: The local model hit consecutive tool errors. Continue on the cloud expert model cleanly from the tool outputs above and finish the task.".into(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: Vec::new(),
                images: Vec::new(),
            });
            continue;
        }
        if consecutive_error_steps >= 3 {
            let summary_req = CompletionRequest {
                model_id: active_model_id.clone(),
                system_prompt: current_sys_prompt.clone(),
                messages: history.clone(),
                tools: Vec::new(),
                enable_thinking,
                max_tokens: 2048,
                temperature: 0.2,
            };
            if let Ok(Some(fin)) = complete_cancellable(ctx, summary_req).await {
                if !fin.content.trim().is_empty() {
                    final_content = fin.content;
                }
            }
            if final_content.trim().is_empty() {
                final_content = "Stopped retrying after 3 consecutive failing tool steps. Inspect the tool errors above or attach a valid project workspace.".into();
            }
            break;
        }

        if step == max_steps - 1 {
            let pq = build_step_contingent_question(
                max_steps,
                &active_model_id,
                serde_json::to_string(&history)?,
                step,
            );
            let pause_msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".into(),
                content: if final_content.trim().is_empty() {
                    format!(
                        "Paused after {max_steps} autonomous steps — select additional step contingent below to continue the workload."
                    )
                } else {
                    format!(
                        "{final_content}\n\nPaused after {max_steps} autonomous steps — select additional step contingent below to continue the workload."
                    )
                },
                thinking: if accumulated_thoughts.is_empty() {
                    None
                } else {
                    Some(accumulated_thoughts.join("\n\n"))
                },
                model_id: Some(active_model_id.clone()),
                latency_ms: Some(total_latency),
                prompt_tokens: Some(total_prompt),
                completion_tokens: Some(total_completion),
                tool_calls: collected_tools,
                compare_partner: None,
                checkpoint_id: if produced_checkpoint {
                    Some(checkpoint_id)
                } else {
                    None
                },
                plan_artifact: None,
                orchestrator_phases: mode_phases,
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: last_artifact_id,
                fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
                fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
                created_at: Utc::now(),
            };
            let updated = ctx
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.pending_question = Some(pq);
                        sess.messages.push(pause_msg);
                        sess.updated_at = Utc::now();
                        return Some(sess.clone());
                    }
                    None
                })
                .await?
                .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
            return Ok(updated);
        }
    }

    if !collected_tools.is_empty() && final_content.trim().is_empty() && !ctx.store.is_aborted() {
        ctx.store
            .set_activity_stream(
                Some(session_id),
                "summarizing",
                "Writing concise summary of work & reasoning...",
                max_steps,
                max_steps,
                &active_model_id,
                &accumulated_thoughts.join("\n\n"),
                "",
                &collected_tools,
            )
            .await;
        history.push(ProviderMessage {
            role: "user".into(),
            content: "All tool steps above are complete. Write a concise, structured Markdown summary for the user covering:\n1. **What Was Done** (referencing inspected/modified file paths and symbols in backticks)\n2. **Reasoning & Key Decisions** (why changes were made or what root cause was found)\n3. **Verification & Status**.\nDo not output `<think>` tags or raw internal monologue.".into(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        });
        let summary_req = CompletionRequest {
            model_id: active_model_id.clone(),
            system_prompt: current_sys_prompt.clone(),
            messages: history.clone(),
            tools: Vec::new(),
            enable_thinking: false,
            max_tokens: 1536,
            temperature: 0.2,
        };
        if let Ok(Some(fin)) = complete_cancellable(ctx, summary_req).await {
            total_prompt += fin.prompt_tokens;
            total_completion += fin.completion_tokens;
            total_latency += fin.latency_ms;
            let (clean_fin, leaked) = harness_providers::extract_think_tags(&fin.content);
            if let Some(th) = fin.thinking.or(leaked) {
                let trimmed_th = th.trim();
                if !trimmed_th.is_empty() {
                    accumulated_thoughts.push(format!("[Step Summary · Thought]\n{trimmed_th}"));
                }
            }
            if !clean_fin.trim().is_empty() {
                final_content = clean_fin;
            }
        }
        if final_content.trim().is_empty() {
            final_content = build_structured_work_summary(&collected_tools);
        }
    }

    let mut fallback_plan: Option<PlanArtifact> = None;
    if current_mode == AgentMode::Plan
        && !ctx.store.is_aborted()
        && !final_content.trim().is_empty()
    {
        if let Some(parsed) = try_parse_inline_submit_plan(&active_model_id, &final_content) {
            final_content = sanitize_plan_markdown(&final_content);
            if final_content.trim().is_empty() {
                final_content =
                    format!("Submitted implementation plan **{}** for review.", parsed.title);
            }
            if let Ok(art) = upsert_session_artifact(
                ctx.store,
                session_id,
                &parsed.title,
                "plan",
                &parsed.markdown,
            )
            .await
            {
                last_artifact_id = Some(art.id);
            }
            fallback_plan = Some(parsed);
        } else if final_content.lines().count() >= 4
            || final_content.contains("##")
            || final_content.contains("1.")
        {
            final_content = sanitize_plan_markdown(&final_content);
            if !final_content.trim().is_empty() {
                let plan = build_fallback_plan_from_notes(
                    &active_model_id,
                    "Implementation Plan",
                    &final_content,
                    PlanStatus::AwaitingReview,
                );
                if let Ok(art) = upsert_session_artifact(
                    ctx.store,
                    session_id,
                    &plan.title,
                    "plan",
                    &plan.markdown,
                )
                .await
                {
                    last_artifact_id = Some(art.id);
                }
                fallback_plan = Some(plan);
            }
        }
    }

    let assistant_msg = ChatMessage {
        id: Uuid::new_v4().to_string(),
        role: "assistant".into(),
        content: final_content,
        thinking: if accumulated_thoughts.is_empty() {
            None
        } else {
            Some(accumulated_thoughts.join("\n\n"))
        },
        model_id: Some(active_model_id),
        latency_ms: Some(total_latency),
        prompt_tokens: Some(total_prompt),
        completion_tokens: Some(total_completion),
        tool_calls: collected_tools,
        compare_partner: None,
        checkpoint_id: if produced_checkpoint {
            Some(checkpoint_id)
        } else {
            None
        },
        plan_artifact: fallback_plan.clone(),
        orchestrator_phases: mode_phases,
        attached_files: Vec::new(),
        attachments: Vec::new(),
        artifact_id: last_artifact_id,
        fallback_from_model_id: fallback_from.as_ref().map(|(m, _)| m.clone()),
        fallback_reason: fallback_from.as_ref().map(|(_, r)| r.clone()),
        created_at: Utc::now(),
    };

    let updated = ctx
        .store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(ref fp) = fallback_plan {
                    sess.active_plan = Some(fp.clone());
                }
                sess.messages.push(assistant_msg);
                sess.updated_at = Utc::now();
                return Some(sess.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;

    Ok(updated)
}

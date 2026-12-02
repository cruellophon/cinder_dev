use crate::agent_loop::run_agent_loop;
use crate::compaction::{
    compact_provider_history_in_place, compact_session_context_with_llm,
    estimate_provider_history_chars, truncate_middle_utf8,
};
use crate::orchestrator::{resolve_reachable_model, run_orchestrator_turn};
use crate::router::evaluate_pre_turn_cloud_routing;
use crate::rules::{
    build_system_prompt, classify_auto_posture, load_workspace_rules, mode_label,
    resolve_session_workspace_root, save_workspace_rules,
};
use crate::skills::expand_slash_skill_with_global;
use crate::tool_dispatch::{
    execute_tool_with_checkpoint, extract_attachment_context_and_media, strip_data_url_prefix,
};
use crate::{upsert_session_artifact, HarnessContext};
use chrono::Utc;
use harness_net::PrivacyMode;
use harness_providers::{complete, CompletionRequest, ProviderMessage};
use harness_store::{
    AgentMode, ChatMessage, CompareResult, FallbackPolicy, MediaAttachment,
    OrchestratorPhaseRecord, PendingUserQuestion, RiskTier, Session, ToolCallRecord,
};
use harness_tools::ToolExecutionResult;
use serde_json::Value;
use std::path::Path;
use uuid::Uuid;

#[allow(clippy::too_many_arguments)]
pub async fn run_turn(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    user_text: &str,
    mode: AgentMode,
    model_id: &str,
    compare_model_b: Option<&str>,
    attached_files: Vec<String>,
    attachments: Vec<MediaAttachment>,
) -> anyhow::Result<Session> {
    run_turn_with_routing(
        ctx,
        session_id,
        user_text,
        mode,
        model_id,
        compare_model_b,
        attached_files,
        attachments,
        true,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub async fn run_turn_with_routing(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    user_text: &str,
    mode: AgentMode,
    model_id: &str,
    compare_model_b: Option<&str>,
    attached_files: Vec<String>,
    attachments: Vec<MediaAttachment>,
    allow_auto_outsource: bool,
) -> anyhow::Result<Session> {
    ctx.store.clear_abort();
    let trimmed_cmd = user_text.trim();
    if trimmed_cmd.eq_ignore_ascii_case("/compact") {
        return compact_session_context_with_llm(ctx, session_id, model_id).await;
    }

    let snapshot = ctx.store.snapshot().await;
    let sess_ref = snapshot.sessions.iter().find(|s| s.id == session_id);
    let workspace_path = sess_ref
        .map(|s| s.workspace_path.clone())
        .unwrap_or_else(|| snapshot.settings.active_workspace_path.clone());
    let active_plan = sess_ref.and_then(|s| s.active_plan.clone());

    // Persist `/learn <rule>` into `.cinder/rules.md` automatically when attached to a project
    if !workspace_path.trim().is_empty() {
        if let Some(rule_rest) = trimmed_cmd
            .strip_prefix("/learn ")
            .or_else(|| trimmed_cmd.strip_prefix("/LEARN "))
        {
            let rule_clean = rule_rest.trim();
            if !rule_clean.is_empty() {
                let mut rules = load_workspace_rules(Path::new(&workspace_path));
                if !rules.ends_with('\n') && !rules.is_empty() {
                    rules.push('\n');
                }
                rules.push_str(&format!("- {rule_clean}\n"));
                if save_workspace_rules(Path::new(&workspace_path), &rules).is_ok() {
                    let ws_for_trust = workspace_path.clone();
                    let _ = ctx
                        .store
                        .update(|s| {
                            s.settings.trust_workspace(Path::new(&ws_for_trust));
                        })
                        .await;
                }
            }
        }
    }

    let configured_steps = snapshot
        .settings
        .orchestrator
        .max_autonomous_steps
        .clamp(2, 64);
    let max_steps = if trimmed_cmd.starts_with("/goal ") || trimmed_cmd.eq_ignore_ascii_case("/goal")
    {
        configured_steps.max(16)
    } else {
        configured_steps
    };
    let effort_override = if trimmed_cmd.starts_with("/boost ")
        || trimmed_cmd.eq_ignore_ascii_case("/boost")
    {
        Some("deep".to_string())
    } else {
        None
    };

    let global_skills_dir = ctx.store.paths().skills_dir();
    let (expanded_text, skill_mode) = expand_slash_skill_with_global(
        Path::new(&workspace_path),
        Some(&global_skills_dir),
        user_text,
    );
    let effective_mode = skill_mode.unwrap_or(mode);
    let (effective_ws_root, is_scratchpad) =
        resolve_session_workspace_root(ctx.store, session_id, &workspace_path);
    let allow_multimodal_pdf = ctx.gate.mode() == PrivacyMode::Hybrid;
    let extracted_att = extract_attachment_context_and_media(
        &effective_ws_root,
        &attached_files,
        &attachments,
        allow_multimodal_pdf,
    );
    let mut effective_attached_names = attached_files.clone();
    for att in &attachments {
        if !effective_attached_names.iter().any(|f| f == &att.name) {
            effective_attached_names.push(att.name.clone());
        }
    }
    let prompt_images = extracted_att.media_parts;
    let prompt_with_context = if extracted_att.context_prefix.is_empty() {
        expanded_text.clone()
    } else {
        format!("{}{expanded_text}", extracted_att.context_prefix)
    };

    let user_msg = ChatMessage {
        id: Uuid::new_v4().to_string(),
        role: "user".into(),
        content: user_text.to_string(),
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
        attached_files: attached_files.clone(),
        attachments: attachments.clone(),
        artifact_id: None,
        fallback_from_model_id: None,
        fallback_reason: None,
        created_at: Utc::now(),
    };

    let history_msgs: Vec<ProviderMessage> = ctx
        .store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                sess.mode = effective_mode;
                sess.pending_approval = None;
                sess.pending_question = None;
                sess.pending_fallback = None;
                if sess.messages.is_empty() && !user_text.trim().is_empty() {
                    let trimmed: String = user_text.trim().chars().take(42).collect();
                    sess.title = trimmed;
                }
                sess.messages.push(user_msg);
                sess.updated_at = Utc::now();

                let len = sess.messages.len();
                let start = len.saturating_sub(16);
                let tail_slice = &sess.messages[start..];
                let tail_len = tail_slice.len();
                tail_slice
                    .iter()
                    .enumerate()
                    .map(|(idx, m)| {
                        let is_last = idx + 1 == tail_len;
                        let keep_images = idx + 2 >= tail_len;
                        let content = if is_last {
                            prompt_with_context.clone()
                        } else {
                            m.content.clone()
                        };
                        let imgs = if !keep_images {
                            Vec::new()
                        } else if is_last {
                            prompt_images.clone()
                        } else {
                            m.attachments
                                .iter()
                                .filter(|a| a.mime_type.starts_with("image/"))
                                .filter_map(|a| {
                                    a.data_base64
                                        .as_deref()
                                        .map(|b| (a.mime_type.clone(), strip_data_url_prefix(b).to_string()))
                                })
                                .collect()
                        };
                        ProviderMessage {
                            role: if m.role == "assistant" {
                                "assistant".into()
                            } else {
                                "user".into()
                            },
                            content,
                            tool_call_id: None,
                            tool_name: None,
                            tool_calls: Vec::new(),
                            images: imgs,
                        }
                    })
                    .collect()
            } else {
                vec![ProviderMessage {
                    role: "user".into(),
                    content: prompt_with_context.clone(),
                    tool_call_id: None,
                    tool_name: None,
                    tool_calls: Vec::new(),
                    images: prompt_images.clone(),
                }]
            }
        })
        .await?;

    ctx.store
        .set_activity_stream(
            Some(session_id),
            "thinking",
            &format!("Connecting to {model_id}..."),
            1,
            max_steps,
            model_id,
            "",
            "",
            &[],
        )
        .await;

    if effective_mode == AgentMode::Orchestrator {
        let res = run_orchestrator_turn(
            ctx,
            session_id,
            &effective_ws_root,
            &prompt_with_context,
            history_msgs,
            attached_files,
        )
        .await;
        ctx.store.clear_activity().await;
        return res;
    }

    let effective_policy = if !snapshot.settings.auto_switch_models {
        FallbackPolicy::Strict
    } else {
        snapshot.settings.fallback_policy
    };
    let should_preresolve = model_id.trim().is_empty()
        || (ctx.gate.mode() == PrivacyMode::StrictLocal && !model_id.starts_with("local::"))
        || effective_policy == FallbackPolicy::AutoChain;
    let resolved_model = if should_preresolve {
        resolve_reachable_model(ctx, model_id, &snapshot.settings.active_model_id)
            .await
            .unwrap_or_else(|_| model_id.to_string())
    } else {
        model_id.to_string()
    };
    let mut mode_phases: Vec<OrchestratorPhaseRecord> = Vec::new();
    let mut initial_fallback = if resolved_model != model_id {
        mode_phases.push(OrchestratorPhaseRecord {
            phase: "fallback".into(),
            model_id: resolved_model.clone(),
            summary: format!("Turn-scoped fallback: '{model_id}' unreachable — used '{resolved_model}'"),
            latency_ms: 0,
            tokens: 0,
        });
        Some((
            model_id.to_string(),
            "selected model unreachable".to_string(),
        ))
    } else {
        None
    };
    if let Some(ref checklist_md) = extracted_att.uni_sheet_checklist_md {
        let _ = upsert_session_artifact(
            ctx.store,
            session_id,
            "Exercise Sheet Checklist",
            "task_list",
            checklist_md,
        )
        .await;
    }

    let (catalog, quotas) = ctx.store.build_cloud_catalog_and_quotas().await;
    let (sess_est_usd, sess_total_tokens) = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .map(|sess| {
            let mut cost = 0.0_f64;
            let mut toks = 0_u64;
            for m in &sess.messages {
                let p_tok = m.prompt_tokens.unwrap_or(0);
                let c_tok = m.completion_tokens.unwrap_or(0);
                toks = toks.saturating_add(p_tok).saturating_add(c_tok);
                if let Some(mid) = m.model_id.as_deref() {
                    if let Some(entry) = catalog.iter().find(|c| c.id == mid) {
                        if let Some(pp) = entry.prompt_price_per_token {
                            cost += (p_tok as f64) * pp;
                        }
                        if let Some(cp) = entry.completion_price_per_token {
                            cost += (c_tok as f64) * cp;
                        }
                    }
                }
            }
            (cost, toks)
        })
        .unwrap_or((0.0, 0));

    let hard_cap_hit = snapshot
        .settings
        .hard_budget_cap_usd
        .is_some_and(|cap| cap > 0.0 && sess_est_usd >= cap);
    let token_budget_hit = snapshot
        .settings
        .session_token_budget
        .is_some_and(|cap| cap > 0 && sess_total_tokens >= cap);

    let mut active_turn_model = resolved_model;
    if hard_cap_hit {
        let active_is_paid = catalog
            .iter()
            .find(|c| c.id == active_turn_model)
            .is_some_and(|c| c.is_paid_model());
        if active_is_paid {
            let cap = snapshot.settings.hard_budget_cap_usd.unwrap_or(0.0);
            ctx.store.clear_activity().await;
            anyhow::bail!(
                "Session hard spend cap (${cap:.2}) reached (estimated spend ${sess_est_usd:.4}). Switch to a local or free model, raise the cap in Settings → Models, or start a new chat."
            );
        }
    }

    if allow_auto_outsource
        && effective_mode != AgentMode::Compare
        && !hard_cap_hit
        && !token_budget_hit
    {
        let free_only = snapshot.settings.outsource_free_only;
        let outsource_catalog: Vec<_> = if free_only {
            catalog
                .iter()
                .filter(|c| !c.is_paid_model())
                .cloned()
                .collect()
        } else {
            catalog.clone()
        };
        if let Some(mut decision) = evaluate_pre_turn_cloud_routing(
            ctx.gate.mode(),
            snapshot.settings.cloud_outsourcing_policy,
            &active_turn_model,
            &expanded_text,
            prompt_with_context.len(),
            &effective_attached_names,
            extracted_att.needs_multimodal_pdf,
            &outsource_catalog,
            &quotas,
            &snapshot.settings.fallback_chain,
        ) {
            let pinned_outsource = snapshot.settings.orchestrator.outsource_model_id.trim();
            if !pinned_outsource.is_empty()
                && !pinned_outsource.eq_ignore_ascii_case("auto")
                && outsource_catalog
                    .iter()
                    .any(|c| c.id == pinned_outsource && c.reachable)
            {
                decision.target_model_id = pinned_outsource.to_string();
            }
            let prev = active_turn_model.clone();
            active_turn_model = decision.target_model_id;
            tracing::info!(
                from = %prev,
                to = %active_turn_model,
                reason = %decision.reason,
                "Pre-turn auto-outsourced local turn to cloud"
            );
            mode_phases.push(OrchestratorPhaseRecord {
                phase: "auto-outsource".into(),
                model_id: active_turn_model.clone(),
                summary: format!("Auto-outsourced to {} ({})", active_turn_model, decision.reason),
                latency_ms: 0,
                tokens: 0,
            });
            if initial_fallback.is_none() {
                initial_fallback = Some((prev, format!("Auto-outsourced: {}", decision.reason)));
            }
        }
    }
    let model_id = active_turn_model.as_str();

    if effective_mode == AgentMode::Compare {
        let model_b = compare_model_b.unwrap_or(&snapshot.settings.compare_model_b_id);
        let resolved_b = resolve_reachable_model(ctx, model_b, model_id)
            .await
            .unwrap_or_else(|_| model_b.to_string());
        let trust_ws = snapshot.settings.is_workspace_trusted(Path::new(&workspace_path));
        return run_compare_turn(
            ctx,
            session_id,
            &workspace_path,
            history_msgs,
            model_id,
            &resolved_b,
            &snapshot.settings.ui.custom_system_prompt,
            trust_ws,
        )
        .await;
    }

    let initial_loop_mode = if effective_mode == AgentMode::Auto {
        let (posture, reason) = classify_auto_posture(
            &expanded_text,
            &effective_attached_names,
            active_plan.as_ref(),
        );
        let phase_lbl = if is_scratchpad {
            format!("auto → {} (scratchpad)", mode_label(posture))
        } else {
            format!("auto → {}", mode_label(posture))
        };
        mode_phases.push(OrchestratorPhaseRecord {
            phase: phase_lbl,
            model_id: model_id.to_string(),
            summary: reason.into(),
            latency_ms: 0,
            tokens: 0,
        });
        posture
    } else {
        effective_mode
    };

    let mut history_msgs = history_msgs;
    if model_id.starts_with("local::") {
        let hist_len = history_msgs.len();
        for (idx, m) in history_msgs.iter_mut().enumerate() {
            if idx + 1 < hist_len && m.content.chars().count() > 6_000 {
                m.content = truncate_middle_utf8(&m.content, 6_000);
            }
        }
        let local_char_budget = ((snapshot.settings.local_ctx_size as usize)
            .saturating_sub(1536)
            .max(1536))
            * 3;
        let cur_chars = estimate_provider_history_chars(&history_msgs);
        if cur_chars > (local_char_budget * 3) / 4 {
            let target_chars = (local_char_budget * 2) / 3;
            if compact_provider_history_in_place(&mut history_msgs, target_chars, &[]) {
                let after_chars = estimate_provider_history_chars(&history_msgs);
                mode_phases.push(OrchestratorPhaseRecord {
                    phase: "auto-compact".into(),
                    model_id: model_id.to_string(),
                    summary: format!(
                        "Pre-turn compacted history (~{}k → ~{}k chars) for local context window",
                        cur_chars / 1000,
                        after_chars / 1000
                    ),
                    latency_ms: 0,
                    tokens: 0,
                });
            }
        }
    }

    let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
    let res = run_agent_loop(
        ctx,
        session_id,
        &effective_ws_root,
        model_id,
        initial_loop_mode,
        allow_web,
        true,
        snapshot.settings.ui.custom_system_prompt.clone(),
        history_msgs,
        0,
        max_steps,
        effort_override,
        Vec::new(),
        mode_phases,
        initial_fallback,
        Uuid::new_v4().to_string(),
        user_text.chars().take(48).collect(),
    )
    .await;

    ctx.store.clear_activity().await;
    res
}

#[allow(clippy::too_many_arguments)]
async fn run_compare_turn(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_path: &str,
    history_msgs: Vec<ProviderMessage>,
    model_a: &str,
    model_b: &str,
    custom_sys: &str,
    trust_workspace_instructions: bool,
) -> anyhow::Result<Session> {
    ctx.store
        .set_activity(
            Some(session_id),
            "compare",
            &format!("Comparing {model_a} vs {model_b}..."),
            1,
            2,
        )
        .await;

    let sys_a = build_system_prompt(
        Path::new(workspace_path),
        AgentMode::Compare,
        model_a.starts_with("local::"),
        None,
        custom_sys,
        trust_workspace_instructions,
    );
    let sys_b = build_system_prompt(
        Path::new(workspace_path),
        AgentMode::Compare,
        model_b.starts_with("local::"),
        None,
        custom_sys,
        trust_workspace_instructions,
    );

    let req_a = CompletionRequest {
        model_id: model_a.to_string(),
        system_prompt: sys_a,
        messages: history_msgs.clone(),
        tools: Vec::new(),
        enable_thinking: true,
        max_tokens: 2048,
        temperature: 0.3,
    };
    let req_b = CompletionRequest {
        model_id: model_b.to_string(),
        system_prompt: sys_b,
        messages: history_msgs,
        tools: Vec::new(),
        enable_thinking: true,
        max_tokens: 2048,
        temperature: 0.3,
    };

    let res_a = complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req_a).await;
    let res_b = complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req_b).await;
    ctx.store.clear_activity().await;

    let assistant_msg = match (res_a, res_b) {
        (Ok(a), Ok(b)) => ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".into(),
            content: a.content,
            thinking: a.thinking,
            model_id: Some(model_a.to_string()),
            latency_ms: Some(a.latency_ms),
            prompt_tokens: Some(a.prompt_tokens),
            completion_tokens: Some(a.completion_tokens),
            tool_calls: Vec::new(),
            compare_partner: Some(CompareResult {
                model_id: model_b.to_string(),
                content: b.content,
                thinking: b.thinking,
                latency_ms: b.latency_ms,
                total_tokens: b.prompt_tokens + b.completion_tokens + b.thinking_tokens,
            }),
            checkpoint_id: None,
            plan_artifact: None,
            orchestrator_phases: Vec::new(),
            attached_files: Vec::new(),
            attachments: Vec::new(),
            artifact_id: None,
            fallback_from_model_id: None,
            fallback_reason: None,
            created_at: Utc::now(),
        },
        (Ok(a), Err(eb)) => ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".into(),
            content: a.content,
            thinking: a.thinking,
            model_id: Some(model_a.to_string()),
            latency_ms: Some(a.latency_ms),
            prompt_tokens: Some(a.prompt_tokens),
            completion_tokens: Some(a.completion_tokens),
            tool_calls: Vec::new(),
            compare_partner: Some(CompareResult {
                model_id: model_b.to_string(),
                content: format!("Error from {model_b}: {eb}"),
                thinking: None,
                latency_ms: 0,
                total_tokens: 0,
            }),
            checkpoint_id: None,
            plan_artifact: None,
            orchestrator_phases: Vec::new(),
            attached_files: Vec::new(),
            attachments: Vec::new(),
            artifact_id: None,
            fallback_from_model_id: None,
            fallback_reason: None,
            created_at: Utc::now(),
        },
        (Err(ea), Ok(b)) => ChatMessage {
            id: Uuid::new_v4().to_string(),
            role: "assistant".into(),
            content: format!("Error from {model_a}: {ea}"),
            thinking: None,
            model_id: Some(model_a.to_string()),
            latency_ms: Some(0),
            prompt_tokens: None,
            completion_tokens: None,
            tool_calls: Vec::new(),
            compare_partner: Some(CompareResult {
                model_id: model_b.to_string(),
                content: b.content,
                thinking: b.thinking,
                latency_ms: b.latency_ms,
                total_tokens: b.prompt_tokens + b.completion_tokens + b.thinking_tokens,
            }),
            checkpoint_id: None,
            plan_artifact: None,
            orchestrator_phases: Vec::new(),
            attached_files: Vec::new(),
            attachments: Vec::new(),
            artifact_id: None,
            fallback_from_model_id: None,
            fallback_reason: None,
            created_at: Utc::now(),
        },
        (Err(ea), Err(eb)) => {
            anyhow::bail!("Both models failed: {model_a}: {ea} | {model_b}: {eb}")
        }
    };

    let updated = ctx
        .store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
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

pub async fn resolve_pending_approval(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    approve: bool,
) -> anyhow::Result<Session> {
    ctx.store.clear_abort();
    let snapshot = ctx.store.snapshot().await;
    let sess = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;

    let pending = sess
        .pending_approval
        .clone()
        .ok_or_else(|| anyhow::anyhow!("No pending tool approval for this session."))?;

    let workspace_path = sess.workspace_path.clone();
    let mode = sess.mode;
    let mut history: Vec<ProviderMessage> =
        serde_json::from_str(&pending.agent_history_json).unwrap_or_default();

    ctx.store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                sx.pending_approval = None;
                sx.updated_at = Utc::now();
            }
        })
        .await?;

    let args: Value = serde_json::from_str(&pending.arguments_json).unwrap_or(Value::Null);
    let checkpoint_id = Uuid::new_v4().to_string();

    let exec_res = if approve {
        execute_tool_with_checkpoint(
            ctx,
            session_id,
            &checkpoint_id,
            &pending.tool_name,
            &args,
            &resolve_session_workspace_root(ctx.store, session_id, &workspace_path).0,
            &snapshot.settings.api_keys.brave_search_api_key,
            &pending.tool_name,
            !pending.model_id.starts_with("local::"),
        )
        .await
    } else {
        ToolExecutionResult {
            output: "User rejected this tool action. Explain or propose an alternative.".into(),
            diff: pending.diff_preview.clone(),
            file_path: pending.target_path.clone(),
            is_error: true,
        }
    };

    let record = ToolCallRecord {
        id: pending.id.clone(),
        name: pending.tool_name.clone(),
        arguments_json: pending.arguments_json.clone(),
        status: if !approve {
            "rejected".into()
        } else if exec_res.is_error {
            "error".into()
        } else {
            "completed".into()
        },
        output: exec_res.output.clone(),
        diff: exec_res.diff.clone(),
        file_path: exec_res.file_path.clone(),
        risk_tier: Some(pending.risk_tier),
        subagent_summary: None,
        subagent_model: None,
    };

    history.push(ProviderMessage {
        role: "tool".into(),
        content: exec_res.output,
        tool_call_id: Some(pending.id.clone()),
        tool_name: Some(pending.tool_name.clone()),
        tool_calls: Vec::new(),
        images: Vec::new(),
    });

    let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
    let configured_steps = snapshot
        .settings
        .orchestrator
        .max_autonomous_steps
        .clamp(2, 64);
    let next_max_steps = configured_steps.max(pending.step_index + 2);
    let (effective_ws_root, _) =
        resolve_session_workspace_root(ctx.store, session_id, &workspace_path);
    let res = run_agent_loop(
        ctx,
        session_id,
        &effective_ws_root,
        &pending.model_id,
        mode,
        allow_web,
        true,
        snapshot.settings.ui.custom_system_prompt.clone(),
        history,
        pending.step_index + 1,
        next_max_steps,
        None,
        vec![record],
        Vec::new(),
        None,
        checkpoint_id,
        format!("Approved {}", pending.tool_name),
    )
    .await;

    ctx.store.clear_activity().await;
    res
}

pub(crate) fn parse_granted_contingent_steps(
    selected_options: &[String],
    custom_text: &str,
    default_steps: usize,
) -> Option<usize> {
    if let Some(opt) = selected_options.first() {
        let lower = opt.trim().to_ascii_lowercase();
        if lower.contains("stop") {
            return None;
        }
        let digits: String = lower
            .trim_start_matches('+')
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(n) = digits.parse::<usize>() {
            if n > 0 {
                return Some(n.clamp(1, 64));
            }
        }
    }
    let trimmed = custom_text.trim();
    if trimmed.eq_ignore_ascii_case("stop") {
        return None;
    }
    let custom_digits: String = trimmed
        .trim_start_matches('+')
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if let Ok(n) = custom_digits.parse::<usize>() {
        if n > 0 {
            return Some(n.clamp(1, 64));
        }
    }
    Some(default_steps.clamp(2, 64))
}

pub(crate) fn build_step_contingent_question(
    steps_used: usize,
    model_id: &str,
    agent_history_json: String,
    step_index: usize,
) -> PendingUserQuestion {
    PendingUserQuestion {
        id: format!("step_contingent::{steps_used}"),
        question: format!(
            "Reached the {steps_used}-step autonomous contingent while working on this task. Grant more auto steps to continue from where it left off?"
        ),
        options: vec![
            "+4 Steps".into(),
            "+8 Steps".into(),
            "+16 Steps".into(),
            "Stop & Summarize".into(),
        ],
        allow_multiple: false,
        model_id: model_id.to_string(),
        agent_history_json,
        step_index,
    }
}

pub async fn answer_pending_question(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    selected_options: Vec<String>,
    custom_text: String,
) -> anyhow::Result<Session> {
    ctx.store.clear_abort();
    let snapshot = ctx.store.snapshot().await;
    let sess = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;

    let pq = sess
        .pending_question
        .clone()
        .ok_or_else(|| anyhow::anyhow!("No pending question for this session."))?;

    let workspace_path = sess.workspace_path.clone();
    let mode = sess.mode;
    let mut history: Vec<ProviderMessage> =
        serde_json::from_str(&pq.agent_history_json).unwrap_or_default();
    let configured_steps = snapshot
        .settings
        .orchestrator
        .max_autonomous_steps
        .clamp(2, 64);

    if pq.id.starts_with("step_contingent") {
        let granted = parse_granted_contingent_steps(
            &selected_options,
            &custom_text,
            configured_steps,
        );
        let allow_tools = granted.is_some();
        let (next_max_steps, status_note, user_msg_content, record_out) = match granted {
            None => (
                pq.step_index + 2,
                "Summarizing workload after autonomous contingent...".to_string(),
                "Autonomous step contingent ended by user. Do not call any tools; summarize the work completed so far and any remaining steps.".to_string(),
                "Stop & Summarize".to_string(),
            ),
            Some(extra) => {
                let note = custom_text.trim();
                let steering = if note.is_empty()
                    || note
                        .trim_start_matches('+')
                        .chars()
                        .all(|c| c.is_ascii_digit())
                {
                    format!(
                        "User granted +{extra} additional autonomous steps. Continue the workload from where you left off."
                    )
                } else {
                    format!("Continue with +{extra} autonomous steps. User note: {note}")
                };
                (
                    pq.step_index + 1 + extra,
                    format!("Continuing with +{extra} additional steps..."),
                    steering,
                    format!("+{extra} Steps"),
                )
            }
        };

        history.push(ProviderMessage {
            role: "user".into(),
            content: user_msg_content,
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        });

        let record = ToolCallRecord {
            id: pq.id.clone(),
            name: "step_contingent".into(),
            arguments_json: serde_json::json!({ "question": pq.question }).to_string(),
            status: "completed".into(),
            output: record_out,
            diff: None,
            file_path: None,
            risk_tier: Some(RiskTier::SafeReadOnly),
            subagent_summary: None,
            subagent_model: None,
        };

        ctx.store
            .update(|s| {
                if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                    sx.pending_question = None;
                    sx.updated_at = Utc::now();
                }
            })
            .await?;

        let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
        ctx.store
            .set_activity_stream(
                Some(session_id),
                "thinking",
                &status_note,
                pq.step_index + 1,
                next_max_steps,
                &pq.model_id,
                "",
                "",
                std::slice::from_ref(&record),
            )
            .await;

        let (effective_ws_root, _) =
            resolve_session_workspace_root(ctx.store, session_id, &workspace_path);
        let res = run_agent_loop(
            ctx,
            session_id,
            &effective_ws_root,
            &pq.model_id,
            mode,
            allow_web,
            allow_tools,
            snapshot.settings.ui.custom_system_prompt.clone(),
            history,
            pq.step_index + 1,
            next_max_steps,
            None,
            vec![record],
            Vec::new(),
            None,
            Uuid::new_v4().to_string(),
            "Continue workload".into(),
        )
        .await;

        ctx.store.clear_activity().await;
        return res;
    }

    let mut answer_parts = Vec::new();
    if !selected_options.is_empty() {
        answer_parts.push(format!("Selected: {}", selected_options.join(", ")));
    }
    if !custom_text.trim().is_empty() {
        answer_parts.push(format!("Note: {}", custom_text.trim()));
    }
    let answer_str = if answer_parts.is_empty() {
        "User acknowledged without adding details.".into()
    } else {
        answer_parts.join("\n")
    };

    history.push(ProviderMessage {
        role: "tool".into(),
        content: answer_str.clone(),
        tool_call_id: Some(pq.id.clone()),
        tool_name: Some("ask_user".into()),
        tool_calls: Vec::new(),
        images: Vec::new(),
    });

    let record = ToolCallRecord {
        id: pq.id.clone(),
        name: "ask_user".into(),
        arguments_json: serde_json::json!({ "question": pq.question }).to_string(),
        status: "completed".into(),
        output: answer_str,
        diff: None,
        file_path: None,
        risk_tier: Some(RiskTier::SafeReadOnly),
        subagent_summary: None,
        subagent_model: None,
    };

    ctx.store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                sx.pending_question = None;
                sx.updated_at = Utc::now();
            }
        })
        .await?;

    let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
    let next_max_steps = configured_steps.max(pq.step_index + 2);
    let (effective_ws_root, _) =
        resolve_session_workspace_root(ctx.store, session_id, &workspace_path);
    let res = run_agent_loop(
        ctx,
        session_id,
        &effective_ws_root,
        &pq.model_id,
        mode,
        allow_web,
        true,
        snapshot.settings.ui.custom_system_prompt.clone(),
        history,
        pq.step_index + 1,
        next_max_steps,
        None,
        vec![record],
        Vec::new(),
        None,
        Uuid::new_v4().to_string(),
        "Continue after clarification".into(),
    )
    .await;

    ctx.store.clear_activity().await;
    res
}

pub async fn resolve_pending_fallback(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    chosen_model_id: Option<&str>,
) -> anyhow::Result<Session> {
    ctx.store.clear_abort();
    let snapshot = ctx.store.snapshot().await;
    let sess = snapshot
        .sessions
        .iter()
        .find(|s| s.id == session_id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Session not found: {session_id}"))?;

    let Some(pf) = sess.pending_fallback.clone() else {
        return Ok(sess);
    };

    let workspace_path = sess.workspace_path.clone();
    let Some(chosen_raw) = chosen_model_id.map(str::trim).filter(|s| !s.is_empty()) else {
        let updated = ctx
            .store
            .update(|s| {
                if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                    sx.pending_fallback = None;
                    sx.updated_at = Utc::now();
                    return Some(sx.clone());
                }
                None
            })
            .await?
            .ok_or_else(|| anyhow::anyhow!("Session not found: {session_id}"))?;
        ctx.store.clear_activity().await;
        return Ok(updated);
    };

    let target_model = chosen_raw.to_string();
    let initial_fallback = if target_model != pf.failed_model_id {
        Some((pf.failed_model_id.clone(), pf.reason.clone()))
    } else {
        None
    };
    let history: Vec<ProviderMessage> =
        serde_json::from_str(&pf.agent_history_json).unwrap_or_default();
    let configured_steps = snapshot
        .settings
        .orchestrator
        .max_autonomous_steps
        .clamp(2, 64);
    let next_max_steps = configured_steps.max(pf.step_index + 2);
    let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
    let mode_phases = if target_model != pf.failed_model_id {
        vec![OrchestratorPhaseRecord {
            phase: "user-fallback".into(),
            model_id: target_model.clone(),
            summary: format!(
                "Switched {} → {} after {}",
                pf.failed_model_id, target_model, pf.reason
            ),
            latency_ms: 0,
            tokens: 0,
        }]
    } else {
        Vec::new()
    };

    ctx.store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                sx.pending_fallback = None;
                sx.updated_at = Utc::now();
            }
        })
        .await?;

    let (effective_ws_root, _) =
        resolve_session_workspace_root(ctx.store, session_id, &workspace_path);
    let res = run_agent_loop(
        ctx,
        session_id,
        &effective_ws_root,
        &target_model,
        pf.mode,
        allow_web,
        true,
        snapshot.settings.ui.custom_system_prompt.clone(),
        history,
        pf.step_index,
        next_max_steps,
        None,
        Vec::new(),
        mode_phases,
        initial_fallback,
        Uuid::new_v4().to_string(),
        format!("Resumed on {target_model}"),
    )
    .await;

    ctx.store.clear_activity().await;
    res
}

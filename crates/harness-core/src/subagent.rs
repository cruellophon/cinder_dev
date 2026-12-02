use crate::{encode_base64, image_mime_for_ext, strip_data_url_prefix, HarnessContext};
use harness_models::LocalModelEntry;
use harness_net::PrivacyMode;
use harness_providers::{complete, CompletionRequest, ProviderMessage, ToolSpec};
use harness_tools::{
    execute_tool_with_policy, extract_tool_secret_path, resolve_workspace_path,
    ToolExecutionResult,
};
use serde_json::json;
use std::path::Path;

const MAX_SUBAGENT_STEPS: usize = 5;

fn is_known_vision_model_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    lower.contains("gemma4")
        || lower.contains("gemma-4")
        || lower.contains("gemma3")
        || lower.contains("gemma-3")
        || lower.contains("qwen3.5")
        || lower.contains("qwen2.5-vl")
        || lower.contains("qwen2-vl")
        || lower.contains("-vl")
        || lower.contains("vision")
        || lower.contains("llava")
        || lower.contains("minicpm-v")
        || lower.contains("pixtral")
        || lower.contains("moondream")
}

fn score_local_vision_model(m: &LocalModelEntry) -> u8 {
    let lower = m.id.to_ascii_lowercase();
    let has_proj = m.mmproj_path.is_some();
    match (has_proj, is_known_vision_model_id(&lower)) {
        (true, true) => {
            if lower.contains("gemma4") || lower.contains("vl") || lower.contains("vision") {
                4
            } else {
                3
            }
        }
        (true, false) => 2,
        (false, true) => 1,
        (false, false) => 0,
    }
}

pub async fn resolve_vision_model(ctx: &HarnessContext<'_>) -> anyhow::Result<String> {
    let settings = ctx.store.snapshot().await.settings;
    let (catalog, _) = ctx.store.build_cloud_catalog_and_quotas().await;
    let allow_cloud = ctx.gate.mode() == PrivacyMode::Hybrid;

    // 1. User-selected Vision Sub-Agent model override
    let configured = settings.orchestrator.vision_model_id.trim();
    if !configured.is_empty() && !configured.to_ascii_lowercase().contains(":batch") {
        if configured.starts_with("local::") {
            if ctx
                .local_models
                .iter()
                .any(|m| m.id == configured && !m.is_embedding)
            {
                return Ok(configured.to_string());
            }
        } else if allow_cloud
            && catalog
                .iter()
                .any(|c| c.id == configured && c.reachable && !c.requires_payment)
        {
            return Ok(configured.to_string());
        }
    }

    // 2. Respect the user's active Chat model when it is vision-capable and reachable
    let active_id = settings.active_model_id.trim();
    if !active_id.is_empty() && !active_id.to_ascii_lowercase().contains(":batch") {
        if active_id.starts_with("local::") {
            if ctx
                .local_models
                .iter()
                .any(|m| m.id == active_id && !m.is_embedding && score_local_vision_model(m) >= 2)
            {
                return Ok(active_id.to_string());
            }
        } else if allow_cloud
            && catalog
                .iter()
                .any(|c| c.id == active_id && c.reachable && !c.requires_payment && c.supports_vision)
        {
            return Ok(active_id.to_string());
        }
    }

    let prefer_cloud_first =
        allow_cloud && !active_id.is_empty() && !active_id.starts_with("local::");

    // 3. When active model is already local (or offline), reuse already-loaded local model with --mmproj
    if !prefer_cloud_first {
        let srv = ctx.server_mgr.server_status().await;
        if srv.running && srv.has_mmproj {
            if let Some(ref loaded_id) = srv.model_id {
                if ctx
                    .local_models
                    .iter()
                    .any(|m| m.id == *loaded_id && !m.is_embedding)
                {
                    return Ok(loaded_id.clone());
                }
            }
        }
    }

    // 4. Consult user's ordered fallback chain for a reachable, free vision-capable model
    for chain_id in &settings.fallback_chain {
        let cid = chain_id.trim();
        if cid.is_empty() || cid.to_ascii_lowercase().contains(":batch") {
            continue;
        }
        if cid.starts_with("local::") {
            if ctx
                .local_models
                .iter()
                .any(|m| m.id == cid && !m.is_embedding && score_local_vision_model(m) > 0)
            {
                return Ok(cid.to_string());
            }
        } else if allow_cloud
            && catalog.iter().any(|c| {
                c.id == cid
                    && c.reachable
                    && !c.requires_payment
                    && c.supports_vision
                    && !c.id.to_ascii_lowercase().contains(":batch")
            })
        {
            return Ok(cid.to_string());
        }
    }

    // 5. In Hybrid Mode, prefer fast reachable free cloud vision models
    if allow_cloud {
        let mut cloud_candidates: Vec<_> = catalog
            .iter()
            .filter(|c| {
                c.reachable
                    && !c.requires_payment
                    && c.supports_vision
                    && !c.id.to_ascii_lowercase().contains(":batch")
            })
            .collect();
        cloud_candidates.sort_by_key(|c| {
            let l = c.id.to_ascii_lowercase();
            if l.contains("flash") {
                0
            } else if l.contains("sonnet") || l.contains("gpt-4o") || l.contains("pro") {
                1
            } else {
                2
            }
        });
        if let Some(best_cloud) = cloud_candidates.first() {
            return Ok(best_cloud.id.clone());
        }
    }

    // Fallback for cloud sessions if no cloud vision model was reachable: check loaded local --mmproj
    if prefer_cloud_first {
        let srv = ctx.server_mgr.server_status().await;
        if srv.running && srv.has_mmproj {
            if let Some(ref loaded_id) = srv.model_id {
                if ctx
                    .local_models
                    .iter()
                    .any(|m| m.id == *loaded_id && !m.is_embedding)
                {
                    return Ok(loaded_id.clone());
                }
            }
        }
    }

    // 6. Pick best local non-embedding model with mmproj or known multimodal tag
    let mut local_candidates: Vec<&LocalModelEntry> = ctx
        .local_models
        .iter()
        .filter(|m| !m.is_embedding && score_local_vision_model(m) > 0)
        .collect();
    local_candidates.sort_by(|a, b| {
        score_local_vision_model(b)
            .cmp(&score_local_vision_model(a))
            .then_with(|| a.id.cmp(&b.id))
    });
    if let Some(best_local) = local_candidates.first() {
        return Ok(best_local.id.clone());
    }

    anyhow::bail!(
        "No vision-capable model is available. Configure 'Vision Sub-Agent' in Settings -> Agent, install a local model with an mmproj projector (e.g. Gemma 4 / Qwen 3.5), or add a cloud API key in Hybrid Mode."
    )
}

pub async fn run_vision_subagent(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    prompt: &str,
    image_paths: &[String],
    session_images: &[(String, String, String)],
) -> anyhow::Result<(String, String)> {
    let mut images: Vec<(String, String)> = Vec::new();
    let mut labels: Vec<String> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    if !image_paths.is_empty() {
        for rel in image_paths.iter().take(4) {
            let Ok(abs) = resolve_workspace_path(workspace_root, rel) else {
                notes.push(format!("Rejected path outside workspace: {rel}"));
                continue;
            };
            if !abs.is_file() {
                notes.push(format!("Image file not found: {rel}"));
                continue;
            }
            let ext = abs
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let Some(mime) = image_mime_for_ext(&ext) else {
                notes.push(format!("Unsupported image format: {rel}"));
                continue;
            };
            match std::fs::read(&abs) {
                Ok(bytes) if bytes.len() <= 10 * 1024 * 1024 => {
                    images.push((mime.to_string(), encode_base64(&bytes)));
                    labels.push(rel.clone());
                }
                Ok(_) => notes.push(format!("Image exceeds 10 MB limit: {rel}")),
                Err(e) => notes.push(format!("Could not read {rel}: {e}")),
            }
        }
    } else {
        for (name, mime, b64) in session_images.iter().take(4) {
            let clean = strip_data_url_prefix(b64).trim();
            if !clean.is_empty() {
                images.push((mime.clone(), clean.to_string()));
                labels.push(name.clone());
            }
        }
    }

    if images.is_empty() {
        let extra = if notes.is_empty() {
            String::new()
        } else {
            format!(" ({})", notes.join("; "))
        };
        return Ok((
            format!(
                "No images available to inspect{extra}. Ask the user to paste (Ctrl+V) or attach a screenshot, or specify valid workspace image paths."
            ),
            String::new(),
        ));
    }

    let vision_model = resolve_vision_model(ctx).await?;
    ctx.store
        .set_activity(
            Some(session_id),
            "vision_subagent",
            &format!(
                "Vision Sub-Agent ({vision_model}) inspecting {} image(s)...",
                images.len()
            ),
            1,
            1,
        )
        .await;

    let sys_prompt = "You are Cinder's specialized Vision Sub-Agent. Examine the attached image(s) carefully and report ONLY what is clearly visible:\n\
        1. Transcribe exact visible text, UI labels, file paths, stack traces, numbers, or code verbatim.\n\
        2. Describe layout bugs, alignment glitches, visual styling, or diagram structure clearly and concisely.\n\
        3. Never guess or fabricate obscured text; state clearly if any region is too small or blurry.";

    let req = CompletionRequest {
        model_id: vision_model.clone(),
        system_prompt: sys_prompt.into(),
        messages: vec![ProviderMessage {
            role: "user".into(),
            content: if prompt.trim().is_empty() {
                "Inspect the attached image(s) in detail and transcribe all relevant text, UI details, or errors.".into()
            } else {
                prompt.to_string()
            },
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images,
        }],
        tools: Vec::new(),
        enable_thinking: false,
        max_tokens: 2048,
        temperature: 0.1,
    };

    let resp = complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req).await?;
    let body = if resp.content.trim().is_empty() {
        "Vision Sub-Agent returned an empty response.".to_string()
    } else {
        resp.content.trim().to_string()
    };
    let used_model = if resp.actual_model_id.is_empty() {
        vision_model
    } else {
        resp.actual_model_id
    };

    Ok((
        format!(
            "[Vision Sub-Agent · {used_model} · images: {}]\n{body}",
            labels.join(", ")
        ),
        used_model,
    ))
}

/// Choose the model for `delegate_research`: in Hybrid Mode, local models delegate to a fast
/// reachable cloud model (preferring Gemini) unless `StrictLocal` is active.
pub async fn resolve_research_model(
    ctx: &HarnessContext<'_>,
    caller_model_id: &str,
    prefer_cloud: bool,
) -> String {
    let settings = ctx.store.snapshot().await.settings;
    let (catalog, _) = ctx.store.build_cloud_catalog_and_quotas().await;
    let free_only = settings.outsource_free_only;
    let allow_entry = |c: &harness_store::ModelCatalogEntry| {
        c.reachable && !c.requires_payment && (!free_only || !c.is_paid_model())
    };

    // 1. Honor explicit Research Sub-Agent model pin if configured.
    let explicit = settings.orchestrator.research_model_id.trim();
    if !explicit.is_empty() && !explicit.eq_ignore_ascii_case("auto") {
        if explicit.starts_with("local::") {
            return explicit.to_string();
        }
        if ctx.gate.mode() == PrivacyMode::Hybrid
            && catalog.iter().any(|c| c.id == explicit && allow_entry(c))
        {
            return explicit.to_string();
        }
    }

    if ctx.gate.mode() == PrivacyMode::Hybrid
        && (caller_model_id.starts_with("local::") || prefer_cloud)
    {
        let configured = settings.orchestrator.planner_model_id.trim();
        if !configured.is_empty()
            && !configured.eq_ignore_ascii_case("auto")
            && !configured.starts_with("local::")
            && catalog.iter().any(|c| c.id == configured && allow_entry(c))
        {
            return configured.to_string();
        }

        for chain_id in &settings.fallback_chain {
            let cid = chain_id.trim();
            if !cid.is_empty()
                && !cid.starts_with("local::")
                && catalog.iter().any(|c| c.id == cid && allow_entry(c))
            {
                return cid.to_string();
            }
        }

        let mut cloud_candidates: Vec<_> = catalog
            .iter()
            .filter(|c| !c.id.starts_with("local::") && allow_entry(c))
            .collect();
        cloud_candidates.sort_by_key(|c| {
            let l = c.id.to_ascii_lowercase();
            if l.contains("gemini") && l.contains("flash") {
                0
            } else if l.contains("gemini") {
                1
            } else if l.contains("sonnet") || l.contains("gpt-4o") || l.contains("pro") {
                2
            } else {
                3
            }
        });
        if let Some(best_cloud) = cloud_candidates.first() {
            return best_cloud.id.clone();
        }
    }

    caller_model_id.to_string()
}

/// Choose the model for `delegate_expert`: in Hybrid Mode, pick a tier-matched Expert cloud
/// model (Pro / Sonnet / non-lite Flash fallback) respecting remaining quota headroom and
/// preferring a model distinct from `caller_model_id` so the same model does not talk to itself.
pub async fn resolve_expert_model(
    ctx: &HarnessContext<'_>,
    caller_model_id: &str,
) -> String {
    let settings = ctx.store.snapshot().await.settings;
    let (catalog, quotas) = ctx.store.build_cloud_catalog_and_quotas().await;
    let free_only = settings.outsource_free_only;

    // 1. Honor explicit Expert Sub-Agent model pin if configured.
    let explicit = settings.orchestrator.expert_model_id.trim();
    if !explicit.is_empty() && !explicit.eq_ignore_ascii_case("auto") {
        if explicit.starts_with("local::") {
            return explicit.to_string();
        }
        if ctx.gate.mode() == PrivacyMode::Hybrid
            && catalog
                .iter()
                .any(|c| c.id == explicit && c.reachable && (!free_only || !c.is_paid_model()))
        {
            return explicit.to_string();
        }
    }

    if ctx.gate.mode() == PrivacyMode::Hybrid {
        let filtered_catalog: Vec<_> = if free_only {
            catalog
                .iter()
                .filter(|c| !c.is_paid_model())
                .cloned()
                .collect()
        } else {
            catalog
        };
        if let Some(best_distinct) = crate::router::select_tier_cloud_model_excluding(
            &filtered_catalog,
            &quotas,
            &settings.fallback_chain,
            crate::router::CloudTier::Expert,
            Some(caller_model_id),
        ) {
            return best_distinct;
        }
        if let Some(best) = crate::router::select_tier_cloud_model(
            &filtered_catalog,
            &quotas,
            &settings.fallback_chain,
            crate::router::CloudTier::Expert,
        ) {
            return best;
        }
    }
    caller_model_id.to_string()
}

pub async fn run_research_subagent(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    caller_model_id: &str,
    task: &str,
    focus_paths: &[String],
    prefer_cloud: bool,
) -> anyhow::Result<(String, String)> {
    let target_model = resolve_research_model(ctx, caller_model_id, prefer_cloud).await;
    let (actual_model, final_summary) = run_readonly_subagent_loop(
        ctx,
        session_id,
        workspace_root,
        &target_model,
        task,
        focus_paths,
        "Research Sub-Agent",
        true,
        false,
    )
    .await?;
    Ok((
        format!("[Research Sub-Agent · {actual_model}]\n{final_summary}"),
        actual_model,
    ))
}

fn is_unsupported_endpoint_error(err_msg: &str) -> bool {
    let lower = err_msg.to_ascii_lowercase();
    lower.contains("404")
        || lower.contains("cannot be used with the chat/completions")
        || lower.contains("not found")
}

pub async fn run_expert_subagent(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    caller_model_id: &str,
    task: &str,
    extra_context: &str,
    focus_paths: &[String],
) -> anyhow::Result<(String, String)> {
    let target_model = resolve_expert_model(ctx, caller_model_id).await;
    let prompt = if extra_context.trim().is_empty() {
        task.to_string()
    } else {
        format!("{task}\n\nProvided context:\n{}", extra_context.trim())
    };
    let loop_res = run_readonly_subagent_loop(
        ctx,
        session_id,
        workspace_root,
        &target_model,
        &prompt,
        focus_paths,
        "Expert Sub-Agent",
        false,
        true,
    )
    .await;

    let (actual_model, final_summary) = match loop_res {
        Ok(res) => res,
        Err(first_err)
            if !target_model.starts_with("local::")
                && is_unsupported_endpoint_error(&first_err.to_string()) =>
        {
            tracing::warn!(
                model = %target_model,
                error = %first_err,
                "Blocking unsupported expert sub-agent model and retrying fallback"
            );
            let _ = ctx
                .store
                .mark_model_blocked(&target_model, "endpoint_unsupported")
                .await;
            let retry_model = resolve_expert_model(ctx, caller_model_id).await;
            if retry_model == target_model {
                return Err(first_err);
            }
            run_readonly_subagent_loop(
                ctx,
                session_id,
                workspace_root,
                &retry_model,
                &prompt,
                focus_paths,
                "Expert Sub-Agent",
                false,
                true,
            )
            .await?
        }
        Err(err) => return Err(err),
    };
    Ok((
        format!("[Expert Sub-Agent · {actual_model}]\n{final_summary}"),
        actual_model,
    ))
}

#[allow(clippy::too_many_arguments)]
async fn run_readonly_subagent_loop(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    target_model: &str,
    task: &str,
    focus_paths: &[String],
    agent_label: &str,
    allow_web_tools: bool,
    enable_thinking: bool,
) -> anyhow::Result<(String, String)> {
    let has_ws = !workspace_root.as_os_str().is_empty() && workspace_root.is_dir();
    let allow_web = allow_web_tools && ctx.gate.mode() == PrivacyMode::Hybrid;
    tracing::info!(
        role = agent_label,
        model = target_model,
        session_id = session_id,
        allow_web = allow_web,
        "Starting read-only sub-agent loop"
    );

    let mut subagent_specs = Vec::new();
    if has_ws {
        subagent_specs.extend([
            ToolSpec {
                name: "list_dir".into(),
                description: "List files inside a workspace directory.".into(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "max_depth": { "type": "integer" }
                    }
                }),
            },
            ToolSpec {
                name: "read_file".into(),
                description: "Read numbered lines from a file inside the workspace.".into(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "start_line": { "type": "integer" },
                        "end_line": { "type": "integer" }
                    },
                    "required": ["path"]
                }),
            },
            ToolSpec {
                name: "search_files".into(),
                description: "Search text/regex across workspace files.".into(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "pattern": { "type": "string" },
                        "sub_path": { "type": "string" }
                    },
                    "required": ["pattern"]
                }),
            },
            ToolSpec {
                name: "extract_pdf_text".into(),
                description: "Extract text from a workspace PDF offline.".into(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "path": { "type": "string" },
                        "max_pages": { "type": "integer" }
                    },
                    "required": ["path"]
                }),
            },
            ToolSpec {
                name: "search_knowledge".into(),
                description: "Search the offline workspace knowledge index.".into(),
                parameters_schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string" },
                        "top_k": { "type": "integer" }
                    },
                    "required": ["query"]
                }),
            },
        ]);
    }
    if allow_web {
        subagent_specs.push(harness_tools::fetch_url_spec());
        subagent_specs.push(ToolSpec {
            name: "web_search".into(),
            description: "Search the live web and Wikipedia for verified articles and URLs.".into(),
            parameters_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" }
                },
                "required": ["query"]
            }),
        });
    }

    let focus_str = if focus_paths.is_empty() {
        "none specified".to_string()
    } else {
        focus_paths.join(", ")
    };

    let ws_line = if has_ws {
        format!("Workspace: {}", workspace_root.display())
    } else {
        "Standalone session (no local workspace attached).".to_string()
    };
    let web_rule = if allow_web {
        "When given a direct `http://` or `https://` URL (such as a GitHub release, repo, or docs link), ALWAYS call `fetch_url` on that exact URL first. Use `web_search` for keyword queries. Cite ONLY exact verified URLs and content returned by your tools."
    } else if ctx.gate.mode() == PrivacyMode::Hybrid {
        "Inspect relevant workspace files and PDFs read-only as needed, verify every logical step rigorously, and return a clear, actionable solution or critique."
    } else {
        "You are in Strict Local Mode (offline only). Inspect local workspace files strictly."
    };

    let sys_prompt = format!(
        "You are Cinder's isolated {agent_label} ({target_model}).\n\
        {ws_line}\n\
        Focus paths: {focus_str}\n\
        {web_rule}\n\
        You have at most {MAX_SUBAGENT_STEPS} tool rounds; return a factual, concise synthesis."
    );

    let mut history = vec![ProviderMessage {
        role: "user".into(),
        content: task.to_string(),
        tool_call_id: None,
        tool_name: None,
        tool_calls: Vec::new(),
        images: Vec::new(),
    }];

    let brave_key = ctx
        .store
        .snapshot()
        .await
        .settings
        .api_keys
        .brave_search_api_key;

    let mut final_summary = String::new();
    let mut actual_model = target_model.to_string();
    let mut tool_findings: Vec<String> = Vec::new();
    let mut last_thinking = String::new();
    let mut did_no_tools_pass = false;

    for step in 0..MAX_SUBAGENT_STEPS {
        ctx.store
            .set_activity(
                Some(session_id),
                "subagent",
                &format!(
                    "{agent_label} ({target_model}) investigating ({}/{MAX_SUBAGENT_STEPS})...",
                    step + 1
                ),
                step + 1,
                MAX_SUBAGENT_STEPS,
            )
            .await;

        let expose_tools = step < MAX_SUBAGENT_STEPS - 1 && !subagent_specs.is_empty();
        if !expose_tools {
            did_no_tools_pass = true;
        }
        let req = CompletionRequest {
            model_id: target_model.to_string(),
            system_prompt: sys_prompt.clone(),
            messages: history.clone(),
            tools: if expose_tools {
                subagent_specs.clone()
            } else {
                Vec::new()
            },
            enable_thinking,
            max_tokens: 4096,
            temperature: 0.2,
        };

        let resp = complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req).await?;
        if !resp.actual_model_id.trim().is_empty() {
            actual_model = resp.actual_model_id.clone();
        }
        if let Some(ref th) = resp.thinking {
            if !th.trim().is_empty() {
                last_thinking = th.trim().to_string();
            }
        }
        if resp.tool_calls.is_empty() || step == MAX_SUBAGENT_STEPS - 1 {
            final_summary = resp.content;
            break;
        }

        history.push(ProviderMessage {
            role: "assistant".into(),
            content: resp.content,
            tool_call_id: None,
            tool_name: None,
            tool_calls: resp.tool_calls.clone(),
            images: Vec::new(),
        });

        let is_cloud_model = !actual_model.starts_with("local::");
        for tc in resp.tool_calls {
            let res = if !crate::is_tool_declared(&tc.name, &subagent_specs)
                || !crate::is_readonly_subagent_tool(&tc.name)
            {
                ToolExecutionResult {
                    output: format!(
                        "Security Guard: tool '{}' is not permitted in the read-only {agent_label}.",
                        tc.name
                    ),
                    diff: None,
                    file_path: None,
                    is_error: true,
                }
            } else if is_cloud_model && tc.name != "search_files" {
                if let Some(secret_path) = extract_tool_secret_path(&tc.name, &tc.arguments) {
                    ToolExecutionResult {
                        output: format!(
                            "Cloud Secret Guard: blocked automatic read of sensitive file '{secret_path}' while using cloud sub-agent."
                        ),
                        diff: None,
                        file_path: Some(secret_path),
                        is_error: true,
                    }
                } else {
                    execute_tool_with_policy(
                        workspace_root,
                        ctx.gate,
                        &brave_key,
                        &tc.name,
                        &tc.arguments,
                        true,
                    )
                    .await
                }
            } else {
                execute_tool_with_policy(
                    workspace_root,
                    ctx.gate,
                    &brave_key,
                    &tc.name,
                    &tc.arguments,
                    is_cloud_model,
                )
                .await
            };
            let trimmed_out = res.output.trim();
            if !trimmed_out.is_empty() {
                tool_findings.push(format!("[{}] {}", tc.name, trimmed_out));
            }
            history.push(ProviderMessage {
                role: "tool".into(),
                content: res.output,
                tool_call_id: Some(tc.id),
                tool_name: Some(tc.name),
                tool_calls: Vec::new(),
                images: Vec::new(),
            });
        }
    }

    if final_summary.trim().is_empty() && !tool_findings.is_empty() && !did_no_tools_pass {
        history.push(ProviderMessage {
            role: "user".into(),
            content: "Synthesize your verified findings concisely based strictly on the tool outputs above.".into(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        });
        let synth_req = CompletionRequest {
            model_id: actual_model.clone(),
            system_prompt: sys_prompt.clone(),
            messages: history,
            tools: Vec::new(),
            enable_thinking: false,
            max_tokens: 4096,
            temperature: 0.2,
        };
        if let Ok(synth_resp) =
            complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, synth_req).await
        {
            if !synth_resp.actual_model_id.trim().is_empty() {
                actual_model = synth_resp.actual_model_id.clone();
            }
            if !synth_resp.content.trim().is_empty() {
                final_summary = synth_resp.content;
            } else if let Some(ref th) = synth_resp.thinking {
                if !th.trim().is_empty() {
                    last_thinking = th.trim().to_string();
                }
            }
        }
    }

    if final_summary.trim().is_empty() {
        if !last_thinking.trim().is_empty() {
            final_summary = last_thinking;
        } else if !tool_findings.is_empty() {
            final_summary = tool_findings.join("\n\n---\n\n");
        } else {
            final_summary = "Subagent completed inspection with no additional text.".into();
        }
    }

    Ok((actual_model, final_summary))
}

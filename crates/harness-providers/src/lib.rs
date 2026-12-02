mod anthropic;
mod discovery;
mod gemini;
mod inline_tool_parser;
mod openai_compat;

pub(crate) use anthropic::complete_anthropic;
pub use discovery::{
    evaluate_openrouter_account_has_credits, fetch_openrouter_credits, is_openrouter_model_free,
    is_unsupported_openrouter_chat_model, openrouter_model_priority_rank,
    probe_gemini_model_live, sync_google_models, verify_and_discover_provider_models,
    ProviderVerifyStatus,
};
pub(crate) use gemini::complete_gemini;
#[cfg(test)]
pub(crate) use gemini::{build_gemini_contents, clean_schema_for_gemini};
#[cfg(test)]
pub(crate) use anthropic::{build_anthropic_messages, AnthropicStreamAccumulator};
pub use inline_tool_parser::{
    extract_fallback_tool_calls_and_clean, extract_think_tags, extract_think_tags_streaming,
    has_unparsed_tool_call_markup, parse_gemma_like_args_to_json, strip_live_inline_tool_markup,
};
pub(crate) use openai_compat::{
    complete_ollama_loopback, complete_openai_compat, complete_openai_compat_with_headers,
};
#[cfg(test)]
pub(crate) use openai_compat::OpenAiStreamAccumulator;
use harness_models::{ActiveServerBackend, KvCacheQuant, LocalModelEntry, ServerManager};
use harness_net::NetworkGate;
use harness_store::{CinderStore, FallbackPolicy, ModelCatalogEntry, ProviderKind};
use reqwest::header::HeaderMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters_schema: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    pub arguments: Value,
    #[serde(default)]
    pub thought_signature: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderMessage {
    pub role: String, // "user" | "assistant" | "tool"
    pub content: String,
    pub tool_call_id: Option<String>,
    pub tool_name: Option<String>,
    pub tool_calls: Vec<ToolCallRequest>,
    #[serde(default)]
    pub images: Vec<(String, String)>, // (mime_type, data_base64)
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub model_id: String,
    pub system_prompt: String,
    pub messages: Vec<ProviderMessage>,
    pub tools: Vec<ToolSpec>,
    pub enable_thinking: bool,
    pub max_tokens: u32,
    pub temperature: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
    pub thinking: Option<String>,
    pub tool_calls: Vec<ToolCallRequest>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub thinking_tokens: u64,
    pub latency_ms: u64,
    /// The actual model ID that generated this response (may differ if auto-switched).
    #[serde(default)]
    pub actual_model_id: String,
    /// Original model ID if Cinder automatically switched away from a failing/rate-limited model.
    #[serde(default)]
    pub switched_from: Option<String>,
    /// Human-readable reason for automatic model switching.
    #[serde(default)]
    pub switch_reason: Option<String>,
    /// Measured generation throughput (`tok/s`) when reported by engine/stream.
    #[serde(default)]
    pub tokens_per_sec: Option<f64>,
    /// Measured time-to-first-token in milliseconds.
    #[serde(default)]
    pub ttft_ms: Option<u64>,
}

async fn complete_single(
    gate: &NetworkGate,
    store: &CinderStore,
    settings: &harness_store::AppSettings,
    server_mgr: &ServerManager,
    local_models: &[LocalModelEntry],
    catalog: &[ModelCatalogEntry],
    req: &CompletionRequest,
) -> anyhow::Result<(CompletionResponse, Option<RateHeaders>)> {
    // 1. Local model routing
    if req.model_id.starts_with("local::") {
        let target_local = local_models
            .iter()
            .find(|m| m.id == req.model_id)
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Local model '{}' was not found in the vault or Ollama blobs.",
                    req.model_id
                )
            })?;

        let preset = settings.model_launch_presets.get(&target_local.id);
        let eff_ctx = preset.map(|p| p.ctx_size).unwrap_or(settings.local_ctx_size);
        let eff_ngl = preset
            .map(|p| p.gpu_layers)
            .unwrap_or(settings.local_gpu_layers);
        let eff_kv = KvCacheQuant::from_str_lossy(
            preset
                .map(|p| p.kv_cache_type.as_str())
                .unwrap_or(&settings.local_kv_cache_type),
        );

        let status = server_mgr.server_status().await;
        if !status.running || status.model_id.as_deref() != Some(&target_local.id) {
            server_mgr
                .start_local_model_with_kv(
                    gate,
                    target_local,
                    settings.local_server_port,
                    eff_ctx,
                    eff_ngl,
                    settings.expose_local_api,
                    eff_kv,
                )
                .await?;
        }

        let (backend, endpoint, token, model_name) = server_mgr
            .active_endpoint_and_token()
            .await
            .ok_or_else(|| anyhow::anyhow!("Local model server is not active."))?;

        let active_status = server_mgr.server_status().await;
        let has_images = req.messages.iter().any(|m| !m.images.is_empty());
        let adjusted_req;
        let effective_req = if backend == ActiveServerBackend::LlamaServer
            && has_images
            && !active_status.has_mmproj
        {
            adjusted_req = strip_images_with_vision_hint(
                req,
                "active local GGUF model has no companion --mmproj vision projector",
            );
            &adjusted_req
        } else {
            req
        };

        let mut resp = match backend {
            ActiveServerBackend::LlamaServer => {
                match complete_openai_compat(
                    gate,
                    store,
                    &format!("{endpoint}/v1/chat/completions"),
                    token.as_deref(),
                    &model_name,
                    effective_req,
                    "local_inference",
                )
                .await
                {
                    Ok(ok) => ok,
                    Err(first_err) if is_local_transport_error(&first_err.to_string()) => {
                        let st = server_mgr.server_status().await;
                        if !st.running {
                            server_mgr
                                .start_local_model_with_kv(
                                    gate,
                                    target_local,
                                    settings.local_server_port,
                                    eff_ctx,
                                    eff_ngl,
                                    settings.expose_local_api,
                                    eff_kv,
                                )
                                .await?;
                        } else {
                            tokio::time::sleep(Duration::from_millis(250)).await;
                        }
                        let (next_backend, next_endpoint, next_token, next_model_name) =
                            server_mgr
                                .active_endpoint_and_token()
                                .await
                                .ok_or(first_err)?;
                        if next_backend != ActiveServerBackend::LlamaServer {
                            anyhow::bail!(
                                "Local model backend changed unexpectedly during recovery."
                            );
                        }
                        let retry_resp = complete_openai_compat(
                            gate,
                            store,
                            &format!("{next_endpoint}/v1/chat/completions"),
                            next_token.as_deref(),
                            &next_model_name,
                            effective_req,
                            "local_inference",
                        )
                        .await;
                        match retry_resp {
                            Ok(ok) => ok,
                            Err(retry_err) => {
                                let post_status = server_mgr.server_status().await;
                                if let Some(diag) = post_status.last_error {
                                    anyhow::bail!("{retry_err} ({diag})");
                                }
                                return Err(retry_err);
                            }
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
            ActiveServerBackend::OllamaLoopback => {
                complete_ollama_loopback(gate, store, &endpoint, &model_name, effective_req)
                    .await?
            }
            ActiveServerBackend::None => anyhow::bail!("Local model backend not initialized."),
        };
        resp.actual_model_id = req.model_id.clone();
        server_mgr
            .record_live_metrics(resp.tokens_per_sec, resp.ttft_ms, resp.completion_tokens)
            .await;
        return Ok((resp, None));
    }

    // 2. Cloud catalog routing
    let entry = catalog.iter().find(|c| c.id == req.model_id);
    let cloud_supports_vision = entry.map(|e| e.supports_vision).unwrap_or(true);
    let cloud_adjusted_req;
    let effective_cloud_req = if !cloud_supports_vision
        && req.messages.iter().any(|m| !m.images.is_empty())
    {
        cloud_adjusted_req = strip_images_with_vision_hint(req, "selected text-only cloud model");
        &cloud_adjusted_req
    } else {
        req
    };
    let provider = entry
        .map(|e| e.provider)
        .unwrap_or_else(|| infer_provider_from_id(&effective_cloud_req.model_id));

    let (mut resp, rate_headers) = match provider {
        ProviderKind::GoogleGemini => {
            if settings.api_keys.gemini_api_key.trim().is_empty() {
                anyhow::bail!(
                    "Gemini API key is not configured. Open Settings -> Cloud Keys & Models to add your Google AI / Gemini API key (or switch to a Local model)."
                );
            }
            let supports_thinking = entry.map(|e| e.supports_thinking).unwrap_or_else(|| {
                let lower = effective_cloud_req.model_id.to_ascii_lowercase();
                lower.contains("thinking") || lower.contains("gemini-3-flash")
            });
            let supports_tools = entry.map(|e| e.supports_tools).unwrap_or_else(|| {
                !effective_cloud_req
                    .model_id
                    .to_ascii_lowercase()
                    .starts_with("gemma")
            });
            complete_gemini(
                gate,
                store,
                &settings.api_keys.gemini_api_key,
                effective_cloud_req,
                supports_thinking,
                supports_tools,
            )
            .await?
        }
        ProviderKind::Anthropic => {
            if settings.api_keys.anthropic_api_key.trim().is_empty() {
                anyhow::bail!("Anthropic API key is not configured. Add it in Settings -> Cloud Keys & Models.");
            }
            complete_anthropic(
                gate,
                store,
                &settings.api_keys.anthropic_api_key,
                effective_cloud_req,
            )
            .await?
        }
        ProviderKind::OpenRouter => {
            if settings.api_keys.openrouter_api_key.trim().is_empty() {
                anyhow::bail!("OpenRouter API key is not configured. Add it in Settings -> Cloud Keys & Models.");
            }
            complete_openai_compat_with_headers(
                gate,
                store,
                "https://openrouter.ai/api/v1/chat/completions",
                Some(settings.api_keys.openrouter_api_key.trim()),
                &effective_cloud_req.model_id,
                effective_cloud_req,
                "openrouter_api",
            )
            .await?
        }
        ProviderKind::OpenAiCompat => {
            let base = settings.api_keys.openai_compat_base_url.trim().trim_end_matches('/');
            if base.is_empty() {
                anyhow::bail!("Custom OpenAI-compatible Base URL is not configured.");
            }
            let key = settings.api_keys.openai_compat_api_key.trim();
            complete_openai_compat_with_headers(
                gate,
                store,
                &format!("{base}/chat/completions"),
                if key.is_empty() { None } else { Some(key) },
                &effective_cloud_req.model_id,
                effective_cloud_req,
                "openai_compat_api",
            )
            .await?
        }
        ProviderKind::LocalLlama | ProviderKind::LocalOllama => {
            anyhow::bail!("Local provider must use local:: model prefix.");
        }
    };

    resp.actual_model_id = req.model_id.clone();
    Ok((resp, Some(rate_headers)))
}

fn strip_images_with_vision_hint(req: &CompletionRequest, reason: &str) -> CompletionRequest {
    let mut cloned = req.clone();
    for m in &mut cloned.messages {
        if !m.images.is_empty() {
            let count = m.images.len();
            m.images.clear();
            m.content.push_str(&format!(
                "\n[Attached image(s) ({count}) cannot be viewed directly by this model ({reason}). Call the `delegate_vision` tool with a clear `prompt` to inspect them via the Vision Sub-Agent.]"
            ));
        }
    }
    cloned
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FallbackChoicePrompt {
    pub failed_model_id: String,
    pub error_summary: String,
    pub reason: String,
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone)]
pub enum CompletionOutcome {
    Completed(CompletionResponse),
    NeedsFallbackChoice(FallbackChoicePrompt),
}

pub async fn complete(
    gate: &NetworkGate,
    store: &CinderStore,
    server_mgr: &ServerManager,
    local_models: &[LocalModelEntry],
    req: CompletionRequest,
) -> anyhow::Result<CompletionResponse> {
    match complete_interactive(gate, store, server_mgr, local_models, req).await? {
        CompletionOutcome::Completed(resp) => Ok(resp),
        CompletionOutcome::NeedsFallbackChoice(prompt) => {
            anyhow::bail!(
                "Model '{}' failed ({}). Retry or select another model.",
                prompt.failed_model_id,
                prompt.error_summary
            )
        }
    }
}

pub async fn complete_interactive(
    gate: &NetworkGate,
    store: &CinderStore,
    server_mgr: &ServerManager,
    local_models: &[LocalModelEntry],
    req: CompletionRequest,
) -> anyhow::Result<CompletionOutcome> {
    let settings = store.snapshot().await.settings;
    let (catalog, _) = store.build_cloud_catalog_and_quotas().await;

    let first_attempt = complete_single(
        gate,
        store,
        &settings,
        server_mgr,
        local_models,
        &catalog,
        &req,
    )
    .await;

    let (resp, maybe_rate_headers, usage_model_id) = match first_attempt {
        Ok((resp, headers)) => (resp, headers, req.model_id.clone()),
        Err(first_err) => {
            let raw_err = first_err.to_string();
            let (should_switch, should_block, reason) = classify_provider_error(&raw_err);
            let is_local = req.model_id.starts_with("local::");

            if should_block && !is_local {
                let _ = store.mark_model_blocked(&req.model_id, reason).await;
            }

            // Always try a single transient retry on the user's chosen primary model BEFORE switching or prompting.
            if !is_local && should_switch && !should_block {
                tracing::warn!(
                    model = %req.model_id,
                    reason = reason,
                    "Transient provider error; retrying primary model after 800ms"
                );
                tokio::time::sleep(Duration::from_millis(800)).await;
                let (retry_catalog, _) = store.build_cloud_catalog_and_quotas().await;
                if let Ok((retry_resp, retry_headers)) = complete_single(
                    gate,
                    store,
                    &settings,
                    server_mgr,
                    local_models,
                    &retry_catalog,
                    &req,
                )
                .await
                {
                    if let Some(headers) = retry_headers {
                        let _ = store
                            .record_usage(
                                &req.model_id,
                                retry_resp.prompt_tokens,
                                retry_resp.completion_tokens,
                                retry_resp.thinking_tokens,
                                headers.rem_req,
                                headers.lim_req,
                                headers.rem_tok,
                                headers.lim_tok,
                            )
                            .await;
                    }
                    return Ok(CompletionOutcome::Completed(retry_resp));
                }
            }

            let effective_policy = if !settings.auto_switch_models {
                FallbackPolicy::Strict
            } else {
                settings.fallback_policy
            };

            if !should_switch || effective_policy == FallbackPolicy::Strict {
                anyhow::bail!("{}", format_clean_provider_error(&raw_err));
            }

            let failed_provider = if is_local {
                ProviderKind::LocalLlama
            } else {
                catalog
                    .iter()
                    .find(|c| c.id == req.model_id)
                    .map(|e| e.provider)
                    .unwrap_or_else(|| infer_provider_from_id(&req.model_id))
            };

            let (fresh_catalog, _) = store.build_cloud_catalog_and_quotas().await;
            let needs_tools = !req.tools.is_empty();
            let needs_vision = req.messages.iter().any(|m| !m.images.is_empty());
            let allow_cloud = gate.mode() == harness_net::PrivacyMode::Hybrid;

            if effective_policy == FallbackPolicy::Ask {
                let candidates = build_fallback_candidates_for_request(
                    &req.model_id,
                    failed_provider,
                    &fresh_catalog,
                    local_models,
                    &settings.fallback_chain,
                    true,
                    settings.fallback_to_local,
                    allow_cloud,
                    needs_tools,
                    needs_vision,
                );
                return Ok(CompletionOutcome::NeedsFallbackChoice(FallbackChoicePrompt {
                    failed_model_id: req.model_id.clone(),
                    error_summary: format_clean_provider_error(&raw_err),
                    reason: reason.to_string(),
                    candidates: candidates.into_iter().take(3).collect(),
                }));
            }

            // FallbackPolicy::AutoChain: obey user's explicit chain if configured; otherwise auto-discover.
            let allow_auto = settings.fallback_chain.is_empty();
            let candidates = build_fallback_candidates_for_request(
                &req.model_id,
                failed_provider,
                &fresh_catalog,
                local_models,
                &settings.fallback_chain,
                allow_auto,
                settings.fallback_to_local,
                allow_cloud,
                needs_tools,
                needs_vision,
            );

            if candidates.is_empty() {
                anyhow::bail!("{}", format_clean_provider_error(&raw_err));
            }

            let mut last_fb_err = String::new();
            let mut switched_ok: Option<(CompletionResponse, Option<RateHeaders>, String)> = None;

            for cand_id in candidates.into_iter().take(3) {
                let mut fb_req = req.clone();
                fb_req.model_id = cand_id.clone();
                match complete_single(
                    gate,
                    store,
                    &settings,
                    server_mgr,
                    local_models,
                    &fresh_catalog,
                    &fb_req,
                )
                .await
                {
                    Ok((mut fb_resp, fb_headers)) => {
                        tracing::info!(
                            from = %req.model_id,
                            to = %cand_id,
                            reason = reason,
                            "Provider fallback switched model for turn"
                        );
                        let note = format!(
                            "[Fallback] Model '{}' hit {} — continued this turn on '{}'.",
                            req.model_id, reason, cand_id
                        );
                        fb_resp.thinking = Some(match fb_resp.thinking.take() {
                            Some(prev) if !prev.trim().is_empty() => format!("{note}\n\n{prev}"),
                            _ => note,
                        });
                        fb_resp.actual_model_id = cand_id.clone();
                        fb_resp.switched_from = Some(req.model_id.clone());
                        fb_resp.switch_reason = Some(reason.to_string());
                        switched_ok = Some((fb_resp, fb_headers, cand_id));
                        break;
                    }
                    Err(fb_err) => {
                        let fb_raw = fb_err.to_string();
                        let (_, fb_block, fb_reason) = classify_provider_error(&fb_raw);
                        if fb_block && !cand_id.starts_with("local::") {
                            let _ = store.mark_model_blocked(&cand_id, fb_reason).await;
                        }
                        last_fb_err = format!(
                            "{cand_id}: {}",
                            format_clean_provider_error(&fb_raw)
                        );
                    }
                }
            }

            match switched_ok {
                Some(ok) => ok,
                None => anyhow::bail!(
                    "Model '{}' failed ({}) and fallback chain failed ({})",
                    req.model_id,
                    format_clean_provider_error(&raw_err),
                    last_fb_err
                ),
            }
        }
    };

    if let Some(headers) = maybe_rate_headers {
        store
            .record_usage(
                &usage_model_id,
                resp.prompt_tokens,
                resp.completion_tokens,
                resp.thinking_tokens,
                headers.rem_req,
                headers.lim_req,
                headers.rem_tok,
                headers.lim_tok,
            )
            .await?;
    }

    Ok(CompletionOutcome::Completed(resp))
}

/// Adaptive `(first_byte_timeout, chunk_stall_timeout)` tuned per backend and model class.
pub fn adaptive_timeouts_for_request(model_id: &str, is_local: bool) -> (Duration, Duration) {
    if is_local {
        return (Duration::from_secs(120), Duration::from_secs(120));
    }
    let lower = model_id.to_ascii_lowercase();
    let is_reasoning = lower.contains("thinking")
        || lower.contains("reason")
        || lower.contains("-r1")
        || lower.contains("deepseek-r1")
        || lower.contains("qwq")
        || lower.contains("/o1")
        || lower.contains("/o3")
        || lower.contains("/o4")
        || lower.starts_with("o1")
        || lower.starts_with("o3")
        || lower.starts_with("o4")
        || lower.contains("gpt-5")
        || lower.contains("gpt-6")
        || lower.contains("opus")
        || lower.contains("sonnet")
        || lower.contains("gemini-2.5")
        || lower.contains("gemini-3");
    if is_reasoning {
        (Duration::from_secs(120), Duration::from_secs(90))
    } else {
        (Duration::from_secs(60), Duration::from_secs(45))
    }
}

pub fn is_local_transport_error(err_str: &str) -> bool {
    let lower = err_str.to_ascii_lowercase();
    lower.contains("connection")
        || lower.contains("error sending request")
        || lower.contains("channel closed")
        || lower.contains("eof")
        || lower.contains("broken pipe")
        || lower.contains("reset")
}

pub fn classify_provider_error(err_str: &str) -> (bool, bool, &'static str) {
    let lower = err_str.to_ascii_lowercase();
    if lower.contains("context length")
        || lower.contains("maximum context")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || lower.contains("context_length_exceeded")
    {
        return (false, false, "context length exceeded");
    }
    if err_str.contains("HTTP 402")
        || lower.contains("payment required")
        || lower.contains("insufficient credits")
        || lower.contains("credit balance is too low")
        || lower.contains("requires more credits")
    {
        return (true, true, "requires paid credits / payment required");
    }
    if lower.contains("limit: 0")
        || err_str.contains("HTTP 404")
        || err_str.contains("NOT_FOUND")
        || lower.contains("no endpoints found")
        || lower.contains("not a valid model")
        || lower.contains("model not found")
    {
        return (true, true, "0 quota / unavailable on current API tier");
    }
    if err_str.contains("HTTP 429")
        || err_str.contains("RESOURCE_EXHAUSTED")
        || lower.contains("too many requests")
        || lower.contains("rate limit")
        || lower.contains("rate_limit")
        || lower.contains("quota exceeded")
    {
        return (true, false, "rate limit / quota exhausted");
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return (true, false, "request timed out");
    }
    if is_local_transport_error(err_str) {
        return (true, false, "connection dropped / reset");
    }
    if err_str.contains("HTTP 500")
        || err_str.contains("HTTP 503")
        || err_str.contains("HTTP 529")
        || err_str.contains("HTTP 502")
        || err_str.contains("HTTP 504")
        || lower.contains("overloaded")
        || lower.contains("provider returned error")
        || lower.contains("bad gateway")
        || lower.contains("service unavailable")
        || lower.contains("temporarily unavailable")
        || err_str.contains("UNAVAILABLE")
        || err_str.contains("INTERNAL")
    {
        return (true, false, "provider overloaded / temporarily unavailable");
    }
    if err_str.contains("HTTP 401") || err_str.contains("HTTP 403") {
        return (true, false, "authentication / access denied");
    }
    (false, false, "provider error")
}

fn is_vision_capable_local_entry(m: &LocalModelEntry) -> bool {
    if m.mmproj_path.is_some() {
        return true;
    }
    let l = m.id.to_ascii_lowercase();
    l.contains("gemma4")
        || l.contains("gemma-4")
        || l.contains("gemma3")
        || l.contains("gemma-3")
        || l.contains("qwen3.5")
        || l.contains("qwen2.5-vl")
        || l.contains("qwen2-vl")
        || l.contains("-vl")
        || l.contains("vision")
        || l.contains("llava")
        || l.contains("minicpm-v")
        || l.contains("pixtral")
}

#[allow(clippy::too_many_arguments)]
pub fn build_fallback_candidates_for_request(
    failed_id: &str,
    failed_provider: ProviderKind,
    catalog: &[ModelCatalogEntry],
    local_models: &[LocalModelEntry],
    fallback_chain: &[String],
    allow_auto_discovery: bool,
    fallback_to_local: bool,
    allow_cloud: bool,
    needs_tools: bool,
    needs_vision: bool,
) -> Vec<String> {
    const GEMINI_PRIORITY: &[&str] = &[
        "gemini-3-flash-preview",
        "gemini-3.5-flash-lite",
        "gemini-3.1-flash-lite",
        "gemini-3.6-flash",
        "gemini-flash-lite-latest",
        "gemini-3.1-flash-lite-preview",
        "gemma-4-26b-a4b-it",
    ];

    let is_cloud_eligible = |c: &ModelCatalogEntry| -> bool {
        allow_cloud
            && c.reachable
            && !c.requires_payment
            && (!needs_tools || c.supports_tools)
            && (!needs_vision || c.supports_vision)
    };

    let is_id_eligible = |id: &str| -> bool {
        let tid = id.trim();
        if tid.is_empty() || tid == failed_id {
            return false;
        }
        if tid.starts_with("local::") {
            local_models.iter().any(|m| {
                m.id == tid
                    && !m.is_embedding
                    && m.is_valid_gguf
                    && (!needs_vision || is_vision_capable_local_entry(m))
            })
        } else {
            catalog.iter().any(|c| c.id == tid && is_cloud_eligible(c))
        }
    };

    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |id: &str| {
        let tid = id.trim();
        if !tid.is_empty() && tid != failed_id && !out.iter().any(|x| x == tid) {
            out.push(tid.to_string());
        }
    };

    // 1. User's explicit ordered fallback chain comes strictly first.
    for cand in fallback_chain {
        if is_id_eligible(cand) {
            push_unique(cand);
        }
    }

    if !allow_auto_discovery {
        return out;
    }

    // 2. Same-provider free reachable cloud fallbacks
    if allow_cloud {
        if failed_provider == ProviderKind::GoogleGemini {
            for pref in GEMINI_PRIORITY {
                if catalog
                    .iter()
                    .any(|c| c.id == *pref && c.provider == ProviderKind::GoogleGemini && is_cloud_eligible(c))
                {
                    push_unique(pref);
                }
            }
        }
        for c in catalog
            .iter()
            .filter(|c| c.provider == failed_provider && is_cloud_eligible(c))
        {
            push_unique(&c.id);
        }

        // 3. Cross-provider reachable free cloud models
        let provider_order = [
            ProviderKind::GoogleGemini,
            ProviderKind::Anthropic,
            ProviderKind::OpenRouter,
            ProviderKind::OpenAiCompat,
        ];
        for p in provider_order {
            if p == failed_provider {
                continue;
            }
            if p == ProviderKind::GoogleGemini {
                for pref in GEMINI_PRIORITY {
                    if catalog.iter().any(|c| {
                        c.id == *pref && c.provider == ProviderKind::GoogleGemini && is_cloud_eligible(c)
                    }) {
                        push_unique(pref);
                    }
                }
            }
            for c in catalog
                .iter()
                .filter(|c| c.provider == p && is_cloud_eligible(c))
            {
                push_unique(&c.id);
            }
        }
    }

    // 4. Optional fallback to local GGUF/Ollama models (only when opted in)
    if fallback_to_local {
        let mut locals: Vec<&LocalModelEntry> = local_models
            .iter()
            .filter(|m| {
                !m.is_embedding
                    && m.is_valid_gguf
                    && m.id != failed_id
                    && (!needs_vision || is_vision_capable_local_entry(m))
            })
            .collect();
        locals.sort_by_key(|m| m.vram_fit.estimated_total_mb);
        for m in locals {
            push_unique(&m.id);
        }
    }

    out
}

pub fn build_fallback_candidates(
    failed_id: &str,
    failed_provider: ProviderKind,
    catalog: &[ModelCatalogEntry],
    local_models: &[LocalModelEntry],
    fallback_to_local: bool,
) -> Vec<String> {
    build_fallback_candidates_for_request(
        failed_id,
        failed_provider,
        catalog,
        local_models,
        &[],
        true,
        fallback_to_local,
        true,
        false,
        false,
    )
}

pub fn format_clean_provider_error(raw: &str) -> String {
    if let Some(json_start) = raw.find('{') {
        let prefix = raw[..json_start].trim().trim_end_matches(':').trim();
        let json_part = &raw[json_start..];
        if let Ok(val) = serde_json::from_str::<Value>(json_part) {
            if let Some(msg) = val["error"]["message"].as_str() {
                let first_line = msg.lines().next().unwrap_or(msg).trim();
                let short_msg: String = first_line.chars().take(240).collect();
                return if prefix.is_empty() {
                    short_msg
                } else {
                    format!("{prefix}: {short_msg}")
                };
            }
        }
    }
    raw.chars().take(280).collect()
}

fn infer_provider_from_id(id: &str) -> ProviderKind {
    let lower = id.to_ascii_lowercase();
    if lower.starts_with("gemini-") || lower.starts_with("gemma-") {
        ProviderKind::GoogleGemini
    } else if lower.starts_with("claude-") {
        ProviderKind::Anthropic
    } else if lower.contains('/') {
        ProviderKind::OpenRouter
    } else {
        ProviderKind::OpenAiCompat
    }
}

#[derive(Default)]
struct RateHeaders {
    rem_req: Option<u64>,
    lim_req: Option<u64>,
    rem_tok: Option<u64>,
    lim_tok: Option<u64>,
}

fn extract_rate_headers(headers: &HeaderMap) -> RateHeaders {
    let parse_h = |names: &[&str]| -> Option<u64> {
        for n in names {
            if let Some(val) = headers.get(*n).and_then(|v| v.to_str().ok()) {
                if let Ok(parsed) = val.trim().parse::<u64>() {
                    return Some(parsed);
                }
            }
        }
        None
    };

    RateHeaders {
        rem_req: parse_h(&[
            "x-ratelimit-remaining-requests",
            "anthropic-ratelimit-requests-remaining",
        ]),
        lim_req: parse_h(&[
            "x-ratelimit-limit-requests",
            "anthropic-ratelimit-requests-limit",
        ]),
        rem_tok: parse_h(&[
            "x-ratelimit-remaining-tokens",
            "anthropic-ratelimit-tokens-remaining",
        ]),
        lim_tok: parse_h(&[
            "x-ratelimit-limit-tokens",
            "anthropic-ratelimit-tokens-limit",
        ]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extracts_think_tags_cleanly() {
        let (clean, thought) =
            extract_think_tags("<think>step 1\nstep 2</think>\nFinal answer here.");
        assert_eq!(clean, "Final answer here.");
        assert_eq!(thought.as_deref(), Some("step 1\nstep 2"));

        let (partial_clean, partial_thought) =
            extract_think_tags_streaming("<think>reasoning in progress");
        assert_eq!(partial_clean, "");
        assert_eq!(partial_thought.as_deref(), Some("reasoning in progress"));

        let (orphan_clean, orphan_thought) =
            extract_think_tags("Checking workspace files now.\n</think>\n### Summary\nDone.");
        assert_eq!(orphan_clean, "### Summary\nDone.");
        assert_eq!(
            orphan_thought.as_deref(),
            Some("Checking workspace files now.")
        );

        let (multi_clean, multi_thought) = extract_think_tags(
            "<thinking>first check</thinking>\n\n<thought>second check</thought>\nFinal result.",
        );
        assert_eq!(multi_clean, "Final result.");
        assert_eq!(
            multi_thought.as_deref(),
            Some("first check\n\nsecond check")
        );
    }

    #[test]
    fn classifies_auto_switch_errors_across_providers() {
        let (sw, blk, _) = classify_provider_error("Gemini API HTTP 429: limit: 0 RESOURCE_EXHAUSTED");
        assert!(sw && blk);

        let (sw2, blk2, _) = classify_provider_error("Anthropic API HTTP 529: Overloaded");
        assert!(sw2 && !blk2);

        let (sw3, blk3, _) = classify_provider_error("Endpoint returned HTTP 429 Too Many Requests");
        assert!(sw3 && !blk3);

        let (sw4, blk4, _) = classify_provider_error("Gemini API HTTP 400: invalid argument");
        assert!(!sw4 && !blk4);

        let (sw5, blk5, _) =
            classify_provider_error("Gemini API request timed out after 12s for model 'gemini-3.7-flash'");
        assert!(sw5 && !blk5);

        let (sw6, blk6, _) =
            classify_provider_error("error sending request for url: connection closed before message completed");
        assert!(sw6 && !blk6);

        let (sw7, blk7, r7) =
            classify_provider_error("OpenRouter HTTP 402: Insufficient credits / payment required");
        assert!(sw7 && blk7 && r7.contains("paid credits"));

        let (sw8, blk8, _) =
            classify_provider_error("HTTP 400: maximum context length is 128000 tokens");
        assert!(!sw8 && !blk8);

        let (sw9, blk9, _) =
            classify_provider_error("OpenRouter HTTP 404: No endpoints found for this model");
        assert!(sw9 && blk9);

        let (sw10, blk10, _) =
            classify_provider_error("OpenRouter HTTP 502: Provider returned error");
        assert!(sw10 && !blk10);
    }

    #[test]
    fn evaluates_openrouter_credits_and_free_models() {
        let free_auth = json!({ "data": { "is_free_tier": true, "limit_remaining": null } });
        assert!(!evaluate_openrouter_account_has_credits(&free_auth, None));

        let paid_credits = json!({ "data": { "total_credits": 10.0, "total_usage": 2.5 } });
        assert!(evaluate_openrouter_account_has_credits(
            &free_auth,
            Some(&paid_credits)
        ));

        let exhausted_key = json!({ "data": { "is_free_tier": false, "limit_remaining": 0.0 } });
        assert!(!evaluate_openrouter_account_has_credits(
            &exhausted_key,
            Some(&paid_credits)
        ));

        assert!(is_openrouter_model_free(
            "meta-llama/llama-3.3-70b-instruct:free",
            &json!({ "pricing": { "prompt": "0", "completion": "0" } })
        ));
        assert!(is_openrouter_model_free(
            "custom/zero-cost",
            &json!({ "pricing": { "prompt": "0", "completion": "0.0" } })
        ));
        assert!(!is_openrouter_model_free(
            "anthropic/claude-sonnet-4",
            &json!({ "pricing": { "prompt": "0.000003", "completion": "0.000015" } })
        ));
    }

    #[test]
    fn builds_cross_provider_and_optional_local_fallbacks() {
        use harness_models::{FitTier, LocalModelSource, VramFitAssessment};
        let cat = vec![
            ModelCatalogEntry {
                id: "gemini-3-flash-preview".into(),
                display_name: "Gemini 3 Flash".into(),
                provider: ProviderKind::GoogleGemini,
                context_window: 1_000_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
            ModelCatalogEntry {
                id: "claude-sonnet-4-5".into(),
                display_name: "Claude".into(),
                provider: ProviderKind::Anthropic,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
        ];
        let locals = vec![LocalModelEntry {
            id: "local::qwen3.5:9b".into(),
            name: "qwen3.5:9b".into(),
            source: LocalModelSource::VaultGguf,
            gguf_path: "qwen.gguf".into(),
            ollama_tag: None,
            mmproj_path: None,
            size_bytes: 5_000_000_000,
            quant: "Q4_K_M".into(),
            is_embedding: false,
            is_valid_gguf: true,
            vram_fit: VramFitAssessment {
                tier: FitTier::FitsInVram,
                label: "Full GPU".into(),
                weights_mb: 5000,
                kv_cache_mb: 512,
                compute_buffer_mb: 512,
                estimated_total_mb: 6024,
                recommended_ngl: 99,
            },
        }];

        let cloud_only = build_fallback_candidates(
            "gemini-3-flash-preview",
            ProviderKind::GoogleGemini,
            &cat,
            &locals,
            false,
        );
        assert_eq!(cloud_only, vec!["claude-sonnet-4-5"]);

        let with_local = build_fallback_candidates(
            "gemini-3-flash-preview",
            ProviderKind::GoogleGemini,
            &cat,
            &locals,
            true,
        );
        assert_eq!(with_local, vec!["claude-sonnet-4-5", "local::qwen3.5:9b"]);
    }

    #[test]
    fn fallback_candidates_for_request_honors_user_chain_capabilities_and_strict_discovery() {
        let cat = vec![
            ModelCatalogEntry {
                id: "gemini-3-flash-preview".into(),
                display_name: "Gemini 3 Flash".into(),
                provider: ProviderKind::GoogleGemini,
                context_window: 1_000_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
            ModelCatalogEntry {
                id: "claude-sonnet-4-5".into(),
                display_name: "Claude Sonnet".into(),
                provider: ProviderKind::Anthropic,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
            ModelCatalogEntry {
                id: "openrouter/paid-pro".into(),
                display_name: "Paid Pro".into(),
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
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: true,
            },
            ModelCatalogEntry {
                id: "openrouter/free-chat-only".into(),
                display_name: "Chat Only".into(),
                provider: ProviderKind::OpenRouter,
                context_window: 64_000,
                supports_thinking: false,
                supports_tools: false,
                supports_vision: false,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
            ModelCatalogEntry {
                id: "openrouter/qwen-coder:free".into(),
                display_name: "Qwen Coder Free".into(),
                provider: ProviderKind::OpenRouter,
                context_window: 128_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: false,
                tier_note: String::new(),
                quota_limit: None,
                reachable: true,
                reachability_reason: String::new(),
                antigravity_alias: None,
                prompt_price_per_token: None,
                completion_price_per_token: None,
                requires_payment: false,
            },
        ];

        // With explicit fallback_chain & allow_auto_discovery = false:
        // - Must preserve chain order, filter out paid & non-tool & non-vision models
        // - Must NOT leak gemini-3-flash-preview since auto_discovery is false!
        let chain = vec![
            "openrouter/paid-pro".to_string(),
            "openrouter/free-chat-only".to_string(),
            "openrouter/qwen-coder:free".to_string(),
            "claude-sonnet-4-5".to_string(),
        ];
        let tools_only = build_fallback_candidates_for_request(
            "openai/primary",
            ProviderKind::OpenAiCompat,
            &cat,
            &[],
            &chain,
            false,
            false,
            true,
            true,
            false,
        );
        assert_eq!(
            tools_only,
            vec!["openrouter/qwen-coder:free", "claude-sonnet-4-5"]
        );

        let vision_required = build_fallback_candidates_for_request(
            "openai/primary",
            ProviderKind::OpenAiCompat,
            &cat,
            &[],
            &chain,
            false,
            false,
            true,
            true,
            true,
        );
        assert_eq!(vision_required, vec!["claude-sonnet-4-5"]);

        // Strict Local: allow_cloud = false drops all cloud models
        let strict_local = build_fallback_candidates_for_request(
            "openai/primary",
            ProviderKind::OpenAiCompat,
            &cat,
            &[],
            &chain,
            true,
            false,
            false,
            true,
            false,
        );
        assert!(strict_local.is_empty());
    }

    #[test]
    fn clean_schema_for_gemini_normalizes_mcp_union_types_anyof_defs_and_empty_objects() {
        let mcp_schema = json!({
            "$schema": "http://json-schema.org/draft-07/schema#",
            "$defs": {
                "RefItem": {
                    "type": "object",
                    "additionalProperties": false,
                    "properties": {
                        "label": { "type": "string", "minLength": 1 }
                    },
                    "required": ["label", "missing_field"]
                }
            },
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "repo_path": {
                    "type": "string",
                    "title": "Repo Path",
                    "description": "Path to repo"
                },
                "max_count": {
                    "anyOf": [{ "type": "integer", "exclusiveMinimum": 0 }, { "type": "null" }],
                    "default": null,
                    "description": "Optional limit"
                },
                "revision": {
                    "type": ["string", "null"],
                    "default": null,
                    "description": "Nullable union type list"
                },
                "tags": {
                    "type": "array"
                },
                "item": {
                    "$ref": "#/$defs/RefItem"
                }
            },
            "required": ["repo_path", "nonexistent"]
        });

        let cleaned = clean_schema_for_gemini(&mcp_schema);
        assert_eq!(cleaned["type"], "OBJECT");
        assert!(cleaned.get("$schema").is_none());
        assert!(cleaned.get("$defs").is_none());
        assert!(cleaned.get("additionalProperties").is_none());
        assert_eq!(cleaned["required"], json!(["repo_path"]));

        // Scalar union `["string", "null"]` must become scalar `"STRING"` + `nullable: true`
        let rev = &cleaned["properties"]["revision"];
        assert_eq!(rev["type"], "STRING");
        assert_eq!(rev["nullable"], true);
        assert!(rev.get("default").is_none());

        // Pydantic `anyOf: [{type: integer}, {type: null}]` -> `"INTEGER"` + `nullable: true`
        let mc = &cleaned["properties"]["max_count"];
        assert_eq!(mc["type"], "INTEGER");
        assert_eq!(mc["nullable"], true);
        assert_eq!(mc["description"], "Optional limit");
        assert!(mc.get("exclusiveMinimum").is_none());

        // Array missing `items` gets default `{"type": "STRING"}`
        assert_eq!(cleaned["properties"]["tags"]["type"], "ARRAY");
        assert_eq!(
            cleaned["properties"]["tags"]["items"],
            json!({ "type": "STRING" })
        );

        // `$ref` resolved & `required` filtered to existing properties
        let item = &cleaned["properties"]["item"];
        assert_eq!(item["type"], "OBJECT");
        assert_eq!(item["required"], json!(["label"]));
        assert!(item["properties"]["label"].get("minLength").is_none());

        // Empty-property object loses `"properties"` so declaration builder can omit `parameters`
        let empty_obj = clean_schema_for_gemini(&json!({
            "type": "object",
            "properties": {},
            "additionalProperties": false
        }));
        assert_eq!(empty_obj["type"], "OBJECT");
        assert!(empty_obj.get("properties").is_none());
    }

    #[test]
    fn gemini_and_anthropic_merge_parallel_tool_responses_and_coerce_null_args() {
        let msgs = vec![
            ProviderMessage {
                role: "user".into(),
                content: "Inspect repo".into(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: Vec::new(),
                images: Vec::new(),
            },
            ProviderMessage {
                role: "assistant".into(),
                content: String::new(),
                tool_call_id: None,
                tool_name: None,
                tool_calls: vec![
                    ToolCallRequest {
                        id: "c1".into(),
                        name: "git_status".into(),
                        arguments: Value::Null,
                        thought_signature: Some("sig1".into()),
                    },
                    ToolCallRequest {
                        id: "c2".into(),
                        name: "list_dir".into(),
                        arguments: json!({ "path": "src" }),
                        thought_signature: None,
                    },
                ],
                images: Vec::new(),
            },
            ProviderMessage {
                role: "tool".into(),
                content: "clean".into(),
                tool_call_id: Some("c1".into()),
                tool_name: Some("git_status".into()),
                tool_calls: Vec::new(),
                images: Vec::new(),
            },
            ProviderMessage {
                role: "tool".into(),
                content: "lib.rs".into(),
                tool_call_id: Some("c2".into()),
                tool_name: Some("list_dir".into()),
                tool_calls: Vec::new(),
                images: Vec::new(),
            },
        ];

        let gem = build_gemini_contents(&msgs);
        assert_eq!(gem.len(), 3, "parallel tool responses must merge into 1 user turn");
        assert_eq!(gem[1]["parts"][0]["functionCall"]["args"], json!({}));
        assert_eq!(gem[2]["role"], "user");
        let gem_parts = gem[2]["parts"].as_array().unwrap();
        assert_eq!(gem_parts.len(), 2);
        assert_eq!(gem_parts[0]["functionResponse"]["name"], "git_status");
        assert_eq!(gem_parts[1]["functionResponse"]["name"], "list_dir");

        let ant = build_anthropic_messages(&msgs);
        assert_eq!(ant.len(), 3, "parallel tool_results must merge into 1 user turn");
        assert_eq!(ant[1]["content"][0]["input"], json!({}));
        assert_eq!(ant[2]["role"], "user");
        let ant_blocks = ant[2]["content"].as_array().unwrap();
        assert_eq!(ant_blocks.len(), 2);
        assert_eq!(ant_blocks[0]["type"], "tool_result");
        assert_eq!(ant_blocks[0]["tool_use_id"], "c1");
        assert_eq!(ant_blocks[1]["tool_use_id"], "c2");
    }

    #[test]
    fn build_gemini_contents_injects_skip_thought_signature_validator_for_cross_provider_calls() {
        let no_sig_msgs = vec![ProviderMessage {
            role: "assistant".into(),
            content: String::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: vec![
                ToolCallRequest {
                    id: "l1".into(),
                    name: "read_file".into(),
                    arguments: json!({ "path": "Cargo.toml" }),
                    thought_signature: None,
                },
                ToolCallRequest {
                    id: "l2".into(),
                    name: "list_dir".into(),
                    arguments: json!({ "path": "." }),
                    thought_signature: None,
                },
            ],
            images: Vec::new(),
        }];
        let gem_fallback = build_gemini_contents(&no_sig_msgs);
        assert_eq!(
            gem_fallback[0]["parts"][0]["thoughtSignature"],
            "skip_thought_signature_validator"
        );
        assert!(gem_fallback[0]["parts"][1].get("thoughtSignature").is_none());

        let with_sig_msgs = vec![ProviderMessage {
            role: "assistant".into(),
            content: String::new(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: vec![
                ToolCallRequest {
                    id: "g1".into(),
                    name: "read_file".into(),
                    arguments: json!({ "path": "Cargo.toml" }),
                    thought_signature: Some("sig_real".into()),
                },
                ToolCallRequest {
                    id: "g2".into(),
                    name: "list_dir".into(),
                    arguments: json!({ "path": "." }),
                    thought_signature: None,
                },
            ],
            images: Vec::new(),
        }];
        let gem_real = build_gemini_contents(&with_sig_msgs);
        assert_eq!(gem_real[0]["parts"][0]["thoughtSignature"], "sig_real");
        assert!(gem_real[0]["parts"][1].get("thoughtSignature").is_none());
    }

    #[test]
    fn gemini_contents_includes_native_pdf_inline_data() {
        let msgs = vec![ProviderMessage {
            role: "user".into(),
            content: "Solve task 1 in this PDF".into(),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images: vec![("application/pdf".into(), "JVBERi0xLjQ=".into())],
        }];
        let gem = build_gemini_contents(&msgs);
        assert_eq!(gem[0]["parts"][1]["inlineData"]["mimeType"], "application/pdf");
        assert_eq!(gem[0]["parts"][1]["inlineData"]["data"], "JVBERi0xLjQ=");

        let ant = build_anthropic_messages(&msgs);
        assert_eq!(ant[0]["content"][0]["type"], "document");
        assert_eq!(ant[0]["content"][0]["source"]["media_type"], "application/pdf");
    }

    #[test]
    fn local_transport_error_detector_matches_connection_resets_only() {
        assert!(is_local_transport_error(
            "error sending request for url (http://127.0.0.1:55997/v1/chat/completions)"
        ));
        assert!(is_local_transport_error("connection reset by peer"));
        assert!(!is_local_transport_error("HTTP 400 Bad Request"));
        assert!(!is_local_transport_error("context length exceeded"));
    }

    #[test]
    fn openai_stream_accumulator_assembles_tokens_reasoning_and_chunked_tool_calls() {
        let mut acc = OpenAiStreamAccumulator::default();
        assert!(acc.apply_chunk(&json!({
            "choices": [{ "delta": { "reasoning_content": "Check files first." } }]
        })));
        assert!(acc.apply_chunk(&json!({
            "choices": [{ "delta": { "content": "<think>Hidden</think>Hello " } }]
        })));
        assert!(acc.apply_chunk(&json!({
            "choices": [{ "delta": { "content": "world" } }]
        })));
        assert!(acc.apply_chunk(&json!({
            "choices": [{ "delta": {
                "tool_calls": [{ "index": 0, "id": "call_1", "function": { "name": "read_", "arguments": "{\"path\":" } }]
            }}]
        })));
        assert!(acc.apply_chunk(&json!({
            "choices": [{ "delta": {
                "tool_calls": [{ "index": 0, "function": { "name": "file", "arguments": "\"Cargo.toml\"}" } }]
            }}]
        })));
        let _ = acc.apply_chunk(&json!({
            "usage": { "prompt_tokens": 12, "completion_tokens": 9, "completion_tokens_details": { "reasoning_tokens": 4 } }
        }));

        let (live_th, live_txt) = acc.live_deltas();
        assert!(live_th.contains("Check files first."));
        assert!(live_th.contains("Hidden"));
        assert_eq!(live_txt.trim(), "Hello world");

        let req = CompletionRequest {
            model_id: "openrouter::demo".into(),
            system_prompt: String::new(),
            messages: Vec::new(),
            tools: Vec::new(),
            enable_thinking: true,
            max_tokens: 1024,
            temperature: 0.2,
        };
        let resp = acc.into_response(&req, 42);
        assert_eq!(resp.content.trim(), "Hello world");
        let th = resp.thinking.expect("should preserve combined reasoning");
        assert!(th.contains("Check files first."));
        assert!(th.contains("Hidden"));
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "call_1");
        assert_eq!(resp.tool_calls[0].name, "read_file");
        assert_eq!(resp.tool_calls[0].arguments, json!({ "path": "Cargo.toml" }));
        assert_eq!(resp.prompt_tokens, 12);
        assert_eq!(resp.completion_tokens, 9);
        assert_eq!(resp.thinking_tokens, 4);
    }

    #[test]
    fn anthropic_stream_accumulator_assembles_thinking_text_and_tool_use_deltas() {
        let mut acc = AnthropicStreamAccumulator::default();
        acc.apply_chunk(&json!({
            "type": "message_start",
            "message": { "usage": { "input_tokens": 30 } }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_start",
            "index": 0,
            "content_block": { "type": "thinking" }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_delta",
            "index": 0,
            "delta": { "type": "thinking_delta", "thinking": "Step A" }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_start",
            "index": 1,
            "content_block": { "type": "text" }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_delta",
            "index": 1,
            "delta": { "type": "text_delta", "text": "Reading Cargo.toml." }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_start",
            "index": 2,
            "content_block": { "type": "tool_use", "id": "toolu_1", "name": "read_file", "input": {} }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_delta",
            "index": 2,
            "delta": { "type": "input_json_delta", "partial_json": "{\"path\":" }
        }));
        acc.apply_chunk(&json!({
            "type": "content_block_delta",
            "index": 2,
            "delta": { "type": "input_json_delta", "partial_json": "\"Cargo.toml\"}" }
        }));
        acc.apply_chunk(&json!({
            "type": "message_delta",
            "usage": { "output_tokens": 18 }
        }));

        let resp = acc.into_response("claude-sonnet-4-5", 88);
        assert_eq!(resp.content, "Reading Cargo.toml.");
        assert_eq!(resp.thinking.as_deref(), Some("Step A"));
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "toolu_1");
        assert_eq!(resp.tool_calls[0].name, "read_file");
        assert_eq!(resp.tool_calls[0].arguments, json!({ "path": "Cargo.toml" }));
        assert_eq!(resp.prompt_tokens, 30);
        assert_eq!(resp.completion_tokens, 18);
    }

    #[test]
    fn extracts_gemma_qwen_and_deepseek_inline_tool_calls_and_cleans_text() {
        let gemma = "Let me check that file.\n<|tool_call|>call:read_file{path:<|\"|>src/main.rs<|\"|>,start_line:1}<|tool_call|>";
        let (clean_g, calls_g) =
            extract_fallback_tool_calls_and_clean(gemma, &["read_file", "list_dir"]);
        assert_eq!(clean_g, "Let me check that file.");
        assert_eq!(calls_g.len(), 1);
        assert_eq!(calls_g[0].name, "read_file");
        assert_eq!(calls_g[0].arguments["path"], "src/main.rs");
        assert_eq!(calls_g[0].arguments["start_line"], 1);

        let gemma_nested = "<|tool_call|>call:submit_plan{plan_title:<|\"|>Site<|\"|>,plan_steps:[{description:<|\"|>Step 1<|\"|>,file_path:<|\"|>a.rs<|\"|>}]}<|tool_call|>";
        let (clean_gn, calls_gn) =
            extract_fallback_tool_calls_and_clean(gemma_nested, &["submit_plan"]);
        assert!(clean_gn.is_empty());
        assert_eq!(calls_gn.len(), 1);
        assert_eq!(calls_gn[0].name, "submit_plan");
        assert_eq!(calls_gn[0].arguments["plan_steps"][0]["file_path"], "a.rs");

        let qwen = "Scanning files...\n<tool_call>\n{\"name\":\"list_dir\",\"arguments\":{\"path\":\"src\"}}\n</tool_call>\n<tool_call>\n{\"name\":\"read_file\",\"arguments\":\"{\\\"path\\\":\\\"Cargo.toml\\\"}\"}\n</tool_call>";
        let (clean_q, calls_q) =
            extract_fallback_tool_calls_and_clean(qwen, &["list_dir", "read_file"]);
        assert_eq!(clean_q, "Scanning files...");
        assert_eq!(calls_q.len(), 2);
        assert_eq!(calls_q[0].name, "list_dir");
        assert_eq!(calls_q[0].arguments, json!({ "path": "src" }));
        assert_eq!(calls_q[1].name, "read_file");
        assert_eq!(calls_q[1].arguments, json!({ "path": "Cargo.toml" }));

        let deepseek = "Searching repository.\n<｜tool▁calls▁begin｜><｜tool▁call▁begin｜>function<｜tool▁sep｜>grep_search\n```json\n{\"query\":\"TODO\"}\n```<｜tool▁call▁end｜><｜tool▁calls▁end｜>";
        let (clean_d, calls_d) = extract_fallback_tool_calls_and_clean(deepseek, &["grep_search"]);
        assert_eq!(clean_d, "Searching repository.");
        assert_eq!(calls_d.len(), 1);
        assert_eq!(calls_d[0].name, "grep_search");
        assert_eq!(calls_d[0].arguments, json!({ "query": "TODO" }));
    }

    #[test]
    fn inline_tool_parser_respects_allowlist_and_live_stripper() {
        let disallowed =
            "Documentation example:\n<tool_call>{\"name\":\"unknown_tool\",\"arguments\":{}}</tool_call>";
        let (clean, calls) = extract_fallback_tool_calls_and_clean(disallowed, &["read_file"]);
        assert!(calls.is_empty());
        assert_eq!(clean, disallowed);

        let streaming = "Checking now.\n<|tool_call|>call:read_file{path:<|\"|>Cargo.toml";
        assert_eq!(strip_live_inline_tool_markup(streaming), "Checking now.");
    }

    #[test]
    fn expanded_inline_tool_parser_handles_llama_fenced_arrays_and_trailing_commas() {
        // Llama-3 / Hermes `<function=name>{...}</function>`
        let llama = "Reading file.\n<function=read_file>{\"path\":\"src/lib.rs\",}</function>";
        let (clean_l, calls_l) =
            extract_fallback_tool_calls_and_clean(llama, &["read_file", "list_dir"]);
        assert_eq!(clean_l, "Reading file.");
        assert_eq!(calls_l.len(), 1);
        assert_eq!(calls_l[0].name, "read_file");
        assert_eq!(calls_l[0].arguments["path"], "src/lib.rs");

        // Qwen array inside <tool_call> + single-quoted values
        let qwen_arr = "<tool_call>[{\"name\": \"list_dir\", \"arguments\": {'path': 'crates',}}]</tool_call>";
        let (_, calls_qa) =
            extract_fallback_tool_calls_and_clean(qwen_arr, &["list_dir", "read_file"]);
        assert_eq!(calls_qa.len(), 1);
        assert_eq!(calls_qa[0].name, "list_dir");
        assert_eq!(calls_qa[0].arguments["path"], "crates");

        // Fenced ```tool_call block works while plain ```json code blocks remain untouched
        let fenced = "Here:\n```tool_call\n{\"name\":\"read_file\",\"arguments\":{\"path\":\"README.md\"}}\n```\nAnd normal json:\n```json\n{\"name\":\"read_file\",\"arguments\":{\"path\":\"ignored.md\"}}\n```";
        let (clean_f, calls_f) =
            extract_fallback_tool_calls_and_clean(fenced, &["read_file"]);
        assert_eq!(calls_f.len(), 1);
        assert_eq!(calls_f[0].arguments["path"], "README.md");
        assert!(clean_f.contains("```json"));

        assert!(has_unparsed_tool_call_markup("oops <tool_call>{bad json</tool_call>"));
        assert!(!has_unparsed_tool_call_markup("Normal assistant response."));
    }

    #[test]
    fn openai_stream_accumulator_extracts_llama_cpp_timings_and_local_fallback() {
        let mut acc = OpenAiStreamAccumulator::default();
        acc.apply_chunk(&json!({
            "choices": [{ "delta": { "content": "Hello from local model!" } }],
            "timings": { "prompt_n": 42, "predicted_n": 7 }
        }));
        let req = CompletionRequest {
            model_id: "local::qwen3.5:9b".into(),
            system_prompt: "sys".into(),
            messages: vec![],
            tools: vec![],
            enable_thinking: false,
            max_tokens: 256,
            temperature: 0.2,
        };
        let resp = acc.into_response(&req, 100);
        assert_eq!(resp.prompt_tokens, 42);
        assert_eq!(resp.completion_tokens, 7);

        let mut acc_fallback = OpenAiStreamAccumulator::default();
        acc_fallback.apply_chunk(&json!({
            "choices": [{ "delta": { "content": "Generated forty-six characters of output text!" } }]
        }));
        let resp_fb = acc_fallback.into_response(&req, 50);
        assert!(resp_fb.prompt_tokens >= 1);
        assert!(resp_fb.completion_tokens >= 10);
    }

    #[test]
    fn openrouter_priority_ranks_major_vendors_ahead_of_long_tail() {
        let mut ids = [
            "nousresearch/hermes-3-llama-3.1-405b".to_string(),
            "deepseek/deepseek-r1".to_string(),
            "google/gemini-2.5-pro".to_string(),
            "openai/gpt-4.1".to_string(),
            "anthropic/claude-sonnet-4".to_string(),
        ];
        ids.sort_by_key(|a| openrouter_model_priority_rank(a));
        assert_eq!(ids[0], "anthropic/claude-sonnet-4");
        assert_eq!(ids[1], "openai/gpt-4.1");
        assert_eq!(ids[2], "google/gemini-2.5-pro");
        assert_eq!(ids[3], "deepseek/deepseek-r1");
        assert_eq!(ids[4], "nousresearch/hermes-3-llama-3.1-405b");
    }

    #[test]
    fn openrouter_filter_rejects_batch_and_non_chat_models() {
        assert!(is_unsupported_openrouter_chat_model(
            "openai/gpt-6.2-astra-pro:batch"
        ));
        assert!(is_unsupported_openrouter_chat_model(
            "openai/text-embedding-3-large"
        ));
        assert!(!is_unsupported_openrouter_chat_model(
            "openai/gpt-6.2-astra-pro"
        ));
        assert!(!is_unsupported_openrouter_chat_model(
            "anthropic/claude-sonnet-4"
        ));
    }

    #[test]
    fn adaptive_timeouts_tune_local_reasoning_and_fast_models() {
        assert_eq!(
            adaptive_timeouts_for_request("local::qwen3", true),
            (Duration::from_secs(120), Duration::from_secs(120))
        );
        assert_eq!(
            adaptive_timeouts_for_request("anthropic/claude-sonnet-4", false),
            (Duration::from_secs(120), Duration::from_secs(90))
        );
        assert_eq!(
            adaptive_timeouts_for_request("deepseek/deepseek-r1", false),
            (Duration::from_secs(120), Duration::from_secs(90))
        );
        assert_eq!(
            adaptive_timeouts_for_request("meta-llama/llama-3.1-8b-instruct", false),
            (Duration::from_secs(60), Duration::from_secs(45))
        );
    }
}

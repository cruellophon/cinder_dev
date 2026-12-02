use crate::format_clean_provider_error;
use harness_net::NetworkGate;
use harness_store::{
    is_viable_gemini_chat_model, sort_gemini_models_by_priority, CinderStore, ModelCatalogEntry,
    ModelQuotaLimit, ProviderKind,
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

#[derive(Debug, Deserialize)]
pub(crate) struct GeminiModelsListResp {
    models: Option<Vec<GeminiModelRaw>>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GeminiModelRaw {
    name: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    description: Option<String>,
    #[serde(rename = "inputTokenLimit")]
    input_token_limit: Option<u64>,
    #[serde(rename = "supportedGenerationMethods")]
    supported_generation_methods: Option<Vec<String>>,
}

#[derive(Debug, Clone)]
pub(crate) enum GeminiProbeOutcome {
    Available,
    PaymentRequired(String),
    Unreachable(String),
}

pub(crate) async fn probe_gemini_model_status(
    gate: &NetworkGate,
    api_key: &str,
    model_id: &str,
) -> GeminiProbeOutcome {
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model_id
    );
    let Ok(builder) = gate.request(Method::POST, &url, "gemini_model_live_probe") else {
        return GeminiProbeOutcome::Unreachable("Blocked by Strict Local privacy mode".into());
    };
    let req = builder
        .header("x-goog-api-key", api_key.trim())
        .json(&json!({
            "contents": [{ "role": "user", "parts": [{ "text": "ok" }] }],
            "generationConfig": { "maxOutputTokens": 1 }
        }));

    let Ok(Ok(resp)) = tokio::time::timeout(Duration::from_secs(4), req.send()).await else {
        return GeminiProbeOutcome::Unreachable("Probe timed out / unreachable".into());
    };
    let status = resp.status();
    if status.is_success() {
        return GeminiProbeOutcome::Available;
    }
    let body = resp.text().await.unwrap_or_default();
    let lower = body.to_ascii_lowercase();
    if status.as_u16() == 402
        || lower.contains("billing")
        || lower.contains("paid tier")
        || lower.contains("enable billing")
        || (lower.contains("limit: 0") && lower.contains("free_tier"))
    {
        GeminiProbeOutcome::PaymentRequired(format!(
            "HTTP {} · Requires paid billing tier",
            status.as_u16()
        ))
    } else if lower.contains("limit: 0") {
        GeminiProbeOutcome::PaymentRequired("Quota limit is 0 on free tier (paid plan required)".into())
    } else if status.as_u16() == 404 {
        GeminiProbeOutcome::Unreachable("HTTP 404 · Not available on this endpoint".into())
    } else {
        GeminiProbeOutcome::Unreachable(format!("HTTP {} · Unavailable", status.as_u16()))
    }
}

pub async fn probe_gemini_model_live(gate: &NetworkGate, api_key: &str, model_id: &str) -> bool {
    matches!(
        probe_gemini_model_status(gate, api_key, model_id).await,
        GeminiProbeOutcome::Available
    )
}

pub async fn sync_google_models(
    gate: &NetworkGate,
    api_key: &str,
) -> anyhow::Result<Vec<ModelCatalogEntry>> {
    if api_key.trim().is_empty() {
        anyhow::bail!("Enter a Gemini API key first.");
    }
    let url = "https://generativelanguage.googleapis.com/v1beta/models?pageSize=100";
    let resp = gate
        .request(Method::GET, url, "gemini_model_catalog_sync")?
        .header("x-goog-api-key", api_key.trim())
        .send()
        .await?;
    if !resp.status().is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!(
            "Google models sync HTTP error: {}",
            format_clean_provider_error(&text)
        );
    }

    let parsed: GeminiModelsListResp = resp.json().await?;
    let mut candidates = Vec::new();
    for m in parsed.models.unwrap_or_default() {
        let methods = m.supported_generation_methods.unwrap_or_default();
        if !methods.iter().any(|x| x == "generateContent") {
            continue;
        }
        let id = m.name.strip_prefix("models/").unwrap_or(&m.name).to_string();
        if !is_viable_gemini_chat_model(&id) {
            continue;
        }
        let lower = id.to_ascii_lowercase();
        let supports_thinking = lower.contains("thinking")
            || lower.contains("gemini-3-flash")
            || lower.contains("pro");
        let supports_tools = !lower.starts_with("gemma");

        let display_name = m.display_name.unwrap_or_else(|| id.clone());
        candidates.push(ModelCatalogEntry {
            id: id.clone(),
            display_name: display_name.clone(),
            provider: ProviderKind::GoogleGemini,
            context_window: m.input_token_limit.unwrap_or(1_000_000),
            supports_thinking,
            supports_tools,
            supports_vision: true,
            tier_note: m
                .description
                .unwrap_or_else(|| "Verified via Google Gemini API".into()),
            quota_limit: Some(ModelQuotaLimit {
                rpm_limit: 500,
                tpm_limit: 2_000_000,
                rpd_limit: 5_000,
                daily_token_limit: 15_000_000,
            }),
            reachable: false,
            reachability_reason: "Pending verification".into(),
            antigravity_alias: Some(display_name),
            requires_payment: false,
            prompt_price_per_token: None,
            completion_price_per_token: None,
        });
    }

    let mut probed = Vec::new();
    for chunk in candidates.chunks(6) {
        let checks = futures_util::future::join_all(
            chunk
                .iter()
                .map(|cand| probe_gemini_model_status(gate, api_key, &cand.id)),
        )
        .await;
        for (cand, outcome) in chunk.iter().zip(checks) {
            let mut entry = cand.clone();
            match outcome {
                GeminiProbeOutcome::Available => {
                    entry.reachable = true;
                    entry.requires_payment = false;
                    entry.reachability_reason = "Verified reachable via live probe".into();
                }
                GeminiProbeOutcome::PaymentRequired(reason) => {
                    entry.reachable = false;
                    entry.requires_payment = true;
                    entry.reachability_reason = reason;
                }
                GeminiProbeOutcome::Unreachable(reason) => {
                    entry.reachable = false;
                    entry.requires_payment = false;
                    entry.reachability_reason = reason;
                }
            }
            probed.push(entry);
        }
    }

    sort_gemini_models_by_priority(&mut probed);
    probed.sort_by_key(|m| std::cmp::Reverse(m.reachable));
    Ok(probed)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderVerifyStatus {
    pub provider: String,
    pub configured: bool,
    pub verified: bool,
    pub model_count: usize,
    pub message: String,
}

pub async fn verify_and_discover_provider_models(
    gate: &NetworkGate,
    store: &CinderStore,
) -> anyhow::Result<Vec<ProviderVerifyStatus>> {
    let snap = store.snapshot().await;
    let keys = snap.settings.api_keys;
    let mut statuses = Vec::new();
    let mut verified_map = std::collections::HashMap::new();

    // 1. Google Gemini
    if keys.gemini_api_key.trim().is_empty() {
        statuses.push(ProviderVerifyStatus {
            provider: "google_gemini".into(),
            configured: false,
            verified: false,
            model_count: 0,
            message: "No API key set".into(),
        });
    } else {
        match sync_google_models(gate, &keys.gemini_api_key).await {
            Ok(list) => {
                let reachable_count = list
                    .iter()
                    .filter(|m| m.reachable && !m.requires_payment)
                    .count();
                let paid_count = list.iter().filter(|m| m.requires_payment).count();
                let message = if paid_count > 0 {
                    format!("Verified · {reachable_count} reachable · {paid_count} paid")
                } else {
                    format!("Verified · {reachable_count} models reachable")
                };
                verified_map.insert("google_gemini".to_string(), list);
                statuses.push(ProviderVerifyStatus {
                    provider: "google_gemini".into(),
                    configured: true,
                    verified: true,
                    model_count: reachable_count,
                    message,
                });
            }
            Err(e) => {
                statuses.push(ProviderVerifyStatus {
                    provider: "google_gemini".into(),
                    configured: true,
                    verified: false,
                    model_count: 0,
                    message: format!("Check failed: {e}"),
                });
            }
        }
    }

    // 2. Anthropic
    if keys.anthropic_api_key.trim().is_empty() {
        statuses.push(ProviderVerifyStatus {
            provider: "anthropic".into(),
            configured: false,
            verified: false,
            model_count: 0,
            message: "No API key set".into(),
        });
    } else {
        match sync_anthropic_models(gate, &keys.anthropic_api_key).await {
            Ok(list) => {
                let reachable_count = list
                    .iter()
                    .filter(|m| m.reachable && !m.requires_payment)
                    .count();
                verified_map.insert("anthropic".to_string(), list);
                statuses.push(ProviderVerifyStatus {
                    provider: "anthropic".into(),
                    configured: true,
                    verified: true,
                    model_count: reachable_count,
                    message: format!("Verified · {reachable_count} models reachable"),
                });
            }
            Err(e) => {
                statuses.push(ProviderVerifyStatus {
                    provider: "anthropic".into(),
                    configured: true,
                    verified: false,
                    model_count: 0,
                    message: format!("Check failed: {e}"),
                });
            }
        }
    }

    // 3. OpenRouter
    if keys.openrouter_api_key.trim().is_empty() {
        statuses.push(ProviderVerifyStatus {
            provider: "open_router".into(),
            configured: false,
            verified: false,
            model_count: 0,
            message: "No API key set".into(),
        });
    } else {
        match sync_openrouter_models(gate, &keys.openrouter_api_key).await {
            Ok(list) => {
                let reachable_count = list
                    .iter()
                    .filter(|m| m.reachable && !m.requires_payment)
                    .count();
                let paid_count = list.iter().filter(|m| m.requires_payment).count();
                let message = if paid_count > 0 {
                    format!("Verified · {reachable_count} reachable · {paid_count} paid")
                } else {
                    format!("Verified · {reachable_count} models reachable")
                };
                verified_map.insert("open_router".to_string(), list);
                statuses.push(ProviderVerifyStatus {
                    provider: "open_router".into(),
                    configured: true,
                    verified: true,
                    model_count: reachable_count,
                    message,
                });
            }
            Err(e) => {
                statuses.push(ProviderVerifyStatus {
                    provider: "open_router".into(),
                    configured: true,
                    verified: false,
                    model_count: 0,
                    message: format!("Check failed: {e}"),
                });
            }
        }
    }

    // 4. Custom OpenAI-Compatible
    if keys.openai_compat_base_url.trim().is_empty() {
        statuses.push(ProviderVerifyStatus {
            provider: "open_ai_compat".into(),
            configured: false,
            verified: false,
            model_count: 0,
            message: "No Base URL set".into(),
        });
    } else {
        match sync_openai_compat_models(
            gate,
            &keys.openai_compat_base_url,
            &keys.openai_compat_api_key,
        )
        .await
        {
            Ok(list) => {
                let reachable_count = list
                    .iter()
                    .filter(|m| m.reachable && !m.requires_payment)
                    .count();
                verified_map.insert("open_ai_compat".to_string(), list);
                statuses.push(ProviderVerifyStatus {
                    provider: "open_ai_compat".into(),
                    configured: true,
                    verified: true,
                    model_count: reachable_count,
                    message: format!("Verified · {reachable_count} models reachable"),
                });
            }
            Err(e) => {
                statuses.push(ProviderVerifyStatus {
                    provider: "open_ai_compat".into(),
                    configured: true,
                    verified: false,
                    model_count: 0,
                    message: format!("Check failed: {e}"),
                });
            }
        }
    }

    store
        .update(|s| {
            for (k, v) in verified_map {
                for m in &v {
                    if m.reachable && !m.requires_payment {
                        s.blocked_models.remove(&m.id);
                    }
                }
                if k == "google_gemini" {
                    s.blocked_models
                        .retain(|id, _| !id.starts_with("gemini-") && !id.starts_with("gemma-"));
                    s.synced_google_models = v.clone();
                }
                s.verified_provider_models.insert(k, v);
            }
            if !s.settings.active_model_id.starts_with("local::") {
                let (cat, _) = harness_store::compute_catalog_and_quotas(s);
                let still_ok = cat
                    .iter()
                    .any(|c| c.id == s.settings.active_model_id && c.reachable && !c.requires_payment);
                if !still_ok {
                    if let Some(first_reachable) = cat
                        .iter()
                        .find(|c| c.reachable && !c.requires_payment)
                    {
                        s.settings.active_model_id = first_reachable.id.clone();
                    }
                }
            }
        })
        .await?;

    Ok(statuses)
}

pub(crate) async fn sync_anthropic_models(
    gate: &NetworkGate,
    api_key: &str,
) -> anyhow::Result<Vec<ModelCatalogEntry>> {
    let resp = gate
        .request(
            Method::GET,
            "https://api.anthropic.com/v1/models",
            "anthropic_model_verify",
        )?
        .header("x-api-key", api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .send()
        .await?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Anthropic HTTP {status}: {text}");
    }
    let val: Value = resp.json().await?;
    let mut out = Vec::new();
    for item in val["data"].as_array().cloned().unwrap_or_default() {
        if let Some(id) = item["id"].as_str() {
            let display = item["display_name"]
                .as_str()
                .unwrap_or(id)
                .to_string();
            out.push(ModelCatalogEntry {
                id: id.to_string(),
                display_name: display.clone(),
                provider: ProviderKind::Anthropic,
                context_window: 200_000,
                supports_thinking: true,
                supports_tools: true,
                supports_vision: true,
                tier_note: "Verified via Anthropic API".into(),
                quota_limit: Some(ModelQuotaLimit {
                    rpm_limit: 50,
                    tpm_limit: 400_000,
                    rpd_limit: 2_000,
                    daily_token_limit: 10_000_000,
                }),
                reachable: true,
                reachability_reason: "Verified reachable via live API".into(),
                antigravity_alias: Some(display),
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            });
        }
    }
    Ok(out)
}

pub(crate) fn parse_openrouter_price(v: Option<&Value>) -> Option<f64> {
    match v? {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

pub fn evaluate_openrouter_account_has_credits(
    auth_json: &Value,
    credits_json: Option<&Value>,
) -> bool {
    let data = &auth_json["data"];
    let mut has_paid_balance = if let Some(cj) = credits_json {
        let total = cj["data"]["total_credits"].as_f64();
        let used = cj["data"]["total_usage"].as_f64().unwrap_or(0.0);
        match total {
            Some(t) if t.is_finite() && used.is_finite() => (t - used) > 0.0001,
            _ => !data["is_free_tier"].as_bool().unwrap_or(true),
        }
    } else {
        !data["is_free_tier"].as_bool().unwrap_or(true)
    };

    if let Some(rem) = data["limit_remaining"].as_f64() {
        if rem.is_finite() && rem <= 0.0001 {
            has_paid_balance = false;
        }
    }
    has_paid_balance
}

pub fn is_openrouter_model_free(id: &str, item: &Value) -> bool {
    if id.ends_with(":free") {
        return true;
    }
    let prompt_price = parse_openrouter_price(item["pricing"].get("prompt"));
    let comp_price = parse_openrouter_price(item["pricing"].get("completion"));
    matches!((prompt_price, comp_price), (Some(p), Some(c)) if p <= 0.0 && c <= 0.0)
}

pub fn is_unsupported_openrouter_chat_model(id: &str) -> bool {
    let lower = id.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.ends_with(":batch")
        || lower.contains(":batch")
        || lower.contains(":realtime")
        || lower.contains("embedding")
        || lower.contains("moderation")
        || lower.contains("whisper")
        || lower.contains("tts")
        || lower.contains("dall-e")
        || lower.contains("image-gen")
}

pub fn openrouter_model_priority_rank(id: &str) -> (u8, u8, String) {
    let lower = id.to_ascii_lowercase();
    let lab_tier = if lower.starts_with("anthropic/") {
        0
    } else if lower.starts_with("openai/") {
        1
    } else if lower.starts_with("google/") {
        2
    } else if lower.starts_with("deepseek/") {
        3
    } else if lower.starts_with("x-ai/") {
        4
    } else if lower.starts_with("meta-llama/") {
        5
    } else if lower.starts_with("qwen/") {
        6
    } else if lower.starts_with("mistralai/") {
        7
    } else if lower.starts_with("moonshotai/")
        || lower.starts_with("z-ai/")
        || lower.starts_with("cohere/")
    {
        8
    } else {
        9
    };

    let flagship_pat = [
        "sonnet-4",
        "opus-4",
        "haiku-4",
        "claude-3.7",
        "claude-3.5",
        "gpt-5",
        "gpt-4.1",
        "gpt-4o",
        "/o3",
        "/o4",
        "gemini-3",
        "gemini-2.5",
        "deepseek-r1",
        "deepseek-chat",
        "deepseek-v3",
        "grok-3",
        "grok-4",
        "llama-4",
        "qwen3",
        "mistral-large",
    ];
    let dated_or_variant = lower.contains(":beta")
        || lower.contains(":extended")
        || lower.contains("-preview")
        || lower.ends_with("-exp")
        || lower.contains("-2024")
        || lower.contains("-2025")
        || lower.contains("-2026");

    let model_tier = if flagship_pat.iter().any(|p| lower.contains(p)) && !dated_or_variant {
        0
    } else if !dated_or_variant {
        1
    } else {
        2
    };

    (lab_tier, model_tier, lower)
}

pub(crate) async fn sync_openrouter_models(
    gate: &NetworkGate,
    api_key: &str,
) -> anyhow::Result<Vec<ModelCatalogEntry>> {
    let auth_resp = gate
        .request(
            Method::GET,
            "https://openrouter.ai/api/v1/auth/key",
            "openrouter_key_verify",
        )?
        .bearer_auth(api_key.trim())
        .send()
        .await?;
    if !auth_resp.status().is_success() {
        let code = auth_resp.status();
        if code.as_u16() == 402 {
            anyhow::bail!("OpenRouter HTTP 402: Payment required");
        }
        anyhow::bail!("OpenRouter key rejected (HTTP {code})");
    }
    let auth_json: Value = auth_resp.json().await.unwrap_or(Value::Null);

    let credits_json: Option<Value> = match gate.request(
        Method::GET,
        "https://openrouter.ai/api/v1/credits",
        "openrouter_credits_check",
    ) {
        Ok(builder) => match tokio::time::timeout(
            Duration::from_secs(3),
            builder.bearer_auth(api_key.trim()).send(),
        )
        .await
        {
            Ok(Ok(r)) if r.status().is_success() => r.json::<Value>().await.ok(),
            _ => None,
        },
        Err(_) => None,
    };

    let has_credits = evaluate_openrouter_account_has_credits(&auth_json, credits_json.as_ref());

    let list_resp = gate
        .request(
            Method::GET,
            "https://openrouter.ai/api/v1/models",
            "openrouter_models_list",
        )?
        .bearer_auth(api_key.trim())
        .send()
        .await?;
    if !list_resp.status().is_success() {
        anyhow::bail!("OpenRouter models list failed (HTTP {})", list_resp.status());
    }
    let val: Value = list_resp.json().await?;

    let auto_entry = ModelCatalogEntry {
        id: "openrouter/auto".into(),
        display_name: "OpenRouter Auto".into(),
        provider: ProviderKind::OpenRouter,
        context_window: 200_000,
        supports_thinking: false,
        supports_tools: true,
        supports_vision: false,
        tier_note: if has_credits {
            "Verified via OpenRouter (credits active)".into()
        } else {
            "OpenRouter Auto (requires paid credits)".into()
        },
        quota_limit: Some(ModelQuotaLimit {
            rpm_limit: 200,
            tpm_limit: 1_000_000,
            rpd_limit: 5_000,
            daily_token_limit: 20_000_000,
        }),
        reachable: has_credits,
        reachability_reason: if has_credits {
            "Verified reachable via live API".into()
        } else {
            "Requires paid OpenRouter credits".into()
        },
        antigravity_alias: Some("OpenRouter Auto".into()),
        requires_payment: !has_credits,
        prompt_price_per_token: None,
        completion_price_per_token: None,
    };

    let mut free_entries: Vec<ModelCatalogEntry> = Vec::new();
    let mut paid_entries: Vec<ModelCatalogEntry> = Vec::new();

    for item in val["data"].as_array().cloned().unwrap_or_default() {
        let Some(id) = item["id"].as_str() else {
            continue;
        };
        if id == "openrouter/auto" {
            continue;
        }
        if is_unsupported_openrouter_chat_model(id) {
            continue;
        }
        let lower_id = id.to_ascii_lowercase();
        if let Some(out_mods) = item["architecture"]["output_modalities"].as_array() {
            if !out_mods.is_empty()
                && !out_mods
                    .iter()
                    .any(|m| m.as_str().map(|s| s == "text").unwrap_or(false))
            {
                continue;
            }
        }

        let is_free = is_openrouter_model_free(id, &item);
        let prompt_price = parse_openrouter_price(item["pricing"].get("prompt"));
        let completion_price = parse_openrouter_price(item["pricing"].get("completion"));
        let name = item["name"].as_str().unwrap_or(id).to_string();
        let ctx = item["context_length"].as_u64().unwrap_or(128_000);
        let supports_vision = item["architecture"]["input_modalities"]
            .as_array()
            .map(|arr| {
                arr.iter()
                    .any(|m| m.as_str().map(|s| s == "image").unwrap_or(false))
            })
            .unwrap_or(false)
            || item["architecture"]["modality"]
                .as_str()
                .map(|m| m.contains("image"))
                .unwrap_or(false);
        let supports_thinking = item["supported_parameters"]
            .as_array()
            .map(|arr| {
                arr.iter().any(|p| {
                    p.as_str()
                        .map(|s| s == "reasoning" || s == "include_reasoning")
                        .unwrap_or(false)
                })
            })
            .unwrap_or(false)
            || [
                "thinking",
                "r1",
                "qwq",
                "/o1",
                "/o3",
                "/o4",
                "claude-3.7",
                "claude-sonnet-4",
                "claude-opus-4",
                "claude-4",
                "gemini-2.5",
                "gemini-3",
                "qwen3",
            ]
            .iter()
            .any(|k| lower_id.contains(k));

        let reachable = is_free || has_credits;
        let requires_payment = !is_free && !has_credits;
        let reason = if is_free {
            "Free tier · Verified reachable".to_string()
        } else if has_credits {
            "Verified reachable (paid credits active)".to_string()
        } else {
            "Requires paid OpenRouter credits".to_string()
        };
        let entry = ModelCatalogEntry {
            id: id.to_string(),
            display_name: name.clone(),
            provider: ProviderKind::OpenRouter,
            context_window: ctx,
            supports_thinking,
            supports_tools: true,
            supports_vision,
            tier_note: if is_free {
                "OpenRouter Free Tier".into()
            } else if has_credits {
                "Verified via OpenRouter".into()
            } else {
                "OpenRouter Paid Model".into()
            },
            quota_limit: Some(ModelQuotaLimit {
                rpm_limit: if is_free { 20 } else { 200 },
                tpm_limit: if is_free { 200_000 } else { 1_000_000 },
                rpd_limit: if is_free { 200 } else { 5_000 },
                daily_token_limit: if is_free { 2_000_000 } else { 20_000_000 },
            }),
            reachable,
            reachability_reason: reason,
            antigravity_alias: Some(name),
            requires_payment,
            prompt_price_per_token: prompt_price,
            completion_price_per_token: completion_price,
        };
        if is_free {
            free_entries.push(entry);
        } else {
            paid_entries.push(entry);
        }
    }

    free_entries.sort_by_key(|a| openrouter_model_priority_rank(&a.id));
    free_entries.truncate(80);
    paid_entries.sort_by_key(|a| openrouter_model_priority_rank(&a.id));
    paid_entries.truncate(250);

    let mut out = Vec::new();
    if has_credits {
        out.push(auto_entry);
        out.extend(free_entries);
        out.extend(paid_entries);
    } else {
        out.extend(free_entries);
        out.push(auto_entry);
        out.extend(paid_entries);
    }
    Ok(out)
}

pub(crate) async fn sync_openai_compat_models(
    gate: &NetworkGate,
    base_url: &str,
    api_key: &str,
) -> anyhow::Result<Vec<ModelCatalogEntry>> {
    let url = format!("{}/models", base_url.trim().trim_end_matches('/'));
    let mut req = gate.request(Method::GET, &url, "openai_compat_verify")?;
    if !api_key.trim().is_empty() {
        req = req.bearer_auth(api_key.trim());
    }
    let resp = req.send().await?;
    if !resp.status().is_success() {
        anyhow::bail!("Endpoint HTTP {}", resp.status());
    }
    let val: Value = resp.json().await?;
    let mut out = Vec::new();
    for item in val["data"].as_array().cloned().unwrap_or_default().into_iter().take(30) {
        if let Some(id) = item["id"].as_str() {
            out.push(ModelCatalogEntry {
                id: id.to_string(),
                display_name: id.to_string(),
                provider: ProviderKind::OpenAiCompat,
                context_window: 128_000,
                supports_thinking: false,
                supports_tools: true,
                supports_vision: false,
                tier_note: "Verified via custom OpenAI endpoint".into(),
                quota_limit: None,
                reachable: true,
                reachability_reason: "Verified reachable via live API".into(),
                antigravity_alias: Some(id.to_string()),
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            });
        }
    }
    Ok(out)
}

/// Fetch live OpenRouter account credit balance `(remaining_usd, total_credits_usd)` when
/// an OpenRouter API key is configured and Hybrid Mode permits outbound requests.
pub async fn fetch_openrouter_credits(gate: &NetworkGate, api_key: &str) -> Option<(f64, f64)> {
    let trimmed = api_key.trim();
    if trimmed.is_empty() {
        return None;
    }
    let builder = gate
        .request(
            Method::GET,
            "https://openrouter.ai/api/v1/credits",
            "openrouter_credits_check",
        )
        .ok()?;
    let resp = tokio::time::timeout(Duration::from_secs(3), builder.bearer_auth(trimmed).send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let total = val["data"]["total_credits"].as_f64()?;
    let used = val["data"]["total_usage"].as_f64().unwrap_or(0.0);
    let rem = (total - used).max(0.0);
    Some((rem, total))
}

#[cfg(test)]
mod tests {
    use super::parse_openrouter_price;
    use serde_json::json;

    #[test]
    fn parse_openrouter_price_accepts_numbers_and_numeric_strings() {
        assert_eq!(parse_openrouter_price(Some(&json!("0.000003"))), Some(3e-6));
        assert_eq!(parse_openrouter_price(Some(&json!(0.000015))), Some(1.5e-5));
        assert_eq!(parse_openrouter_price(Some(&json!("0"))), Some(0.0));
        assert_eq!(parse_openrouter_price(Some(&json!("free"))), None);
        assert_eq!(parse_openrouter_price(None), None);
    }
}


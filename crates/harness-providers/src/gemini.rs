use crate::{
    extract_rate_headers, CompletionRequest, CompletionResponse, ProviderMessage, RateHeaders,
    ToolCallRequest,
};
use futures_util::StreamExt;
use harness_net::NetworkGate;
use harness_store::CinderStore;
use reqwest::Method;
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) fn apply_gemini_chunk_value(
    val: &Value,
    thought_out: &mut String,
    text_out: &mut String,
    tool_calls: &mut Vec<ToolCallRequest>,
    prompt_tokens: &mut u64,
    completion_tokens: &mut u64,
    thinking_tokens: &mut u64,
) -> bool {
    let mut updated = false;
    if let Some(parts) = val["candidates"][0]["content"]["parts"].as_array() {
        for p in parts {
            let is_thought = p["thought"].as_bool().unwrap_or(false);
            if let Some(txt) = p["text"].as_str() {
                if !txt.is_empty() {
                    if is_thought {
                        thought_out.push_str(txt);
                    } else {
                        text_out.push_str(txt);
                    }
                    updated = true;
                }
            }
            if let Some(fc) = p.get("functionCall") {
                if let Some(name) = fc["name"].as_str() {
                    let thought_signature = p
                        .get("thoughtSignature")
                        .or_else(|| p.get("thought_signature"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string());
                    let id = fc["id"]
                        .as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    let args = if fc["args"].is_object() {
                        fc["args"].clone()
                    } else {
                        json!({})
                    };
                    tool_calls.push(ToolCallRequest {
                        id,
                        name: name.to_string(),
                        arguments: args,
                        thought_signature,
                    });
                    updated = true;
                }
            }
        }
    }

    let usage = &val["usageMetadata"];
    if let Some(v) = usage["promptTokenCount"].as_u64() {
        *prompt_tokens = v;
    }
    if let Some(v) = usage["candidatesTokenCount"].as_u64() {
        *completion_tokens = v;
    }
    if let Some(v) = usage["thoughtsTokenCount"].as_u64() {
        *thinking_tokens = v;
    }
    updated
}

pub(crate) fn build_gemini_contents(messages: &[ProviderMessage]) -> Vec<Value> {
    let mut contents: Vec<Value> = Vec::new();
    for m in messages {
        if m.role == "assistant" {
            let mut parts = Vec::new();
            if !m.content.trim().is_empty() {
                parts.push(json!({ "text": m.content }));
            }
            let turn_has_real_sig = m
                .tool_calls
                .iter()
                .any(|tc| tc.thought_signature.as_deref().is_some_and(|s| !s.trim().is_empty()));
            for (idx, tc) in m.tool_calls.iter().enumerate() {
                let args = if tc.arguments.is_object() {
                    tc.arguments.clone()
                } else {
                    json!({})
                };
                let mut part = json!({
                    "functionCall": {
                        "name": tc.name,
                        "args": args,
                    }
                });
                if let Some(ref sig) = tc.thought_signature {
                    if !sig.trim().is_empty() {
                        part["thoughtSignature"] = Value::String(sig.clone());
                    }
                } else if !turn_has_real_sig && idx == 0 {
                    part["thoughtSignature"] =
                        Value::String("skip_thought_signature_validator".into());
                }
                parts.push(part);
            }
            if !parts.is_empty() {
                contents.push(json!({ "role": "model", "parts": parts }));
            }
        } else if m.role == "tool" {
            let fn_name = m.tool_name.clone().unwrap_or_else(|| "tool".into());
            let part = json!({
                "functionResponse": {
                    "name": fn_name,
                    "response": { "result": m.content }
                }
            });
            let merged_into_prev = if let Some(last) = contents.last_mut() {
                let is_user_tool_turn = last["role"] == "user"
                    && last["parts"]
                        .as_array()
                        .map(|arr| arr.iter().any(|p| p.get("functionResponse").is_some()))
                        .unwrap_or(false);
                if is_user_tool_turn {
                    if let Some(arr) = last["parts"].as_array_mut() {
                        arr.push(part.clone());
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !merged_into_prev {
                contents.push(json!({
                    "role": "user",
                    "parts": [part]
                }));
            }
        } else {
            let mut parts = Vec::new();
            if !m.content.trim().is_empty() || m.images.is_empty() {
                parts.push(json!({ "text": m.content }));
            }
            for (mime, b64) in &m.images {
                parts.push(json!({
                    "inlineData": {
                        "mimeType": mime,
                        "data": b64,
                    }
                }));
            }
            contents.push(json!({
                "role": "user",
                "parts": parts,
            }));
        }
    }
    contents
}

pub(crate) async fn complete_gemini(
    gate: &NetworkGate,
    store: &CinderStore,
    api_key: &str,
    req: &CompletionRequest,
    supports_thinking: bool,
    supports_tools: bool,
) -> anyhow::Result<(CompletionResponse, RateHeaders)> {
    let start = Instant::now();
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:streamGenerateContent?alt=sse",
        req.model_id
    );

    let contents = build_gemini_contents(&req.messages);

    let mut generation_config = json!({
        "temperature": req.temperature,
        "maxOutputTokens": req.max_tokens,
    });
    if supports_thinking && req.enable_thinking {
        generation_config["thinkingConfig"] = json!({ "includeThoughts": true });
    }

    let mut body = json!({
        "contents": contents,
        "generationConfig": generation_config,
    });

    if !req.system_prompt.trim().is_empty() {
        body["systemInstruction"] = json!({
            "parts": [{ "text": req.system_prompt }]
        });
    }

    if supports_tools && !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                let params = clean_schema_for_gemini(&t.parameters_schema);
                let has_props = params
                    .get("properties")
                    .and_then(|p| p.as_object())
                    .map(|m| !m.is_empty())
                    .unwrap_or(false);
                let mut decl = json!({
                    "name": t.name,
                    "description": t.description,
                });
                if has_props {
                    decl["parameters"] = params;
                }
                decl
            })
            .collect();
        body["tools"] = json!([{ "functionDeclarations": decls }]);
    }

    let http_req = gate
        .request(Method::POST, &url, "gemini_api")?
        .header("x-goog-api-key", api_key.trim())
        .json(&body);

    let (first_byte_timeout, chunk_stall_timeout) =
        crate::adaptive_timeouts_for_request(&req.model_id, false);
    let resp = tokio::time::timeout(first_byte_timeout, http_req.send())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Gemini API request timed out after {}s for model '{}'",
                first_byte_timeout.as_secs(),
                req.model_id
            )
        })??;

    let rate_headers = extract_rate_headers(resp.headers());
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Gemini API HTTP {status}: {text}");
    }

    let stream_start = Instant::now();
    let mut text_out = String::new();
    let mut thought_out = String::new();
    let mut tool_calls = Vec::new();
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    let mut thinking_tokens = 0u64;
    let mut buf: Vec<u8> = Vec::new();
    let mut raw_body: Vec<u8> = Vec::new();
    let mut saw_any_chunk = false;
    let mut saw_sse_data = false;
    let mut last_flush = Instant::now();
    let mut stream = resp.bytes_stream();

    loop {
        let active_timeout = if saw_any_chunk {
            chunk_stall_timeout
        } else {
            first_byte_timeout
        };
        let next_item = tokio::time::timeout(active_timeout, stream.next())
            .await
            .map_err(|_| {
                anyhow::anyhow!(
                    "Gemini API stream stalled (timed out after {}s) for model '{}'",
                    active_timeout.as_secs(),
                    req.model_id
                )
            })?;
        let Some(chunk) = next_item else {
            break;
        };
        let chunk = chunk?;
        saw_any_chunk = true;
        if !saw_sse_data {
            raw_body.extend_from_slice(&chunk);
        }
        buf.extend_from_slice(&chunk);

        let mut any_delta = false;
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            let trimmed = line.trim();
            if let Some(data_payload) = trimmed.strip_prefix("data:") {
                if !saw_sse_data {
                    saw_sse_data = true;
                    raw_body.clear();
                }
                let json_str = data_payload.trim();
                if json_str.is_empty() || json_str == "[DONE]" {
                    continue;
                }
                if let Ok(val) = serde_json::from_str::<Value>(json_str) {
                    if apply_gemini_chunk_value(
                        &val,
                        &mut thought_out,
                        &mut text_out,
                        &mut tool_calls,
                        &mut prompt_tokens,
                        &mut completion_tokens,
                        &mut thinking_tokens,
                    ) {
                        any_delta = true;
                    }
                }
            }
        }

        if any_delta && last_flush.elapsed() >= Duration::from_millis(45) {
            let reported = completion_tokens + thinking_tokens;
            let est_comp_tok = if reported > 0 {
                reported
            } else {
                ((text_out.len() + thought_out.len()) / 4).max(1) as u64
            };
            let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
            store
                .update_activity_stream_metrics(&thought_out, &text_out, est_comp_tok, live_tps)
                .await;
            last_flush = Instant::now();
        }
    }

    if !buf.is_empty() {
        let line = String::from_utf8_lossy(&buf);
        let trimmed = line.trim();
        if let Some(data_payload) = trimmed.strip_prefix("data:") {
            saw_sse_data = true;
            raw_body.clear();
            let json_str = data_payload.trim();
            if let Ok(val) = serde_json::from_str::<Value>(json_str) {
                let _ = apply_gemini_chunk_value(
                    &val,
                    &mut thought_out,
                    &mut text_out,
                    &mut tool_calls,
                    &mut prompt_tokens,
                    &mut completion_tokens,
                    &mut thinking_tokens,
                );
            }
        }
    }

    if !saw_sse_data && !raw_body.is_empty() {
        if let Ok(val) = serde_json::from_slice::<Value>(&raw_body) {
            match val {
                Value::Array(items) => {
                    for item in &items {
                        let _ = apply_gemini_chunk_value(
                            item,
                            &mut thought_out,
                            &mut text_out,
                            &mut tool_calls,
                            &mut prompt_tokens,
                            &mut completion_tokens,
                            &mut thinking_tokens,
                        );
                    }
                }
                other => {
                    let _ = apply_gemini_chunk_value(
                        &other,
                        &mut thought_out,
                        &mut text_out,
                        &mut tool_calls,
                        &mut prompt_tokens,
                        &mut completion_tokens,
                        &mut thinking_tokens,
                    );
                }
            }
        }
    }

    let reported = completion_tokens + thinking_tokens;
    let est_comp_tok = if reported > 0 {
        reported
    } else {
        ((text_out.len() + thought_out.len()) / 4).max(1) as u64
    };
    let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
    store
        .update_activity_stream_metrics(&thought_out, &text_out, est_comp_tok, live_tps)
        .await;

    Ok((
        CompletionResponse {
            content: text_out,
            thinking: if thought_out.trim().is_empty() {
                None
            } else {
                Some(thought_out)
            },
            tool_calls,
            prompt_tokens,
            completion_tokens,
            thinking_tokens,
            latency_ms: start.elapsed().as_millis() as u64,
            actual_model_id: req.model_id.clone(),
            switched_from: None,
            switch_reason: None,
            tokens_per_sec: None,
            ttft_ms: None,
        },
        rate_headers,
    ))
}


pub(crate) fn collect_root_defs(schema: &Value) -> serde_json::Map<String, Value> {
    let mut defs = serde_json::Map::new();
    for key in ["$defs", "definitions"] {
        if let Some(obj) = schema.get(key).and_then(|v| v.as_object()) {
            for (k, v) in obj {
                defs.insert(k.clone(), v.clone());
            }
        }
    }
    defs
}

pub(crate) fn map_json_type_to_gemini(t: &str) -> Option<&'static str> {
    match t.trim().to_ascii_lowercase().as_str() {
        "string" => Some("STRING"),
        "integer" => Some("INTEGER"),
        "number" => Some("NUMBER"),
        "boolean" => Some("BOOLEAN"),
        "array" => Some("ARRAY"),
        "object" => Some("OBJECT"),
        _ => None,
    }
}

pub(crate) fn is_null_schema_variant(v: &Value) -> bool {
    if let Some(t) = v.get("type") {
        if t.as_str()
            .map(|s| s.eq_ignore_ascii_case("null"))
            .unwrap_or(false)
        {
            return true;
        }
        if let Some(arr) = t.as_array() {
            if !arr.is_empty()
                && arr
                    .iter()
                    .all(|x| x.as_str().map(|s| s.eq_ignore_ascii_case("null")).unwrap_or(false))
            {
                return true;
            }
        }
    }
    v.get("const").map(|c| c.is_null()).unwrap_or(false)
}

pub(crate) fn clean_schema_for_gemini(schema: &Value) -> Value {
    let root_defs = collect_root_defs(schema);
    clean_schema_for_gemini_inner(schema, &root_defs, 0)
}

pub(crate) fn clean_schema_for_gemini_inner(
    schema: &Value,
    root_defs: &serde_json::Map<String, Value>,
    depth: usize,
) -> Value {
    if depth > 8 {
        return json!({ "type": "STRING" });
    }
    let Some(map) = schema.as_object() else {
        return json!({ "type": "STRING" });
    };

    let outer_desc = map
        .get("description")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let mut nullable = map
        .get("nullable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Inline `#/$defs/...` or `#/definitions/...` JSON Schema refs
    if let Some(ref_str) = map.get("$ref").and_then(|v| v.as_str()) {
        let def_name = ref_str
            .strip_prefix("#/$defs/")
            .or_else(|| ref_str.strip_prefix("#/definitions/"))
            .or_else(|| ref_str.rsplit('/').next())
            .unwrap_or("");
        let mut resolved = root_defs
            .get(def_name)
            .map(|target| clean_schema_for_gemini_inner(target, root_defs, depth + 1))
            .unwrap_or_else(|| json!({ "type": "STRING" }));
        if let Value::Object(ref mut out) = resolved {
            if !out.contains_key("description") {
                if let Some(desc) = outer_desc {
                    out.insert("description".into(), Value::String(desc));
                }
            }
            if nullable {
                out.insert("nullable".into(), Value::Bool(true));
            }
        }
        return resolved;
    }

    // Flatten `anyOf` / `oneOf` (e.g. Pydantic Optional[T] / union schemas) into one Gemini schema + `nullable`
    if let Some(Value::Array(variants)) = map.get("anyOf").or_else(|| map.get("oneOf")) {
        if variants.iter().any(is_null_schema_variant) {
            nullable = true;
        }
        let chosen = variants
            .iter()
            .find(|v| !is_null_schema_variant(v))
            .cloned()
            .unwrap_or_else(|| json!({ "type": "STRING" }));
        let mut resolved = clean_schema_for_gemini_inner(&chosen, root_defs, depth + 1);
        if let Value::Object(ref mut out) = resolved {
            if !out.contains_key("description") {
                if let Some(desc) = outer_desc {
                    out.insert("description".into(), Value::String(desc));
                }
            }
            if nullable {
                out.insert("nullable".into(), Value::Bool(true));
            }
        }
        return resolved;
    }

    let parsed_type = match map.get("type") {
        Some(Value::String(s)) => {
            if s.eq_ignore_ascii_case("null") {
                nullable = true;
                None
            } else {
                map_json_type_to_gemini(s)
            }
        }
        Some(Value::Array(arr)) => {
            let mut found = None;
            for item in arr {
                if let Some(s) = item.as_str() {
                    if s.eq_ignore_ascii_case("null") {
                        nullable = true;
                    } else if found.is_none() {
                        found = map_json_type_to_gemini(s);
                    }
                }
            }
            found
        }
        _ => {
            if map.get("properties").and_then(|v| v.as_object()).is_some() {
                Some("OBJECT")
            } else if map.get("items").is_some() {
                Some("ARRAY")
            } else if map.get("enum").is_some() {
                Some("STRING")
            } else {
                None
            }
        }
    };

    let mut clean = serde_json::Map::new();
    let mut gemini_type = parsed_type.unwrap_or("STRING");

    if let Some(desc) = outer_desc {
        clean.insert("description".into(), Value::String(desc));
    }

    if let Some(Value::Array(vals)) = map.get("enum") {
        let mut enum_strs = Vec::new();
        for v in vals {
            if v.is_null() {
                nullable = true;
            } else if let Some(s) = v.as_str() {
                enum_strs.push(Value::String(s.to_string()));
            } else {
                enum_strs.push(Value::String(v.to_string()));
            }
        }
        if !enum_strs.is_empty() {
            gemini_type = "STRING";
            clean.insert("enum".into(), Value::Array(enum_strs));
        }
    }

    clean.insert("type".into(), Value::String(gemini_type.to_string()));
    if nullable {
        clean.insert("nullable".into(), Value::Bool(true));
    }

    if gemini_type == "ARRAY" {
        let items_schema = match map.get("items") {
            Some(Value::Array(tuple_items)) => tuple_items
                .first()
                .map(|first| clean_schema_for_gemini_inner(first, root_defs, depth + 1))
                .unwrap_or_else(|| json!({ "type": "STRING" })),
            Some(item_obj @ Value::Object(_)) => {
                clean_schema_for_gemini_inner(item_obj, root_defs, depth + 1)
            }
            _ => json!({ "type": "STRING" }),
        };
        clean.insert("items".into(), items_schema);
    } else if gemini_type == "OBJECT" {
        let mut clean_props = serde_json::Map::new();
        if let Some(props) = map.get("properties").and_then(|v| v.as_object()) {
            for (k, v) in props {
                clean_props.insert(k.clone(), clean_schema_for_gemini_inner(v, root_defs, depth + 1));
            }
        }
        if !clean_props.is_empty() {
            if let Some(Value::Array(req_arr)) = map.get("required") {
                let clean_req: Vec<Value> = req_arr
                    .iter()
                    .filter_map(|v| v.as_str())
                    .filter(|k| clean_props.contains_key(*k))
                    .map(|k| Value::String(k.to_string()))
                    .collect();
                if !clean_req.is_empty() {
                    clean.insert("required".into(), Value::Array(clean_req));
                }
            }
            clean.insert("properties".into(), Value::Object(clean_props));
        } else if depth > 0 {
            // Gemini v1beta rejects nested OBJECT properties with empty `properties`.
            clean.insert("type".into(), Value::String("STRING".into()));
        }
    }

    Value::Object(clean)
}


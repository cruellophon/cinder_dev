use crate::{
    extract_fallback_tool_calls_and_clean, extract_rate_headers, extract_think_tags,
    extract_think_tags_streaming, strip_live_inline_tool_markup, CompletionRequest,
    CompletionResponse, RateHeaders, ToolCallRequest,
};
use futures_util::StreamExt;
use harness_net::NetworkGate;
use harness_store::CinderStore;
use reqwest::header::CONNECTION;
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};
use uuid::Uuid;

pub(crate) async fn complete_ollama_loopback(
    gate: &NetworkGate,
    store: &CinderStore,
    endpoint: &str,
    model_name: &str,
    req: &CompletionRequest,
) -> anyhow::Result<CompletionResponse> {
    let start = Instant::now();
    let url = format!("{endpoint}/api/chat");

    let mut msgs = Vec::new();
    if !req.system_prompt.trim().is_empty() {
        msgs.push(json!({ "role": "system", "content": req.system_prompt }));
    }
    for m in &req.messages {
        if m.role == "assistant" && !m.tool_calls.is_empty() {
            let tcs: Vec<Value> = m
                .tool_calls
                .iter()
                .map(|tc| {
                    json!({
                        "function": {
                            "name": tc.name,
                            "arguments": tc.arguments,
                        }
                    })
                })
                .collect();
            msgs.push(json!({
                "role": "assistant",
                "content": m.content,
                "tool_calls": tcs,
            }));
        } else if m.role == "tool" {
            msgs.push(json!({
                "role": "tool",
                "content": m.content,
                "tool_name": m.tool_name.clone().unwrap_or_default(),
            }));
        } else if m.images.is_empty() {
            msgs.push(json!({
                "role": m.role,
                "content": m.content,
            }));
        } else {
            let imgs: Vec<&str> = m
                .images
                .iter()
                .filter(|(mime, _)| mime.starts_with("image/"))
                .map(|(_, b64)| b64.as_str())
                .collect();
            if imgs.is_empty() {
                msgs.push(json!({
                    "role": m.role,
                    "content": m.content,
                }));
            } else {
                msgs.push(json!({
                    "role": m.role,
                    "content": m.content,
                    "images": imgs,
                }));
            }
        }
    }

    let tools: Vec<Value> = req
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters_schema,
                }
            })
        })
        .collect();

    let mut body = json!({
        "model": model_name,
        "messages": msgs,
        "stream": true,
        "options": {
            "temperature": req.temperature,
            "num_predict": req.max_tokens,
        }
    });
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }

    let (first_byte_timeout, chunk_stall_timeout) =
        crate::adaptive_timeouts_for_request(&req.model_id, true);
    let http_req = gate
        .request(Method::POST, &url, "local_ollama_inference")?
        .json(&body);
    let resp = tokio::time::timeout(first_byte_timeout, http_req.send())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Local Ollama request timed out after {}s for model '{}'",
                first_byte_timeout.as_secs(),
                req.model_id
            )
        })??;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Local Ollama returned {status}: {text}");
    }

    let stream_start = Instant::now();
    let mut saw_any_chunk = false;
    let mut raw_content = String::new();
    let mut raw_thinking = String::new();
    let mut tool_calls = Vec::new();
    let mut prompt_tokens = 0u64;
    let mut completion_tokens = 0u64;
    let mut eval_duration_ns = 0u64;
    let mut prompt_eval_duration_ns = 0u64;
    let mut first_token_ms: Option<u64> = None;
    let mut buf: Vec<u8> = Vec::new();
    let mut last_flush = Instant::now();
    let mut stream = resp.bytes_stream();

    #[allow(clippy::too_many_arguments)]
    let process_line = |line: &str,
                        raw_content: &mut String,
                        raw_thinking: &mut String,
                        tool_calls: &mut Vec<ToolCallRequest>,
                        prompt_tokens: &mut u64,
                        completion_tokens: &mut u64,
                        eval_duration_ns: &mut u64,
                        prompt_eval_duration_ns: &mut u64|
     -> bool {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return false;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            return false;
        };
        let mut updated = false;
        if let Some(c) = val["message"]["content"].as_str() {
            if !c.is_empty() {
                raw_content.push_str(c);
                updated = true;
            }
        }
        if let Some(t) = val["message"]["thinking"].as_str() {
            if !t.is_empty() {
                raw_thinking.push_str(t);
                updated = true;
            }
        }
        if let Some(arr) = val["message"]["tool_calls"].as_array() {
            for tc in arr {
                if let Some(name) = tc["function"]["name"].as_str() {
                    let args = tc["function"]["arguments"].clone();
                    tool_calls.push(ToolCallRequest {
                        id: Uuid::new_v4().to_string(),
                        name: name.to_string(),
                        arguments: args,
                        thought_signature: None,
                    });
                }
            }
        }
        if let Some(pe) = val["prompt_eval_count"].as_u64() {
            *prompt_tokens = pe;
        }
        if let Some(ec) = val["eval_count"].as_u64() {
            *completion_tokens = ec;
        }
        if let Some(ed) = val["eval_duration"].as_u64() {
            *eval_duration_ns = ed;
        }
        if let Some(pd) = val["prompt_eval_duration"].as_u64() {
            *prompt_eval_duration_ns = pd;
        }
        updated
    };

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
                    "Local Ollama stream timed out after {}s for model '{}'",
                    active_timeout.as_secs(),
                    req.model_id
                )
            })?;
        let Some(chunk) = next_item else {
            break;
        };
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                if !raw_content.trim().is_empty()
                    || !raw_thinking.trim().is_empty()
                    || !tool_calls.is_empty()
                {
                    tracing::warn!(
                        error = %e,
                        model = %req.model_id,
                        content_len = raw_content.len(),
                        tool_calls = tool_calls.len(),
                        "Local Ollama stream ended early with decode error; salvaging partial generation"
                    );
                    break;
                }
                return Err(e.into());
            }
        };
        saw_any_chunk = true;
        buf.extend_from_slice(&chunk);
        let mut any_delta = false;
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line_bytes: Vec<u8> = buf.drain(..=pos).collect();
            let line = String::from_utf8_lossy(&line_bytes);
            if process_line(
                &line,
                &mut raw_content,
                &mut raw_thinking,
                &mut tool_calls,
                &mut prompt_tokens,
                &mut completion_tokens,
                &mut eval_duration_ns,
                &mut prompt_eval_duration_ns,
            ) {
                any_delta = true;
                if first_token_ms.is_none() {
                    first_token_ms = Some(start.elapsed().as_millis() as u64);
                }
            }
        }
        if any_delta && last_flush.elapsed() >= Duration::from_millis(75) {
            let (clean_so_far, tag_th) = extract_think_tags_streaming(&raw_content);
            let clean_preview = strip_live_inline_tool_markup(&clean_so_far);
            let combined_th = match (raw_thinking.trim().is_empty(), tag_th) {
                (true, Some(t)) => t,
                (false, Some(t)) => format!("{}\n\n{t}", raw_thinking.trim()),
                (false, None) => raw_thinking.clone(),
                (true, None) => String::new(),
            };
            let est_comp_tok = if completion_tokens > 0 {
                completion_tokens
            } else {
                ((clean_so_far.len() + combined_th.len()) / 4).max(1) as u64
            };
            let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
            store
                .update_activity_stream_metrics(&combined_th, clean_preview, est_comp_tok, live_tps)
                .await;
            last_flush = Instant::now();
        }
    }

    if !buf.is_empty() {
        let line = String::from_utf8_lossy(&buf);
        let _ = process_line(
            &line,
            &mut raw_content,
            &mut raw_thinking,
            &mut tool_calls,
            &mut prompt_tokens,
            &mut completion_tokens,
            &mut eval_duration_ns,
            &mut prompt_eval_duration_ns,
        );
    }

    if saw_any_chunk {
        let (clean_so_far, tag_th) = extract_think_tags_streaming(&raw_content);
        let clean_preview = strip_live_inline_tool_markup(&clean_so_far);
        let combined_th = match (raw_thinking.trim().is_empty(), tag_th) {
            (true, Some(t)) => t,
            (false, Some(t)) => format!("{}\n\n{t}", raw_thinking.trim()),
            (false, None) => raw_thinking.clone(),
            (true, None) => String::new(),
        };
        let est_comp_tok = if completion_tokens > 0 {
            completion_tokens
        } else {
            ((clean_so_far.len() + combined_th.len()) / 4).max(1) as u64
        };
        let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
        store
            .update_activity_stream_metrics(&combined_th, clean_preview, est_comp_tok, live_tps)
            .await;
    }

    let (mut clean_content, tag_thinking) = extract_think_tags(&raw_content);
    let msg_thinking = if raw_thinking.trim().is_empty() {
        None
    } else {
        Some(raw_thinking.trim().to_string())
    };
    let thinking = match (msg_thinking, tag_thinking) {
        (Some(a), Some(b)) => Some(format!("{a}\n\n{b}")),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    if tool_calls.is_empty() && !req.tools.is_empty() {
        let allowed: Vec<&str> = req.tools.iter().map(|t| t.name.as_str()).collect();
        let (stripped, extracted) = extract_fallback_tool_calls_and_clean(&clean_content, &allowed);
        if !extracted.is_empty() {
            clean_content = stripped;
            tool_calls = extracted;
        }
    }

    if req.model_id.starts_with("local::")
        && prompt_tokens == 0
        && completion_tokens == 0
        && (!clean_content.is_empty() || !tool_calls.is_empty())
    {
        let th_len = thinking.as_deref().map(str::len).unwrap_or(0);
        let req_chars: usize = req.system_prompt.len()
            + req.messages.iter().map(|m| m.content.len()).sum::<usize>();
        prompt_tokens = ((req_chars / 4) as u64).max(1);
        completion_tokens = (((clean_content.len() + th_len) / 4) as u64).max(1);
    }

    let latency_ms = start.elapsed().as_millis() as u64;
    let tokens_per_sec = if completion_tokens > 0 && eval_duration_ns > 0 {
        Some((completion_tokens as f64) / (eval_duration_ns as f64 / 1_000_000_000.0))
    } else if completion_tokens > 0 && latency_ms > 0 {
        Some((completion_tokens as f64) / (latency_ms as f64 / 1000.0))
    } else {
        None
    };
    let ttft_ms = first_token_ms.or_else(|| {
        (prompt_eval_duration_ns > 0).then_some(prompt_eval_duration_ns / 1_000_000)
    });

    Ok(CompletionResponse {
        content: clean_content,
        thinking,
        tool_calls,
        prompt_tokens,
        completion_tokens,
        thinking_tokens: 0,
        latency_ms,
        actual_model_id: req.model_id.clone(),
        switched_from: None,
        switch_reason: None,
        tokens_per_sec,
        ttft_ms,
    })
}

#[derive(Debug, Default)]
pub(crate) struct OpenAiStreamToolAcc {
    id: String,
    name: String,
    arguments_buf: String,
}

#[derive(Debug, Default)]
pub(crate) struct OpenAiStreamAccumulator {
    raw_content: String,
    reasoning_out: String,
    tools: BTreeMap<usize, OpenAiStreamToolAcc>,
    prompt_tokens: u64,
    completion_tokens: u64,
    thinking_tokens: u64,
    predicted_per_second: Option<f64>,
    prompt_ms: Option<f64>,
    first_token_ms: Option<u64>,
}

impl OpenAiStreamAccumulator {
    pub(crate) fn apply_chunk(&mut self, val: &Value) -> bool {
        let mut updated = false;
        let delta = &val["choices"][0]["delta"];
        if let Some(c) = delta["content"].as_str() {
            if !c.is_empty() {
                self.raw_content.push_str(c);
                updated = true;
            }
        }
        if let Some(r) = delta["reasoning_content"]
            .as_str()
            .or_else(|| delta["reasoning"].as_str())
        {
            if !r.is_empty() {
                self.reasoning_out.push_str(r);
                updated = true;
            }
        }
        if let Some(arr) = delta["tool_calls"].as_array() {
            for (vec_idx, tc) in arr.iter().enumerate() {
                let idx = tc["index"]
                    .as_u64()
                    .map(|n| n as usize)
                    .unwrap_or(vec_idx);
                let entry = self.tools.entry(idx).or_default();
                if let Some(id) = tc["id"].as_str() {
                    if !id.is_empty() && entry.id.is_empty() {
                        entry.id = id.to_string();
                    }
                }
                if let Some(name) = tc["function"]["name"].as_str() {
                    entry.name.push_str(name);
                    updated = true;
                }
                if let Some(args) = tc["function"]["arguments"].as_str() {
                    entry.arguments_buf.push_str(args);
                    updated = true;
                }
            }
        }
        if let Some(pt) = val["usage"]["prompt_tokens"]
            .as_u64()
            .or_else(|| val["timings"]["prompt_n"].as_u64())
            .or_else(|| val["prompt_eval_count"].as_u64())
        {
            self.prompt_tokens = pt;
        }
        if let Some(ct) = val["usage"]["completion_tokens"]
            .as_u64()
            .or_else(|| val["timings"]["predicted_n"].as_u64())
            .or_else(|| val["eval_count"].as_u64())
        {
            self.completion_tokens = ct;
        }
        if let Some(rt) = val["usage"]["completion_tokens_details"]["reasoning_tokens"].as_u64() {
            self.thinking_tokens = rt;
        }
        if let Some(tps) = val["timings"]["predicted_per_second"].as_f64() {
            self.predicted_per_second = Some(tps);
        }
        if let Some(pms) = val["timings"]["prompt_ms"].as_f64() {
            self.prompt_ms = Some(pms);
        }
        updated
    }

    pub(crate) fn apply_non_streaming_json(&mut self, val: &Value) {
        let msg = &val["choices"][0]["message"];
        if let Some(c) = msg["content"].as_str() {
            self.raw_content = c.to_string();
        }
        if let Some(r) = msg["reasoning_content"]
            .as_str()
            .or_else(|| msg["reasoning"].as_str())
        {
            self.reasoning_out = r.to_string();
        }
        if let Some(arr) = msg["tool_calls"].as_array() {
            for (idx, tc) in arr.iter().enumerate() {
                if let Some(name) = tc["function"]["name"].as_str() {
                    let id = tc["id"]
                        .as_str()
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| Uuid::new_v4().to_string());
                    let raw_args = &tc["function"]["arguments"];
                    let arguments_buf = if let Some(s) = raw_args.as_str() {
                        s.to_string()
                    } else if raw_args.is_null() {
                        "{}".to_string()
                    } else {
                        raw_args.to_string()
                    };
                    self.tools.insert(
                        idx,
                        OpenAiStreamToolAcc {
                            id,
                            name: name.to_string(),
                            arguments_buf,
                        },
                    );
                }
            }
        }
        if let Some(pt) = val["usage"]["prompt_tokens"]
            .as_u64()
            .or_else(|| val["timings"]["prompt_n"].as_u64())
            .or_else(|| val["prompt_eval_count"].as_u64())
        {
            self.prompt_tokens = pt;
        }
        if let Some(ct) = val["usage"]["completion_tokens"]
            .as_u64()
            .or_else(|| val["timings"]["predicted_n"].as_u64())
            .or_else(|| val["eval_count"].as_u64())
        {
            self.completion_tokens = ct;
        }
        if let Some(rt) = val["usage"]["completion_tokens_details"]["reasoning_tokens"].as_u64() {
            self.thinking_tokens = rt;
        }
        if let Some(tps) = val["timings"]["predicted_per_second"].as_f64() {
            self.predicted_per_second = Some(tps);
        }
        if let Some(pms) = val["timings"]["prompt_ms"].as_f64() {
            self.prompt_ms = Some(pms);
        }
    }

    pub(crate) fn live_deltas(&self) -> (String, String) {
        let (clean_content, leaked_th) = extract_think_tags_streaming(&self.raw_content);
        let thought = match (
            self.reasoning_out.trim().is_empty(),
            leaked_th.as_deref().map(str::trim),
        ) {
            (false, Some(t)) if !t.is_empty() => format!("{}\n\n{t}", self.reasoning_out.trim()),
            (false, _) => self.reasoning_out.trim().to_string(),
            (true, Some(t)) => t.to_string(),
            (true, None) => String::new(),
        };
        (thought, clean_content)
    }

    pub(crate) fn into_response(
        self,
        req: &CompletionRequest,
        latency_ms: u64,
    ) -> CompletionResponse {
        let (mut clean_content, tag_thinking) = extract_think_tags(&self.raw_content);
        let reasoning_clean = {
            let trimmed = self.reasoning_out.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        };
        let thinking = match (reasoning_clean, tag_thinking) {
            (Some(r), Some(t)) => Some(format!("{r}\n\n{t}")),
            (Some(r), None) => Some(r),
            (None, Some(t)) => Some(t),
            (None, None) => None,
        };

        let mut tool_calls: Vec<ToolCallRequest> = self
            .tools
            .into_values()
            .filter(|t| !t.name.trim().is_empty())
            .map(|t| {
                let id = if t.id.trim().is_empty() {
                    Uuid::new_v4().to_string()
                } else {
                    t.id
                };
                let trimmed = t.arguments_buf.trim();
                let arguments = if trimmed.is_empty() {
                    json!({})
                } else {
                    serde_json::from_str(trimmed)
                        .unwrap_or_else(|_| json!({ "raw": t.arguments_buf }))
                };
                ToolCallRequest {
                    id,
                    name: t.name,
                    arguments,
                    thought_signature: None,
                }
            })
            .collect();

        if tool_calls.is_empty() && !req.tools.is_empty() {
            let allowed: Vec<&str> = req.tools.iter().map(|t| t.name.as_str()).collect();
            let (stripped, extracted) =
                extract_fallback_tool_calls_and_clean(&clean_content, &allowed);
            if !extracted.is_empty() {
                clean_content = stripped;
                tool_calls = extracted;
            }
        }

        let (prompt_tokens, completion_tokens) = if req.model_id.starts_with("local::")
            && self.prompt_tokens == 0
            && self.completion_tokens == 0
            && (!clean_content.is_empty() || !tool_calls.is_empty())
        {
            let th_len = thinking.as_deref().map(str::len).unwrap_or(0);
            let req_chars: usize = req.system_prompt.len()
                + req.messages.iter().map(|m| m.content.len()).sum::<usize>();
            (
                ((req_chars / 4) as u64).max(1),
                (((clean_content.len() + th_len) / 4) as u64).max(1),
            )
        } else {
            (self.prompt_tokens, self.completion_tokens)
        };

        let tokens_per_sec = self.predicted_per_second.or_else(|| {
            (completion_tokens > 0 && latency_ms > 0)
                .then_some((completion_tokens as f64) / (latency_ms as f64 / 1000.0))
        });
        let ttft_ms = self
            .first_token_ms
            .or_else(|| self.prompt_ms.map(|ms| ms.round().max(0.0) as u64));

        CompletionResponse {
            content: clean_content,
            thinking,
            tool_calls,
            prompt_tokens,
            completion_tokens,
            thinking_tokens: self.thinking_tokens,
            latency_ms,
            actual_model_id: req.model_id.clone(),
            switched_from: None,
            switch_reason: None,
            tokens_per_sec,
            ttft_ms,
        }
    }
}

/// Shared SSE stream driver with per-chunk stall timeout, 45ms live-activity delta throttling,
/// and automatic non-SSE JSON body fallback.
pub(crate) async fn drive_sse_stream(
    resp: reqwest::Response,
    store: &CinderStore,
    first_byte_timeout: Duration,
    chunk_stall_timeout: Duration,
    label: &str,
    model_id: &str,
    mut apply_event: impl FnMut(&Value, &mut String, &mut String) -> bool,
) -> anyhow::Result<Option<Value>> {
    let stream_start = Instant::now();
    let mut buf: Vec<u8> = Vec::new();
    let mut raw_body: Vec<u8> = Vec::new();
    let mut saw_any_chunk = false;
    let mut saw_sse_data = false;
    let mut last_flush = Instant::now();
    let mut stream = resp.bytes_stream();
    let mut latest_thought = String::new();
    let mut latest_text = String::new();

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
                    "{label} timed out after {}s for model '{model_id}'",
                    active_timeout.as_secs()
                )
            })?;
        let Some(chunk) = next_item else {
            break;
        };
        let chunk = match chunk {
            Ok(c) => c,
            Err(e) => {
                if saw_sse_data
                    && (!latest_text.trim().is_empty() || !latest_thought.trim().is_empty())
                {
                    tracing::warn!(
                        error = %e,
                        model = %model_id,
                        text_len = latest_text.len(),
                        "SSE stream ended early with decode error; salvaging partial generation"
                    );
                    break;
                }
                return Err(e.into());
            }
        };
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
                    if apply_event(&val, &mut latest_thought, &mut latest_text) {
                        any_delta = true;
                    }
                }
            }
        }

        if any_delta && last_flush.elapsed() >= Duration::from_millis(45) {
            let clean_preview = strip_live_inline_tool_markup(&latest_text);
            let est_comp_tok = ((latest_text.len() + latest_thought.len()) / 4).max(1) as u64;
            let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
            store
                .update_activity_stream_metrics(&latest_thought, clean_preview, est_comp_tok, live_tps)
                .await;
            last_flush = Instant::now();
        }
    }

    if !buf.is_empty() {
        let line = String::from_utf8_lossy(&buf);
        if let Some(data_payload) = line.trim().strip_prefix("data:") {
            let json_str = data_payload.trim();
            if !json_str.is_empty() && json_str != "[DONE]" {
                saw_sse_data = true;
                raw_body.clear();
                if let Ok(val) = serde_json::from_str::<Value>(json_str) {
                    let _ = apply_event(&val, &mut latest_thought, &mut latest_text);
                }
            }
        }
    }

    if !saw_sse_data && !raw_body.is_empty() {
        if let Ok(val) = serde_json::from_slice::<Value>(&raw_body) {
            return Ok(Some(val));
        }
    }

    if saw_sse_data {
        let clean_preview = strip_live_inline_tool_markup(&latest_text);
        let est_comp_tok = ((latest_text.len() + latest_thought.len()) / 4).max(1) as u64;
        let live_tps = est_comp_tok as f32 / stream_start.elapsed().as_secs_f32().max(0.2);
        store
            .update_activity_stream_metrics(&latest_thought, clean_preview, est_comp_tok, live_tps)
            .await;
    }

    Ok(None)
}

pub(crate) async fn complete_openai_compat(
    gate: &NetworkGate,
    store: &CinderStore,
    url: &str,
    bearer_token: Option<&str>,
    model_name: &str,
    req: &CompletionRequest,
    purpose: &str,
) -> anyhow::Result<CompletionResponse> {
    let (resp, _) = complete_openai_compat_with_headers(
        gate,
        store,
        url,
        bearer_token,
        model_name,
        req,
        purpose,
    )
    .await?;
    Ok(resp)
}

pub(crate) async fn complete_openai_compat_with_headers(
    gate: &NetworkGate,
    store: &CinderStore,
    url: &str,
    bearer_token: Option<&str>,
    model_name: &str,
    req: &CompletionRequest,
    purpose: &str,
) -> anyhow::Result<(CompletionResponse, RateHeaders)> {
    let start = Instant::now();

    let mut msgs = Vec::new();
    if !req.system_prompt.trim().is_empty() {
        msgs.push(json!({ "role": "system", "content": req.system_prompt }));
    }
    for m in &req.messages {
        if m.role == "assistant" && !m.tool_calls.is_empty() {
            let tcs: Vec<Value> = m
                .tool_calls
                .iter()
                .map(|tc| {
                    json!({
                        "id": tc.id,
                        "type": "function",
                        "function": {
                            "name": tc.name,
                            "arguments": tc.arguments.to_string(),
                        }
                    })
                })
                .collect();
            msgs.push(json!({
                "role": "assistant",
                "content": m.content,
                "tool_calls": tcs,
            }));
        } else if m.role == "tool" {
            msgs.push(json!({
                "role": "tool",
                "tool_call_id": m.tool_call_id.clone().unwrap_or_else(|| "call_0".into()),
                "content": m.content,
            }));
        } else if m.images.is_empty() {
            msgs.push(json!({
                "role": m.role,
                "content": m.content,
            }));
        } else {
            let mut parts = Vec::new();
            if !m.content.trim().is_empty() {
                parts.push(json!({ "type": "text", "text": m.content }));
            }
            for (mime, b64) in m
                .images
                .iter()
                .filter(|(mime, _)| mime.starts_with("image/"))
            {
                parts.push(json!({
                    "type": "image_url",
                    "image_url": { "url": format!("data:{mime};base64,{b64}") },
                }));
            }
            if parts.len() <= 1 && !m.images.iter().any(|(mime, _)| mime.starts_with("image/")) {
                msgs.push(json!({
                    "role": m.role,
                    "content": m.content,
                }));
            } else {
                msgs.push(json!({
                    "role": m.role,
                    "content": parts,
                }));
            }
        }
    }

    let tools: Vec<Value> = req
        .tools
        .iter()
        .map(|t| {
            json!({
                "type": "function",
                "function": {
                    "name": t.name,
                    "description": t.description,
                    "parameters": t.parameters_schema,
                }
            })
        })
        .collect();

    let mut body = json!({
        "model": model_name,
        "messages": msgs,
        "temperature": req.temperature,
        "max_tokens": req.max_tokens,
        "stream": true,
    });
    if purpose == "openrouter_api" || purpose == "local_inference" {
        body["stream_options"] = json!({ "include_usage": true });
    }
    if !tools.is_empty() {
        body["tools"] = Value::Array(tools);
    }

    let mut http_req = gate.request(Method::POST, url, purpose)?.json(&body);
    if purpose == "local_inference" {
        http_req = http_req.header(CONNECTION, "close");
    }
    if let Some(tok) = bearer_token {
        http_req = http_req.bearer_auth(tok);
    }

    let (first_byte_timeout, chunk_stall_timeout) =
        crate::adaptive_timeouts_for_request(&req.model_id, purpose == "local_inference");
    let resp = tokio::time::timeout(first_byte_timeout, http_req.send())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Endpoint {url} request timed out after {}s for model '{}'",
                first_byte_timeout.as_secs(),
                req.model_id
            )
        })??;
    let rate_headers = extract_rate_headers(resp.headers());
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Endpoint {url} returned HTTP {status}: {text}");
    }

    let mut acc = OpenAiStreamAccumulator::default();
    if let Some(non_sse_val) = drive_sse_stream(
        resp,
        store,
        first_byte_timeout,
        chunk_stall_timeout,
        &format!("Endpoint {url} stream"),
        &req.model_id,
        |val, out_th, out_txt| {
            let changed = acc.apply_chunk(val);
            if changed {
                if acc.first_token_ms.is_none() {
                    acc.first_token_ms = Some(start.elapsed().as_millis() as u64);
                }
                let (th, txt) = acc.live_deltas();
                *out_th = th;
                *out_txt = txt;
            }
            changed
        },
    )
    .await?
    {
        acc.apply_non_streaming_json(&non_sse_val);
        let (th, txt) = acc.live_deltas();
        store.update_activity_deltas(&th, &txt).await;
    }

    Ok((
        acc.into_response(req, start.elapsed().as_millis() as u64),
        rate_headers,
    ))
}


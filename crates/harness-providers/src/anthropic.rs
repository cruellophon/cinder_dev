use crate::openai_compat::drive_sse_stream;
use crate::{
    extract_rate_headers, CompletionRequest, CompletionResponse, ProviderMessage, RateHeaders,
    ToolCallRequest,
};
use harness_net::NetworkGate;
use harness_store::CinderStore;
use reqwest::Method;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::time::Instant;
use uuid::Uuid;

pub(crate) fn build_anthropic_messages(messages_in: &[ProviderMessage]) -> Vec<Value> {
    let mut messages: Vec<Value> = Vec::new();
    for m in messages_in {
        if m.role == "assistant" {
            let mut blocks = Vec::new();
            if !m.content.trim().is_empty() {
                blocks.push(json!({ "type": "text", "text": m.content }));
            }
            for tc in &m.tool_calls {
                let input = if tc.arguments.is_object() {
                    tc.arguments.clone()
                } else {
                    json!({})
                };
                blocks.push(json!({
                    "type": "tool_use",
                    "id": tc.id,
                    "name": tc.name,
                    "input": input,
                }));
            }
            if blocks.is_empty() {
                messages.push(json!({ "role": "assistant", "content": "" }));
            } else {
                messages.push(json!({ "role": "assistant", "content": blocks }));
            }
        } else if m.role == "tool" {
            let block = json!({
                "type": "tool_result",
                "tool_use_id": m.tool_call_id.clone().unwrap_or_else(|| "tool_0".into()),
                "content": m.content,
            });
            let merged_into_prev = if let Some(last) = messages.last_mut() {
                let is_user_tool_turn = last["role"] == "user"
                    && last["content"]
                        .as_array()
                        .map(|arr| arr.iter().any(|b| b["type"] == "tool_result"))
                        .unwrap_or(false);
                if is_user_tool_turn {
                    if let Some(arr) = last["content"].as_array_mut() {
                        arr.push(block.clone());
                    }
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !merged_into_prev {
                messages.push(json!({
                    "role": "user",
                    "content": [block]
                }));
            }
        } else if m.images.is_empty() {
            messages.push(json!({ "role": "user", "content": m.content }));
        } else {
            let mut blocks = Vec::new();
            for (mime, b64) in &m.images {
                if mime == "application/pdf" {
                    blocks.push(json!({
                        "type": "document",
                        "source": {
                            "type": "base64",
                            "media_type": mime,
                            "data": b64,
                        }
                    }));
                } else if mime.starts_with("image/") {
                    blocks.push(json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": mime,
                            "data": b64,
                        }
                    }));
                }
            }
            if blocks.is_empty() {
                messages.push(json!({ "role": "user", "content": m.content }));
            } else {
                blocks.push(json!({ "type": "text", "text": m.content }));
                messages.push(json!({ "role": "user", "content": blocks }));
            }
        }
    }
    messages
}

#[derive(Debug, Default)]
pub(crate) struct AnthropicStreamToolAcc {
    id: String,
    name: String,
    input_json_buf: String,
    initial_input: Value,
}

#[derive(Debug, Default)]
pub(crate) struct AnthropicStreamAccumulator {
    text_out: String,
    thought_out: String,
    tools: BTreeMap<usize, AnthropicStreamToolAcc>,
    prompt_tokens: u64,
    completion_tokens: u64,
}

impl AnthropicStreamAccumulator {
    pub(crate) fn apply_chunk(&mut self, val: &Value) -> bool {
        let mut updated = false;
        match val["type"].as_str().unwrap_or("") {
            "message_start" => {
                if let Some(in_tok) = val["message"]["usage"]["input_tokens"].as_u64() {
                    self.prompt_tokens = in_tok;
                }
            }
            "content_block_start" => {
                let idx = val["index"].as_u64().unwrap_or(0) as usize;
                let cb = &val["content_block"];
                match cb["type"].as_str().unwrap_or("") {
                    "text" => {
                        if !self.text_out.is_empty() && !self.text_out.ends_with('\n') {
                            self.text_out.push('\n');
                            updated = true;
                        }
                        if let Some(t) = cb["text"].as_str() {
                            if !t.is_empty() {
                                self.text_out.push_str(t);
                                updated = true;
                            }
                        }
                    }
                    "thinking" => {
                        if let Some(t) = cb["thinking"].as_str() {
                            if !t.is_empty() {
                                self.thought_out.push_str(t);
                                updated = true;
                            }
                        }
                    }
                    "tool_use" => {
                        let name = cb["name"].as_str().unwrap_or("").to_string();
                        let id = cb["id"]
                            .as_str()
                            .map(|s| s.to_string())
                            .unwrap_or_else(|| Uuid::new_v4().to_string());
                        let initial_input = if cb["input"].is_object() {
                            cb["input"].clone()
                        } else {
                            json!({})
                        };
                        self.tools.insert(
                            idx,
                            AnthropicStreamToolAcc {
                                id,
                                name,
                                input_json_buf: String::new(),
                                initial_input,
                            },
                        );
                        updated = true;
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let idx = val["index"].as_u64().unwrap_or(0) as usize;
                let delta = &val["delta"];
                match delta["type"].as_str().unwrap_or("") {
                    "thinking_delta" => {
                        if let Some(t) = delta["thinking"].as_str() {
                            if !t.is_empty() {
                                self.thought_out.push_str(t);
                                updated = true;
                            }
                        }
                    }
                    "text_delta" => {
                        if let Some(t) = delta["text"].as_str() {
                            if !t.is_empty() {
                                self.text_out.push_str(t);
                                updated = true;
                            }
                        }
                    }
                    "input_json_delta" => {
                        if let Some(pj) = delta["partial_json"].as_str() {
                            self.tools
                                .entry(idx)
                                .or_default()
                                .input_json_buf
                                .push_str(pj);
                            updated = true;
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(out_tok) = val["usage"]["output_tokens"].as_u64() {
                    self.completion_tokens = out_tok;
                }
            }
            _ => {}
        }
        updated
    }

    pub(crate) fn apply_non_streaming_json(&mut self, val: &Value) {
        if let Some(blocks) = val["content"].as_array() {
            for (idx, b) in blocks.iter().enumerate() {
                match b["type"].as_str().unwrap_or("") {
                    "thinking" => {
                        if let Some(t) = b["thinking"].as_str() {
                            self.thought_out.push_str(t);
                        }
                    }
                    "text" => {
                        if let Some(t) = b["text"].as_str() {
                            if !self.text_out.is_empty() {
                                self.text_out.push('\n');
                            }
                            self.text_out.push_str(t);
                        }
                    }
                    "tool_use" => {
                        if let Some(name) = b["name"].as_str() {
                            self.tools.insert(
                                idx,
                                AnthropicStreamToolAcc {
                                    id: b["id"]
                                        .as_str()
                                        .map(|s| s.to_string())
                                        .unwrap_or_else(|| Uuid::new_v4().to_string()),
                                    name: name.to_string(),
                                    input_json_buf: String::new(),
                                    initial_input: b["input"].clone(),
                                },
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(pt) = val["usage"]["input_tokens"].as_u64() {
            self.prompt_tokens = pt;
        }
        if let Some(ct) = val["usage"]["output_tokens"].as_u64() {
            self.completion_tokens = ct;
        }
    }

    pub(crate) fn into_response(self, model_id: &str, latency_ms: u64) -> CompletionResponse {
        let tool_calls = self
            .tools
            .into_values()
            .filter(|t| !t.name.trim().is_empty())
            .map(|t| {
                let id = if t.id.trim().is_empty() {
                    Uuid::new_v4().to_string()
                } else {
                    t.id
                };
                let trimmed = t.input_json_buf.trim();
                let arguments = if trimmed.is_empty() {
                    t.initial_input
                } else {
                    serde_json::from_str(trimmed)
                        .unwrap_or_else(|_| json!({ "raw": t.input_json_buf }))
                };
                ToolCallRequest {
                    id,
                    name: t.name,
                    arguments,
                    thought_signature: None,
                }
            })
            .collect();

        CompletionResponse {
            content: self.text_out,
            thinking: if self.thought_out.trim().is_empty() {
                None
            } else {
                Some(self.thought_out)
            },
            tool_calls,
            prompt_tokens: self.prompt_tokens,
            completion_tokens: self.completion_tokens,
            thinking_tokens: 0,
            latency_ms,
            actual_model_id: model_id.to_string(),
            switched_from: None,
            switch_reason: None,
            tokens_per_sec: None,
            ttft_ms: None,
        }
    }
}

pub(crate) async fn complete_anthropic(
    gate: &NetworkGate,
    store: &CinderStore,
    api_key: &str,
    req: &CompletionRequest,
) -> anyhow::Result<(CompletionResponse, RateHeaders)> {
    let start = Instant::now();
    let url = "https://api.anthropic.com/v1/messages";

    let messages = build_anthropic_messages(&req.messages);

    let mut body = json!({
        "model": req.model_id,
        "max_tokens": req.max_tokens.max(1024),
        "messages": messages,
        "stream": true,
    });
    if !req.system_prompt.trim().is_empty() {
        body["system"] = Value::String(req.system_prompt.clone());
    }
    if !req.tools.is_empty() {
        let tools: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.parameters_schema,
                })
            })
            .collect();
        body["tools"] = Value::Array(tools);
    }

    let http_req = gate
        .request(Method::POST, url, "anthropic_api")?
        .header("x-api-key", api_key.trim())
        .header("anthropic-version", "2023-06-01")
        .json(&body);

    let (first_byte_timeout, chunk_stall_timeout) =
        crate::adaptive_timeouts_for_request(&req.model_id, false);
    let resp = tokio::time::timeout(first_byte_timeout, http_req.send())
        .await
        .map_err(|_| {
            anyhow::anyhow!(
                "Anthropic API request timed out after {}s for model '{}'",
                first_byte_timeout.as_secs(),
                req.model_id
            )
        })??;

    let rate_headers = extract_rate_headers(resp.headers());
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        anyhow::bail!("Anthropic API HTTP {status}: {text}");
    }

    let mut acc = AnthropicStreamAccumulator::default();
    if let Some(non_sse_val) = drive_sse_stream(
        resp,
        store,
        first_byte_timeout,
        chunk_stall_timeout,
        "Anthropic API stream",
        &req.model_id,
        |val, out_th, out_txt| {
            let changed = acc.apply_chunk(val);
            if changed {
                *out_th = acc.thought_out.clone();
                *out_txt = acc.text_out.clone();
            }
            changed
        },
    )
    .await?
    {
        acc.apply_non_streaming_json(&non_sse_val);
        store
            .update_activity_deltas(&acc.thought_out, &acc.text_out)
            .await;
    }

    Ok((
        acc.into_response(&req.model_id, start.elapsed().as_millis() as u64),
        rate_headers,
    ))
}


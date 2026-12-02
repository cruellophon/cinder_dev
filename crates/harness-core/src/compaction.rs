use chrono::Utc;
use harness_providers::{complete, CompletionRequest, ProviderMessage};
use harness_store::{CinderStore, ChatMessage, Session, ToolCallRecord};
use uuid::Uuid;

pub(crate) fn build_heuristic_compaction_summary(older: &[ChatMessage]) -> String {
    let mut bullets = Vec::new();
    let mut touched_files: Vec<String> = Vec::new();
    let mut error_notes: Vec<String> = Vec::new();

    for m in older {
        let condensed: String = m
            .content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        let max_len = if m.role == "user" { 280 } else { 180 };
        let preview: String = condensed.chars().take(max_len).collect();

        if m.role == "user" {
            bullets.push(format!("- **User goal**: {preview}"));
        } else {
            let tools_cnt = m.tool_calls.len();
            for tc in &m.tool_calls {
                if let Some(fp) = &tc.file_path {
                    if !touched_files.contains(fp) {
                        touched_files.push(fp.clone());
                    }
                }
                if tc.status == "error" {
                    let err_preview: String = tc
                        .output
                        .lines()
                        .next()
                        .unwrap_or("")
                        .trim()
                        .chars()
                        .take(120)
                        .collect();
                    if !err_preview.is_empty() && error_notes.len() < 6 {
                        error_notes.push(format!("- `{}` error: {}", tc.name, err_preview));
                    }
                }
            }
            bullets.push(format!(
                "- **{}**{}: {preview}",
                m.model_id.as_deref().unwrap_or("Assistant"),
                if tools_cnt > 0 {
                    format!(" ({tools_cnt} tool call(s))")
                } else {
                    String::new()
                }
            ));
        }
    }

    let files_line = if touched_files.is_empty() {
        String::new()
    } else {
        format!("\n\n**Files referenced**: `{}`", touched_files.join("`, `"))
    };
    let errors_line = if error_notes.is_empty() {
        String::new()
    } else {
        format!("\n\n**Observed tool errors**:\n{}", error_notes.join("\n"))
    };
    format!(
        "## Compacted Context Summary ({} earlier messages)\n{}{files_line}{errors_line}",
        older.len(),
        bullets.join("\n")
    )
}

fn truncate_historical_tool_outputs(messages: &mut [ChatMessage], max_chars: usize) {
    for m in messages.iter_mut() {
        for tc in &mut m.tool_calls {
            if tc.output.chars().count() > max_chars {
                tc.output = truncate_middle_utf8(&tc.output, max_chars);
            }
        }
    }
}

pub async fn compact_session_context(store: &CinderStore, session_id: &str) -> anyhow::Result<Session> {
    store
        .update(|s| {
            let sess = s.sessions.iter_mut().find(|x| x.id == session_id)?;
            let wire_chars: usize = sess
                .messages
                .iter()
                .rev()
                .take(16)
                .map(|m| m.content.len())
                .sum();
            let keep_tail = if sess.messages.len() > 5 {
                4usize
            } else if sess.messages.len() >= 2 && wire_chars > 8_000 {
                sess.messages.len() / 2
            } else {
                return Some(sess.clone());
            };
            let split_idx = sess.messages.len().saturating_sub(keep_tail).max(1);
            let older = &sess.messages[..split_idx];
            let content = build_heuristic_compaction_summary(older);

            let summary_msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".into(),
                content,
                thinking: None,
                model_id: Some("harness::compact".into()),
                latency_ms: Some(0),
                prompt_tokens: Some(0),
                completion_tokens: Some(0),
                tool_calls: Vec::new(),
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: Utc::now(),
            };

            let mut compacted = vec![summary_msg];
            compacted.extend(sess.messages.drain(split_idx..));
            truncate_historical_tool_outputs(&mut compacted, 1_200);
            sess.messages = compacted;
            sess.updated_at = Utc::now();
            Some(sess.clone())
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))
}

pub async fn compact_session_context_with_llm(
    ctx: &crate::HarnessContext<'_>,
    session_id: &str,
    model_id: &str,
) -> anyhow::Result<Session> {
    let snap = ctx.store.snapshot().await;
    let Some(sess_snap) = snap.sessions.iter().find(|x| x.id == session_id) else {
        anyhow::bail!("Session not found");
    };
    let wire_chars: usize = sess_snap
        .messages
        .iter()
        .rev()
        .take(16)
        .map(|m| m.content.len())
        .sum();
    let keep_tail = if sess_snap.messages.len() > 5 {
        4usize
    } else if sess_snap.messages.len() >= 2 && wire_chars > 8_000 {
        sess_snap.messages.len() / 2
    } else {
        return Ok(sess_snap.clone());
    };
    let split_idx = sess_snap.messages.len().saturating_sub(keep_tail).max(1);
    let older = &sess_snap.messages[..split_idx];
    let heuristic_fallback = build_heuristic_compaction_summary(older);

    let mut transcript = String::new();
    for m in older {
        let role = if m.role == "user" { "USER" } else { "ASSISTANT" };
        let body: String = m.content.trim().chars().take(1200).collect();
        if !body.is_empty() {
            transcript.push_str(&format!("[{role}]: {body}\n"));
        }
        for tc in &m.tool_calls {
            let fp = tc.file_path.as_deref().unwrap_or("");
            let err_note = if tc.status == "error" {
                format!(
                    " ERROR: {}",
                    tc.output.lines().next().unwrap_or("").trim().chars().take(120).collect::<String>()
                )
            } else {
                String::new()
            };
            transcript.push_str(&format!(
                "  - tool `{}` status={}{}{}\n",
                tc.name,
                tc.status,
                if fp.is_empty() { String::new() } else { format!(" file={fp}") },
                err_note
            ));
        }
        if transcript.chars().count() >= 15_500 {
            transcript.truncate(transcript.char_indices().take(15_500).last().map(|(i, _)| i).unwrap_or(0));
            break;
        }
    }

    let req = CompletionRequest {
        model_id: model_id.to_string(),
        system_prompt: "You condense earlier conversation history into a concise, accurate technical handoff checkpoint. Never invent file paths, symbols, or test results not shown in the transcript.".into(),
        messages: vec![ProviderMessage {
            role: "user".into(),
            content: format!(
                "Summarize these {} earlier messages using ONLY observed facts into these 4 concise Markdown headings:\n\
                ## Goal & Constraints\n\
                ## Key Decisions & Progress\n\
                ## Modified Files & Verified Results\n\
                ## Open Errors / Next Steps\n\n\
                Transcript:\n{transcript}",
                older.len()
            ),
            tool_call_id: None,
            tool_name: None,
            tool_calls: Vec::new(),
            images: Vec::new(),
        }],
        tools: Vec::new(),
        enable_thinking: false,
        max_tokens: 900,
        temperature: 0.1,
    };

    let compacted_content = match tokio::time::timeout(
        std::time::Duration::from_secs(20),
        complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req),
    )
    .await
    {
        Ok(Ok(resp)) if !resp.content.trim().is_empty() => format!(
            "## Compacted Context Summary ({} earlier messages)\n\n{}",
            older.len(),
            resp.content.trim()
        ),
        Ok(Ok(_)) => {
            tracing::warn!("LLM compaction returned empty summary; falling back to structured heuristic");
            heuristic_fallback
        }
        Ok(Err(e)) => {
            tracing::warn!("LLM compaction failed ({e}); falling back to structured heuristic");
            heuristic_fallback
        }
        Err(_) => {
            tracing::warn!("LLM compaction timed out after 20s; falling back to structured heuristic");
            heuristic_fallback
        }
    };

    ctx.store
        .update(|s| {
            let sess = s.sessions.iter_mut().find(|x| x.id == session_id)?;
            let keep_tail = 4usize;
            if sess.messages.len() <= keep_tail + 1 {
                return Some(sess.clone());
            }
            let split_idx = sess.messages.len().saturating_sub(keep_tail);
            let summary_msg = ChatMessage {
                id: Uuid::new_v4().to_string(),
                role: "assistant".into(),
                content: compacted_content,
                thinking: None,
                model_id: Some("harness::compact".into()),
                latency_ms: Some(0),
                prompt_tokens: Some(0),
                completion_tokens: Some(0),
                tool_calls: Vec::new(),
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: Utc::now(),
            };
            let mut compacted = vec![summary_msg];
            compacted.extend(sess.messages.drain(split_idx..));
            sess.messages = compacted;
            sess.updated_at = Utc::now();
            Some(sess.clone())
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))
}

pub(crate) fn truncate_middle_utf8(s: &str, max_chars: usize) -> String {
    let total = s.chars().count();
    if total <= max_chars || max_chars < 64 {
        return s.to_string();
    }
    let head_len = (max_chars * 65) / 100;
    let tail_len = max_chars.saturating_sub(head_len + 48).max(32);
    let head: String = s.chars().take(head_len).collect();
    let tail: String = s.chars().skip(total.saturating_sub(tail_len)).collect();
    let dropped = total.saturating_sub(head_len + tail_len);
    format!("{head}\n\n... [truncated {dropped} chars to fit context window] ...\n\n{tail}")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ContextBudgetBreakdown {
    pub system_tokens: usize,
    pub rules_tokens: usize,
    pub memory_tokens: usize,
    pub chat_tokens: usize,
    pub tool_tokens: usize,
    pub archived_tool_tokens: usize,
    pub total_tokens: usize,
    pub limit_tokens: usize,
    pub pct: f32,
}

pub fn estimate_session_context_budget(
    sess: &Session,
    workspace_rules: &str,
    memory_chars: usize,
    model_ctx_limit: usize,
) -> ContextBudgetBreakdown {
    let system_tokens = 650usize;
    let rules_tokens = workspace_rules.len().div_ceil(4);
    let memory_tokens = memory_chars.div_ceil(4);

    // Match `run_turn_with_routing`: only the most recent 16 messages are sent on the wire,
    // and historical completed `tool_calls` are stored locally for UI inspection rather than
    // re-sent verbatim on subsequent turns (unless the current turn is paused mid-tool).
    let len = sess.messages.len();
    let wire_start = len.saturating_sub(16);
    let wire_slice = &sess.messages[wire_start..];
    let has_paused_turn = sess.pending_approval.is_some() || sess.pending_fallback.is_some();

    let mut chat_chars = 0usize;
    let mut active_tool_chars = 0usize;
    let mut archived_tool_chars = 0usize;
    for (idx, m) in wire_slice.iter().enumerate() {
        chat_chars += m.content.len() + 24;
        let is_active_paused_msg = has_paused_turn && idx + 1 == wire_slice.len();
        for t in &m.tool_calls {
            let tlen = t.name.len() + t.arguments_json.len() + t.output.len() + 32;
            if is_active_paused_msg {
                active_tool_chars += tlen;
            } else {
                archived_tool_chars += tlen;
            }
        }
    }
    for m in &sess.messages[..wire_start] {
        for t in &m.tool_calls {
            archived_tool_chars += t.name.len() + t.arguments_json.len() + t.output.len() + 32;
        }
    }
    let chat_tokens = chat_chars.div_ceil(4);
    let tool_tokens = active_tool_chars.div_ceil(4);
    let archived_tool_tokens = archived_tool_chars.div_ceil(4);
    let total_tokens = system_tokens + rules_tokens + memory_tokens + chat_tokens + tool_tokens;
    let limit_tokens = model_ctx_limit.max(1);
    let pct = total_tokens as f32 / limit_tokens as f32;

    ContextBudgetBreakdown {
        system_tokens,
        rules_tokens,
        memory_tokens,
        chat_tokens,
        tool_tokens,
        archived_tool_tokens,
        total_tokens,
        limit_tokens,
        pct,
    }
}

pub(crate) fn estimate_provider_history_chars(history: &[ProviderMessage]) -> usize {
    history
        .iter()
        .map(|m| {
            let tc_len: usize = m
                .tool_calls
                .iter()
                .map(|t| t.name.len() + t.arguments.to_string().len() + 24)
                .sum();
            m.content.len() + tc_len + 32
        })
        .sum()
}

pub(crate) fn is_context_overflow_error(err_str: &str) -> bool {
    let lower = err_str.to_ascii_lowercase();
    lower.contains("exceeds the available context size")
        || lower.contains("context_length_exceeded")
        || lower.contains("maximum context length")
        || lower.contains("too many tokens")
        || lower.contains("prompt is too long")
        || (lower.contains("400") && lower.contains("context"))
}

/// Condense oversized or overflowing mid-task provider history in place while keeping tool-call pairs intact.
pub(crate) fn compact_provider_history_in_place(
    history: &mut Vec<ProviderMessage>,
    target_char_budget: usize,
    collected_tools: &[ToolCallRecord],
) -> bool {
    if history.is_empty() {
        return false;
    }
    let mut changed = false;
    let budget = target_char_budget.max(1800);
    let per_msg_cap = (budget / 2).max(1200);

    let total_len = history.len();

    for (idx, m) in history.iter_mut().enumerate() {
        if idx + 1 < total_len && !m.images.is_empty() {
            m.images.clear();
            m.content.push_str("\n[Earlier attached image omitted after context check]");
            changed = true;
        }
        if m.content.chars().count() > per_msg_cap {
            m.content = truncate_middle_utf8(&m.content, per_msg_cap);
            changed = true;
        }
    }

    if estimate_provider_history_chars(history) <= budget {
        return changed;
    }

    if history.len() > 3 {
        let mut split_idx = history.len().saturating_sub(3).max(1);
        while split_idx > 1 && history[split_idx].role == "tool" {
            split_idx -= 1;
        }
        while split_idx < history.len() && history[split_idx].role == "tool" {
            split_idx += 1;
        }

        if split_idx > 0 && split_idx < history.len() {
            let mut summary_lines = Vec::new();
            for m in &history[..split_idx] {
                let first_line = m.content.lines().next().unwrap_or("").trim();
                let preview: String = first_line.chars().take(140).collect();
                if m.role == "user" {
                    summary_lines.push(format!("- User: {preview}"));
                } else if m.role == "assistant" {
                    if !m.tool_calls.is_empty() {
                        let names: Vec<&str> = m.tool_calls.iter().map(|t| t.name.as_str()).collect();
                        summary_lines.push(format!("- Assistant called [{}]: {preview}", names.join(", ")));
                    } else if !preview.is_empty() {
                        summary_lines.push(format!("- Assistant: {preview}"));
                    }
                } else if m.role == "tool" {
                    let tname = m.tool_name.as_deref().unwrap_or("tool");
                    summary_lines.push(format!("- Tool `{tname}`: {preview}"));
                }
            }

            let mut touched_files: Vec<String> = Vec::new();
            for tc in collected_tools {
                if let Some(ref fp) = tc.file_path {
                    if !touched_files.contains(fp) {
                        touched_files.push(fp.clone());
                    }
                }
            }
            let files_note = if touched_files.is_empty() {
                String::new()
            } else {
                format!("\nFiles touched/read so far: `{}`", touched_files.join("`, `"))
            };

            let summary_text = format!(
                "[Mid-Task Auto-Compacted Context Checkpoint ({split_idx} earlier steps condensed)]\n{}\n{files_note}\nContinue seamlessly from the remaining recent steps below without repeating completed work.",
                summary_lines.join("\n")
            );
            let checkpoint_msg = ProviderMessage {
                role: "user".into(),
                content: truncate_middle_utf8(&summary_text, (budget / 3).max(900)),
                tool_call_id: None,
                tool_name: None,
                tool_calls: Vec::new(),
                images: Vec::new(),
            };

            let mut next = vec![checkpoint_msg];
            next.extend(history.drain(split_idx..));
            *history = next;
            changed = true;
        }
    }

    if estimate_provider_history_chars(history) > budget && !history.is_empty() {
        let slice_cap = (budget / history.len().max(1)).max(500);
        for m in history.iter_mut() {
            if !m.images.is_empty() {
                m.images.clear();
                changed = true;
            }
            if m.content.chars().count() > slice_cap {
                m.content = truncate_middle_utf8(&m.content, slice_cap);
                changed = true;
            }
        }
    }

    changed
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_store::{AgentMode, ChatMessage};

    #[test]
    fn context_budget_breakdown_sums_components_and_percentage() {
        let mut sess = Session {
            id: "s1".into(),
            title: "Test".into(),
            workspace_path: String::new(),
            mode: AgentMode::Auto,
            messages: vec![ChatMessage {
                id: "m1".into(),
                role: "user".into(),
                content: "a".repeat(400), // 400 + 24 = 424 chars => 106 tok
                thinking: None,
                model_id: None,
                latency_ms: None,
                prompt_tokens: None,
                completion_tokens: None,
                tool_calls: vec![ToolCallRecord {
                    id: "tc1".into(),
                    name: "read_file".into(),
                    arguments_json: "{}".into(),
                    status: "completed".into(),
                    output: "x".repeat(357),
                    diff: None,
                    file_path: None,
                    risk_tier: None,
                    subagent_summary: None,
                    subagent_model: None,
                }],
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: Utc::now(),
            }],
            pending_approval: None,
            active_plan: None,
            pending_question: None,
            pending_fallback: None,
            checkpoints: Vec::new(),
            artifacts: Vec::new(),
            pinned: false,
            archived: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        };

        // Completed historical tool calls stay off-wire and count under `archived_tool_tokens`.
        let b = estimate_session_context_budget(&sess, "Rule one", 80, 10_000);
        assert_eq!(b.system_tokens, 650);
        assert_eq!(b.rules_tokens, 2);
        assert_eq!(b.memory_tokens, 20);
        assert_eq!(b.chat_tokens, 106);
        assert_eq!(b.tool_tokens, 0);
        assert_eq!(b.archived_tool_tokens, 100);
        assert_eq!(b.total_tokens, 650 + 2 + 20 + 106);
        assert!((b.pct - (778.0 / 10_000.0)).abs() < 0.0001);

        // When paused mid-turn (pending_fallback or pending_approval), latest tool calls are active on-wire.
        sess.pending_fallback = Some(harness_store::PendingModelFallback {
            id: "pf1".into(),
            failed_model_id: "m".into(),
            error_summary: "err".into(),
            reason: "429".into(),
            candidates: Vec::new(),
            mode: AgentMode::Auto,
            agent_history_json: "[]".into(),
            step_index: 1,
        });
        let b_paused = estimate_session_context_budget(&sess, "Rule one", 80, 10_000);
        assert_eq!(b_paused.tool_tokens, 100);
        assert_eq!(b_paused.archived_tool_tokens, 0);
        assert_eq!(b_paused.total_tokens, 650 + 2 + 20 + 106 + 100);
    }

    #[test]
    fn heuristic_compaction_triggers_on_heavy_short_session_and_truncates_tools() {
        let dir = std::env::temp_dir().join(format!("cinder_compact_short_{}", Uuid::new_v4()));
        let paths = harness_store::CinderPaths {
            app_data_dir: dir.clone(),
            engines_dir: dir.join("engines"),
            state_file: dir.join("state.json"),
            default_vault_dir: dir.join("models"),
        };
        let store = CinderStore::init(paths).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sid = "s_heavy".to_string();
            let now = Utc::now();
            let mk_msg = |id: &str, role: &str, text_len: usize, tool_out_len: usize| ChatMessage {
                id: id.into(),
                role: role.into(),
                content: "w".repeat(text_len),
                thinking: None,
                model_id: Some("local::gemma4:12b".into()),
                latency_ms: Some(10),
                prompt_tokens: Some(100),
                completion_tokens: Some(50),
                tool_calls: if tool_out_len > 0 {
                    vec![ToolCallRecord {
                        id: format!("tc_{id}"),
                        name: "read_file".into(),
                        arguments_json: "{}".into(),
                        status: "completed".into(),
                        output: "t".repeat(tool_out_len),
                        diff: None,
                        file_path: None,
                        risk_tier: None,
                        subagent_summary: None,
                        subagent_model: None,
                    }]
                } else {
                    Vec::new()
                },
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: now,
            };
            store
                .update(|s| {
                    s.sessions.push(Session {
                        id: sid.clone(),
                        title: "Heavy short".into(),
                        workspace_path: String::new(),
                        mode: AgentMode::Auto,
                        messages: vec![
                            mk_msg("m1", "user", 4_500, 0),
                            mk_msg("m2", "assistant", 4_500, 4_000),
                            mk_msg("m3", "user", 500, 3_000),
                        ],
                        pending_approval: None,
                        active_plan: None,
                        pending_question: None,
                        pending_fallback: None,
                        checkpoints: Vec::new(),
                        artifacts: Vec::new(),
                        pinned: false,
                        archived: false,
                        created_at: now,
                        updated_at: now,
                    });
                })
                .await
                .unwrap();

            let updated = compact_session_context(&store, &sid).await.unwrap();
            assert_eq!(updated.messages.len(), 2);
            assert!(updated.messages[0].content.contains("Compacted Context Summary"));
            assert!(updated.messages[1].tool_calls[0].output.chars().count() < 1_400);
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn heuristic_compaction_preserves_files_errors_and_decisions() {
        let now = Utc::now();
        let older = vec![
            ChatMessage {
                id: "u1".into(),
                role: "user".into(),
                content: "Line one overview\nImportant second line detail about Cargo.toml".into(),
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
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: now,
            },
            ChatMessage {
                id: "a1".into(),
                role: "assistant".into(),
                content: "Checked build.".into(),
                thinking: None,
                model_id: Some("local::qwen3.5:9b".into()),
                latency_ms: Some(120),
                prompt_tokens: Some(10),
                completion_tokens: Some(10),
                tool_calls: vec![ToolCallRecord {
                    id: "tc1".into(),
                    name: "verify_workspace".into(),
                    arguments_json: "{}".into(),
                    status: "error".into(),
                    output: "missing semicolon in src/main.rs:42".into(),
                    diff: None,
                    file_path: Some("src/main.rs".into()),
                    risk_tier: None,
                    subagent_summary: None,
                    subagent_model: None,
                }],
                compare_partner: None,
                checkpoint_id: None,
                plan_artifact: None,
                orchestrator_phases: Vec::new(),
                attached_files: Vec::new(),
                attachments: Vec::new(),
                artifact_id: None,
                fallback_from_model_id: None,
                fallback_reason: None,
                created_at: now,
            },
        ];

        let summary = build_heuristic_compaction_summary(&older);
        assert!(summary.contains("Important second line detail about Cargo.toml"));
        assert!(summary.contains("`src/main.rs`"));
        assert!(summary.contains("`verify_workspace` error: missing semicolon in src/main.rs:42"));
    }
}


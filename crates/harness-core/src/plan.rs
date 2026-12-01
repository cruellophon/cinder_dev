use crate::{run_turn, upsert_session_artifact, HarnessContext};
use chrono::Utc;
use harness_providers::ProviderMessage;
use harness_store::{AgentMode, PlanArtifact, PlanStatus, PlanStep, Session};
use serde_json::Value;
use uuid::Uuid;

pub(crate) fn sync_session_plan_status(
    sess: &mut Session,
    status: PlanStatus,
    edited_markdown: Option<&str>,
) -> Option<String> {
    let mut updated_md = None;
    let mut target_plan_id = None;
    if let Some(plan) = sess.active_plan.as_mut() {
        plan.status = status;
        if let Some(md) = edited_markdown {
            if !md.trim().is_empty() {
                plan.markdown = md.to_string();
            }
        }
        target_plan_id = Some(plan.id.clone());
        updated_md = Some(plan.markdown.clone());
    }
    if let Some(pid) = target_plan_id.as_deref() {
        for msg in &mut sess.messages {
            if let Some(ref mut pa) = msg.plan_artifact {
                if pa.id == pid {
                    pa.status = status;
                    if let Some(md) = edited_markdown {
                        if !md.trim().is_empty() {
                            pa.markdown = md.to_string();
                        }
                    }
                }
            }
        }
    } else if let Some(msg) = sess
        .messages
        .iter_mut()
        .rev()
        .find(|m| m.plan_artifact.is_some())
    {
        if let Some(ref mut pa) = msg.plan_artifact {
            pa.status = status;
            if let Some(md) = edited_markdown {
                if !md.trim().is_empty() {
                    pa.markdown = md.to_string();
                }
            }
            updated_md = Some(pa.markdown.clone());
        }
    }
    updated_md
}

pub(crate) fn snapshot_history_for_paused_tool(
    history: &[ProviderMessage],
    paused_tool_id: &str,
) -> Vec<ProviderMessage> {
    let mut snap = history.to_vec();
    if let Some(last_assistant) = snap
        .iter_mut()
        .rev()
        .find(|m| m.role == "assistant" && !m.tool_calls.is_empty())
    {
        if let Some(pos) = last_assistant
            .tool_calls
            .iter()
            .position(|tc| tc.id == paused_tool_id)
        {
            last_assistant.tool_calls.truncate(pos + 1);
        }
    }
    snap
}

pub async fn handle_plan_review_action(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    action: &str,
    edited_markdown: Option<String>,
    feedback: Option<String>,
) -> anyhow::Result<Session> {
    ctx.store.clear_abort();
    let snapshot = ctx.store.snapshot().await;
    let active_model = snapshot.settings.active_model_id.clone();

    if matches!(action, "execute" | "approve") {
        let cleaned_edit = edited_markdown
            .as_deref()
            .map(sanitize_plan_markdown)
            .filter(|s| !s.trim().is_empty());
        let edited_ref = cleaned_edit.as_deref();
        let updated_plan = ctx
            .store
            .update(|s| {
                if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                    sess.mode = AgentMode::Agent;
                    let title = sess
                        .active_plan
                        .as_ref()
                        .map(|p| p.title.clone())
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or_else(|| "Implementation Plan".into());
                    let promised_executor = sess
                        .active_plan
                        .as_ref()
                        .and_then(|p| p.executor_model_id.clone());
                    let md = sync_session_plan_status(sess, PlanStatus::Approved, edited_ref)?;
                    return Some((title, md, promised_executor));
                }
                None
            })
            .await?;
        let Some((plan_title, plan_md, promised_executor)) = updated_plan else {
            anyhow::bail!("No active plan found to execute.");
        };
        if edited_ref.is_some() {
            let _ = upsert_session_artifact(ctx.store, session_id, &plan_title, "plan", &plan_md)
                .await;
        }

        let exec_model = promised_executor
            .filter(|m| !m.trim().is_empty())
            .unwrap_or(active_model);
        let prompt = format!(
            "The implementation plan has been reviewed and approved. Execute it step by step inside the active workspace and run `verify_workspace` at the end.\n\nApproved Plan:\n{plan_md}"
        );
        let updated = run_turn(
            ctx,
            session_id,
            &prompt,
            AgentMode::Agent,
            &exec_model,
            None,
            Vec::new(),
            Vec::new(),
        )
        .await?;

        // Mark plan as executed if no approval pause happened
        let final_sess = ctx
            .store
            .update(|s| {
                if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                    if sess.pending_approval.is_none() && sess.pending_question.is_none() {
                        sync_session_plan_status(sess, PlanStatus::Executed, None);
                    }
                    return Some(sess.clone());
                }
                None
            })
            .await?
            .unwrap_or(updated);
        return Ok(final_sess);
    }

    // Request changes
    let note = feedback
        .filter(|f| !f.trim().is_empty())
        .unwrap_or_else(|| "Please revise the plan.".into());
    let cleaned_edit = edited_markdown
        .as_deref()
        .map(sanitize_plan_markdown)
        .filter(|s| !s.trim().is_empty());
    let edited_ref = cleaned_edit.as_deref();
    let changed_plan = ctx
        .store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                let title = sess
                    .active_plan
                    .as_ref()
                    .map(|p| p.title.clone())
                    .filter(|t| !t.trim().is_empty())
                    .unwrap_or_else(|| "Implementation Plan".into());
                return sync_session_plan_status(sess, PlanStatus::ChangesRequested, edited_ref)
                    .map(|md| (title, md));
            }
            None
        })
        .await?;
    if edited_ref.is_some() {
        if let Some((plan_title, plan_md)) = changed_plan {
            let _ = upsert_session_artifact(ctx.store, session_id, &plan_title, "plan", &plan_md)
                .await;
        }
    }

    let prompt = format!(
        "Please revise the plan based on this review feedback and resubmit via `submit_plan`:\n{note}"
    );
    run_turn(
        ctx,
        session_id,
        &prompt,
        AgentMode::Plan,
        &active_model,
        None,
        Vec::new(),
        Vec::new(),
    )
    .await
}


/// Remove leaked Gemma `<|tool_call|>...<|tool_call|>` blocks and `<think>` traces from Markdown.
pub(crate) fn sanitize_plan_markdown(raw: &str) -> String {
    let (without_think, _) = harness_providers::extract_think_tags(raw);
    let mut cleaned = String::with_capacity(without_think.len());
    let mut rest = without_think.as_str();
    while let Some(start) = rest.find("<|tool_call|>") {
        cleaned.push_str(&rest[..start]);
        let after_start = &rest[start + "<|tool_call|>".len()..];
        if let Some(end) = after_start.find("<|tool_call|>") {
            rest = &after_start[end + "<|tool_call|>".len()..];
        } else {
            rest = "";
            break;
        }
    }
    cleaned.push_str(rest);
    let cleaned = cleaned.replace("<|\"|>", "\"");

    // Collapse runs of 3+ blank lines to a single blank line
    let mut out = String::with_capacity(cleaned.len());
    let mut blank_run = 0usize;
    for line in cleaned.lines() {
        let trimmed_end = line.trim_end();
        if trimmed_end.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 && !out.is_empty() {
                out.push('\n');
            }
        } else {
            blank_run = 0;
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed_end);
        }
    }
    out.trim().to_string()
}

/// Parse Gemma-style `<|tool_call|>call:submit_plan{...}<|tool_call|>` if the model emitted an inline tool call as text.
pub(crate) fn try_parse_inline_submit_plan(model_id: &str, raw: &str) -> Option<PlanArtifact> {
    let mut rest = raw;
    while let Some(tc_start) = rest.find("<|tool_call|>") {
        let after = &rest[tc_start + "<|tool_call|>".len()..];
        let end_rel = after.find("<|tool_call|>").unwrap_or(after.len());
        let block = after[..end_rel].trim();
        if let Some(args_src) = block
            .strip_prefix("call:submit_plan")
            .or_else(|| block.strip_prefix("submit_plan"))
        {
            let trimmed_args = args_src.trim();
            if let Some(open_brace) = trimmed_args.find('{') {
                let json_slice = &trimmed_args[open_brace..];
                if let Some(val) = harness_providers::parse_gemma_like_args_to_json(json_slice) {
                    return Some(build_plan_artifact(model_id, &val));
                }
            }
        }
        if end_rel == after.len() {
            break;
        }
        rest = &after[end_rel + "<|tool_call|>".len()..];
    }
    None
}

pub(crate) fn extract_plan_title_from_markdown(md: &str, default_title: &str) -> String {
    for line in md.lines() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        let stripped = t.trim_start_matches('#').trim();
        if t.starts_with('#') && !stripped.is_empty() && stripped.len() <= 96 {
            return stripped.trim_end_matches(':').trim().to_string();
        }
        if let Some(rest) = t.strip_prefix("- **Title**:").or_else(|| t.strip_prefix("**Title**:")) {
            let clean = rest.trim().trim_matches('*').trim();
            if !clean.is_empty() && clean.len() <= 96 {
                return clean.to_string();
            }
        }
    }
    default_title.to_string()
}

pub(crate) fn build_fallback_plan_from_notes(
    model_id: &str,
    default_title: &str,
    notes: &str,
    status: PlanStatus,
) -> PlanArtifact {
    let clean_md = sanitize_plan_markdown(notes);
    let title = extract_plan_title_from_markdown(&clean_md, default_title);
    let summary_text: String = clean_md
        .lines()
        .find(|l| {
            let t = l.trim();
            !t.is_empty() && !t.starts_with('#')
        })
        .unwrap_or("Execute requested task in workspace.")
        .trim()
        .chars()
        .take(180)
        .collect();
    PlanArtifact {
        id: Uuid::new_v4().to_string(),
        title,
        summary: summary_text,
        steps: vec![PlanStep {
            step_number: 1,
            description: clean_md.clone(),
            files_touched: Vec::new(),
            verification: None,
        }],
        markdown: clean_md,
        status,
        model_id: model_id.to_string(),
        executor_model_id: None,
        created_at: Utc::now(),
    }
}

pub(crate) fn build_plan_artifact(model_id: &str, args: &Value) -> PlanArtifact {
    let title_raw = args["title"]
        .as_str()
        .or_else(|| args["plan_title"].as_str())
        .unwrap_or("Implementation Plan");
    let title = sanitize_plan_markdown(title_raw);
    let title = if title.is_empty() {
        "Implementation Plan".to_string()
    } else {
        title
    };
    let summary_raw = args["summary"]
        .as_str()
        .or_else(|| args["plan_summary"].as_str())
        .unwrap_or("");
    let summary = sanitize_plan_markdown(summary_raw);
    let mut steps = Vec::new();

    let raw_steps = args["steps"]
        .as_array()
        .or_else(|| args["plan_steps"].as_array());
    if let Some(arr) = raw_steps {
        for (i, st) in arr.iter().enumerate() {
            let step_number = st["step_number"].as_u64().unwrap_or((i + 1) as u64) as usize;
            let description = sanitize_plan_markdown(
                st["description"]
                    .as_str()
                    .or_else(|| st["step"].as_str())
                    .unwrap_or(""),
            );
            let mut files_touched: Vec<String> = st["files_touched"]
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            if files_touched.is_empty() {
                if let Some(fp) = st["file_path"].as_str() {
                    if !fp.trim().is_empty() {
                        files_touched.push(fp.trim().to_string());
                    }
                }
            }
            let verification = st["verification"].as_str().map(|s| s.to_string());
            steps.push(PlanStep {
                step_number,
                description,
                files_touched,
                verification,
            });
        }
    }

    let mut md = format!("# {title}\n\n{summary}\n\n## Steps\n");
    for s in &steps {
        md.push_str(&format!("{}. {}\n", s.step_number, s.description));
        if !s.files_touched.is_empty() {
            md.push_str(&format!("   - Files: `{}`\n", s.files_touched.join("`, `")));
        }
        if let Some(ref v) = s.verification {
            md.push_str(&format!("   - Verify: `{v}`\n"));
        }
    }
    if let Some(top_files) = args["files_touched"].as_array() {
        let items: Vec<&str> = top_files.iter().filter_map(|v| v.as_str()).collect();
        if !items.is_empty() {
            md.push_str("\n## Files Touched\n");
            for f in items {
                md.push_str(&format!("- `{f}`\n"));
            }
        }
    }
    if let Some(ver) = args["verification"].as_str() {
        let clean_ver = sanitize_plan_markdown(ver);
        if !clean_ver.is_empty() {
            md.push_str(&format!("\n## Verification\n{clean_ver}\n"));
        }
    }

    PlanArtifact {
        id: Uuid::new_v4().to_string(),
        title,
        summary,
        steps,
        markdown: md.trim().to_string(),
        status: PlanStatus::AwaitingReview,
        model_id: model_id.to_string(),
        executor_model_id: None,
        created_at: Utc::now(),
    }
}


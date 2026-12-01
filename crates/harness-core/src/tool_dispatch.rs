use crate::checkpoints::record_file_backup_in_checkpoint;
use crate::subagent::{run_expert_subagent, run_research_subagent, run_vision_subagent};
use crate::{memory, recall, scan_skill_content, scheduler, skills, HarnessContext};
use harness_providers::{ProviderMessage, ToolCallRequest};
use harness_store::{
    AgentMode, MediaAttachment, OrchestratorPhaseRecord, PendingToolApproval, PendingUserQuestion,
    RiskTier, Session, ToolCallRecord,
};
use harness_tools::{
    analyze_pdf_text_structure, apply_file_change, call_mcp_tool, execute_allowed_runtime,
    execute_tool_with_policy, extract_pdf_structured, prepare_file_change,
    resolve_workspace_path, sanitize_mcp_slug, PdfStructuredSummary, ToolExecutionResult,
};
use serde_json::Value;
use std::path::Path;

pub(crate) fn build_structured_work_summary(tools: &[ToolCallRecord]) -> String {
    if tools.is_empty() {
        return String::new();
    }
    let mut edited: Vec<String> = Vec::new();
    let mut inspected: Vec<String> = Vec::new();
    let mut commands: Vec<String> = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    for tc in tools {
        let args: Value = serde_json::from_str(&tc.arguments_json).unwrap_or(Value::Null);
        let rel = tc
            .file_path
            .as_deref()
            .or_else(|| tool_arg_str(&args, &["path", "file_path", "filepath", "file"]))
            .map(str::to_string);
        match tc.name.as_str() {
            "edit_file" | "write_file" | "propose_edit" => {
                if let Some(f) = rel {
                    let item = format!("`{f}` ({})", tc.name);
                    if !edited.contains(&item) {
                        edited.push(item);
                    }
                }
            }
            "read_file" | "list_dir" | "search_files" | "extract_pdf_text"
            | "search_knowledge" | "vault_query" => {
                let target = rel
                    .or_else(|| {
                        tool_arg_str(&args, &["pattern", "query", "note", "tag", "dir", "directory"])
                            .map(str::to_string)
                    })
                    .unwrap_or_else(|| "workspace".into());
                let item = format!("`{target}` via `{}`", tc.name);
                if !inspected.contains(&item) {
                    inspected.push(item);
                }
            }
            "run_command" | "verify_workspace" => {
                let cmd = tool_arg_str(&args, &["command", "cmd"]).unwrap_or("command");
                commands.push(format!("`{cmd}` ({})", tc.status));
            }
            _ => {
                let desc = describe_tool_intent_short(&tc.name, &args);
                inspected.push(desc);
            }
        }
        if tc.status != "completed" {
            let first_err = tc.output.lines().next().unwrap_or("error").trim();
            let cut: String = first_err.chars().take(120).collect();
            errors.push(format!("`{}`: {cut}", tc.name));
        }
    }

    let mut out = String::from("### Summary of Work & Reasoning\n");
    out.push_str("- **What Was Done**:\n");
    if !edited.is_empty() {
        out.push_str(&format!("  - Modified/created: {}\n", edited.join(", ")));
    }
    if !inspected.is_empty() {
        let preview: Vec<String> = inspected.into_iter().take(6).collect();
        out.push_str(&format!("  - Inspected: {}\n", preview.join(", ")));
    }
    if !commands.is_empty() {
        out.push_str(&format!("  - Ran commands: {}\n", commands.join(", ")));
    }
    out.push_str(&format!(
        "- **Status**: Completed {} tool step(s){}.",
        tools.len(),
        if errors.is_empty() {
            " with no tool errors"
        } else {
            " with errors"
        }
    ));
    if !errors.is_empty() {
        out.push_str(&format!("\n- **Issues Encountered**: {}", errors.join("; ")));
    }
    out
}

pub(crate) fn tool_arg_str<'a>(args: &'a Value, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(s) = args.get(k).and_then(|v| v.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

pub(crate) fn short_file_basename(raw: &str) -> String {
    let norm = raw.trim().replace('\\', "/");
    norm.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(norm.as_str())
        .to_string()
}

pub(crate) fn describe_tool_intent_short(name: &str, args: &Value) -> String {
    let trunc = |s: &str, max: usize| -> String {
        let single = s.split_whitespace().collect::<Vec<_>>().join(" ");
        if single.chars().count() <= max {
            single
        } else {
            let cut: String = single.chars().take(max.saturating_sub(1)).collect();
            format!("{cut}…")
        }
    };

    match name {
        "read_file" => {
            let rel = tool_arg_str(args, &["path", "file_path", "filepath", "file"])
                .unwrap_or("file");
            let base = short_file_basename(rel);
            let start = args["start_line"].as_u64();
            let end = args["end_line"].as_u64();
            match (start, end) {
                (Some(s), Some(e)) => format!("analyze {base} #L{s}-{e}"),
                (Some(s), None) => format!("analyze {base} from L{s}"),
                _ => format!("analyze {base}"),
            }
        }
        "search_files" => {
            let pat = tool_arg_str(args, &["pattern", "query", "regex", "text"]).unwrap_or("*");
            let pat_s = trunc(pat, 36);
            if let Some(sub) = tool_arg_str(args, &["sub_path", "path", "dir", "directory"])
                .filter(|s| *s != ".")
            {
                format!("search for '{pat_s}' in {}", trunc(sub, 28))
            } else {
                format!("search for '{pat_s}'")
            }
        }
        "list_dir" => {
            let rel = tool_arg_str(args, &["path", "dir", "directory", "folder"]).unwrap_or(".");
            if rel == "." {
                "explore workspace root".into()
            } else {
                format!("explore {}", trunc(rel, 40))
            }
        }
        "edit_file" | "propose_edit" => {
            let rel = tool_arg_str(args, &["path", "file_path", "filepath"]).unwrap_or("file");
            format!("edit {}", short_file_basename(rel))
        }
        "write_file" => {
            let rel = tool_arg_str(args, &["path", "file_path", "filepath"]).unwrap_or("file");
            format!("write {}", short_file_basename(rel))
        }
        "run_command" | "verify_workspace" => {
            let cmd = tool_arg_str(args, &["command", "cmd"]).unwrap_or("command");
            format!("run `{}`", trunc(cmd, 56))
        }
        "switch_mode" => {
            let target = tool_arg_str(args, &["target_mode"]).unwrap_or("next");
            format!("switch mode to {target}")
        }
        "submit_plan" => {
            let title = tool_arg_str(args, &["title"]).unwrap_or("plan");
            format!("submit plan '{}'", trunc(title, 40))
        }
        "write_artifact" => {
            let title = tool_arg_str(args, &["title"]).unwrap_or("artifact");
            format!("write artifact '{}'", trunc(title, 40))
        }
        "delegate_vision" => "analyze image via Vision Sub-Agent".into(),
        "delegate_expert" => {
            let task = tool_arg_str(args, &["task"]).unwrap_or("complex sub-task");
            format!("consult expert model on '{}'", trunc(task, 44))
        }
        "delegate_research" => {
            let task = tool_arg_str(args, &["task"]).unwrap_or("workspace");
            format!("research '{}'", trunc(task, 48))
        }
        "search_knowledge" => {
            let q = tool_arg_str(args, &["query"]).unwrap_or("knowledge");
            format!("search knowledge for '{}'", trunc(q, 40))
        }
        "vault_query" => {
            let mode = tool_arg_str(args, &["mode"]).unwrap_or("summary");
            let target = tool_arg_str(args, &["note", "tag", "query"]).unwrap_or("vault");
            format!("query vault ({mode}: '{}')", trunc(target, 32))
        }
        "memory_manage" => {
            let action = tool_arg_str(args, &["action"]).unwrap_or("read");
            let scope = tool_arg_str(args, &["scope"]).unwrap_or("memory");
            format!("{action} persistent {scope}")
        }
        "search_past_sessions" => {
            let q = tool_arg_str(args, &["query"]).unwrap_or("history");
            format!("search past chats for '{}'", trunc(q, 36))
        }
        "manage_skill" => {
            let action = tool_arg_str(args, &["action"]).unwrap_or("update");
            let slug = tool_arg_str(args, &["slug"]).unwrap_or("skill");
            format!("{action} skill '/{slug}'")
        }
        "schedule_task" => {
            let action = tool_arg_str(args, &["action"]).unwrap_or("list");
            let title = tool_arg_str(args, &["title", "job_id"]).unwrap_or("automation");
            format!("{action} schedule '{}'", trunc(title, 32))
        }
        "extract_pdf_text" => {
            let rel = tool_arg_str(args, &["path", "file_path", "filepath"]).unwrap_or("PDF");
            format!("extract PDF {}", short_file_basename(rel))
        }
        "ask_user" => "ask user for clarification".into(),
        other => format!("run {other}"),
    }
}

pub(crate) fn format_step_thought_trace(
    step_num: usize,
    thinking: Option<&str>,
    intermediate_content: &str,
    tool_calls: &[harness_providers::ToolCallRequest],
) -> Option<String> {
    let th = thinking.unwrap_or("").trim();
    let ic = intermediate_content.trim();
    if tool_calls.is_empty() {
        if th.is_empty() {
            return None;
        }
        return if step_num > 1 {
            Some(format!("[Step {step_num} · Final response]\n{th}"))
        } else {
            Some(th.to_string())
        };
    }

    let actions: Vec<String> = tool_calls
        .iter()
        .map(|tc| describe_tool_intent_short(&tc.name, &tc.arguments))
        .collect();
    let headline = actions.join(", ");

    let body = match (th.is_empty(), ic.is_empty()) {
        (false, false) if !th.contains(ic) => format!("{th}\n{ic}"),
        (false, _) => th.to_string(),
        (true, false) => ic.to_string(),
        (true, true) => format!("Planning to {headline}."),
    };
    Some(format!("[Step {step_num} · {headline}]\n{body}"))
}

pub(crate) fn looks_like_unexecuted_tool_intent(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 1400 || trimmed.contains("```") {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "i'll start by",
        "i will start by",
        "let me search",
        "let me inspect",
        "let me check",
        "let me list",
        "let me read",
        "i'll search",
        "i'll read",
        "i'll check",
        "i'll inspect",
        "i'll run",
        "i will search",
        "i will use ",
        "ich werde zunächst",
        "ich werde zunaechst",
        "ich schaue mir",
        "lass mich",
        "ich prüfe",
        "ich pruefe",
        "ich lese",
    ];
    if PATTERNS.iter().any(|p| lower.contains(p)) {
        return true;
    }
    let tells_user_to_run = lower.contains("you can run ") || lower.contains("du kannst ");
    let mentions_verifier = [
        "raco test",
        "racket ",
        "pytest",
        "cargo check",
        "cargo test",
        "javac",
        "pdflatex",
        "typst",
    ]
    .iter()
    .any(|v| lower.contains(v));
    tells_user_to_run && mentions_verifier
}

pub(crate) fn encode_base64(input: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0];
        let b1 = if chunk.len() > 1 { chunk[1] } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] } else { 0 };
        out.push(TBL[(b0 >> 2) as usize] as char);
        out.push(TBL[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 {
            TBL[(((b1 & 0x0f) << 2) | (b2 >> 6)) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TBL[(b2 & 0x3f) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn image_mime_for_ext(ext: &str) -> Option<&'static str> {
    match ext {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        _ => None,
    }
}

pub(crate) fn strip_data_url_prefix(raw: &str) -> &str {
    match raw.split_once(";base64,") {
        Some((_, b64)) => b64,
        None => raw,
    }
}

pub(crate) fn collect_session_images(
    sess: &Session,
    workspace_root: &Path,
) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for m in sess.messages.iter().rev().take(6) {
        for att in &m.attachments {
            if att.mime_type.starts_with("image/") {
                if let Some(ref b64) = att.data_base64 {
                    let clean = strip_data_url_prefix(b64).trim();
                    if !clean.is_empty() {
                        out.push((att.name.clone(), att.mime_type.clone(), clean.to_string()));
                        if out.len() >= 4 {
                            return out;
                        }
                    }
                }
            }
        }
        for rel in &m.attached_files {
            if let Ok(abs) = resolve_workspace_path(workspace_root, rel) {
                if abs.is_file() {
                    let ext = abs
                        .extension()
                        .and_then(|e| e.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase();
                    if let Some(mime) = image_mime_for_ext(&ext) {
                        if let Ok(bytes) = std::fs::read(&abs) {
                            if bytes.len() <= 10 * 1024 * 1024 {
                                out.push((
                                    rel.clone(),
                                    mime.to_string(),
                                    encode_base64(&bytes),
                                ));
                                if out.len() >= 4 {
                                    return out;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    out
}

pub(crate) async fn handle_delegate_vision_tool(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    tc: &ToolCallRequest,
) -> (ToolCallRecord, ProviderMessage, OrchestratorPhaseRecord) {
    let prompt = tc.arguments["prompt"]
        .as_str()
        .unwrap_or("Inspect the attached image(s) and summarize all relevant text and visual details.");
    let image_paths: Vec<String> = tc.arguments["image_paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let session_images = {
        let snap = ctx.store.snapshot().await;
        snap.sessions
            .iter()
            .find(|s| s.id == session_id)
            .map(|s| collect_session_images(s, workspace_root))
            .unwrap_or_default()
    };

    let t0 = std::time::Instant::now();
    let (status, summary, used_model) = match run_vision_subagent(
        ctx,
        session_id,
        workspace_root,
        prompt,
        &image_paths,
        &session_images,
    )
    .await
    {
        Ok((s, model)) => (
            "completed".to_string(),
            s,
            (!model.trim().is_empty()).then_some(model),
        ),
        Err(e) => ("error".to_string(), format!("Vision sub-agent error: {e}"), None),
    };
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    let phase = OrchestratorPhaseRecord {
        phase: "vision-subagent".into(),
        model_id: used_model
            .clone()
            .unwrap_or_else(|| "unavailable".into()),
        summary: format!(
            "Inspected {} image(s)",
            if image_paths.is_empty() {
                session_images.len()
            } else {
                image_paths.len()
            }
        ),
        latency_ms: elapsed_ms,
        tokens: 0,
    };

    let rec = ToolCallRecord {
        id: tc.id.clone(),
        name: tc.name.clone(),
        arguments_json: tc.arguments.to_string(),
        status,
        output: summary.clone(),
        diff: None,
        file_path: image_paths.first().cloned(),
        risk_tier: Some(RiskTier::SafeReadOnly),
        subagent_summary: Some(summary.clone()),
        subagent_model: used_model,
    };

    let msg = ProviderMessage {
        role: "tool".into(),
        content: summary,
        tool_call_id: Some(tc.id.clone()),
        tool_name: Some(tc.name.clone()),
        tool_calls: Vec::new(),
        images: Vec::new(),
    };

    (rec, msg, phase)
}

pub(crate) async fn handle_delegate_research_tool(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    caller_model_id: &str,
    tc: &ToolCallRequest,
) -> (ToolCallRecord, ProviderMessage, OrchestratorPhaseRecord) {
    let task = tc.arguments["task"]
        .as_str()
        .unwrap_or("Inspect workspace and research task.");
    let focus: Vec<String> = tc.arguments["focus_paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let prefer_cloud = tc.arguments["prefer_cloud"]
        .as_bool()
        .unwrap_or_else(|| caller_model_id.starts_with("local::"));

    let t0 = std::time::Instant::now();
    let (status, summary, used_model) = match run_research_subagent(
        ctx,
        session_id,
        workspace_root,
        caller_model_id,
        task,
        &focus,
        prefer_cloud,
    )
    .await
    {
        Ok((s, model)) => (
            "completed".to_string(),
            s,
            (!model.trim().is_empty()).then_some(model),
        ),
        Err(e) => (
            "error".to_string(),
            format!("Research sub-agent error: {e}"),
            None,
        ),
    };
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    let phase = OrchestratorPhaseRecord {
        phase: "research-subagent".into(),
        model_id: used_model
            .clone()
            .unwrap_or_else(|| caller_model_id.to_string()),
        summary: task.chars().take(80).collect(),
        latency_ms: elapsed_ms,
        tokens: 0,
    };

    let rec = ToolCallRecord {
        id: tc.id.clone(),
        name: tc.name.clone(),
        arguments_json: tc.arguments.to_string(),
        status,
        output: summary.clone(),
        diff: None,
        file_path: None,
        risk_tier: Some(RiskTier::SafeReadOnly),
        subagent_summary: Some(summary.clone()),
        subagent_model: used_model,
    };

    let msg = ProviderMessage {
        role: "tool".into(),
        content: summary,
        tool_call_id: Some(tc.id.clone()),
        tool_name: Some(tc.name.clone()),
        tool_calls: Vec::new(),
        images: Vec::new(),
    };

    (rec, msg, phase)
}

pub(crate) async fn handle_delegate_expert_tool(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    workspace_root: &Path,
    caller_model_id: &str,
    tc: &ToolCallRequest,
) -> (ToolCallRecord, ProviderMessage, OrchestratorPhaseRecord) {
    let task = tc.arguments["task"]
        .as_str()
        .unwrap_or("Analyze hard sub-task or proof.");
    let extra_context = tc.arguments["context"].as_str().unwrap_or("");
    let focus: Vec<String> = tc.arguments["focus_paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let t0 = std::time::Instant::now();
    let (status, summary, used_model) = match run_expert_subagent(
        ctx,
        session_id,
        workspace_root,
        caller_model_id,
        task,
        extra_context,
        &focus,
    )
    .await
    {
        Ok((s, model)) => (
            "completed".to_string(),
            s,
            (!model.trim().is_empty()).then_some(model),
        ),
        Err(e) => (
            "error".to_string(),
            format!("Expert sub-agent error: {e}"),
            None,
        ),
    };
    let elapsed_ms = t0.elapsed().as_millis() as u64;

    let phase = OrchestratorPhaseRecord {
        phase: "expert-subagent".into(),
        model_id: used_model
            .clone()
            .unwrap_or_else(|| caller_model_id.to_string()),
        summary: task.chars().take(80).collect(),
        latency_ms: elapsed_ms,
        tokens: 0,
    };

    let rec = ToolCallRecord {
        id: tc.id.clone(),
        name: tc.name.clone(),
        arguments_json: tc.arguments.to_string(),
        status,
        output: summary.clone(),
        diff: None,
        file_path: None,
        risk_tier: Some(RiskTier::SafeReadOnly),
        subagent_summary: Some(summary.clone()),
        subagent_model: used_model,
    };

    let msg = ProviderMessage {
        role: "tool".into(),
        content: summary,
        tool_call_id: Some(tc.id.clone()),
        tool_name: Some(tc.name.clone()),
        tool_calls: Vec::new(),
        images: Vec::new(),
    };

    (rec, msg, phase)
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ExtractedAttachments {
    pub context_prefix: String,
    pub media_parts: Vec<(String, String)>,
    pub needs_multimodal_pdf: bool,
    pub uni_sheet_checklist_md: Option<String>,
}

fn parse_pdf_page_header(text: &str) -> (usize, usize) {
    let first = text.lines().next().unwrap_or("");
    if let Some(rest) = first.strip_prefix("PDF Pages extracted:") {
        let mut parts = rest.trim().split('/');
        let extracted = parts
            .next()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(1);
        let total = parts
            .next()
            .and_then(|s| s.trim().parse::<usize>().ok())
            .unwrap_or(extracted);
        return (total, extracted);
    }
    (1, 1)
}

fn push_pdf_summary_metadata(
    label: &str,
    summary: &PdfStructuredSummary,
    tasks_out: &mut Vec<String>,
    files_out: &mut Vec<String>,
) -> String {
    for t in &summary.tasks {
        if !tasks_out.iter().any(|x| x.eq_ignore_ascii_case(t)) {
            tasks_out.push(t.clone());
        }
    }
    for f in &summary.submission_files {
        if !files_out.iter().any(|x| x.eq_ignore_ascii_case(f)) {
            files_out.push(f.clone());
        }
    }
    let mut meta = Vec::new();
    meta.push(format!("pages={}/{}", summary.extracted_pages, summary.total_pages));
    if !summary.tasks.is_empty() {
        meta.push(format!("detected_tasks={}", summary.tasks.len()));
    }
    if !summary.submission_files.is_empty() {
        meta.push(format!(
            "submission_files=[{}]",
            summary.submission_files.join(", ")
        ));
    }
    if let Some(ref reason) = summary.quality_reason {
        meta.push(format!("multimodal_hint=\"{reason}\""));
    }
    format!("### PDF: {label} ({})\n```\n{}\n```", meta.join(", "), summary.text)
}

pub(crate) fn extract_attachment_context_and_media(
    workspace_root: &Path,
    attached_files: &[String],
    attachments: &[MediaAttachment],
    allow_multimodal_pdf: bool,
) -> ExtractedAttachments {
    let mut blocks = Vec::new();
    let mut media_parts = Vec::new();
    let mut all_tasks: Vec<String> = Vec::new();
    let mut all_files: Vec<String> = Vec::new();
    let mut needs_multimodal_pdf = false;

    for rel in attached_files.iter().take(6) {
        let Ok(abs) = resolve_workspace_path(workspace_root, rel) else {
            continue;
        };
        if !abs.is_file() {
            continue;
        }
        let ext = abs
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if let Some(mime) = image_mime_for_ext(&ext) {
            if let Ok(bytes) = std::fs::read(&abs) {
                if bytes.len() <= 8 * 1024 * 1024 {
                    media_parts.push((mime.to_string(), encode_base64(&bytes)));
                    blocks.push(format!("### Attached Workspace Image: {rel} ({mime})"));
                }
            }
            continue;
        }
        if ext == "pdf" {
            if let Ok(summary) = extract_pdf_structured(&abs, 12) {
                if summary.needs_multimodal {
                    needs_multimodal_pdf = true;
                    if allow_multimodal_pdf && !harness_tools::is_sensitive_secret_path(rel) {
                        if let Ok(bytes) = std::fs::read(&abs) {
                            if bytes.len() <= 12 * 1024 * 1024 {
                                media_parts.push(("application/pdf".into(), encode_base64(&bytes)));
                            }
                        }
                    }
                }
                blocks.push(push_pdf_summary_metadata(
                    rel,
                    &summary,
                    &mut all_tasks,
                    &mut all_files,
                ));
            }
            continue;
        }
        if let Ok(raw) = std::fs::read_to_string(&abs) {
            let body = raw.lines().take(200).collect::<Vec<_>>().join("\n");
            if !body.trim().is_empty() {
                blocks.push(format!("### File: {rel}\n```\n{body}\n```"));
            }
        }
    }

    for att in attachments.iter().take(6) {
        if att.mime_type.starts_with("image/") {
            if let Some(ref b64) = att.data_base64 {
                let clean = strip_data_url_prefix(b64).trim();
                if !clean.is_empty() {
                    media_parts.push((att.mime_type.clone(), clean.to_string()));
                    blocks.push(format!(
                        "### Dropped/Pasted Image: {} ({})",
                        att.name, att.mime_type
                    ));
                }
            }
        } else if att.mime_type == "application/pdf" {
            let txt = att.text_content.as_deref().unwrap_or("");
            let (total_p, ext_p) = parse_pdf_page_header(txt);
            let summary = analyze_pdf_text_structure(txt, total_p, ext_p);
            if summary.needs_multimodal {
                needs_multimodal_pdf = true;
                if allow_multimodal_pdf && !harness_tools::is_sensitive_secret_path(&att.name) {
                    if let Some(ref b64) = att.data_base64 {
                        let clean = strip_data_url_prefix(b64).trim();
                        if !clean.is_empty() {
                            media_parts.push(("application/pdf".into(), clean.to_string()));
                        }
                    }
                }
            }
            if !txt.trim().is_empty() {
                blocks.push(push_pdf_summary_metadata(
                    &att.name,
                    &summary,
                    &mut all_tasks,
                    &mut all_files,
                ));
            }
        } else if let Some(ref txt) = att.text_content {
            if !txt.trim().is_empty() {
                let snippet: String = txt.lines().take(250).collect::<Vec<_>>().join("\n");
                blocks.push(format!("### Dropped File: {}\n```\n{snippet}\n```", att.name));
            }
        }
    }

    let uni_sheet_checklist_md = if all_tasks.is_empty() && all_files.is_empty() {
        None
    } else {
        let mut md = String::from("# Exercise Sheet Checklist\n\n");
        if !all_files.is_empty() {
            md.push_str("**Required / Mentioned Files:** ");
            md.push_str(
                &all_files
                    .iter()
                    .map(|f| format!("`{f}`"))
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            md.push_str("\n\n");
        }
        for task in &all_tasks {
            md.push_str(&format!("- [ ] {task}\n"));
        }
        Some(md)
    };

    let context_prefix = if blocks.is_empty() {
        String::new()
    } else {
        format!(
            "<attached_workspace_context>\n{}\n</attached_workspace_context>\n\n",
            blocks.join("\n\n")
        )
    };
    ExtractedAttachments {
        context_prefix,
        media_parts,
        needs_multimodal_pdf,
        uni_sheet_checklist_md,
    }
}


#[allow(clippy::too_many_arguments)]
pub(crate) fn build_pending_tool_approval(
    workspace_root: &Path,
    tc_id: &str,
    tool_name: &str,
    args: &Value,
    risk_tier: RiskTier,
    risk_reason: &str,
    model_id: &str,
    agent_history_json: String,
    step_index: usize,
) -> PendingToolApproval {
    let (diff_preview, target_path, reason_extra) = if tool_name == "write_file" || tool_name == "edit_file" {
        match prepare_file_change(workspace_root, tool_name, args) {
            Ok(ch) => (Some(ch.diff), Some(ch.rel_path), String::new()),
            Err(_) => (None, args["path"].as_str().map(|s| s.to_string()), String::new()),
        }
    } else if tool_name == "manage_skill" {
        let action = args["action"].as_str().unwrap_or("create");
        let slug = args["slug"].as_str().unwrap_or("skill");
        let scope = args["scope"].as_str().unwrap_or("workspace");
        let tmpl = args["prompt_template"].as_str().unwrap_or("");
        let name = args["name"].as_str().unwrap_or(slug);
        let desc = args["description"].as_str().unwrap_or("");
        let report = scan_skill_content(tmpl);
        let mut prev = format!("Action: {action} ({scope})\nSlug: /{slug}\nName: {name}\nDescription: {desc}\n\n{tmpl}");
        if !report.warnings.is_empty() {
            prev.push_str(&format!("\n\n[Advisory Security Warnings]\n- {}", report.warnings.join("\n- ")));
        }
        let extra = if report.warnings.is_empty() {
            " · Security scan: clean".to_string()
        } else {
            format!(" · {} advisory warning(s)", report.warnings.len())
        };
        (Some(prev), Some(format!("skill:{scope}:{slug}")), extra)
    } else if tool_name == "schedule_task" {
        let action = args["action"].as_str().unwrap_or("create");
        let title = args["title"].as_str().unwrap_or("");
        let cron = args["cron_expr"].as_str().unwrap_or("");
        let mode = args["mode"].as_str().unwrap_or("agent_readonly");
        let delivery = args["delivery"].as_str().unwrap_or("inbox_only");
        let payload = args["prompt_or_command"].as_str().unwrap_or("");
        let job_id = args["job_id"].as_str().unwrap_or("");
        let prev = format!(
            "Action: {action}\nTitle: {title}\nCron: {cron}\nMode: {mode}\nDelivery: {delivery}\nJob ID: {job_id}\n\n{payload}"
        );
        (Some(prev), None, String::new())
    } else {
        let p = args["path"]
            .as_str()
            .or_else(|| args["file_path"].as_str())
            .or_else(|| args["sub_path"].as_str())
            .map(|s| s.to_string());
        (None, p, String::new())
    };
    PendingToolApproval {
        id: tc_id.to_string(),
        tool_name: tool_name.to_string(),
        arguments_json: args.to_string(),
        reason: format!("{risk_reason}{reason_extra}: approve `{tool_name}`?"),
        diff_preview,
        target_path,
        model_id: model_id.to_string(),
        agent_history_json,
        step_index,
        risk_tier,
    }
}

pub(crate) fn build_pending_user_question(
    tc_id: &str,
    args: &Value,
    model_id: &str,
    agent_history_json: String,
    step_index: usize,
) -> PendingUserQuestion {
    let question = args["question"]
        .as_str()
        .unwrap_or("Please clarify how you want to proceed:")
        .to_string();
    let options: Vec<String> = args["options"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let allow_multiple = args["allow_multiple"].as_bool().unwrap_or(false);

    PendingUserQuestion {
        id: tc_id.to_string(),
        question,
        options,
        allow_multiple,
        model_id: model_id.to_string(),
        agent_history_json,
        step_index,
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) async fn execute_tool_with_checkpoint(
    ctx: &HarnessContext<'_>,
    session_id: &str,
    checkpoint_id: &str,
    checkpoint_title: &str,
    args: &Value,
    workspace_root: &Path,
    brave_key: &str,
    tool_name: &str,
    is_cloud_model: bool,
) -> ToolExecutionResult {
    if tool_name == "write_file" || tool_name == "edit_file" {
        match prepare_file_change(workspace_root, tool_name, args) {
            Ok(change) => {
                let _ = record_file_backup_in_checkpoint(
                    ctx.store,
                    session_id,
                    checkpoint_id,
                    checkpoint_title,
                    &change.rel_path,
                    change.existed_before,
                    change.previous_content.clone(),
                    Some(change.new_content.clone()),
                    change.diff.clone(),
                )
                .await;
                return match apply_file_change(&change) {
                    Ok(res) => res,
                    Err(e) => ToolExecutionResult {
                        output: format!("Tool error ({tool_name}): {e}"),
                        diff: None,
                        file_path: Some(change.rel_path),
                        is_error: true,
                    },
                };
            }
            Err(e) => {
                return ToolExecutionResult {
                    output: format!("Tool error ({tool_name}): {e}"),
                    diff: None,
                    file_path: None,
                    is_error: true,
                };
            }
        }
    }

    if let Some(rest) = tool_name.strip_prefix("mcp__") {
        if let Some((srv_slug, raw_tool)) = rest.split_once("__") {
            let snap = ctx.store.snapshot().await;
            if let Some(entry) = snap
                .mcp_servers
                .iter()
                .find(|s| s.enabled && sanitize_mcp_slug(&s.name) == srv_slug)
            {
                return call_mcp_tool(ctx.gate, entry, raw_tool, args.clone()).await;
            }
            return ToolExecutionResult {
                output: format!(
                    "MCP server matching '{srv_slug}' is not enabled or no longer registered."
                ),
                diff: None,
                file_path: None,
                is_error: true,
            };
        }
    }

    if tool_name == "run_command" || tool_name == "verify_workspace" {
        let effective_args = if tool_name == "verify_workspace" {
            match harness_tools::resolve_verify_workspace_args(workspace_root, args) {
                Ok(resolved) => resolved,
                Err(e) => {
                    return ToolExecutionResult {
                        output: format!("Tool error ({tool_name}): {e}"),
                        diff: None,
                        file_path: None,
                        is_error: true,
                    };
                }
            }
        } else {
            args.clone()
        };
        let raw_cmd = effective_args["command"]
            .as_str()
            .or_else(|| effective_args["cmd"].as_str())
            .unwrap_or(tool_name)
            .trim();
        let cmd_label = if raw_cmd.chars().count() > 72 {
            let cut: String = raw_cmd.chars().take(71).collect();
            format!("{cut}…")
        } else {
            raw_cmd.to_string()
        };
        ctx.store
            .set_live_tool_output(&cmd_label, "Starting command...")
            .await;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let store_ref = ctx.store;
        let label_ref = cmd_label.as_str();
        let (res, _) = tokio::join!(
            harness_tools::run_shell_command_streaming(workspace_root, &effective_args, Some(tx)),
            async {
                while let Some(tail) = rx.recv().await {
                    store_ref.set_live_tool_output(label_ref, &tail).await;
                }
            }
        );
        ctx.store.clear_live_tool_output().await;
        return match res {
            Ok(ok) => ok,
            Err(e) => ToolExecutionResult {
                output: format!("Tool error ({tool_name}): {e}"),
                diff: None,
                file_path: None,
                is_error: true,
            },
        };
    }

    if tool_name == "run_local_software" {
        let allowed = ctx.store.snapshot().await.settings.allowed_runtimes;
        return match execute_allowed_runtime(workspace_root, &allowed, args).await {
            Ok(ok) => ok,
            Err(e) => ToolExecutionResult {
                output: format!("Tool error ({tool_name}): {e}"),
                diff: None,
                file_path: None,
                is_error: true,
            },
        };
    }

    if tool_name == "memory_manage" {
        let require_approval = ctx.store.snapshot().await.settings.memory_require_approval;
        return match memory::apply_memory_tool_with_policy(
            ctx.store.paths(),
            workspace_root,
            args,
            require_approval,
        ) {
            Ok((output, rev_tag)) => ToolExecutionResult {
                output,
                diff: None,
                file_path: rev_tag,
                is_error: false,
            },
            Err(e) => ToolExecutionResult {
                output: format!("Tool error (memory_manage): {e}"),
                diff: None,
                file_path: None,
                is_error: true,
            },
        };
    }

    if tool_name == "search_past_sessions" {
        let query = args["query"].as_str().unwrap_or("").trim();
        if query.is_empty() {
            return ToolExecutionResult {
                output: "Missing 'query' for search_past_sessions.".into(),
                diff: None,
                file_path: None,
                is_error: true,
            };
        }
        let ws_only = args["workspace_only"].as_bool().unwrap_or(false);
        let limit = args["limit"].as_u64().unwrap_or(5).clamp(1, 15) as usize;
        let snap = ctx.store.snapshot().await;
        let ws_filter = if ws_only && !workspace_root.as_os_str().is_empty() {
            Some(workspace_root.to_string_lossy().to_string())
        } else {
            None
        };
        let hits = recall::search_sessions_bm25(
            &snap.sessions,
            query,
            Some(session_id),
            ws_filter.as_deref(),
            limit,
        );
        let recall_meta: Vec<serde_json::Value> = hits
            .iter()
            .take(5)
            .map(|h| {
                serde_json::json!({
                    "session_id": h.session_id,
                    "title": h.title,
                })
            })
            .collect();
        let recall_tag = (!recall_meta.is_empty())
            .then(|| format!("recall_sessions:{}", serde_json::json!(recall_meta)));
        return ToolExecutionResult {
            output: recall::format_session_recall_tool_output(&hits, query),
            diff: None,
            file_path: recall_tag,
            is_error: false,
        };
    }

    if tool_name == "manage_skill" {
        let action = args["action"].as_str().unwrap_or("create").trim().to_ascii_lowercase();
        let scope = args["scope"].as_str().unwrap_or("workspace");
        let slug = args["slug"].as_str().unwrap_or("");
        let global_dir = ctx.store.paths().skills_dir();
        let ledger = ctx.store.paths().skill_ledger_file();
        if action == "delete" {
            return match skills::delete_custom_skill_with_ledger(
                workspace_root,
                Some(&global_dir),
                &ledger,
                slug,
                scope,
                "agent",
            ) {
                Ok(output) => ToolExecutionResult {
                    output,
                    diff: None,
                    file_path: None,
                    is_error: false,
                },
                Err(e) => ToolExecutionResult {
                    output: format!("Tool error (manage_skill): {e}"),
                    diff: None,
                    file_path: None,
                    is_error: true,
                },
            };
        }
        let name = args["name"].as_str().unwrap_or(slug).to_string();
        let description = args["description"]
            .as_str()
            .unwrap_or("Agent-created reusable skill")
            .to_string();
        let prompt_template = args["prompt_template"].as_str().unwrap_or("").trim().to_string();
        if prompt_template.is_empty() {
            return ToolExecutionResult {
                output: "Tool error (manage_skill): prompt_template cannot be empty for create/update.".into(),
                diff: None,
                file_path: None,
                is_error: true,
            };
        }
        let recommended_mode = match args["recommended_mode"]
            .as_str()
            .unwrap_or("plan")
            .to_ascii_lowercase()
            .as_str()
        {
            "auto" => AgentMode::Auto,
            "chat" => AgentMode::Chat,
            "agent" => AgentMode::Agent,
            "orchestrator" => AgentMode::Orchestrator,
            _ => AgentMode::Plan,
        };
        let sk = harness_store::SkillDefinition {
            slug: slug.to_string(),
            name,
            description,
            prompt_template,
            recommended_mode,
            is_builtin: false,
        };
        return match skills::save_custom_skill_with_ledger(
            workspace_root,
            Some(&global_dir),
            &ledger,
            &sk,
            scope,
            "agent",
        ) {
            Ok(rev) => {
                let mut out = format!(
                    "Saved skill '/{}' v{} ({}, sha256: {}).",
                    rev.slug,
                    rev.version,
                    rev.scope,
                    &rev.sha256[..rev.sha256.len().min(12)]
                );
                if !rev.advisory_warnings.is_empty() {
                    out.push_str(&format!(
                        " Advisory warnings: {}",
                        rev.advisory_warnings.join("; ")
                    ));
                }
                ToolExecutionResult {
                    output: out,
                    diff: None,
                    file_path: None,
                    is_error: false,
                }
            }
            Err(e) => ToolExecutionResult {
                output: format!("Tool error (manage_skill): {e}"),
                diff: None,
                file_path: None,
                is_error: true,
            },
        };
    }

    if tool_name == "schedule_task" {
        return match scheduler::apply_schedule_task_tool(ctx.store.paths(), workspace_root, args) {
            Ok(output) => ToolExecutionResult {
                output,
                diff: None,
                file_path: None,
                is_error: false,
            },
            Err(e) => ToolExecutionResult {
                output: format!("Tool error (schedule_task): {e}"),
                diff: None,
                file_path: None,
                is_error: true,
            },
        };
    }

    execute_tool_with_policy(
        workspace_root,
        ctx.gate,
        brave_key,
        tool_name,
        args,
        is_cloud_model,
    )
    .await
}


use super::draw_working_dots;
use crate::markdown::{render_diff, render_resizable_text_box};
use crate::theme::{
    badge, copy_to_clipboard, ghost_button, request_smooth_anim_repaint, CinderPalette,
};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};

pub(crate) fn fmt_compact_latency(ms: u64) -> String {
    if ms < 1000 {
        format!("{ms}ms")
    } else if ms < 60_000 {
        format!("{:.1}s", ms as f64 / 1000.0)
    } else {
        let total_secs = ms / 1000;
        let mins = total_secs / 60;
        let rem = total_secs % 60;
        if rem == 0 {
            format!("{mins}m")
        } else {
            format!("{mins}m {rem}s")
        }
    }
}

pub(crate) fn fmt_thousands(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (idx, &b) in bytes.iter().enumerate() {
        if idx > 0 && (bytes.len() - idx).is_multiple_of(3) {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

pub(crate) fn fmt_worked_header(
    latency_ms: Option<u64>,
    is_live: bool,
    step: usize,
    _max_steps: usize,
    tools: &[harness_store::ToolCallRecord],
) -> String {
    if is_live {
        return if step > 0 {
            format!("Working · Turn {step}")
        } else {
            "Working...".into()
        };
    }
    let ms = latency_ms.unwrap_or(0);
    let duration = if ms == 0 {
        String::new()
    } else {
        fmt_compact_latency(ms)
    };
    let err_count = tools.iter().filter(|t| t.status != "completed").count();
    let tool_summary = if tools.is_empty() {
        String::new()
    } else {
        let all_reads = tools.iter().all(|t| {
            matches!(
                t.name.as_str(),
                "read_file"
                    | "list_dir"
                    | "search_files"
                    | "extract_pdf_text"
                    | "search_knowledge"
                    | "vault_query"
            )
        });
        if all_reads {
            if tools.len() == 1 {
                "1 workspace read".to_string()
            } else {
                format!("{} workspace reads", tools.len())
            }
        } else {
            summarize_tool_activity_group(tools)
        }
    };

    if err_count > 0 {
        let mut parts = vec![format!("Completed with {err_count} error(s)")];
        if !duration.is_empty() {
            parts.push(duration);
        }
        if !tool_summary.is_empty() {
            parts.push(tool_summary);
        }
        return parts.join(" · ");
    }

    if !duration.is_empty() && !tool_summary.is_empty() {
        format!("Thought for {duration} · {tool_summary}")
    } else if !duration.is_empty() {
        format!("Thought for {duration}")
    } else if !tool_summary.is_empty() {
        tool_summary
    } else {
        "Thought trace".into()
    }
}

pub(crate) fn summarize_tool_activity_group(tools: &[harness_store::ToolCallRecord]) -> String {
    let mut cats: Vec<&'static str> = Vec::new();
    for tc in tools {
        let cat = match tc.name.as_str() {
            "read_file" | "list_dir" | "search_files" | "extract_pdf_text"
            | "search_knowledge" => "explored files",
            "run_command" | "verify_workspace" => "ran commands",
            "edit_file" | "write_file" | "propose_edit" => "edited files",
            "delegate_vision" | "delegate_research" => "delegated sub-agents",
            "delegate_expert" => "consulted expert model",
            "submit_plan" | "write_artifact" | "switch_mode" | "ask_user" => "planned steps",
            n if n.starts_with("mcp__") => "ran MCP tools",
            _ => "ran tools",
        };
        if !cats.contains(&cat) {
            cats.push(cat);
        }
    }
    if cats.is_empty() {
        return "Activity trace".into();
    }
    let joined = cats.join(", ");
    let mut chars = joined.chars();
    match chars.next() {
        None => "Activity trace".into(),
        Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
    }
}

fn derive_thought_headline(text: &str) -> String {
    let first_line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("Thinking");
    let sentence = first_line
        .split_terminator(&['.', '!', '?'][..])
        .next()
        .unwrap_or(first_line)
        .trim();
    let candidate = if sentence.is_empty() {
        first_line
    } else {
        sentence
    };
    if candidate.chars().count() <= 72 {
        candidate.to_string()
    } else {
        let cut: String = candidate.chars().take(71).collect();
        format!("{cut}…")
    }
}

pub(crate) fn parse_thought_trace_steps(raw: &str) -> Vec<(String, String)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if !trimmed.contains("[Step ") {
        return vec![(derive_thought_headline(trimmed), trimmed.to_string())];
    }

    let mut steps: Vec<(String, String)> = Vec::new();
    let mut cur_head: Option<String> = None;
    let mut cur_lines: Vec<String> = Vec::new();

    for line in trimmed.lines() {
        let lt = line.trim();
        if lt.starts_with("[Step ") && lt.ends_with(']') && lt.len() > 2 {
            let body = cur_lines.join("\n").trim().to_string();
            if let Some(head) = cur_head.take() {
                steps.push((head, body));
            } else if !body.is_empty() {
                steps.push((derive_thought_headline(&body), body));
            }
            cur_head = Some(lt[1..lt.len() - 1].to_string());
            cur_lines.clear();
        } else {
            cur_lines.push(line.to_string());
        }
    }

    let tail_body = cur_lines.join("\n").trim().to_string();
    if let Some(head) = cur_head {
        steps.push((head, tail_body));
    } else if !tail_body.is_empty() {
        steps.push((derive_thought_headline(&tail_body), tail_body));
    }
    steps
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FormattedToolStep {
    pub verb: &'static str,
    pub badge_label: Option<&'static str>,
    pub badge_color: Color32,
    pub subject: String,
    pub suffix: String,
    pub rel_path_to_open: Option<String>,
    pub is_error: bool,
}

fn json_arg_str<'a>(val: &'a serde_json::Value, keys: &[&str]) -> Option<&'a str> {
    for &k in keys {
        if let Some(s) = val.get(k).and_then(|v| v.as_str()) {
            let t = s.trim();
            if !t.is_empty() {
                return Some(t);
            }
        }
    }
    None
}

fn path_basename(rel: &str) -> String {
    let norm = rel.trim().replace('\\', "/");
    norm.rsplit('/')
        .find(|s| !s.is_empty())
        .unwrap_or(norm.as_str())
        .to_string()
}

fn file_lang_badge(rel: &str, p: &CinderPalette) -> (&'static str, Color32) {
    let ext = rel
        .rsplit('.')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "rs" => ("R", p.accent_hot),
        "py" => ("Py", p.accent),
        "ts" | "tsx" => ("TS", p.accent),
        "js" | "jsx" => ("JS", p.amber),
        "md" | "markdown" => ("MD", p.green),
        "toml" | "json" | "yaml" | "yml" => ("{}", p.purple),
        "pdf" => ("PDF", p.red),
        "sh" | "ps1" | "bat" => ("SH", p.green),
        "html" | "css" | "svg" => ("UI", p.accent),
        _ => ("F", p.muted),
    }
}

fn infer_read_line_range(args: &serde_json::Value, output: &str) -> String {
    match (args["start_line"].as_u64(), args["end_line"].as_u64()) {
        (Some(s), Some(e)) => return format!("#L{s}-{e}"),
        (Some(s), None) => {
            if let Some(last) = infer_last_numbered_line(output) {
                return format!("#L{s}-{last}");
            }
            return format!("#L{s}+");
        }
        _ => {}
    }
    let mut first: Option<u64> = None;
    let mut last: Option<u64> = None;
    for line in output.lines() {
        if let Some((lhs, _)) = line.split_once(": ") {
            if let Ok(n) = lhs.trim().parse::<u64>() {
                if first.is_none() {
                    first = Some(n);
                }
                last = Some(n);
            }
        }
    }
    match (first, last) {
        (Some(a), Some(b)) if b >= a => format!("#L{a}-{b}"),
        _ => String::new(),
    }
}

fn infer_last_numbered_line(output: &str) -> Option<u64> {
    let mut last = None;
    for line in output.lines() {
        if let Some((lhs, _)) = line.split_once(": ") {
            if let Ok(n) = lhs.trim().parse::<u64>() {
                last = Some(n);
            }
        }
    }
    last
}

fn count_diff_stats(diff: Option<&str>) -> String {
    let Some(d) = diff else {
        return String::new();
    };
    let mut added = 0usize;
    let mut removed = 0usize;
    for line in d.lines() {
        if line.starts_with('+') && !line.starts_with("+++") {
            added += 1;
        } else if line.starts_with('-') && !line.starts_with("---") {
            removed += 1;
        }
    }
    if added == 0 && removed == 0 {
        String::new()
    } else {
        format!("+{added} -{removed}")
    }
}

fn extract_subagent_model(tc: &harness_store::ToolCallRecord) -> Option<&str> {
    if let Some(m) = tc
        .subagent_model
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        return Some(m);
    }
    let first_line = tc.output.lines().next()?.trim();
    for prefix in ["[Vision Sub-Agent · ", "[Research Sub-Agent · "] {
        if let Some(rest) = first_line.strip_prefix(prefix) {
            let model_part = rest
                .split(" · ")
                .next()
                .unwrap_or(rest)
                .trim_end_matches(']')
                .trim();
            if !model_part.is_empty() {
                return Some(model_part);
            }
        }
    }
    None
}

pub(crate) fn format_antigravity_tool_step(
    tc: &harness_store::ToolCallRecord,
    p: &CinderPalette,
) -> FormattedToolStep {
    let args: serde_json::Value =
        serde_json::from_str(&tc.arguments_json).unwrap_or(serde_json::Value::Null);
    let is_error = tc.status != "completed";

    match tc.name.as_str() {
        "read_file" => {
            let rel = tc
                .file_path
                .as_deref()
                .or_else(|| json_arg_str(&args, &["path", "file_path", "filepath", "file"]))
                .unwrap_or("file");
            let (bl, bc) = file_lang_badge(rel, p);
            FormattedToolStep {
                verb: "Analyzed",
                badge_label: Some(bl),
                badge_color: bc,
                subject: path_basename(rel),
                suffix: infer_read_line_range(&args, &tc.output),
                rel_path_to_open: Some(rel.to_string()),
                is_error,
            }
        }
        "extract_pdf_text" => {
            let actual_rel = tc
                .file_path
                .as_deref()
                .or_else(|| json_arg_str(&args, &["path", "file_path", "filepath"]))
                .filter(|s| !s.trim().is_empty());
            let rel = actual_rel.unwrap_or("document.pdf");
            FormattedToolStep {
                verb: if is_error { "Failed PDF" } else { "Analyzed" },
                badge_label: Some("PDF"),
                badge_color: p.red,
                subject: path_basename(rel),
                suffix: String::new(),
                rel_path_to_open: actual_rel.map(str::to_string),
                is_error,
            }
        }
        "edit_file" | "write_file" | "propose_edit" => {
            let actual_rel = tc
                .file_path
                .as_deref()
                .or_else(|| json_arg_str(&args, &["path", "file_path", "filepath"]))
                .filter(|s| !s.trim().is_empty());
            let rel = actual_rel.unwrap_or("file");
            let (bl, bc) = file_lang_badge(rel, p);
            let verb = if is_error {
                match tc.name.as_str() {
                    "write_file" => "Failed write",
                    "propose_edit" => "Failed proposal",
                    _ => "Failed edit",
                }
            } else {
                match tc.name.as_str() {
                    "write_file" => "Wrote",
                    "propose_edit" => "Proposed edit",
                    _ => "Edited",
                }
            };
            FormattedToolStep {
                verb,
                badge_label: Some(bl),
                badge_color: bc,
                subject: path_basename(rel),
                suffix: count_diff_stats(tc.diff.as_deref()),
                rel_path_to_open: actual_rel.map(str::to_string),
                is_error,
            }
        }
        "search_files" | "search_knowledge" => {
            let pat = json_arg_str(&args, &["pattern", "query", "regex", "text"])
                .unwrap_or("query");
            let sub = json_arg_str(&args, &["sub_path", "path", "dir", "directory"])
                .filter(|s| *s != ".");
            let count = tc
                .output
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.starts_with("... ") && !l.starts_with("No "))
                .count();
            let mut suffix = String::new();
            if let Some(s) = sub {
                suffix.push_str(&format!("in {s}"));
            }
            if !is_error && count > 0 {
                if !suffix.is_empty() {
                    suffix.push(' ');
                }
                suffix.push_str(&format!("· {count} matches"));
            }
            FormattedToolStep {
                verb: "Searched",
                badge_label: None,
                badge_color: Color32::TRANSPARENT,
                subject: format!("\"{pat}\""),
                suffix,
                rel_path_to_open: None,
                is_error,
            }
        }
        "list_dir" => {
            let rel = json_arg_str(&args, &["path", "dir", "directory", "folder"]).unwrap_or(".");
            let count = tc
                .output
                .lines()
                .filter(|l| !l.trim().is_empty() && !l.starts_with('(') && !l.starts_with("..."))
                .count();
            FormattedToolStep {
                verb: "Explored",
                badge_label: None,
                badge_color: Color32::TRANSPARENT,
                subject: if rel == "." {
                    "workspace root".into()
                } else {
                    rel.to_string()
                },
                suffix: if !is_error && count > 0 {
                    format!("· {count} entries")
                } else {
                    String::new()
                },
                rel_path_to_open: None,
                is_error,
            }
        }
        "run_command" | "verify_workspace" => {
            let raw_cmd = json_arg_str(&args, &["command", "cmd"]).unwrap_or("command");
            let single = raw_cmd.split_whitespace().collect::<Vec<_>>().join(" ");
            let cmd = if single.chars().count() <= 54 {
                single
            } else {
                let cut: String = single.chars().take(53).collect();
                format!("{cut}…")
            };
            let exit_suffix = tc
                .output
                .lines()
                .find_map(|l| {
                    l.trim()
                        .strip_prefix("Exit code:")
                        .and_then(|rest| rest.trim().parse::<i32>().ok())
                })
                .map(|code| format!("· Exited with code {code}"))
                .unwrap_or_else(|| {
                    if is_error {
                        "· Failed".into()
                    } else {
                        "· Exited with code 0".into()
                    }
                });
            FormattedToolStep {
                verb: "Ran",
                badge_label: None,
                badge_color: Color32::TRANSPARENT,
                subject: cmd,
                suffix: exit_suffix,
                rel_path_to_open: None,
                is_error,
            }
        }
        "delegate_vision" => {
            let q = json_arg_str(&args, &["prompt"]).unwrap_or("Inspect visual attachment");
            let short_q = if q.chars().count() <= 56 {
                q.to_string()
            } else {
                let cut: String = q.chars().take(55).collect();
                format!("{cut}…")
            };
            let subj = match extract_subagent_model(tc) {
                Some(m) => format!("Vision Sub-Agent → {m}"),
                None => "Vision Sub-Agent".into(),
            };
            FormattedToolStep {
                verb: "Delegated",
                badge_label: Some("VS"),
                badge_color: p.accent,
                subject: subj,
                suffix: format!("· {short_q}"),
                rel_path_to_open: None,
                is_error,
            }
        }
        "delegate_research" => {
            let t = json_arg_str(&args, &["task"]).unwrap_or("Inspect files");
            let short_t = if t.chars().count() <= 56 {
                t.to_string()
            } else {
                let cut: String = t.chars().take(55).collect();
                format!("{cut}…")
            };
            let subj = match extract_subagent_model(tc) {
                Some(m) => format!("Research Sub-Agent → {m}"),
                None => "Research Sub-Agent".into(),
            };
            FormattedToolStep {
                verb: "Delegated",
                badge_label: Some("RS"),
                badge_color: p.purple,
                subject: subj,
                suffix: format!("· {short_t}"),
                rel_path_to_open: None,
                is_error,
            }
        }
        "web_search" => {
            let q = json_arg_str(&args, &["query"]).unwrap_or("query");
            FormattedToolStep {
                verb: if is_error {
                    "Web search failed"
                } else {
                    "Searched web"
                },
                badge_label: Some("WEB"),
                badge_color: p.accent,
                subject: format!("\"{q}\""),
                suffix: String::new(),
                rel_path_to_open: None,
                is_error,
            }
        }
        "fetch_url" => {
            let url = json_arg_str(&args, &["url", "query", "href"]).unwrap_or("URL");
            FormattedToolStep {
                verb: if is_error {
                    "Fetch failed"
                } else {
                    "Fetched URL"
                },
                badge_label: Some("WEB"),
                badge_color: p.accent,
                subject: url.to_string(),
                suffix: String::new(),
                rel_path_to_open: None,
                is_error,
            }
        }
        "switch_mode" => {
            let target = json_arg_str(&args, &["target_mode"]).unwrap_or("next");
            let reason = json_arg_str(&args, &["reason"]).unwrap_or("");
            FormattedToolStep {
                verb: if is_error {
                    "Blocked mode switch"
                } else {
                    "Switched mode"
                },
                badge_label: None,
                badge_color: Color32::TRANSPARENT,
                subject: target.to_string(),
                suffix: if reason.is_empty() {
                    String::new()
                } else {
                    format!("· {reason}")
                },
                rel_path_to_open: None,
                is_error,
            }
        }
        "submit_plan" | "write_artifact" => {
            let title = json_arg_str(&args, &["title"]).unwrap_or("artifact");
            FormattedToolStep {
                verb: if tc.name == "submit_plan" {
                    "Planned"
                } else {
                    "Wrote artifact"
                },
                badge_label: None,
                badge_color: Color32::TRANSPARENT,
                subject: title.to_string(),
                suffix: String::new(),
                rel_path_to_open: None,
                is_error,
            }
        }
        "user_steer" => {
            let preview: String = tc.output.chars().take(60).collect();
            FormattedToolStep {
                verb: "Steered",
                badge_label: Some("USER"),
                badge_color: p.amber,
                subject: "Applied steering note".into(),
                suffix: if preview.is_empty() {
                    String::new()
                } else {
                    format!("· {preview}")
                },
                rel_path_to_open: None,
                is_error,
            }
        }
        "auto_compact" => {
            let preview: String = tc.output.chars().take(72).collect();
            FormattedToolStep {
                verb: "Compacted",
                badge_label: Some("CTX"),
                badge_color: p.accent,
                subject: "Auto-compacted context".into(),
                suffix: if preview.is_empty() {
                    String::new()
                } else {
                    format!("· {preview}")
                },
                rel_path_to_open: None,
                is_error,
            }
        }
        "schema_repair" => FormattedToolStep {
            verb: "Repaired",
            badge_label: Some("JSON"),
            badge_color: p.amber,
            subject: "Schema-guided retry".into(),
            suffix: String::new(),
            rel_path_to_open: None,
            is_error,
        },
        _ => FormattedToolStep {
            verb: if is_error { "Failed" } else { "Ran" },
            badge_label: None,
            badge_color: Color32::TRANSPARENT,
            subject: tc.name.clone(),
            suffix: format!("· {}", tc.status),
            rel_path_to_open: tc.file_path.clone(),
            is_error,
        },
    }
}

pub(crate) fn window_trace_slice(
    total: usize,
    keep_recent: usize,
    expanded: bool,
) -> (usize, usize) {
    if expanded || total <= keep_recent + 1 {
        (0, 0)
    } else {
        let start = total.saturating_sub(keep_recent);
        (start, start)
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn render_activity_and_thought_trace(
    ui: &mut egui::Ui,
    p: &CinderPalette,
    scope_id: &str,
    latency_ms: Option<u64>,
    is_live: bool,
    step: usize,
    max_steps: usize,
    thinking_raw: &str,
    tools: &[harness_store::ToolCallRecord],
) -> Option<String> {
    let mut file_to_open: Option<String> = None;
    let worked_title = fmt_worked_header(latency_ms, is_live, step, max_steps, tools);
    let err_count = tools.iter().filter(|t| t.status != "completed").count();
    let header_col = if err_count > 0 { p.amber } else { p.muted };
    let thought_steps = parse_thought_trace_steps(thinking_raw);
    let root_id = ui.make_persistent_id(("trace_root", scope_id));
    let mut trace_state =
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), root_id, is_live);

    Frame::new()
        .fill(Color32::TRANSPARENT)
        .stroke(Stroke::NONE)
        .inner_margin(Margin {
            left: 0,
            right: 0,
            top: 2,
            bottom: 4,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let is_open = trace_state.is_open();
            let header_resp = Frame::new()
                .fill(p.bg_elev)
                .stroke(Stroke::NONE)
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::symmetric(10, 4))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let chevron = if is_open { "⌄" } else { "›" };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(chevron).small().color(header_col),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend)
                            .selectable(false),
                        );
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(&worked_title).small().color(header_col),
                            )
                            .wrap_mode(egui::TextWrapMode::Extend)
                            .selectable(false),
                        );
                        if is_live {
                            draw_working_dots(ui, p);
                            request_smooth_anim_repaint(ui.ctx());
                        }
                    });
                })
                .response
                .interact(egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if header_resp.clicked() {
                trace_state.toggle(ui);
            }

            trace_state.show_body_unindented(ui, |ui| {
                Frame::new()
                    .fill(Color32::TRANSPARENT)
                    .stroke(Stroke::NONE)
                    .inner_margin(Margin {
                        left: 10,
                        right: 0,
                        top: 2,
                        bottom: 2,
                    })
                    .show(ui, |ui| {
                        // 1. Per-step planning Thought Traces (windowed cleanly when long)
                        if !thought_steps.is_empty() {
                            ui.add_space(2.0);
                            let th_exp_id =
                                ui.make_persistent_id(("trace_thoughts_expanded", scope_id));
                            let mut th_exp = ui
                                .data(|d| d.get_temp::<bool>(th_exp_id).unwrap_or(!is_live));
                            let (th_hidden, th_start) =
                                window_trace_slice(thought_steps.len(), 3, th_exp);
                            if thought_steps.len() > 4 {
                                let toggle_lbl = if th_exp {
                                    "▾ Show fewer earlier thoughts".to_string()
                                } else {
                                    format!("▸ Show {th_hidden} earlier thoughts")
                                };
                                if ghost_button(ui, p, egui::RichText::new(toggle_lbl).small())
                                    .clicked()
                                {
                                    th_exp = !th_exp;
                                    ui.data_mut(|d| d.insert_temp(th_exp_id, th_exp));
                                }
                            }
                            for (sidx, (head, body)) in
                                thought_steps.iter().enumerate().skip(th_start)
                            {
                                Frame::new()
                                    .fill(Color32::TRANSPARENT)
                                    .stroke(Stroke::NONE)
                                    .inner_margin(Margin {
                                        left: 8,
                                        right: 2,
                                        top: 2,
                                        bottom: 3,
                                    })
                                    .show(ui, |ui| {
                                        let bar_resp = ui.vertical(|ui| {
                                            ui.set_width(ui.available_width());
                                            ui.label(
                                                egui::RichText::new(format!("Thought · {head}"))
                                                    .small()
                                                    .strong()
                                                    .color(p.text),
                                            );
                                            if !body.trim().is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(body)
                                                            .small()
                                                            .color(p.muted),
                                                    )
                                                    .wrap(),
                                                );
                                            }
                                        });
                                        let left_x = bar_resp.response.rect.left() - 6.0;
                                        let top_y = bar_resp.response.rect.top() + 2.0;
                                        let bot_y = bar_resp.response.rect.bottom() - 2.0;
                                        if bot_y > top_y {
                                            ui.painter().line_segment(
                                                [
                                                    egui::pos2(left_x, top_y),
                                                    egui::pos2(left_x, bot_y),
                                                ],
                                                Stroke::new(
                                                    2.0_f32,
                                                    if is_live && sidx + 1 == thought_steps.len() {
                                                        p.accent
                                                    } else {
                                                        p.border_strong
                                                    },
                                                ),
                                            );
                                        }
                                    });
                            }
                            if !tools.is_empty() {
                                ui.add_space(4.0);
                            }
                        }

                        // 2. Hierarchical Activity Summary Group (windowed when long, errors always visible)
                        if !tools.is_empty() {
                            let group_title = summarize_tool_activity_group(tools);
                            egui::CollapsingHeader::new(
                                egui::RichText::new(group_title).small().color(p.muted),
                            )
                            .id_salt(("act_group", scope_id))
                            .default_open(true)
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 3.0;
                                let tool_exp_id =
                                    ui.make_persistent_id(("trace_tools_expanded", scope_id));
                                let mut tool_exp = ui
                                    .data(|d| d.get_temp::<bool>(tool_exp_id).unwrap_or(!is_live));
                                let (_, tool_start) = window_trace_slice(tools.len(), 5, tool_exp);
                                let hidden_tools = (0..tool_start)
                                    .filter(|&i| tools[i].status == "completed")
                                    .count();
                                if hidden_tools > 0 || (tool_exp && tools.len() > 6) {
                                    let toggle_lbl = if tool_exp {
                                        "▾ Show fewer tool steps".to_string()
                                    } else {
                                        format!("▸ Show {hidden_tools} earlier tool steps")
                                    };
                                    if ghost_button(ui, p, egui::RichText::new(toggle_lbl).small())
                                        .clicked()
                                    {
                                        tool_exp = !tool_exp;
                                        ui.data_mut(|d| d.insert_temp(tool_exp_id, tool_exp));
                                    }
                                }
                                for (tidx, tc) in tools.iter().enumerate() {
                                    if tidx < tool_start && tc.status == "completed" {
                                        continue;
                                    }
                                    let step_fmt = format_antigravity_tool_step(tc, p);
                                    let det_id =
                                        ui.make_persistent_id(("act_step_open", scope_id, tidx));
                                    let mut open =
                                        ui.data(|d| d.get_temp::<bool>(det_id).unwrap_or(false));

                                    let row_resp = ui
                                        .horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 5.0;
                                            ui.add_space(4.0);
                                            let verb_col = if step_fmt.is_error {
                                                p.red
                                            } else {
                                                p.muted
                                            };
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(step_fmt.verb)
                                                        .small()
                                                        .color(verb_col),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend)
                                                .selectable(false),
                                            );
                                            if let Some(bl) = step_fmt.badge_label {
                                                let bg = Color32::from_rgba_unmultiplied(
                                                    step_fmt.badge_color.r(),
                                                    step_fmt.badge_color.g(),
                                                    step_fmt.badge_color.b(),
                                                    38,
                                                );
                                                Frame::new()
                                                    .fill(bg)
                                                    .corner_radius(CornerRadius::same(4))
                                                    .inner_margin(Margin::symmetric(4, 1))
                                                    .show(ui, |ui| {
                                                        ui.add(
                                                            egui::Label::new(
                                                                egui::RichText::new(bl)
                                                                    .small()
                                                                    .strong()
                                                                    .color(step_fmt.badge_color),
                                                            )
                                                            .wrap_mode(egui::TextWrapMode::Extend)
                                                            .selectable(false),
                                                        );
                                                    });
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(&step_fmt.subject)
                                                        .small()
                                                        .color(if step_fmt.is_error {
                                                            p.red
                                                        } else {
                                                            p.text
                                                        }),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend)
                                                .selectable(false),
                                            );
                                            if !step_fmt.suffix.is_empty() {
                                                ui.add(
                                                    egui::Label::new(
                                                        egui::RichText::new(&step_fmt.suffix)
                                                            .small()
                                                            .color(p.muted),
                                                    )
                                                    .wrap_mode(egui::TextWrapMode::Extend)
                                                    .selectable(false),
                                                );
                                            }
                                            let arrow = if open { "⌄" } else { "›" };
                                            ui.add(
                                                egui::Label::new(
                                                    egui::RichText::new(arrow)
                                                        .small()
                                                        .color(p.muted),
                                                )
                                                .wrap_mode(egui::TextWrapMode::Extend)
                                                .selectable(false),
                                            );
                                        })
                                        .response
                                        .interact(egui::Sense::click())
                                        .on_hover_cursor(egui::CursorIcon::PointingHand);

                                    if let Some(ref rel_tip) = step_fmt.rel_path_to_open {
                                        if row_resp.hovered() {
                                            row_resp.clone().on_hover_text(format!(
                                                "{rel_tip} — click to inspect details"
                                            ));
                                        }
                                    }

                                    if row_resp.clicked() {
                                        open = !open;
                                        ui.data_mut(|d| d.insert_temp(det_id, open));
                                    }

                                    if open {
                                        Frame::new()
                                            .fill(p.bg_card)
                                            .stroke(Stroke::new(1.0_f32, p.border))
                                            .corner_radius(CornerRadius::same(6))
                                            .inner_margin(Margin::symmetric(8, 6))
                                            .show(ui, |ui| {
                                                ui.set_width(ui.available_width());
                                                if let Some(sub_m) = extract_subagent_model(tc) {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new("Delegated model:")
                                                                .small()
                                                                .color(p.muted),
                                                        );
                                                        badge(
                                                            ui,
                                                            sub_m,
                                                            p.purple,
                                                            Color32::from_rgba_unmultiplied(
                                                                p.purple.r(),
                                                                p.purple.g(),
                                                                p.purple.b(),
                                                                32,
                                                            ),
                                                        );
                                                    });
                                                    ui.add_space(3.0);
                                                }
                                                if let Some(ref rel) = step_fmt.rel_path_to_open {
                                                    ui.horizontal(|ui| {
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ghost_button(
                                                                    ui,
                                                                    p,
                                                                    egui::RichText::new(
                                                                        "Open in Editor",
                                                                    )
                                                                    .small()
                                                                    .color(p.accent),
                                                                )
                                                                .clicked()
                                                                {
                                                                    file_to_open =
                                                                        Some(rel.clone());
                                                                }
                                                                ui.with_layout(
                                                                    egui::Layout::left_to_right(
                                                                        egui::Align::Center,
                                                                    ),
                                                                    |ui| {
                                                                        ui.add(
                                                                            egui::Label::new(
                                                                                egui::RichText::new(
                                                                                    rel,
                                                                                )
                                                                                .monospace()
                                                                                .small()
                                                                                .color(p.muted),
                                                                            )
                                                                            .truncate(),
                                                                        );
                                                                    },
                                                                );
                                                            },
                                                        );
                                                    });
                                                    ui.add_space(3.0);
                                                }
                                                let args_trimmed = tc.arguments_json.trim();
                                                let has_args =
                                                    !args_trimmed.is_empty() && args_trimmed != "{}";
                                                if has_args {
                                                    ui.horizontal(|ui| {
                                                        ui.label(
                                                            egui::RichText::new("Arguments")
                                                                .small()
                                                                .strong()
                                                                .color(p.muted),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ghost_button(
                                                                    ui,
                                                                    p,
                                                                    egui::RichText::new("Copy")
                                                                        .small()
                                                                        .color(p.muted),
                                                                )
                                                                .clicked()
                                                                {
                                                                    copy_to_clipboard(
                                                                        ui.ctx(),
                                                                        args_trimmed,
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                    ui.add_space(2.0);
                                                    if args_trimmed.chars().count() <= 400 {
                                                        Frame::new()
                                                            .fill(p.bg)
                                                            .stroke(Stroke::new(1.0_f32, p.border))
                                                            .corner_radius(CornerRadius::same(5))
                                                            .inner_margin(Margin::symmetric(8, 5))
                                                            .show(ui, |ui| {
                                                                ui.set_width(ui.available_width());
                                                                ui.add(
                                                                    egui::Label::new(
                                                                        egui::RichText::new(
                                                                            args_trimmed,
                                                                        )
                                                                        .monospace()
                                                                        .small()
                                                                        .color(p.muted),
                                                                    )
                                                                    .wrap()
                                                                    .selectable(true),
                                                                );
                                                            });
                                                    } else {
                                                        let capped_args: String = args_trimmed
                                                            .chars()
                                                            .take(8_000)
                                                            .collect();
                                                        render_resizable_text_box(
                                                            ui,
                                                            p,
                                                            &capped_args,
                                                            &format!(
                                                                "{scope_id}_arg_{tidx}_{}",
                                                                tc.id
                                                            ),
                                                            130.0,
                                                            72.0,
                                                            640.0,
                                                        );
                                                    }
                                                }
                                                if let Some(ref diff) = tc.diff {
                                                    if has_args {
                                                        ui.add_space(6.0);
                                                    }
                                                    render_diff(ui, p, diff, &tc.id);
                                                } else if !tc.output.trim().is_empty() {
                                                    if has_args {
                                                        ui.add_space(6.0);
                                                    }
                                                    ui.horizontal(|ui| {
                                                        let out_hdr = if step_fmt.is_error {
                                                            "Error"
                                                        } else {
                                                            "Output"
                                                        };
                                                        ui.label(
                                                            egui::RichText::new(out_hdr)
                                                                .small()
                                                                .strong()
                                                                .color(if step_fmt.is_error {
                                                                    p.red
                                                                } else {
                                                                    p.muted
                                                                }),
                                                        );
                                                        ui.with_layout(
                                                            egui::Layout::right_to_left(
                                                                egui::Align::Center,
                                                            ),
                                                            |ui| {
                                                                if ghost_button(
                                                                    ui,
                                                                    p,
                                                                    egui::RichText::new("Copy")
                                                                        .small()
                                                                        .color(p.muted),
                                                                )
                                                                .clicked()
                                                                {
                                                                    copy_to_clipboard(
                                                                        ui.ctx(),
                                                                        &tc.output,
                                                                    );
                                                                }
                                                            },
                                                        );
                                                    });
                                                    ui.add_space(2.0);
                                                    let capped_out: String =
                                                        tc.output.chars().take(12_000).collect();
                                                    render_resizable_text_box(
                                                        ui,
                                                        p,
                                                        &capped_out,
                                                        &format!(
                                                            "{scope_id}_out_{tidx}_{}",
                                                            tc.id
                                                        ),
                                                        180.0,
                                                        80.0,
                                                        760.0,
                                                    );
                                                }
                                            });
                                    }
                                }
                            });
                        }
                    });
            });
        });

    file_to_open
}


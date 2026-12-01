use crate::{is_readonly_subagent_tool, is_tool_declared, recall, HarnessContext};
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDateTime, TimeZone, Timelike, Utc};
use harness_net::PrivacyMode;
use harness_providers::{complete, CompletionRequest, ProviderMessage, ToolSpec};
use harness_store::{AgentMode, CinderPaths};
use harness_tools::{
    build_workspace_index, execute_allowed_runtime, execute_tool_with_policy,
    extract_tool_secret_path, filter_tools_by_modules, tool_specs,
    vault::{create_or_load_daily_note, execute_vault_query},
    ToolExecutionResult,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use uuid::Uuid;

const MAX_AUTOMATION_RUNS: usize = 80;

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum JobMode {
    #[default]
    AgentReadOnly,
    ZeroLlmScript,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum DeliveryTarget {
    #[default]
    InboxOnly,
    DailyNote,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ScheduledJob {
    pub id: String,
    pub title: String,
    pub workspace_path: String,
    pub cron_expr: String,
    pub mode: JobMode,
    pub prompt_or_command: String,
    pub delivery: DeliveryTarget,
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub catch_up_on_launch: bool,
    pub created_at: DateTime<Utc>,
    pub last_run_at: Option<DateTime<Utc>>,
    pub next_run_at: Option<DateTime<Utc>>,
    pub last_status: Option<String>,
    #[serde(default)]
    pub max_retries: u8,
    #[serde(default)]
    pub consecutive_failures: u32,
    #[serde(default)]
    pub retry_after: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutomationRunRecord {
    pub id: String,
    pub job_id: String,
    pub job_title: String,
    pub workspace_path: String,
    pub mode: JobMode,
    pub status: String, // "ok" | "error"
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub output_markdown: String,
    #[serde(default)]
    pub delivered_daily_note: Option<String>,
    #[serde(default)]
    pub unread: bool,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub attempt: u32,
}

#[derive(Debug, Clone)]
pub struct AutomationTemplate {
    pub id: &'static str,
    pub title: &'static str,
    pub description: &'static str,
    pub cron_expr: &'static str,
    pub mode: JobMode,
    pub delivery: DeliveryTarget,
    pub prompt_or_command: &'static str,
}

pub fn builtin_automation_templates() -> Vec<AutomationTemplate> {
    vec![
        AutomationTemplate {
            id: "morning_vault_digest",
            title: "Morning Vault Digest",
            description: "Summarize recent notes, open tasks, and workspace updates into Today's Daily Note.",
            cron_expr: "0 9 * * *",
            mode: JobMode::AgentReadOnly,
            delivery: DeliveryTarget::DailyNote,
            prompt_or_command: "Inspect recent Markdown notes and workspace changes; summarize top focus tasks and open questions concisely.",
        },
        AutomationTemplate {
            id: "repo_health_check",
            title: "Repo Git & Build Health",
            description: "Weekday Zero-LLM check verifying compilation via cargo check --workspace.",
            cron_expr: "0 9 * * 1-5",
            mode: JobMode::ZeroLlmScript,
            delivery: DeliveryTarget::InboxOnly,
            prompt_or_command: "cargo check --workspace",
        },
        AutomationTemplate {
            id: "vault_orphan_audit",
            title: "Vault Orphan Audit",
            description: "Weekly Zero-LLM scan listing unlinked Markdown notes in the workspace.",
            cron_expr: "0 10 * * 1",
            mode: JobMode::ZeroLlmScript,
            delivery: DeliveryTarget::DailyNote,
            prompt_or_command: "vault:orphans",
        },
        AutomationTemplate {
            id: "offline_rag_reindex",
            title: "Offline RAG Reindex",
            description: "Refresh local BM25 + embedding retrieval index every 6 hours.",
            cron_expr: "0 */6 * * *",
            mode: JobMode::ZeroLlmScript,
            delivery: DeliveryTarget::InboxOnly,
            prompt_or_command: "rag:reindex",
        },
        AutomationTemplate {
            id: "weekly_workspace_summary",
            title: "Weekly Workspace Summary",
            description: "Friday afternoon AI summary of repository activity and architecture shifts.",
            cron_expr: "0 17 * * 5",
            mode: JobMode::AgentReadOnly,
            delivery: DeliveryTarget::InboxOnly,
            prompt_or_command: "Review the workspace files and git history; write a concise weekly engineering digest.",
        },
    ]
}

#[derive(Debug, Clone)]
pub struct CronSchedule {
    minutes: [bool; 60],
    hours: [bool; 24],
    dom: [bool; 32], // 1..=31
    dom_wildcard: bool,
    months: [bool; 13], // 1..=12
    dow: [bool; 7],     // 0=Sun..=6=Sat
    dow_wildcard: bool,
}

pub fn normalize_cron_alias(raw: &str) -> &str {
    match raw.trim().to_ascii_lowercase().as_str() {
        "@hourly" | "every 1h" | "hourly" => "0 * * * *",
        "@daily" | "daily" => "0 9 * * *",
        "@weekly" | "weekly" => "0 9 * * 1",
        "every 15m" | "15m" => "*/15 * * * *",
        "every 30m" | "30m" => "*/30 * * * *",
        "every 6h" | "6h" => "0 */6 * * *",
        _ => raw.trim(),
    }
}

fn parse_cron_field(
    field: &str,
    min_val: usize,
    max_val: usize,
    map_seven_to_zero: bool,
) -> anyhow::Result<Vec<bool>> {
    let mut allowed = vec![false; max_val + 1];
    let trimmed = field.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Empty cron field.");
    }
    for part in trimmed.split(',') {
        let p = part.trim();
        if p.is_empty() {
            anyhow::bail!("Empty list segment in cron field '{field}'.");
        }
        let (range_part, step) = if let Some((lhs, step_str)) = p.split_once('/') {
            let st: usize = step_str
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid cron step '{step_str}'"))?;
            if st == 0 {
                anyhow::bail!("Cron step must be >= 1.");
            }
            (lhs.trim(), st)
        } else {
            (p, 1usize)
        };

        let (start, end) = if range_part == "*" {
            (min_val, max_val)
        } else if let Some((a_str, b_str)) = range_part.split_once('-') {
            let a: usize = a_str
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid cron range start '{a_str}'"))?;
            let b: usize = b_str
                .trim()
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid cron range end '{b_str}'"))?;
            if a < min_val || b > max_val || a > b {
                anyhow::bail!("Cron range '{range_part}' out of bounds ({min_val}..={max_val}).");
            }
            (a, b)
        } else {
            let v: usize = range_part
                .parse()
                .map_err(|_| anyhow::anyhow!("Invalid cron value '{range_part}'"))?;
            if v < min_val || v > max_val {
                anyhow::bail!("Cron value {v} out of bounds ({min_val}..={max_val}).");
            }
            (v, v)
        };

        let mut cur = start;
        while cur <= end {
            let idx = if map_seven_to_zero && cur == 7 { 0 } else { cur };
            allowed[idx] = true;
            cur += step;
        }
    }
    if !allowed.iter().any(|&v| v) {
        anyhow::bail!("Cron field '{field}' selected no values.");
    }
    Ok(allowed)
}

pub fn parse_cron_expr(raw: &str) -> anyhow::Result<CronSchedule> {
    let norm = normalize_cron_alias(raw);
    let parts: Vec<&str> = norm.split_whitespace().collect();
    if parts.len() != 5 {
        anyhow::bail!(
            "Cron expression must have 5 fields (min hour day month weekday) or an alias (@hourly, @daily, @weekly, every 15m)."
        );
    }

    let min_v = parse_cron_field(parts[0], 0, 59, false)?;
    let hr_v = parse_cron_field(parts[1], 0, 23, false)?;
    let dom_v = parse_cron_field(parts[2], 1, 31, false)?;
    let mon_v = parse_cron_field(parts[3], 1, 12, false)?;
    let dow_v = parse_cron_field(parts[4], 0, 7, true)?;

    let mut minutes = [false; 60];
    minutes.copy_from_slice(&min_v[..60]);
    let mut hours = [false; 24];
    hours.copy_from_slice(&hr_v[..24]);
    let mut dom = [false; 32];
    dom.copy_from_slice(&dom_v[..32]);
    let mut months = [false; 13];
    months.copy_from_slice(&mon_v[..13]);
    let mut dow = [false; 7];
    dow.copy_from_slice(&dow_v[..7]);

    Ok(CronSchedule {
        minutes,
        hours,
        dom,
        dom_wildcard: parts[2].trim() == "*",
        months,
        dow,
        dow_wildcard: parts[4].trim() == "*",
    })
}

impl CronSchedule {
    fn day_matches(&self, month: usize, day: usize, weekday_sun0: usize) -> bool {
        if !self.months[month] {
            return false;
        }
        let dom_ok = self.dom[day];
        let dow_ok = self.dow[weekday_sun0];
        if self.dom_wildcard && self.dow_wildcard {
            true
        } else if self.dom_wildcard {
            dow_ok
        } else if self.dow_wildcard {
            dom_ok
        } else {
            // Standard cron: either DOM or DOW matching triggers when both are restricted
            dom_ok || dow_ok
        }
    }
}

/// Computes the next UTC occurrence strictly after `after_utc`, evaluated in local wall-clock time.
pub fn compute_next_run(cron_expr: &str, after_utc: DateTime<Utc>) -> anyhow::Result<DateTime<Utc>> {
    let sched = parse_cron_expr(cron_expr)?;
    let local_start = after_utc.with_timezone(&Local).naive_local();
    // Start at next whole minute cleanly
    let base_min = NaiveDateTime::new(
        local_start.date(),
        chrono::NaiveTime::from_hms_opt(local_start.hour(), local_start.minute(), 0).unwrap(),
    ) + ChronoDuration::minutes(1);

    let mut date = base_min.date();
    for day_offset in 0..=366 {
        let m = date.month() as usize;
        let d = date.day() as usize;
        let wd = date.weekday().num_days_from_sunday() as usize;
        if sched.day_matches(m, d, wd) {
            let start_hr = if day_offset == 0 {
                base_min.hour() as usize
            } else {
                0
            };
            for hr in start_hr..24 {
                if !sched.hours[hr] {
                    continue;
                }
                let start_mn = if day_offset == 0 && hr == base_min.hour() as usize {
                    base_min.minute() as usize
                } else {
                    0
                };
                for (mn, &enabled) in sched.minutes.iter().enumerate().skip(start_mn) {
                    if enabled {
                        let cand_naive = NaiveDateTime::new(
                            date,
                            chrono::NaiveTime::from_hms_opt(hr as u32, mn as u32, 0).unwrap(),
                        );
                        if let Some(dt) = Local.from_local_datetime(&cand_naive).earliest() {
                            return Ok(dt.with_timezone(&Utc));
                        }
                    }
                }
            }
        }
        date = date
            .succ_opt()
            .ok_or_else(|| anyhow::anyhow!("Date overflow computing next cron occurrence"))?;
    }

    anyhow::bail!("No cron occurrence found within the next 366 days.")
}

pub fn compute_next_runs(
    cron_expr: &str,
    after_utc: DateTime<Utc>,
    count: usize,
) -> anyhow::Result<Vec<DateTime<Utc>>> {
    let target = count.clamp(1, 20);
    let mut cursor = after_utc;
    let mut runs = Vec::with_capacity(target);
    for _ in 0..target {
        let next = compute_next_run(cron_expr, cursor)?;
        runs.push(next);
        cursor = next;
    }
    Ok(runs)
}

pub fn describe_cron_human(cron_expr: &str) -> String {
    let norm = normalize_cron_alias(cron_expr);
    if parse_cron_expr(norm).is_err() {
        return "Invalid cron expression".to_string();
    }
    let parts: Vec<&str> = norm.split_whitespace().collect();
    if parts.len() != 5 {
        return "Invalid cron expression".to_string();
    }
    let (min_f, hr_f, dom_f, mon_f, dow_f) = (parts[0], parts[1], parts[2], parts[3], parts[4]);
    if let Some(step) = min_f.strip_prefix("*/") {
        if hr_f == "*" && dom_f == "*" && mon_f == "*" && dow_f == "*" {
            return format!("Every {step} minutes");
        }
    }
    if min_f.parse::<u32>().is_ok() && dom_f == "*" && mon_f == "*" {
        let mn = min_f.parse::<u32>().unwrap_or(0);
        if hr_f == "*" && dow_f == "*" {
            return format!("Hourly at :{mn:02}");
        }
        if let Some(hr_step) = hr_f.strip_prefix("*/") {
            if dow_f == "*" {
                return format!("Every {hr_step} hours at :{mn:02}");
            }
        }
        if let Ok(hr) = hr_f.parse::<u32>() {
            return match dow_f {
                "*" => format!("Daily at {hr:02}:{mn:02}"),
                "1-5" => format!("Weekdays (Mon–Fri) at {hr:02}:{mn:02}"),
                "0" | "7" => format!("Weekly on Sun at {hr:02}:{mn:02}"),
                "1" => format!("Weekly on Mon at {hr:02}:{mn:02}"),
                "2" => format!("Weekly on Tue at {hr:02}:{mn:02}"),
                "3" => format!("Weekly on Wed at {hr:02}:{mn:02}"),
                "4" => format!("Weekly on Thu at {hr:02}:{mn:02}"),
                "5" => format!("Weekly on Fri at {hr:02}:{mn:02}"),
                "6" => format!("Weekly on Sat at {hr:02}:{mn:02}"),
                _ => format!("At {hr:02}:{mn:02} (days {dow_f})"),
            };
        }
    }
    format!("Cron `{norm}`")
}

fn jobs_file(paths: &CinderPaths) -> PathBuf {
    paths.automations_dir().join("jobs.json")
}

fn runs_file(paths: &CinderPaths) -> PathBuf {
    paths.automations_dir().join("runs.json")
}

fn write_atomic(path: &Path, content: &str) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, content)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn load_scheduled_jobs(paths: &CinderPaths) -> Vec<ScheduledJob> {
    let Ok(raw) = std::fs::read_to_string(jobs_file(paths)) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_scheduled_jobs(paths: &CinderPaths, jobs: &[ScheduledJob]) -> anyhow::Result<()> {
    write_atomic(&jobs_file(paths), &serde_json::to_string_pretty(jobs)?)
}

pub fn upsert_scheduled_job(paths: &CinderPaths, job: ScheduledJob) -> anyhow::Result<()> {
    let mut jobs = load_scheduled_jobs(paths);
    if let Some(pos) = jobs.iter().position(|j| j.id == job.id) {
        jobs[pos] = job;
    } else {
        jobs.push(job);
    }
    save_scheduled_jobs(paths, &jobs)
}

pub fn toggle_scheduled_job(paths: &CinderPaths, id: &str, enabled: bool) -> anyhow::Result<()> {
    let mut jobs = load_scheduled_jobs(paths);
    let Some(job) = jobs.iter_mut().find(|j| j.id == id) else {
        anyhow::bail!("Scheduled job not found.");
    };
    job.enabled = enabled;
    if enabled && job.next_run_at.map(|n| n <= Utc::now()).unwrap_or(true) {
        job.next_run_at = compute_next_run(&job.cron_expr, Utc::now()).ok();
    }
    save_scheduled_jobs(paths, &jobs)
}

pub fn delete_scheduled_job(paths: &CinderPaths, id: &str) -> anyhow::Result<()> {
    let mut jobs = load_scheduled_jobs(paths);
    let before = jobs.len();
    jobs.retain(|j| j.id != id);
    if jobs.len() == before {
        anyhow::bail!("Scheduled job not found.");
    }
    save_scheduled_jobs(paths, &jobs)
}

pub fn load_automation_runs(paths: &CinderPaths) -> Vec<AutomationRunRecord> {
    let Ok(raw) = std::fs::read_to_string(runs_file(paths)) else {
        return Vec::new();
    };
    let mut runs: Vec<AutomationRunRecord> = serde_json::from_str(&raw).unwrap_or_default();
    runs.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    runs
}

pub fn save_automation_runs(paths: &CinderPaths, runs: &[AutomationRunRecord]) -> anyhow::Result<()> {
    let mut sorted = runs.to_vec();
    sorted.sort_by_key(|r| std::cmp::Reverse(r.started_at));
    sorted.truncate(MAX_AUTOMATION_RUNS);
    write_atomic(&runs_file(paths), &serde_json::to_string_pretty(&sorted)?)
}

pub fn append_automation_run(paths: &CinderPaths, run: AutomationRunRecord) -> anyhow::Result<()> {
    let mut runs = load_automation_runs(paths);
    runs.insert(0, run);
    save_automation_runs(paths, &runs)
}

pub fn mark_run_read(paths: &CinderPaths, run_id: &str) -> anyhow::Result<()> {
    let mut runs = load_automation_runs(paths);
    if let Some(r) = runs.iter_mut().find(|r| r.id == run_id) {
        r.unread = false;
        save_automation_runs(paths, &runs)?;
    }
    Ok(())
}

pub fn mark_all_runs_read(paths: &CinderPaths) -> anyhow::Result<()> {
    let mut runs = load_automation_runs(paths);
    for r in &mut runs {
        r.unread = false;
    }
    save_automation_runs(paths, &runs)
}

pub fn clear_automation_runs(paths: &CinderPaths) -> anyhow::Result<()> {
    save_automation_runs(paths, &[])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafeZeroLlmAction {
    BuiltinVaultSummary,
    BuiltinVaultOrphans,
    BuiltinRagReindex,
    AllowedRuntime { runtime_id: String, args: Vec<String> },
    DirectProgram { program: String, args: Vec<String> },
}

/// Validates that a Zero-LLM check uses only allowlisted read-only/verification commands with zero shell operators.
pub fn validate_zero_llm_command(raw: &str) -> anyhow::Result<SafeZeroLlmAction> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        anyhow::bail!("Command cannot be empty for ZeroLlmScript automation.");
    }
    if trimmed.contains('\n')
        || trimmed.contains('\r')
        || trimmed.contains('|')
        || trimmed.contains(';')
        || trimmed.contains('&')
        || trimmed.contains('`')
        || trimmed.contains("$(")
        || trimmed.contains('>')
        || trimmed.contains('<')
    {
        anyhow::bail!(
            "ZeroLlmScript commands cannot contain shell operators (|, ;, &, $, >, <, newlines)."
        );
    }

    match trimmed.to_ascii_lowercase().as_str() {
        "vault:summary" => return Ok(SafeZeroLlmAction::BuiltinVaultSummary),
        "vault:orphans" => return Ok(SafeZeroLlmAction::BuiltinVaultOrphans),
        "rag:reindex" => return Ok(SafeZeroLlmAction::BuiltinRagReindex),
        _ => {}
    }

    let parts: Vec<String> = trimmed.split_whitespace().map(str::to_string).collect();
    if let Some(rt_part) = parts[0].strip_prefix("runtime:") {
        if rt_part.trim().is_empty() {
            anyhow::bail!("Specify a runtime id after 'runtime:'.");
        }
        return Ok(SafeZeroLlmAction::AllowedRuntime {
            runtime_id: rt_part.trim().to_string(),
            args: parts[1..].to_vec(),
        });
    }

    let prog = parts[0].to_ascii_lowercase();
    let args = &parts[1..];
    match prog.as_str() {
        "git" => {
            let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if matches!(sub.as_str(), "status" | "diff" | "log" | "branch") {
                if args
                    .iter()
                    .any(|a| a.contains("--ext-diff") || a.contains("--no-index") || a == "-c")
                {
                    anyhow::bail!("Disallowed git flag in ZeroLlmScript.");
                }
                return Ok(SafeZeroLlmAction::DirectProgram {
                    program: "git".into(),
                    args: args.to_vec(),
                });
            }
            anyhow::bail!("ZeroLlmScript allows read-only git subcommands (status, diff, log, branch).");
        }
        "cargo" => {
            let sub = args.first().map(|s| s.to_ascii_lowercase()).unwrap_or_default();
            if matches!(sub.as_str(), "check" | "test" | "clippy" | "metadata") {
                return Ok(SafeZeroLlmAction::DirectProgram {
                    program: "cargo".into(),
                    args: args.to_vec(),
                });
            }
            anyhow::bail!("ZeroLlmScript allows cargo check, test, clippy, or metadata.");
        }
        "pytest" => Ok(SafeZeroLlmAction::DirectProgram {
            program: "pytest".into(),
            args: args.to_vec(),
        }),
        "npm" if args.first().map(|s| s.eq_ignore_ascii_case("test")).unwrap_or(false) => {
            Ok(SafeZeroLlmAction::DirectProgram {
                program: "npm".into(),
                args: args.to_vec(),
            })
        }
        _ => anyhow::bail!(
            "Unsupported ZeroLlmScript command '{trimmed}'. Use vault:summary, vault:orphans, rag:reindex, git status/diff/log, cargo check/test, pytest, npm test, or runtime:<id>."
        ),
    }
}

async fn run_scrubbed_direct_command(
    workspace_root: &Path,
    program: &str,
    args: &[String],
) -> anyhow::Result<(i32, String)> {
    let mut cmd = tokio::process::Command::new(program);
    cmd.args(args)
        .current_dir(workspace_root)
        .env_clear()
        .kill_on_drop(true);
    for key in [
        "PATH",
        "SYSTEMROOT",
        "COMSPEC",
        "TEMP",
        "TMP",
        "USERPROFILE",
        "HOME",
        "CARGO_HOME",
        "RUSTUP_HOME",
    ] {
        if let Some(val) = std::env::var_os(key) {
            cmd.env(key, val);
        }
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(60), cmd.output())
        .await
        .map_err(|_| anyhow::anyhow!("Scheduled command timed out after 60s"))??;
    let code = out.status.code().unwrap_or(-1);
    let mut combined = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if !stderr.trim().is_empty() {
        if !combined.is_empty() {
            combined.push('\n');
        }
        combined.push_str(&stderr);
    }
    let capped: String = combined.trim().chars().take(6000).collect();
    Ok((
        code,
        if capped.is_empty() {
            format!("(completed with exit code {code}, no output)")
        } else {
            capped
        },
    ))
}

async fn execute_zero_llm_job(
    ctx: &HarnessContext<'_>,
    ws_root: &Path,
    command_str: &str,
) -> anyhow::Result<String> {
    if ws_root.as_os_str().is_empty() || !ws_root.is_dir() {
        anyhow::bail!("Target workspace directory does not exist.");
    }
    match validate_zero_llm_command(command_str)? {
        SafeZeroLlmAction::BuiltinVaultSummary => {
            execute_vault_query(ws_root, &json!({ "mode": "summary", "limit": 20 }))
        }
        SafeZeroLlmAction::BuiltinVaultOrphans => {
            execute_vault_query(ws_root, &json!({ "mode": "orphans", "limit": 25 }))
        }
        SafeZeroLlmAction::BuiltinRagReindex => {
            let stats = build_workspace_index(ws_root, ctx.gate).await?;
            Ok(format!(
                "Re-indexed `{}` offline: {} files, {} chunks (dense embeddings: {}).",
                ws_root.display(),
                stats.total_files,
                stats.total_chunks,
                stats.has_dense_embeddings
            ))
        }
        SafeZeroLlmAction::AllowedRuntime { runtime_id, args } => {
            let allowed = ctx.store.snapshot().await.settings.allowed_runtimes;
            let res = execute_allowed_runtime(
                ws_root,
                &allowed,
                &json!({ "runtime_id": runtime_id, "args": args }),
            )
            .await?;
            if res.is_error {
                anyhow::bail!("{}", res.output);
            }
            Ok(res.output)
        }
        SafeZeroLlmAction::DirectProgram { program, args } => {
            let (code, output) = run_scrubbed_direct_command(ws_root, &program, &args).await?;
            if code != 0 {
                anyhow::bail!("Command `{program}` exited with code {code}:\n```text\n{output}\n```");
            }
            Ok(format!("```text\n{output}\n```"))
        }
    }
}

async fn execute_agent_readonly_job(
    ctx: &HarnessContext<'_>,
    ws_root: &Path,
    prompt_str: &str,
) -> anyhow::Result<String> {
    let snap = ctx.store.snapshot().await;
    let allow_web = ctx.gate.mode() == PrivacyMode::Hybrid;
    let active_id = snap.settings.active_model_id.trim();
    let target_model = if !active_id.is_empty()
        && (active_id.starts_with("local::") || allow_web)
    {
        active_id.to_string()
    } else if let Some(local) = ctx.local_models.iter().find(|m| !m.is_embedding) {
        local.id.clone()
    } else {
        anyhow::bail!(
            "Strict Local Mode active with no local model available for AgentReadOnly automation."
        );
    };

    let has_ws = !ws_root.as_os_str().is_empty() && ws_root.is_dir();
    let mut specs: Vec<ToolSpec> = filter_tools_by_modules(
        tool_specs(AgentMode::Plan, allow_web),
        &snap.settings.ui.enabled_modules,
    )
    .into_iter()
    .filter(|t| is_readonly_subagent_tool(&t.name))
    .collect();
    if !has_ws {
        specs.retain(|t| {
            matches!(t.name.as_str(), "search_past_sessions" | "web_search" | "fetch_url")
        });
    }

    let is_cloud_model = !target_model.starts_with("local::");
    let sys_prompt = format!(
        "You are Cinder running a scheduled READ-ONLY automation report.\n\
        Inspect the workspace cleanly using only read-only tools and produce a concise, factual Markdown brief with exact observed findings and no speculation.\n\
        Workspace: {}",
        if has_ws {
            ws_root.display().to_string()
        } else {
            "(no workspace folder)".into()
        }
    );

    let mut history = vec![ProviderMessage {
        role: "user".into(),
        content: prompt_str.to_string(),
        tool_call_id: None,
        tool_name: None,
        tool_calls: Vec::new(),
        images: Vec::new(),
    }];

    let brave_key = snap.settings.api_keys.brave_search_api_key.clone();
    for step in 0..4usize {
        let expose_tools = step < 3 && !specs.is_empty();
        let req = CompletionRequest {
            model_id: target_model.clone(),
            system_prompt: sys_prompt.clone(),
            messages: history.clone(),
            tools: if expose_tools {
                specs.clone()
            } else {
                Vec::new()
            },
            enable_thinking: false,
            max_tokens: 2048,
            temperature: 0.2,
        };
        let resp = complete(ctx.gate, ctx.store, ctx.server_mgr, ctx.local_models, req).await?;
        if resp.tool_calls.is_empty() || step == 3 {
            return Ok(resp.content);
        }
        history.push(ProviderMessage {
            role: "assistant".into(),
            content: resp.content,
            tool_call_id: None,
            tool_name: None,
            tool_calls: resp.tool_calls.clone(),
            images: Vec::new(),
        });

        for tc in resp.tool_calls {
            let res = if !is_tool_declared(&tc.name, &specs) || !is_readonly_subagent_tool(&tc.name) {
                ToolExecutionResult {
                    output: format!("Security Guard: tool '{}' blocked in AgentReadOnly scheduler.", tc.name),
                    diff: None,
                    file_path: None,
                    is_error: true,
                }
            } else if tc.name == "search_past_sessions" {
                let q = tc.arguments["query"].as_str().unwrap_or("").trim();
                let limit = tc.arguments["limit"].as_u64().unwrap_or(5).clamp(1, 10) as usize;
                let hits = recall::search_sessions_bm25(&snap.sessions, q, None, None, limit);
                ToolExecutionResult {
                    output: recall::format_session_recall_tool_output(&hits, q),
                    diff: None,
                    file_path: None,
                    is_error: false,
                }
            } else if is_cloud_model && tc.name != "search_files" {
                if let Some(sec) = extract_tool_secret_path(&tc.name, &tc.arguments) {
                    ToolExecutionResult {
                        output: format!("Cloud Secret Guard: blocked read of '{sec}' in scheduled run."),
                        diff: None,
                        file_path: Some(sec),
                        is_error: true,
                    }
                } else {
                    execute_tool_with_policy(ws_root, ctx.gate, &brave_key, &tc.name, &tc.arguments, true).await
                }
            } else {
                execute_tool_with_policy(ws_root, ctx.gate, &brave_key, &tc.name, &tc.arguments, is_cloud_model).await
            };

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

    Ok("Completed scheduled inspection.".into())
}

pub fn apply_job_run_outcome(
    job: &mut ScheduledJob,
    succeeded: bool,
    finished_at: DateTime<Utc>,
) -> u32 {
    job.last_run_at = Some(finished_at);
    if succeeded {
        job.last_status = Some("ok".to_string());
        job.consecutive_failures = 0;
        job.retry_after = None;
        job.next_run_at = compute_next_run(&job.cron_expr, finished_at).ok();
        1
    } else {
        job.last_status = Some("error".to_string());
        job.consecutive_failures = job.consecutive_failures.saturating_add(1);
        let attempt = job.consecutive_failures;
        if job.consecutive_failures <= u32::from(job.max_retries) {
            let shift = job.consecutive_failures.saturating_sub(1).min(4);
            let backoff_secs = 60i64 << shift;
            let retry_ts = finished_at + ChronoDuration::seconds(backoff_secs);
            job.retry_after = Some(retry_ts);
            job.next_run_at = Some(retry_ts);
        } else {
            job.retry_after = None;
            job.next_run_at = compute_next_run(&job.cron_expr, finished_at).ok();
        }
        attempt
    }
}

pub async fn execute_scheduled_job(
    ctx: &HarnessContext<'_>,
    mut job: ScheduledJob,
) -> AutomationRunRecord {
    let started_at = Utc::now();
    let ws_root = Path::new(&job.workspace_path);

    let outcome = match job.mode {
        JobMode::ZeroLlmScript => execute_zero_llm_job(ctx, ws_root, &job.prompt_or_command).await,
        JobMode::AgentReadOnly => {
            execute_agent_readonly_job(ctx, ws_root, &job.prompt_or_command).await
        }
    };

    let finished_at = Utc::now();
    let duration_ms = (finished_at - started_at).num_milliseconds().max(0) as u64;
    let succeeded = outcome.is_ok();
    let (status, output_markdown) = match outcome {
        Ok(md) => ("ok".to_string(), md),
        Err(e) => ("error".to_string(), format!("**Error:** {e}")),
    };

    let mut delivered_daily_note = None;
    if job.delivery == DeliveryTarget::DailyNote && !ws_root.as_os_str().is_empty() && ws_root.is_dir() {
        let today = Local::now().date_naive();
        if let Ok((rel, _created)) = create_or_load_daily_note(ws_root, today) {
            if let Ok(abs) = harness_tools::resolve_workspace_path(ws_root, &rel) {
                let mut existing = std::fs::read_to_string(&abs).unwrap_or_default();
                let time_lbl = Local::now().format("%H:%M").to_string();
                let section = format!(
                    "\n\n## Automation: {} ({time_lbl} · {status})\n{}\n",
                    job.title,
                    output_markdown.trim()
                );
                existing.push_str(&section);
                if std::fs::write(&abs, existing).is_ok() {
                    delivered_daily_note = Some(rel);
                }
            }
        }
    }

    let attempt = apply_job_run_outcome(&mut job, succeeded, finished_at);
    let _ = upsert_scheduled_job(ctx.store.paths(), job.clone());

    let run = AutomationRunRecord {
        id: Uuid::new_v4().to_string(),
        job_id: job.id.clone(),
        job_title: job.title.clone(),
        workspace_path: job.workspace_path.clone(),
        mode: job.mode,
        status,
        started_at,
        finished_at,
        output_markdown,
        delivered_daily_note,
        unread: true,
        duration_ms,
        attempt,
    };
    let _ = append_automation_run(ctx.store.paths(), run.clone());
    run
}

/// Handles the approval-gated `schedule_task` tool (`list`, `create`, `pause`, `resume`, `delete`).
pub fn apply_schedule_task_tool(
    paths: &CinderPaths,
    workspace_root: &Path,
    args: &Value,
) -> anyhow::Result<String> {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("list")
        .trim()
        .to_ascii_lowercase();

    match action.as_str() {
        "list" => {
            let jobs = load_scheduled_jobs(paths);
            if jobs.is_empty() {
                return Ok("No local scheduled automations configured.".into());
            }
            let lines: Vec<String> = jobs
                .iter()
                .map(|j| {
                    let next_s = j
                        .next_run_at
                        .map(|t| t.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
                        .unwrap_or_else(|| "none".into());
                    format!(
                        "- [{}] \"{}\" ({}) cron=`{}` mode={:?} next={} id={}",
                        if j.enabled { "ENABLED" } else { "PAUSED" },
                        j.title,
                        j.workspace_path,
                        j.cron_expr,
                        j.mode,
                        next_s,
                        j.id
                    )
                })
                .collect();
            Ok(format!("Scheduled local automations:\n{}", lines.join("\n")))
        }
        "create" => {
            let title = args["title"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Missing 'title'"))?
                .trim()
                .to_string();
            let cron_expr = args["cron_expr"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Missing 'cron_expr'"))?
                .trim()
                .to_string();
            let payload = args["prompt_or_command"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Missing 'prompt_or_command'"))?
                .trim()
                .to_string();
            let mode = match args["mode"]
                .as_str()
                .unwrap_or("agent_readonly")
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "zero_llm_script" => JobMode::ZeroLlmScript,
                _ => JobMode::AgentReadOnly,
            };
            if mode == JobMode::ZeroLlmScript {
                validate_zero_llm_command(&payload)?;
            }
            let delivery = match args["delivery"]
                .as_str()
                .unwrap_or("inbox_only")
                .trim()
                .to_ascii_lowercase()
                .as_str()
            {
                "daily_note" => DeliveryTarget::DailyNote,
                _ => DeliveryTarget::InboxOnly,
            };
            let next_run = compute_next_run(&cron_expr, Utc::now())?;
            let job = ScheduledJob {
                id: Uuid::new_v4().to_string(),
                title: title.clone(),
                workspace_path: workspace_root.to_string_lossy().to_string(),
                cron_expr: cron_expr.clone(),
                mode,
                prompt_or_command: payload,
                delivery,
                enabled: true,
                catch_up_on_launch: true,
                created_at: Utc::now(),
                last_run_at: None,
                next_run_at: Some(next_run),
                last_status: None,
                max_retries: 1,
                consecutive_failures: 0,
                retry_after: None,
            };
            upsert_scheduled_job(paths, job)?;
            Ok(format!(
                "Created local scheduled job '{title}' (`{cron_expr}`). Next run: {}.",
                next_run.with_timezone(&Local).format("%Y-%m-%d %H:%M")
            ))
        }
        "pause" | "resume" => {
            let job_id = args["job_id"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Missing 'job_id'"))?
                .trim();
            let enabled = action == "resume";
            toggle_scheduled_job(paths, job_id, enabled)?;
            Ok(format!("Job {job_id} set enabled={enabled}."))
        }
        "delete" => {
            let job_id = args["job_id"]
                .as_str()
                .ok_or_else(|| anyhow::anyhow!("Missing 'job_id'"))?
                .trim();
            delete_scheduled_job(paths, job_id)?;
            Ok(format!("Deleted scheduled job {job_id}."))
        }
        other => anyhow::bail!("Unknown schedule_task action '{other}'."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_paths() -> (PathBuf, CinderPaths) {
        let root = std::env::temp_dir().join(format!("cinder_sched_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let paths = CinderPaths {
            app_data_dir: root.clone(),
            engines_dir: root.join("engines"),
            state_file: root.join("state.json"),
            default_vault_dir: root.join("vault"),
        };
        (root, paths)
    }

    #[test]
    fn cron_parser_computes_next_runs_and_rejects_invalid_syntax() {
        let now = Utc::now();
        let next_15 = compute_next_run("*/15 * * * *", now).unwrap();
        assert!(next_15 > now);
        assert_eq!(next_15.with_timezone(&Local).minute() % 15, 0);

        let next_wk = compute_next_run("0 9 * * 1-5", now).unwrap();
        assert!(next_wk > now);
        let wd = next_wk.with_timezone(&Local).weekday().num_days_from_monday();
        assert!(wd < 5, "weekday should be Mon-Fri");

        assert!(compute_next_run("@daily", now).is_ok());
        assert!(compute_next_run("every 15m", now).is_ok());
        assert!(compute_next_run("99 * * * *", now).is_err());
        assert!(compute_next_run("* * *", now).is_err());
    }

    #[test]
    fn zero_llm_validator_allows_safe_checks_and_blocks_shell_injection() {
        assert_eq!(
            validate_zero_llm_command("vault:summary").unwrap(),
            SafeZeroLlmAction::BuiltinVaultSummary
        );
        assert!(validate_zero_llm_command("git status").is_ok());
        assert!(validate_zero_llm_command("cargo check --workspace").is_ok());
        assert!(validate_zero_llm_command("runtime:python3 script.py").is_ok());

        assert!(validate_zero_llm_command("git status | sh").is_err());
        assert!(validate_zero_llm_command("cargo test; rm -rf .").is_err());
        assert!(validate_zero_llm_command("cargo $(whoami)").is_err());
        assert!(validate_zero_llm_command("powershell -c whoami").is_err());
    }

    #[test]
    fn jobs_and_inbox_runs_persist_and_mark_read() {
        let (root, paths) = test_paths();
        let out = apply_schedule_task_tool(
            &paths,
            &root,
            &json!({
                "action": "create",
                "title": "Morning Git Status",
                "cron_expr": "0 9 * * *",
                "mode": "zero_llm_script",
                "prompt_or_command": "git status",
                "delivery": "inbox_only"
            }),
        )
        .unwrap();
        assert!(out.contains("Morning Git Status"));
        let jobs = load_scheduled_jobs(&paths);
        assert_eq!(jobs.len(), 1);
        let jid = jobs[0].id.clone();

        append_automation_run(
            &paths,
            AutomationRunRecord {
                id: "run1".into(),
                job_id: jid.clone(),
                job_title: "Morning Git Status".into(),
                workspace_path: root.to_string_lossy().to_string(),
                mode: JobMode::ZeroLlmScript,
                status: "ok".into(),
                started_at: Utc::now(),
                finished_at: Utc::now(),
                output_markdown: "clean".into(),
                delivered_daily_note: None,
                unread: true,
                duration_ms: 0,
                attempt: 1,
            },
        )
        .unwrap();
        assert_eq!(load_automation_runs(&paths).iter().filter(|r| r.unread).count(), 1);
        mark_all_runs_read(&paths).unwrap();
        assert_eq!(load_automation_runs(&paths).iter().filter(|r| r.unread).count(), 0);

        delete_scheduled_job(&paths, &jid).unwrap();
        assert!(load_scheduled_jobs(&paths).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn compute_next_runs_returns_five_monotonic_timestamps_and_human_summary() {
        let now = Utc::now();
        let runs = compute_next_runs("*/15 * * * *", now, 5).unwrap();
        assert_eq!(runs.len(), 5);
        for w in runs.windows(2) {
            assert!(w[1] > w[0]);
            assert_eq!((w[1] - w[0]).num_minutes(), 15);
        }
        assert_eq!(describe_cron_human("*/15 * * * *"), "Every 15 minutes");
        assert_eq!(describe_cron_human("0 9 * * 1-5"), "Weekdays (Mon–Fri) at 09:00");
        assert_eq!(describe_cron_human("bad cron"), "Invalid cron expression");
        assert_eq!(builtin_automation_templates().len(), 5);
    }

    #[test]
    fn scheduler_retry_backoff_schedules_retry_until_max_retries_exhausted() {
        let now = Utc::now();
        let mut job = ScheduledJob {
            id: "j1".into(),
            title: "Health".into(),
            workspace_path: ".".into(),
            cron_expr: "0 9 * * *".into(),
            mode: JobMode::ZeroLlmScript,
            prompt_or_command: "git status".into(),
            delivery: DeliveryTarget::InboxOnly,
            enabled: true,
            catch_up_on_launch: true,
            created_at: now,
            last_run_at: None,
            next_run_at: Some(now),
            last_status: None,
            max_retries: 2,
            consecutive_failures: 0,
            retry_after: None,
        };

        // Failure 1 -> retry in 60s
        let a1 = apply_job_run_outcome(&mut job, false, now);
        assert_eq!(a1, 1);
        assert_eq!(job.consecutive_failures, 1);
        assert_eq!(job.retry_after, Some(now + ChronoDuration::seconds(60)));
        assert_eq!(job.next_run_at, job.retry_after);

        // Failure 2 -> retry in 120s
        let a2 = apply_job_run_outcome(&mut job, false, now);
        assert_eq!(a2, 2);
        assert_eq!(job.consecutive_failures, 2);
        assert_eq!(job.retry_after, Some(now + ChronoDuration::seconds(120)));

        // Failure 3 (max_retries exhausted) -> normal cron slot, retry_after cleared
        let a3 = apply_job_run_outcome(&mut job, false, now);
        assert_eq!(a3, 3);
        assert!(job.retry_after.is_none());
        assert!(job.next_run_at.unwrap() > now + ChronoDuration::seconds(120));

        // Subsequent success resets failure counter cleanly
        let ok_att = apply_job_run_outcome(&mut job, true, now);
        assert_eq!(ok_att, 1);
        assert_eq!(job.consecutive_failures, 0);
        assert_eq!(job.last_status.as_deref(), Some("ok"));
    }
}

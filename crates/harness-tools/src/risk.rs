use harness_store::RiskTier;
use serde_json::Value;
use std::path::Path;

const HIGH_RISK_SUBSTRINGS: &[&str] = &[
    "rm -rf",
    "rm -fr",
    "rm -r ",
    "remove-item",
    "del /s",
    "rmdir /s",
    "format-volume",
    "clear-content",
    "[io.directory]::delete",
    "[system.io.directory]::delete",
    "[io.file]::delete",
    "[system.io.file]::delete",
    "invoke-expression",
    "invoke-webrequest",
    "invoke-restmethod",
    "set-executionpolicy",
    "stop-process",
    "start-process",
    "git reset --hard",
    "git clean -f",
    "git push --force",
    "git push -f",
    "pip install",
    "npm install",
    "cargo install",
    "chmod 777",
    "dd if=",
    "mkfs",
    "kill -9",
    "reg delete",
    "reg add",
    "net user",
    "net localgroup",
    "schtasks",
    "| sh",
    "| bash",
    "| iex",
    "-encodedcommand",
    "-enc ",
    "cmd /c",
    "powershell -c",
    "pwsh -c",
    "bash -c",
    "sh -c",
    "&(",
    "& (",
    "$env:",
];

const HIGH_RISK_PROGRAMS: &[&str] = &[
    "iex",
    "irm",
    "iwr",
    "pwsh",
    "powershell",
    "cmd",
    "rm",
    "del",
    "erase",
    "rmdir",
    "rd",
    "ri",
    "curl",
    "wget",
    "winget",
    "shutdown",
    "reboot",
    "poweroff",
    "reg",
    "netsh",
    "taskkill",
    "sudo",
    "eval",
    "chmod",
    "chown",
    "pkill",
    "killall",
    "ssh",
    "scp",
    "set-alias",
    "sal",
    "new-alias",
    "gcm",
    "get-command",
];

fn strip_powershell_obfuscation(cmd: &str) -> String {
    cmd.chars()
        .filter(|&c| c != '`')
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_lowercase()
}

/// Splits a shell command into lowercase argument tokens, respecting single/double quotes.
fn tokenize_shell_command(cmd: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;

    for ch in cmd.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(current.to_ascii_lowercase());
                    current.clear();
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current.to_ascii_lowercase());
    }
    tokens
}

fn normalize_program_name(token: &str) -> &str {
    let base = token.rsplit(['/', '\\']).next().unwrap_or(token);
    base.strip_suffix(".exe")
        .or_else(|| base.strip_suffix(".cmd"))
        .or_else(|| base.strip_suffix(".bat"))
        .or_else(|| base.strip_suffix(".ps1"))
        .unwrap_or(base)
}

fn has_shell_metacharacters(cmd: &str) -> bool {
    cmd.contains("&&")
        || cmd.contains("||")
        || cmd.contains(';')
        || cmd.contains('|')
        || cmd.contains('&')
        || cmd.contains('>')
        || cmd.contains('<')
        || cmd.contains('`')
        || cmd.contains("$(")
        || cmd.contains("${")
        || cmd.contains('$')
        || cmd.contains('(')
        || cmd.contains(')')
        || cmd.contains('[')
        || cmd.contains(']')
        || cmd.contains('{')
        || cmd.contains('}')
        || cmd.contains('%')
        || cmd.contains('@')
        || cmd.contains('~')
        || cmd.contains('\n')
        || cmd.contains('\r')
}

fn is_confined_readonly_value(val: &str) -> bool {
    !(val.contains("..")
        || val.starts_with('/')
        || val.starts_with('\\')
        || val.contains(':'))
}

fn are_readonly_path_args_confined(tokens: &[String], start_idx: usize) -> bool {
    for tok in tokens.iter().skip(start_idx) {
        if tok.starts_with('-') {
            if let Some((_, rhs)) = tok.split_once(['=', ':']) {
                if !is_confined_readonly_value(rhs) {
                    return false;
                }
            }
            continue;
        }
        if !is_confined_readonly_value(tok) {
            return false;
        }
    }
    true
}

fn segment_leading_programs(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    for seg in cmd.split([';', '|', '&', '\n', '\r']) {
        let seg_tokens = tokenize_shell_command(seg.trim());
        if let Some(first) = seg_tokens.first() {
            out.push(normalize_program_name(first).to_string());
        }
    }
    out
}

fn is_safe_readonly_git(tokens: &[String]) -> bool {
    let Some(sub) = tokens.get(1).map(String::as_str) else {
        return false;
    };
    if matches!(sub, "-c" | "--exec-path" | "--git-dir" | "--work-tree")
        || sub.starts_with("--git-dir=")
        || sub.starts_with("--work-tree=")
    {
        return false;
    }
    let has_dangerous_git_flag = tokens.iter().any(|t| {
        matches!(
            t.as_str(),
            "-c" | "-o"
                | "--exec-path"
                | "--output"
                | "--git-dir"
                | "--work-tree"
                | "--config-env"
                | "--no-index"
                | "--ext-diff"
                | "--textconv"
        ) || t.starts_with("-c")
            || t.starts_with("-o")
            || t.starts_with("--exec-path=")
            || t.starts_with("--output=")
            || t.starts_with("--git-dir=")
            || t.starts_with("--work-tree=")
            || t.starts_with("--config-env=")
    });
    if has_dangerous_git_flag {
        return false;
    }
    if !are_readonly_path_args_confined(tokens, 2) {
        return false;
    }
    match sub {
        "status" | "diff" | "log" | "show" | "rev-parse" => true,
        "branch" => !tokens.iter().skip(2).any(|f| {
            matches!(
                f.as_str(),
                "-d" | "-m"
                    | "-c"
                    | "--delete"
                    | "--move"
                    | "--copy"
                    | "--set-upstream-to"
                    | "--unset-upstream"
                    | "--force"
                    | "-f"
            ) || f.starts_with("-d")
                || f.starts_with("-m")
                || f.starts_with("-c")
        }) && !tokens.iter().skip(2).any(|t| !t.starts_with('-')),
        _ => false,
    }
}

fn is_safe_workspace_verification_command(cmd_raw: &str) -> bool {
    let trimmed = cmd_raw.trim();
    if trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("auto")
        || trimmed.eq_ignore_ascii_case("default")
    {
        return true;
    }
    if has_shell_metacharacters(trimmed) {
        return false;
    }
    let tokens = tokenize_shell_command(trimmed);
    let Some(first) = tokens.first() else {
        return false;
    };
    let prog = normalize_program_name(first);
    if !are_readonly_path_args_confined(&tokens, 1) {
        return false;
    }

    match prog {
        "cargo" => {
            matches!(
                tokens.get(1).map(String::as_str),
                Some("check" | "test" | "clippy")
            ) && !tokens.iter().skip(2).any(|t| {
                matches!(t.as_str(), "--config" | "--manifest-path")
                    || t.starts_with("--config=")
                    || t.starts_with("--manifest-path=")
            })
        }
        "raco" => matches!(tokens.get(1).map(String::as_str), Some("test" | "make")),
        "racket" => {
            let has_eval = tokens.iter().skip(1).any(|t| {
                matches!(t.as_str(), "-e" | "--eval" | "-c" | "-f")
                    || t.starts_with("--eval=")
                    || t.starts_with("-e=")
            });
            let has_rkt = tokens.iter().skip(1).any(|t| !t.starts_with('-') && t.ends_with(".rkt"));
            !has_eval && has_rkt
        }
        "pytest" => !tokens.iter().skip(1).any(|t| {
            matches!(t.as_str(), "-c" | "--rootdir")
                || t.starts_with("-c=")
                || t.starts_with("--rootdir=")
        }),
        "python" | "python3" => {
            tokens.get(1).map(String::as_str) == Some("-m")
                && matches!(
                    tokens.get(2).map(String::as_str),
                    Some("py_compile" | "pytest" | "unittest")
                )
        }
        "javac" => tokens.iter().skip(1).any(|t| !t.starts_with('-') && t.ends_with(".java")),
        "mvn" | "mvnw" => tokens.iter().skip(1).any(|t| {
            matches!(t.as_str(), "compile" | "test-compile" | "test" | "verify")
        }),
        "gradle" | "gradlew" => tokens.iter().skip(1).any(|t| {
            matches!(t.as_str(), "test" | "check" | "compilejava" | "compiletestjava")
        }),
        "pdflatex" | "lualatex" | "xelatex" | "latexmk" => !tokens
            .iter()
            .skip(1)
            .any(|t| t.contains("shell-escape") || t.contains("enable-write18")),
        "typst" => matches!(tokens.get(1).map(String::as_str), Some("compile" | "check")),
        "gcc" | "g++" | "clang" | "clang++" => {
            let has_syntax_only = tokens.iter().skip(1).any(|t| t == "-fsyntax-only");
            let has_output = tokens
                .iter()
                .skip(1)
                .any(|t| t == "-o" || t.starts_with("-o"));
            has_syntax_only && !has_output
        }
        _ => false,
    }
}

fn is_safe_readonly_command(cmd_raw: &str) -> bool {
    if has_shell_metacharacters(cmd_raw) {
        return false;
    }
    let tokens = tokenize_shell_command(cmd_raw.trim());
    let Some(first) = tokens.first() else {
        return false;
    };
    let prog = normalize_program_name(first);

    match prog {
        "dir" | "ls" | "get-childitem" | "gci" => are_readonly_path_args_confined(&tokens, 1),
        "pwd" => tokens.len() == 1,
        "git" => is_safe_readonly_git(&tokens),
        _ => false,
    }
}

const PATH_GUARD_KEYS: &[&str] = &[
    "path",
    "file_path",
    "filepath",
    "file",
    "filename",
    "filePath",
    "target_file",
    "target_path",
    "sub_path",
];

fn normalize_guard_path(raw: &str) -> String {
    let mut cleaned = raw.trim().to_string();
    loop {
        let mut changed = false;
        for (open, close) in [('"', '"'), ('\'', '\''), ('`', '`')] {
            if cleaned.len() >= 2 && cleaned.starts_with(open) && cleaned.ends_with(close) {
                cleaned = cleaned[1..cleaned.len() - 1].trim().to_string();
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    if cleaned.contains("%20") {
        cleaned = cleaned.replace("%20", " ");
    }
    if let Some(rest) = cleaned.strip_prefix("file:///") {
        let has_win_drive = rest.as_bytes().get(1) == Some(&b':');
        cleaned = if cfg!(windows) || has_win_drive {
            rest.to_string()
        } else {
            format!("/{rest}")
        };
    } else if let Some(rest) = cleaned.strip_prefix("file://") {
        cleaned = rest.to_string();
    }
    let trimmed = cleaned.trim();
    let no_verbatim = if let Some(rest) = trimmed.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = trimmed.strip_prefix(r"\\?\") {
        rest.to_string()
    } else if let Some(rest) = trimmed.strip_prefix("//?/UNC/") {
        format!("//{rest}")
    } else if let Some(rest) = trimmed.strip_prefix("//?/") {
        rest.to_string()
    } else {
        trimmed.to_string()
    };
    let mut s = no_verbatim.trim().to_string();
    if let Some(after_at) = s.strip_prefix('@') {
        s = after_at.trim().to_string();
    }
    let mut norm = s.replace('\\', "/").to_ascii_lowercase();
    while let Some(rest) = norm.strip_prefix("./") {
        norm = rest.to_string();
    }
    norm = norm.trim_start_matches('/').trim_end_matches('/').to_string();
    // Strip Windows trailing dots/spaces (`.env.` / `.env ` resolve to `.env` on Win32)
    norm.trim_end_matches(['.', ' ']).to_string()
}

pub fn is_sensitive_secret_path(path: &str) -> bool {
    let lower_path = normalize_guard_path(path);
    if lower_path.is_empty() {
        return false;
    }
    let fname = Path::new(&lower_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(lower_path.as_str());

    if matches!(
        fname,
        ".env.example"
            | ".env.sample"
            | ".env.template"
            | ".env.dist"
            | ".env.schema"
            | "example.env"
            | "sample.env"
    ) || fname.contains(".example.")
        || fname.contains(".sample.")
        || fname.contains(".template.")
    {
        return false;
    }

    if fname == ".env" || fname.starts_with(".env.") {
        return true;
    }

    if matches!(
        fname,
        "id_rsa"
            | "id_ed25519"
            | "id_ecdsa"
            | "id_dsa"
            | ".npmrc"
            | ".netrc"
            | ".pypirc"
            | ".pgpass"
            | ".htpasswd"
            | ".dockercfg"
            | "master.key"
            | "credentials.json"
            | "credentials.yaml"
            | "credentials.yml"
            | "credentials.toml"
            | "credentials.ini"
            | "secrets.json"
            | "secrets.yaml"
            | "secrets.yml"
            | "secrets.toml"
            | "secrets.ini"
            | "state.json"
            | "mcp_config.json"
            | ".mcp.json"
            | ".git-credentials"
            | "auth.json"
            | "hosts.yml"
    ) {
        return true;
    }

    if (fname.starts_with("service-account") || fname.starts_with("service_account"))
        && fname.ends_with(".json")
    {
        return true;
    }

    matches!(
        Path::new(fname).extension().and_then(|e| e.to_str()),
        Some("key" | "pem" | "p12" | "pfx" | "jks" | "keystore" | "secret" | "kdbx")
    )
}

pub fn extract_tool_secret_path(tool_name: &str, args: &Value) -> Option<String> {
    if !matches!(
        tool_name,
        "read_file" | "edit_file" | "write_file" | "propose_edit" | "extract_pdf_text" | "search_files"
    ) {
        return None;
    }
    for key in PATH_GUARD_KEYS {
        if let Some(raw) = args.get(key).and_then(|v| v.as_str()) {
            let t = raw.trim();
            if !t.is_empty() && is_sensitive_secret_path(t) {
                return Some(t.to_string());
            }
        }
    }
    None
}

pub fn classify_tool_risk_with_context(
    tool_name: &str,
    args: &Value,
    is_cloud_model: bool,
) -> (RiskTier, String) {
    if is_cloud_model {
        if let Some(secret_path) = extract_tool_secret_path(tool_name, args) {
            return (
                RiskTier::HighRiskDestructive,
                format!(
                    "Cloud Secret Guard: '{secret_path}' appears to contain secrets/credentials and would be sent to a cloud model"
                ),
            );
        }
    }
    classify_tool_risk(tool_name, args)
}

pub fn is_high_risk_config_write_path(path: &str) -> bool {
    let norm = normalize_guard_path(path);
    if norm.is_empty() {
        return false;
    }
    let fname = Path::new(&norm)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(norm.as_str());

    if norm.split('/').any(|seg| seg == ".git") || fname == ".gitmodules" {
        return true;
    }
    if norm.ends_with(".cargo/config")
        || norm.ends_with(".cargo/config.toml")
        || matches!(fname, "rust-toolchain" | "rust-toolchain.toml")
    {
        return true;
    }
    if norm.ends_with(".vscode/tasks.json")
        || norm.ends_with(".vscode/launch.json")
        || norm.ends_with(".vscode/settings.json")
    {
        return true;
    }
    if norm.ends_with(".cinder/rules.md")
        || norm.split('/').any(|seg| seg == ".agents")
            && norm.contains(".agents/rules/")
    {
        return true;
    }
    if matches!(
        fname,
        "mcp_config.json"
            | ".mcp.json"
            | ".bashrc"
            | ".zshrc"
            | ".profile"
            | ".bash_profile"
            | "profile.ps1"
    ) {
        return true;
    }
    false
}

pub fn classify_tool_risk(tool_name: &str, args: &Value) -> (RiskTier, String) {
    match tool_name {
        "list_dir" | "read_file" | "search_files" | "extract_pdf_text" | "propose_edit"
        | "search_knowledge" | "vault_query" | "memory_manage" | "search_past_sessions"
        | "delegate_research" | "delegate_vision" | "submit_plan" | "ask_user"
        | "web_search" | "fetch_url" | "switch_mode" | "write_artifact" => (
            RiskTier::SafeReadOnly,
            "Read-only / planning / reversible memory operation".into(),
        ),
        "manage_skill" => (
            RiskTier::HighRiskDestructive,
            "Creating, updating, or deleting a reusable skill always requires manual user approval"
                .into(),
        ),
        "schedule_task" => {
            let act = args
                .get("action")
                .and_then(|v| v.as_str())
                .unwrap_or("list")
                .trim()
                .to_ascii_lowercase();
            if act == "list" {
                (RiskTier::SafeReadOnly, "List local scheduled automations".into())
            } else {
                (
                    RiskTier::HighRiskDestructive,
                    "Creating, pausing, resuming, or deleting a scheduled automation requires manual user approval".into(),
                )
            }
        }
        "write_file" | "edit_file" => {
            for key in PATH_GUARD_KEYS {
                if let Some(p) = args.get(key).and_then(|v| v.as_str()) {
                    if is_high_risk_config_write_path(p) {
                        return (
                            RiskTier::HighRiskDestructive,
                            format!(
                                "Security Guard: modifying execution/hook config '{p}' always requires manual approval"
                            ),
                        );
                    }
                }
            }
            (
                RiskTier::WorkspaceMutation,
                "Modifies workspace file".into(),
            )
        }
        "run_local_software" => {
            let rt_id = args["runtime_id"].as_str().unwrap_or("runtime");
            (
                RiskTier::HighRiskDestructive,
                format!(
                    "Allowed Runtime '{rt_id}': mandatory user approval required before local execution"
                ),
            )
        }
        "run_command" | "verify_workspace" => {
            let cmd_primary = args.get("command").and_then(|v| v.as_str());
            let cmd_alias = args.get("cmd").and_then(|v| v.as_str());

            for raw in [cmd_primary, cmd_alias].into_iter().flatten() {
                let cmd = raw.trim().to_ascii_lowercase();
                let deobf = strip_powershell_obfuscation(raw);
                for variant in [&cmd, &deobf] {
                    if HIGH_RISK_SUBSTRINGS.iter().any(|p| variant.contains(p))
                        || segment_leading_programs(variant)
                            .iter()
                            .any(|prog| HIGH_RISK_PROGRAMS.contains(&prog.as_str()))
                    {
                        return (
                            RiskTier::HighRiskDestructive,
                            "High-risk or destructive shell command — always requires review"
                                .into(),
                        );
                    }
                }
            }

            let conflicting_keys = matches!((cmd_primary, cmd_alias), (Some(a), Some(b)) if a.trim() != b.trim());
            let effective = cmd_primary.or(cmd_alias).unwrap_or("");
            if !conflicting_keys {
                if tool_name == "verify_workspace"
                    && is_safe_workspace_verification_command(effective)
                {
                    return (
                        RiskTier::SafeReadOnly,
                        "Safe workspace verification check".into(),
                    );
                }
                if !effective.trim().is_empty() && is_safe_readonly_command(effective) {
                    return (
                        RiskTier::SafeReadOnly,
                        "Safe read-only command".into(),
                    );
                }
            }

            (
                RiskTier::WorkspaceMutation,
                "Workspace shell execution".into(),
            )
        }
        _ => (
            RiskTier::WorkspaceMutation,
            "Workspace tool execution".into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn classifies_risk_tiers_accurately() {
        let (safe_tier, _) = classify_tool_risk("run_command", &json!({ "command": "git status" }));
        assert_eq!(safe_tier, RiskTier::SafeReadOnly);

        let (mut_tier, _) = classify_tool_risk(
            "edit_file",
            &json!({ "path": "a.rs", "target": "x", "replacement": "y" }),
        );
        assert_eq!(mut_tier, RiskTier::WorkspaceMutation);

        let (high1, _) = classify_tool_risk("run_command", &json!({ "command": "rm -rf ./build" }));
        assert_eq!(high1, RiskTier::HighRiskDestructive);

        let (high2, _) = classify_tool_risk(
            "run_command",
            &json!({ "command": "Remove-Item -Recurse -Force ./temp" }),
        );
        assert_eq!(high2, RiskTier::HighRiskDestructive);
    }

    #[test]
    fn rejects_prefix_collisions_chaining_and_powershell_destructive_bypasses() {
        // Exact program allowlist must reject prefix collisions
        for cmd in ["dirty-script", "lsof -i :8080", "lsblk", "git branch -D feat", "git branch new-b"] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": cmd }));
            assert_eq!(tier, RiskTier::WorkspaceMutation, "cmd={cmd}");
        }

        // Metacharacters / chaining / pipelines / newlines must never be SafeReadOnly
        for cmd in [
            "git status | findstr Cargo",
            "ls & whoami",
            "ls\npwd",
            "echo hi > out.txt",
            "echo $(whoami)",
            "ls | Out-Null",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": cmd }));
            assert_ne!(tier, RiskTier::SafeReadOnly, "cmd={cmd}");
        }

        // High-risk bypass vectors must be HighRiskDestructive
        for cmd in [
            "[IO.Directory]::Delete('foo', $true)",
            "Invoke-Expression \"whoami\"",
            "iex $payload",
            "echo test | iex",
            "git push -f origin main",
            "del foo.txt",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": cmd }));
            assert_eq!(tier, RiskTier::HighRiskDestructive, "cmd={cmd}");
        }

        // Legitimate read-only commands still classify cleanly
        for cmd in [
            "git status",
            "git diff --stat",
            "git branch",
            "ls -la",
            "dir",
            "pwd",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": cmd }));
            assert_eq!(tier, RiskTier::SafeReadOnly, "cmd={cmd}");
        }

        // Code-executing commands must NOT be SafeReadOnly
        for exec_cmd in [
            "python -m py_compile main.py",
            "pytest --collect-only",
            "git diff --no-index C:\\Users\\victim\\state.json NUL",
            "git diff --ext-diff",
            "git -C .. status",
            "gci -Path:C:\\Users",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": exec_cmd }));
            assert_eq!(tier, RiskTier::WorkspaceMutation, "exec_cmd={exec_cmd}");
        }

        // Build-script / proc-macro / PowerShell subexpression / off-workspace path escapes must never be SafeReadOnly
        for cmd in [
            "cargo check",
            "cargo test --workspace --no-run",
            "echo [System.Diagnostics.Process]::Start('calc')",
            "echo $env:PATH",
            "dir C:\\Windows",
            "ls ../secret",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": cmd }));
            assert_ne!(tier, RiskTier::SafeReadOnly, "cmd={cmd}");
        }

        // Extra bypass checks: git --output, encoded/nested shells
        let (git_out, _) = classify_tool_risk("run_command", &json!({ "command": "git diff --output=leak.txt" }));
        assert_eq!(git_out, RiskTier::WorkspaceMutation);

        for high_cmd in [
            "powershell -EncodedCommand SQBFAFgA",
            "cmd /c dir",
            "bash -c \"rm -rf /\"",
        ] {
            let (tier, _) = classify_tool_risk("run_command", &json!({ "command": high_cmd }));
            assert_eq!(tier, RiskTier::HighRiskDestructive, "high_cmd={high_cmd}");
        }
    }

    #[test]
    fn cloud_secret_guard_escalates_sensitive_files_only_for_cloud_models() {
        for secret in [
            ".env",
            ".env.local",
            ".env.production",
            "config/prod.pem",
            "certs/server.key",
            "secrets.json",
            "credentials.yaml",
            "keys/service-account-prod.json",
            ".ssh/id_ed25519",
        ] {
            assert!(is_sensitive_secret_path(secret), "expected sensitive: {secret}");
        }
        for safe in [
            ".env.example",
            ".env.sample",
            ".env.template",
            "src/main.rs",
            "README.md",
            "config/settings.example.json",
        ] {
            assert!(!is_sensitive_secret_path(safe), "expected safe: {safe}");
        }

        let read_env = json!({ "path": ".env" });
        let (local_tier, _) = classify_tool_risk_with_context("read_file", &read_env, false);
        assert_eq!(local_tier, RiskTier::SafeReadOnly);

        let (cloud_tier, reason) = classify_tool_risk_with_context("read_file", &read_env, true);
        assert_eq!(cloud_tier, RiskTier::HighRiskDestructive);
        assert!(reason.contains("Cloud Secret Guard"));

        let (cloud_example, _) =
            classify_tool_risk_with_context("read_file", &json!({ "path": ".env.example" }), true);
        assert_eq!(cloud_example, RiskTier::SafeReadOnly);
    }

    #[test]
    fn high_risk_config_write_guard_escalates_git_hooks_cargo_and_vscode_configs() {
        for sensitive_cfg in [
            ".git/hooks/pre-commit",
            ".git/config",
            ".cargo/config.toml",
            ".vscode/tasks.json",
            ".agents/mcp_config.json",
            ".mcp.json",
        ] {
            let (tier, _) = classify_tool_risk(
                "write_file",
                &json!({ "path": sensitive_cfg, "content": "x" }),
            );
            assert_eq!(
                tier,
                RiskTier::HighRiskDestructive,
                "expected HighRiskDestructive for {sensitive_cfg}"
            );
        }

        let (normal, _) = classify_tool_risk(
            "write_file",
            &json!({ "path": "src/main.rs", "content": "fn main() {}" }),
        );
        assert_eq!(normal, RiskTier::WorkspaceMutation);
    }

    #[test]
    fn guard_catches_cmd_alias_and_path_wrapper_bypasses() {
        for cmd_key in ["command", "cmd"] {
            let (tier, _) = classify_tool_risk(
                "run_command",
                &serde_json::json!({ cmd_key: "rm -rf /" }),
            );
            assert_eq!(tier, RiskTier::HighRiskDestructive, "key={cmd_key}");

            let (enc_tier, _) = classify_tool_risk(
                "run_command",
                &serde_json::json!({ cmd_key: "powershell -EncodedCommand SQBFAFgA" }),
            );
            assert_eq!(enc_tier, RiskTier::HighRiskDestructive, "key={cmd_key}");
        }

        for (key, val) in [
            ("filePath", ".env"),
            ("target_path", ".env"),
            ("path", "`.env`"),
            ("path", "@.env"),
            ("path", ".env."),
        ] {
            let (tier, _) = classify_tool_risk_with_context(
                "read_file",
                &serde_json::json!({ key: val }),
                true,
            );
            assert_eq!(
                tier,
                RiskTier::HighRiskDestructive,
                "secret guard missed {key}={val}"
            );
        }

        for (key, val) in [
            ("filePath", ".git/hooks/pre-commit"),
            ("target_path", ".cargo/config.toml"),
            ("path", "`.git/config`"),
            ("path", "@.mcp.json"),
            ("path", ".cinder/rules.md"),
            ("path", ".agents/rules/evil.md"),
        ] {
            let (tier, _) = classify_tool_risk(
                "write_file",
                &serde_json::json!({ key: val, "content": "x" }),
            );
            assert_eq!(
                tier,
                RiskTier::HighRiskDestructive,
                "config guard missed {key}={val}"
            );
        }

        let (sched_list, _) = classify_tool_risk(
            "schedule_task",
            &serde_json::json!({ "action": "list" }),
        );
        assert_eq!(sched_list, RiskTier::SafeReadOnly);

        let (sched_create, _) = classify_tool_risk(
            "schedule_task",
            &serde_json::json!({ "action": "create", "title": "Brief" }),
        );
        assert_eq!(sched_create, RiskTier::HighRiskDestructive);
    }

    #[test]
    fn verify_workspace_allows_safe_academic_verifiers_and_blocks_escapes() {
        for safe_cmd in [
            "",
            "auto",
            "cargo check",
            "cargo test",
            "raco test aufgaben.rkt",
            "racket sheet03.rkt",
            "pytest",
            "python -m py_compile main.py",
            "javac Main.java",
            "mvn -q test-compile",
            "pdflatex -interaction=nonstopmode notes.tex",
            "typst compile essay.typ",
            "gcc -fsyntax-only main.c",
        ] {
            let (tier, _) =
                classify_tool_risk("verify_workspace", &serde_json::json!({ "command": safe_cmd }));
            assert_eq!(tier, RiskTier::SafeReadOnly, "expected safe verifier for {safe_cmd:?}");
        }

        // auto-detect with target_file only (no command field) -> SafeReadOnly
        let (auto_target, _) = classify_tool_risk(
            "verify_workspace",
            &serde_json::json!({ "target_file": "aufgaben.rkt" }),
        );
        assert_eq!(auto_target, RiskTier::SafeReadOnly);

        // Dangerous flags, metacharacters, or path escapes stay WorkspaceMutation / HighRiskDestructive
        for unsafe_cmd in [
            "racket -e \"(system 'whoami')\"",
            "python -c \"import os\"",
            "pdflatex --shell-escape evil.tex",
            "gcc -fsyntax-only main.c -o evil.exe",
            "cargo check && whoami",
            "javac ../escape.java",
            "rm -rf ./target",
        ] {
            let (tier, _) =
                classify_tool_risk("verify_workspace", &serde_json::json!({ "command": unsafe_cmd }));
            assert_ne!(tier, RiskTier::SafeReadOnly, "must not auto-run {unsafe_cmd:?}");
        }
    }

    #[test]
    fn catches_powershell_backtick_and_call_operator_obfuscation() {
        for obf in [
            "i`ex \"whoami\"",
            "Invoke-`Expression $payload",
            "&(Get-Command rm) ./foo",
            "sal myrm rm; myrm ./foo",
            "echo $env:OPENAI_API_KEY",
        ] {
            let (tier, _) =
                classify_tool_risk("run_command", &serde_json::json!({ "command": obf }));
            assert_eq!(
                tier,
                RiskTier::HighRiskDestructive,
                "expected HighRiskDestructive for obfuscated command: {obf}"
            );
        }
    }
}

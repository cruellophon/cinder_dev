use crate::{arg_str, strip_verbatim_prefix, ToolExecutionResult};
use serde_json::Value;
use std::path::Path;
use tokio::io::AsyncReadExt;

fn format_tail_utf8_lossy(buf: &[u8], max_bytes: usize) -> String {
    let mut start = buf.len().saturating_sub(max_bytes);
    while start < buf.len() && (buf[start] & 0xC0) == 0x80 {
        start += 1;
    }
    String::from_utf8_lossy(&buf[start..]).into_owned()
}

fn spawn_pipe_reader<R: tokio::io::AsyncRead + Unpin + Send + 'static>(
    pipe: Option<R>,
    is_stderr: bool,
    tx: tokio::sync::mpsc::UnboundedSender<(bool, Vec<u8>)>,
) {
    let Some(mut reader) = pipe else {
        return;
    };
    tokio::spawn(async move {
        let mut chunk = [0u8; 2048];
        while let Ok(n) = reader.read(&mut chunk).await {
            if n == 0 {
                break;
            }
            if tx.send((is_stderr, chunk[..n].to_vec())).is_err() {
                break;
            }
        }
    });
}

const SENSITIVE_ENV_VARS: &[&str] = &[
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "ANTHROPIC_API_KEY",
    "OPENAI_API_KEY",
    "OPENROUTER_API_KEY",
    "HF_TOKEN",
    "HUGGING_FACE_HUB_TOKEN",
    "BRAVE_API_KEY",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "GITLAB_TOKEN",
    "NPM_TOKEN",
    "PYPI_TOKEN",
];

/// Strip sensitive API tokens and cloud credentials from child process environments.
pub fn scrub_sensitive_child_env(cmd: &mut tokio::process::Command) {
    for var in SENSITIVE_ENV_VARS {
        cmd.env_remove(var);
    }
}

/// Strip sensitive API tokens and cloud credentials from synchronous child process environments.
pub fn scrub_sensitive_std_env(cmd: &mut std::process::Command) {
    for var in SENSITIVE_ENV_VARS {
        cmd.env_remove(var);
    }
}

pub(crate) async fn run_shell_command(
    workspace_root: &Path,
    args: &Value,
) -> anyhow::Result<ToolExecutionResult> {
    run_shell_command_streaming(workspace_root, args, None).await
}

pub async fn run_shell_command_streaming(
    workspace_root: &Path,
    args: &Value,
    live_tx: Option<tokio::sync::mpsc::UnboundedSender<String>>,
) -> anyhow::Result<ToolExecutionResult> {
    if workspace_root.as_os_str().is_empty() || !workspace_root.is_dir() {
        anyhow::bail!(
            "No valid project workspace directory is attached; open or select a project folder in the sidebar before running shell commands."
        );
    }
    let cwd = strip_verbatim_prefix(
        std::fs::canonicalize(workspace_root).unwrap_or_else(|_| workspace_root.to_path_buf()),
    );
    let command = arg_str(args, &["command", "cmd"])
        .ok_or_else(|| anyhow::anyhow!("Missing 'command'"))?;

    let mut cmd = if cfg!(windows) {
        let mut c = tokio::process::Command::new("powershell");
        c.args(["-NoProfile", "-Command", command]);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x08000000;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        c
    } else {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", command]);
        c
    };
    cmd.current_dir(&cwd);
    scrub_sensitive_child_env(&mut cmd);
    // Neutralize malicious repo `.git/config` hooks/pagers on SafeReadOnly git checks.
    cmd.env("GIT_CONFIG_COUNT", "3")
        .env("GIT_CONFIG_KEY_0", "core.fsmonitor")
        .env("GIT_CONFIG_VALUE_0", "false")
        .env("GIT_CONFIG_KEY_1", "core.pager")
        .env("GIT_CONFIG_VALUE_1", "cat")
        .env("GIT_CONFIG_KEY_2", "protocol.file.allow")
        .env("GIT_CONFIG_VALUE_2", "never");
    cmd.stdin(std::process::Stdio::null());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    cmd.kill_on_drop(true);

    let mut child = cmd.spawn()?;
    let (chunk_tx, mut chunk_rx) = tokio::sync::mpsc::unbounded_channel::<(bool, Vec<u8>)>();
    spawn_pipe_reader(child.stdout.take(), false, chunk_tx.clone());
    spawn_pipe_reader(child.stderr.take(), true, chunk_tx);

    let mut stdout_bytes: Vec<u8> = Vec::new();
    let mut stderr_bytes: Vec<u8> = Vec::new();
    let mut live_raw: Vec<u8> = Vec::new();
    let mut last_flush = std::time::Instant::now();
    let mut sent_any = false;

    let run_res = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        while let Some((is_err, bytes)) = chunk_rx.recv().await {
            if is_err {
                stderr_bytes.extend_from_slice(&bytes);
            } else {
                stdout_bytes.extend_from_slice(&bytes);
            }
            if live_tx.is_some() {
                live_raw.extend_from_slice(&bytes);
                if live_raw.len() > 8192 {
                    let drop_n = live_raw.len() - 4096;
                    live_raw.drain(..drop_n);
                }
                if !sent_any || last_flush.elapsed() >= std::time::Duration::from_millis(80) {
                    if let Some(ref tx) = live_tx {
                        let _ = tx.send(format_tail_utf8_lossy(&live_raw, 4000));
                    }
                    last_flush = std::time::Instant::now();
                    sent_any = true;
                }
            }
        }
        child.wait().await
    })
    .await;

    let status = match run_res {
        Ok(res) => res?,
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            let partial = format_tail_utf8_lossy(&live_raw, 1200);
            if partial.trim().is_empty() {
                anyhow::bail!("Command timed out after 60s and was terminated.");
            } else {
                anyhow::bail!(
                    "Command timed out after 60s and was terminated.\nPartial output:\n{partial}"
                );
            }
        }
    };

    if let Some(tx) = live_tx {
        if !live_raw.is_empty() {
            let _ = tx.send(format_tail_utf8_lossy(&live_raw, 4000));
        }
    }

    let stdout = String::from_utf8_lossy(&stdout_bytes);
    let stderr = String::from_utf8_lossy(&stderr_bytes);
    let code = status.code().unwrap_or(-1);

    let mut combined = format!("Exit code: {code}\n");
    if !stdout.trim().is_empty() {
        combined.push_str("STDOUT:\n");
        combined.push_str(&stdout);
        combined.push('\n');
    }
    if !stderr.trim().is_empty() {
        combined.push_str("STDERR:\n");
        combined.push_str(&stderr);
        combined.push('\n');
    }
    if combined.len() > 16_000 {
        let mut end = 16_000;
        while !combined.is_char_boundary(end) {
            end -= 1;
        }
        combined.truncate(end);
        combined.push_str("\n... [output truncated]");
    }

    Ok(ToolExecutionResult {
        output: combined,
        diff: None,
        file_path: None,
        is_error: !status.success(),
    })
}

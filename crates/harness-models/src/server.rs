use crate::hardware::configure_no_window_tokio;
use crate::vault_scan::LocalModelEntry;
use crate::vram::{FitTier, KvCacheQuant};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use harness_net::NetworkGate;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
use tokio::process::Child;
use tokio::sync::RwLock;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EngineStatusKind {
    NotInstalled,
    Installed,
    Installing,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineStatus {
    pub llama_server_installed: bool,
    pub llama_server_path: Option<String>,
    pub install_status: EngineStatusKind,
    pub install_message: String,
    pub install_progress_pct: f64,
    pub ollama_loopback_detected: bool,
    pub ollama_models: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActiveServerBackend {
    None,
    LlamaServer,
    OllamaLoopback,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct LocalInferenceTelemetry {
    pub last_tokens_per_sec: Option<f64>,
    pub last_prompt_tok_per_sec: Option<f64>,
    pub last_ttft_ms: Option<u64>,
    pub last_completion_tokens: u64,
    pub last_measured_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerStatus {
    pub running: bool,
    pub backend: ActiveServerBackend,
    pub model_id: Option<String>,
    pub model_name: Option<String>,
    pub endpoint_url: Option<String>,
    pub port: u16,
    pub ctx_size: u32,
    pub gpu_layers: i32,
    pub expose_local_api: bool,
    pub api_token_required: bool,
    pub pid: Option<u32>,
    pub started_at: Option<DateTime<Utc>>,
    pub last_active_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub loaded_models: Vec<String>,
    #[serde(default)]
    pub vram_bytes: u64,
    #[serde(default)]
    pub has_mmproj: bool,
    #[serde(default)]
    pub recent_logs: Vec<String>,
    #[serde(default)]
    pub last_error: Option<String>,
    #[serde(default)]
    pub kv_cache_type: String,
    #[serde(default)]
    pub telemetry: LocalInferenceTelemetry,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GitHubRelease {
    pub(crate) tag_name: String,
    pub(crate) assets: Vec<GitHubAsset>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct GitHubAsset {
    pub(crate) name: String,
    pub(crate) browser_download_url: String,
    #[serde(default)]
    pub(crate) digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SelectedLlamaAsset {
    pub(crate) name: String,
    pub(crate) url: String,
    pub(crate) expected_sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagsResp {
    models: Option<Vec<OllamaTagModel>>,
}

#[derive(Debug, Deserialize)]
struct OllamaTagModel {
    name: String,
}

pub(crate) const MAX_SERVER_LOG_LINES: usize = 40;

fn truncate_chars_with_ellipsis(s: &str, max_chars: usize) -> String {
    for (count, (idx, _)) in s.char_indices().enumerate() {
        if count == max_chars {
            return format!("{}…", s[..idx].trim_end());
        }
    }
    s.to_string()
}

pub fn push_server_log_line(buf: &mut VecDeque<String>, raw_line: &str) {
    let cleaned = raw_line.trim_end_matches(&['\r', '\n'][..]).trim_end();
    if cleaned.trim().is_empty() {
        return;
    }
    let line = truncate_chars_with_ellipsis(cleaned, 320);
    while buf.len() >= MAX_SERVER_LOG_LINES {
        buf.pop_front();
    }
    buf.push_back(line);
}

pub fn summarize_recent_server_logs(lines: &[String]) -> Option<String> {
    if lines.is_empty() {
        return None;
    }
    const ERROR_KEYWORDS: [&str; 14] = [
        "error",
        "failed",
        "oom",
        "out of memory",
        "alloc",
        "cuda",
        "vulkan",
        "invalid",
        "cannot",
        "fatal",
        "unable",
        "unknown",
        "ggml_assert",
        "not enough",
    ];
    let error_matches: Vec<&String> = lines
        .iter()
        .filter(|line| {
            let low = line.to_ascii_lowercase();
            ERROR_KEYWORDS.iter().any(|kw| low.contains(kw))
        })
        .collect();
    let chosen: Vec<&str> = if !error_matches.is_empty() {
        error_matches
            .iter()
            .rev()
            .take(3)
            .rev()
            .map(|s| s.as_str())
            .collect()
    } else {
        lines
            .iter()
            .rev()
            .take(3)
            .rev()
            .map(|s| s.as_str())
            .collect()
    };
    let joined = chosen.join(" | ");
    if joined.trim().is_empty() {
        None
    } else {
        Some(truncate_chars_with_ellipsis(&joined, 320))
    }
}

pub struct ServerManager {
    engines_dir: PathBuf,
    install_state: Arc<RwLock<(EngineStatusKind, String, f64)>>,
    running: Arc<RwLock<Option<ManagedProcess>>>,
    recent_logs: Arc<RwLock<VecDeque<String>>>,
    last_error: Arc<RwLock<Option<String>>>,
    telemetry: Arc<RwLock<LocalInferenceTelemetry>>,
}

struct ManagedProcess {
    backend: ActiveServerBackend,
    child: Option<Child>,
    #[cfg(windows)]
    _job_guard: Option<win_proc::WinJobGuard>,
    model_id: String,
    model_name: String,
    endpoint_url: String,
    port: u16,
    ctx_size: u32,
    gpu_layers: i32,
    kv_cache_type: String,
    expose_local_api: bool,
    ephemeral_token: Option<String>,
    has_mmproj: bool,
    started_at: DateTime<Utc>,
    last_active_at: DateTime<Utc>,
}

#[cfg(windows)]
mod win_proc {
    use std::collections::HashSet;
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::path::Path;
    use std::ptr;

    const JOB_OBJECT_EXTENDED_LIMIT_INFO: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const PROCESS_ALL_ACCESS: u32 = 0x001F_0FFF;
    const PROCESS_TERMINATE: u32 = 0x0001;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const INVALID_HANDLE_VALUE: isize = -1;

    #[repr(C)]
    struct JobObjectBasicLimitInformation {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    struct IoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    struct JobObjectExtendedLimitInformation {
        basic_limit_information: JobObjectBasicLimitInformation,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CreateJobObjectW(lp_job_attributes: *const c_void, lp_name: *const u16) -> isize;
        fn SetInformationJobObject(
            h_job: isize,
            job_object_info_class: i32,
            lp_job_object_info: *const c_void,
            cb_job_object_info_length: u32,
        ) -> i32;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: i32, dw_process_id: u32) -> isize;
        fn AssignProcessToJobObject(h_job: isize, h_process: isize) -> i32;
        fn CloseHandle(h_object: isize) -> i32;
        fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> isize;
        fn Process32FirstW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(h_snapshot: isize, lppe: *mut ProcessEntry32W) -> i32;
        fn QueryFullProcessImageNameW(
            h_process: isize,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> i32;
        fn TerminateProcess(h_process: isize, u_exit_code: u32) -> i32;
    }

    pub struct WinJobGuard(isize);
    unsafe impl Send for WinJobGuard {}
    unsafe impl Sync for WinJobGuard {}

    impl WinJobGuard {
        pub fn attach_pid(pid: u32) -> Option<Self> {
            unsafe {
                let job = CreateJobObjectW(ptr::null(), ptr::null());
                if job == 0 {
                    return None;
                }
                let mut info: JobObjectExtendedLimitInformation = zeroed();
                info.basic_limit_information.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                if SetInformationJobObject(
                    job,
                    JOB_OBJECT_EXTENDED_LIMIT_INFO,
                    (&info as *const JobObjectExtendedLimitInformation) as *const c_void,
                    size_of::<JobObjectExtendedLimitInformation>() as u32,
                ) == 0
                {
                    CloseHandle(job);
                    return None;
                }
                let proc_h = OpenProcess(PROCESS_ALL_ACCESS, 0, pid);
                if proc_h == 0 {
                    CloseHandle(job);
                    return None;
                }
                let ok = AssignProcessToJobObject(job, proc_h);
                CloseHandle(proc_h);
                if ok == 0 {
                    CloseHandle(job);
                    return None;
                }
                Some(Self(job))
            }
        }
    }

    impl Drop for WinJobGuard {
        fn drop(&mut self) {
            if self.0 != 0 {
                unsafe {
                    CloseHandle(self.0);
                }
                self.0 = 0;
            }
        }
    }

    /// Reaps any orphaned Cinder-managed `llama-server.exe` processes whose parent PID is dead
    /// so crashed/restarted sessions never accumulate multiple GPU-saturating copies in VRAM.
    pub fn reap_orphaned_llama_servers(managed_bin: &Path) -> usize {
        let target_norm = managed_bin
            .to_string_lossy()
            .replace('/', "\\")
            .to_ascii_lowercase();
        let my_pid = std::process::id();
        let mut live_pids: HashSet<u32> = HashSet::new();
        let mut candidates: Vec<(u32, u32)> = Vec::new();

        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == 0 || snap == INVALID_HANDLE_VALUE {
                return 0;
            }
            let mut entry: ProcessEntry32W = zeroed();
            entry.dw_size = size_of::<ProcessEntry32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    live_pids.insert(entry.th32_process_id);
                    let nul = entry
                        .sz_exe_file
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.sz_exe_file.len());
                    let exe = String::from_utf16_lossy(&entry.sz_exe_file[..nul]);
                    if exe.eq_ignore_ascii_case("llama-server.exe") {
                        candidates.push((entry.th32_process_id, entry.th32_parent_process_id));
                    }
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);

            let mut reaped = 0usize;
            for (pid, ppid) in candidates {
                if ppid == my_pid || live_pids.contains(&ppid) {
                    continue;
                }
                let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, 0, pid);
                if h == 0 {
                    continue;
                }
                let mut buf = [0u16; 1024];
                let mut len = buf.len() as u32;
                let matches_managed = if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0
                {
                    let img = String::from_utf16_lossy(&buf[..len as usize]).to_ascii_lowercase();
                    img == target_norm || img.ends_with("\\cinder\\engines\\llama-cpp\\llama-server.exe")
                } else {
                    false
                };
                if matches_managed && TerminateProcess(h, 1) != 0 {
                    reaped += 1;
                    tracing::warn!(
                        pid,
                        dead_parent_pid = ppid,
                        "Reaped orphaned Cinder llama-server.exe to free VRAM"
                    );
                }
                CloseHandle(h);
            }
            reaped
        }
    }
}

impl ServerManager {
    pub fn new(engines_dir: PathBuf) -> Self {
        Self {
            engines_dir,
            install_state: Arc::new(RwLock::new((
                EngineStatusKind::NotInstalled,
                "Ready".into(),
                0.0,
            ))),
            running: Arc::new(RwLock::new(None)),
            recent_logs: Arc::new(RwLock::new(VecDeque::with_capacity(MAX_SERVER_LOG_LINES))),
            last_error: Arc::new(RwLock::new(None)),
            telemetry: Arc::new(RwLock::new(LocalInferenceTelemetry::default())),
        }
    }

    pub async fn record_telemetry(&self, telemetry: LocalInferenceTelemetry) {
        *self.telemetry.write().await = telemetry;
    }

    pub async fn record_live_metrics(
        &self,
        tokens_per_sec: Option<f64>,
        ttft_ms: Option<u64>,
        completion_tokens: u64,
    ) {
        let mut guard = self.telemetry.write().await;
        guard.last_tokens_per_sec = tokens_per_sec;
        guard.last_ttft_ms = ttft_ms;
        guard.last_completion_tokens = completion_tokens;
        guard.last_measured_at = Some(Utc::now());
    }

    pub fn llama_server_binary(&self) -> PathBuf {
        let dir = self.engines_dir.join("llama-cpp");
        if cfg!(windows) {
            dir.join("llama-server.exe")
        } else {
            dir.join("llama-server")
        }
    }

    pub async fn engine_status(&self, gate: &NetworkGate) -> EngineStatus {
        let bin = self.llama_server_binary();
        let installed = bin.exists();
        let (mut kind, msg, pct) = self.install_state.read().await.clone();
        if installed && kind == EngineStatusKind::NotInstalled {
            kind = EngineStatusKind::Installed;
        }

        // Probe local loopback Ollama only if port 11434 is actually listening (avoids 450ms timeout & audit spam)
        let mut ollama_detected = false;
        let mut ollama_models = Vec::new();
        let port_open = tokio::time::timeout(
            std::time::Duration::from_millis(60),
            tokio::net::TcpStream::connect(("127.0.0.1", 11434)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false);
        if port_open {
            if let Ok(req) =
                gate.request(Method::GET, "http://127.0.0.1:11434/api/tags", "ollama_probe")
            {
                if let Ok(Ok(ok_resp)) =
                    tokio::time::timeout(std::time::Duration::from_millis(450), req.send()).await
                {
                    if ok_resp.status().is_success() {
                        ollama_detected = true;
                        if let Ok(parsed) = ok_resp.json::<OllamaTagsResp>().await {
                            ollama_models = parsed
                                .models
                                .unwrap_or_default()
                                .into_iter()
                                .map(|m| m.name)
                                .collect();
                        }
                    }
                }
            }
        }

        EngineStatus {
            llama_server_installed: installed,
            llama_server_path: if installed {
                Some(bin.to_string_lossy().to_string())
            } else {
                None
            },
            install_status: kind,
            install_message: msg,
            install_progress_pct: pct,
            ollama_loopback_detected: ollama_detected,
            ollama_models,
        }
    }

    pub async fn install_llama_server(
        &self,
        gate: Arc<NetworkGate>,
        backend_preference: &str,
    ) -> anyhow::Result<String> {
        {
            let mut st = self.install_state.write().await;
            *st = (
                EngineStatusKind::Installing,
                "Querying official ggml-org/llama.cpp releases...".into(),
                5.0,
            );
        }

        let res = self.do_install_llama_server(&gate, backend_preference).await;
        match &res {
            Ok(msg) => {
                let mut st = self.install_state.write().await;
                *st = (EngineStatusKind::Installed, msg.clone(), 100.0);
            }
            Err(e) => {
                let mut st = self.install_state.write().await;
                *st = (
                    EngineStatusKind::NotInstalled,
                    format!("Install failed: {e}"),
                    0.0,
                );
            }
        }
        res
    }

    async fn do_install_llama_server(
        &self,
        gate: &NetworkGate,
        backend_preference: &str,
    ) -> anyhow::Result<String> {
        let mut checked_tags: Vec<String> = Vec::new();
        let mut chosen: Option<(String, Vec<SelectedLlamaAsset>, Option<String>)> = None;

        // GitHub `/releases/latest` now points to a placeholder `v1.0.0` release whose only
        // asset is `nightly-tag.txt`; scan recent releases for the newest matching binary build.
        let list_url = "https://api.github.com/repos/ggml-org/llama.cpp/releases?per_page=10";
        let list_resp = gate
            .request(Method::GET, list_url, "engine_install")?
            .header("Accept", "application/vnd.github+json")
            .header("User-Agent", "cinder-ide")
            .send()
            .await?;

        if list_resp.status().is_success() {
            let releases: Vec<GitHubRelease> = list_resp.json().await?;
            checked_tags.extend(releases.iter().map(|r| r.tag_name.clone()));
            chosen = pick_release_assets(&releases, backend_preference);
        }

        if chosen.is_none() {
            let latest_url = "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest";
            let latest_resp = gate
                .request(Method::GET, latest_url, "engine_install")?
                .header("Accept", "application/vnd.github+json")
                .header("User-Agent", "cinder-ide")
                .send()
                .await?;
            if !latest_resp.status().is_success() {
                anyhow::bail!("GitHub release lookup failed: HTTP {}", latest_resp.status());
            }
            let release: GitHubRelease = latest_resp.json().await?;
            if !checked_tags.contains(&release.tag_name) {
                checked_tags.push(release.tag_name.clone());
            }
            let assets = select_llama_assets(&release.assets, backend_preference);
            if !assets.is_empty() {
                let manifest_url = find_checksum_manifest_url(&release.assets);
                chosen = Some((release.tag_name, assets, manifest_url));
            }
        }

        let Some((release_tag, mut selected_assets, manifest_url)) = chosen else {
            anyhow::bail!(
                "No compatible llama.cpp prebuilt archive found in recent releases ({}) for OS={} ARCH={} (backend={})",
                checked_tags.join(", "),
                std::env::consts::OS,
                std::env::consts::ARCH,
                backend_preference
            );
        };

        if selected_assets.iter().any(|a| a.expected_sha256.is_none()) {
            if let Some(ref m_url) = manifest_url {
                if let Ok(req) = gate.request(Method::GET, m_url, "engine_install_checksums") {
                    if let Ok(m_resp) = req.header("User-Agent", "cinder-ide").send().await {
                        if m_resp.status().is_success() {
                            if let Ok(manifest_txt) = m_resp.text().await {
                                for asset in &mut selected_assets {
                                    if asset.expected_sha256.is_none() {
                                        asset.expected_sha256 =
                                            parse_checksum_manifest_for_file(&manifest_txt, &asset.name);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        for asset in &selected_assets {
            if asset.expected_sha256.is_none() {
                anyhow::bail!(
                    "Refusing to install unverified llama.cpp asset '{}' without a SHA-256 digest.",
                    asset.name
                );
            }
        }

        let target_dir = self.engines_dir.join("llama-cpp");
        std::fs::create_dir_all(&target_dir)?;

        let total_assets = selected_assets.len();
        for (idx, asset) in selected_assets.iter().enumerate() {
            let name = &asset.name;
            let url = &asset.url;
            let expected_sha = asset.expected_sha256.as_deref().ok_or_else(|| {
                anyhow::anyhow!("Missing SHA-256 digest for '{}'", asset.name)
            })?;
            {
                let mut st = self.install_state.write().await;
                *st = (
                    EngineStatusKind::Installing,
                    format!("Downloading {name} ({}/{total_assets})...", idx + 1),
                    15.0 + (idx as f64 / total_assets.max(1) as f64) * 70.0,
                );
            }
            let dl_resp = gate
                .download_request(Method::GET, url, "engine_install")?
                .header("User-Agent", "cinder-ide")
                .send()
                .await?;
            if !dl_resp.status().is_success() {
                anyhow::bail!("Failed downloading {name}: HTTP {}", dl_resp.status());
            }

            let total_bytes = dl_resp.content_length();
            let part_path = target_dir.join(format!("{name}.part"));
            let zip_path = target_dir.join(name);
            let mut file = tokio::fs::File::create(&part_path).await?;
            let mut stream = dl_resp.bytes_stream();
            let mut hasher = Sha256::new();
            let mut downloaded: u64 = 0;
            let mut last_reported: u64 = 0;

            while let Some(chunk_res) = stream.next().await {
                let chunk = chunk_res?;
                hasher.update(&chunk);
                file.write_all(&chunk).await?;
                downloaded += chunk.len() as u64;
                if downloaded.saturating_sub(last_reported) >= 512 * 1024
                    || total_bytes.map(|t| downloaded >= t).unwrap_or(false)
                {
                    last_reported = downloaded;
                    let mb_done = downloaded as f64 / (1024.0 * 1024.0);
                    let frac = total_bytes
                        .filter(|&t| t > 0)
                        .map(|t| (downloaded as f64 / t as f64).clamp(0.0, 1.0))
                        .unwrap_or(0.5);
                    let pct =
                        15.0 + ((idx as f64 + frac) / total_assets.max(1) as f64) * 70.0;
                    let msg = if let Some(tot) = total_bytes.filter(|&t| t > 0) {
                        let mb_tot = tot as f64 / (1024.0 * 1024.0);
                        format!(
                            "Downloading {name} ({}/{total_assets}) — {mb_done:.1} / {mb_tot:.1} MB",
                            idx + 1
                        )
                    } else {
                        format!(
                            "Downloading {name} ({}/{total_assets}) — {mb_done:.1} MB",
                            idx + 1
                        )
                    };
                    let mut st = self.install_state.write().await;
                    *st = (EngineStatusKind::Installing, msg, pct);
                }
            }
            file.flush().await?;
            drop(file);

            let computed_sha = hex::encode(hasher.finalize());
            if !computed_sha.eq_ignore_ascii_case(expected_sha) {
                let _ = tokio::fs::remove_file(&part_path).await;
                anyhow::bail!(
                    "SHA-256 verification failed for {name}: expected {expected_sha}, got {computed_sha}"
                );
            }
            if zip_path.exists() {
                let _ = tokio::fs::remove_file(&zip_path).await;
            }
            tokio::fs::rename(&part_path, &zip_path).await?;

            {
                let mut st = self.install_state.write().await;
                *st = (
                    EngineStatusKind::Installing,
                    format!("Verifying & extracting {name}..."),
                    86.0 + (idx as f64 / total_assets.max(1) as f64) * 10.0,
                );
            }

            let target_clone = target_dir.clone();
            let archive_clone = zip_path.clone();
            tokio::task::spawn_blocking(move || {
                extract_archive_flattened(&archive_clone, &target_clone)
            })
            .await??;
            let _ = std::fs::remove_file(&zip_path);
        }

        let bin = self.llama_server_binary();
        if !bin.exists() {
            anyhow::bail!(
                "Archive extracted, but {} was not found in {}",
                bin.file_name().unwrap_or_default().to_string_lossy(),
                target_dir.display()
            );
        }

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&bin)?.permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&bin, perms)?;
        }

        Ok(format!(
            "Installed llama.cpp {} ({})",
            release_tag,
            bin.display()
        ))
    }

    pub async fn server_status(&self) -> ServerStatus {
        let mut guard = self.running.write().await;
        if let Some(proc) = guard.as_mut() {
            if let Some(child) = proc.child.as_mut() {
                if let Ok(Some(exit)) = child.try_wait() {
                    let logs_snapshot: Vec<String> =
                        self.recent_logs.read().await.iter().cloned().collect();
                    let exit_desc = exit.to_string();
                    let err_msg = match summarize_recent_server_logs(&logs_snapshot) {
                        Some(tail) => {
                            format!("llama-server exited unexpectedly ({exit_desc}): {tail}")
                        }
                        None => format!("llama-server exited unexpectedly ({exit_desc})"),
                    };
                    *self.last_error.write().await = Some(err_msg.clone());
                    *guard = None;
                    return ServerStatus {
                        running: false,
                        backend: ActiveServerBackend::None,
                        model_id: None,
                        model_name: None,
                        endpoint_url: None,
                        port: 0,
                        ctx_size: 0,
                        gpu_layers: 0,
                        expose_local_api: false,
                        api_token_required: false,
                        pid: None,
                        started_at: None,
                        last_active_at: None,
                        loaded_models: Vec::new(),
                        vram_bytes: 0,
                        has_mmproj: false,
                        recent_logs: logs_snapshot,
                        last_error: Some(err_msg),
                        kv_cache_type: String::new(),
                        telemetry: self.telemetry.read().await.clone(),
                    };
                }
            }
            let recent_logs: Vec<String> =
                self.recent_logs.read().await.iter().cloned().collect();
            let last_error = self.last_error.read().await.clone();
            let telemetry = self.telemetry.read().await.clone();
            return ServerStatus {
                running: true,
                backend: proc.backend,
                model_id: Some(proc.model_id.clone()),
                model_name: Some(proc.model_name.clone()),
                endpoint_url: Some(proc.endpoint_url.clone()),
                port: proc.port,
                ctx_size: proc.ctx_size,
                gpu_layers: proc.gpu_layers,
                expose_local_api: proc.expose_local_api,
                api_token_required: proc.ephemeral_token.is_some(),
                pid: proc.child.as_ref().and_then(|c| c.id()),
                started_at: Some(proc.started_at),
                last_active_at: Some(proc.last_active_at),
                loaded_models: vec![proc.model_name.clone()],
                vram_bytes: 0,
                has_mmproj: proc.has_mmproj,
                recent_logs,
                last_error,
                kv_cache_type: proc.kv_cache_type.clone(),
                telemetry,
            };
        }

        let recent_logs: Vec<String> = self.recent_logs.read().await.iter().cloned().collect();
        let last_error = self.last_error.read().await.clone();
        let telemetry = self.telemetry.read().await.clone();
        ServerStatus {
            running: false,
            backend: ActiveServerBackend::None,
            model_id: None,
            model_name: None,
            endpoint_url: None,
            port: 0,
            ctx_size: 0,
            gpu_layers: 0,
            expose_local_api: false,
            api_token_required: false,
            pid: None,
            started_at: None,
            last_active_at: None,
            loaded_models: Vec::new(),
            vram_bytes: 0,
            has_mmproj: false,
            recent_logs,
            last_error,
            kv_cache_type: String::new(),
            telemetry,
        }
    }

    async fn probe_ollama_ps(&self, gate: &NetworkGate) -> Vec<(String, u64)> {
        let port_open = tokio::time::timeout(
            std::time::Duration::from_millis(60),
            tokio::net::TcpStream::connect(("127.0.0.1", 11434)),
        )
        .await
        .map(|r| r.is_ok())
        .unwrap_or(false);
        if !port_open {
            return Vec::new();
        }
        let Ok(req) = gate.request(Method::GET, "http://127.0.0.1:11434/api/ps", "ollama_ps") else {
            return Vec::new();
        };
        let Ok(resp) = req.timeout(std::time::Duration::from_millis(500)).send().await else {
            return Vec::new();
        };
        if !resp.status().is_success() {
            return Vec::new();
        }
        #[derive(Deserialize)]
        struct PsResp {
            models: Option<Vec<PsModel>>,
        }
        #[derive(Deserialize)]
        struct PsModel {
            name: Option<String>,
            model: Option<String>,
            size_vram: Option<u64>,
            size: Option<u64>,
        }
        let Ok(parsed) = resp.json::<PsResp>().await else {
            return Vec::new();
        };
        parsed
            .models
            .unwrap_or_default()
            .into_iter()
            .filter_map(|m| {
                let name = m.name.or(m.model)?;
                if name.trim().is_empty() {
                    return None;
                }
                let bytes = m.size_vram.or(m.size).unwrap_or(0);
                Some((name, bytes))
            })
            .collect()
    }

    /// Server status enriched with live Ollama `/api/ps` resident model inspection (loopback only).
    pub async fn server_status_with_probe(&self, gate: &NetworkGate) -> ServerStatus {
        let mut st = self.server_status().await;
        let ps = self.probe_ollama_ps(gate).await;
        if ps.is_empty() {
            return st;
        }
        let vram_bytes: u64 = ps.iter().map(|(_, b)| *b).sum();
        let ps_names: Vec<String> = ps.into_iter().map(|(n, _)| n).collect();
        if st.running {
            for n in ps_names {
                if !st.loaded_models.contains(&n) {
                    st.loaded_models.push(n);
                }
            }
            st.vram_bytes = vram_bytes;
        } else {
            st.running = true;
            st.backend = ActiveServerBackend::OllamaLoopback;
            st.model_name = Some(ps_names.join(", "));
            st.endpoint_url = Some("http://127.0.0.1:11434".to_string());
            st.port = 11434;
            st.loaded_models = ps_names;
            st.vram_bytes = vram_bytes;
        }
        st
    }

    pub async fn active_endpoint_and_token(&self) -> Option<(ActiveServerBackend, String, Option<String>, String)> {
        let mut guard = self.running.write().await;
        if let Some(proc) = guard.as_mut() {
            proc.last_active_at = Utc::now();
            return Some((
                proc.backend,
                proc.endpoint_url.clone(),
                proc.ephemeral_token.clone(),
                proc.model_name.clone(),
            ));
        }
        None
    }

    pub async fn stop_server(&self) -> anyhow::Result<()> {
        let mut guard = self.running.write().await;
        if let Some(mut proc) = guard.take() {
            if let Some(mut child) = proc.child.take() {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
            }
        }
        *self.last_error.write().await = None;
        Ok(())
    }

    /// Stops any managed `llama-server` / `ollama` child AND evicts all resident Ollama models (`keep_alive: 0`).
    pub async fn stop_all_local_models(&self, gate: &NetworkGate) -> anyhow::Result<Vec<String>> {
        tracing::info!("Stopping managed local models and evicting Ollama VRAM residents");
        let mut unloaded = Vec::new();
        let managed = {
            let mut guard = self.running.write().await;
            guard.take()
        };
        #[cfg(windows)]
        {
            let bin_for_reap = self.llama_server_binary();
            let reaped = tokio::task::spawn_blocking(move || {
                win_proc::reap_orphaned_llama_servers(&bin_for_reap)
            })
            .await
            .unwrap_or(0);
            if reaped > 0 {
                unloaded.push(format!("{reaped} orphaned llama-server process(es)"));
            }
        }

        let ps = self.probe_ollama_ps(gate).await;
        for (name, _) in &ps {
            if let Ok(req) = gate.request(
                Method::POST,
                "http://127.0.0.1:11434/api/generate",
                "ollama_unload",
            ) {
                let _ = req
                    .timeout(std::time::Duration::from_secs(2))
                    .json(&serde_json::json!({ "model": name, "keep_alive": 0 }))
                    .send()
                    .await;
            }
            if !unloaded.contains(name) {
                unloaded.push(name.clone());
            }
        }

        if let Some(mut proc) = managed {
            if !proc.model_name.is_empty() && !unloaded.contains(&proc.model_name) {
                if proc.backend == ActiveServerBackend::OllamaLoopback {
                    if let Ok(req) = gate.request(
                        Method::POST,
                        "http://127.0.0.1:11434/api/generate",
                        "ollama_unload",
                    ) {
                        let _ = req
                            .timeout(std::time::Duration::from_secs(2))
                            .json(&serde_json::json!({ "model": proc.model_name, "keep_alive": 0 }))
                            .send()
                            .await;
                    }
                }
                unloaded.push(proc.model_name.clone());
            }
            if let Some(mut child) = proc.child.take() {
                let _ = child.kill().await;
                let _ = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
            }
        }

        *self.last_error.write().await = None;
        Ok(unloaded)
    }

    pub async fn start_local_model(
        &self,
        gate: &NetworkGate,
        model: &LocalModelEntry,
        requested_port: u16,
        ctx_size: u32,
        gpu_layers: i32,
        expose_local_api: bool,
    ) -> anyhow::Result<ServerStatus> {
        self.start_local_model_with_kv(
            gate,
            model,
            requested_port,
            ctx_size,
            gpu_layers,
            expose_local_api,
            KvCacheQuant::Q8_0,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_local_model_with_kv(
        &self,
        gate: &NetworkGate,
        model: &LocalModelEntry,
        requested_port: u16,
        ctx_size: u32,
        gpu_layers: i32,
        expose_local_api: bool,
        kv_quant: KvCacheQuant,
    ) -> anyhow::Result<ServerStatus> {
        self.stop_server().await?;
        self.recent_logs.write().await.clear();
        *self.last_error.write().await = None;

        let bin = self.llama_server_binary();
        if bin.exists() && model.is_valid_gguf {
            let port = find_free_loopback_port(requested_port).await;
            let token = if expose_local_api {
                None
            } else {
                Some(format!("cinder-{}", Uuid::new_v4()))
            };

            let effective_ngl = if gpu_layers >= 99 && model.vram_fit.tier != FitTier::FitsInVram {
                model.vram_fit.recommended_ngl.max(1)
            } else {
                gpu_layers
            };

            let mmproj_opt = model
                .mmproj_path
                .as_deref()
                .map(PathBuf::from)
                .filter(|p| p.is_file())
                .or_else(|| find_companion_mmproj(Path::new(&model.gguf_path)));

            #[cfg(windows)]
            {
                let bin_for_reap = bin.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    win_proc::reap_orphaned_llama_servers(&bin_for_reap)
                })
                .await;
            }
            let launch_res = spawn_and_wait_llama_server(
                gate,
                &bin,
                model,
                port,
                ctx_size,
                effective_ngl,
                kv_quant,
                token.as_deref(),
                mmproj_opt.as_deref(),
                Arc::clone(&self.recent_logs),
            )
            .await;

            let (child, has_mmproj) = match launch_res {
                Ok(child) => (child, mmproj_opt.is_some()),
                Err(first_err) if mmproj_opt.is_some() => {
                    {
                        let mut guard = self.recent_logs.write().await;
                        push_server_log_line(
                            &mut guard,
                            &format!(
                                "[cinder] Launch with --mmproj failed ({first_err}); retrying without --mmproj..."
                            ),
                        );
                    }
                    match spawn_and_wait_llama_server(
                        gate,
                        &bin,
                        model,
                        port,
                        ctx_size,
                        effective_ngl,
                        kv_quant,
                        token.as_deref(),
                        None,
                        Arc::clone(&self.recent_logs),
                    )
                    .await
                    {
                        Ok(child) => (child, false),
                        Err(err) => {
                            *self.last_error.write().await = Some(err.to_string());
                            return Err(err);
                        }
                    }
                }
                Err(e) => {
                    *self.last_error.write().await = Some(e.to_string());
                    return Err(e);
                }
            };

            let endpoint = format!("http://127.0.0.1:{port}");
            let now = Utc::now();
            #[cfg(windows)]
            let job_guard = child.id().and_then(win_proc::WinJobGuard::attach_pid);
            tracing::info!(
                model_id = %model.id,
                port = port,
                ctx_size = ctx_size,
                gpu_layers = effective_ngl,
                kv_cache = %kv_quant.as_llama_arg(),
                has_mmproj = has_mmproj,
                "Started managed llama-server"
            );
            *self.running.write().await = Some(ManagedProcess {
                backend: ActiveServerBackend::LlamaServer,
                child: Some(child),
                #[cfg(windows)]
                _job_guard: job_guard,
                model_id: model.id.clone(),
                model_name: model.name.clone(),
                endpoint_url: endpoint,
                port,
                ctx_size,
                gpu_layers: effective_ngl,
                kv_cache_type: kv_quant.as_llama_arg().to_string(),
                expose_local_api,
                ephemeral_token: token,
                has_mmproj,
                started_at: now,
                last_active_at: now,
            });

            return Ok(self.server_status().await);
        }

        // Fallback: if llama-server isn't installed yet and model is an Ollama model, connect to 127.0.0.1:11434 (auto-starting local Ollama if needed)
        if let Some(ref ollama_tag) = model.ollama_tag {
            let tags_url = "http://127.0.0.1:11434/api/tags";
            let already_up = match gate.request(Method::GET, tags_url, "local_ollama_connect") {
                Ok(req) => matches!(
                    tokio::time::timeout(std::time::Duration::from_millis(450), req.send()).await,
                    Ok(Ok(r)) if r.status().is_success()
                ),
                Err(_) => false,
            };

            let mut spawned_ollama: Option<Child> = None;
            let mut ready = already_up;

            if !already_up {
                if let Some(ollama_bin) = find_local_ollama_binary() {
                    let mut cmd = tokio::process::Command::new(&ollama_bin);
                    cmd.arg("serve")
                        .env("OLLAMA_HOST", "127.0.0.1:11434")
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null());
                    configure_no_window_tokio(&mut cmd);
                    if let Ok(child) = cmd.spawn() {
                        spawned_ollama = Some(child);
                        for _ in 0..20 {
                            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                            if let Ok(req) =
                                gate.request(Method::GET, tags_url, "local_ollama_connect")
                            {
                                if let Ok(Ok(r)) = tokio::time::timeout(
                                    std::time::Duration::from_millis(450),
                                    req.send(),
                                )
                                .await
                                {
                                    if r.status().is_success() {
                                        ready = true;
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if ready {
                let tag_l = ollama_tag.to_ascii_lowercase();
                let ollama_has_vision = tag_l.contains("vision")
                    || tag_l.contains("-vl")
                    || tag_l.contains("gemma3")
                    || tag_l.contains("gemma-3")
                    || tag_l.contains("gemma4")
                    || tag_l.contains("llava")
                    || tag_l.contains("minicpm-v")
                    || tag_l.contains("pixtral");
                let now = Utc::now();
                *self.running.write().await = Some(ManagedProcess {
                    backend: ActiveServerBackend::OllamaLoopback,
                    child: spawned_ollama,
                    #[cfg(windows)]
                    _job_guard: None,
                    model_id: model.id.clone(),
                    model_name: ollama_tag.clone(),
                    endpoint_url: "http://127.0.0.1:11434".into(),
                    port: 11434,
                    ctx_size,
                    gpu_layers,
                    kv_cache_type: "default".into(),
                    expose_local_api: true,
                    ephemeral_token: None,
                    has_mmproj: ollama_has_vision,
                    started_at: now,
                    last_active_at: now,
                });
                return Ok(self.server_status().await);
            } else if let Some(mut child) = spawned_ollama {
                let _ = child.kill().await;
            }
        }

        let msg = "llama-server is not installed yet and local Ollama did not start. Install llama-server in Settings → Local Engine & HF Hub.".to_string();
        *self.last_error.write().await = Some(msg.clone());
        anyhow::bail!("{msg}");
    }

    pub async fn check_idle_unload(&self, gate: &NetworkGate, idle_unload_minutes: u64) -> bool {
        if idle_unload_minutes == 0 {
            return false;
        }
        let should_stop = {
            let guard = self.running.read().await;
            if let Some(proc) = guard.as_ref() {
                if matches!(
                    proc.backend,
                    ActiveServerBackend::LlamaServer | ActiveServerBackend::OllamaLoopback
                ) {
                    let elapsed = (Utc::now() - proc.last_active_at).num_minutes();
                    elapsed >= idle_unload_minutes as i64
                } else {
                    false
                }
            } else {
                false
            }
        };
        if should_stop {
            let _ = self.stop_all_local_models(gate).await;
            return true;
        }
        false
    }

    pub async fn benchmark_active_server(
        &self,
        gate: &NetworkGate,
    ) -> anyhow::Result<LocalInferenceTelemetry> {
        let Some((backend, endpoint, token, model_name)) = self.active_endpoint_and_token().await else {
            anyhow::bail!("No active local model is currently running to benchmark.");
        };
        let started = std::time::Instant::now();
        let val: serde_json::Value = match backend {
            ActiveServerBackend::LlamaServer => {
                let url = format!("{endpoint}/v1/chat/completions");
                let mut req = gate
                    .request(Method::POST, &url, "local_benchmark")?
                    .json(&serde_json::json!({
                        "model": model_name,
                        "messages": [{"role": "user", "content": "Count sequentially from 1 to 20 separated by spaces."}],
                        "max_tokens": 64,
                        "temperature": 0.0,
                        "stream": false
                    }));
                if let Some(tok) = token.as_deref() {
                    req = req.bearer_auth(tok);
                }
                let resp = tokio::time::timeout(std::time::Duration::from_secs(30), req.send())
                    .await
                    .map_err(|_| anyhow::anyhow!("Benchmark request timed out after 30s"))??;
                if !resp.status().is_success() {
                    let st = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    anyhow::bail!("Local benchmark returned HTTP {st}: {body}");
                }
                resp.json().await?
            }
            ActiveServerBackend::OllamaLoopback => {
                let url = format!("{endpoint}/api/chat");
                let req = gate
                    .request(Method::POST, &url, "local_benchmark_ollama")?
                    .json(&serde_json::json!({
                        "model": model_name,
                        "messages": [{"role": "user", "content": "Count sequentially from 1 to 20 separated by spaces."}],
                        "stream": false,
                        "options": { "num_predict": 64, "temperature": 0.0 }
                    }));
                let resp = tokio::time::timeout(std::time::Duration::from_secs(30), req.send())
                    .await
                    .map_err(|_| anyhow::anyhow!("Ollama benchmark timed out after 30s"))??;
                if !resp.status().is_success() {
                    let st = resp.status();
                    let body = resp.text().await.unwrap_or_default();
                    anyhow::bail!("Ollama benchmark returned HTTP {st}: {body}");
                }
                resp.json().await?
            }
            ActiveServerBackend::None => {
                anyhow::bail!("No active local model backend.");
            }
        };

        let elapsed_ms = started.elapsed().as_millis() as u64;
        let telemetry = parse_llama_timings_telemetry(&val, elapsed_ms);
        self.record_telemetry(telemetry.clone()).await;
        Ok(telemetry)
    }
}

pub fn parse_llama_timings_telemetry(
    val: &serde_json::Value,
    elapsed_ms: u64,
) -> LocalInferenceTelemetry {
    let completion_tokens = val["usage"]["completion_tokens"]
        .as_u64()
        .or_else(|| val["timings"]["predicted_n"].as_u64())
        .or_else(|| val["eval_count"].as_u64())
        .unwrap_or(0);

    let last_tokens_per_sec = val["timings"]["predicted_per_second"]
        .as_f64()
        .or_else(|| {
            let ec = val["eval_count"].as_f64()?;
            let ed_ns = val["eval_duration"].as_f64()?;
            (ec > 0.0 && ed_ns > 0.0).then_some(ec / (ed_ns / 1_000_000_000.0))
        })
        .or_else(|| {
            (completion_tokens > 0 && elapsed_ms > 0)
                .then_some((completion_tokens as f64) / (elapsed_ms as f64 / 1000.0))
        });

    let last_prompt_tok_per_sec = val["timings"]["prompt_per_second"].as_f64().or_else(|| {
        let pe = val["prompt_eval_count"].as_f64()?;
        let pd_ns = val["prompt_eval_duration"].as_f64()?;
        (pe > 0.0 && pd_ns > 0.0).then_some(pe / (pd_ns / 1_000_000_000.0))
    });

    let last_ttft_ms = val["timings"]["prompt_ms"]
        .as_f64()
        .map(|ms| ms.round().max(0.0) as u64)
        .or_else(|| {
            val["prompt_eval_duration"]
                .as_f64()
                .map(|ns| (ns / 1_000_000.0).round().max(0.0) as u64)
        });

    LocalInferenceTelemetry {
        last_tokens_per_sec,
        last_prompt_tok_per_sec,
        last_ttft_ms,
        last_completion_tokens: completion_tokens,
        last_measured_at: Some(Utc::now()),
    }
}

pub(crate) fn find_companion_mmproj(model_path: &Path) -> Option<PathBuf> {
    let dir = model_path.parent()?;
    let stem = model_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let entries = std::fs::read_dir(dir).ok()?;
    let mut fallback: Option<PathBuf> = None;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if name.starts_with("mmproj") && name.ends_with(".gguf") {
            let family_token = stem.split('-').next().unwrap_or("");
            if !family_token.is_empty() && name.contains(family_token) {
                return Some(p);
            }
            if fallback.is_none() {
                fallback = Some(p);
            }
        }
    }
    fallback
}

#[allow(clippy::too_many_arguments)]
async fn spawn_and_wait_llama_server(
    gate: &NetworkGate,
    bin: &Path,
    model: &LocalModelEntry,
    port: u16,
    ctx_size: u32,
    effective_ngl: i32,
    kv_quant: KvCacheQuant,
    token: Option<&str>,
    mmproj_opt: Option<&Path>,
    recent_logs: Arc<RwLock<VecDeque<String>>>,
) -> anyhow::Result<Child> {
    let mut cmd = tokio::process::Command::new(bin);
    let kv_arg = kv_quant.as_llama_arg();
    cmd.args([
        "--model",
        &model.gguf_path,
        "--host",
        "127.0.0.1",
        "--port",
        &port.to_string(),
        "-c",
        &ctx_size.to_string(),
        "-ngl",
        &effective_ngl.to_string(),
        "-fa",
        "on",
        "--cache-type-k",
        kv_arg,
        "--cache-type-v",
        kv_arg,
        "--no-webui",
        "--jinja",
    ]);
    if let Some(mmproj_path) = mmproj_opt {
        cmd.args(["--mmproj", &mmproj_path.to_string_lossy()]);
    }
    if let Some(t) = token {
        cmd.args(["--api-key", t]);
    }
    if let Some(parent) = bin.parent() {
        cmd.current_dir(parent);
        #[cfg(target_os = "macos")]
        {
            let existing = std::env::var("DYLD_LIBRARY_PATH").unwrap_or_default();
            let combined = if existing.is_empty() {
                parent.to_string_lossy().to_string()
            } else {
                format!("{}:{existing}", parent.display())
            };
            cmd.env("DYLD_LIBRARY_PATH", combined);
        }
        #[cfg(target_os = "linux")]
        {
            let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            let combined = if existing.is_empty() {
                parent.to_string_lossy().to_string()
            } else {
                format!("{}:{existing}", parent.display())
            };
            cmd.env("LD_LIBRARY_PATH", combined);
        }
    }
    cmd.stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    configure_no_window_tokio(&mut cmd);

    let mut child = cmd.spawn()?;
    if let Some(stderr) = child.stderr.take() {
        let buf = Arc::clone(&recent_logs);
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut guard = buf.write().await;
                push_server_log_line(&mut guard, &line);
            }
        });
    }
    if let Some(stdout) = child.stdout.take() {
        let buf = Arc::clone(&recent_logs);
        tokio::spawn(async move {
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                let mut guard = buf.write().await;
                push_server_log_line(&mut guard, &line);
            }
        });
    }

    let health_url = format!("http://127.0.0.1:{port}/health");

    for _ in 0..120 {
        if let Ok(Some(exit)) = child.try_wait() {
            tokio::time::sleep(std::time::Duration::from_millis(60)).await;
            let logs_snapshot: Vec<String> = recent_logs.read().await.iter().cloned().collect();
            if let Some(tail) = summarize_recent_server_logs(&logs_snapshot) {
                anyhow::bail!("llama-server exited prematurely with status {exit} — {tail}");
            }
            anyhow::bail!("llama-server exited prematurely with status {exit}");
        }
        if let Ok(req) = gate.request(Method::GET, &health_url, "local_server_health") {
            if let Ok(resp) = req.send().await {
                if resp.status().is_success() {
                    return Ok(child);
                }
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }

    let _ = child.kill().await;
    tokio::time::sleep(std::time::Duration::from_millis(60)).await;
    let logs_snapshot: Vec<String> = recent_logs.read().await.iter().cloned().collect();
    if let Some(tail) = summarize_recent_server_logs(&logs_snapshot) {
        anyhow::bail!(
            "Timed out waiting for llama-server to load {} — {tail}",
            model.name
        );
    }
    anyhow::bail!("Timed out waiting for llama-server to load {}", model.name)
}

fn find_local_ollama_binary() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        if let Some(local_app) = dirs::data_local_dir() {
            let p = local_app.join("Programs").join("Ollama").join("ollama.exe");
            if p.exists() {
                return Some(p);
            }
        }
        Some(PathBuf::from("ollama.exe"))
    }
    #[cfg(not(windows))]
    {
        for candidate in [
            "/Applications/Ollama.app/Contents/Resources/ollama",
            "/opt/homebrew/bin/ollama",
            "/usr/local/bin/ollama",
            "/usr/bin/ollama",
        ] {
            if Path::new(candidate).exists() {
                return Some(PathBuf::from(candidate));
            }
        }
        Some(PathBuf::from("ollama"))
    }
}

async fn find_free_loopback_port(preferred: u16) -> u16 {
    if tokio::net::TcpListener::bind(("127.0.0.1", preferred))
        .await
        .is_ok()
    {
        return preferred;
    }
    if let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await {
        if let Ok(addr) = listener.local_addr() {
            return addr.port();
        }
    }
    preferred
}

pub(crate) fn parse_github_sha256_digest(raw: Option<&str>) -> Option<String> {
    let s = raw?.trim();
    let hex_part = s
        .strip_prefix("sha256:")
        .or_else(|| s.strip_prefix("SHA256:"))
        .unwrap_or(s)
        .trim();
    if hex_part.len() == 64 && hex_part.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(hex_part.to_ascii_lowercase())
    } else {
        None
    }
}

pub(crate) fn parse_checksum_manifest_for_file(text: &str, filename: &str) -> Option<String> {
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_ascii_whitespace();
        let Some(hash) = parts.next() else {
            continue;
        };
        let Some(name_tok) = parts.next() else {
            continue;
        };
        let clean_name = name_tok.trim_start_matches('*');
        let base_match = Path::new(clean_name)
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == filename);
        if (clean_name == filename || base_match)
            && hash.len() == 64
            && hash.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Some(hash.to_ascii_lowercase());
        }
    }
    None
}

fn find_checksum_manifest_url(assets: &[GitHubAsset]) -> Option<String> {
    assets
        .iter()
        .find(|a| {
            let low = a.name.to_ascii_lowercase();
            (low.contains("sha256sum") || (low.contains("sha256") && low.ends_with(".txt")))
                && !low.ends_with(".sig")
        })
        .map(|a| a.browser_download_url.clone())
}

fn asset_to_selected(a: &GitHubAsset) -> SelectedLlamaAsset {
    SelectedLlamaAsset {
        name: a.name.clone(),
        url: a.browser_download_url.clone(),
        expected_sha256: parse_github_sha256_digest(a.digest.as_deref()),
    }
}

pub(crate) fn pick_release_assets(
    releases: &[GitHubRelease],
    backend_preference: &str,
) -> Option<(String, Vec<SelectedLlamaAsset>, Option<String>)> {
    for rel in releases {
        let selected = select_llama_assets(&rel.assets, backend_preference);
        if !selected.is_empty() {
            return Some((
                rel.tag_name.clone(),
                selected,
                find_checksum_manifest_url(&rel.assets),
            ));
        }
    }
    None
}

fn select_llama_assets(
    assets: &[GitHubAsset],
    backend_preference: &str,
) -> Vec<SelectedLlamaAsset> {
    select_llama_assets_for(
        assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
        backend_preference,
    )
}

fn find_asset_matching_needles<'a>(
    assets: &'a [GitHubAsset],
    needles: &[&str],
) -> Option<&'a GitHubAsset> {
    for needle in needles {
        if let Some(found) = assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().contains(needle))
        {
            return Some(found);
        }
    }
    None
}

pub(crate) fn select_llama_assets_for(
    assets: &[GitHubAsset],
    os: &str,
    arch: &str,
    backend_preference: &str,
) -> Vec<SelectedLlamaAsset> {
    let mut picked = Vec::new();

    if os == "windows" {
        let want_vulkan = backend_preference.eq_ignore_ascii_case("vulkan");
        if !want_vulkan {
            let cuda_bin = assets
                .iter()
                .find(|a| {
                    let n = a.name.to_ascii_lowercase();
                    n.contains("bin-win-cuda-12") && n.ends_with("-x64.zip") && !n.starts_with("cudart")
                })
                .or_else(|| {
                    assets.iter().find(|a| {
                        let n = a.name.to_ascii_lowercase();
                        n.contains("bin-win-cuda") && n.ends_with("-x64.zip") && !n.starts_with("cudart")
                    })
                });
            let cuda_rt = assets
                .iter()
                .find(|a| {
                    let n = a.name.to_ascii_lowercase();
                    n.starts_with("cudart-llama-bin-win-cuda-12") && n.ends_with("-x64.zip")
                })
                .or_else(|| {
                    assets.iter().find(|a| {
                        let n = a.name.to_ascii_lowercase();
                        n.starts_with("cudart-llama-bin-win-cuda") && n.ends_with("-x64.zip")
                    })
                });

            if let Some(bin) = cuda_bin {
                picked.push(asset_to_selected(bin));
                if let Some(rt) = cuda_rt {
                    picked.push(asset_to_selected(rt));
                }
                return picked;
            }
        }

        if let Some(vk) = find_asset_matching_needles(assets, &["bin-win-vulkan-x64.zip"]) {
            picked.push(asset_to_selected(vk));
            return picked;
        }

        if let Some(cpu) = find_asset_matching_needles(assets, &["bin-win-cpu-x64.zip"]) {
            picked.push(asset_to_selected(cpu));
            return picked;
        }
    } else if os == "macos" {
        let needles: &[&str] = if arch == "aarch64" {
            &[
                "bin-macos-arm64.tar.gz",
                "bin-macos-arm64.tgz",
                "bin-macos-arm64.zip",
            ]
        } else {
            &[
                "bin-macos-x64.tar.gz",
                "bin-macos-x64.tgz",
                "bin-macos-x64.zip",
            ]
        };
        if let Some(a) = find_asset_matching_needles(assets, needles) {
            picked.push(asset_to_selected(a));
            return picked;
        }
    } else if os == "linux" {
        let want_vulkan = backend_preference.eq_ignore_ascii_case("vulkan");
        let found = if arch == "aarch64" {
            let vk = if want_vulkan {
                find_asset_matching_needles(
                    assets,
                    &[
                        "bin-ubuntu-vulkan-arm64.tar.gz",
                        "bin-ubuntu-vulkan-arm64.tgz",
                        "bin-ubuntu-vulkan-arm64.zip",
                    ],
                )
            } else {
                None
            };
            vk.or_else(|| {
                find_asset_matching_needles(
                    assets,
                    &[
                        "bin-ubuntu-arm64.tar.gz",
                        "bin-ubuntu-arm64.tgz",
                        "bin-ubuntu-arm64.zip",
                    ],
                )
            })
        } else {
            let vk = if want_vulkan {
                find_asset_matching_needles(
                    assets,
                    &[
                        "bin-ubuntu-vulkan-x64.tar.gz",
                        "bin-ubuntu-vulkan-x64.tgz",
                        "bin-ubuntu-vulkan-x64.zip",
                    ],
                )
            } else {
                None
            };
            vk.or_else(|| {
                find_asset_matching_needles(
                    assets,
                    &[
                        "bin-ubuntu-x64.tar.gz",
                        "bin-ubuntu-x64.tgz",
                        "bin-ubuntu-x64.zip",
                    ],
                )
            })
        };
        if let Some(a) = found {
            picked.push(asset_to_selected(a));
            return picked;
        }
    }

    picked
}

#[cfg(unix)]
fn apply_unix_runtime_perms(path: &Path, archive_mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt;
    let fname = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_exec_name = fname == "llama-server"
        || fname.ends_with(".dylib")
        || fname.contains(".dylib.")
        || fname.ends_with(".so")
        || fname.contains(".so.");
    let archive_exec = archive_mode.map(|m| (m & 0o111) != 0).unwrap_or(false);
    let target_mode = if is_exec_name || archive_exec {
        0o755
    } else {
        0o644
    };
    if let Ok(meta) = std::fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(target_mode);
        let _ = std::fs::set_permissions(path, perms);
    }
}

fn extract_archive_flattened(archive_path: &Path, dest_dir: &Path) -> anyhow::Result<()> {
    let lower = archive_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if lower.ends_with(".tar.gz") || lower.ends_with(".tgz") {
        extract_targz_flattened(archive_path, dest_dir)
    } else {
        extract_zip_flattened(archive_path, dest_dir)
    }
}

fn extract_targz_flattened(archive_path: &Path, dest_dir: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(archive_path)?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(gz);
    for entry_res in archive.entries()? {
        let mut entry = entry_res?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_dir() {
            continue;
        }
        let rel_path = entry.path()?.into_owned();
        if rel_path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            continue;
        }
        let Some(entry_name) = rel_path.file_name().map(|n| n.to_os_string()) else {
            continue;
        };
        let out_path = dest_dir.join(&entry_name);

        if entry_type.is_symlink() {
            #[cfg(unix)]
            if let Ok(Some(link_target)) = entry.link_name() {
                if let Some(target_name) = link_target.file_name() {
                    let _ = std::fs::remove_file(&out_path);
                    let _ = std::os::unix::fs::symlink(target_name, &out_path);
                }
            }
            continue;
        }

        if !entry_type.is_file() {
            continue;
        }

        #[cfg(unix)]
        let mode = entry.header().mode().ok();
        let _ = std::fs::remove_file(&out_path);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        #[cfg(unix)]
        apply_unix_runtime_perms(&out_path, mode);
    }
    Ok(())
}

fn extract_zip_flattened(zip_path: &Path, dest_dir: &Path) -> anyhow::Result<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let Some(entry_name) = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n.to_os_string()))
        else {
            continue;
        };
        #[cfg(unix)]
        let mode = entry.unix_mode();
        let out_path = dest_dir.join(entry_name);
        let _ = std::fs::remove_file(&out_path);
        let mut out_file = std::fs::File::create(&out_path)?;
        std::io::copy(&mut entry, &mut out_file)?;
        #[cfg(unix)]
        apply_unix_runtime_perms(&out_path, mode);
    }
    Ok(())
}

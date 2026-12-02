use crate::vault_scan::extract_quant_tag;
use crate::vram::{assess_vram_fit, VramFitAssessment};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use harness_net::NetworkGate;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;
use tokio::sync::{watch, RwLock};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HfModelSummary {
    pub repo_id: String,
    pub author: String,
    pub downloads: u64,
    pub likes: u64,
    pub tags: Vec<String>,
    pub last_modified: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HfGgufFile {
    pub filename: String,
    pub size_bytes: u64,
    pub sha256: Option<String>,
    pub quant: String,
    pub download_url: String,
    pub vram_fit: VramFitAssessment,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HfRepoDetails {
    pub repo_id: String,
    pub downloads: u64,
    pub likes: u64,
    pub files: Vec<HfGgufFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DownloadStatus {
    Queued,
    Downloading,
    Verifying,
    Completed,
    Paused,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    #[serde(default)]
    pub seq: u64,
    pub repo_id: String,
    pub filename: String,
    pub url: String,
    pub dest_path: String,
    pub part_path: String,
    pub expected_sha256: Option<String>,
    pub bytes_downloaded: u64,
    pub total_bytes: u64,
    pub speed_mbps: f64,
    pub status: DownloadStatus,
    pub error: Option<String>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct HfApiModelRaw {
    id: Option<String>,
    author: Option<String>,
    downloads: Option<u64>,
    likes: Option<u64>,
    tags: Option<Vec<String>>,
    #[serde(rename = "lastModified")]
    last_modified: Option<String>,
    siblings: Option<Vec<HfSiblingRaw>>,
}

#[derive(Debug, Deserialize)]
struct HfSiblingRaw {
    rfilename: String,
    size: Option<u64>,
    lfs: Option<HfLfsRaw>,
}

#[derive(Debug, Deserialize)]
struct HfLfsRaw {
    sha256: Option<String>,
    size: Option<u64>,
}

pub async fn search_hf_gguf(
    gate: &NetworkGate,
    query: &str,
    hf_token: &str,
) -> anyhow::Result<Vec<HfModelSummary>> {
    let encoded_q: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("search", query.trim())
        .append_pair("filter", "gguf")
        .append_pair("sort", "downloads")
        .append_pair("direction", "-1")
        .append_pair("limit", "15")
        .finish();
    let api_url = format!("https://huggingface.co/api/models?{encoded_q}");

    let mut req = gate.request(Method::GET, &api_url, "hf_hub_search")?;
    if !hf_token.trim().is_empty() {
        req = req.bearer_auth(hf_token.trim());
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!("Hugging Face search error {status}: {body}");
    }

    let raw: Vec<HfApiModelRaw> = resp.json().await?;
    Ok(raw
        .into_iter()
        .filter_map(|m| {
            let repo_id = m.id?;
            let author = m
                .author
                .unwrap_or_else(|| repo_id.split('/').next().unwrap_or("").to_string());
            Some(HfModelSummary {
                repo_id,
                author,
                downloads: m.downloads.unwrap_or(0),
                likes: m.likes.unwrap_or(0),
                tags: m.tags.unwrap_or_default(),
                last_modified: m.last_modified,
            })
        })
        .collect())
}

pub async fn inspect_hf_repo(
    gate: &NetworkGate,
    repo_id: &str,
    hf_token: &str,
    vram_total_mb: u64,
    ctx_size: u32,
) -> anyhow::Result<HfRepoDetails> {
    let clean_repo = repo_id.trim().trim_matches('/');
    let api_url = format!("https://huggingface.co/api/models/{clean_repo}?blobs=true");

    let mut req = gate.request(Method::GET, &api_url, "hf_repo_inspect")?;
    if !hf_token.trim().is_empty() {
        req = req.bearer_auth(hf_token.trim());
    }
    let resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let body = resp.text().await.unwrap_or_default();
        anyhow::bail!("Hugging Face repo inspect error {status}: {body}");
    }

    let raw: HfApiModelRaw = resp.json().await?;
    let mut files = Vec::new();
    for s in raw.siblings.unwrap_or_default() {
        if !s.rfilename.to_ascii_lowercase().ends_with(".gguf") {
            continue;
        }
        let size_bytes = s
            .lfs
            .as_ref()
            .and_then(|l| l.size)
            .or(s.size)
            .unwrap_or(0);
        let sha256 = s.lfs.and_then(|l| l.sha256);
        let quant = extract_quant_tag(&s.rfilename);
        let download_url = format!(
            "https://huggingface.co/{clean_repo}/resolve/main/{}",
            s.rfilename
        );
        let vram_fit = assess_vram_fit(size_bytes, ctx_size, vram_total_mb);

        files.push(HfGgufFile {
            filename: s.rfilename,
            size_bytes,
            sha256,
            quant,
            download_url,
            vram_fit,
        });
    }

    files.sort_by_key(|f| f.size_bytes);
    Ok(HfRepoDetails {
        repo_id: clean_repo.to_string(),
        downloads: raw.downloads.unwrap_or(0),
        likes: raw.likes.unwrap_or(0),
        files,
    })
}

pub(crate) type DownloadCancelMap = Arc<RwLock<HashMap<String, (u64, watch::Sender<bool>)>>>;

pub struct DownloadManager {
    pub(crate) jobs: Arc<RwLock<HashMap<String, DownloadJob>>>,
    pub(crate) cancels: DownloadCancelMap,
    pub(crate) generations: Arc<RwLock<HashMap<String, u64>>>,
    next_seq: AtomicU64,
    next_gen: AtomicU64,
}

impl Default for DownloadManager {
    fn default() -> Self {
        Self::new()
    }
}

impl DownloadManager {
    pub fn new() -> Self {
        Self {
            jobs: Arc::new(RwLock::new(HashMap::new())),
            cancels: Arc::new(RwLock::new(HashMap::new())),
            generations: Arc::new(RwLock::new(HashMap::new())),
            next_seq: AtomicU64::new(1),
            next_gen: AtomicU64::new(1),
        }
    }

    pub async fn list_jobs(&self) -> Vec<DownloadJob> {
        let guard = self.jobs.read().await;
        let mut list: Vec<DownloadJob> = guard.values().cloned().collect();
        // Fixed insertion slot ordering so concurrent downloads never swap positions in the UI.
        list.sort_by(|a, b| a.seq.cmp(&b.seq).then_with(|| a.id.cmp(&b.id)));
        list
    }

    pub async fn pause_job(&self, id: &str) -> bool {
        if let Some((_, tx)) = self.cancels.write().await.remove(id) {
            let _ = tx.send(true);
            let mut guard = self.jobs.write().await;
            if let Some(j) = guard.get_mut(id) {
                if matches!(j.status, DownloadStatus::Queued | DownloadStatus::Downloading) {
                    j.status = DownloadStatus::Paused;
                    j.speed_mbps = 0.0;
                    j.updated_at = Utc::now();
                }
            }
            return true;
        }
        false
    }

    pub async fn cancel_job(&self, id: &str) -> bool {
        if let Some((_, tx)) = self.cancels.write().await.remove(id) {
            let _ = tx.send(true);
        }
        self.generations.write().await.remove(id);
        let removed = self.jobs.write().await.remove(id);
        if let Some(job) = removed {
            let _ = std::fs::remove_file(&job.part_path);
            return true;
        }
        false
    }

    pub async fn resume_job(
        &self,
        id: &str,
        gate: Arc<NetworkGate>,
        hf_token: String,
    ) -> anyhow::Result<DownloadJob> {
        if self.cancels.read().await.contains_key(id) {
            if let Some(existing) = self.jobs.read().await.get(id).cloned() {
                return Ok(existing);
            }
        }

        let job = {
            let mut guard = self.jobs.write().await;
            let Some(j) = guard.get_mut(id) else {
                anyhow::bail!("Download job not found.");
            };
            let _ = gate.download_request(Method::GET, &j.url, "hf_download")?;
            let existing_bytes = Path::new(&j.part_path)
                .metadata()
                .map(|m| m.len())
                .unwrap_or(j.bytes_downloaded);
            j.bytes_downloaded = existing_bytes;
            j.speed_mbps = 0.0;
            j.status = DownloadStatus::Queued;
            j.error = None;
            j.updated_at = Utc::now();
            j.clone()
        };

        self.spawn_download_task(job.clone(), gate, hf_token).await;
        Ok(job)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn start_hf_download(
        &self,
        gate: Arc<NetworkGate>,
        vault_dir: PathBuf,
        repo_id: String,
        filename: String,
        expected_sha256: Option<String>,
        expected_size: Option<u64>,
        hf_token: String,
    ) -> anyhow::Result<DownloadJob> {
        std::fs::create_dir_all(&vault_dir)?;

        let safe_filename = Path::new(&filename)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("model.gguf")
            .to_string();

        let dest_path = vault_dir.join(&safe_filename);
        let part_path = vault_dir.join(format!("{safe_filename}.part"));
        let clean_repo = repo_id.trim().trim_matches('/').to_string();
        let url = format!("https://huggingface.co/{clean_repo}/resolve/main/{filename}");

        // Validate network gate eagerly so StrictLocal fails immediately before spawning background task.
        let _ = gate.download_request(Method::GET, &url, "hf_download")?;

        // Reuse the existing slot if this repo/file is already tracked.
        let existing_slot = {
            let guard = self.jobs.read().await;
            guard
                .values()
                .find(|j| j.repo_id == clean_repo && j.filename == safe_filename)
                .map(|j| (j.id.clone(), j.seq))
        };
        if let Some((ref old_id, _)) = existing_slot {
            if let Some((_, tx)) = self.cancels.write().await.remove(old_id) {
                let _ = tx.send(true);
            }
        }

        let (job_id, seq) = existing_slot.unwrap_or_else(|| {
            (
                Uuid::new_v4().to_string(),
                self.next_seq.fetch_add(1, Ordering::Relaxed),
            )
        });

        let existing_bytes = part_path.metadata().map(|m| m.len()).unwrap_or(0);
        let job = DownloadJob {
            id: job_id.clone(),
            seq,
            repo_id: clean_repo,
            filename: safe_filename,
            url: url.clone(),
            dest_path: dest_path.to_string_lossy().to_string(),
            part_path: part_path.to_string_lossy().to_string(),
            expected_sha256: expected_sha256.clone(),
            bytes_downloaded: existing_bytes,
            total_bytes: expected_size.unwrap_or(0),
            speed_mbps: 0.0,
            status: DownloadStatus::Queued,
            error: None,
            updated_at: Utc::now(),
        };

        self.jobs.write().await.insert(job_id.clone(), job.clone());
        self.spawn_download_task(job.clone(), gate, hf_token).await;

        Ok(job)
    }

    async fn spawn_download_task(
        &self,
        job: DownloadJob,
        gate: Arc<NetworkGate>,
        hf_token: String,
    ) {
        let my_gen = self.next_gen.fetch_add(1, Ordering::Relaxed);
        let (cancel_tx, mut cancel_rx) = watch::channel(false);
        self.generations
            .write()
            .await
            .insert(job.id.clone(), my_gen);
        self.cancels
            .write()
            .await
            .insert(job.id.clone(), (my_gen, cancel_tx));

        let jobs_ref = Arc::clone(&self.jobs);
        let cancels_ref = Arc::clone(&self.cancels);
        let generations_ref = Arc::clone(&self.generations);
        let job_id_bg = job.id.clone();
        let url = job.url;
        let part_path = PathBuf::from(&job.part_path);
        let dest_path = PathBuf::from(&job.dest_path);
        let expected_sha256 = job.expected_sha256;

        tokio::spawn(async move {
            let res = run_resumable_download(
                &gate,
                &jobs_ref,
                &job_id_bg,
                &url,
                &part_path,
                &dest_path,
                expected_sha256.as_deref(),
                &hf_token,
                &mut cancel_rx,
            )
            .await;

            finish_download_task(
                &jobs_ref,
                &cancels_ref,
                &generations_ref,
                &job_id_bg,
                my_gen,
                &part_path,
                res,
            )
            .await;
        });
    }
}

pub(crate) async fn finish_download_task(
    jobs_ref: &Arc<RwLock<HashMap<String, DownloadJob>>>,
    cancels_ref: &DownloadCancelMap,
    generations_ref: &Arc<RwLock<HashMap<String, u64>>>,
    job_id: &str,
    my_gen: u64,
    part_path: &Path,
    res: anyhow::Result<DownloadOutcome>,
) {
    let current_gen = generations_ref.read().await.get(job_id).copied();
    if current_gen.is_none() {
        // Cancelled/removed while handle was open: delete partial file after file dropped.
        let _ = tokio::fs::remove_file(part_path).await;
        return;
    }
    if current_gen != Some(my_gen) {
        // Superseded by a newer resume/restart task; never overwrite newer state or strip its cancel handle.
        return;
    }

    {
        let mut jobs = jobs_ref.write().await;
        if let Some(j) = jobs.get_mut(job_id) {
            j.updated_at = Utc::now();
            match res {
                Ok(DownloadOutcome::Completed) => {
                    j.status = DownloadStatus::Completed;
                    j.speed_mbps = 0.0;
                }
                Ok(DownloadOutcome::Cancelled) => {
                    j.status = DownloadStatus::Paused;
                    j.speed_mbps = 0.0;
                }
                Err(e) => {
                    j.status = DownloadStatus::Failed;
                    j.speed_mbps = 0.0;
                    j.error = Some(e.to_string());
                }
            }
        }
    }

    let mut cancels = cancels_ref.write().await;
    if cancels.get(job_id).map(|(g, _)| *g) == Some(my_gen) {
        cancels.remove(job_id);
    }
}

pub(crate) enum DownloadOutcome {
    Completed,
    Cancelled,
}

async fn send_hf_get(
    gate: &NetworkGate,
    url: &str,
    hf_token: &str,
    resume_offset: u64,
    cancel_rx: &mut watch::Receiver<bool>,
) -> anyhow::Result<Option<reqwest::Response>> {
    if *cancel_rx.borrow() {
        return Ok(None);
    }
    let mut req = gate.download_request(Method::GET, url, "hf_download")?;
    if !hf_token.trim().is_empty() {
        req = req.bearer_auth(hf_token.trim());
    }
    if resume_offset > 0 {
        req = req.header("Range", format!("bytes={resume_offset}-"));
    }
    let send_fut = req.send();
    tokio::pin!(send_fut);
    let resp = loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    return Ok(None);
                }
            }
            r = &mut send_fut => break r?,
        }
    };
    Ok(Some(resp))
}

#[allow(clippy::too_many_arguments)]
async fn run_resumable_download(
    gate: &NetworkGate,
    jobs: &Arc<RwLock<HashMap<String, DownloadJob>>>,
    job_id: &str,
    url: &str,
    part_path: &Path,
    dest_path: &Path,
    expected_sha256: Option<&str>,
    hf_token: &str,
    cancel_rx: &mut watch::Receiver<bool>,
) -> anyhow::Result<DownloadOutcome> {
    if *cancel_rx.borrow() {
        return Ok(DownloadOutcome::Cancelled);
    }

    let mut resume_offset = part_path.metadata().map(|m| m.len()).unwrap_or(0);
    let Some(mut resp) = send_hf_get(gate, url, hf_token, resume_offset, cancel_rx).await? else {
        return Ok(DownloadOutcome::Cancelled);
    };
    let mut status = resp.status();

    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Server returned 416: either the .part file already holds the full payload or the offset is stale.
        if let Some(expected) = expected_sha256 {
            if part_path.exists() {
                let part_clone = part_path.to_path_buf();
                if let Ok(Ok(computed)) =
                    tokio::task::spawn_blocking(move || compute_sha256(&part_clone)).await
                {
                    if computed.eq_ignore_ascii_case(expected.trim()) {
                        if *cancel_rx.borrow() {
                            return Ok(DownloadOutcome::Cancelled);
                        }
                        if dest_path.exists() {
                            tokio::fs::remove_file(dest_path).await?;
                        }
                        tokio::fs::rename(part_path, dest_path).await?;
                        return Ok(DownloadOutcome::Completed);
                    }
                }
            }
        }
        drop(resp);
        resume_offset = 0;
        let Some(fresh_resp) = send_hf_get(gate, url, hf_token, 0, cancel_rx).await? else {
            return Ok(DownloadOutcome::Cancelled);
        };
        resp = fresh_resp;
        status = resp.status();
    }

    if !status.is_success() {
        anyhow::bail!("HTTP {status} downloading from Hugging Face");
    }

    let is_partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
    if !is_partial {
        resume_offset = 0;
    }

    let content_len = resp.content_length().unwrap_or(0);
    let total_bytes = if is_partial {
        resume_offset + content_len
    } else {
        content_len
    };

    {
        let mut guard = jobs.write().await;
        if let Some(j) = guard.get_mut(job_id) {
            j.status = DownloadStatus::Downloading;
            j.bytes_downloaded = resume_offset;
            if total_bytes > 0 {
                j.total_bytes = total_bytes;
            }
            j.updated_at = Utc::now();
        }
    }

    let mut file = if is_partial && resume_offset > 0 {
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(part_path)
            .await?
    } else {
        tokio::fs::File::create(part_path).await?
    };

    let mut stream = resp.bytes_stream();
    let mut downloaded = resume_offset;
    let mut last_tick = std::time::Instant::now();
    let mut bytes_since_tick = 0u64;

    loop {
        tokio::select! {
            _ = cancel_rx.changed() => {
                if *cancel_rx.borrow() {
                    file.flush().await?;
                    drop(file);
                    let mut guard = jobs.write().await;
                    if let Some(j) = guard.get_mut(job_id) {
                        j.bytes_downloaded = downloaded;
                        j.speed_mbps = 0.0;
                    }
                    return Ok(DownloadOutcome::Cancelled);
                }
            }
            next_chunk = stream.next() => {
                match next_chunk {
                    Some(Ok(chunk)) => {
                        file.write_all(&chunk).await?;
                        let len = chunk.len() as u64;
                        downloaded += len;
                        bytes_since_tick += len;

                        let elapsed = last_tick.elapsed().as_secs_f64();
                        if elapsed >= 0.35 {
                            let mbps = (bytes_since_tick as f64 / (1024.0 * 1024.0)) / elapsed;
                            let mut guard = jobs.write().await;
                            if let Some(j) = guard.get_mut(job_id) {
                                j.bytes_downloaded = downloaded;
                                j.speed_mbps = mbps;
                                j.updated_at = Utc::now();
                            }
                            last_tick = std::time::Instant::now();
                            bytes_since_tick = 0;
                        }
                    }
                    Some(Err(e)) => return Err(e.into()),
                    None => break,
                }
            }
        }
    }

    file.flush().await?;
    drop(file);

    {
        let mut guard = jobs.write().await;
        if let Some(j) = guard.get_mut(job_id) {
            j.bytes_downloaded = downloaded;
            j.status = DownloadStatus::Verifying;
            j.updated_at = Utc::now();
        }
    }

    if let Some(expected) = expected_sha256 {
        let part_clone = part_path.to_path_buf();
        let computed = tokio::task::spawn_blocking(move || compute_sha256(&part_clone)).await??;
        if !computed.eq_ignore_ascii_case(expected.trim()) {
            anyhow::bail!(
                "SHA-256 verification failed: expected {}, got {}",
                expected,
                computed
            );
        }
    }

    if *cancel_rx.borrow() {
        return Ok(DownloadOutcome::Cancelled);
    }

    if dest_path.exists() {
        tokio::fs::remove_file(dest_path).await?;
    }
    tokio::fs::rename(part_path, dest_path).await?;

    Ok(DownloadOutcome::Completed)
}

fn compute_sha256(path: &Path) -> anyhow::Result<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

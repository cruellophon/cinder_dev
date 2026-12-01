use chrono::{DateTime, Utc};
use harness_net::NetworkGate;
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::Path;
use uuid::Uuid;
use walkdir::WalkDir;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeChunk {
    pub id: String,
    pub rel_path: String,
    pub location: String,
    pub content: String,
    #[serde(default)]
    pub content_hash: String,
    pub terms: HashMap<String, usize>,
    pub embedding: Option<Vec<f32>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexStats {
    pub workspace_path: String,
    pub total_files: usize,
    pub total_chunks: usize,
    pub has_dense_embeddings: bool,
    pub embedding_model: Option<String>,
    #[serde(default)]
    pub embedding_backend: Option<String>,
    pub indexed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default)]
pub struct RagEmbedConfig {
    pub enable_embeddings: bool,
    pub preferred_model: String,
    pub llama_server_port: u16,
}

fn hash_chunk_content(content: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(content.as_bytes());
    hex::encode(hasher.finalize())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceKnowledgeIndex {
    pub stats: IndexStats,
    pub avg_doc_len: f64,
    pub doc_freqs: HashMap<String, usize>,
    pub chunks: Vec<KnowledgeChunk>,
    #[serde(default)]
    pub file_stamps: HashMap<String, (u64, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KnowledgeSearchHit {
    pub rel_path: String,
    pub location: String,
    pub score: f64,
    pub snippet: String,
}

const SUPPORTED_EXTS: &[&str] = &[
    "md", "txt", "py", "rs", "ts", "tsx", "js", "jsx", "html", "htm", "tex", "typ", "java",
    "rkt", "c", "cpp", "h", "hpp", "json", "toml", "sql", "csv", "pdf",
];

fn index_file_path(workspace_root: &Path) -> std::path::PathBuf {
    workspace_root.join(".cinder").join("knowledge_index.json")
}

pub fn tokenize(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in text.chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            for lc in ch.to_lowercase() {
                cur.push(lc);
            }
        } else if !cur.is_empty() {
            if cur.len() >= 2 {
                out.push(std::mem::take(&mut cur));
            } else {
                cur.clear();
            }
        }
    }
    if cur.len() >= 2 {
        out.push(cur);
    }
    out
}

fn term_counts(text: &str) -> HashMap<String, usize> {
    let mut map = HashMap::new();
    for tok in tokenize(text) {
        *map.entry(tok).or_insert(0) += 1;
    }
    map
}

fn chunk_text(text: &str, chunk_chars: usize, overlap_chars: usize) -> Vec<(usize, String)> {
    let indices: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let total = indices.len();
    if total == 0 {
        return Vec::new();
    }
    let mut chunks = Vec::new();
    let step = chunk_chars.saturating_sub(overlap_chars).max(100);
    let mut start_ci = 0usize;
    let mut idx = 1usize;

    while start_ci < total {
        let end_ci = (start_ci + chunk_chars).min(total);
        let byte_start = indices[start_ci];
        let byte_end = if end_ci == total {
            text.len()
        } else {
            indices[end_ci]
        };
        let slice = text[byte_start..byte_end].trim().to_string();
        if !slice.is_empty() {
            chunks.push((idx, slice));
            idx += 1;
        }
        if end_ci == total {
            break;
        }
        start_ci += step;
    }
    chunks
}

fn is_code_decl_boundary(ext: &str, trimmed: &str) -> bool {
    match ext {
        "rs" => [
            "pub fn ",
            "pub async fn ",
            "pub(crate) fn ",
            "pub(crate) async fn ",
            "fn ",
            "async fn ",
            "pub struct ",
            "struct ",
            "pub enum ",
            "enum ",
            "pub trait ",
            "trait ",
            "impl ",
            "pub mod ",
        ]
        .iter()
        .any(|p| trimmed.starts_with(p)),
        "py" => trimmed.starts_with("def ") || trimmed.starts_with("async def ") || trimmed.starts_with("class "),
        "ts" | "tsx" | "js" | "jsx" => [
            "function ",
            "async function ",
            "export function ",
            "export async function ",
            "export default function ",
            "class ",
            "export class ",
            "export interface ",
            "export type ",
        ]
        .iter()
        .any(|p| trimmed.starts_with(p)),
        "java" => ["public class ", "class ", "interface ", "enum ", "public static ", "public ", "private "]
            .iter()
            .any(|p| trimmed.starts_with(p))
            && (trimmed.contains('{') || trimmed.ends_with(')')),
        "rkt" => trimmed.starts_with("(define ") || trimmed.starts_with("(define/contract ") || trimmed.starts_with("(struct "),
        "c" | "cpp" | "h" | "hpp" => ["struct ", "class ", "enum ", "namespace ", "template<"]
            .iter()
            .any(|p| trimmed.starts_with(p)),
        _ => false,
    }
}

pub fn chunk_structured_text(ext: &str, text: &str, max_chars: usize) -> Vec<(String, String)> {
    let cap = max_chars.max(300);
    if ext.eq_ignore_ascii_case("md") {
        let mut sections: Vec<(String, String)> = Vec::new();
        let mut cur_heading = "Overview".to_string();
        let mut cur_lines: Vec<&str> = Vec::new();

        for line in text.lines() {
            let trimmed = line.trim();
            let heading_opt = trimmed
                .strip_prefix("#### ")
                .or_else(|| trimmed.strip_prefix("### "))
                .or_else(|| trimmed.strip_prefix("## "))
                .or_else(|| trimmed.strip_prefix("# "));
            if let Some(h) = heading_opt {
                if !cur_lines.is_empty() {
                    let body = cur_lines.join("\n").trim().to_string();
                    if !body.is_empty() {
                        sections.push((cur_heading.clone(), body));
                    }
                    cur_lines.clear();
                }
                cur_heading = h.trim().to_string();
            }
            cur_lines.push(line);
        }
        if !cur_lines.is_empty() {
            let body = cur_lines.join("\n").trim().to_string();
            if !body.is_empty() {
                sections.push((cur_heading, body));
            }
        }

        let mut out = Vec::new();
        for (heading, body) in sections {
            if body.chars().count() <= cap {
                out.push((format!("§ {heading}"), body));
            } else {
                for (part_i, sub) in chunk_text(&body, cap, 100) {
                    out.push((format!("§ {heading} (part {part_i})"), sub));
                }
            }
        }
        return out;
    }

    if matches!(
        ext.to_ascii_lowercase().as_str(),
        "rs" | "py" | "ts" | "tsx" | "js" | "jsx" | "java" | "rkt" | "c" | "cpp" | "h" | "hpp"
    ) {
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return Vec::new();
        }
        let mut split_starts = vec![0usize];
        for (idx, line) in lines.iter().enumerate().skip(1) {
            let leading_ws = line.len().saturating_sub(line.trim_start().len());
            let trimmed = line.trim_start();
            if leading_ws <= 4 && is_code_decl_boundary(ext, trimmed) {
                split_starts.push(idx);
            }
        }
        split_starts.push(lines.len());

        let mut out = Vec::new();
        for win in split_starts.windows(2) {
            let s_line = win[0];
            let e_line = win[1];
            let seg = lines[s_line..e_line].join("\n").trim().to_string();
            if seg.is_empty() {
                continue;
            }
            let base_lbl = format!("lines {}-{}", s_line + 1, e_line);
            if seg.chars().count() <= cap {
                out.push((base_lbl, seg));
            } else {
                for (part_i, sub) in chunk_text(&seg, cap, 100) {
                    out.push((format!("{base_lbl} (part {part_i})"), sub));
                }
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    chunk_text(text, cap, 100)
        .into_iter()
        .map(|(i, slice)| (format!("chunk {i}"), slice))
        .collect()
}

pub async fn build_workspace_index(
    workspace_root: &Path,
    gate: &NetworkGate,
) -> anyhow::Result<IndexStats> {
    build_workspace_index_with_config(workspace_root, gate, &RagEmbedConfig::default()).await
}

pub async fn build_workspace_index_with_config(
    workspace_root: &Path,
    gate: &NetworkGate,
    config: &RagEmbedConfig,
) -> anyhow::Result<IndexStats> {
    let idx_path = index_file_path(workspace_root);
    let prev_idx: Option<WorkspaceKnowledgeIndex> = std::fs::read_to_string(&idx_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());
    let mut prev_by_file: HashMap<String, Vec<KnowledgeChunk>> = HashMap::new();
    if let Some(ref prev) = prev_idx {
        for c in &prev.chunks {
            prev_by_file
                .entry(c.rel_path.clone())
                .or_default()
                .push(c.clone());
        }
    }

    let mut chunks = Vec::new();
    let mut file_stamps: HashMap<String, (u64, u64)> = HashMap::new();
    let mut file_count = 0usize;

    let walker = WalkDir::new(workspace_root)
        .max_depth(5)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|e| {
            let n = e.file_name().to_string_lossy();
            !matches!(
                n.as_ref(),
                ".git" | "target" | "node_modules" | "__pycache__" | ".venv" | ".cinder"
            )
        });

    for entry in walker.flatten() {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if !SUPPORTED_EXTS.contains(&ext.as_str()) {
            continue;
        }
        let meta = entry.metadata().ok();
        let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        if size_bytes > 6 * 1024 * 1024 {
            continue;
        }
        let mtime_secs = meta
            .as_ref()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let stamp = (mtime_secs, size_bytes);

        let rel_path = path
            .strip_prefix(workspace_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");

        if crate::risk::is_sensitive_secret_path(&rel_path) {
            continue;
        }

        if let Some(prev) = prev_idx.as_ref() {
            if prev.file_stamps.get(&rel_path) == Some(&stamp) {
                if let Some(reused) = prev_by_file.get(&rel_path) {
                    if !reused.is_empty() {
                        chunks.extend(reused.iter().cloned());
                        file_stamps.insert(rel_path, stamp);
                        file_count += 1;
                        if chunks.len() >= 1200 {
                            break;
                        }
                        continue;
                    }
                }
            }
        }

        if ext == "pdf" {
            if let Ok(doc) = lopdf::Document::load(path) {
                let mut page_nums: Vec<u32> = doc.get_pages().keys().copied().collect();
                page_nums.sort_unstable();
                page_nums.truncate(40);
                let mut added_any = false;
                for p in page_nums {
                    if let Ok(txt) = doc.extract_text(&[p]) {
                        for (part_i, slice) in chunk_text(&txt, 700, 100) {
                            let terms = term_counts(&slice);
                            let content_hash = hash_chunk_content(&slice);
                            chunks.push(KnowledgeChunk {
                                id: Uuid::new_v4().to_string(),
                                rel_path: rel_path.clone(),
                                location: format!("page {p} (part {part_i})"),
                                content: slice,
                                content_hash,
                                terms,
                                embedding: None,
                            });
                            added_any = true;
                        }
                    }
                }
                if added_any {
                    file_stamps.insert(rel_path, stamp);
                    file_count += 1;
                }
            }
        } else if let Ok(raw) = std::fs::read_to_string(path) {
            let mut added_any = false;
            for (loc, slice) in chunk_structured_text(&ext, &raw, 800) {
                let terms = term_counts(&slice);
                let content_hash = hash_chunk_content(&slice);
                chunks.push(KnowledgeChunk {
                    id: Uuid::new_v4().to_string(),
                    rel_path: rel_path.clone(),
                    location: loc,
                    content: slice,
                    content_hash,
                    terms,
                    embedding: None,
                });
                added_any = true;
            }
            if added_any {
                file_stamps.insert(rel_path, stamp);
                file_count += 1;
            }
        }

        if chunks.len() >= 1200 {
            break;
        }
    }

    // Opt-in local dense embeddings (loopback llama-server / Ollama) with content-hash reuse
    let mut embedding_model: Option<String> = None;
    let mut embedding_backend: Option<String> = None;
    let mut has_dense_embeddings = false;

    if config.enable_embeddings && !chunks.is_empty() {
        if let Some(backend) = detect_configured_embed_backend(gate, config).await {
            let tag = backend.backend_tag();
            let model_lbl = backend.model_label();
            let cached_map = build_cached_embedding_map(prev_idx.as_ref(), &tag, &model_lbl);

            let mut embedded_any = false;
            let mut missing_indices = Vec::new();
            let max_embed = chunks.len().min(256);
            for (idx_i, chunk) in chunks.iter_mut().take(max_embed).enumerate() {
                if let Some(cached_vec) = cached_map.get(&chunk.content_hash) {
                    chunk.embedding = Some(cached_vec.clone());
                    embedded_any = true;
                } else {
                    chunk.embedding = None;
                    missing_indices.push(idx_i);
                }
            }

            for (batch_idx, batch) in missing_indices.chunks(32).enumerate() {
                let texts: Vec<String> = batch
                    .iter()
                    .map(|&i| chunks[i].content.clone())
                    .collect();
                let timeout_ms = if batch_idx == 0 { 6000 } else { 3000 };
                if let Some(vecs) = backend.request_batch(gate, &texts, timeout_ms).await {
                    for (&chunk_i, vec) in batch.iter().zip(vecs) {
                        chunks[chunk_i].embedding = Some(vec);
                        embedded_any = true;
                    }
                } else {
                    break;
                }
            }

            if embedded_any {
                has_dense_embeddings = true;
                embedding_model = Some(model_lbl);
                embedding_backend = Some(tag);
            }
        }
    }

    let mut doc_freqs: HashMap<String, usize> = HashMap::new();
    let mut total_terms = 0usize;
    for c in &chunks {
        let len: usize = c.terms.values().sum();
        total_terms += len;
        for term in c.terms.keys() {
            *doc_freqs.entry(term.clone()).or_insert(0) += 1;
        }
    }
    let avg_doc_len = if chunks.is_empty() {
        1.0
    } else {
        (total_terms as f64 / chunks.len() as f64).max(1.0)
    };

    let stats = IndexStats {
        workspace_path: workspace_root.to_string_lossy().to_string(),
        total_files: file_count,
        total_chunks: chunks.len(),
        has_dense_embeddings,
        embedding_model,
        embedding_backend,
        indexed_at: Utc::now(),
    };

    let idx = WorkspaceKnowledgeIndex {
        stats: stats.clone(),
        avg_doc_len,
        doc_freqs,
        chunks,
        file_stamps,
    };

    if let Some(parent) = idx_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = idx_path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string(&idx)?)?;
    std::fs::rename(&tmp, &idx_path)?;

    Ok(stats)
}

pub async fn search_workspace_knowledge(
    workspace_root: &Path,
    gate: &NetworkGate,
    query: &str,
    top_k: usize,
) -> anyhow::Result<Vec<KnowledgeSearchHit>> {
    search_workspace_knowledge_with_policy(workspace_root, gate, query, top_k, false).await
}

pub async fn search_workspace_knowledge_with_policy(
    workspace_root: &Path,
    gate: &NetworkGate,
    query: &str,
    top_k: usize,
    skip_secret_contents: bool,
) -> anyhow::Result<Vec<KnowledgeSearchHit>> {
    let idx_path = index_file_path(workspace_root);
    if !idx_path.exists() {
        build_workspace_index(workspace_root, gate).await?;
    }
    let raw = std::fs::read_to_string(&idx_path)?;
    let idx: WorkspaceKnowledgeIndex = serde_json::from_str(&raw)?;
    if idx.chunks.is_empty() {
        return Ok(Vec::new());
    }

    let query_terms = tokenize(query);
    let lower_query = query.trim().to_ascii_lowercase();
    let n_docs = idx.chunks.len() as f64;
    let k1 = 1.5;
    let b = 0.75;

    let query_vec = if idx.stats.has_dense_embeddings {
        if let Some(port) = idx
            .stats
            .embedding_backend
            .as_deref()
            .and_then(|b| b.strip_prefix("llama-server:"))
            .and_then(|p| p.parse::<u16>().ok())
        {
            request_llama_server_embeddings(gate, port, &[query.to_string()], 3000)
                .await
                .and_then(|mut v| v.pop())
        } else if let Some(ref model_name) = idx.stats.embedding_model {
            request_ollama_embeddings(gate, model_name, &[query.to_string()], 3000)
                .await
                .and_then(|mut v| v.pop())
        } else {
            None
        }
    } else {
        None
    };

    let mut per_chunk: Vec<(usize, f64, f64)> = idx
        .chunks
        .iter()
        .enumerate()
        .map(|(i, chunk)| {
            if skip_secret_contents && crate::risk::is_sensitive_secret_path(&chunk.rel_path) {
                return (i, 0.0, 0.0);
            }
            let doc_len: f64 = chunk.terms.values().sum::<usize>().max(1) as f64;
            let mut bm25 = 0.0;
            for qt in &query_terms {
                let tf = *chunk.terms.get(qt).unwrap_or(&0) as f64;
                if tf > 0.0 {
                    let df = *idx.doc_freqs.get(qt).unwrap_or(&1) as f64;
                    let idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.1);
                    let denom = tf + k1 * (1.0 - b + b * (doc_len / idx.avg_doc_len));
                    bm25 += idf * (tf * (k1 + 1.0) / denom);
                }
            }
            if !lower_query.is_empty()
                && chunk.content.to_ascii_lowercase().contains(&lower_query)
            {
                bm25 += 2.5;
            }
            let cos = match (&query_vec, &chunk.embedding) {
                (Some(qv), Some(cv)) => cosine_similarity(qv, cv).max(0.0),
                _ => 0.0,
            };
            (i, bm25, cos)
        })
        .collect();

    // Rank separately for Reciprocal Rank Fusion (RRF) when dense embeddings exist
    let mut rrf_scores = vec![0.0f64; idx.chunks.len()];
    per_chunk.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    for (rank, &(chunk_idx, bm25, _)) in per_chunk.iter().enumerate() {
        if bm25 > 0.0 {
            if query_vec.is_some() {
                rrf_scores[chunk_idx] += 100.0 / (60.0 + (rank as f64) + 1.0);
            } else {
                rrf_scores[chunk_idx] = bm25;
            }
        }
    }
    if query_vec.is_some() {
        per_chunk.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));
        for (rank, &(chunk_idx, _, cos)) in per_chunk.iter().enumerate() {
            if cos > 0.12 {
                rrf_scores[chunk_idx] += 100.0 / (60.0 + (rank as f64) + 1.0);
            }
        }
    }

    // Graph-aware Obsidian vault boost: 1-hop [[wikilink]] neighborhood & #tag affinity
    let vault = crate::vault::VaultIndex::scan(workspace_root);
    if !vault.notes.is_empty() {
        let mut ranked_indices: Vec<(usize, f64)> = rrf_scores
            .iter()
            .copied()
            .enumerate()
            .filter(|&(_, s)| s > 0.0)
            .collect();
        ranked_indices.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let top_score = ranked_indices.first().map(|x| x.1).unwrap_or(0.0);

        let mut seed_paths = Vec::new();
        for &(cidx, _) in ranked_indices.iter().take(4) {
            let rel = &idx.chunks[cidx].rel_path;
            let low = rel.to_ascii_lowercase();
            if (low.ends_with(".md") || low.ends_with(".markdown")) && !seed_paths.contains(rel) {
                seed_paths.push(rel.clone());
            }
        }
        let mut neighbors = std::collections::HashSet::new();
        for sp in &seed_paths {
            for nb in vault.neighborhood_paths(sp) {
                if !seed_paths.contains(&nb) {
                    neighbors.insert(nb);
                }
            }
        }
        let query_tags: Vec<String> = query
            .split_whitespace()
            .filter_map(|w| w.strip_prefix('#').map(crate::vault::normalize_tag))
            .filter(|t| !t.is_empty())
            .collect();

        if !neighbors.is_empty() || !query_tags.is_empty() {
            let neighbor_bonus = if top_score > 0.0 {
                (top_score * 0.24).clamp(0.45, 2.2)
            } else {
                0.0
            };
            for (i, chunk) in idx.chunks.iter().enumerate() {
                if skip_secret_contents && crate::risk::is_sensitive_secret_path(&chunk.rel_path) {
                    continue;
                }
                if neighbor_bonus > 0.0 && neighbors.contains(&chunk.rel_path) {
                    rrf_scores[i] += neighbor_bonus;
                }
                if !query_tags.is_empty() {
                    if let Some(note) = vault.notes.iter().find(|n| n.rel_path == chunk.rel_path) {
                        if query_tags.iter().any(|qt| {
                            note.tags
                                .iter()
                                .any(|nt| nt == qt || nt.starts_with(&format!("{qt}/")))
                        }) {
                            rrf_scores[i] += 2.2;
                        }
                    }
                }
            }
        }
    }

    let mut scored: Vec<KnowledgeSearchHit> = idx
        .chunks
        .iter()
        .enumerate()
        .filter_map(|(i, chunk)| {
            let total_score = rrf_scores[i];
            if total_score <= 0.0 {
                return None;
            }
            let snippet = if chunk.content.len() > 420 {
                let mut end = 420;
                while !chunk.content.is_char_boundary(end) {
                    end -= 1;
                }
                format!("{}...", &chunk.content[..end])
            } else {
                chunk.content.clone()
            };

            Some(KnowledgeSearchHit {
                rel_path: chunk.rel_path.clone(),
                location: chunk.location.clone(),
                score: (total_score * 100.0).round() / 100.0,
                snippet,
            })
        })
        .collect();

    scored.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    scored.truncate(top_k.max(1));
    Ok(scored)
}

fn cosine_similarity(a: &[f32], b: &[f32]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot = 0.0f64;
    let mut na = 0.0f64;
    let mut nb = 0.0f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xf = x as f64;
        let yf = y as f64;
        dot += xf * yf;
        na += xf * xf;
        nb += yf * yf;
    }
    if na == 0.0 || nb == 0.0 {
        0.0
    } else {
        dot / (na.sqrt() * nb.sqrt())
    }
}

enum LocalEmbedBackend {
    LlamaServer(u16, String),
    Ollama(String),
}

impl LocalEmbedBackend {
    fn backend_tag(&self) -> String {
        match self {
            Self::LlamaServer(port, _) => format!("llama-server:{port}"),
            Self::Ollama(_) => "ollama".to_string(),
        }
    }

    fn model_label(&self) -> String {
        match self {
            Self::LlamaServer(_, label) | Self::Ollama(label) => label.clone(),
        }
    }

    async fn request_batch(
        &self,
        gate: &NetworkGate,
        inputs: &[String],
        timeout_ms: u64,
    ) -> Option<Vec<Vec<f32>>> {
        match self {
            Self::LlamaServer(port, _) => {
                request_llama_server_embeddings(gate, *port, inputs, timeout_ms).await
            }
            Self::Ollama(model) => {
                request_ollama_embeddings(gate, model, inputs, timeout_ms).await
            }
        }
    }
}

fn build_cached_embedding_map(
    prev: Option<&WorkspaceKnowledgeIndex>,
    backend_tag: &str,
    model_lbl: &str,
) -> HashMap<String, Vec<f32>> {
    let mut map = HashMap::new();
    let Some(prev) = prev else {
        return map;
    };
    if !prev.stats.has_dense_embeddings {
        return map;
    }
    let prev_backend = prev.stats.embedding_backend.as_deref().unwrap_or("ollama");
    let prev_model = prev.stats.embedding_model.as_deref().unwrap_or("");
    if prev_backend != backend_tag || prev_model != model_lbl {
        return map;
    }
    for chunk in &prev.chunks {
        if !chunk.content_hash.is_empty() {
            if let Some(ref vec) = chunk.embedding {
                map.insert(chunk.content_hash.clone(), vec.clone());
            }
        }
    }
    map
}

async fn detect_configured_embed_backend(
    gate: &NetworkGate,
    config: &RagEmbedConfig,
) -> Option<LocalEmbedBackend> {
    if config.llama_server_port > 0 {
        let probe = vec!["cinder".to_string()];
        if let Some(vecs) =
            request_llama_server_embeddings(gate, config.llama_server_port, &probe, 500).await
        {
            if vecs.first().is_some_and(|v| !v.is_empty()) {
                let lbl = if config.preferred_model.trim().is_empty() {
                    "llama-server".to_string()
                } else {
                    config.preferred_model.trim().to_string()
                };
                return Some(LocalEmbedBackend::LlamaServer(
                    config.llama_server_port,
                    lbl,
                ));
            }
        }
    }
    detect_local_embed_model_with_pref(gate, &config.preferred_model)
        .await
        .map(LocalEmbedBackend::Ollama)
}

pub fn parse_llama_server_embedding_response(val: &Value) -> Option<Vec<Vec<f32>>> {
    let parse_f32_vec = |arr: &[Value]| -> Option<Vec<f32>> {
        let vec: Vec<f32> = arr.iter().filter_map(|v| v.as_f64().map(|x| x as f32)).collect();
        (!vec.is_empty()).then_some(vec)
    };

    // OpenAI /v1/embeddings shape: { "data": [ { "embedding": [...] }, ... ] }
    if let Some(data) = val.get("data").and_then(|d| d.as_array()) {
        let mut out = Vec::with_capacity(data.len());
        for item in data {
            let emb = item.get("embedding").and_then(|e| e.as_array())?;
            out.push(parse_f32_vec(emb)?);
        }
        return (!out.is_empty()).then_some(out);
    }

    // llama-server /embedding shape: { "embedding": [...] } or { "embedding": [[...]] }
    if let Some(emb) = val.get("embedding").and_then(|e| e.as_array()) {
        if emb.first().is_some_and(|v| v.is_array()) {
            let mut out = Vec::with_capacity(emb.len());
            for row in emb {
                out.push(parse_f32_vec(row.as_array()?)?);
            }
            return (!out.is_empty()).then_some(out);
        }
        return Some(vec![parse_f32_vec(emb)?]);
    }

    // llama-server batch /embedding array shape: [ { "embedding": [[...]] | [...] }, ... ]
    if let Some(items) = val.as_array() {
        let mut out = Vec::with_capacity(items.len());
        for item in items {
            let emb = item.get("embedding").and_then(|e| e.as_array())?;
            if let Some(inner) = emb.first().and_then(|v| v.as_array()) {
                out.push(parse_f32_vec(inner)?);
            } else {
                out.push(parse_f32_vec(emb)?);
            }
        }
        return (!out.is_empty()).then_some(out);
    }

    None
}

async fn request_llama_server_embeddings(
    gate: &NetworkGate,
    port: u16,
    inputs: &[String],
    timeout_ms: u64,
) -> Option<Vec<Vec<f32>>> {
    if port == 0 || inputs.is_empty() {
        return None;
    }
    let v1_url = format!("http://127.0.0.1:{port}/v1/embeddings");
    if let Ok(builder) = gate.request(Method::POST, &v1_url, "rag_local_llama_v1_embed") {
        let req = builder.json(&json!({ "input": inputs }));
        if let Ok(Ok(resp)) =
            tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), req.send()).await
        {
            if resp.status().is_success() {
                if let Ok(val) = resp.json::<Value>().await {
                    if let Some(parsed) = parse_llama_server_embedding_response(&val) {
                        if parsed.len() == inputs.len() {
                            return Some(parsed);
                        }
                    }
                }
            }
        }
    }

    let legacy_url = format!("http://127.0.0.1:{port}/embedding");
    let mut out = Vec::with_capacity(inputs.len());
    for text in inputs {
        let builder = gate
            .request(Method::POST, &legacy_url, "rag_local_llama_embed")
            .ok()?;
        let req = builder.json(&json!({ "content": text }));
        let resp = tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), req.send())
            .await
            .ok()?
            .ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: Value = resp.json().await.ok()?;
        let mut parsed = parse_llama_server_embedding_response(&val)?;
        out.push(parsed.pop()?);
    }
    Some(out)
}

async fn detect_local_embed_model_with_pref(
    gate: &NetworkGate,
    preferred: &str,
) -> Option<String> {
    let req = gate
        .request(Method::GET, "http://127.0.0.1:11434/api/tags", "rag_embed_probe")
        .ok()?;
    let resp = tokio::time::timeout(std::time::Duration::from_millis(400), req.send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let arr = val["models"].as_array()?;
    let pref_clean = preferred.trim().to_ascii_lowercase();
    if !pref_clean.is_empty() {
        for m in arr {
            if let Some(name) = m["name"].as_str() {
                if name.to_ascii_lowercase().contains(&pref_clean) {
                    return Some(name.to_string());
                }
            }
        }
    }
    for pref in ["bge-m3", "nomic-embed-text", "mxbai-embed-large", "all-minilm"] {
        for m in arr {
            if let Some(name) = m["name"].as_str() {
                if name.to_ascii_lowercase().contains(pref) {
                    return Some(name.to_string());
                }
            }
        }
    }
    None
}

async fn request_ollama_embeddings(
    gate: &NetworkGate,
    model_name: &str,
    inputs: &[String],
    timeout_ms: u64,
) -> Option<Vec<Vec<f32>>> {
    let req = gate
        .request(
            Method::POST,
            "http://127.0.0.1:11434/api/embed",
            "rag_local_embed",
        )
        .ok()?
        .json(&json!({
            "model": model_name,
            "input": inputs,
        }));
    let resp = tokio::time::timeout(std::time::Duration::from_millis(timeout_ms), req.send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let val: Value = resp.json().await.ok()?;
    let arr = val["embeddings"].as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let vec: Vec<f32> = item
            .as_array()?
            .iter()
            .filter_map(|v| v.as_f64().map(|x| x as f32))
            .collect();
        out.push(vec);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_net::PrivacyMode;

    #[test]
    fn offline_rag_indexes_and_finds_relevant_chunks() {
        let dir = std::env::temp_dir().join(format!("cinder_rag_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("notes.md"),
            "# Post-Quantum Cryptography\nML-KEM-768 provides quantum-resistant key encapsulation in OpenSSL 3.5 benchmarks.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("other.txt"),
            "Unrelated grocery shopping list: apples and bread.\n",
        )
        .unwrap();

        let gate = NetworkGate::new(PrivacyMode::StrictLocal).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let stats = build_workspace_index(&dir, &gate).await.unwrap();
            assert_eq!(stats.total_files, 2);
            assert!(stats.total_chunks >= 2);

            let hits = search_workspace_knowledge(&dir, &gate, "ML-KEM OpenSSL", 3)
                .await
                .unwrap();
            assert!(!hits.is_empty());
            assert_eq!(hits[0].rel_path, "notes.md");
            assert_eq!(gate.audit_summary().external_requests_allowed, 0);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn offline_rag_excludes_secret_files_and_honors_cloud_guard() {
        let dir = std::env::temp_dir().join(format!("cinder_rag_secret_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.md"), "Public architecture documentation.\n").unwrap();
        std::fs::write(
            dir.join("credentials.json"),
            "{\"secret_token\": \"super_secret_leaked_token_123\"}\n",
        )
        .unwrap();

        let gate = NetworkGate::new(PrivacyMode::StrictLocal).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let stats = build_workspace_index(&dir, &gate).await.unwrap();
            assert_eq!(stats.total_files, 1);

            let hits = search_workspace_knowledge_with_policy(
                &dir,
                &gate,
                "super_secret_leaked_token_123",
                5,
                true,
            )
            .await
            .unwrap();
            assert!(hits.is_empty());

            // Also test filtering on a pre-existing index containing a secret chunk
            let idx_path = index_file_path(&dir);
            let mut idx: WorkspaceKnowledgeIndex =
                serde_json::from_str(&std::fs::read_to_string(&idx_path).unwrap()).unwrap();
            idx.chunks.push(KnowledgeChunk {
                id: Uuid::new_v4().to_string(),
                rel_path: "secrets.toml".into(),
                location: "chunk 1".into(),
                content: "api_key = super_secret_leaked_token_123".into(),
                content_hash: hash_chunk_content("api_key = super_secret_leaked_token_123"),
                terms: term_counts("api_key super_secret_leaked_token_123"),
                embedding: None,
            });
            std::fs::write(&idx_path, serde_json::to_string(&idx).unwrap()).unwrap();

            let guarded = search_workspace_knowledge_with_policy(
                &dir,
                &gate,
                "super_secret_leaked_token_123",
                5,
                true,
            )
            .await
            .unwrap();
            assert!(guarded.is_empty());
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn graph_aware_rag_boosts_linked_notes_and_frontmatter_tags() {
        let dir = std::env::temp_dir().join(format!("cinder_rag_graph_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("gateway.md"),
            "# Payment Gateway\nUses [[TokenBucket]] for burst protection.\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("TokenBucket.md"),
            "---\ntags: [rate-limit]\n---\n# Distributed Limiter\nSliding window refill math.\n",
        )
        .unwrap();

        let gate = NetworkGate::new(PrivacyMode::StrictLocal).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            build_workspace_index(&dir, &gate).await.unwrap();

            // Query mentions Gateway directly, so 1-hop linked TokenBucket should be surfaced cleanly.
            let linked_hits = search_workspace_knowledge(&dir, &gate, "Payment Gateway", 4)
                .await
                .unwrap();
            assert!(
                linked_hits.iter().any(|h| h.rel_path == "TokenBucket.md"),
                "expected 1-hop linked note in results: {linked_hits:?}"
            );

            // Tag query referencing frontmatter tag surfaces TokenBucket even when body lacks '#rate-limit'.
            let tag_hits = search_workspace_knowledge(&dir, &gate, "#rate-limit", 4)
                .await
                .unwrap();
            assert!(
                tag_hits.iter().any(|h| h.rel_path == "TokenBucket.md"),
                "expected frontmatter tag note in results: {tag_hits:?}"
            );
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_llama_server_and_openai_embedding_response_shapes() {
        let openai = json!({
            "data": [
                { "embedding": [0.1, 0.2, 0.3] },
                { "embedding": [0.4, 0.5, 0.6] }
            ]
        });
        assert_eq!(
            parse_llama_server_embedding_response(&openai).unwrap(),
            vec![vec![0.1, 0.2, 0.3], vec![0.4, 0.5, 0.6]]
        );

        let llama_flat = json!({ "embedding": [0.7, 0.8] });
        assert_eq!(
            parse_llama_server_embedding_response(&llama_flat).unwrap(),
            vec![vec![0.7, 0.8]]
        );

        let llama_batch = json!([
            { "embedding": [[1.0, 2.0]] },
            { "embedding": [3.0, 4.0] }
        ]);
        assert_eq!(
            parse_llama_server_embedding_response(&llama_batch).unwrap(),
            vec![vec![1.0, 2.0], vec![3.0, 4.0]]
        );
    }

    #[test]
    fn rag_embedding_cache_reuses_unchanged_chunk_vectors_by_content_hash() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let dir = std::env::temp_dir().join(format!("cinder_rag_embed_cache_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("alpha.md"), "Deterministic vector test alpha.\n").unwrap();
        std::fs::write(dir.join("beta.md"), "Deterministic vector test beta.\n").unwrap();

        let gate = NetworkGate::new(PrivacyMode::StrictLocal).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let embedded_inputs = Arc::new(AtomicUsize::new(0));
            let embedded_inputs_srv = Arc::clone(&embedded_inputs);

            let srv_task = tokio::spawn(async move {
                while let Ok((mut sock, _)) = listener.accept().await {
                    let embedded_inputs_conn = Arc::clone(&embedded_inputs_srv);
                    tokio::spawn(async move {
                        let mut buf = vec![0u8; 8192];
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        let req_str = String::from_utf8_lossy(&buf[..n]);
                        let body_start = req_str.find("\r\n\r\n").map(|i| i + 4).unwrap_or(req_str.len());
                        let body_json: Value =
                            serde_json::from_str(&req_str[body_start..]).unwrap_or_default();
                        let inputs = body_json["input"].as_array().cloned().unwrap_or_default();
                        let is_probe = inputs.len() == 1
                            && inputs[0].as_str() == Some("cinder");
                        if !is_probe {
                            embedded_inputs_conn.fetch_add(inputs.len(), Ordering::SeqCst);
                        }
                        let data: Vec<Value> = inputs
                            .iter()
                            .enumerate()
                            .map(|(idx, v)| {
                                let len = v.as_str().map(|s| s.len() as f32).unwrap_or(1.0);
                                json!({ "index": idx, "embedding": [1.0, len / 100.0] })
                            })
                            .collect();
                        let resp_body = json!({ "data": data }).to_string();
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            resp_body.len(),
                            resp_body
                        );
                        let _ = sock.write_all(resp.as_bytes()).await;
                    });
                }
            });

            let cfg = RagEmbedConfig {
                enable_embeddings: true,
                preferred_model: String::new(),
                llama_server_port: port,
            };
            let st1 = build_workspace_index_with_config(&dir, &gate, &cfg)
                .await
                .unwrap();
            assert!(st1.has_dense_embeddings);
            assert_eq!(embedded_inputs.load(Ordering::SeqCst), 2);

            // Second index with 1 modified file and 1 unchanged file: only 1 uncached chunk requested!
            std::fs::write(dir.join("beta.md"), "Updated beta document content.\n").unwrap();
            let st2 = build_workspace_index_with_config(&dir, &gate, &cfg)
                .await
                .unwrap();
            assert!(st2.has_dense_embeddings);
            assert_eq!(embedded_inputs.load(Ordering::SeqCst), 3);

            srv_task.abort();
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn structured_chunking_and_incremental_file_reuse_work() {
        let md_chunks = chunk_structured_text(
            "md",
            "# Alpha\nFirst note.\n\n## Beta\nSecond note with details.\n",
            800,
        );
        assert_eq!(md_chunks.len(), 2);
        assert_eq!(md_chunks[0].0, "§ Alpha");
        assert_eq!(md_chunks[1].0, "§ Beta");

        let rust_src = "pub struct Config {\n    pub port: u16,\n}\n\npub fn start_server() -> u16 {\n    8080\n}\n";
        let rs_chunks = chunk_structured_text("rs", rust_src, 800);
        assert_eq!(rs_chunks.len(), 2);
        assert!(rs_chunks[0].0.starts_with("lines 1-"));
        assert!(rs_chunks[1].1.contains("pub fn start_server"));

        let dir = std::env::temp_dir().join(format!("cinder_rag_incr_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.md"), "# Study\nGraphs and BFS.\n").unwrap();
        std::fs::write(dir.join("main.rs"), rust_src).unwrap();

        let gate = NetworkGate::new(PrivacyMode::StrictLocal).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let st1 = build_workspace_index(&dir, &gate).await.unwrap();
            assert_eq!(st1.total_files, 2);

            let raw1 = std::fs::read_to_string(index_file_path(&dir)).unwrap();
            let idx1: WorkspaceKnowledgeIndex = serde_json::from_str(&raw1).unwrap();
            assert_eq!(idx1.file_stamps.len(), 2);
            let old_md_id = idx1
                .chunks
                .iter()
                .find(|c| c.rel_path == "notes.md")
                .unwrap()
                .id
                .clone();

            // Re-index without changes: chunk IDs from disk cache are preserved identically.
            build_workspace_index(&dir, &gate).await.unwrap();
            let raw2 = std::fs::read_to_string(index_file_path(&dir)).unwrap();
            let idx2: WorkspaceKnowledgeIndex = serde_json::from_str(&raw2).unwrap();
            let new_md_id = idx2
                .chunks
                .iter()
                .find(|c| c.rel_path == "notes.md")
                .unwrap()
                .id
                .clone();
            assert_eq!(old_md_id, new_md_id);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}

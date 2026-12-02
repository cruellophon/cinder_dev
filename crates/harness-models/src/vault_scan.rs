use crate::server::find_companion_mmproj;
use crate::vram::{assess_vram_fit_with_kv, KvCacheQuant, VramFitAssessment};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::Path;
use walkdir::WalkDir;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalModelSource {
    VaultGguf,
    OllamaBlob,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalModelEntry {
    pub id: String,
    pub name: String,
    pub source: LocalModelSource,
    pub gguf_path: String,
    pub ollama_tag: Option<String>,
    #[serde(default)]
    pub mmproj_path: Option<String>,
    pub size_bytes: u64,
    pub quant: String,
    pub is_embedding: bool,
    pub is_valid_gguf: bool,
    pub vram_fit: VramFitAssessment,
}

pub fn extract_quant_tag(filename: &str) -> String {
    let upper = filename.to_ascii_uppercase();
    for tag in [
        "IQ2_XXS", "IQ2_XS", "IQ3_XXS", "IQ3_XS", "IQ4_NL", "IQ4_XS", "Q2_K", "Q3_K_S",
        "Q3_K_M", "Q3_K_L", "Q4_0", "Q4_K_S", "Q4_K_M", "Q5_0", "Q5_K_S", "Q5_K_M", "Q6_K",
        "Q8_0", "F16", "BF16",
    ] {
        if upper.contains(tag) {
            return tag.to_string();
        }
    }
    "GGUF".to_string()
}

fn check_gguf_magic(path: &Path) -> bool {
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut buf = [0u8; 4];
        if f.read_exact(&mut buf).is_ok() {
            return &buf == b"GGUF";
        }
    }
    false
}

#[derive(Debug, Deserialize)]
struct OllamaManifest {
    layers: Option<Vec<OllamaLayer>>,
}

#[derive(Debug, Deserialize)]
struct OllamaLayer {
    #[serde(rename = "mediaType")]
    media_type: Option<String>,
    digest: Option<String>,
    size: Option<u64>,
}

pub fn scan_local_models(
    vault_dir: &Path,
    vram_total_mb: u64,
    ctx_size: u32,
) -> Vec<LocalModelEntry> {
    scan_local_models_with_kv(vault_dir, vram_total_mb, ctx_size, KvCacheQuant::Q8_0)
}

pub fn scan_local_models_with_kv(
    vault_dir: &Path,
    vram_total_mb: u64,
    ctx_size: u32,
    kv_quant: KvCacheQuant,
) -> Vec<LocalModelEntry> {
    let mut models = Vec::new();
    let mut seen_paths = std::collections::HashSet::new();

    // 1. Scan Cinder Model Vault (.gguf files)
    if vault_dir.exists() {
        for entry in WalkDir::new(vault_dir).max_depth(3).into_iter().flatten() {
            let path = entry.path();
            if path.is_file()
                && path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("gguf"))
                    .unwrap_or(false)
            {
                let size_bytes = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let name = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("model")
                    .to_string();
                let lower_name = name.to_ascii_lowercase();
                if lower_name.starts_with("mmproj") {
                    continue;
                }
                let quant = extract_quant_tag(&name);
                let is_embedding =
                    lower_name.contains("embed") || lower_name.contains("bge-");
                let is_valid_gguf = check_gguf_magic(path);
                let path_str = path.to_string_lossy().to_string();
                seen_paths.insert(path_str.clone());
                let mmproj_path = find_companion_mmproj(path)
                    .map(|p| p.to_string_lossy().to_string());

                models.push(LocalModelEntry {
                    id: format!("local::vault::{name}"),
                    name,
                    source: LocalModelSource::VaultGguf,
                    gguf_path: path_str,
                    ollama_tag: None,
                    mmproj_path,
                    size_bytes,
                    quant,
                    is_embedding,
                    is_valid_gguf,
                    vram_fit: assess_vram_fit_with_kv(size_bytes, ctx_size, vram_total_mb, kv_quant),
                });
            }
        }
    }

    // 2. Auto-discover existing Ollama GGUF blobs (~/.ollama/models) without duplicating files
    if let Some(home) = dirs::home_dir() {
        let ollama_root = home.join(".ollama").join("models");
        let manifests_dir = ollama_root.join("manifests");
        let blobs_dir = ollama_root.join("blobs");

        if manifests_dir.exists() && blobs_dir.exists() {
            for entry in WalkDir::new(&manifests_dir).into_iter().flatten() {
                if !entry.file_type().is_file() {
                    continue;
                }
                let path = entry.path();
                let rel = match path.strip_prefix(&manifests_dir) {
                    Ok(r) => r,
                    Err(_) => continue,
                };
                let comps: Vec<String> = rel
                    .components()
                    .map(|c| c.as_os_str().to_string_lossy().to_string())
                    .collect();
                if comps.len() < 2 {
                    continue;
                }
                let tag = comps.last().cloned().unwrap_or_else(|| "latest".into());
                let repo = comps[comps.len() - 2].clone();
                let model_tag = format!("{repo}:{tag}");

                if let Ok(raw) = std::fs::read_to_string(path) {
                    if let Ok(manifest) = serde_json::from_str::<OllamaManifest>(&raw) {
                        if let Some(ref layers) = manifest.layers {
                            let mmproj_path = layers
                                .iter()
                                .find(|l| {
                                    l.media_type.as_deref()
                                        == Some("application/vnd.ollama.image.projector")
                                })
                                .and_then(|l| l.digest.as_deref())
                                .map(|digest| blobs_dir.join(digest.replace(':', "-")))
                                .filter(|p| p.exists())
                                .map(|p| p.to_string_lossy().to_string());

                            if let Some(model_layer) = layers.iter().find(|l| {
                                l.media_type.as_deref() == Some("application/vnd.ollama.image.model")
                            }) {
                                if let Some(ref digest) = model_layer.digest {
                                    let blob_name = digest.replace(':', "-");
                                    let blob_path = blobs_dir.join(&blob_name);
                                    if blob_path.exists() {
                                        let path_str = blob_path.to_string_lossy().to_string();
                                        if seen_paths.contains(&path_str) {
                                            continue;
                                        }
                                        seen_paths.insert(path_str.clone());
                                        let size_bytes = blob_path
                                            .metadata()
                                            .map(|m| m.len())
                                            .unwrap_or(model_layer.size.unwrap_or(0));
                                        let is_valid_gguf = check_gguf_magic(&blob_path);
                                        let lower = model_tag.to_ascii_lowercase();
                                        let is_embedding =
                                            lower.contains("embed") || lower.contains("bge-");

                                        models.push(LocalModelEntry {
                                            id: format!("local::{model_tag}"),
                                            name: format!("{model_tag} (Ollama GGUF)"),
                                            source: LocalModelSource::OllamaBlob,
                                            gguf_path: path_str,
                                            ollama_tag: Some(model_tag),
                                            mmproj_path,
                                            size_bytes,
                                            quant: "GGUF Blob".into(),
                                            is_embedding,
                                            is_valid_gguf,
                                            vram_fit: assess_vram_fit_with_kv(
                                                size_bytes,
                                                ctx_size,
                                                vram_total_mb,
                                                kv_quant,
                                            ),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    models.sort_by(|a, b| a.is_embedding.cmp(&b.is_embedding).then(a.name.cmp(&b.name)));
    models
}

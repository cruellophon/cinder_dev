use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FitTier {
    FitsInVram,
    PartialOffload,
    CpuHeavy,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VramFitAssessment {
    pub tier: FitTier,
    pub label: String,
    pub weights_mb: u64,
    pub kv_cache_mb: u64,
    pub compute_buffer_mb: u64,
    pub estimated_total_mb: u64,
    pub recommended_ngl: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum KvCacheQuant {
    F16,
    #[default]
    Q8_0,
    Q4_0,
}

impl KvCacheQuant {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "f16" => Self::F16,
            "q4_0" | "q4" => Self::Q4_0,
            _ => Self::Q8_0,
        }
    }

    pub fn as_llama_arg(self) -> &'static str {
        match self {
            Self::F16 => "f16",
            Self::Q8_0 => "q8_0",
            Self::Q4_0 => "q4_0",
        }
    }

    pub fn kv_bytes_multiplier(self) -> f64 {
        match self {
            Self::F16 => 1.0,
            Self::Q8_0 => 0.53,
            Self::Q4_0 => 0.29,
        }
    }
}

pub fn assess_vram_fit(
    file_size_bytes: u64,
    ctx_size: u32,
    vram_total_mb: u64,
) -> VramFitAssessment {
    assess_vram_fit_with_kv(file_size_bytes, ctx_size, vram_total_mb, KvCacheQuant::Q8_0)
}

pub fn assess_vram_fit_with_kv(
    file_size_bytes: u64,
    ctx_size: u32,
    vram_total_mb: u64,
    kv_quant: KvCacheQuant,
) -> VramFitAssessment {
    let weights_mb = file_size_bytes / (1024 * 1024);
    let f16_mb_per_4k = (weights_mb as f64 * 0.104).max(362.0);
    let kv_cache_mb = (((ctx_size as f64 / 4096.0)
        * f16_mb_per_4k
        * kv_quant.kv_bytes_multiplier())
    .round() as u64)
        .max(96);
    let compute_buffer_mb = 600u64;
    let estimated_total_mb = weights_mb + kv_cache_mb + compute_buffer_mb;

    if vram_total_mb == 0 {
        return VramFitAssessment {
            tier: FitTier::CpuHeavy,
            label: "CPU Inference · No discrete GPU detected".into(),
            weights_mb,
            kv_cache_mb,
            compute_buffer_mb,
            estimated_total_mb,
            recommended_ngl: 0,
        };
    }

    let full_fit_threshold = (vram_total_mb * 88) / 100; // ~10,813 MiB on 12,288 MiB
    let partial_threshold = (vram_total_mb * 150) / 100; // ~18,432 MiB on 12,288 MiB
    let vram_gb = (vram_total_mb as f64 / 1024.0).round() as u64;

    if estimated_total_mb <= full_fit_threshold {
        VramFitAssessment {
            tier: FitTier::FitsInVram,
            label: format!("100% GPU Offload · Fast on {vram_gb}GB VRAM"),
            weights_mb,
            kv_cache_mb,
            compute_buffer_mb,
            estimated_total_mb,
            recommended_ngl: 99,
        }
    } else if estimated_total_mb <= partial_threshold {
        let ratio = ((vram_total_mb.saturating_sub(kv_cache_mb + compute_buffer_mb)) as f64
            / (weights_mb.max(1) as f64))
            .clamp(0.2, 0.9);
        let ngl = (ratio * 40.0).round() as i32;
        VramFitAssessment {
            tier: FitTier::PartialOffload,
            label: format!("Hybrid GPU+RAM Offload · ~{ngl} layers on GPU"),
            weights_mb,
            kv_cache_mb,
            compute_buffer_mb,
            estimated_total_mb,
            recommended_ngl: ngl,
        }
    } else {
        VramFitAssessment {
            tier: FitTier::CpuHeavy,
            label: format!("Exceeds {vram_gb}GB VRAM · Heavy RAM offload"),
            weights_mb,
            kv_cache_mb,
            compute_buffer_mb,
            estimated_total_mb,
            recommended_ngl: 12,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OomRiskLevel {
    Safe,
    VramTight,
    HighOomRisk,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OomRiskAssessment {
    pub level: OomRiskLevel,
    pub summary: String,
    pub detail: String,
    pub estimated_total_mb: u64,
    pub available_pool_mb: u64,
}

pub fn assess_oom_risk(
    fit: &VramFitAssessment,
    ctx_size: u32,
    requested_gpu_layers: i32,
    vram_total_mb: u64,
    system_ram_mb: u64,
) -> OomRiskAssessment {
    if vram_total_mb == 0 {
        let usable_ram_mb = (system_ram_mb * 80) / 100;
        if system_ram_mb > 0 && fit.estimated_total_mb > usable_ram_mb {
            return OomRiskAssessment {
                level: OomRiskLevel::HighOomRisk,
                summary: "RAM OOM Risk".into(),
                detail: format!(
                    "Estimated ~{} MB ({} MB weights + {} MB KV cache @ {} ctx) exceeds safe system RAM headroom (~{} MB). Lower context size or choose a smaller quant.",
                    fit.estimated_total_mb,
                    fit.weights_mb,
                    fit.kv_cache_mb,
                    ctx_size,
                    usable_ram_mb
                ),
                estimated_total_mb: fit.estimated_total_mb,
                available_pool_mb: usable_ram_mb,
            };
        }
        if system_ram_mb > 0 && fit.estimated_total_mb > (system_ram_mb * 65) / 100 {
            return OomRiskAssessment {
                level: OomRiskLevel::VramTight,
                summary: "Tight RAM".into(),
                detail: format!(
                    "Estimated ~{} MB uses most of available system RAM ({} MB total) @ {} ctx.",
                    fit.estimated_total_mb, system_ram_mb, ctx_size
                ),
                estimated_total_mb: fit.estimated_total_mb,
                available_pool_mb: usable_ram_mb,
            };
        }
        return OomRiskAssessment {
            level: OomRiskLevel::Safe,
            summary: "Memory OK".into(),
            detail: format!(
                "Estimated ~{} MB fits comfortably in {} MB system RAM.",
                fit.estimated_total_mb, system_ram_mb
            ),
            estimated_total_mb: fit.estimated_total_mb,
            available_pool_mb: usable_ram_mb,
        };
    }

    let usable_vram_mb = (vram_total_mb * 90) / 100;
    let usable_ram_mb = (system_ram_mb * 80) / 100;
    let combined_pool_mb = if system_ram_mb > 0 {
        usable_vram_mb + usable_ram_mb
    } else {
        usable_vram_mb
    };

    if system_ram_mb > 0 && fit.estimated_total_mb > combined_pool_mb {
        return OomRiskAssessment {
            level: OomRiskLevel::HighOomRisk,
            summary: "High OOM Risk".into(),
            detail: format!(
                "Estimated ~{} MB ({} MB weights + {} MB KV cache @ {} ctx) exceeds combined GPU+RAM headroom (~{} MB). Lower context size or choose a smaller quant.",
                fit.estimated_total_mb,
                fit.weights_mb,
                fit.kv_cache_mb,
                ctx_size,
                combined_pool_mb
            ),
            estimated_total_mb: fit.estimated_total_mb,
            available_pool_mb: combined_pool_mb,
        };
    }

    if requested_gpu_layers >= 99
        && fit.estimated_total_mb > vram_total_mb
        && fit.tier == FitTier::CpuHeavy
    {
        return OomRiskAssessment {
            level: OomRiskLevel::HighOomRisk,
            summary: "VRAM OOM Risk".into(),
            detail: format!(
                "Estimated ~{} MB with NGL {} far exceeds {} MB VRAM (Serve & Use caps NGL to {} to protect VRAM). Reduce context size or NGL if loading fails.",
                fit.estimated_total_mb,
                requested_gpu_layers,
                vram_total_mb,
                fit.recommended_ngl
            ),
            estimated_total_mb: fit.estimated_total_mb,
            available_pool_mb: combined_pool_mb,
        };
    }

    if fit.estimated_total_mb > usable_vram_mb
        || (ctx_size >= 32768 && fit.estimated_total_mb > (vram_total_mb * 82) / 100)
    {
        return OomRiskAssessment {
            level: OomRiskLevel::VramTight,
            summary: "Tight VRAM".into(),
            detail: format!(
                "Estimated ~{} MB vs ~{} MB usable VRAM (@ {} ctx). Partial RAM spill or slower tokens possible.",
                fit.estimated_total_mb, usable_vram_mb, ctx_size
            ),
            estimated_total_mb: fit.estimated_total_mb,
            available_pool_mb: combined_pool_mb,
        };
    }

    OomRiskAssessment {
        level: OomRiskLevel::Safe,
        summary: "Memory OK".into(),
        detail: format!(
            "Estimated ~{} MB fits comfortably within {} MB VRAM / {} MB RAM headroom.",
            fit.estimated_total_mb, vram_total_mb, system_ram_mb
        ),
        estimated_total_mb: fit.estimated_total_mb,
        available_pool_mb: combined_pool_mb,
    }
}

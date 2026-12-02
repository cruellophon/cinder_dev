mod downloads;
mod hardware;
pub mod process_guard;
mod server;
mod vault_scan;
mod vram;

pub use downloads::{
    inspect_hf_repo, search_hf_gguf, DownloadJob, DownloadManager, DownloadStatus, HfGgufFile,
    HfModelSummary, HfRepoDetails,
};
pub use hardware::{probe_hardware, probe_live_gpus, GpuInfo, HardwareReport};
pub use server::{
    parse_llama_timings_telemetry, push_server_log_line, summarize_recent_server_logs,
    ActiveServerBackend, EngineStatus, EngineStatusKind, LocalInferenceTelemetry, ServerManager,
    ServerStatus,
};
pub use vault_scan::{
    extract_quant_tag, scan_local_models, scan_local_models_with_kv, LocalModelEntry,
    LocalModelSource,
};
pub use vram::{
    assess_oom_risk, assess_vram_fit, assess_vram_fit_with_kv, FitTier, KvCacheQuant,
    OomRiskAssessment, OomRiskLevel, VramFitAssessment,
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::{finish_download_task, DownloadOutcome};
    use crate::hardware::{parse_macos_spdisplays_gpus, parse_macos_vm_stat_used_mb};
    use crate::server::{
        parse_checksum_manifest_for_file, parse_github_sha256_digest, pick_release_assets,
        select_llama_assets_for, GitHubAsset, GitHubRelease, MAX_SERVER_LOG_LINES,
    };
    use chrono::Utc;
    use harness_net::NetworkGate;
    use std::collections::VecDeque;
    use tokio::sync::watch;
    use uuid::Uuid;

    #[test]
    fn vram_fit_estimates_3080ti_accurately() {
        // 5.5 GB model at 16k ctx should fit comfortably in 12GB (12288 MB)
        let small = assess_vram_fit(5_500 * 1024 * 1024, 16384, 12288);
        assert_eq!(small.tier, FitTier::FitsInVram);
        assert_eq!(small.recommended_ngl, 99);

        // 13 GB model at 8k ctx should be partial offload
        let medium = assess_vram_fit(13_000 * 1024 * 1024, 8192, 12288);
        assert_eq!(medium.tier, FitTier::PartialOffload);

        // 38 GB model should be CPU heavy
        let large = assess_vram_fit(38_000 * 1024 * 1024, 8192, 12288);
        assert_eq!(large.tier, FitTier::CpuHeavy);
    }

    #[test]
    fn parse_macos_vm_stat_used_mb_computes_active_wired_compressed_mb() {
        let sample = "\
Mach Virtual Memory Statistics: (page size of 16384 bytes)
Pages free:                              120000.
Pages active:                            327680.
Pages inactive:                          110000.
Pages speculative:                         5000.
Pages throttled:                              0.
Pages wired down:                        131072.
Pages purgeable:                          12000.
Pages occupied by compressor:            65536.
";
        // (327680 + 131072 + 65536) * 16384 / (1024 * 1024) = 524288 / 64 = 8192 MB
        assert_eq!(parse_macos_vm_stat_used_mb(sample), Some(8192));
        assert_eq!(parse_macos_vm_stat_used_mb("not vm_stat output"), None);
    }

    #[test]
    fn parse_macos_spdisplays_detects_intel_mac_discrete_and_integrated_gpus() {
        let sample = r#"
Graphics/Displays:

    Intel UHD Graphics 630:

      Chipset Model: Intel UHD Graphics 630
      Type: GPU
      Bus: Built-In
      VRAM (Dynamic, Max): 1536 MB
      Vendor: Intel
      Metal Support: Metal 3

    AMD Radeon Pro 5500M:

      Chipset Model: AMD Radeon Pro 5500M
      Type: GPU
      Bus: PCIe
      PCIe Lane Width: x8
      VRAM (Total): 4 GB
      Vendor: AMD (0x1002)
      Metal Support: Metal 3
"#;
        let gpus = parse_macos_spdisplays_gpus(sample);
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].name, "Intel UHD Graphics 630");
        assert_eq!(gpus[0].vram_total_mb, 1536);
        assert_eq!(gpus[0].driver_version, "Intel");
        assert_eq!(gpus[0].backend, "Metal");

        assert_eq!(gpus[1].name, "AMD Radeon Pro 5500M");
        assert_eq!(gpus[1].vram_total_mb, 4096);
        assert_eq!(gpus[1].driver_version, "AMD");
        assert_eq!(gpus[1].backend, "Metal");
    }

    #[test]
    fn select_llama_assets_for_supports_windows_macos_intel_arm_and_linux() {
        let d = Some("sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".into());
        let assets = vec![
            GitHubAsset {
                name: "llama-b12800-bin-win-cuda-12.4-x64.zip".into(),
                browser_download_url: "https://example.com/win-cuda.zip".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "cudart-llama-bin-win-cuda-12.4-x64.zip".into(),
                browser_download_url: "https://example.com/win-cudart.zip".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "llama-b12800-bin-win-vulkan-x64.zip".into(),
                browser_download_url: "https://example.com/win-vk.zip".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "llama-b12800-bin-macos-arm64.tar.gz".into(),
                browser_download_url: "https://example.com/mac-arm64.tar.gz".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "llama-b12800-bin-macos-x64.tar.gz".into(),
                browser_download_url: "https://example.com/mac-x64.tar.gz".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "llama-b12800-bin-ubuntu-x64.tar.gz".into(),
                browser_download_url: "https://example.com/ubuntu-x64.tar.gz".into(),
                digest: d.clone(),
            },
            GitHubAsset {
                name: "llama-b12800-bin-ubuntu-vulkan-x64.zip".into(),
                browser_download_url: "https://example.com/ubuntu-vk.zip".into(),
                digest: d.clone(),
            },
        ];

        let win_cuda = select_llama_assets_for(&assets, "windows", "x86_64", "cuda");
        assert_eq!(win_cuda.len(), 2);
        assert_eq!(win_cuda[0].name, "llama-b12800-bin-win-cuda-12.4-x64.zip");
        assert!(win_cuda[0].expected_sha256.is_some());

        let win_vk = select_llama_assets_for(&assets, "windows", "x86_64", "vulkan");
        assert_eq!(win_vk.len(), 1);
        assert_eq!(win_vk[0].name, "llama-b12800-bin-win-vulkan-x64.zip");

        let mac_intel = select_llama_assets_for(&assets, "macos", "x86_64", "cuda");
        assert_eq!(mac_intel.len(), 1);
        assert_eq!(mac_intel[0].name, "llama-b12800-bin-macos-x64.tar.gz");

        let mac_arm = select_llama_assets_for(&assets, "macos", "aarch64", "cuda");
        assert_eq!(mac_arm.len(), 1);
        assert_eq!(mac_arm[0].name, "llama-b12800-bin-macos-arm64.tar.gz");

        let linux_cpu = select_llama_assets_for(&assets, "linux", "x86_64", "cuda");
        assert_eq!(linux_cpu.len(), 1);
        assert_eq!(linux_cpu[0].name, "llama-b12800-bin-ubuntu-x64.tar.gz");

        let linux_vk = select_llama_assets_for(&assets, "linux", "x86_64", "vulkan");
        assert_eq!(linux_vk.len(), 1);
        assert_eq!(linux_vk[0].name, "llama-b12800-bin-ubuntu-vulkan-x64.zip");

        // Legacy .zip format still matches on macOS Intel when .tar.gz is absent
        let legacy_mac_zip = vec![GitHubAsset {
            name: "llama-b12000-bin-macos-x64.zip".into(),
            browser_download_url: "https://example.com/mac-x64.zip".into(),
            digest: None,
        }];
        let mac_zip_picked = select_llama_assets_for(&legacy_mac_zip, "macos", "x86_64", "cuda");
        assert_eq!(mac_zip_picked[0].name, "llama-b12000-bin-macos-x64.zip");
        assert!(mac_zip_picked[0].expected_sha256.is_none());
    }

    #[test]
    fn pick_release_assets_skips_dummy_v1_tag_and_picks_compatible_build() {
        let dummy = GitHubRelease {
            tag_name: "v1.0.0".into(),
            assets: vec![GitHubAsset {
                name: "nightly-tag.txt".into(),
                browser_download_url: "https://example.com/nightly-tag.txt".into(),
                digest: None,
            }],
        };
        let b12621 = GitHubRelease {
            tag_name: "b12621".into(),
            assets: vec![
                GitHubAsset {
                    name: "llama-b12621-bin-win-cuda-12.4-x64.zip".into(),
                    browser_download_url: "https://example.com/cuda12.zip".into(),
                    digest: Some("sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".into()),
                },
                GitHubAsset {
                    name: "cudart-llama-bin-win-cuda-12.4-x64.zip".into(),
                    browser_download_url: "https://example.com/cudart12.zip".into(),
                    digest: Some("sha256:bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb".into()),
                },
                GitHubAsset {
                    name: "llama-b12621-bin-macos-arm64.zip".into(),
                    browser_download_url: "https://example.com/macos-arm64.zip".into(),
                    digest: Some("sha256:cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc".into()),
                },
                GitHubAsset {
                    name: "llama-b12621-bin-macos-x64.tar.gz".into(),
                    browser_download_url: "https://example.com/macos-x64.tar.gz".into(),
                    digest: Some("sha256:dddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddddd".into()),
                },
                GitHubAsset {
                    name: "llama-b12621-bin-ubuntu-x64.zip".into(),
                    browser_download_url: "https://example.com/ubuntu.zip".into(),
                    digest: Some("sha256:eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee".into()),
                },
            ],
        };
        let b12620 = GitHubRelease {
            tag_name: "b12620".into(),
            assets: vec![
                GitHubAsset {
                    name: "llama-b12620-bin-win-vulkan-x64.zip".into(),
                    browser_download_url: "https://example.com/vulkan.zip".into(),
                    digest: None,
                },
                GitHubAsset {
                    name: "llama-b12620-bin-ubuntu-vulkan-x64.zip".into(),
                    browser_download_url: "https://example.com/ubuntu-vulkan.zip".into(),
                    digest: None,
                },
            ],
        };

        let releases = vec![dummy, b12621, b12620];
        let picked = pick_release_assets(&releases, "cuda").unwrap();
        assert_eq!(picked.0, "b12621");
        assert!(!picked.1.is_empty());

        #[cfg(target_os = "windows")]
        {
            assert_eq!(picked.1.len(), 2);
            let vk = pick_release_assets(&releases, "vulkan").unwrap();
            assert_eq!(vk.0, "b12620");
            assert_eq!(vk.1[0].name, "llama-b12620-bin-win-vulkan-x64.zip");
        }
    }

    #[test]
    fn llama_asset_digest_parser_and_checksum_manifest_verify_strictly() {
        assert_eq!(
            parse_github_sha256_digest(Some(
                "sha256:ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789"
            )),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789".into())
        );
        assert!(parse_github_sha256_digest(Some("sha256:tooshort")).is_none());
        assert!(parse_github_sha256_digest(Some("md5:0123456789abcdef0123456789abcdef")).is_none());

        let manifest = "\
# release checksums
1111111111111111111111111111111111111111111111111111111111111111  *llama-b12800-bin-win-vulkan-x64.zip
nothex  llama-b12800-bin-ubuntu-x64.tar.gz
";
        assert_eq!(
            parse_checksum_manifest_for_file(manifest, "llama-b12800-bin-win-vulkan-x64.zip"),
            Some("1111111111111111111111111111111111111111111111111111111111111111".into())
        );
        assert!(parse_checksum_manifest_for_file(manifest, "llama-b12800-bin-ubuntu-x64.tar.gz").is_none());
    }

    #[tokio::test]
    async fn download_jobs_preserve_stable_slot_order_across_progress_updates() {
        let mgr = DownloadManager::new();
        let make_job = |id: &str, seq: u64, updated_secs_offset: i64| DownloadJob {
            id: id.into(),
            seq,
            repo_id: "org/repo".into(),
            filename: format!("model-{seq}.gguf"),
            url: format!("https://huggingface.co/org/repo/resolve/main/model-{seq}.gguf"),
            dest_path: format!("/tmp/model-{seq}.gguf"),
            part_path: format!("/tmp/model-{seq}.gguf.part"),
            expected_sha256: None,
            bytes_downloaded: 100 * seq,
            total_bytes: 1000,
            speed_mbps: 12.0,
            status: DownloadStatus::Downloading,
            error: None,
            updated_at: Utc::now() + chrono::Duration::seconds(updated_secs_offset),
        };
        {
            let mut guard = mgr.jobs.write().await;
            guard.insert("a".into(), make_job("a", 1, 5));
            guard.insert("b".into(), make_job("b", 2, 1));
            guard.insert("c".into(), make_job("c", 3, 20));
        }
        // Progress updates mutating updated_at must NOT swap row positions.
        {
            let mut guard = mgr.jobs.write().await;
            if let Some(j) = guard.get_mut("a") {
                j.updated_at = Utc::now() + chrono::Duration::seconds(99);
            }
            if let Some(j) = guard.get_mut("b") {
                j.updated_at = Utc::now() - chrono::Duration::seconds(50);
            }
        }
        let ordered = mgr.list_jobs().await;
        let ids: Vec<&str> = ordered.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }

    #[tokio::test]
    async fn download_manager_pause_unblocks_resume_and_isolates_generations() {
        let mgr = DownloadManager::new();
        let dir = std::env::temp_dir().join(format!("cinder_dl_test_{}", Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let part_path = dir.join("model.gguf.part");
        std::fs::write(&part_path, b"partial").unwrap();

        let job = DownloadJob {
            id: "job_1".into(),
            seq: 1,
            repo_id: "org/repo".into(),
            filename: "model.gguf".into(),
            url: "https://huggingface.co/org/repo/resolve/main/model.gguf".into(),
            dest_path: dir.join("model.gguf").to_string_lossy().to_string(),
            part_path: part_path.to_string_lossy().to_string(),
            expected_sha256: None,
            bytes_downloaded: 7,
            total_bytes: 100,
            speed_mbps: 1.0,
            status: DownloadStatus::Downloading,
            error: None,
            updated_at: Utc::now(),
        };

        let (tx1, _rx1) = watch::channel(false);
        let (tx2, _rx2) = watch::channel(false);
        mgr.jobs.write().await.insert("job_1".into(), job);
        mgr.generations.write().await.insert("job_1".into(), 1);
        mgr.cancels.write().await.insert("job_1".into(), (1, tx1));

        // Pause must immediately remove the cancel handle so rapid resume isn't blocked.
        assert!(mgr.pause_job("job_1").await);
        assert!(!mgr.cancels.read().await.contains_key("job_1"));
        assert_eq!(
            mgr.jobs.read().await.get("job_1").unwrap().status,
            DownloadStatus::Paused
        );

        // Simulate a rapid resume under generation 2 before generation 1 finishes unwinding.
        mgr.generations.write().await.insert("job_1".into(), 2);
        mgr.cancels.write().await.insert("job_1".into(), (2, tx2));
        if let Some(j) = mgr.jobs.write().await.get_mut("job_1") {
            j.status = DownloadStatus::Downloading;
        }

        // Old generation 1 finishing must NOT overwrite gen 2 status, remove tx2, or delete part_path.
        finish_download_task(
            &mgr.jobs,
            &mgr.cancels,
            &mgr.generations,
            "job_1",
            1,
            &part_path,
            Ok(DownloadOutcome::Cancelled),
        )
        .await;

        assert!(mgr.cancels.read().await.contains_key("job_1"));
        assert_eq!(mgr.cancels.read().await.get("job_1").unwrap().0, 2);
        assert_eq!(
            mgr.jobs.read().await.get("job_1").unwrap().status,
            DownloadStatus::Downloading
        );
        assert!(part_path.exists());

        // Active generation 2 completing cleanly updates status and removes tx2.
        finish_download_task(
            &mgr.jobs,
            &mgr.cancels,
            &mgr.generations,
            "job_1",
            2,
            &part_path,
            Ok(DownloadOutcome::Completed),
        )
        .await;

        assert!(!mgr.cancels.read().await.contains_key("job_1"));
        assert_eq!(
            mgr.jobs.read().await.get("job_1").unwrap().status,
            DownloadStatus::Completed
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn start_local_model_preserves_hybrid_privacy_mode() {
        use harness_net::PrivacyMode;

        let dir = std::env::temp_dir().join(format!(
            "cinder_models_privacy_{}",
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = ServerManager::new(dir.clone());
        let gate = NetworkGate::new(PrivacyMode::Hybrid).unwrap();
        let model = LocalModelEntry {
            id: "local::nonexistent-privacy-check".into(),
            name: "Nonexistent Check".into(),
            source: LocalModelSource::VaultGguf,
            gguf_path: dir.join("missing.gguf").to_string_lossy().to_string(),
            ollama_tag: None,
            mmproj_path: None,
            size_bytes: 0,
            quant: "Q4_K_M".into(),
            is_embedding: false,
            is_valid_gguf: false,
            vram_fit: assess_vram_fit(0, 4096, 0),
        };

        let _ = mgr
            .start_local_model(&gate, &model, 18099, 4096, 0, false)
            .await;
        assert_eq!(gate.mode(), PrivacyMode::Hybrid);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_log_ring_buffer_truncates_utf8_and_summarizes_errors() {
        let mut buf = VecDeque::new();
        push_server_log_line(&mut buf, "   \r\n");
        assert!(buf.is_empty());

        let long_utf8 = format!("{}é", "a".repeat(330));
        push_server_log_line(&mut buf, &long_utf8);
        assert_eq!(buf.len(), 1);
        assert!(buf[0].ends_with('…'));
        assert!(buf[0].is_char_boundary(buf[0].len()));

        for i in 0..MAX_SERVER_LOG_LINES + 5 {
            push_server_log_line(&mut buf, &format!("line {i}\r"));
        }
        assert_eq!(buf.len(), MAX_SERVER_LOG_LINES);
        assert!(!buf.iter().any(|l| l.ends_with('\r')));
        assert_eq!(buf.back().map(String::as_str), Some("line 44"));

        let logs = vec![
            "ggml_cuda_init: found 1 CUDA devices".to_string(),
            "llama_kv_cache_init: size = 2048 MiB".to_string(),
            "ggml_backend_cuda_buffer_type_alloc_buffer: failed to allocate 14200.00 MiB".to_string(),
            "error: out of memory loading weights".to_string(),
        ];
        let summary = summarize_recent_server_logs(&logs).unwrap();
        assert!(summary.contains("failed to allocate"));
        assert!(summary.contains("out of memory"));

        let benign = vec!["srv: listening".to_string(), "ready".to_string()];
        assert_eq!(
            summarize_recent_server_logs(&benign).as_deref(),
            Some("srv: listening | ready")
        );
        assert_eq!(summarize_recent_server_logs(&[]), None);
    }

    #[test]
    fn assess_oom_risk_identifies_safe_tight_and_high_risk_configs() {
        let small = assess_vram_fit(4 * 1024 * 1024 * 1024, 8192, 12_288);
        let safe_res = assess_oom_risk(&small, 8192, 99, 12_288, 32_768);
        assert_eq!(safe_res.level, OomRiskLevel::Safe);

        let tight_model = assess_vram_fit(10 * 1024 * 1024 * 1024, 65_536, 12_288);
        let tight_res = assess_oom_risk(&tight_model, 65_536, 36, 12_288, 65_536);
        assert_eq!(tight_res.level, OomRiskLevel::VramTight);

        let huge_model = assess_vram_fit(40 * 1024 * 1024 * 1024, 32_768, 12_288);
        let oom_res = assess_oom_risk(&huge_model, 32_768, 99, 12_288, 16_384);
        assert_eq!(oom_res.level, OomRiskLevel::HighOomRisk);

        let cpu_huge = assess_vram_fit(20 * 1024 * 1024 * 1024, 8192, 0);
        let cpu_oom = assess_oom_risk(&cpu_huge, 8192, 0, 0, 16_384);
        assert_eq!(cpu_oom.level, OomRiskLevel::HighOomRisk);
    }

    #[test]
    fn kv_cache_scaling_decreases_monotonically_from_f16_to_q8_to_q4_and_scales_with_ctx() {
        let model_bytes = 8 * 1024 * 1024 * 1024;
        for ctx in [8192_u32, 16384, 32768, 65536] {
            let f16 = assess_vram_fit_with_kv(model_bytes, ctx, 12_288, KvCacheQuant::F16);
            let q8 = assess_vram_fit_with_kv(model_bytes, ctx, 12_288, KvCacheQuant::Q8_0);
            let q4 = assess_vram_fit_with_kv(model_bytes, ctx, 12_288, KvCacheQuant::Q4_0);
            assert!(
                f16.kv_cache_mb > q8.kv_cache_mb && q8.kv_cache_mb > q4.kv_cache_mb,
                "at ctx {ctx}: f16={}, q8={}, q4={}",
                f16.kv_cache_mb,
                q8.kv_cache_mb,
                q4.kv_cache_mb
            );
        }
        let c8 = assess_vram_fit_with_kv(model_bytes, 8192, 12_288, KvCacheQuant::Q8_0);
        let c32 = assess_vram_fit_with_kv(model_bytes, 32768, 12_288, KvCacheQuant::Q8_0);
        assert!(c32.kv_cache_mb >= c8.kv_cache_mb * 3);
    }

    #[test]
    fn parse_llama_timings_telemetry_extracts_tps_and_ttft() {
        let llama_json = serde_json::json!({
            "usage": { "completion_tokens": 50 },
            "timings": {
                "predicted_n": 50,
                "predicted_per_second": 74.5,
                "prompt_per_second": 620.0,
                "prompt_ms": 48.2
            }
        });
        let t1 = parse_llama_timings_telemetry(&llama_json, 720);
        assert_eq!(t1.last_completion_tokens, 50);
        assert!((t1.last_tokens_per_sec.unwrap() - 74.5).abs() < 0.01);
        assert_eq!(t1.last_ttft_ms, Some(48));

        let ollama_json = serde_json::json!({
            "eval_count": 60,
            "eval_duration": 1_000_000_000_u64,
            "prompt_eval_count": 20,
            "prompt_eval_duration": 50_000_000_u64
        });
        let t2 = parse_llama_timings_telemetry(&ollama_json, 1050);
        assert!((t2.last_tokens_per_sec.unwrap() - 60.0).abs() < 0.01);
        assert_eq!(t2.last_ttft_ms, Some(50));
    }
}

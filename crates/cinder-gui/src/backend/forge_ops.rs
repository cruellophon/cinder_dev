use super::*;

impl BackendHandle {
    pub fn start_local_model(self: &Arc<Self>, model_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let preset = snap.settings.model_launch_presets.get(&model_id).cloned();
            let eff_ctx = preset
                .as_ref()
                .map(|p| p.ctx_size)
                .unwrap_or(snap.settings.local_ctx_size);
            let eff_ngl = preset
                .as_ref()
                .map(|p| p.gpu_layers)
                .unwrap_or(snap.settings.local_gpu_layers);
            let eff_kv = KvCacheQuant::from_str_lossy(
                preset
                    .as_ref()
                    .map(|p| p.kv_cache_type.as_str())
                    .unwrap_or(&snap.settings.local_kv_cache_type),
            );
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let locals = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, eff_ctx, eff_kv)
            })
            .await
            .unwrap_or_default();
            let Some(model) = locals.iter().find(|m| m.id == model_id) else {
                h.toast("Local model not found.", true);
                return;
            };
            let fit_with_eff = assess_vram_fit_with_kv(
                model.size_bytes,
                eff_ctx,
                hw.primary_vram_mb,
                eff_kv,
            );
            let oom = harness_models::assess_oom_risk(
                &fit_with_eff,
                eff_ctx,
                eff_ngl,
                hw.primary_vram_mb,
                hw.system_ram_mb,
            );
            if oom.level == harness_models::OomRiskLevel::HighOomRisk {
                h.toast(format!("⚠ {}: {}", oom.summary, oom.detail), true);
            }
            match h
                .server_mgr
                .start_local_model_with_kv(
                    &h.gate,
                    model,
                    snap.settings.local_server_port,
                    eff_ctx,
                    eff_ngl,
                    snap.settings.expose_local_api,
                    eff_kv,
                )
                .await
            {
                Ok(_) => {
                    let _ = h
                        .store
                        .update(|s| {
                            s.settings.active_model_id = model_id.clone();
                        })
                        .await;
                    h.toast(format!("Serving {} on loopback", model.name), false);
                    h.emit_snapshot(true).await;
                }
                Err(e) => {
                    h.toast(e.to_string(), true);
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn benchmark_local_model(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match h.server_mgr.benchmark_active_server(&h.gate).await {
                Ok(t) => {
                    let tps_str = t
                        .last_tokens_per_sec
                        .map(|v| format!("{v:.1} tok/s"))
                        .unwrap_or_else(|| "- tok/s".into());
                    let ttft_str = t
                        .last_ttft_ms
                        .map(|ms| format!(" · TTFT {ms} ms"))
                        .unwrap_or_default();
                    h.toast(format!("Benchmark: {tps_str}{ttft_str}"), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn save_model_preset(
        self: &Arc<Self>,
        model_id: String,
        preset: Option<LocalModelPreset>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let label = model_id.clone();
            let removed = preset.is_none();
            let _ = h
                .store
                .update(|s| {
                    if let Some(p) = preset {
                        s.settings.model_launch_presets.insert(model_id, p);
                    } else {
                        s.settings.model_launch_presets.remove(&model_id);
                    }
                })
                .await;
            if removed {
                h.toast(format!("Cleared custom preset for {label}"), false);
            } else {
                h.toast(format!("Saved launch preset for {label}"), false);
            }
            h.emit_snapshot(false).await;
        });
    }

    pub fn stop_all_local_models(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match h.server_mgr.stop_all_local_models(&h.gate).await {
                Ok(unloaded) => {
                    let msg = if unloaded.is_empty() {
                        "Forge quenched — VRAM free.".into()
                    } else {
                        format!("Quenched {} — VRAM freed.", unloaded.join(", "))
                    };
                    h.toast(msg, false);
                    h.emit_snapshot(true).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn install_engine(self: &Arc<Self>, backend: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked engine download. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            h.toast(format!("Installing llama-server ({backend})..."), false);
            match h
                .server_mgr
                .install_llama_server(Arc::clone(&h.gate), &backend)
                .await
            {
                Ok(msg) => {
                    h.toast(msg, false);
                    h.emit_snapshot(true).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn set_vault_dir(self: &Arc<Self>, dir: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let p = PathBuf::from(dir.trim());
            if let Err(e) = std::fs::create_dir_all(&p) {
                h.toast(format!("Cannot create directory: {e}"), true);
                return;
            }
            let canon = clean_verbatim(
                std::fs::canonicalize(&p)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .to_string(),
            );
            let _ = h
                .store
                .update(|s| {
                    s.settings.model_vault_dir = canon.clone();
                })
                .await;
            h.toast(format!("Model vault updated: {canon}"), false);
            h.emit_snapshot(false).await;
        });
    }

    pub fn search_hf(self: &Arc<Self>, query: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked Hugging Face network access. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            let tok = h.store.snapshot().await.settings.api_keys.huggingface_token;
            match search_hf_gguf(&h.gate, &query, &tok).await {
                Ok(res) => h.send(BackendEvent::HfSearchResults(res)),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn inspect_hf_repo(self: &Arc<Self>, repo_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked Hugging Face network access. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            match inspect_hf_repo(
                &h.gate,
                &repo_id,
                &snap.settings.api_keys.huggingface_token,
                hw.primary_vram_mb,
                snap.settings.local_ctx_size,
            )
            .await
            {
                Ok(det) => h.send(BackendEvent::HfRepoInspected(det)),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn download_hf(
        self: &Arc<Self>,
        repo_id: String,
        filename: String,
        sha256: Option<String>,
        size_bytes: Option<u64>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked Hugging Face network access. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            let snap = h.store.snapshot().await;
            match h
                .download_mgr
                .start_hf_download(
                    Arc::clone(&h.gate),
                    PathBuf::from(&snap.settings.model_vault_dir),
                    repo_id,
                    filename.clone(),
                    sha256,
                    size_bytes,
                    snap.settings.api_keys.huggingface_token,
                )
                .await
            {
                Ok(_) => {
                    h.toast(format!("Downloading {filename}..."), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn pause_hf_download(self: &Arc<Self>, job_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h.download_mgr.pause_job(&job_id).await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn resume_hf_download(self: &Arc<Self>, job_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked Hugging Face network access. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            let tok = h.store.snapshot().await.settings.api_keys.huggingface_token;
            if let Err(e) = h
                .download_mgr
                .resume_job(&job_id, Arc::clone(&h.gate), tok)
                .await
            {
                h.toast(e.to_string(), true);
            }
            h.emit_snapshot(false).await;
        });
    }

    pub fn cancel_hf_download(self: &Arc<Self>, job_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h.download_mgr.cancel_job(&job_id).await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn save_keys(self: &Arc<Self>, patch: KeysPatch, verify_live: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    for k in &patch.clear_keys {
                        match k.as_str() {
                            "gemini" => {
                                s.settings.api_keys.gemini_api_key.clear();
                                s.verified_provider_models.remove("google_gemini");
                            }
                            "anthropic" => {
                                s.settings.api_keys.anthropic_api_key.clear();
                                s.verified_provider_models.remove("anthropic");
                            }
                            "openrouter" => {
                                s.settings.api_keys.openrouter_api_key.clear();
                                s.verified_provider_models.remove("open_router");
                            }
                            "openai_compat" => {
                                s.settings.api_keys.openai_compat_base_url.clear();
                                s.settings.api_keys.openai_compat_api_key.clear();
                                s.verified_provider_models.remove("open_ai_compat");
                            }
                            "huggingface" => s.settings.api_keys.huggingface_token.clear(),
                            "brave" => s.settings.api_keys.brave_search_api_key.clear(),
                            _ => {}
                        }
                    }
                    if let Some(v) = &patch.gemini_api_key {
                        if !v.is_empty() {
                            s.settings.api_keys.gemini_api_key = v.clone();
                        }
                    }
                    if let Some(v) = &patch.anthropic_api_key {
                        if !v.is_empty() {
                            s.settings.api_keys.anthropic_api_key = v.clone();
                        }
                    }
                    if let Some(v) = &patch.openrouter_api_key {
                        if !v.is_empty() {
                            s.settings.api_keys.openrouter_api_key = v.clone();
                        }
                    }
                    if let Some(v) = &patch.openai_compat_base_url {
                        s.settings.api_keys.openai_compat_base_url = v.clone();
                    }
                    if let Some(v) = &patch.openai_compat_api_key {
                        if !v.is_empty() {
                            s.settings.api_keys.openai_compat_api_key = v.clone();
                        }
                    }
                    if let Some(v) = &patch.huggingface_token {
                        if !v.is_empty() {
                            s.settings.api_keys.huggingface_token = v.clone();
                        }
                    }
                    if let Some(v) = &patch.brave_search_api_key {
                        if !v.is_empty() {
                            s.settings.api_keys.brave_search_api_key = v.clone();
                        }
                    }
                })
                .await;

            if verify_live {
                if h.gate.mode() == PrivacyMode::StrictLocal {
                    h.toast(
                        "API keys saved locally. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover to verify online.",
                        true,
                    );
                } else {
                    match verify_and_discover_provider_models(&h.gate, &h.store).await {
                        Ok(statuses) => {
                            h.send(BackendEvent::ProviderVerifyResults(statuses));
                            h.toast("Live-probed and updated reachable models.", false);
                        }
                        Err(e) => h.toast(e.to_string(), true),
                    }
                }
            } else {
                h.toast("API keys updated locally.", false);
            }
            h.emit_snapshot(false).await;
        });
    }

    pub fn sync_google(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    "Strict Local Mode blocked Google model sync. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                    true,
                );
                return;
            }
            let key = h.store.snapshot().await.settings.api_keys.gemini_api_key;
            match sync_google_models(&h.gate, &key).await {
                Ok(discovered) => {
                    let count = discovered.len();
                    let _ = h
                        .store
                        .update(|s| {
                            s.blocked_models
                                .retain(|id, _| !id.starts_with("gemini-") && !id.starts_with("gemma-"));
                            s.synced_google_models = discovered.clone();
                            s.verified_provider_models
                                .insert("google_gemini".to_string(), discovered);
                            if !s.settings.active_model_id.starts_with("local::") {
                                let (cat, _) = compute_catalog_and_quotas(s);
                                if !cat
                                    .iter()
                                    .any(|c| c.id == s.settings.active_model_id && c.reachable)
                                {
                                    if let Some(first) = cat.iter().find(|c| c.reachable) {
                                        s.settings.active_model_id = first.id.clone();
                                    }
                                }
                            }
                        })
                        .await;
                    h.toast(format!("Live-probed {count} reachable Google models."), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn add_custom_model(self: &Arc<Self>, id: String, display_name: Option<String>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let clean = id.trim().to_string();
            if clean.is_empty() {
                h.toast("Model ID cannot be empty.", true);
                return;
            }
            let lower = clean.to_ascii_lowercase();
            let provider = if lower.starts_with("gemini-") || lower.starts_with("gemma-") {
                ProviderKind::GoogleGemini
            } else if lower.starts_with("claude-") {
                ProviderKind::Anthropic
            } else if lower.contains('/') {
                ProviderKind::OpenRouter
            } else {
                ProviderKind::OpenAiCompat
            };

            if provider == ProviderKind::GoogleGemini && h.gate.mode() == PrivacyMode::Hybrid {
                let key = h.store.snapshot().await.settings.api_keys.gemini_api_key;
                if !key.trim().is_empty() && !probe_gemini_model_live(&h.gate, &key, &clean).await
                {
                    h.toast(
                        format!("Model '{clean}' failed live probe (404 / limit: 0)."),
                        true,
                    );
                    return;
                }
            }

            let disp = display_name
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| clean.clone());
            let entry = ModelCatalogEntry {
                id: clean.clone(),
                display_name: disp.clone(),
                provider,
                context_window: 1_000_000,
                supports_thinking: true,
                supports_tools: !lower.starts_with("gemma"),
                supports_vision: true,
                tier_note: "Custom registered model".into(),
                quota_limit: Some(ModelQuotaLimit {
                    rpm_limit: 500,
                    tpm_limit: 2_000_000,
                    rpd_limit: 5_000,
                    daily_token_limit: 15_000_000,
                }),
                reachable: true,
                reachability_reason: "Custom registered model".into(),
                antigravity_alias: Some(disp),
                requires_payment: false,
                prompt_price_per_token: None,
                completion_price_per_token: None,
            };
            let _ = h
                .store
                .update(|s| {
                    s.blocked_models.remove(&clean);
                    s.custom_models.retain(|m| m.id != clean);
                    s.custom_models.push(entry.clone());
                    let pk = provider_key_name(provider).to_string();
                    let list = s.verified_provider_models.entry(pk).or_default();
                    if !list.iter().any(|m| m.id == clean) {
                        list.push(entry.clone());
                    }
                    if provider == ProviderKind::GoogleGemini
                        && !s.synced_google_models.iter().any(|m| m.id == clean)
                    {
                        s.synced_google_models.push(entry);
                    }
                })
                .await;
            h.toast(format!("Registered custom model {clean}"), false);
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_quota_tier(self: &Arc<Self>, tier: QuotaTier) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    s.settings.quota_tier = tier;
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn save_ui_and_orch(
        self: &Arc<Self>,
        ui: Option<UiCustomization>,
        orchestrator: Option<OrchestratorConfig>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    if let Some(mut u) = ui {
                        // Preserve latest debounced geometry/editor layout prefs written by `save_ui_layout_prefs`
                        // even if the caller edited a snapshot from before the latest resize.
                        u.window_width = s.settings.ui.window_width;
                        u.window_height = s.settings.ui.window_height;
                        u.window_maximized = s.settings.ui.window_maximized;
                        u.sidebar_width = s.settings.ui.sidebar_width;
                        u.stage_width = s.settings.ui.stage_width;
                        u.terminal_height = s.settings.ui.terminal_height;
                        u.editor_line_numbers = s.settings.ui.editor_line_numbers;
                        u.editor_word_wrap = s.settings.ui.editor_word_wrap;
                        s.settings.ui = u;
                    }
                    if let Some(o) = orchestrator {
                        s.settings.orchestrator = o;
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn save_ui_layout_prefs(self: &Arc<Self>, patch: UiLayoutPrefsPatch) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    if let Some(w) = patch.window_width {
                        s.settings.ui.window_width = Some(w);
                    }
                    if let Some(ht) = patch.window_height {
                        s.settings.ui.window_height = Some(ht);
                    }
                    if let Some(m) = patch.window_maximized {
                        s.settings.ui.window_maximized = m;
                    }
                    if let Some(sw) = patch.sidebar_width {
                        s.settings.ui.sidebar_width = Some(sw);
                    }
                    if let Some(st) = patch.stage_width {
                        s.settings.ui.stage_width = Some(st);
                    }
                    if let Some(th) = patch.terminal_height {
                        s.settings.ui.terminal_height = Some(th);
                    }
                    if let Some(ln) = patch.editor_line_numbers {
                        s.settings.ui.editor_line_numbers = ln;
                    }
                    if let Some(ww) = patch.editor_word_wrap {
                        s.settings.ui.editor_word_wrap = ww;
                    }
                })
                .await;
        });
    }

    pub fn toggle_favorite_model(self: &Arc<Self>, model_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let clean = model_id.trim().to_string();
            if clean.is_empty() {
                return;
            }
            let added = h
                .store
                .update(|s| {
                    if let Some(pos) = s
                        .settings
                        .favorite_models
                        .iter()
                        .position(|m| m.eq_ignore_ascii_case(&clean))
                    {
                        s.settings.favorite_models.remove(pos);
                        false
                    } else {
                        s.settings.favorite_models.push(clean.clone());
                        true
                    }
                })
                .await
                .unwrap_or(false);
            h.toast(
                if added {
                    format!("Pinned {clean} to favorites.")
                } else {
                    format!("Removed {clean} from favorites.")
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_session_spend_warn(self: &Arc<Self>, usd: Option<f64>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let clean = usd.filter(|v| v.is_finite() && *v > 0.0);
            let _ = h
                .store
                .update(|s| {
                    s.settings.session_spend_warn_usd = clean;
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn update_settings(self: &Arc<Self>, f: impl FnOnce(&mut AppSettings) + Send + 'static) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let prev = h.store.snapshot().await.settings.active_model_id;
            let now_model = h
                .store
                .update(|s| {
                    f(&mut s.settings);
                    s.settings.active_model_id.clone()
                })
                .await
                .unwrap_or_default();
            if prev.starts_with("local::") && !now_model.starts_with("local::") {
                let _ = h.server_mgr.stop_all_local_models(&h.gate).await;
            }
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_workspace_uni_mode(
        self: &Arc<Self>,
        workspace_path: String,
        is_uni: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let norm_target = workspace_path.trim().replace('\\', "/");
            let _ = h
                .store
                .update(|s| {
                    if let Some(ws) = s.workspaces.iter_mut().find(|w| {
                        w.path.replace('\\', "/").eq_ignore_ascii_case(&norm_target)
                    }) {
                        ws.is_uni_project = is_uni;
                    }
                })
                .await;
            h.toast(
                if is_uni {
                    "Uni & Study Mode enabled for this workspace."
                } else {
                    "Uni & Study Mode disabled for this workspace."
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_workspace_trusted(self: &Arc<Self>, workspace_path: String, trusted: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    let pb = PathBuf::from(&workspace_path);
                    if trusted {
                        s.settings.trust_workspace(&pb);
                    } else {
                        s.settings.untrust_workspace(&pb);
                    }
                })
                .await;
            h.toast(
                if trusted {
                    "Trusted workspace instructions for this folder."
                } else {
                    "Revoked workspace instruction trust."
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_privacy(self: &Arc<Self>, mode: PrivacyMode) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            h.gate.set_mode(mode);
            let _ = h
                .store
                .update(|s| {
                    s.settings.privacy_mode = mode;
                })
                .await;
            h.toast(
                if mode == PrivacyMode::StrictLocal {
                    "Strict Local Mode active — external sockets blocked."
                } else {
                    "Hybrid Mode active — cloud APIs & curated installers allowed."
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn clear_audit(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            h.gate.clear_audit();
            h.emit_snapshot(false).await;
        });
    }
}

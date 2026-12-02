use super::*;

impl BackendHandle {
    pub(super) async fn hardware_snapshot(&self, force_refresh: bool) -> HardwareReport {
        if !force_refresh {
            if let Some(hw) = self.cached_hardware.read().await.clone() {
                return hw;
            }
        }
        let hw = tokio::task::spawn_blocking(probe_hardware)
            .await
            .unwrap_or_else(|_| probe_hardware());
        *self.cached_hardware.write().await = Some(hw.clone());
        hw
    }

    pub(super) async fn toolchains_snapshot(&self, force_refresh: bool) -> Arc<Vec<ToolchainStatus>> {
        if !force_refresh {
            if let Some(tc) = self.cached_toolchains.read().await.as_ref() {
                return Arc::clone(tc);
            }
        }
        let paths_tc = self.store.paths().clone();
        let tc = Arc::new(
            tokio::task::spawn_blocking(move || probe_toolchains(&paths_tc))
                .await
                .unwrap_or_default(),
        );
        *self.cached_toolchains.write().await = Some(Arc::clone(&tc));
        tc
    }

    pub(super) async fn invalidate_ws_scan_cache(&self) {
        *self.cached_ws_scan.write().await = None;
    }

    pub(super) async fn invalidate_local_models_cache(&self) {
        *self.cached_local_models.write().await = None;
    }

    pub(super) async fn build_snapshot(&self, probe_live_server: bool) -> UiSnapshot {
        let snap = self.store.snapshot().await;
        let hw = self.hardware_snapshot(probe_live_server).await;

        let vault = snap.settings.model_vault_dir.clone();
        let vram = hw.primary_vram_mb;
        let ctx_sz = snap.settings.local_ctx_size;
        let kv_q_str = snap.settings.local_kv_cache_type.clone();
        let local_models = if !probe_live_server {
            self.cached_local_models
                .read()
                .await
                .as_ref()
                .and_then(|(d, v, c, k, ts, list)| {
                    if d == &vault
                        && *v == vram
                        && *c == ctx_sz
                        && k == &kv_q_str
                        && ts.elapsed() < std::time::Duration::from_secs(12)
                    {
                        Some(list.clone())
                    } else {
                        None
                    }
                })
        } else {
            None
        };
        let local_models = match local_models {
            Some(cached) => cached,
            None => {
                let v_dir = vault.clone();
                let kv_q = KvCacheQuant::from_str_lossy(&kv_q_str);
                let fresh = tokio::task::spawn_blocking(move || {
                    scan_local_models_with_kv(Path::new(&v_dir), vram, ctx_sz, kv_q)
                })
                .await
                .unwrap_or_default();
                *self.cached_local_models.write().await = Some((
                    vault,
                    vram,
                    ctx_sz,
                    kv_q_str,
                    std::time::Instant::now(),
                    fresh.clone(),
                ));
                fresh
            }
        };

        let (cloud_catalog, cloud_quotas) = self.store.build_cloud_catalog_and_quotas().await;
        let cloud_catalog = Arc::new(cloud_catalog);
        let engine_status = self.server_mgr.engine_status(&self.gate).await;
        let server_status = if probe_live_server {
            self.server_mgr.server_status_with_probe(&self.gate).await
        } else {
            self.server_mgr.server_status().await
        };
        let downloads = self.download_mgr.list_jobs().await;
        let privacy_audit = self.gate.audit_summary();
        let live_activity = self.store.get_activity().await;

        let ws_str = snap.settings.active_workspace_path.clone();
        let cached_ws = if !probe_live_server {
            self.cached_ws_scan
                .read()
                .await
                .as_ref()
                .and_then(|(p_key, ts, tree, git, deps)| {
                    if p_key == &ws_str && ts.elapsed() < std::time::Duration::from_secs(3) {
                        Some((Arc::clone(tree), git.clone(), Arc::clone(deps)))
                    } else {
                        None
                    }
                })
        } else {
            None
        };

        let ws_root = Path::new(&ws_str);
        let prev_vault = self.cached_vault.read().await.clone();
        let (workspace_tree, git_status, project_deps, vault) = match cached_ws {
            Some((tree, git, deps)) => {
                let v = if let Some(pv) = prev_vault {
                    if pv.workspace_path == ws_str {
                        pv
                    } else {
                        let ws_v = ws_str.clone();
                        Arc::new(
                            tokio::task::spawn_blocking(move || {
                                let p = Path::new(&ws_v);
                                if p.exists() {
                                    VaultIndex::scan_incremental(p, None)
                                } else {
                                    VaultIndex::default()
                                }
                            })
                            .await
                            .unwrap_or_default(),
                        )
                    }
                } else {
                    Arc::new(VaultIndex::default())
                };
                (tree, git, deps, v)
            }
            None => {
                let ws_tree_str = ws_str.clone();
                let (tree, git, deps, v) = tokio::task::spawn_blocking(move || {
                    let p = Path::new(&ws_tree_str);
                    if p.exists() {
                        (
                            Arc::new(list_workspace_tree(p, 600)),
                            inspect_git_status(p),
                            Arc::new(inspect_project_dependencies(p)),
                            Arc::new(VaultIndex::scan_incremental(p, prev_vault.as_deref())),
                        )
                    } else {
                        (
                            Arc::new(Vec::new()),
                            GitWorkspaceStatus::default(),
                            Arc::new(ProjectDependenciesOverview::default()),
                            Arc::new(VaultIndex::default()),
                        )
                    }
                })
                .await
                .unwrap_or_else(|_| {
                    (
                        Arc::new(Vec::new()),
                        GitWorkspaceStatus::default(),
                        Arc::new(ProjectDependenciesOverview::default()),
                        Arc::new(VaultIndex::default()),
                    )
                });
                *self.cached_ws_scan.write().await = Some((
                    ws_str.clone(),
                    std::time::Instant::now(),
                    Arc::clone(&tree),
                    git.clone(),
                    Arc::clone(&deps),
                ));
                (tree, git, deps, v)
            }
        };
        if !vault.workspace_path.is_empty() {
            *self.cached_vault.write().await = Some(Arc::clone(&vault));
        }

        let global_skills = self.store.paths().skills_dir();
        let workspace_rules = load_workspace_rules(ws_root);
        let skills = list_skills_with_global(ws_root, Some(&global_skills));
        let skill_ledger = load_skill_ledger(&self.store.paths().skill_ledger_file());
        let memory = load_memory_snapshot(self.store.paths(), ws_root);

        let toolchains = self.toolchains_snapshot(probe_live_server).await;
        let plugins_catalog = Arc::new(list_plugin_catalog_with_status(
            self.store.paths(),
            &snap.mcp_servers,
        ));
        let install_jobs = self.install_jobs.list().await;
        let scheduled_jobs = load_scheduled_jobs(self.store.paths());
        let automation_runs = load_automation_runs(self.store.paths());
        let unread_inbox_count = automation_runs.iter().filter(|r| r.unread).count();
        let vram_history = self.vram_history.read().await.iter().copied().collect();

        // Refresh OpenRouter credit balance in the background (cached 120s, Hybrid mode only)
        let or_key = snap.settings.api_keys.openrouter_api_key.trim().to_string();
        if !or_key.is_empty() && self.gate.mode() == harness_net::PrivacyMode::Hybrid {
            let needs_refresh = self
                .cached_openrouter_credits
                .read()
                .await
                .as_ref()
                .map(|(_, _, ts)| ts.elapsed().as_secs() >= 120)
                .unwrap_or(true);
            if needs_refresh {
                if let Some((rem, total)) =
                    harness_providers::fetch_openrouter_credits(&self.gate, &or_key).await
                {
                    *self.cached_openrouter_credits.write().await =
                        Some((rem, total, std::time::Instant::now()));
                }
            }
        } else if or_key.is_empty() {
            *self.cached_openrouter_credits.write().await = None;
        }

        let active_session = snap
            .sessions
            .iter()
            .find(|s| s.id == snap.settings.active_session_id)
            .cloned()
            .or_else(|| snap.sessions.first().cloned());

        let workspace_instruction_files = active_session
            .as_ref()
            .map(|s| s.workspace_path.trim())
            .filter(|p| !p.is_empty())
            .map(|p| list_workspace_instruction_files(Path::new(p)))
            .unwrap_or_default();

        let sessions = snap
            .sessions
            .iter()
            .map(|s| {
                let message_texts = s
                    .messages
                    .iter()
                    .rev()
                    .filter_map(|m| {
                        let t = m.content.trim();
                        if t.is_empty() {
                            None
                        } else {
                            Some(truncate_chars(t, 400))
                        }
                    })
                    .take(24)
                    .collect();
                let estimated_cost_usd = estimate_session_cost_usd(s, &cloud_catalog);
                SessionSummary {
                    id: s.id.clone(),
                    title: s.title.clone(),
                    workspace_path: s.workspace_path.clone(),
                    mode: s.mode,
                    message_count: s.messages.len(),
                    updated_at: s.updated_at,
                    message_texts,
                    pinned: s.pinned,
                    archived: s.archived,
                    estimated_cost_usd,
                }
            })
            .collect();

        let mut settings = snap.settings;
        settings.privacy_mode = privacy_audit.privacy_mode;

        let scratch_files = match active_session.as_ref() {
            Some(s) if s.workspace_path.trim().is_empty() => {
                let sdir = self.store.paths().session_scratch_dir(&s.id);
                if sdir.is_dir() {
                    list_workspace_tree(&sdir, 32)
                        .into_iter()
                        .filter(|n| !n.is_dir && !n.rel_path.starts_with(".cinder_tmp"))
                        .collect()
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        };

        UiSnapshot {
            settings,
            workspaces: snap.workspaces,
            sessions,
            active_session,
            workspace_tree,
            scratch_files,
            vault,
            git_status,
            workspace_rules,
            workspace_instruction_files,
            skills,
            skill_ledger,
            memory,
            hardware: hw,
            local_models,
            cloud_catalog,
            cloud_quotas,
            custom_models: snap.custom_models,
            mcp_servers: snap.mcp_servers,
            engine_status,
            server_status,
            downloads,
            privacy_audit,
            live_activity,
            toolchains,
            plugins_catalog,
            project_deps,
            install_jobs,
            scheduled_jobs,
            automation_runs,
            unread_inbox_count,
            vram_history,
            openrouter_credits: self.cached_openrouter_credits.read().await.as_ref().map(|(r, t, _)| (*r, *t)),
        }
    }

    pub(super) async fn emit_snapshot(&self, probe_live_server: bool) {
        let snap = self.build_snapshot(probe_live_server).await;
        self.send(BackendEvent::FullSnapshot(Box::new(snap)));
    }

    pub fn refresh_state(self: &Arc<Self>, probe_live_server: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            h.emit_snapshot(probe_live_server).await;
        });
    }
}

pub fn estimate_session_cost_usd(session: &Session, catalog: &[ModelCatalogEntry]) -> f64 {
    harness_store::estimate_session_cost_usd(session, catalog)
}

use super::*;

impl BackendHandle {
    #[allow(clippy::too_many_arguments)]
    pub fn send_prompt(
        self: &Arc<Self>,
        session_id: String,
        message: String,
        mode: AgentMode,
        model_id: String,
        compare_model_b: Option<String>,
        attached_files: Vec<String>,
        attachments: Vec<MediaAttachment>,
    ) {
        self.send_prompt_with_routing(
            session_id,
            message,
            mode,
            model_id,
            compare_model_b,
            attached_files,
            attachments,
            true,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn send_prompt_with_routing(
        self: &Arc<Self>,
        session_id: String,
        message: String,
        mode: AgentMode,
        model_id: String,
        compare_model_b: Option<String>,
        attached_files: Vec<String>,
        attachments: Vec<MediaAttachment>,
        allow_auto_outsource: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let active_model = if model_id.is_empty() {
                snap.settings.active_model_id.clone()
            } else {
                model_id
            };
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            let res = harness_core::run_turn_with_routing(
                &ctx,
                &session_id,
                &message,
                mode,
                &active_model,
                compare_model_b.as_deref(),
                attached_files,
                attachments,
                allow_auto_outsource,
            )
            .await;

            if h.store.snapshot().await.settings.ui.unload_after_turn
                && active_model.starts_with("local::")
            {
                let _ = h.server_mgr.stop_all_local_models(&h.gate).await;
            }

            match res {
                Ok(sess) => {
                    h.send(BackendEvent::TurnFinished(Ok(sess)));
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => {
                    let err_text = e.to_string();
                    h.store.clear_activity().await;
                    let err_msg = ChatMessage {
                        id: Uuid::new_v4().to_string(),
                        role: "assistant".into(),
                        content: format!(
                            "> [!WARNING]\n> **Request failed ({active_model})**\n>\n> {err_text}"
                        ),
                        thinking: None,
                        model_id: Some(active_model.clone()),
                        latency_ms: Some(0),
                        prompt_tokens: Some(0),
                        completion_tokens: Some(0),
                        tool_calls: Vec::new(),
                        compare_partner: None,
                        checkpoint_id: None,
                        plan_artifact: None,
                        orchestrator_phases: Vec::new(),
                        attached_files: Vec::new(),
                        attachments: Vec::new(),
                        artifact_id: None,
                        fallback_from_model_id: None,
                        fallback_reason: None,
                        created_at: Utc::now(),
                    };
                    let updated_sess = h
                        .store
                        .update(|s| {
                            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                                sess.messages.push(err_msg);
                                sess.updated_at = Utc::now();
                                return Some(sess.clone());
                            }
                            None
                        })
                        .await
                        .ok()
                        .flatten();
                    h.toast(err_text.clone(), true);
                    if let Some(sess) = updated_sess {
                        h.send(BackendEvent::TurnFinished(Ok(sess)));
                    } else {
                        h.send(BackendEvent::TurnFinished(Err(err_text)));
                    }
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn enqueue_steering(&self, session_id: &str, note: String) {
        self.store.enqueue_steering(session_id, note);
        self.ctx.request_repaint();
    }

    pub fn remove_steering(&self, session_id: &str, idx: usize) {
        self.store.remove_steering(session_id, idx);
        self.ctx.request_repaint();
    }

    pub fn queued_steering(&self, session_id: &str) -> Vec<String> {
        self.store.list_steering(session_id)
    }

    pub fn abort_turn(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            h.store.request_abort();
            h.store.clear_activity().await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn approve_tool(self: &Arc<Self>, session_id: String, approve: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            match resolve_pending_approval(&ctx, &session_id, approve).await {
                Ok(sess) => {
                    h.send(BackendEvent::TurnFinished(Ok(sess)));
                    h.emit_snapshot(false).await;
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.store.clear_activity().await;
                    h.toast(msg.clone(), true);
                    h.send(BackendEvent::TurnFinished(Err(msg)));
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn answer_question(
        self: &Arc<Self>,
        session_id: String,
        selected_options: Vec<String>,
        custom_text: String,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            match answer_pending_question(&ctx, &session_id, selected_options, custom_text).await {
                Ok(sess) => {
                    h.send(BackendEvent::TurnFinished(Ok(sess)));
                    h.emit_snapshot(false).await;
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.store.clear_activity().await;
                    h.toast(msg.clone(), true);
                    h.send(BackendEvent::TurnFinished(Err(msg)));
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn resolve_fallback(
        self: &Arc<Self>,
        session_id: String,
        chosen_model_id: Option<String>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            match resolve_pending_fallback(&ctx, &session_id, chosen_model_id.as_deref()).await {
                Ok(sess) => {
                    h.send(BackendEvent::TurnFinished(Ok(sess)));
                    h.emit_snapshot(false).await;
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.store.clear_activity().await;
                    h.toast(msg.clone(), true);
                    h.send(BackendEvent::TurnFinished(Err(msg)));
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn retry_turn_with_model(
        self: &Arc<Self>,
        session_id: String,
        user_msg_index: usize,
        model_id: String,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match rewind_session_to_message(&h.store, &session_id, user_msg_index, false).await {
                Ok((updated_sess, prompt_text, attached_files, attachments)) => {
                    let mode = updated_sess.mode;
                    h.send(BackendEvent::ChatRewound {
                        session: updated_sess,
                        prompt_text: String::new(),
                        attached_files: Vec::new(),
                        attachments: Vec::new(),
                    });
                    h.send_prompt_with_routing(
                        session_id,
                        prompt_text,
                        mode,
                        model_id,
                        None,
                        attached_files,
                        attachments,
                        false,
                    );
                }
                Err(e) => {
                    h.toast(e.to_string(), true);
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    pub fn plan_action(
        self: &Arc<Self>,
        session_id: String,
        action: String,
        edited_markdown: Option<String>,
        feedback: Option<String>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram_mb = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram_mb, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            match handle_plan_review_action(&ctx, &session_id, &action, edited_markdown, feedback)
                .await
            {
                Ok(sess) => {
                    h.send(BackendEvent::TurnFinished(Ok(sess)));
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.store.clear_activity().await;
                    h.toast(msg.clone(), true);
                    h.send(BackendEvent::TurnFinished(Err(msg)));
                    h.emit_snapshot(false).await;
                }
            }
        });
    }

    async fn run_smart_compaction(&self, session_id: &str) -> anyhow::Result<Session> {
        let snap = self.store.snapshot().await;
        let active_model = snap.settings.active_model_id.clone();
        let compact_model = if self.gate.mode() == PrivacyMode::Hybrid
            && active_model.starts_with("local::")
        {
            let (catalog, quotas) = self.store.build_cloud_catalog_and_quotas().await;
            select_tier_cloud_model(
                &catalog,
                &quotas,
                &snap.settings.fallback_chain,
                CloudTier::Fast,
            )
            .unwrap_or(active_model)
        } else {
            active_model
        };
        let hw = self.hardware_snapshot(false).await;
        let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
        let local_models = if compact_model.starts_with("local::") {
            scan_local_models_with_kv(
                Path::new(&snap.settings.model_vault_dir),
                hw.primary_vram_mb,
                snap.settings.local_ctx_size,
                kv_q,
            )
        } else {
            Vec::new()
        };
        let ctx = HarnessContext {
            gate: &self.gate,
            store: &self.store,
            server_mgr: &self.server_mgr,
            local_models: &local_models,
        };
        compact_session_context_with_llm(&ctx, session_id, &compact_model).await
    }

    pub fn compact_chat(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match h.run_smart_compaction(&session_id).await {
                Ok(_) => {
                    h.toast("Compacted older conversation turns.", false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn rewind_chat(
        self: &Arc<Self>,
        session_id: String,
        message_index: usize,
        revert_files: bool,
        auto_retry: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match rewind_session_to_message(&h.store, &session_id, message_index, revert_files)
                .await
            {
                Ok((updated_sess, prompt_text, attached_files, attachments)) => {
                    if auto_retry {
                        let mode = updated_sess.mode;
                        h.send(BackendEvent::ChatRewound {
                            session: updated_sess,
                            prompt_text: String::new(),
                            attached_files: Vec::new(),
                            attachments: Vec::new(),
                        });
                        h.send_prompt(
                            session_id,
                            prompt_text,
                            mode,
                            String::new(),
                            None,
                            attached_files,
                            attachments,
                        );
                    } else {
                        h.send(BackendEvent::ChatRewound {
                            session: updated_sess,
                            prompt_text,
                            attached_files,
                            attachments,
                        });
                        h.toast(
                            if revert_files {
                                "Rewound conversation, restored files, and loaded prompt."
                            } else {
                                "Rewound conversation — prompt restored to composer."
                            },
                            false,
                        );
                        if revert_files {
                            h.invalidate_ws_scan_cache().await;
                        }
                        h.emit_snapshot(false).await;
                    }
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn checkpoint_file_action(
        self: &Arc<Self>,
        session_id: String,
        checkpoint_id: String,
        rel_path: String,
        revert: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = if revert {
                revert_checkpoint_file(&h.store, &session_id, &checkpoint_id, &rel_path).await
            } else {
                accept_checkpoint_file(&h.store, &session_id, &checkpoint_id, &rel_path).await
            };
            match res {
                Ok(_) => {
                    if revert {
                        h.invalidate_ws_scan_cache().await;
                    }
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn checkpoint_hunk_action(
        self: &Arc<Self>,
        session_id: String,
        checkpoint_id: String,
        rel_path: String,
        hunk_index: usize,
        revert: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = if revert {
                revert_checkpoint_hunk(&h.store, &session_id, &checkpoint_id, &rel_path, hunk_index)
                    .await
            } else {
                accept_checkpoint_hunk(&h.store, &session_id, &checkpoint_id, &rel_path, hunk_index)
                    .await
            };
            match res {
                Ok(_) => {
                    if revert {
                        h.invalidate_ws_scan_cache().await;
                    }
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn compact_context(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match h.run_smart_compaction(&session_id).await {
                Ok(_) => {
                    h.toast("Compacted conversation context.", false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn rollback_checkpoint(self: &Arc<Self>, session_id: String, checkpoint_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match rollback_entire_checkpoint(&h.store, &session_id, &checkpoint_id).await {
                Ok(_) => {
                    h.toast("Rolled back checkpoint.", false);
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn upsert_artifact(
        self: &Arc<Self>,
        session_id: String,
        title: String,
        kind: String,
        content: String,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match upsert_session_artifact(&h.store, &session_id, &title, &kind, &content).await {
                Ok(_) => h.emit_snapshot(false).await,
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn delete_artifact(self: &Arc<Self>, session_id: String, artifact_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match delete_session_artifact(&h.store, &session_id, &artifact_id).await {
                Ok(_) => h.emit_snapshot(false).await,
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    // ---- Sessions & Workspaces ----

    pub fn create_session(
        self: &Arc<Self>,
        title: Option<String>,
        workspace_path: Option<String>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    let ws = workspace_path
                        .filter(|p| !p.trim().is_empty())
                        .unwrap_or_else(|| s.settings.active_workspace_path.clone());
                    let now = Utc::now();
                    let sess = Session {
                        id: Uuid::new_v4().to_string(),
                        title: title.unwrap_or_else(|| "New Conversation".into()),
                        workspace_path: ws.clone(),
                        mode: AgentMode::Auto,
                        messages: Vec::new(),
                        pending_approval: None,
                        active_plan: None,
                        pending_question: None,
                        pending_fallback: None,
                        checkpoints: Vec::new(),
                        artifacts: Vec::new(),
                        pinned: false,
                        archived: false,
                        created_at: now,
                        updated_at: now,
                    };
                    s.settings.active_session_id = sess.id.clone();
                    s.settings.active_workspace_path = ws;
                    s.sessions.insert(0, sess);
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn create_standalone_session(self: &Arc<Self>, title: Option<String>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    let now = Utc::now();
                    let sess = Session {
                        id: Uuid::new_v4().to_string(),
                        title: title.unwrap_or_else(|| "New Conversation".into()),
                        workspace_path: String::new(),
                        mode: AgentMode::Auto,
                        messages: Vec::new(),
                        pending_approval: None,
                        active_plan: None,
                        pending_question: None,
                        pending_fallback: None,
                        checkpoints: Vec::new(),
                        artifacts: Vec::new(),
                        pinned: false,
                        archived: false,
                        created_at: now,
                        updated_at: now,
                    };
                    s.settings.active_session_id = sess.id.clone();
                    s.sessions.insert(0, sess);
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn move_session_to_workspace(
        self: &Arc<Self>,
        session_id: String,
        workspace_path: Option<String>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let next_ws = workspace_path
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .unwrap_or_default();
            let _ = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.workspace_path = next_ws.clone();
                        sess.updated_at = Utc::now();
                        if s.settings.active_session_id == session_id && !next_ws.is_empty() {
                            s.settings.active_workspace_path = next_ws;
                        }
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn save_text_as(self: &Arc<Self>, suggested_name: String, content: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let picked = tokio::task::spawn_blocking(move || {
                pick_save_file("Save Code Snippet As", &suggested_name)
            })
            .await;
            match picked {
                Ok(Ok(Some(dest))) => match std::fs::write(&dest, content.as_bytes()) {
                    Ok(()) => h.toast(format!("Saved to {dest}"), false),
                    Err(e) => h.toast(format!("Could not save file: {e}"), true),
                },
                Ok(Ok(None)) => {}
                Ok(Err(e)) => h.toast(format!("Save dialog error: {e}"), true),
                Err(e) => h.toast(format!("Save dialog task failed: {e}"), true),
            }
        });
    }

    pub fn save_scratch_file_as(self: &Arc<Self>, session_id: String, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let sdir = h.store.paths().session_scratch_dir(&session_id);
            let src_path = match resolve_workspace_path(&sdir, &rel_path) {
                Ok(p) => p,
                Err(e) => {
                    h.toast(format!("Invalid scratchpad file: {e}"), true);
                    return;
                }
            };
            let bytes = match std::fs::read(&src_path) {
                Ok(b) => b,
                Err(e) => {
                    h.toast(format!("Could not read '{rel_path}': {e}"), true);
                    return;
                }
            };
            let suggested = src_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file.txt")
                .to_string();
            let picked =
                tokio::task::spawn_blocking(move || pick_save_file("Save Scratchpad File As", &suggested))
                    .await;
            match picked {
                Ok(Ok(Some(dest))) => match std::fs::write(&dest, &bytes) {
                    Ok(()) => h.toast(format!("Saved '{rel_path}' to {dest}"), false),
                    Err(e) => h.toast(format!("Could not save file: {e}"), true),
                },
                Ok(Ok(None)) => {}
                Ok(Err(e)) => h.toast(format!("Save dialog error: {e}"), true),
                Err(e) => h.toast(format!("Save dialog task failed: {e}"), true),
            }
        });
    }

    pub fn reveal_scratch_dir(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        let sdir = self.store.paths().session_scratch_dir(&session_id);
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(&sdir);
            if let Err(e) = reveal_in_file_manager(&sdir) {
                h.toast(format!("Could not reveal scratchpad folder: {e}"), true);
            }
        });
    }

    pub fn export_scratch_to_workspace(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let picked = tokio::task::spawn_blocking(|| {
                pick_folder("Choose Destination Folder for Scratchpad Files")
            })
            .await;
            let Some(dest_str) = (match picked {
                Ok(Ok(p)) => p,
                Ok(Err(e)) => {
                    h.toast(format!("Folder picker error: {e}"), true);
                    return;
                }
                Err(e) => {
                    h.toast(format!("Folder picker task failed: {e}"), true);
                    return;
                }
            }) else {
                return;
            };
            let dest_root = PathBuf::from(&dest_str);
            if !dest_root.is_dir() {
                h.toast("Selected destination is not a valid folder.", true);
                return;
            }
            let sdir = h.store.paths().session_scratch_dir(&session_id);
            let mut copied = 0usize;
            if sdir.is_dir() {
                for node in list_workspace_tree(&sdir, 128) {
                    if node.is_dir || node.rel_path.starts_with(".cinder_tmp") {
                        continue;
                    }
                    if let Ok(src) = resolve_workspace_path(&sdir, &node.rel_path) {
                        if let Ok(dst) = resolve_workspace_path(&dest_root, &node.rel_path) {
                            if let Some(parent) = dst.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            if std::fs::copy(&src, &dst).is_ok() {
                                copied += 1;
                            }
                        }
                    }
                }
            }
            let ws_name = dest_root
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Exported Workspace")
                .to_string();
            let _ = h
                .store
                .update(|s| {
                    if !s
                        .workspaces
                        .iter()
                        .any(|w| w.path.eq_ignore_ascii_case(&dest_str))
                    {
                        s.workspaces.push(WorkspaceEntry {
                            id: Uuid::new_v4().to_string(),
                            name: ws_name,
                            path: dest_str.clone(),
                            is_uni_project: harness_tools::detect_uni_workspace_dir(&dest_root),
                            uni_course_name: None,
                        });
                    }
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.workspace_path = dest_str.clone();
                        sess.updated_at = Utc::now();
                    }
                    s.settings.active_workspace_path = dest_str.clone();
                })
                .await;
            h.toast(
                format!("Exported {copied} file(s) and attached '{dest_str}'."),
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn select_session(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter().find(|x| x.id == session_id) {
                        s.settings.active_session_id = session_id.clone();
                        if !sess.workspace_path.trim().is_empty()
                            && Path::new(&sess.workspace_path).exists()
                        {
                            s.settings.active_workspace_path = sess.workspace_path.clone();
                        }
                    }
                })
                .await;
            h.invalidate_ws_scan_cache().await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn rename_session(self: &Arc<Self>, session_id: String, new_title: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let clean = new_title.trim().to_string();
            if clean.is_empty() {
                return;
            }
            let _ = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.title = clean;
                        sess.updated_at = Utc::now();
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn delete_session(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    s.sessions.retain(|x| x.id != session_id);
                    if s.sessions.is_empty() {
                        let now = Utc::now();
                        let fresh = Session {
                            id: Uuid::new_v4().to_string(),
                            title: "New Conversation".into(),
                            workspace_path: s.settings.active_workspace_path.clone(),
                            mode: AgentMode::Auto,
                            messages: Vec::new(),
                            pending_approval: None,
                            active_plan: None,
                            pending_question: None,
                            pending_fallback: None,
                            checkpoints: Vec::new(),
                            artifacts: Vec::new(),
                            pinned: false,
                            archived: false,
                            created_at: now,
                            updated_at: now,
                        };
                        s.settings.active_session_id = fresh.id.clone();
                        s.sessions.push(fresh);
                    } else if s.settings.active_session_id == session_id {
                        s.settings.active_session_id = s.sessions[0].id.clone();
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_session_mode(self: &Arc<Self>, session_id: String, mode: AgentMode) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.mode = mode;
                        sess.updated_at = Utc::now();
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn fork_session_at(self: &Arc<Self>, session_id: String, message_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match fork_session_at_message(&h.store, &session_id, &message_id).await {
                Ok(forked) => {
                    h.send(BackendEvent::SessionForked {
                        new_session_id: forked.id.clone(),
                        title: forked.title.clone(),
                    });
                    h.toast(format!("Forked session: {}", forked.title), false);
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(format!("Fork failed: {e}"), true),
            }
        });
    }

    pub fn toggle_session_pinned(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let now_pinned = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.pinned = !sess.pinned;
                        sess.updated_at = Utc::now();
                        sess.pinned
                    } else {
                        false
                    }
                })
                .await
                .unwrap_or(false);
            h.toast(
                if now_pinned {
                    "Pinned session to top."
                } else {
                    "Unpinned session."
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn set_session_archived(self: &Arc<Self>, session_id: String, archived: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = h
                .store
                .update(|s| {
                    if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                        sess.archived = archived;
                        if archived {
                            sess.pinned = false;
                        }
                        sess.updated_at = Utc::now();
                    }
                })
                .await;
            h.toast(
                if archived {
                    "Session archived."
                } else {
                    "Session restored from archive."
                },
                false,
            );
            h.emit_snapshot(false).await;
        });
    }

    pub fn export_session_markdown(self: &Arc<Self>, session_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let Some(sess) = snap.sessions.iter().find(|s| s.id == session_id) else {
                h.toast("Session not found.", true);
                return;
            };
            let mut md = String::new();
            md.push_str(&format!("# {}\n\n", sess.title));
            md.push_str(&format!(
                "- Mode: {:?}\n- Updated: {}\n",
                sess.mode,
                sess.updated_at.format("%Y-%m-%d %H:%M UTC")
            ));
            if !sess.workspace_path.trim().is_empty() {
                md.push_str(&format!("- Workspace: `{}`\n", sess.workspace_path));
            }
            md.push_str("\n---\n\n");
            for m in &sess.messages {
                let heading = match m.role.as_str() {
                    "user" => "## User".to_string(),
                    "assistant" => {
                        if let Some(ref model) = m.model_id {
                            format!("## Assistant (`{model}`)")
                        } else {
                            "## Assistant".to_string()
                        }
                    }
                    other => format!("## {other}"),
                };
                md.push_str(&heading);
                md.push_str("\n\n");
                if !m.content.trim().is_empty() {
                    md.push_str(m.content.trim());
                    md.push_str("\n\n");
                }
                if !m.tool_calls.is_empty() {
                    md.push_str("<details><summary>Tool calls</summary>\n\n");
                    for tc in &m.tool_calls {
                        md.push_str(&format!("- `{}` ({})\n", tc.name, tc.status));
                    }
                    md.push_str("\n</details>\n\n");
                }
            }
            let slug: String = sess
                .title
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect();
            let slug_trimmed = slug.trim_matches('-');
            let suggested = if slug_trimmed.is_empty() {
                "session-transcript.md".to_string()
            } else {
                format!("{}.md", slug_trimmed.chars().take(48).collect::<String>())
            };
            let picked = tokio::task::spawn_blocking(move || {
                pick_save_file("Export Session as Markdown", &suggested)
            })
            .await;
            match picked {
                Ok(Ok(Some(dest))) => match std::fs::write(&dest, md.as_bytes()) {
                    Ok(()) => h.toast(format!("Exported session to {dest}"), false),
                    Err(e) => h.toast(format!("Failed to export Markdown: {e}"), true),
                },
                Ok(Ok(None)) => {}
                Ok(Err(e)) => h.toast(format!("Save dialog error: {e}"), true),
                Err(e) => h.toast(format!("Save dialog task failed: {e}"), true),
            }
        });
    }

}

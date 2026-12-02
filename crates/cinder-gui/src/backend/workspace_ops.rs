use super::*;

impl BackendHandle {
    pub fn select_workspace(self: &Arc<Self>, path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let raw = path.trim();
            let pb = PathBuf::from(raw);
            if !pb.exists() || !pb.is_dir() {
                h.toast(format!("Workspace folder not found: {raw}"), true);
                return;
            }
            let canon = clean_verbatim(
                std::fs::canonicalize(&pb)
                    .unwrap_or(pb)
                    .to_string_lossy()
                    .to_string(),
            );
            let name = Path::new(&canon)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("Workspace")
                .to_string();

            let _ = h
                .store
                .update(|s| {
                    s.settings.active_workspace_path = canon.clone();
                    if !s
                        .workspaces
                        .iter()
                        .any(|w| w.path.eq_ignore_ascii_case(&canon))
                    {
                        s.workspaces.push(WorkspaceEntry {
                            id: Uuid::new_v4().to_string(),
                            name,
                            path: canon.clone(),
                            is_uni_project: harness_tools::detect_uni_workspace_dir(Path::new(&canon)),
                            uni_course_name: None,
                        });
                    }

                    let active_matches = s
                        .sessions
                        .iter()
                        .find(|x| x.id == s.settings.active_session_id)
                        .map(|x| x.workspace_path.eq_ignore_ascii_case(&canon))
                        .unwrap_or(false);

                    if !active_matches {
                        if let Some(existing) = s
                            .sessions
                            .iter()
                            .filter(|x| x.workspace_path.eq_ignore_ascii_case(&canon))
                            .max_by_key(|x| x.updated_at)
                        {
                            s.settings.active_session_id = existing.id.clone();
                        } else {
                            let now = Utc::now();
                            let fresh = Session {
                                id: Uuid::new_v4().to_string(),
                                title: "New Conversation".into(),
                                workspace_path: canon.clone(),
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
                        }
                    }
                })
                .await;
            h.toast(format!("Workspace set to {canon}"), false);
            h.invalidate_ws_scan_cache().await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn remove_workspace(self: &Arc<Self>, path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let target = path.trim().to_string();
            let _ = h
                .store
                .update(|s| {
                    if s.workspaces.len() > 1 {
                        s.workspaces.retain(|w| !w.path.eq_ignore_ascii_case(&target));
                        if s.settings.active_workspace_path.eq_ignore_ascii_case(&target) {
                            if let Some(first) = s.workspaces.first() {
                                s.settings.active_workspace_path = first.path.clone();
                            }
                        }
                    }
                })
                .await;
            h.invalidate_ws_scan_cache().await;
            h.emit_snapshot(false).await;
        });
    }

    // ---- Native OS File / Folder Dialogs & Workspace CRUD ----

    pub fn open_folder_picker(self: &Arc<Self>, target: FolderPickTarget, title: &'static str) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || pick_folder(title)).await;
            match res {
                Ok(Ok(Some(p))) => {
                    h.send(BackendEvent::FolderPicked {
                        target,
                        path: p.clone(),
                    });
                    if target == FolderPickTarget::Workspace {
                        h.select_workspace(p);
                    }
                }
                Ok(Ok(None)) => {}
                Ok(Err(e)) => h.toast(e.to_string(), true),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn open_file_picker(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res =
                tokio::task::spawn_blocking(|| pick_files("Attach Files or Pictures to Cinder"))
                    .await;
            match res {
                Ok(Ok(paths)) if !paths.is_empty() => {
                    h.send(BackendEvent::FilesPicked(paths));
                }
                Ok(Ok(_)) => {}
                Ok(Err(e)) => h.toast(e.to_string(), true),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn ingest_external_attachments(
        self: &Arc<Self>,
        ws_root: Option<PathBuf>,
        paths: Vec<PathBuf>,
    ) {
        if paths.is_empty() {
            return;
        }
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                ingest_external_paths_blocking(ws_root.as_deref(), &paths)
            })
            .await;
            match res {
                Ok(ingested) => h.send(BackendEvent::AttachmentsIngested(ingested)),
                Err(e) => h.toast(format!("Failed to read attachment: {e}"), true),
            }
        });
    }

    pub fn ingest_dropped_bytes(self: &Arc<Self>, name: String, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                crate::app_state::ingest_dropped_bytes_blocking(name, &bytes)
            })
            .await;
            match res {
                Ok(ingested) => h.send(BackendEvent::AttachmentsIngested(ingested)),
                Err(e) => h.toast(format!("Failed to read dropped attachment: {e}"), true),
            }
        });
    }

    pub fn ingest_clipboard_for_chat(
        self: &Arc<Self>,
        ws_root: Option<PathBuf>,
        allow_text: bool,
        notify_if_empty: bool,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            enum ClipboardPayload {
                Text(String),
                Ingested(IngestedAttachments),
                Empty,
            }
            let res = tokio::task::spawn_blocking(move || {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    if allow_text {
                        if let Ok(txt) = cb.get_text() {
                            if !txt.is_empty() {
                                return ClipboardPayload::Text(txt);
                            }
                        }
                    }
                    if let Ok(img) = cb.get_image() {
                        if let Some(media) = crate::app_state::encode_rgba_png_attachment(
                            img.width as u32,
                            img.height as u32,
                            img.bytes.into_owned(),
                            None,
                        ) {
                            let size_bytes = media.size_bytes;
                            let msg = format!(
                                "Pasted screenshot {}×{} ({}) into chat.",
                                img.width,
                                img.height,
                                crate::app_state::fmt_bytes(size_bytes)
                            );
                            return ClipboardPayload::Ingested(IngestedAttachments {
                                attached_files: Vec::new(),
                                media: vec![media],
                                external_dir_to_open: None,
                                toasts: vec![(msg, false)],
                            });
                        }
                    }
                    #[cfg(windows)]
                    if let Some((w, h_px, rgba)) = crate::app_state::try_read_win32_cf_dib() {
                        if let Some(media) =
                            crate::app_state::encode_rgba_png_attachment(w, h_px, rgba, None)
                        {
                            let size_bytes = media.size_bytes;
                            let msg = format!(
                                "Pasted screenshot {}×{} ({}) into chat.",
                                w,
                                h_px,
                                crate::app_state::fmt_bytes(size_bytes)
                            );
                            return ClipboardPayload::Ingested(IngestedAttachments {
                                attached_files: Vec::new(),
                                media: vec![media],
                                external_dir_to_open: None,
                                toasts: vec![(msg, false)],
                            });
                        }
                    }
                    if let Ok(files) = cb.get().file_list() {
                        if !files.is_empty() {
                            let ingested =
                                ingest_external_paths_blocking(ws_root.as_deref(), &files);
                            return ClipboardPayload::Ingested(ingested);
                        }
                    }
                } else {
                    #[cfg(windows)]
                    if let Some((w, h_px, rgba)) = crate::app_state::try_read_win32_cf_dib() {
                        if let Some(media) =
                            crate::app_state::encode_rgba_png_attachment(w, h_px, rgba, None)
                        {
                            let size_bytes = media.size_bytes;
                            let msg = format!(
                                "Pasted screenshot {}×{} ({}) into chat.",
                                w,
                                h_px,
                                crate::app_state::fmt_bytes(size_bytes)
                            );
                            return ClipboardPayload::Ingested(IngestedAttachments {
                                attached_files: Vec::new(),
                                media: vec![media],
                                external_dir_to_open: None,
                                toasts: vec![(msg, false)],
                            });
                        }
                    }
                }
                ClipboardPayload::Empty
            })
            .await;

            match res {
                Ok(ClipboardPayload::Text(txt)) => h.send(BackendEvent::ClipboardTextForChat(txt)),
                Ok(ClipboardPayload::Ingested(ingested)) => {
                    h.send(BackendEvent::AttachmentsIngested(ingested));
                }
                Ok(ClipboardPayload::Empty) => {
                    if notify_if_empty {
                        h.toast(
                            if allow_text {
                                "Clipboard does not contain text, an image, or files."
                            } else {
                                "No image or file found on clipboard."
                            },
                            true,
                        );
                    }
                }
                Err(e) => {
                    if notify_if_empty {
                        h.toast(format!("Clipboard read failed: {e}"), true);
                    }
                }
            }
        });
    }

    pub fn ingest_clipboard_text_for_editor(self: &Arc<Self>, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let res = tokio::task::spawn_blocking(move || {
                arboard::Clipboard::new().and_then(|mut c| c.get_text())
            })
            .await;
            if let Ok(Ok(text)) = res {
                if !text.is_empty() {
                    h.send(BackendEvent::ClipboardTextForEditor { rel_path, text });
                }
            }
        });
    }

    pub fn load_workspace_file(self: &Arc<Self>, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let abs = match harness_tools::resolve_workspace_path(Path::new(&ws), &rel_path) {
                Ok(p) => p,
                Err(e) => {
                    h.toast(e.to_string(), true);
                    return;
                }
            };
            let ext = abs
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let size_bytes = std::fs::metadata(&abs).map(|m| m.len()).unwrap_or(0);

            let payload = if matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp" | "gif" | "ico")
            {
                let bytes = std::fs::read(&abs).unwrap_or_default();
                OpenedFilePayload {
                    rel_path,
                    abs_path: abs,
                    kind: "image".into(),
                    content: String::new(),
                    bytes,
                    size_bytes,
                }
            } else if ext == "pdf" {
                let text = harness_tools::extract_pdf_file_text(&abs, 30)
                    .unwrap_or_else(|e| format!("Failed to extract PDF text: {e}"));
                OpenedFilePayload {
                    rel_path,
                    abs_path: abs,
                    kind: "pdf".into(),
                    content: text,
                    bytes: Vec::new(),
                    size_bytes,
                }
            } else {
                match std::fs::read_to_string(&abs) {
                    Ok(content) => OpenedFilePayload {
                        rel_path,
                        abs_path: abs,
                        kind: "text".into(),
                        content,
                        bytes: Vec::new(),
                        size_bytes,
                    },
                    Err(_) => OpenedFilePayload {
                        rel_path,
                        abs_path: abs,
                        kind: "binary".into(),
                        content: format!("Binary file ({size_bytes} bytes)."),
                        bytes: Vec::new(),
                        size_bytes,
                    },
                }
            };
            h.send(BackendEvent::FileLoaded(payload));
        });
    }

    pub fn save_workspace_file(self: &Arc<Self>, rel_path: String, content: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match harness_tools::resolve_workspace_path(Path::new(&ws), &rel_path) {
                Ok(abs) => {
                    if let Err(e) = std::fs::write(&abs, &content) {
                        h.toast(format!("Failed to save {rel_path}: {e}"), true);
                    } else {
                        h.toast(format!("Saved {rel_path}"), false);
                        h.invalidate_ws_scan_cache().await;
                        h.emit_snapshot(false).await;
                    }
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn link_unlinked_mention(
        self: &Arc<Self>,
        source_rel_path: String,
        line_num: usize,
        matched_text: String,
        target_stem_or_title: String,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match link_unlinked_mention_in_file(
                Path::new(&ws),
                &source_rel_path,
                line_num,
                &matched_text,
                &target_stem_or_title,
            ) {
                Ok(true) => {
                    h.toast(format!("Linked mention in {source_rel_path}"), false);
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Ok(false) => {
                    h.toast("Mention could not be linked cleanly.", true);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn create_file(self: &Arc<Self>, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match create_workspace_file(Path::new(&ws), &rel_path) {
                Ok(_) => {
                    h.toast(format!("Created file {rel_path}"), false);
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                    h.load_workspace_file(rel_path);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn create_dir(self: &Arc<Self>, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match create_workspace_dir(Path::new(&ws), &rel_path) {
                Ok(_) => {
                    h.toast(format!("Created folder {rel_path}"), false);
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn rename_entry(self: &Arc<Self>, old_rel: String, new_name: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match rename_workspace_entry(Path::new(&ws), &old_rel, &new_name) {
                Ok(new_rel) => {
                    h.toast(format!("Renamed to {new_rel}"), false);
                    h.send(BackendEvent::EntryRenamed { old_rel, new_rel });
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn delete_entry(self: &Arc<Self>, rel_path: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match delete_workspace_entry(Path::new(&ws), &rel_path) {
                Ok(()) => {
                    h.toast(format!("Deleted {rel_path}"), false);
                    h.send(BackendEvent::EntryDeleted { rel_path });
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn reveal_entry(self: &Arc<Self>, path: PathBuf) {
        let h = Arc::clone(self);
        std::thread::spawn(move || {
            if let Err(e) = harness_tools::reveal_in_file_manager(&path) {
                h.toast(format!("Could not open file manager: {e}"), true);
            }
        });
    }

    pub fn open_daily_note(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match create_or_load_daily_note(Path::new(&ws), chrono::Local::now().date_naive()) {
                Ok((rel, created)) => {
                    h.toast(
                        if created {
                            format!("Created daily note {rel}")
                        } else {
                            format!("Opened daily note {rel}")
                        },
                        false,
                    );
                    h.invalidate_ws_scan_cache().await;
                    h.emit_snapshot(false).await;
                    h.load_workspace_file(rel);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn create_note_with_content(self: &Arc<Self>, rel_path: String, content: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match resolve_workspace_path(Path::new(&ws), &rel_path) {
                Ok(abs) => {
                    if !abs.exists() {
                        if let Some(parent) = abs.parent() {
                            if let Err(e) = std::fs::create_dir_all(parent) {
                                h.toast(format!("Failed to create folder for {rel_path}: {e}"), true);
                                return;
                            }
                        }
                        if let Err(e) = std::fs::write(&abs, &content) {
                            h.toast(format!("Failed to create {rel_path}: {e}"), true);
                            return;
                        }
                        h.toast(format!("Created note {rel_path}"), false);
                        h.invalidate_ws_scan_cache().await;
                        h.emit_snapshot(false).await;
                    }
                    h.load_workspace_file(rel_path);
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    // ---- Rules, Skills, Knowledge & Terminal ----

    pub fn save_rules(self: &Arc<Self>, content: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match save_workspace_rules(Path::new(&ws), &content) {
                Ok(_) => {
                    let _ = h
                        .store
                        .update(|s| {
                            s.settings.trust_workspace(Path::new(&ws));
                        })
                        .await;
                    h.toast("Saved .cinder/rules.md", false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn save_skill(self: &Arc<Self>, skill: SkillDefinition) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let global_dir = h.store.paths().skills_dir();
            let ledger = h.store.paths().skill_ledger_file();
            match save_custom_skill_with_ledger(
                Path::new(&ws),
                Some(&global_dir),
                &ledger,
                &skill,
                "workspace",
                "user",
            ) {
                Ok(rev) => {
                    h.toast(format!("Saved skill /{} (v{})", rev.slug, rev.version), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn delete_skill(self: &Arc<Self>, slug: String, scope: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let global_dir = h.store.paths().skills_dir();
            let ledger = h.store.paths().skill_ledger_file();
            match delete_custom_skill_with_ledger(
                Path::new(&ws),
                Some(&global_dir),
                &ledger,
                &slug,
                &scope,
                "user",
            ) {
                Ok(msg) => {
                    h.toast(msg, false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn rollback_skill(self: &Arc<Self>, revision_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let global_dir = h.store.paths().skills_dir();
            let ledger = h.store.paths().skill_ledger_file();
            match rollback_skill_revision(Path::new(&ws), Some(&global_dir), &ledger, &revision_id) {
                Ok(msg) => {
                    h.toast(msg, false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn save_memory(self: &Arc<Self>, scope: MemoryScope, content: String, summary: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match save_memory_direct(h.store.paths(), Path::new(&ws), scope, &content, &summary) {
                Ok(_) => {
                    let label = match scope {
                        MemoryScope::User => "USER.md",
                        MemoryScope::Workspace => "MEMORY.md",
                    };
                    h.toast(format!("Saved {label}"), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn undo_memory_revision(self: &Arc<Self>, revision_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match undo_memory_revision(h.store.paths(), Path::new(&ws), &revision_id) {
                Ok(rev) => {
                    h.toast(format!("Undid memory update ({})", rev.summary), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn approve_memory_proposal(
        self: &Arc<Self>,
        proposal_id: String,
        edited_content: Option<String>,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match approve_memory_proposal(
                h.store.paths(),
                Path::new(&ws),
                &proposal_id,
                edited_content.as_deref(),
            ) {
                Ok(rev) => {
                    h.toast(format!("Approved memory update ({})", rev.summary), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn reject_memory_proposal(self: &Arc<Self>, proposal_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match reject_memory_proposal(h.store.paths(), &proposal_id) {
                Ok(true) => {
                    h.toast("Dismissed memory proposal", false);
                    h.emit_snapshot(false).await;
                }
                Ok(false) => {
                    h.toast("Memory proposal already resolved", false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    pub fn save_scheduled_job(
        self: &Arc<Self>,
        title: String,
        cron_expr: String,
        mode: JobMode,
        prompt_or_command: String,
        delivery: DeliveryTarget,
        catch_up_on_launch: bool,
        max_retries: u8,
    ) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            if mode == JobMode::ZeroLlmScript {
                if let Err(e) = harness_core::validate_zero_llm_command(&prompt_or_command) {
                    h.toast(e.to_string(), true);
                    return;
                }
            }
            let next_run = match compute_next_run(&cron_expr, chrono::Utc::now()) {
                Ok(dt) => dt,
                Err(e) => {
                    h.toast(e.to_string(), true);
                    return;
                }
            };
            let job = ScheduledJob {
                id: Uuid::new_v4().to_string(),
                title: title.clone(),
                workspace_path: ws,
                cron_expr,
                mode,
                prompt_or_command,
                delivery,
                enabled: true,
                catch_up_on_launch,
                created_at: chrono::Utc::now(),
                last_run_at: None,
                next_run_at: Some(next_run),
                last_status: None,
                max_retries: max_retries.min(5),
                consecutive_failures: 0,
                retry_after: None,
            };
            match upsert_scheduled_job(h.store.paths(), job) {
                Ok(()) => {
                    h.toast(format!("Scheduled automation '{title}'"), false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn toggle_scheduled_job(self: &Arc<Self>, id: String, enabled: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match toggle_scheduled_job(h.store.paths(), &id, enabled) {
                Ok(()) => h.emit_snapshot(false).await,
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn delete_scheduled_job(self: &Arc<Self>, id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match delete_scheduled_job(h.store.paths(), &id) {
                Ok(()) => {
                    h.toast("Deleted scheduled job", false);
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn run_scheduled_job_now(self: &Arc<Self>, id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let Some(job) = load_scheduled_jobs(h.store.paths())
                .into_iter()
                .find(|j| j.id == id)
            else {
                h.toast("Scheduled job not found", true);
                return;
            };
            let _guard = h.scheduler_lock.lock().await;
            let snap = h.store.snapshot().await;
            let hw = h.hardware_snapshot(false).await;
            let vault_dir = snap.settings.model_vault_dir.clone();
            let vram = hw.primary_vram_mb;
            let ctx_sz = snap.settings.local_ctx_size;
            let kv_q = KvCacheQuant::from_str_lossy(&snap.settings.local_kv_cache_type);
            let local_models = tokio::task::spawn_blocking(move || {
                scan_local_models_with_kv(Path::new(&vault_dir), vram, ctx_sz, kv_q)
            })
            .await
            .unwrap_or_default();
            let ctx = HarnessContext {
                gate: &h.gate,
                store: &h.store,
                server_mgr: &h.server_mgr,
                local_models: &local_models,
            };
            let run = execute_scheduled_job(&ctx, job).await;
            let msg = format!("Ran '{}': {}", run.job_title, run.status);
            h.toast(msg.clone(), run.status == "error");
            if snap.settings.automations_windows_toast {
                send_windows_toast("Cinder Automation", &msg);
            }
            h.emit_snapshot(false).await;
        });
    }

    pub fn mark_automation_run_read(self: &Arc<Self>, run_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = mark_run_read(h.store.paths(), &run_id);
            h.emit_snapshot(false).await;
        });
    }

    pub fn mark_all_automation_runs_read(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = mark_all_runs_read(h.store.paths());
            h.emit_snapshot(false).await;
        });
    }

    pub fn clear_automation_runs(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let _ = clear_automation_runs(h.store.paths());
            h.toast("Cleared automation inbox", false);
            h.emit_snapshot(false).await;
        });
    }

    pub fn index_kb(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let settings = h.store.snapshot().await.settings;
            let ws = settings.active_workspace_path;
            let cfg = RagEmbedConfig {
                enable_embeddings: settings.rag_enable_embeddings,
                preferred_model: settings.rag_embedding_model,
                llama_server_port: settings.local_server_port,
            };
            match build_workspace_index_with_config(Path::new(&ws), &h.gate, &cfg).await {
                Ok(stats) => {
                    h.toast(format!("Indexed {} chunks offline.", stats.total_chunks), false);
                    h.send(BackendEvent::KnowledgeIndexed(stats));
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn search_kb(self: &Arc<Self>, query: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match search_workspace_knowledge(Path::new(&ws), &h.gate, &query, 6).await {
                Ok(hits) => h.send(BackendEvent::KnowledgeHits(hits)),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn load_git_diff(self: &Arc<Self>, path_filter: Option<String>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let entries = tokio::task::spawn_blocking(move || {
                inspect_git_diff_head(Path::new(&ws), path_filter.as_deref(), 240_000)
            })
            .await
            .unwrap_or_default();
            h.send(BackendEvent::GitDiffLoaded(entries));
        });
    }

    pub fn run_terminal(self: &Arc<Self>, command: String, current_cwd: Option<String>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws_root = h.store.snapshot().await.settings.active_workspace_path;
            let start_dir = current_cwd
                .as_deref()
                .map(str::trim)
                .filter(|d| !d.is_empty() && Path::new(d).is_dir())
                .map(str::to_string)
                .unwrap_or_else(|| ws_root.clone());

            let trimmed = command.trim().to_string();
            if trimmed.is_empty() {
                h.toast("Command cannot be empty.", true);
                return;
            }
            let started = std::time::Instant::now();
            let mut cmd = if cfg!(windows) {
                let ps_script = format!(
                    "$global:LASTEXITCODE = 0\n{trimmed}\n$__cinder_ok = $?\n$__cinder_ec = if ($LASTEXITCODE -ne 0) {{ $LASTEXITCODE }} elseif ($__cinder_ok) {{ 0 }} else {{ 1 }}\n[Console]::Out.WriteLine(\"{TERMINAL_CWD_MARKER}$((Get-Location).Path)\")\nexit $__cinder_ec"
                );
                let mut c = tokio::process::Command::new("powershell");
                c.args(["-NoProfile", "-Command", &ps_script]);
                #[cfg(windows)]
                {
                    const CREATE_NO_WINDOW: u32 = 0x08000000;
                    c.creation_flags(CREATE_NO_WINDOW);
                }
                c
            } else {
                let sh_script = format!(
                    "{trimmed}\n__cinder_ec=$?\nprintf '\\n{TERMINAL_CWD_MARKER}%s\\n' \"$(pwd)\"\nexit $__cinder_ec"
                );
                let mut c = tokio::process::Command::new("sh");
                c.args(["-c", &sh_script]);
                c
            };
            if !start_dir.trim().is_empty() && Path::new(&start_dir).is_dir() {
                cmd.current_dir(&start_dir);
            }
            let out = match tokio::time::timeout(std::time::Duration::from_secs(60), cmd.output())
                .await
            {
                Ok(Ok(o)) => o,
                Ok(Err(e)) => {
                    h.toast(e.to_string(), true);
                    return;
                }
                Err(_) => {
                    h.toast("Terminal command timed out after 60s.", true);
                    return;
                }
            };
            let exit_code = out.status.code().unwrap_or(-1);
            let stdout_raw = String::from_utf8_lossy(&out.stdout);
            let (clean_stdout, parsed_cwd) = parse_terminal_cwd_marker(&stdout_raw);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let combined = format!("{clean_stdout}{stderr}").trim().to_string();
            let next_cwd = parsed_cwd
                .filter(|p| Path::new(p).is_dir())
                .unwrap_or(start_dir);

            h.send(BackendEvent::TerminalOutput {
                cmd: trimmed,
                exit_code,
                output: if combined.is_empty() {
                    "(no output)".into()
                } else {
                    combined
                },
                duration_ms: started.elapsed().as_millis() as u64,
                cwd: next_cwd,
            });
        });
    }

    // ---- Plugins, Dependencies & Antigravity Sync ----

    pub fn install_plugin(self: &Arc<Self>, plugin_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let catalog = list_plugin_catalog_with_status(h.store.paths(), &[]);
            let Some(item) = catalog.iter().find(|c| c.entry.id == plugin_id) else {
                h.toast(format!("Plugin '{plugin_id}' is not on Cinder's allow-list."), true);
                return;
            };
            if item.entry.kind != "skill_pack" && h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    format!(
                        "Strict Local Mode blocked outbound install of '{}'. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                        item.entry.name
                    ),
                    true,
                );
                return;
            }
            let job = h.install_jobs.start_job("plugin", &plugin_id).await;
            let job_id = job.id.clone();
            h.emit_snapshot(false).await;
            let rt_handle = tokio::runtime::Handle::current();
            let jobs_cb = h.install_jobs.clone();
            let jid_cb = job_id.clone();

            let res = install_curated_plugin(&h.gate, h.store.paths(), &plugin_id, |pct, msg| {
                let ji = jobs_cb.clone();
                let id = jid_cb.clone();
                rt_handle.spawn(async move {
                    ji.push_progress(&id, pct, msg).await;
                });
            })
            .await;

            match res {
                Ok(outcome) => {
                    if let Some(mcp_entry) = outcome.mcp_entry {
                        let _ = h
                            .store
                            .update(|s| {
                                if let Some(ex) =
                                    s.mcp_servers.iter_mut().find(|m| m.id == mcp_entry.id)
                                {
                                    *ex = mcp_entry;
                                } else {
                                    s.mcp_servers.push(mcp_entry);
                                }
                            })
                            .await;
                    }
                    if let Some(probe) = outcome.probe_result {
                        h.send(BackendEvent::McpProbed(probe));
                    }
                    h.install_jobs.finish_ok(&job_id, outcome.summary.clone()).await;
                    h.toast(outcome.summary, false);
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.install_jobs.finish_err(&job_id, msg.clone()).await;
                    h.toast(msg, true);
                }
            }
            h.emit_snapshot(true).await;
        });
    }

    pub fn uninstall_plugin(self: &Arc<Self>, plugin_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            match uninstall_curated_plugin(h.store.paths(), &plugin_id) {
                Ok(maybe_mcp) => {
                    if let Some(mcp_id) = maybe_mcp {
                        evict_mcp_server_session(&mcp_id).await;
                        let _ = h
                            .store
                            .update(|s| {
                                s.mcp_servers.retain(|m| m.id != mcp_id);
                            })
                            .await;
                    }
                    h.toast(format!("Uninstalled {plugin_id}"), false);
                    h.emit_snapshot(true).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn install_dependency(self: &Arc<Self>, manager: String, package: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if is_dependency_allowlisted(&manager, &package).is_none() {
                h.toast(
                    format!("Package '{package}' ({manager}) is not on Cinder's allow-list."),
                    true,
                );
                return;
            }
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    format!(
                        "Strict Local Mode blocked installing '{package}'. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first."
                    ),
                    true,
                );
                return;
            }
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let job = h
                .install_jobs
                .start_job("dependency", &format!("{manager}:{package}"))
                .await;
            let job_id = job.id.clone();
            h.emit_snapshot(false).await;
            let rt_handle = tokio::runtime::Handle::current();
            let jobs_cb = h.install_jobs.clone();
            let jid_cb = job_id.clone();

            let res = install_project_dependency(
                &h.gate,
                h.store.paths(),
                Path::new(&ws),
                &manager,
                &package,
                |pct, msg| {
                    let ji = jobs_cb.clone();
                    let id = jid_cb.clone();
                    rt_handle.spawn(async move {
                        ji.push_progress(&id, pct, msg).await;
                    });
                },
            )
            .await;

            match res {
                Ok(summary) => {
                    h.install_jobs.finish_ok(&job_id, summary.clone()).await;
                    h.toast(summary, false);
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.install_jobs.finish_err(&job_id, msg.clone()).await;
                    h.toast(msg, true);
                }
            }
            h.emit_snapshot(true).await;
        });
    }

    pub fn install_custom_dependency(self: &Arc<Self>, manager: String, package: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let entry = match validate_custom_package_name(&manager, &package) {
                Ok(e) => e,
                Err(e) => {
                    h.toast(e.to_string(), true);
                    return;
                }
            };
            if h.gate.mode() == PrivacyMode::StrictLocal {
                h.toast(
                    format!(
                        "Strict Local Mode blocked installing '{}'. Enable Hybrid Mode in the bottom-left System & Forge Telemetry popover first.",
                        entry.name
                    ),
                    true,
                );
                return;
            }
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let job = h
                .install_jobs
                .start_job("dependency", &format!("{}:{}", entry.manager, entry.name))
                .await;
            let job_id = job.id.clone();
            h.emit_snapshot(false).await;
            let rt_handle = tokio::runtime::Handle::current();
            let jobs_cb = h.install_jobs.clone();
            let jid_cb = job_id.clone();

            let res = install_custom_project_dependency(
                &h.gate,
                h.store.paths(),
                Path::new(&ws),
                &entry.manager,
                &entry.name,
                |pct, msg| {
                    let ji = jobs_cb.clone();
                    let id = jid_cb.clone();
                    rt_handle.spawn(async move {
                        ji.push_progress(&id, pct, msg).await;
                    });
                },
            )
            .await;

            match res {
                Ok(summary) => {
                    h.install_jobs.finish_ok(&job_id, summary.clone()).await;
                    h.toast(summary, false);
                }
                Err(e) => {
                    let msg = e.to_string();
                    h.install_jobs.finish_err(&job_id, msg.clone()).await;
                    h.toast(msg, true);
                }
            }
            h.emit_snapshot(true).await;
        });
    }

    pub fn uninstall_dependency(self: &Arc<Self>, manager: String, package: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            let ws_pb = PathBuf::from(&ws);
            let res = tokio::task::spawn_blocking(move || {
                uninstall_project_dependency(&ws_pb, &manager, &package)
            })
            .await;
            match res {
                Ok(Ok(summary)) => {
                    h.toast(summary, false);
                    h.emit_snapshot(false).await;
                }
                Ok(Err(e)) => h.toast(e.to_string(), true),
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn clear_install_jobs(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            h.install_jobs.clear_finished().await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn probe_mcp(self: &Arc<Self>, server_id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let Some(entry) = snap.mcp_servers.iter().find(|m| m.id == server_id).cloned() else {
                h.toast("MCP server not found.", true);
                return;
            };
            let probe = probe_mcp_server(&h.gate, &entry).await;
            if probe.ok {
                h.toast(
                    format!("MCP ready: {} tool(s) ({}ms)", probe.tools.len(), probe.latency_ms),
                    false,
                );
            } else {
                h.toast(
                    probe
                        .error
                        .clone()
                        .unwrap_or_else(|| "MCP probe failed".into()),
                    true,
                );
            }
            h.send(BackendEvent::McpProbed(probe));
        });
    }

    pub fn save_mcp(self: &Arc<Self>, name: String, transport: String, target: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let is_http = transport.eq_ignore_ascii_case("http");
            let entry = McpServerEntry {
                id: Uuid::new_v4().to_string(),
                name: name.trim().to_string(),
                transport,
                target: target.trim().to_string(),
                enabled: true,
                command: String::new(),
                args: Vec::new(),
                env: HashMap::new(),
                url: if is_http { target.trim().into() } else { String::new() },
                source: "manual".into(),
                needs_network: is_http
                    && !target.contains("127.0.0.1")
                    && !target.contains("localhost"),
                read_only: false,
            };
            let _ = h
                .store
                .update(|s| {
                    s.mcp_servers.push(entry);
                })
                .await;
            h.toast(format!("Added MCP server {}", name.trim()), false);
            h.emit_snapshot(false).await;
        });
    }

    pub fn toggle_mcp(self: &Arc<Self>, id: String, enabled: bool) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            if !enabled {
                evict_mcp_server_session(&id).await;
            }
            let _ = h
                .store
                .update(|s| {
                    if let Some(m) = s.mcp_servers.iter_mut().find(|x| x.id == id) {
                        m.enabled = enabled;
                    }
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn remove_mcp(self: &Arc<Self>, id: String) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            evict_mcp_server_session(&id).await;
            let _ = h
                .store
                .update(|s| {
                    s.mcp_servers.retain(|x| x.id != id);
                })
                .await;
            h.emit_snapshot(false).await;
        });
    }

    pub fn sync_antigravity(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let ws = h.store.snapshot().await.settings.active_workspace_path;
            match sync_from_antigravity(h.store.paths(), Path::new(&ws), false) {
                Ok(AntigravitySyncReport {
                    imported_mcp_servers,
                    imported_skills,
                    ..
                }) => {
                    let n_mcp = imported_mcp_servers.len();
                    let n_sk = imported_skills.len();
                    if !imported_mcp_servers.is_empty() {
                        let _ = h
                            .store
                            .update(|s| {
                                for entry in imported_mcp_servers {
                                    if let Some(ex) =
                                        s.mcp_servers.iter_mut().find(|m| m.id == entry.id)
                                    {
                                        *ex = entry;
                                    } else {
                                        s.mcp_servers.push(entry);
                                    }
                                }
                            })
                            .await;
                    }
                    h.toast(
                        format!("Antigravity sync: {n_mcp} MCP server(s), {n_sk} skill(s) imported."),
                        false,
                    );
                    h.emit_snapshot(false).await;
                }
                Err(e) => h.toast(e.to_string(), true),
            }
        });
    }

    pub fn export_antigravity_mcp(self: &Arc<Self>) {
        let h = Arc::clone(self);
        self.rt.spawn(async move {
            let snap = h.store.snapshot().await;
            let val = export_antigravity_mcp_json(&snap.mcp_servers);
            let txt = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
            h.send(BackendEvent::AntigravityExported(txt));
        });
    }

    // ---- Local Models, HF Hub, Cloud Keys & Settings ----

}

use chrono::Utc;
use harness_store::{CinderStore, FileBackup, FileChangeStatus, Session, TurnCheckpoint};
use harness_tools::{compute_unified_diff, resolve_workspace_path};
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffHunk {
    pub index: usize,
    pub header: String,
    pub old_start: usize,
    pub old_count: usize,
    pub new_start: usize,
    pub new_count: usize,
    pub lines: Vec<String>,
}

fn parse_hunk_range_token(tok: &str) -> Option<(usize, usize)> {
    let body = tok.trim_start_matches(['-', '+']);
    if let Some((a, b)) = body.split_once(',') {
        Some((a.parse().ok()?, b.parse().ok()?))
    } else {
        Some((body.parse().ok()?, 1))
    }
}

pub fn parse_unified_diff_hunks(diff: &str) -> Vec<DiffHunk> {
    let mut hunks = Vec::new();
    let mut current: Option<DiffHunk> = None;

    for raw_line in diff.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.starts_with("@@ ") {
            if let Some(prev) = current.take() {
                hunks.push(prev);
            }
            if let Some(after_at) = line.strip_prefix("@@ ") {
                if let Some((coords, _ctx_tail)) = after_at.split_once(" @@") {
                    let mut parts = coords.split_whitespace();
                    if let (Some(old_tok), Some(new_tok)) = (parts.next(), parts.next()) {
                        if let (Some((os, oc)), Some((ns, nc))) = (
                            parse_hunk_range_token(old_tok),
                            parse_hunk_range_token(new_tok),
                        ) {
                            current = Some(DiffHunk {
                                index: hunks.len(),
                                header: line.to_string(),
                                old_start: os,
                                old_count: oc,
                                new_start: ns,
                                new_count: nc,
                                lines: Vec::new(),
                            });
                            continue;
                        }
                    }
                }
            }
        } else if let Some(ref mut cur) = current {
            if line.starts_with(' ') || line.starts_with('+') || line.starts_with('-') {
                cur.lines.push(line.to_string());
            } else if line.starts_with('\\') {
                // Ignore `\ No newline at end of file` markers inside hunk bodies
            }
        }
    }
    if let Some(last) = current {
        hunks.push(last);
    }
    hunks
}

pub fn apply_hunk_direction(text: &str, hunk: &DiffHunk, reverse: bool) -> anyhow::Result<String> {
    let eol = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing_nl = text.ends_with('\n');
    let mut lines: Vec<String> = if text.is_empty() {
        Vec::new()
    } else {
        let mut raw: Vec<String> = text
            .split('\n')
            .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
            .collect();
        if had_trailing_nl {
            raw.pop();
        }
        raw
    };

    let mut expected: Vec<&str> = Vec::new();
    let mut replacement: Vec<String> = Vec::new();
    for entry in &hunk.lines {
        if let Some(rest) = entry.strip_prefix(' ') {
            expected.push(rest);
            replacement.push(rest.to_string());
        } else if let Some(rest) = entry.strip_prefix('-') {
            if reverse {
                replacement.push(rest.to_string());
            } else {
                expected.push(rest);
            }
        } else if let Some(rest) = entry.strip_prefix('+') {
            if reverse {
                expected.push(rest);
            } else {
                replacement.push(rest.to_string());
            }
        }
    }

    let hint_start = if reverse {
        hunk.new_start.saturating_sub(1)
    } else {
        hunk.old_start.saturating_sub(1)
    };

    if expected.is_empty() {
        let insert_idx = hint_start.min(lines.len());
        lines.splice(insert_idx..insert_idx, replacement);
    } else {
        let slice_matches = |hay: &[String], at: usize| -> bool {
            at + expected.len() <= hay.len()
                && expected
                    .iter()
                    .enumerate()
                    .all(|(i, &exp)| hay[at + i] == exp)
        };
        let clamped_hint = hint_start.min(lines.len().saturating_sub(expected.len()));
        let mut found_at = if slice_matches(&lines, clamped_hint) {
            Some(clamped_hint)
        } else {
            None
        };
        if found_at.is_none() {
            for delta in 1..=16usize {
                if clamped_hint >= delta && slice_matches(&lines, clamped_hint - delta) {
                    found_at = Some(clamped_hint - delta);
                    break;
                }
                if slice_matches(&lines, clamped_hint + delta) {
                    found_at = Some(clamped_hint + delta);
                    break;
                }
            }
        }
        if found_at.is_none() {
            for idx in 0..=lines.len().saturating_sub(expected.len()) {
                if slice_matches(&lines, idx) {
                    found_at = Some(idx);
                    break;
                }
            }
        }
        let pos = found_at.ok_or_else(|| {
            anyhow::anyhow!(
                "Diff hunk {} could not be matched cleanly against current content",
                hunk.header
            )
        })?;
        lines.splice(pos..pos + expected.len(), replacement);
    }

    if lines.is_empty() {
        Ok(String::new())
    } else {
        let mut out = lines.join(eol);
        if had_trailing_nl || text.is_empty() {
            out.push_str(eol);
        }
        Ok(out)
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn record_file_backup_in_checkpoint(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
    title: &str,
    rel_path: &str,
    existed_before: bool,
    previous_content: Option<String>,
    new_content: Option<String>,
    diff: String,
) -> anyhow::Result<()> {
    store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                let cp = if let Some(existing) =
                    sess.checkpoints.iter_mut().find(|c| c.id == checkpoint_id)
                {
                    existing
                } else {
                    sess.checkpoints.push(TurnCheckpoint {
                        id: checkpoint_id.to_string(),
                        session_id: session_id.to_string(),
                        title: title.to_string(),
                        created_at: Utc::now(),
                        files: Vec::new(),
                    });
                    sess.checkpoints.last_mut().unwrap()
                };

                if let Some(existing_file) = cp.files.iter_mut().find(|f| f.rel_path == rel_path) {
                    // Keep the original pre-turn baseline (existed_before / previous_content)
                    existing_file.new_content = new_content;
                    existing_file.diff = diff;
                    existing_file.status = FileChangeStatus::PendingReview;
                } else {
                    cp.files.push(FileBackup {
                        rel_path: rel_path.to_string(),
                        existed_before,
                        previous_content,
                        new_content,
                        diff,
                        status: FileChangeStatus::PendingReview,
                    });
                }
                sess.updated_at = Utc::now();
            }
        })
        .await
}

pub async fn accept_checkpoint_file(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
    rel_path: &str,
) -> anyhow::Result<Session> {
    let updated = store
        .update(|s| {
            if let Some(sess) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(cp) = sess.checkpoints.iter_mut().find(|c| c.id == checkpoint_id) {
                    if let Some(file) = cp.files.iter_mut().find(|f| f.rel_path == rel_path) {
                        file.status = FileChangeStatus::Accepted;
                    }
                }
                sess.updated_at = Utc::now();
                return Some(sess.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    Ok(updated)
}

pub async fn revert_checkpoint_file(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
    rel_path: &str,
) -> anyhow::Result<Session> {
    let snap = store.snapshot().await;
    let sess = snap
        .sessions
        .iter()
        .find(|x| x.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    let cp = sess
        .checkpoints
        .iter()
        .find(|c| c.id == checkpoint_id)
        .ok_or_else(|| anyhow::anyhow!("Checkpoint not found"))?;
    let backup = cp
        .files
        .iter()
        .find(|f| f.rel_path == rel_path)
        .ok_or_else(|| anyhow::anyhow!("File '{rel_path}' not found in checkpoint"))?;

    let (ws_root, _) = crate::resolve_session_workspace_root(store, session_id, &sess.workspace_path);
    restore_backup_to_disk(&ws_root, backup)?;

    let updated = store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(cx) = sx.checkpoints.iter_mut().find(|c| c.id == checkpoint_id) {
                    if let Some(fx) = cx.files.iter_mut().find(|f| f.rel_path == rel_path) {
                        fx.status = FileChangeStatus::Reverted;
                    }
                }
                sx.updated_at = Utc::now();
                return Some(sx.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    Ok(updated)
}

pub async fn revert_checkpoint_hunk(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
    rel_path: &str,
    hunk_index: usize,
) -> anyhow::Result<Session> {
    let snap = store.snapshot().await;
    let sess = snap
        .sessions
        .iter()
        .find(|x| x.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    let cp = sess
        .checkpoints
        .iter()
        .find(|c| c.id == checkpoint_id)
        .ok_or_else(|| anyhow::anyhow!("Checkpoint not found"))?;
    let backup = cp
        .files
        .iter()
        .find(|f| f.rel_path == rel_path)
        .ok_or_else(|| anyhow::anyhow!("File '{rel_path}' not found in checkpoint"))?;

    let hunks = parse_unified_diff_hunks(&backup.diff);
    let hunk = hunks
        .get(hunk_index)
        .ok_or_else(|| anyhow::anyhow!("Diff hunk #{hunk_index} no longer exists"))?;

    let (ws_root, _) =
        crate::resolve_session_workspace_root(store, session_id, &sess.workspace_path);
    let abs = resolve_workspace_path(&ws_root, rel_path)?;
    let disk_text = if abs.exists() {
        std::fs::read_to_string(&abs)?
    } else {
        backup.new_content.clone().unwrap_or_default()
    };

    let updated_text = apply_hunk_direction(&disk_text, hunk, true)?;
    if !backup.existed_before && updated_text.is_empty() {
        if abs.exists() {
            std::fs::remove_file(&abs)?;
        }
    } else {
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&abs, &updated_text)?;
    }

    let baseline = backup.previous_content.as_deref().unwrap_or("");
    let next_diff = compute_unified_diff(rel_path, baseline, &updated_text);
    let all_reverted = next_diff.trim().is_empty();

    let updated = store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(cx) = sx.checkpoints.iter_mut().find(|c| c.id == checkpoint_id) {
                    if let Some(fx) = cx.files.iter_mut().find(|f| f.rel_path == rel_path) {
                        fx.new_content = Some(updated_text);
                        fx.diff = next_diff;
                        fx.status = if all_reverted {
                            FileChangeStatus::Reverted
                        } else {
                            FileChangeStatus::PendingReview
                        };
                    }
                }
                sx.updated_at = Utc::now();
                return Some(sx.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    Ok(updated)
}

pub async fn accept_checkpoint_hunk(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
    rel_path: &str,
    hunk_index: usize,
) -> anyhow::Result<Session> {
    let snap = store.snapshot().await;
    let sess = snap
        .sessions
        .iter()
        .find(|x| x.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    let cp = sess
        .checkpoints
        .iter()
        .find(|c| c.id == checkpoint_id)
        .ok_or_else(|| anyhow::anyhow!("Checkpoint not found"))?;
    let backup = cp
        .files
        .iter()
        .find(|f| f.rel_path == rel_path)
        .ok_or_else(|| anyhow::anyhow!("File '{rel_path}' not found in checkpoint"))?;

    let hunks = parse_unified_diff_hunks(&backup.diff);
    let hunk = hunks
        .get(hunk_index)
        .ok_or_else(|| anyhow::anyhow!("Diff hunk #{hunk_index} no longer exists"))?;

    let (ws_root, _) =
        crate::resolve_session_workspace_root(store, session_id, &sess.workspace_path);
    let abs = resolve_workspace_path(&ws_root, rel_path)?;
    let current_text = if abs.exists() {
        std::fs::read_to_string(&abs)?
    } else {
        backup.new_content.clone().unwrap_or_default()
    };

    let prev_base = backup.previous_content.as_deref().unwrap_or("");
    let next_base = apply_hunk_direction(prev_base, hunk, false)?;
    let next_diff = compute_unified_diff(rel_path, &next_base, &current_text);
    let all_accepted = next_diff.trim().is_empty();

    let updated = store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(cx) = sx.checkpoints.iter_mut().find(|c| c.id == checkpoint_id) {
                    if let Some(fx) = cx.files.iter_mut().find(|f| f.rel_path == rel_path) {
                        fx.previous_content = Some(next_base);
                        fx.new_content = Some(current_text);
                        fx.diff = next_diff;
                        fx.status = if all_accepted {
                            FileChangeStatus::Accepted
                        } else {
                            FileChangeStatus::PendingReview
                        };
                    }
                }
                sx.updated_at = Utc::now();
                return Some(sx.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    Ok(updated)
}

pub async fn rollback_entire_checkpoint(
    store: &CinderStore,
    session_id: &str,
    checkpoint_id: &str,
) -> anyhow::Result<Session> {
    let snap = store.snapshot().await;
    let sess = snap
        .sessions
        .iter()
        .find(|x| x.id == session_id)
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    let cp = sess
        .checkpoints
        .iter()
        .find(|c| c.id == checkpoint_id)
        .ok_or_else(|| anyhow::anyhow!("Checkpoint not found"))?;

    let (ws_root, _) = crate::resolve_session_workspace_root(store, session_id, &sess.workspace_path);
    for backup in cp.files.iter().rev() {
        if backup.status != FileChangeStatus::Reverted {
            restore_backup_to_disk(&ws_root, backup)?;
        }
    }

    let updated = store
        .update(|s| {
            if let Some(sx) = s.sessions.iter_mut().find(|x| x.id == session_id) {
                if let Some(cx) = sx.checkpoints.iter_mut().find(|c| c.id == checkpoint_id) {
                    for fx in &mut cx.files {
                        fx.status = FileChangeStatus::Reverted;
                    }
                }
                sx.updated_at = Utc::now();
                return Some(sx.clone());
            }
            None
        })
        .await?
        .ok_or_else(|| anyhow::anyhow!("Session not found"))?;
    Ok(updated)
}

fn restore_backup_to_disk(workspace_root: &Path, backup: &FileBackup) -> anyhow::Result<()> {
    let abs = resolve_workspace_path(workspace_root, &backup.rel_path)?;
    if backup.existed_before {
        if let Some(parent) = abs.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&abs, backup.previous_content.as_deref().unwrap_or(""))?;
    } else if abs.exists() {
        std::fs::remove_file(&abs)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_store::CinderPaths;
    use uuid::Uuid;

    #[test]
    fn checkpoint_revert_restores_original_file_content() {
        let dir = std::env::temp_dir().join(format!("cinder_cp_test_{}", Uuid::new_v4()));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let target_file = ws.join("sample.txt");
        std::fs::write(&target_file, "original content\n").unwrap();

        let paths = CinderPaths {
            app_data_dir: dir.join("app"),
            engines_dir: dir.join("app/engines"),
            state_file: dir.join("app/state.json"),
            default_vault_dir: dir.join("app/models"),
        };
        let store = CinderStore::init(paths).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sid = store
                .update(|s| {
                    s.settings.active_workspace_path = ws.to_string_lossy().to_string();
                    s.sessions[0].workspace_path = ws.to_string_lossy().to_string();
                    s.sessions[0].id.clone()
                })
                .await
                .unwrap();

            let cp_id = Uuid::new_v4().to_string();
            std::fs::write(&target_file, "modified content\n").unwrap();
            record_file_backup_in_checkpoint(
                &store,
                &sid,
                &cp_id,
                "Test Turn",
                "sample.txt",
                true,
                Some("original content\n".into()),
                Some("modified content\n".into()),
                "--- a/sample.txt\n+++ b/sample.txt\n-original content\n+modified content\n"
                    .into(),
            )
            .await
            .unwrap();

            assert_eq!(
                std::fs::read_to_string(&target_file).unwrap(),
                "modified content\n"
            );

            let sess = revert_checkpoint_file(&store, &sid, &cp_id, "sample.txt")
                .await
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(&target_file).unwrap(),
                "original content\n"
            );
            assert_eq!(sess.checkpoints[0].files[0].status, FileChangeStatus::Reverted);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_hunk_accept_and_revert_updates_disk_and_remaining_diff() {
        let dir = std::env::temp_dir().join(format!("cinder_hunk_test_{}", Uuid::new_v4()));
        let ws = dir.join("ws");
        std::fs::create_dir_all(&ws).unwrap();
        let target_file = ws.join("sample.txt");

        let mut old_lines = Vec::new();
        for i in 1..=20 {
            old_lines.push(format!("line {i}"));
        }
        let original = format!("{}\n", old_lines.join("\n"));
        let mut new_lines = old_lines.clone();
        new_lines[1] = "line 2 EDITED_A".into();
        new_lines[18] = "line 19 EDITED_B".into();
        let modified = format!("{}\n", new_lines.join("\n"));

        std::fs::write(&target_file, &modified).unwrap();
        let diff = compute_unified_diff("sample.txt", &original, &modified);
        let hunks = parse_unified_diff_hunks(&diff);
        assert_eq!(hunks.len(), 2, "expected 2 separated hunks: {diff}");

        let paths = CinderPaths::from_base_dir(dir.join("app"));
        let store = CinderStore::init(paths).unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        rt.block_on(async {
            let sid = store
                .update(|s| {
                    s.settings.active_workspace_path = ws.to_string_lossy().to_string();
                    s.sessions[0].workspace_path = ws.to_string_lossy().to_string();
                    s.sessions[0].id.clone()
                })
                .await
                .unwrap();

            let cp_id = Uuid::new_v4().to_string();
            record_file_backup_in_checkpoint(
                &store,
                &sid,
                &cp_id,
                "Multi-hunk edit",
                "sample.txt",
                true,
                Some(original.clone()),
                Some(modified.clone()),
                diff,
            )
            .await
            .unwrap();

            // Accept hunk #0 (top edit), keep file pending for hunk #1
            let sess = accept_checkpoint_hunk(&store, &sid, &cp_id, "sample.txt", 0)
                .await
                .unwrap();
            let file_rec = &sess.checkpoints[0].files[0];
            assert_eq!(file_rec.status, FileChangeStatus::PendingReview);
            let rem_hunks = parse_unified_diff_hunks(&file_rec.diff);
            assert_eq!(rem_hunks.len(), 1);
            assert!(file_rec.diff.contains("EDITED_B"));
            assert!(!file_rec.diff.contains("EDITED_A"));

            // Revert the remaining hunk #0 (which is EDITED_B): disk retains EDITED_A, reverts EDITED_B
            let sess2 = revert_checkpoint_hunk(&store, &sid, &cp_id, "sample.txt", 0)
                .await
                .unwrap();
            let on_disk = std::fs::read_to_string(&target_file).unwrap();
            assert!(on_disk.contains("line 2 EDITED_A"));
            assert!(on_disk.contains("line 19\n"));
            assert!(!on_disk.contains("EDITED_B"));
            assert_eq!(
                sess2.checkpoints[0].files[0].status,
                FileChangeStatus::Reverted
            );
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}

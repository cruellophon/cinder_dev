use chrono::{DateTime, Utc};
use harness_store::{normalize_workspace_trust_key, Session};
use harness_tools::rag::tokenize;
use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct SessionRecallHit {
    pub session_id: String,
    pub title: String,
    pub workspace_path: String,
    pub updated_at: DateTime<Utc>,
    pub score: f64,
    pub snippet: String,
}

fn extract_best_snippet(text: &str, query_terms: &[String], query_lower: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let match_pos = if !query_lower.is_empty() {
        lower.find(query_lower)
    } else {
        None
    }
    .or_else(|| query_terms.iter().find_map(|t| lower.find(t.as_str())))
    .unwrap_or(0);

    let byte_start = match_pos.saturating_sub(48);
    let mut start = byte_start.min(trimmed.len());
    while start > 0 && !trimmed.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = (start + 180).min(trimmed.len());
    while end < trimmed.len() && !trimmed.is_char_boundary(end) {
        end += 1;
    }
    let slice = trimmed[start..end].split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    out.push_str(&slice);
    if end < trimmed.len() {
        out.push('…');
    }
    out
}

/// Offline BM25 search across historical sessions' titles, workspace names, and messages.
pub fn search_sessions_bm25(
    sessions: &[Session],
    query: &str,
    exclude_session_id: Option<&str>,
    workspace_filter: Option<&str>,
    limit: usize,
) -> Vec<SessionRecallHit> {
    let query_lower = query.trim().to_ascii_lowercase();
    let query_terms = tokenize(query);
    if query_lower.is_empty() && query_terms.is_empty() {
        return Vec::new();
    }

    let ws_filter_key = workspace_filter
        .map(|w| normalize_workspace_trust_key(Path::new(w)))
        .filter(|k| !k.is_empty());

    struct DocEntry<'a> {
        sess: &'a Session,
        terms: HashMap<String, usize>,
        doc_len: usize,
        ws_name: String,
    }

    let mut docs = Vec::new();
    for s in sessions {
        if exclude_session_id == Some(s.id.as_str()) {
            continue;
        }
        if let Some(ref wf) = ws_filter_key {
            if normalize_workspace_trust_key(Path::new(&s.workspace_path)) != *wf {
                continue;
            }
        }
        let ws_name = Path::new(&s.workspace_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();

        let mut terms: HashMap<String, usize> = HashMap::new();
        let mut doc_len = 0usize;
        for tok in tokenize(&s.title) {
            *terms.entry(tok).or_insert(0) += 3;
            doc_len += 3;
        }
        for tok in tokenize(&ws_name) {
            *terms.entry(tok).or_insert(0) += 2;
            doc_len += 2;
        }
        for m in &s.messages {
            for tok in tokenize(&m.content) {
                *terms.entry(tok).or_insert(0) += 1;
                doc_len += 1;
            }
        }
        docs.push(DocEntry {
            sess: s,
            terms,
            doc_len: doc_len.max(1),
            ws_name,
        });
    }

    if docs.is_empty() {
        return Vec::new();
    }

    let n_docs = docs.len() as f64;
    let avg_len = (docs.iter().map(|d| d.doc_len).sum::<usize>() as f64 / n_docs).max(1.0);
    let mut doc_freqs: HashMap<String, usize> = HashMap::new();
    for d in &docs {
        for qt in &query_terms {
            if d.terms.contains_key(qt) {
                *doc_freqs.entry(qt.clone()).or_insert(0) += 1;
            }
        }
    }

    let k1 = 1.5_f64;
    let b = 0.75_f64;
    let mut hits = Vec::new();

    for d in docs {
        let mut score = 0.0_f64;
        for qt in &query_terms {
            let tf = *d.terms.get(qt).unwrap_or(&0) as f64;
            if tf > 0.0 {
                let df = *doc_freqs.get(qt).unwrap_or(&1) as f64;
                let idf = ((n_docs - df + 0.5) / (df + 0.5) + 1.0).ln().max(0.1);
                let denom = tf + k1 * (1.0 - b + b * (d.doc_len as f64 / avg_len));
                score += idf * (tf * (k1 + 1.0) / denom);
            }
        }

        // Exact phrase fallback bonus (handles short substrings / identifiers)
        let title_match = !query_lower.is_empty() && d.sess.title.to_ascii_lowercase().contains(&query_lower);
        let ws_match = !query_lower.is_empty() && d.ws_name.to_ascii_lowercase().contains(&query_lower);
        if title_match {
            score += 2.2;
        } else if ws_match {
            score += 1.2;
        }

        let mut best_msg: Option<(usize, &str)> = None;
        for m in d.sess.messages.iter().rev() {
            let low = m.content.to_ascii_lowercase();
            let mut hits_in_msg = 0usize;
            if !query_lower.is_empty() && low.contains(&query_lower) {
                hits_in_msg += 3;
            }
            for qt in &query_terms {
                if low.contains(qt.as_str()) {
                    hits_in_msg += 1;
                }
            }
            if hits_in_msg > best_msg.map(|(c, _)| c).unwrap_or(0) {
                best_msg = Some((hits_in_msg, m.content.as_str()));
            }
        }
        if !query_lower.is_empty() && best_msg.is_some_and(|(_, t)| t.to_ascii_lowercase().contains(&query_lower)) {
            score += 1.8;
        }

        if score <= 0.0 {
            continue;
        }

        let snippet = best_msg
            .map(|(_, body)| extract_best_snippet(body, &query_terms, &query_lower))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("{} messages", d.sess.messages.len()));

        hits.push(SessionRecallHit {
            session_id: d.sess.id.clone(),
            title: d.sess.title.clone(),
            workspace_path: d.sess.workspace_path.clone(),
            updated_at: d.sess.updated_at,
            score: (score * 100.0).round() / 100.0,
            snippet,
        });
    }

    hits.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| b.updated_at.cmp(&a.updated_at))
    });
    hits.truncate(limit.max(1));
    hits
}

pub fn format_session_recall_tool_output(hits: &[SessionRecallHit], query: &str) -> String {
    if hits.is_empty() {
        return format!("No past conversations matched '{query}'.");
    }
    let formatted: Vec<String> = hits
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let ws_lbl = if h.workspace_path.trim().is_empty() {
                "Standalone"
            } else {
                Path::new(&h.workspace_path)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Workspace")
            };
            format!(
                "[{}] \"{}\" ({}, {}, score: {})\n{}",
                i + 1,
                h.title,
                ws_lbl,
                h.updated_at.format("%Y-%m-%d %H:%M UTC"),
                h.score,
                h.snippet
            )
        })
        .collect();
    formatted.join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use harness_store::{AgentMode, ChatMessage};

    fn mk_msg(role: &str, content: &str) -> ChatMessage {
        ChatMessage {
            id: "m".into(),
            role: role.into(),
            content: content.into(),
            thinking: None,
            model_id: None,
            latency_ms: None,
            prompt_tokens: None,
            completion_tokens: None,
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
        }
    }

    fn mk_sess(id: &str, title: &str, ws: &str, msgs: Vec<&str>) -> Session {
        Session {
            id: id.into(),
            title: title.into(),
            workspace_path: ws.into(),
            mode: AgentMode::Auto,
            messages: msgs.into_iter().map(|t| mk_msg("assistant", t)).collect(),
            artifacts: Vec::new(),
            active_plan: None,
            pending_approval: None,
            pending_question: None,
            pending_fallback: None,
            checkpoints: Vec::new(),
            pinned: false,
            archived: false,
            created_at: Utc::now(),
            updated_at: Utc::now(),
        }
    }

    #[test]
    fn bm25_recall_ranks_relevant_sessions_excludes_current_and_handles_utf8() {
        let s1 = mk_sess(
            "s1",
            "PostgreSQL pooler debug",
            "/work/api",
            vec!["Configured pgbouncer transaction pooling with max_client_conn."],
        );
        let s2 = mk_sess(
            "s2",
            "Überprüfung Rust Async",
            "/work/rust",
            vec!["Die Tokio-Runtime zeigt ein Deadlock-Muster beim Lock — solution fixed!"],
        );
        let s3 = mk_sess(
            "s3",
            "Current chat",
            "/work/rust",
            vec!["pgbouncer transaction pooling mention inside active chat"],
        );

        let hits = search_sessions_bm25(&[s1.clone(), s2.clone(), s3], "pgbouncer pooling", Some("s3"), None, 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].session_id, "s1");

        let ws_hits = search_sessions_bm25(&[s1, s2], "Deadlock", None, Some("/work/rust"), 5);
        assert_eq!(ws_hits.len(), 1);
        assert_eq!(ws_hits[0].session_id, "s2");
        assert!(ws_hits[0].snippet.contains("Deadlock"));
    }
}

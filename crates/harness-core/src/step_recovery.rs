//! Shared step-level resilience, output-token budgeting, and schema-repair helpers
//! used across `agent_loop`, `orchestrator`, and `subagent`.

use serde_json::Value;

/// Compute an appropriate `max_tokens` ceiling for an agent, planner, or executor step.
///
/// Cloud models receive generous output budgets (up to 16,384 tokens on write-capable steps)
/// so full-file `write_file` JSON arguments are not truncated mid-payload. Local models scale
/// with their configured `local_ctx_size` so output tokens don't starve prompt context.
pub fn recommended_output_max_tokens(
    model_id: &str,
    local_ctx_size: u32,
    allow_large_writes: bool,
) -> u32 {
    if !model_id.starts_with("local::") {
        return if allow_large_writes { 16_384 } else { 8_192 };
    }
    if local_ctx_size >= 32_768 {
        if allow_large_writes { 8_192 } else { 6_144 }
    } else if local_ctx_size >= 16_384 {
        if allow_large_writes { 6_144 } else { 4_096 }
    } else {
        4_096
    }
}

/// Detect transient mid-stream HTTP/EOF decode errors that are safe to retry once.
pub fn is_transient_stream_decode_error(err_msg: &str) -> bool {
    let low = err_msg.to_ascii_lowercase();
    low.contains("error decoding response body")
        || low.contains("unexpected eof")
        || low.contains("connection reset")
        || low.contains("broken pipe")
        || low.contains("incomplete message")
}

/// Build a concise schema-repair hint that always shows `"path"` first for file-mutation tools
/// instead of `serde_json`'s alphabetical key order (`"content"` before `"path"`).
pub fn format_schema_repair_hint(tool_name: &str, schema: &Value, attempt: usize) -> String {
    match tool_name {
        "write_file" => format!(
            "\n\n[Schema Repair Hint ({attempt}/2): Retry `write_file` with valid JSON putting `path` FIRST: \
             {{\"path\":\"relative/file.ext\",\"content\":\"...\"}} — keep large files concise or write a clean scaffold and expand with `edit_file`.]"
        ),
        "edit_file" | "propose_edit" => format!(
            "\n\n[Schema Repair Hint ({attempt}/2): Retry `{tool_name}` with valid JSON putting `path` FIRST: \
             {{\"path\":\"relative/file.ext\",\"target\":\"exact existing lines\",\"replacement\":\"new lines\"}}]"
        ),
        _ => format!(
            "\n\n[Schema Repair Hint ({attempt}/2): Retry `{tool_name}` with valid JSON matching schema: {schema}]"
        ),
    }
}

/// Append a structured failure callout onto partial assistant content so prior progress
/// (tool traces, thoughts, token counts, checkpoints) is preserved instead of wiped.
pub fn append_preserved_error_callout(content: &mut String, model_id: &str, err_msg: &str) {
    let callout = format!("> [!WARNING]\n> **Request failed ({model_id})**\n>\n> {err_msg}");
    if content.trim().is_empty() {
        *content = callout;
    } else {
        *content = format!("{}\n\n{callout}", content.trim_end());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn adaptive_max_tokens_scales_for_cloud_and_local_ctx() {
        assert_eq!(recommended_output_max_tokens("google/gemini-2.5-pro", 32768, true), 16_384);
        assert_eq!(recommended_output_max_tokens("google/gemini-2.5-pro", 32768, false), 8_192);
        assert_eq!(recommended_output_max_tokens("local::gemma4:12b", 32768, true), 8_192);
        assert_eq!(recommended_output_max_tokens("local::gemma4:12b", 16384, true), 6_144);
        assert_eq!(recommended_output_max_tokens("local::gemma4:12b", 8192, true), 4_096);
    }

    #[test]
    fn schema_repair_hint_orders_path_before_content_for_write_file() {
        let hint = format_schema_repair_hint(
            "write_file",
            &json!({"properties":{"content":{"type":"string"},"path":{"type":"string"}}}),
            1,
        );
        let path_pos = hint.find("\"path\"").expect("contains path");
        let content_pos = hint.find("\"content\"").expect("contains content");
        assert!(path_pos < content_pos, "path must precede content: {hint}");
    }

    #[test]
    fn transient_decode_error_classifier_matches_stream_drops() {
        assert!(is_transient_stream_decode_error("error decoding response body"));
        assert!(is_transient_stream_decode_error("Unexpected EOF while reading chunk"));
        assert!(!is_transient_stream_decode_error("HTTP 401 Unauthorized"));
    }

    #[test]
    fn append_preserved_error_callout_keeps_existing_output() {
        let mut s = "Edited index.html".to_string();
        append_preserved_error_callout(&mut s, "local::gemma4:12b", "error decoding response body");
        assert!(s.starts_with("Edited index.html\n\n> [!WARNING]"));
        assert!(s.contains("local::gemma4:12b"));
    }
}

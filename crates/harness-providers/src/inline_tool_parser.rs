use crate::ToolCallRequest;
use serde_json::{json, Value};
use uuid::Uuid;

pub(crate) fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return None;
    }
    h.windows(n.len()).position(|w| {
        w.iter()
            .zip(n.iter())
            .all(|(&a, &b)| a.eq_ignore_ascii_case(&b))
    })
}

pub fn extract_think_tags(raw: &str) -> (String, Option<String>) {
    const TAG_PAIRS: &[(&str, &str)] = &[
        ("<think>", "</think>"),
        ("<thinking>", "</thinking>"),
        ("<thought>", "</thought>"),
        ("<|thought|>", "</|thought|>"),
        ("<|channel|>thought", "<|message|>"),
    ];

    let mut working = raw.to_string();
    let mut thoughts: Vec<String> = Vec::new();

    // 1. Extract all closed or unclosed opening-tag thought blocks.
    loop {
        let mut earliest: Option<(usize, usize, &str)> = None;
        for &(open, close) in TAG_PAIRS {
            if let Some(pos) = find_ascii_ci(&working, open) {
                if earliest.map(|(e, _, _)| pos < e).unwrap_or(true) {
                    earliest = Some((pos, open.len(), close));
                }
            }
        }
        let Some((start, open_len, close_tag)) = earliest else {
            break;
        };
        let after_open = start + open_len;
        if let Some(rel_end) = find_ascii_ci(&working[after_open..], close_tag) {
            let end = after_open + rel_end;
            let th = working[after_open..end].trim().to_string();
            if !th.is_empty() {
                thoughts.push(th);
            }
            let before = working[..start].trim_end();
            let after = working[end + close_tag.len()..].trim_start();
            working = match (before.is_empty(), after.is_empty()) {
                (true, true) => String::new(),
                (true, false) => after.to_string(),
                (false, true) => before.to_string(),
                (false, false) => format!("{before}\n\n{after}"),
            };
        } else {
            let unclosed = working[after_open..].trim().to_string();
            if !unclosed.is_empty() {
                thoughts.push(unclosed);
            }
            working = working[..start].trim().to_string();
            break;
        }
    }

    // 2. Handle orphan closing tags (e.g. llama.cpp / Ollama templates that prefill <think>).
    loop {
        let mut earliest_close: Option<(usize, usize)> = None;
        for &(_, close) in TAG_PAIRS {
            if let Some(pos) = find_ascii_ci(&working, close) {
                if earliest_close.map(|(e, _)| pos < e).unwrap_or(true) {
                    earliest_close = Some((pos, close.len()));
                }
            }
        }
        let Some((pos, close_len)) = earliest_close else {
            break;
        };
        let leaked = working[..pos].trim().to_string();
        if !leaked.is_empty() {
            thoughts.push(leaked);
        }
        working = working[pos + close_len..].trim_start().to_string();
    }

    // 3. Strip leading echoed `[Step N · ...]` lines if present.
    let mut kept_lines: Vec<&str> = Vec::new();
    let mut at_head = true;
    for line in working.lines() {
        let lt = line.trim();
        if at_head && lt.starts_with("[Step ") && lt.ends_with(']') {
            thoughts.push(lt[1..lt.len() - 1].to_string());
            continue;
        }
        if !lt.is_empty() {
            at_head = false;
        }
        kept_lines.push(line);
    }
    let clean = kept_lines.join("\n").trim().to_string();

    (
        clean,
        if thoughts.is_empty() {
            None
        } else {
            Some(thoughts.join("\n\n"))
        },
    )
}

pub fn extract_think_tags_streaming(raw: &str) -> (String, Option<String>) {
    extract_think_tags(raw)
}

pub(crate) fn strip_trailing_json_commas(src: &str) -> String {
    let bytes = src.as_bytes();
    let mut out = String::with_capacity(src.len());
    let mut i = 0usize;
    let mut in_string = false;
    while i < bytes.len() {
        let ch = src[i..].chars().next().unwrap_or('\0');
        let clen = ch.len_utf8();
        if in_string {
            out.push(ch);
            i += clen;
            if ch == '\\' && i < bytes.len() {
                if let Some(esc) = src[i..].chars().next() {
                    out.push(esc);
                    i += esc.len_utf8();
                }
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            i += clen;
            continue;
        }
        if ch == ',' {
            let next_non_ws = src[i + clen..].chars().find(|c| !c.is_whitespace());
            if matches!(next_non_ws, Some('}') | Some(']')) {
                i += clen;
                continue;
            }
        }
        out.push(ch);
        i += clen;
    }
    out
}

pub fn parse_gemma_like_args_to_json(body: &str) -> Option<Value> {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return Some(json!({}));
    }
    if let Ok(val) = serde_json::from_str::<Value>(trimmed) {
        return Some(val);
    }
    let no_trailing = strip_trailing_json_commas(trimmed);
    if let Ok(val) = serde_json::from_str::<Value>(&no_trailing) {
        return Some(val);
    }

    let bytes = trimmed.as_bytes();
    let mut out = String::with_capacity(trimmed.len() + 32);
    let mut i = 0usize;

    while i < bytes.len() {
        let rem = &trimmed[i..];
        if rem.starts_with("<|\"|>") {
            i += "<|\"|>".len();
            let after = &trimmed[i..];
            let end_rel = after.find("<|\"|>")?;
            let literal = &after[..end_rel];
            let quoted = serde_json::to_string(literal).ok()?;
            out.push_str(&quoted);
            i += end_rel + "<|\"|>".len();
            continue;
        }

        let ch = rem.chars().next()?;
        if ch == '"' {
            out.push('"');
            i += 1;
            while i < bytes.len() {
                let c = trimmed[i..].chars().next()?;
                out.push(c);
                i += c.len_utf8();
                if c == '\\' && i < bytes.len() {
                    let esc = trimmed[i..].chars().next()?;
                    out.push(esc);
                    i += esc.len_utf8();
                } else if c == '"' {
                    break;
                }
            }
            continue;
        }

        if ch == '\'' {
            let prev_non_ws = out.chars().rev().find(|c| !c.is_whitespace());
            if matches!(prev_non_ws, None | Some('{') | Some('[') | Some(',') | Some(':')) {
                i += 1;
                let mut lit = String::new();
                let mut closed = false;
                while i < bytes.len() {
                    let c = trimmed[i..].chars().next()?;
                    i += c.len_utf8();
                    if c == '\\' && i < bytes.len() {
                        let esc = trimmed[i..].chars().next()?;
                        lit.push(esc);
                        i += esc.len_utf8();
                    } else if c == '\'' {
                        closed = true;
                        break;
                    } else {
                        lit.push(c);
                    }
                }
                if !closed {
                    return None;
                }
                out.push_str(&serde_json::to_string(&lit).ok()?);
                continue;
            }
        }

        if ch.is_ascii_alphabetic() || ch == '_' {
            let prev_non_ws = out.chars().rev().find(|c| !c.is_whitespace());
            let mut end = i + ch.len_utf8();
            while end < bytes.len() {
                let nc = trimmed[end..].chars().next()?;
                if nc.is_ascii_alphanumeric() || nc == '_' {
                    end += nc.len_utf8();
                } else {
                    break;
                }
            }
            let ident = &trimmed[i..end];
            let next_non_ws = trimmed[end..].chars().find(|c| !c.is_whitespace());
            if matches!(prev_non_ws, Some('{') | Some(',')) && next_non_ws == Some(':') {
                out.push('"');
                out.push_str(ident);
                out.push('"');
                i = end;
                continue;
            }
            out.push_str(ident);
            i = end;
            continue;
        }

        out.push(ch);
        i += ch.len_utf8();
    }

    let cleaned = strip_trailing_json_commas(&out);
    serde_json::from_str::<Value>(&cleaned).ok()
}

pub(crate) fn extract_balanced_json_object(src: &str, open_brace_idx: usize) -> Option<usize> {
    if !src.get(open_brace_idx..)?.starts_with('{') {
        return None;
    }
    let bytes = src.as_bytes();
    let mut i = open_brace_idx;
    let mut depth = 0usize;
    while i < bytes.len() {
        let rem = &src[i..];
        if rem.starts_with("<|\"|>") {
            i += "<|\"|>".len();
            let rel_end = src[i..].find("<|\"|>")?;
            i += rel_end + "<|\"|>".len();
            continue;
        }
        let ch = rem.chars().next()?;
        if ch == '"' {
            i += 1;
            while i < bytes.len() {
                let c = src[i..].chars().next()?;
                i += c.len_utf8();
                if c == '\\' && i < bytes.len() {
                    let esc = src[i..].chars().next()?;
                    i += esc.len_utf8();
                } else if c == '"' {
                    break;
                }
            }
            continue;
        }
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(i + 1);
            }
        }
        i += ch.len_utf8();
    }
    None
}

pub(crate) fn is_valid_inline_tool_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

pub(crate) fn normalize_inline_tool_arguments(val: Option<&Value>) -> Value {
    match val {
        Some(Value::String(s)) => {
            let t = s.trim();
            if t.is_empty() {
                json!({})
            } else {
                serde_json::from_str::<Value>(t)
                    .ok()
                    .or_else(|| parse_gemma_like_args_to_json(t))
                    .unwrap_or_else(|| json!({ "raw": s }))
            }
        }
        Some(Value::Null) | None => json!({}),
        Some(other) => other.clone(),
    }
}

pub(crate) fn parse_json_tool_object(val: &Value) -> Option<(String, Value)> {
    if let Some(name) = val.get("name").and_then(|v| v.as_str()) {
        let args = normalize_inline_tool_arguments(
            val.get("arguments").or_else(|| val.get("parameters")),
        );
        return Some((name.trim().to_string(), args));
    }
    if let Some(func) = val.get("function").and_then(|v| v.as_object()) {
        if let Some(name) = func.get("name").and_then(|v| v.as_str()) {
            let args = normalize_inline_tool_arguments(
                func.get("arguments").or_else(|| func.get("parameters")),
            );
            return Some((name.trim().to_string(), args));
        }
    }
    None
}

pub(crate) fn consume_optional_close_tag(src: &str, mut idx: usize, close_tags: &[&str]) -> usize {
    let ws = src[idx..]
        .find(|c: char| !c.is_whitespace())
        .unwrap_or(src.len() - idx);
    let after_ws = idx + ws;
    for tag in close_tags {
        if src[after_ws..].starts_with(tag) {
            idx = after_ws + tag.len();
            return idx;
        }
    }
    idx
}

pub(crate) fn strip_markdown_code_fence(s: &str) -> &str {
    let t = s.trim();
    if let Some(after_ticks) = t.strip_prefix("```") {
        let body = if let Some(nl) = after_ticks.find('\n') {
            &after_ticks[nl + 1..]
        } else {
            after_ticks
        };
        let body = body.trim();
        return body.strip_suffix("```").unwrap_or(body).trim();
    }
    t
}

pub fn strip_live_inline_tool_markup(s: &str) -> &str {
    const OPEN_MARKERS: [&str; 9] = [
        "<|tool_call|>",
        "<tool_call>",
        "<function_call>",
        "<function=",
        "```tool_call",
        "<｜tool▁calls▁begin｜>",
        "<｜tool▁call▁begin｜>",
        "<|tool_calls_begin|>",
        "<|tool_call_begin|>",
    ];
    let mut earliest: Option<usize> = None;
    for marker in OPEN_MARKERS {
        if let Some(pos) = s.find(marker) {
            earliest = Some(earliest.map_or(pos, |e| e.min(pos)));
        }
    }
    match earliest {
        Some(pos) => s[..pos].trim_end(),
        None => s,
    }
}

pub fn has_unparsed_tool_call_markup(text: &str) -> bool {
    const MARKERS: [&str; 7] = [
        "<tool_call>",
        "<|tool_call|>",
        "<function_call>",
        "<function=",
        "<｜tool▁call▁begin｜>",
        "<|tool_call_begin|>",
        "```tool_call",
    ];
    MARKERS.iter().any(|m| text.contains(m))
}

/// Extract inline fallback tool calls across Gemma (`<|tool_call|>call:...`),
/// Qwen/Hermes (`<tool_call>{...}</tool_call>`), and DeepSeek
/// (`<｜tool▁call▁begin｜>...<｜tool▁call▁end｜>`) formats, stripping matched
/// raw markup from the returned assistant content.
pub fn extract_fallback_tool_calls_and_clean(
    text: &str,
    allowed_tool_names: &[&str],
) -> (String, Vec<ToolCallRequest>) {
    let is_allowed = |name: &str| -> bool {
        is_valid_inline_tool_name(name)
            && (allowed_tool_names.is_empty() || allowed_tool_names.contains(&name))
    };

    let mut spans: Vec<(usize, usize, ToolCallRequest)> = Vec::new();

    // 1. Gemma 3/4 inline format: `<|tool_call|>call:<name>{...}<|tool_call|>` (or JSON inside tag)
    const GEMMA_OPEN: &str = "<|tool_call|>";
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find(GEMMA_OPEN) {
        let start = pos + rel;
        let after_open = start + GEMMA_OPEN.len();
        let ws = text[after_open..]
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(text.len() - after_open);
        let body_start = after_open + ws;
        let rem = &text[body_start..];
        let after_call = rem.strip_prefix("call:").unwrap_or(rem);
        let after_call_abs = body_start + (rem.len() - after_call.len());

        let mut matched_span_end: Option<usize> = None;
        if after_call.starts_with('{') {
            if let Some(obj_end_rel) = extract_balanced_json_object(after_call, 0) {
                if let Some(val) = parse_gemma_like_args_to_json(&after_call[..obj_end_rel]) {
                    if let Some((name, args)) = parse_json_tool_object(&val) {
                        let span_end = consume_optional_close_tag(
                            text,
                            after_call_abs + obj_end_rel,
                            &["<|/tool_call|>", "<|tool_call|>"],
                        );
                        matched_span_end = Some(span_end);
                        if is_allowed(&name) {
                            spans.push((
                                start,
                                span_end,
                                ToolCallRequest {
                                    id: Uuid::new_v4().to_string(),
                                    name,
                                    arguments: args,
                                    thought_signature: None,
                                },
                            ));
                        }
                    }
                }
            }
        } else if let Some(brace_rel) = after_call.find('{') {
            let name = after_call[..brace_rel].trim();
            if is_valid_inline_tool_name(name) {
                if let Some(obj_end_rel) = extract_balanced_json_object(after_call, brace_rel) {
                    if let Some(args) =
                        parse_gemma_like_args_to_json(&after_call[brace_rel..obj_end_rel])
                    {
                        let span_end = consume_optional_close_tag(
                            text,
                            after_call_abs + obj_end_rel,
                            &["<|/tool_call|>", "<|tool_call|>"],
                        );
                        matched_span_end = Some(span_end);
                        if is_allowed(name) {
                            spans.push((
                                start,
                                span_end,
                                ToolCallRequest {
                                    id: Uuid::new_v4().to_string(),
                                    name: name.to_string(),
                                    arguments: args,
                                    thought_signature: None,
                                },
                            ));
                        }
                    }
                }
            }
        }

        pos = matched_span_end.unwrap_or(after_open);
    }

    // 2. Qwen / Hermes / Llama / Mistral XML tags: `<tool_call>...</tool_call>` & `<function_call>...</function_call>`
    for (open_tag, close_tag) in [
        ("<tool_call>", "</tool_call>"),
        ("<function_call>", "</function_call>"),
    ] {
        let mut pos = 0usize;
        while let Some(rel) = text[pos..].find(open_tag) {
            let start = pos + rel;
            let after_open = start + open_tag.len();
            let next_open_rel = text[after_open..].find(open_tag);
            let close_rel = text[after_open..].find(close_tag);

            let (block_end, span_end) = match (close_rel, next_open_rel) {
                (Some(cr), Some(no)) if cr < no => {
                    (after_open + cr, after_open + cr + close_tag.len())
                }
                (Some(cr), None) => (after_open + cr, after_open + cr + close_tag.len()),
                (None, None) => (text.len(), text.len()),
                _ => {
                    pos = after_open;
                    continue;
                }
            };

            let inner = &text[after_open..block_end];
            let mut extracted_here: Vec<ToolCallRequest> = Vec::new();
            let mut idx = 0usize;
            while let Some(brace_rel) = inner[idx..].find('{') {
                let brace_abs = idx + brace_rel;
                let Some(obj_end) = extract_balanced_json_object(inner, brace_abs) else {
                    break;
                };
                let prefix_before_brace = inner[idx..brace_abs].trim();
                let gemma_name = prefix_before_brace
                    .strip_prefix("call:")
                    .unwrap_or(prefix_before_brace)
                    .trim();

                let json_slice = &inner[brace_abs..obj_end];
                if let Some(val) = parse_gemma_like_args_to_json(json_slice) {
                    if let Some((name, args)) = parse_json_tool_object(&val) {
                        if is_allowed(&name) {
                            extracted_here.push(ToolCallRequest {
                                id: Uuid::new_v4().to_string(),
                                name,
                                arguments: args,
                                thought_signature: None,
                            });
                        }
                    } else if is_allowed(gemma_name) {
                        extracted_here.push(ToolCallRequest {
                            id: Uuid::new_v4().to_string(),
                            name: gemma_name.to_string(),
                            arguments: val,
                            thought_signature: None,
                        });
                    }
                }
                idx = obj_end;
            }

            if !extracted_here.is_empty() {
                for req in extracted_here {
                    spans.push((start, span_end, req));
                }
            }
            pos = span_end;
        }
    }

    // 3. DeepSeek R1/V3 inline tokens: `<｜tool▁call▁begin｜>...<｜tool▁sep｜><name>...<｜tool▁call▁end｜>`
    for (open_tok, sep_tok, close_tok, calls_end_tok) in [
        (
            "<｜tool▁call▁begin｜>",
            "<｜tool▁sep｜>",
            "<｜tool▁call▁end｜>",
            "<｜tool▁calls▁end｜>",
        ),
        (
            "<|tool_call_begin|>",
            "<|tool_sep|>",
            "<|tool_call_end|>",
            "<|tool_calls_end|>",
        ),
    ] {
        let mut pos = 0usize;
        while let Some(rel) = text[pos..].find(open_tok) {
            let start = pos + rel;
            let after_open = start + open_tok.len();
            let (block_end, span_end) = if let Some(cr) = text[after_open..].find(close_tok) {
                (after_open + cr, after_open + cr + close_tok.len())
            } else if let Some(ce) = text[after_open..].find(calls_end_tok) {
                (after_open + ce, after_open + ce)
            } else {
                (text.len(), text.len())
            };

            let inner = &text[after_open..block_end];
            let payload_src = if let Some(sep_idx) = inner.find(sep_tok) {
                &inner[sep_idx + sep_tok.len()..]
            } else {
                inner
            };
            let trimmed_payload = payload_src.trim_start();
            let name_len = trimmed_payload
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')))
                .unwrap_or(trimmed_payload.len());
            let name = &trimmed_payload[..name_len];
            let arg_body = strip_markdown_code_fence(&trimmed_payload[name_len..]);
            let parsed_args = if arg_body.is_empty() {
                Some(json!({}))
            } else if let Some(brace_rel) = arg_body.find('{') {
                extract_balanced_json_object(arg_body, brace_rel)
                    .and_then(|end| parse_gemma_like_args_to_json(&arg_body[brace_rel..end]))
            } else {
                parse_gemma_like_args_to_json(arg_body)
            };

            if is_allowed(name) {
                if let Some(args) = parsed_args {
                    spans.push((
                        start,
                        span_end,
                        ToolCallRequest {
                            id: Uuid::new_v4().to_string(),
                            name: name.to_string(),
                            arguments: args,
                            thought_signature: None,
                        },
                    ));
                }
            }
            pos = span_end.max(after_open);
        }
    }

    // 4. Llama-3 / Hermes XML function tag: `<function=name>{...}</function>` or `<function=name({...})></function>`
    const LLAMA_FUNC_OPEN: &str = "<function=";
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find(LLAMA_FUNC_OPEN) {
        let start = pos + rel;
        let after_eq = start + LLAMA_FUNC_OPEN.len();
        let Some(gt_rel) = text[after_eq..].find('>') else {
            break;
        };
        let header = text[after_eq..after_eq + gt_rel].trim();
        let after_gt = after_eq + gt_rel + 1;
        let (block_end, span_end) = if let Some(cr) = text[after_gt..].find("</function>") {
            (after_gt + cr, after_gt + cr + "</function>".len())
        } else {
            (text.len(), text.len())
        };
        let (fn_name, inline_args_opt) = if let Some(paren_idx) = header.find('(') {
            let nm = header[..paren_idx].trim();
            let inside = header[paren_idx + 1..]
                .trim()
                .strip_suffix(')')
                .unwrap_or(header[paren_idx + 1..].trim());
            (nm, Some(inside))
        } else {
            (header, None)
        };
        if is_allowed(fn_name) {
            let body = inline_args_opt.unwrap_or(text[after_gt..block_end].trim());
            let args_opt = if body.is_empty() {
                Some(json!({}))
            } else if let Some(brace_rel) = body.find('{') {
                extract_balanced_json_object(body, brace_rel)
                    .and_then(|end| parse_gemma_like_args_to_json(&body[brace_rel..end]))
            } else {
                parse_gemma_like_args_to_json(body)
            };
            if let Some(args) = args_opt {
                spans.push((
                    start,
                    span_end,
                    ToolCallRequest {
                        id: Uuid::new_v4().to_string(),
                        name: fn_name.to_string(),
                        arguments: args,
                        thought_signature: None,
                    },
                ));
            }
        }
        pos = span_end.max(after_gt);
    }

    // 5. Explicitly labeled markdown fenced tool blocks: ```tool_call\n{...}\n```
    const FENCE_OPEN: &str = "```tool_call";
    let mut pos = 0usize;
    while let Some(rel) = text[pos..].find(FENCE_OPEN) {
        let start = pos + rel;
        let after_tag = start + FENCE_OPEN.len();
        let after_line = text[after_tag..]
            .find('\n')
            .map(|n| after_tag + n + 1)
            .unwrap_or(after_tag);
        let Some(close_rel) = text[after_line..].find("```") else {
            break;
        };
        let block = text[after_line..after_line + close_rel].trim();
        let span_end = after_line + close_rel + 3;
        let mut idx = 0usize;
        while let Some(brace_rel) = block[idx..].find('{') {
            let brace_abs = idx + brace_rel;
            let Some(obj_end) = extract_balanced_json_object(block, brace_abs) else {
                break;
            };
            if let Some(val) = parse_gemma_like_args_to_json(&block[brace_abs..obj_end]) {
                if let Some((name, args)) = parse_json_tool_object(&val) {
                    if is_allowed(&name) {
                        spans.push((
                            start,
                            span_end,
                            ToolCallRequest {
                                id: Uuid::new_v4().to_string(),
                                name,
                                arguments: args,
                                thought_signature: None,
                            },
                        ));
                    }
                }
            }
            idx = obj_end;
        }
        pos = span_end;
    }

    if spans.is_empty() {
        return (text.to_string(), Vec::new());
    }

    spans.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(&b.1)));

    // Keep overlapping spans that share the exact same [start, end) (e.g. multi-call XML block)
    // and discard nested/partially overlapping spans with a strictly smaller/crossed start.
    let mut accepted_spans: Vec<(usize, usize)> = Vec::new();
    let mut tool_calls: Vec<ToolCallRequest> = Vec::with_capacity(spans.len());
    let mut last_end = 0usize;
    let mut last_exact_span: Option<(usize, usize)> = None;
    for (s, e, req) in spans {
        if last_exact_span == Some((s, e)) {
            tool_calls.push(req);
            continue;
        }
        if s < last_end {
            continue;
        }
        accepted_spans.push((s, e));
        last_exact_span = Some((s, e));
        last_end = e;
        tool_calls.push(req);
    }

    let mut stitched = String::with_capacity(text.len());
    let mut cursor = 0usize;
    for (s, e) in accepted_spans {
        if s > cursor {
            stitched.push_str(&text[cursor..s]);
        }
        cursor = e;
    }
    if cursor < text.len() {
        stitched.push_str(&text[cursor..]);
    }

    for wrapper in [
        "<｜tool▁calls▁begin｜>",
        "<｜tool▁calls▁end｜>",
        "<|tool_calls_begin|>",
        "<|tool_calls_end|>",
    ] {
        if stitched.contains(wrapper) {
            stitched = stitched.replace(wrapper, "");
        }
    }

    // Collapse runs of 3+ consecutive newlines caused by stripping tool blocks.
    let mut collapsed = String::with_capacity(stitched.len());
    let mut empty_run = 0usize;
    for line in stitched.lines() {
        if line.trim().is_empty() {
            empty_run += 1;
            if empty_run <= 1 && !collapsed.is_empty() {
                collapsed.push('\n');
            }
        } else {
            empty_run = 0;
            if !collapsed.is_empty() {
                collapsed.push('\n');
            }
            collapsed.push_str(line.trim_end());
        }
    }

    (collapsed.trim().to_string(), tool_calls)
}


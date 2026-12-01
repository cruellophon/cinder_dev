use chrono::NaiveDate;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use walkdir::WalkDir;

const MAX_VAULT_NOTES: usize = 2000;
const MAX_NOTE_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultHeading {
    pub level: u8,
    pub text: String,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultLinkRef {
    pub raw: String,
    pub target_note: String,
    pub heading: Option<String>,
    pub alias: Option<String>,
    pub resolved_rel_path: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultBacklink {
    pub source_rel_path: String,
    pub source_title: String,
    pub line: usize,
    pub context_line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UnlinkedMention {
    pub source_rel_path: String,
    pub source_title: String,
    pub target_rel_path: String,
    pub line: usize,
    pub matched_text: String,
    pub context_line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VaultNote {
    pub rel_path: String,
    pub stem: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub frontmatter: Vec<(String, String)>,
    pub tags: Vec<String>,
    pub headings: Vec<VaultHeading>,
    pub outgoing_links: Vec<VaultLinkRef>,
    pub backlinks: Vec<VaultBacklink>,
    pub snippet: String,
    #[serde(default)]
    pub modified_unix_secs: u64,
    #[serde(default)]
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DailyNoteConfig {
    pub folder: String,
    pub format: String,
    pub template: Option<String>,
}

impl Default for DailyNoteConfig {
    fn default() -> Self {
        Self {
            folder: "Daily".to_string(),
            format: "YYYY-MM-DD".to_string(),
            template: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VaultIndex {
    pub workspace_path: String,
    pub notes: Vec<VaultNote>,
    pub tag_counts: Vec<(String, usize)>,
    pub daily_config: DailyNoteConfig,
    pub is_obsidian_vault: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ParsedFrontmatter<'a> {
    pub properties: Vec<(String, String)>,
    pub title: Option<String>,
    pub aliases: Vec<String>,
    pub tags: Vec<String>,
    pub body: &'a str,
    pub body_start_line: usize,
}

fn unquote_yaml_scalar(s: &str) -> String {
    let t = s.trim();
    if t.len() >= 2
        && ((t.starts_with('"') && t.ends_with('"')) || (t.starts_with('\'') && t.ends_with('\'')))
    {
        t[1..t.len() - 1].trim().to_string()
    } else {
        t.to_string()
    }
}

fn parse_yaml_list_inline(val: &str) -> Vec<String> {
    let t = val.trim();
    if t.starts_with('[') && t.ends_with(']') && t.len() >= 2 {
        t[1..t.len() - 1]
            .split(',')
            .map(unquote_yaml_scalar)
            .filter(|s| !s.is_empty())
            .collect()
    } else if !t.is_empty() {
        t.split(',')
            .map(unquote_yaml_scalar)
            .filter(|s| !s.is_empty())
            .collect()
    } else {
        Vec::new()
    }
}

/// Parses optional leading YAML frontmatter (`--- ... ---`) without mutating the source text.
pub fn parse_frontmatter_and_body(raw: &str) -> ParsedFrontmatter<'_> {
    let normalized = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let mut lines_iter = normalized.split_inclusive('\n');
    let Some(first) = lines_iter.next() else {
        return ParsedFrontmatter {
            body: normalized,
            body_start_line: 1,
            ..Default::default()
        };
    };
    if first.trim_end_matches(&['\r', '\n'][..]).trim() != "---" {
        return ParsedFrontmatter {
            body: normalized,
            body_start_line: 1,
            ..Default::default()
        };
    }

    let mut offset = first.len();
    let mut fm_end_offset = None;
    let mut fm_lines: Vec<&str> = Vec::new();
    let mut line_no = 1usize;

    for line in lines_iter {
        line_no += 1;
        offset += line.len();
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]).trim();
        if trimmed == "---" || trimmed == "..." {
            fm_end_offset = Some(offset);
            break;
        }
        fm_lines.push(line.trim_end_matches(&['\r', '\n'][..]));
        if fm_lines.len() > 160 {
            break;
        }
    }

    let Some(end_off) = fm_end_offset else {
        return ParsedFrontmatter {
            body: normalized,
            body_start_line: 1,
            ..Default::default()
        };
    };

    let mut out = ParsedFrontmatter {
        properties: Vec::new(),
        title: None,
        aliases: Vec::new(),
        tags: Vec::new(),
        body: &normalized[end_off..],
        body_start_line: line_no + 1,
    };

    let mut current_list_key: Option<String> = None;
    let mut list_buf: Vec<String> = Vec::new();

    let flush_list = |key: &mut Option<String>, buf: &mut Vec<String>, out: &mut ParsedFrontmatter<'_>| {
        if let Some(k) = key.take() {
            let items = std::mem::take(buf);
            if items.is_empty() {
                return;
            }
            let lower = k.to_ascii_lowercase();
            if lower == "tags" || lower == "tag" {
                for it in &items {
                    let norm = normalize_tag(it);
                    if !norm.is_empty() && !out.tags.contains(&norm) {
                        out.tags.push(norm);
                    }
                }
            } else if lower == "aliases" || lower == "alias" {
                for it in &items {
                    if !it.is_empty() && !out.aliases.contains(it) {
                        out.aliases.push(it.clone());
                    }
                }
            }
            out.properties.push((k, items.join(", ")));
        }
    };

    for raw_line in fm_lines {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("- ") {
            if current_list_key.is_some() {
                let item = unquote_yaml_scalar(rest);
                if !item.is_empty() {
                    list_buf.push(item);
                }
                continue;
            }
        }

        flush_list(&mut current_list_key, &mut list_buf, &mut out);

        if let Some((k_raw, v_raw)) = trimmed.split_once(':') {
            let key = k_raw.trim().to_string();
            let val = v_raw.trim();
            if key.is_empty() {
                continue;
            }
            let lower_key = key.to_ascii_lowercase();
            if val.is_empty() {
                current_list_key = Some(key);
                continue;
            }
            if lower_key == "tags" || lower_key == "tag" {
                let parsed = parse_yaml_list_inline(val);
                let mut joined = Vec::new();
                for it in parsed {
                    let norm = normalize_tag(&it);
                    if !norm.is_empty() {
                        if !out.tags.contains(&norm) {
                            out.tags.push(norm.clone());
                        }
                        joined.push(norm);
                    }
                }
                if !joined.is_empty() {
                    out.properties.push((key, joined.join(", ")));
                }
            } else if lower_key == "aliases" || lower_key == "alias" {
                let parsed = parse_yaml_list_inline(val);
                for it in &parsed {
                    if !it.is_empty() && !out.aliases.contains(it) {
                        out.aliases.push(it.clone());
                    }
                }
                if !parsed.is_empty() {
                    out.properties.push((key, parsed.join(", ")));
                }
            } else {
                let clean_v = unquote_yaml_scalar(val);
                if lower_key == "title" && !clean_v.is_empty() {
                    out.title = Some(clean_v.clone());
                }
                out.properties.push((key, clean_v));
            }
        }
    }
    flush_list(&mut current_list_key, &mut list_buf, &mut out);

    out
}

pub fn normalize_tag(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('#')
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-' && c != '/')
        .to_ascii_lowercase()
}

pub fn strip_markdown_link_suffix(raw: &str) -> String {
    let no_alias = raw.split('|').next().unwrap_or(raw).trim();
    let no_heading = no_alias.split('#').next().unwrap_or(no_alias).trim();
    let no_block = no_heading.split('^').next().unwrap_or(no_heading).trim();
    no_block.replace('\\', "/")
}

pub fn parse_wikilink_inner(inner: &str) -> Option<(String, Option<String>, Option<String>)> {
    let trimmed = inner.trim();
    if trimmed.is_empty() || trimmed.contains('\n') || trimmed.contains('\r') {
        return None;
    }
    let (target_part, alias) = match trimmed.split_once('|') {
        Some((t, a)) => {
            let a_t = a.trim();
            (
                t.trim(),
                (!a_t.is_empty()).then(|| a_t.to_string()),
            )
        }
        None => (trimmed, None),
    };
    let (note_part, heading) = match target_part.split_once('#') {
        Some((n, h)) => {
            let h_t = h.trim();
            (
                n.trim(),
                (!h_t.is_empty()).then(|| h_t.to_string()),
            )
        }
        None => (target_part, None),
    };
    let clean_note = note_part.trim().replace('\\', "/");
    if clean_note.is_empty() && heading.is_none() {
        return None;
    }
    Some((clean_note, heading, alias))
}

fn is_valid_tag_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '/')
}

fn extract_inline_tags(line: &str, out: &mut Vec<String>) {
    let chars: Vec<char> = line.chars().collect();
    let mut in_code = false;
    let mut i = 0usize;
    while i < chars.len() {
        if chars[i] == '`' {
            in_code = !in_code;
            i += 1;
            continue;
        }
        if !in_code && chars[i] == '#' {
            let prev_ok = i == 0 || !is_valid_tag_char(chars[i - 1]) && chars[i - 1] != '&' && chars[i - 1] != '/';
            if prev_ok {
                let mut j = i + 1;
                while j < chars.len() && is_valid_tag_char(chars[j]) {
                    j += 1;
                }
                if j > i + 1 {
                    let raw_tag: String = chars[i + 1..j].iter().collect();
                    let has_alpha = raw_tag.chars().any(|c| c.is_alphabetic());
                    let is_hex_color = (raw_tag.len() == 3 || raw_tag.len() == 6 || raw_tag.len() == 8)
                        && raw_tag.chars().all(|c| c.is_ascii_hexdigit());
                    if has_alpha && !is_hex_color {
                        let norm = raw_tag.trim_matches('/').to_ascii_lowercase();
                        if !norm.is_empty() && !out.contains(&norm) {
                            out.push(norm);
                        }
                    }
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn extract_wikilinks_from_line(
    line: &str,
    line_num: usize,
    out: &mut Vec<VaultLinkRef>,
) {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let mut in_inline_code = false;
    while i < bytes.len() {
        if bytes[i] == b'`' {
            in_inline_code = !in_inline_code;
            i += 1;
            continue;
        }
        if !in_inline_code && i + 1 < bytes.len() && bytes[i] == b'[' && bytes[i + 1] == b'[' {
            // Skip ![[embeds]] from treated link target? Actually Obsidian treats ![[note]] as link/transclusion too.
            if let Some(rel_close) = line[i + 2..].find("]]") {
                let inner = &line[i + 2..i + 2 + rel_close];
                if let Some((target_note, heading, alias)) = parse_wikilink_inner(inner) {
                    if !target_note.is_empty() {
                        out.push(VaultLinkRef {
                            raw: inner.trim().to_string(),
                            target_note,
                            heading,
                            alias,
                            resolved_rel_path: None,
                            line: line_num,
                        });
                    }
                }
                i = i + 2 + rel_close + 2;
                continue;
            }
        }
        i += 1;
    }
}

fn normalize_lookup_key(raw: &str) -> String {
    let s = raw
        .trim()
        .replace('\\', "/")
        .trim_start_matches("./")
        .trim_start_matches('/')
        .to_ascii_lowercase();
    s.strip_suffix(".md")
        .or_else(|| s.strip_suffix(".markdown"))
        .unwrap_or(&s)
        .to_string()
}

pub fn load_daily_note_config(workspace_root: &Path) -> DailyNoteConfig {
    let mut cfg = DailyNoteConfig::default();
    let obsidian_cfg = workspace_root.join(".obsidian").join("daily-notes.json");
    if let Ok(meta) = std::fs::metadata(&obsidian_cfg) {
        if meta.len() <= 64 * 1024 {
            if let Ok(raw) = std::fs::read_to_string(&obsidian_cfg) {
                if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                    if let Some(folder) = val.get("folder").and_then(|v| v.as_str()) {
                        cfg.folder = sanitize_relative_subpath(folder);
                    }
                    if let Some(fmt) = val.get("format").and_then(|v| v.as_str()) {
                        let trimmed = fmt.trim();
                        if !trimmed.is_empty() && !trimmed.contains("..") {
                            cfg.format = trimmed.to_string();
                        }
                    }
                    if let Some(tpl) = val.get("template").and_then(|v| v.as_str()) {
                        let clean = sanitize_relative_subpath(tpl);
                        if !clean.is_empty() {
                            cfg.template = Some(clean);
                        }
                    }
                }
            }
        }
    }
    if cfg.template.is_none() && workspace_root.join(".cinder").join("daily-template.md").is_file() {
        cfg.template = Some(".cinder/daily-template.md".to_string());
    }
    cfg
}

fn sanitize_relative_subpath(raw: &str) -> String {
    let replaced = raw.trim().replace('\\', "/");
    let parts: Vec<&str> = replaced
        .split('/')
        .map(str::trim)
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != ".." && !seg.contains(':'))
        .collect();
    parts.join("/")
}

/// Formats a `NaiveDate` using common Obsidian/Moment.js daily-note format tokens.
pub fn format_obsidian_date(fmt: &str, date: NaiveDate) -> String {
    let clean_fmt = if fmt.trim().is_empty() {
        "YYYY-MM-DD"
    } else {
        fmt.trim()
    };
    let chrono_fmt = clean_fmt
        .replace("YYYY", "%Y")
        .replace("YY", "%y")
        .replace("MMMM", "%B")
        .replace("MMM", "%b")
        .replace("MM", "%m")
        .replace("DD", "%d")
        .replace("dddd", "%A")
        .replace("ddd", "%a");
    let formatted = date.format(&chrono_fmt).to_string();
    sanitize_relative_subpath(&formatted)
}

pub fn resolve_daily_note_rel_path(workspace_root: &Path, date: NaiveDate) -> anyhow::Result<String> {
    if workspace_root.as_os_str().is_empty() {
        anyhow::bail!("Select a workspace folder before opening a Daily Note.");
    }
    let cfg = load_daily_note_config(workspace_root);
    let date_part = format_obsidian_date(&cfg.format, date);
    let file_stem = if date_part.is_empty() {
        date.format("%Y-%m-%d").to_string()
    } else {
        date_part
    };
    let mut rel = if cfg.folder.is_empty() {
        file_stem
    } else {
        format!("{}/{}", cfg.folder.trim_end_matches('/'), file_stem)
    };
    if !rel.to_ascii_lowercase().ends_with(".md") {
        rel.push_str(".md");
    }
    let _ = crate::sandbox::resolve_workspace_path(workspace_root, &rel)?;
    Ok(rel)
}

pub fn create_or_load_daily_note(
    workspace_root: &Path,
    date: NaiveDate,
) -> anyhow::Result<(String, bool)> {
    let rel = resolve_daily_note_rel_path(workspace_root, date)?;
    let abs = crate::sandbox::resolve_workspace_path(workspace_root, &rel)?;
    if abs.exists() {
        return Ok((rel, false));
    }

    let cfg = load_daily_note_config(workspace_root);
    let date_iso = date.format("%Y-%m-%d").to_string();
    let mut body = None;
    if let Some(ref tpl_rel) = cfg.template {
        let tpl_candidate = if tpl_rel.to_ascii_lowercase().ends_with(".md") {
            tpl_rel.clone()
        } else {
            format!("{tpl_rel}.md")
        };
        if let Ok(tpl_abs) = crate::sandbox::resolve_workspace_path(workspace_root, &tpl_candidate) {
            if let Ok(tpl_raw) = std::fs::read_to_string(&tpl_abs) {
                let year = date.format("%Y").to_string();
                let month = date.format("%m").to_string();
                let weekday = date.format("%A").to_string();
                let yesterday = (date - chrono::Duration::days(1))
                    .format("%Y-%m-%d")
                    .to_string();
                let tomorrow = (date + chrono::Duration::days(1))
                    .format("%Y-%m-%d")
                    .to_string();
                body = Some(
                    tpl_raw
                        .replace("{{date}}", &date_iso)
                        .replace("{{title}}", &date_iso)
                        .replace("{{year}}", &year)
                        .replace("{{month}}", &month)
                        .replace("{{weekday}}", &weekday)
                        .replace("{{yesterday}}", &yesterday)
                        .replace("{{tomorrow}}", &tomorrow),
                );
            }
        }
    }
    let content = body.unwrap_or_else(|| {
        format!(
            "---\ntags:\n  - daily\ndate: {date_iso}\n---\n\n# {date_iso}\n\n## Focus\n- [ ] \n\n## Notes\n\n"
        )
    });
    if let Some(parent) = abs.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&abs, content)?;
    Ok((rel, true))
}

impl VaultIndex {
    pub fn scan(workspace_root: &Path) -> Self {
        Self::scan_incremental(workspace_root, None)
    }

    pub fn scan_incremental(workspace_root: &Path, previous: Option<&Self>) -> Self {
        if workspace_root.as_os_str().is_empty() || !workspace_root.is_dir() {
            return Self::default();
        }
        let ws_str = workspace_root.to_string_lossy().to_string();
        let prev_map: HashMap<&str, &VaultNote> = match previous {
            Some(prev) if prev.workspace_path == ws_str => prev
                .notes
                .iter()
                .map(|n| (n.rel_path.as_str(), n))
                .collect(),
            _ => HashMap::new(),
        };
        let is_obsidian_vault = workspace_root.join(".obsidian").is_dir();
        let daily_config = load_daily_note_config(workspace_root);
        let mut notes = Vec::new();

        let walker = WalkDir::new(workspace_root)
            .max_depth(6)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| {
                let n = e.file_name().to_string_lossy();
                !matches!(
                    n.as_ref(),
                    ".git"
                        | "target"
                        | "node_modules"
                        | "__pycache__"
                        | ".venv"
                        | ".cinder"
                        | ".obsidian"
                        | ".trash"
                )
            });

        for entry in walker.flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let ext = path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext != "md" && ext != "markdown" {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let size_bytes = meta.len();
            if size_bytes > MAX_NOTE_BYTES {
                continue;
            }
            let modified_unix_secs = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let rel_path = path
                .strip_prefix(workspace_root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            if crate::risk::is_sensitive_secret_path(&rel_path) {
                continue;
            }
            let note = if modified_unix_secs > 0
                && prev_map.get(rel_path.as_str()).is_some_and(|n| {
                    n.modified_unix_secs == modified_unix_secs && n.size_bytes == size_bytes
                }) {
                let mut reused = prev_map[rel_path.as_str()].clone();
                reused.backlinks.clear();
                for link in &mut reused.outgoing_links {
                    link.resolved_rel_path = None;
                }
                reused
            } else {
                let Ok(raw) = std::fs::read_to_string(path) else {
                    continue;
                };
                parse_note_with_meta(&rel_path, path, &raw, modified_unix_secs, size_bytes)
            };
            notes.push(note);
            if notes.len() >= MAX_VAULT_NOTES {
                break;
            }
        }

        resolve_links_and_backlinks(&mut notes);

        let mut tag_map: BTreeMap<String, usize> = BTreeMap::new();
        for note in &notes {
            for tag in &note.tags {
                *tag_map.entry(tag.clone()).or_insert(0) += 1;
            }
        }
        let mut tag_counts: Vec<(String, usize)> = tag_map.into_iter().collect();
        tag_counts.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        Self {
            workspace_path: ws_str,
            notes,
            tag_counts,
            daily_config,
            is_obsidian_vault,
        }
    }

    pub fn find_note(&self, target: &str) -> Option<&VaultNote> {
        let key = normalize_lookup_key(&strip_markdown_link_suffix(target));
        if key.is_empty() {
            return None;
        }
        // 1. Exact rel_path (sans extension)
        if let Some(exact) = self
            .notes
            .iter()
            .find(|n| normalize_lookup_key(&n.rel_path) == key)
        {
            return Some(exact);
        }
        // 2. Exact stem match (shallowest path wins)
        let mut stem_matches: Vec<&VaultNote> = self
            .notes
            .iter()
            .filter(|n| n.stem.to_ascii_lowercase() == key)
            .collect();
        if !stem_matches.is_empty() {
            stem_matches.sort_by_key(|n| (n.rel_path.matches('/').count(), n.rel_path.len()));
            return Some(stem_matches[0]);
        }
        // 3. Exact title or alias match
        let lower = target.trim().to_ascii_lowercase();
        self.notes.iter().find(|n| {
            n.title.to_ascii_lowercase() == lower
                || n.aliases.iter().any(|a| a.to_ascii_lowercase() == lower)
        })
    }

    pub fn suggest_note_rel_path(&self, raw_target: &str) -> String {
        let base = strip_markdown_link_suffix(raw_target);
        let clean = sanitize_relative_subpath(&base);
        if clean.is_empty() {
            "untitled.md".to_string()
        } else if clean.to_ascii_lowercase().ends_with(".md")
            || clean.to_ascii_lowercase().ends_with(".markdown")
        {
            clean
        } else {
            format!("{clean}.md")
        }
    }

    pub fn neighborhood_paths(&self, rel_path: &str) -> HashSet<String> {
        self.neighborhood_paths_hops(rel_path, 1)
    }

    pub fn neighborhood_paths_hops(&self, rel_path: &str, hops: u8) -> HashSet<String> {
        if hops == 0 {
            return self.notes.iter().map(|n| n.rel_path.clone()).collect();
        }
        let Some(start) = self.find_note(rel_path) else {
            return HashSet::new();
        };
        let by_rel: HashMap<&str, &VaultNote> = self
            .notes
            .iter()
            .map(|n| (n.rel_path.as_str(), n))
            .collect();
        let mut visited: HashSet<String> = HashSet::new();
        let mut frontier: Vec<String> = vec![start.rel_path.clone()];
        visited.insert(start.rel_path.clone());
        let max_depth = hops.min(3);
        for _ in 0..max_depth {
            let mut next_frontier = Vec::new();
            for cur_rel in frontier {
                if let Some(note) = by_rel.get(cur_rel.as_str()) {
                    for link in &note.outgoing_links {
                        if let Some(ref resolved) = link.resolved_rel_path {
                            if visited.insert(resolved.clone()) {
                                next_frontier.push(resolved.clone());
                            }
                        }
                    }
                    for bl in &note.backlinks {
                        if visited.insert(bl.source_rel_path.clone()) {
                            next_frontier.push(bl.source_rel_path.clone());
                        }
                    }
                }
            }
            if next_frontier.is_empty() {
                break;
            }
            frontier = next_frontier;
        }
        visited
    }

    pub fn find_unlinked_mentions(
        &self,
        target_rel_path: &str,
        limit: usize,
    ) -> Vec<UnlinkedMention> {
        let Some(target) = self.find_note(target_rel_path) else {
            return Vec::new();
        };
        let ws_root = Path::new(&self.workspace_path);
        if self.workspace_path.is_empty() || !ws_root.is_dir() {
            return Vec::new();
        }

        let mut terms: Vec<String> = Vec::new();
        let mut seen_lower: HashSet<String> = HashSet::new();
        for cand in std::iter::once(target.title.as_str())
            .chain(std::iter::once(target.stem.as_str()))
            .chain(target.aliases.iter().map(String::as_str))
        {
            let trimmed = cand.trim();
            if trimmed.chars().count() < 3 {
                continue;
            }
            let low = trimmed.to_ascii_lowercase();
            if seen_lower.insert(low) {
                terms.push(trimmed.to_string());
            }
        }
        // Prefer longer names first so "Core Architecture" matches before "Architecture".
        terms.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
        if terms.is_empty() {
            return Vec::new();
        }

        let mut mentions = Vec::new();
        for note in &self.notes {
            if note.rel_path == target.rel_path {
                continue;
            }
            let Ok(abs) = crate::sandbox::resolve_workspace_path(ws_root, &note.rel_path) else {
                continue;
            };
            let Ok(raw) = std::fs::read_to_string(&abs) else {
                continue;
            };
            let fm = parse_frontmatter_and_body(&raw);
            let mut in_fence = false;
            for (idx, line) in fm.body.lines().enumerate() {
                let line_num = fm.body_start_line + idx;
                let trimmed = line.trim();
                if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
                    in_fence = !in_fence;
                    continue;
                }
                if in_fence || trimmed.is_empty() {
                    continue;
                }
                if let Some((_start, _end, matched_text)) =
                    find_first_unlinked_term_in_line(line, &terms)
                {
                    mentions.push(UnlinkedMention {
                        source_rel_path: note.rel_path.clone(),
                        source_title: note.title.clone(),
                        target_rel_path: target.rel_path.clone(),
                        line: line_num,
                        matched_text,
                        context_line: trimmed.chars().take(120).collect(),
                    });
                    if mentions.len() >= limit {
                        return mentions;
                    }
                }
            }
        }
        mentions
    }

    pub fn search(&self, query: &str, limit: usize) -> Vec<&VaultNote> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.notes.iter().take(limit).collect();
        }
        let mut scored: Vec<(i32, &VaultNote)> = self
            .notes
            .iter()
            .filter_map(|n| {
                let mut score = 0i32;
                let title_l = n.title.to_ascii_lowercase();
                let path_l = n.rel_path.to_ascii_lowercase();
                if title_l == q || n.stem.to_ascii_lowercase() == q {
                    score += 100;
                } else if title_l.contains(&q) {
                    score += 55;
                }
                if path_l.contains(&q) {
                    score += 35;
                }
                if n.aliases.iter().any(|a| a.to_ascii_lowercase().contains(&q)) {
                    score += 45;
                }
                let q_tag = q.trim_start_matches('#');
                if n.tags.iter().any(|t| t == q_tag || t.contains(q_tag)) {
                    score += 40;
                }
                if n.headings
                    .iter()
                    .any(|h| h.text.to_ascii_lowercase().contains(&q))
                {
                    score += 20;
                }
                if n.snippet.to_ascii_lowercase().contains(&q) {
                    score += 12;
                }
                (score > 0).then_some((score, n))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.rel_path.cmp(&b.1.rel_path)));
        scored.into_iter().take(limit).map(|(_, n)| n).collect()
    }
}

fn excluded_link_ranges_in_line(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut ranges = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        // Inline code span `...`
        if bytes[i] == b'`' {
            if let Some(rel_end) = line[i + 1..].find('`') {
                ranges.push((i, i + 1 + rel_end + 1));
                i = i + 1 + rel_end + 1;
                continue;
            }
        }
        // Wikilink [[...]]
        if i + 1 < bytes.len() && bytes[i] == b'[' && bytes[i + 1] == b'[' {
            if let Some(rel_close) = line[i + 2..].find("]]") {
                ranges.push((i, i + 2 + rel_close + 2));
                i = i + 2 + rel_close + 2;
                continue;
            }
        }
        // Markdown link [label](url)
        if bytes[i] == b'[' {
            if let Some(rel_mid) = line[i + 1..].find("](") {
                let after_paren = i + 1 + rel_mid + 2;
                if let Some(rel_end) = line[after_paren..].find(')') {
                    ranges.push((i, after_paren + rel_end + 1));
                    i = after_paren + rel_end + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    ranges
}

fn is_word_boundary_char(ch: char) -> bool {
    !ch.is_alphanumeric() && ch != '_' && ch != '-'
}

fn find_first_unlinked_term_in_line(
    line: &str,
    terms: &[String],
) -> Option<(usize, usize, String)> {
    let excluded = excluded_link_ranges_in_line(line);
    let low_line = line.to_ascii_lowercase();
    // Skip non-ASCII if byte lengths could diverge when lowercasing; keep safe UTF-8 boundary check.
    for term in terms {
        let low_term = term.to_ascii_lowercase();
        if low_term.is_empty() || !low_line.is_ascii() && low_line.len() != line.len() {
            continue;
        }
        let mut search_from = 0usize;
        while let Some(rel_idx) = low_line[search_from..].find(&low_term) {
            let start = search_from + rel_idx;
            let end = start + low_term.len();
            search_from = end;
            if !line.is_char_boundary(start) || !line.is_char_boundary(end) {
                continue;
            }
            let prev_ok = line[..start]
                .chars()
                .next_back()
                .is_none_or(is_word_boundary_char);
            let next_ok = line[end..].chars().next().is_none_or(is_word_boundary_char);
            if !prev_ok || !next_ok {
                continue;
            }
            let inside_excluded = excluded.iter().any(|&(s, e)| start < e && end > s);
            if inside_excluded {
                continue;
            }
            return Some((start, end, line[start..end].to_string()));
        }
    }
    None
}

pub fn link_unlinked_mention_in_file(
    workspace_root: &Path,
    source_rel_path: &str,
    line_num: usize,
    matched_text: &str,
    target_stem_or_title: &str,
) -> anyhow::Result<bool> {
    if line_num == 0 || matched_text.trim().is_empty() || target_stem_or_title.trim().is_empty() {
        return Ok(false);
    }
    let abs = crate::sandbox::resolve_workspace_path(workspace_root, source_rel_path)?;
    let raw = std::fs::read_to_string(&abs)?;
    let line_ending = if raw.contains("\r\n") { "\r\n" } else { "\n" };
    let had_trailing_newline = raw.ends_with('\n');
    let mut lines: Vec<String> = raw.lines().map(|l| l.to_string()).collect();
    let idx = line_num - 1;
    let Some(line) = lines.get(idx).cloned() else {
        return Ok(false);
    };
    let terms = vec![matched_text.to_string()];
    let Some((start, end, exact_slice)) = find_first_unlinked_term_in_line(&line, &terms) else {
        return Ok(false);
    };
    let target_clean = target_stem_or_title.trim();
    let wikilink = if exact_slice.eq_ignore_ascii_case(target_clean) {
        format!("[[{exact_slice}]]")
    } else {
        format!("[[{target_clean}|{exact_slice}]]")
    };
    let updated_line = format!("{}{}{}", &line[..start], wikilink, &line[end..]);
    lines[idx] = updated_line;
    let mut out = lines.join(line_ending);
    if had_trailing_newline {
        out.push_str(line_ending);
    }
    std::fs::write(&abs, out)?;
    Ok(true)
}

#[allow(dead_code)]
fn parse_note(rel_path: &str, abs_path: &Path, raw: &str) -> VaultNote {
    let meta = std::fs::metadata(abs_path).ok();
    let size_bytes = meta.as_ref().map(|m| m.len()).unwrap_or(raw.len() as u64);
    let modified_unix_secs = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    parse_note_with_meta(rel_path, abs_path, raw, modified_unix_secs, size_bytes)
}

fn parse_note_with_meta(
    rel_path: &str,
    abs_path: &Path,
    raw: &str,
    modified_unix_secs: u64,
    size_bytes: u64,
) -> VaultNote {
    let stem = abs_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(rel_path)
        .to_string();
    let fm = parse_frontmatter_and_body(raw);
    let mut tags = fm.tags;
    let mut headings = Vec::new();
    let mut outgoing_links = Vec::new();
    let mut first_h1: Option<String> = None;
    let mut snippet_lines = Vec::new();

    let mut in_fence = false;
    for (idx, line) in fm.body.lines().enumerate() {
        let line_num = fm.body_start_line + idx;
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            continue;
        }

        if let Some((level, htext)) = parse_heading_line(trimmed) {
            if level == 1 && first_h1.is_none() {
                first_h1 = Some(htext.clone());
            }
            headings.push(VaultHeading {
                level,
                text: htext,
                line: line_num,
            });
        } else if !trimmed.is_empty() && snippet_lines.len() < 3 {
            snippet_lines.push(trimmed.to_string());
        }

        extract_inline_tags(line, &mut tags);
        extract_wikilinks_from_line(line, line_num, &mut outgoing_links);
    }

    let title = fm.title.or(first_h1).unwrap_or_else(|| stem.clone());
    let snippet_joined = snippet_lines.join(" ");
    let snippet = if snippet_joined.chars().count() > 200 {
        format!("{}...", snippet_joined.chars().take(200).collect::<String>())
    } else {
        snippet_joined
    };

    VaultNote {
        rel_path: rel_path.to_string(),
        stem,
        title,
        aliases: fm.aliases,
        frontmatter: fm.properties,
        tags,
        headings,
        outgoing_links,
        backlinks: Vec::new(),
        snippet,
        modified_unix_secs,
        size_bytes,
    }
}

fn parse_heading_line(trimmed: &str) -> Option<(u8, String)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if hashes == 0 || hashes > 6 {
        return None;
    }
    let rest = trimmed.get(hashes..)?;
    if !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let txt = rest.trim().trim_end_matches('#').trim().to_string();
    (!txt.is_empty()).then_some((hashes as u8, txt))
}

fn resolve_links_and_backlinks(notes: &mut [VaultNote]) {
    let mut by_path: HashMap<String, usize> = HashMap::new();
    let mut by_stem: HashMap<String, Vec<usize>> = HashMap::new();
    let mut by_alias: HashMap<String, usize> = HashMap::new();

    for (idx, note) in notes.iter().enumerate() {
        by_path.insert(normalize_lookup_key(&note.rel_path), idx);
        by_stem
            .entry(note.stem.to_ascii_lowercase())
            .or_default()
            .push(idx);
        by_alias
            .entry(note.title.to_ascii_lowercase())
            .or_insert(idx);
        for alias in &note.aliases {
            by_alias
                .entry(alias.to_ascii_lowercase())
                .or_insert(idx);
        }
    }

    for indices in by_stem.values_mut() {
        indices.sort_by_key(|&i| (notes[i].rel_path.matches('/').count(), notes[i].rel_path.len()));
    }

    let mut backlinks_acc: Vec<Vec<VaultBacklink>> = vec![Vec::new(); notes.len()];

    for src_idx in 0..notes.len() {
        let src_rel = notes[src_idx].rel_path.clone();
        let src_title = notes[src_idx].title.clone();
        for link in &mut notes[src_idx].outgoing_links {
            let key = normalize_lookup_key(&link.target_note);
            let target_idx = by_path
                .get(&key)
                .copied()
                .or_else(|| by_stem.get(&key).and_then(|v| v.first().copied()))
                .or_else(|| by_alias.get(&link.target_note.trim().to_ascii_lowercase()).copied());

            if let Some(t_idx) = target_idx {
                let target_rel = notes[t_idx].rel_path.clone();
                link.resolved_rel_path = Some(target_rel);
                let context_line = format!("[[{}]]", link.raw);
                if t_idx != src_idx {
                    backlinks_acc[t_idx].push(VaultBacklink {
                        source_rel_path: src_rel.clone(),
                        source_title: src_title.clone(),
                        line: link.line,
                        context_line,
                    });
                }
            }
        }
    }

    for (idx, bls) in backlinks_acc.into_iter().enumerate() {
        notes[idx].backlinks = bls;
    }
}

/// Read-only `vault_query` tool execution for Obsidian/Markdown workspace notes.
pub fn execute_vault_query(workspace_root: &Path, args: &Value) -> anyhow::Result<String> {
    if workspace_root.as_os_str().is_empty() || !workspace_root.is_dir() {
        anyhow::bail!("No active workspace directory.");
    }
    let vault = VaultIndex::scan(workspace_root);
    let mode = args
        .get("mode")
        .and_then(|v| v.as_str())
        .unwrap_or("summary")
        .trim()
        .to_ascii_lowercase();
    let note_arg = args.get("note").and_then(|v| v.as_str()).unwrap_or("").trim();
    let tag_arg = args.get("tag").and_then(|v| v.as_str()).unwrap_or("").trim();
    let query_arg = args
        .get("query")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(12).clamp(1, 50) as usize;

    match mode.as_str() {
        "backlinks" => {
            let target = if !note_arg.is_empty() {
                note_arg
            } else {
                query_arg
            };
            let Some(note) = vault.find_note(target) else {
                return Ok(format!("No vault note matching '{target}' found."));
            };
            if note.backlinks.is_empty() {
                return Ok(format!(
                    "Note '{}' ({}) has 0 backlinks.",
                    note.title, note.rel_path
                ));
            }
            let lines: Vec<String> = note
                .backlinks
                .iter()
                .take(limit)
                .map(|b| format!("- {}:{} — {} ({})", b.source_rel_path, b.line, b.source_title, b.context_line))
                .collect();
            Ok(format!(
                "Backlinks to '{}' ({}):\n{}",
                note.title,
                note.rel_path,
                lines.join("\n")
            ))
        }
        "links" => {
            let target = if !note_arg.is_empty() {
                note_arg
            } else {
                query_arg
            };
            let Some(note) = vault.find_note(target) else {
                return Ok(format!("No vault note matching '{target}' found."));
            };
            if note.outgoing_links.is_empty() {
                return Ok(format!(
                    "Note '{}' ({}) has no outgoing [[wikilinks]].",
                    note.title, note.rel_path
                ));
            }
            let lines: Vec<String> = note
                .outgoing_links
                .iter()
                .take(limit)
                .map(|l| match &l.resolved_rel_path {
                    Some(p) => format!("- L{}: [[{}]] -> {}", l.line, l.raw, p),
                    None => format!("- L{}: [[{}]] -> [unresolved]", l.line, l.raw),
                })
                .collect();
            Ok(format!(
                "Outgoing links from '{}' ({}):\n{}",
                note.title,
                note.rel_path,
                lines.join("\n")
            ))
        }
        "tag" => {
            let tag = normalize_tag(if !tag_arg.is_empty() { tag_arg } else { query_arg });
            if tag.is_empty() {
                let top_tags: Vec<String> = vault
                    .tag_counts
                    .iter()
                    .take(limit)
                    .map(|(t, c)| format!("#{t} ({c})"))
                    .collect();
                return Ok(if top_tags.is_empty() {
                    "No tags found across workspace notes.".into()
                } else {
                    format!("Vault tags: {}", top_tags.join(", "))
                });
            }
            let matching: Vec<&VaultNote> = vault
                .notes
                .iter()
                .filter(|n| n.tags.iter().any(|t| t == &tag || t.starts_with(&format!("{tag}/"))))
                .take(limit)
                .collect();
            if matching.is_empty() {
                return Ok(format!("No notes tagged #{tag}."));
            }
            let lines: Vec<String> = matching
                .into_iter()
                .map(|n| format!("- {} ({})", n.title, n.rel_path))
                .collect();
            Ok(format!("Notes tagged #{tag}:\n{}", lines.join("\n")))
        }
        "note" => {
            let target = if !note_arg.is_empty() {
                note_arg
            } else {
                query_arg
            };
            let Some(note) = vault.find_note(target) else {
                return Ok(format!("No vault note matching '{target}' found."));
            };
            let tags = if note.tags.is_empty() {
                "none".into()
            } else {
                note.tags
                    .iter()
                    .map(|t| format!("#{t}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            let outline = if note.headings.is_empty() {
                "  (no headings)".into()
            } else {
                note.headings
                    .iter()
                    .take(20)
                    .map(|h| format!("  {} {} (L{})", "#".repeat(h.level as usize), h.text, h.line))
                    .collect::<Vec<_>>()
                    .join("\n")
            };
            Ok(format!(
                "Note: {} ({})\nTags: {}\nOutgoing links: {}, Backlinks: {}\nOutline:\n{}",
                note.title,
                note.rel_path,
                tags,
                note.outgoing_links.len(),
                note.backlinks.len(),
                outline
            ))
        }
        "orphans" => {
            let orphans: Vec<&VaultNote> = vault
                .notes
                .iter()
                .filter(|n| n.backlinks.is_empty() && n.outgoing_links.is_empty())
                .take(limit)
                .collect();
            if orphans.is_empty() {
                return Ok("No orphan notes (every note has at least one link or backlink).".into());
            }
            let lines: Vec<String> = orphans
                .into_iter()
                .map(|n| format!("- {} ({})", n.title, n.rel_path))
                .collect();
            Ok(format!("Orphan notes:\n{}", lines.join("\n")))
        }
        _ => {
            if !query_arg.is_empty() || !note_arg.is_empty() {
                let q = if !query_arg.is_empty() { query_arg } else { note_arg };
                let hits = vault.search(q, limit);
                if hits.is_empty() {
                    return Ok(format!("No vault notes matched '{q}'."));
                }
                let lines: Vec<String> = hits
                    .into_iter()
                    .map(|n| {
                        format!(
                            "- {} ({}) [{} links, {} backlinks, tags: {}]",
                            n.title,
                            n.rel_path,
                            n.outgoing_links.len(),
                            n.backlinks.len(),
                            if n.tags.is_empty() {
                                "-".into()
                            } else {
                                n.tags.join(", ")
                            }
                        )
                    })
                    .collect();
                return Ok(format!("Vault notes matching '{q}':\n{}", lines.join("\n")));
            }
            let total_links: usize = vault.notes.iter().map(|n| n.outgoing_links.len()).sum();
            let top_tags: Vec<String> = vault
                .tag_counts
                .iter()
                .take(10)
                .map(|(t, c)| format!("#{t} ({c})"))
                .collect();
            let sample_notes: Vec<String> = vault
                .notes
                .iter()
                .take(limit)
                .map(|n| {
                    format!(
                        "- {} ({}) [out {}, in {}]",
                        n.title,
                        n.rel_path,
                        n.outgoing_links.len(),
                        n.backlinks.len()
                    )
                })
                .collect();
            Ok(format!(
                "Vault summary: {} Markdown notes ({}), {} [[wikilinks]]\nDaily notes folder: '{}' (format {})\nTop tags: {}\nNotes:\n{}",
                vault.notes.len(),
                if vault.is_obsidian_vault {
                    "Obsidian .obsidian/ detected"
                } else {
                    "standard workspace Markdown"
                },
                total_links,
                if vault.daily_config.folder.is_empty() {
                    "(root)"
                } else {
                    &vault.daily_config.folder
                },
                vault.daily_config.format,
                if top_tags.is_empty() {
                    "none".into()
                } else {
                    top_tags.join(", ")
                },
                sample_notes.join("\n")
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn make_temp_ws(prefix: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("{prefix}_{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_frontmatter_tags_aliases_and_wikilinks_accurately() {
        let ws = make_temp_ws("cinder_vault_parse");
        std::fs::create_dir_all(ws.join("notes")).unwrap();
        std::fs::write(
            ws.join("notes/Architecture.md"),
            "---\ntitle: Core Architecture\naliases: [Arch, System Design]\ntags: [architecture, rust]\n---\n\n# Overview\nSee [[Roadmap|The Plan]] and [[notes/Decisions#Auth]].\nInline #roadmap and #backend/api, ignore hex #ff00aa.\n```rust\n// #not_a_tag [[NotALink]]\n```\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("Roadmap.md"),
            "# Product Roadmap\nDepends on [[Arch]].\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("notes/Decisions.md"),
            "# Auth\nDecided.\n",
        )
        .unwrap();
        std::fs::write(ws.join("Orphan.md"), "# Lonely Note\nNo links here.\n").unwrap();

        let idx = VaultIndex::scan(&ws);
        assert_eq!(idx.notes.len(), 4);

        let arch = idx.find_note("Arch").expect("alias lookup");
        assert_eq!(arch.title, "Core Architecture");
        assert!(arch.tags.contains(&"architecture".to_string()));
        assert!(arch.tags.contains(&"roadmap".to_string()));
        assert!(arch.tags.contains(&"backend/api".to_string()));
        assert!(!arch.tags.iter().any(|t| t == "ff00aa" || t == "not_a_tag"));
        assert_eq!(arch.outgoing_links.len(), 2);
        assert_eq!(
            arch.outgoing_links[0].resolved_rel_path.as_deref(),
            Some("Roadmap.md")
        );
        assert_eq!(
            arch.outgoing_links[1].resolved_rel_path.as_deref(),
            Some("notes/Decisions.md")
        );
        assert_eq!(arch.backlinks.len(), 1);
        assert_eq!(arch.backlinks[0].source_rel_path, "Roadmap.md");

        let backlinks_txt = execute_vault_query(
            &ws,
            &serde_json::json!({ "mode": "backlinks", "note": "Architecture" }),
        )
        .unwrap();
        assert!(backlinks_txt.contains("Roadmap.md"));

        let orphans_txt =
            execute_vault_query(&ws, &serde_json::json!({ "mode": "orphans" })).unwrap();
        assert!(orphans_txt.contains("Orphan.md"));
        assert!(!orphans_txt.contains("Architecture.md"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn daily_notes_reads_obsidian_config_safely_and_prevents_traversal() {
        let ws = make_temp_ws("cinder_vault_daily");
        std::fs::create_dir_all(ws.join(".obsidian")).unwrap();
        std::fs::write(
            ws.join(".obsidian/daily-notes.json"),
            r#"{"folder":"../../outside/Journal","format":"YYYY/YYYY-MM-DD"}"#,
        )
        .unwrap();

        let date = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let (rel, created) = create_or_load_daily_note(&ws, date).unwrap();
        assert!(created);
        assert_eq!(rel, "outside/Journal/2026/2026-11-27.md");
        assert!(ws.join(&rel).exists());

        let (rel2, created2) = create_or_load_daily_note(&ws, date).unwrap();
        assert!(!created2);
        assert_eq!(rel2, rel);

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn incremental_scan_reuses_unchanged_notes_and_updates_modified_ones() {
        let ws = make_temp_ws("cinder_vault_incremental");
        std::fs::write(ws.join("Alpha.md"), "# Alpha\nSee [[Beta]].\n").unwrap();
        std::fs::write(ws.join("Beta.md"), "# Beta\nOriginal.\n").unwrap();

        let idx1 = VaultIndex::scan(&ws);
        assert_eq!(idx1.notes.len(), 2);
        let alpha1 = idx1.find_note("Alpha").unwrap();
        assert_eq!(alpha1.outgoing_links.len(), 1);

        // Append extra text to Beta so size_bytes changes even within the same second.
        std::fs::write(ws.join("Beta.md"), "# Beta Updated\nLinks to [[Alpha]].\n").unwrap();
        let idx2 = VaultIndex::scan_incremental(&ws, Some(&idx1));
        assert_eq!(idx2.notes.len(), 2);
        let beta2 = idx2.find_note("Beta.md").unwrap();
        assert_eq!(beta2.title, "Beta Updated");
        let alpha2 = idx2.find_note("Alpha.md").unwrap();
        assert_eq!(alpha2.backlinks.len(), 1);
        assert_eq!(alpha2.backlinks[0].source_rel_path, "Beta.md");

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn unlinked_mentions_ignores_existing_links_and_replaces_cleanly() {
        let ws = make_temp_ws("cinder_vault_mentions");
        std::fs::write(
            ws.join("AuthGuide.md"),
            "---\naliases: [Token Flow]\n---\n# Auth Guide\nDetails.\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("Notes.md"),
            "# Notes\nAlready linked [[AuthGuide]] on this line.\nWe should check Token Flow carefully.\n```rust\n// Token Flow inside code block\n```\n",
        )
        .unwrap();

        let idx = VaultIndex::scan(&ws);
        let mentions = idx.find_unlinked_mentions("AuthGuide.md", 10);
        assert_eq!(mentions.len(), 1);
        assert_eq!(mentions[0].line, 3);
        assert_eq!(mentions[0].matched_text, "Token Flow");

        let linked = link_unlinked_mention_in_file(
            &ws,
            "Notes.md",
            mentions[0].line,
            &mentions[0].matched_text,
            "AuthGuide",
        )
        .unwrap();
        assert!(linked);
        let updated = std::fs::read_to_string(ws.join("Notes.md")).unwrap();
        assert!(updated.contains("[[AuthGuide|Token Flow]]"));

        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn daily_note_template_supports_cinder_fallback_and_extended_tokens() {
        let ws = make_temp_ws("cinder_vault_cinder_tpl");
        std::fs::create_dir_all(ws.join(".cinder")).unwrap();
        std::fs::write(
            ws.join(".cinder/daily-template.md"),
            "# {{date}} ({{weekday}})\nPrev: [[{{yesterday}}]] | Next: [[{{tomorrow}}]] | {{year}}-{{month}}\n",
        )
        .unwrap();

        let date = NaiveDate::from_ymd_opt(2026, 11, 27).unwrap();
        let (rel, created) = create_or_load_daily_note(&ws, date).unwrap();
        assert!(created);
        let content = std::fs::read_to_string(ws.join(rel)).unwrap();
        assert!(content.contains("# 2026-11-27 (Friday)"));
        assert!(content.contains("[[2026-11-26]]"));
        assert!(content.contains("[[2026-11-28]]"));
        assert!(content.contains("2026-11"));

        let _ = std::fs::remove_dir_all(&ws);
    }
}

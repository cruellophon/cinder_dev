use super::{code_box_default_height, render_vertical_resize_handle};
use crate::theme::{ghost_button, CinderPalette};
use egui::{Color32, CornerRadius, Frame, Margin, Stroke};
use std::cell::{Cell, RefCell};
use std::collections::{hash_map::DefaultHasher, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

#[derive(Clone)]
struct CachedCodeEntry {
    code: String,
    lang: String,
    wrap_i32: i32,
    is_light: bool,
    font_bits: u32,
    theme_colors: [[u8; 4]; 4],
    job: Arc<egui::text::LayoutJob>,
    last_used: u64,
}


thread_local! {
    static CODE_CACHE_SEQ: Cell<u64> = const { Cell::new(0) };
    static CODE_JOB_CACHE: RefCell<HashMap<u64, CachedCodeEntry>> =
        RefCell::new(HashMap::with_capacity(64));
}

pub(crate) fn highlight_code_job_cached(
    code: &str,
    lang: &str,
    p: &CinderPalette,
    wrap_width: f32,
) -> Arc<egui::text::LayoutJob> {
    let wrap_i32 = if wrap_width.is_finite() {
        wrap_width.round() as i32
    } else {
        -1
    };
    let font_bits = p.code_font_size.to_bits();
    let theme_colors = [
        p.accent.to_array(),
        p.text.to_array(),
        p.green.to_array(),
        p.purple.to_array(),
    ];

    let mut hasher = DefaultHasher::new();
    code.hash(&mut hasher);
    lang.hash(&mut hasher);
    wrap_i32.hash(&mut hasher);
    p.is_light.hash(&mut hasher);
    font_bits.hash(&mut hasher);
    theme_colors.hash(&mut hasher);
    let key = hasher.finish();

    let seq = CODE_CACHE_SEQ.with(|c| {
        let next = c.get().wrapping_add(1);
        c.set(next);
        next
    });

    CODE_JOB_CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some(entry) = map.get_mut(&key) {
            if entry.wrap_i32 == wrap_i32
                && entry.is_light == p.is_light
                && entry.font_bits == font_bits
                && entry.theme_colors == theme_colors
                && entry.lang == lang
                && entry.code == code
            {
                entry.last_used = seq;
                return Arc::clone(&entry.job);
            }
        }
        if map.len() >= 256 {
            let mut order: Vec<(u64, u64)> = map.iter().map(|(&k, e)| (k, e.last_used)).collect();
            order.sort_by_key(|&(_, s)| s);
            let remove_n = order.len() / 2;
            for (k, _) in order.into_iter().take(remove_n) {
                map.remove(&k);
            }
        }
        let mut job = highlight_code_job(code, lang, p);
        if wrap_width.is_finite() {
            job.wrap.max_width = wrap_width;
        }
        let arc_job = Arc::new(job);
        map.insert(
            key,
            CachedCodeEntry {
                code: code.to_string(),
                lang: lang.to_string(),
                wrap_i32,
                is_light: p.is_light,
                font_bits,
                theme_colors,
                job: Arc::clone(&arc_job),
                last_used: seq,
            },
        );
        arc_job
    })
}


pub fn highlight_code_job(code: &str, lang: &str, p: &CinderPalette) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let mono = egui::FontId::monospace(p.code_font_size);
    let lang_lower = lang.trim().to_ascii_lowercase();
    let hash_comments = matches!(
        lang_lower.as_str(),
        "py" | "python" | "toml" | "sh" | "bash" | "zsh" | "ps1" | "powershell" | "yaml" | "yml"
    );

    let push_span = |job: &mut egui::text::LayoutJob, s: &str, color: Color32, italics: bool| {
        if s.is_empty() {
            return;
        }
        job.append(
            s,
            0.0,
            egui::TextFormat {
                font_id: mono.clone(),
                color,
                italics,
                ..Default::default()
            },
        );
    };

    let is_keyword = |w: &str| -> bool {
        matches!(
            w,
            "fn" | "pub"
                | "let"
                | "mut"
                | "const"
                | "static"
                | "async"
                | "await"
                | "impl"
                | "trait"
                | "struct"
                | "enum"
                | "type"
                | "match"
                | "if"
                | "else"
                | "for"
                | "while"
                | "loop"
                | "return"
                | "break"
                | "continue"
                | "use"
                | "mod"
                | "crate"
                | "self"
                | "Self"
                | "where"
                | "in"
                | "as"
                | "def"
                | "class"
                | "import"
                | "from"
                | "try"
                | "except"
                | "finally"
                | "with"
                | "lambda"
                | "yield"
                | "pass"
                | "raise"
                | "function"
                | "var"
                | "export"
                | "default"
                | "interface"
                | "extends"
                | "implements"
                | "new"
                | "typeof"
                | "true"
                | "false"
                | "null"
                | "None"
                | "Some"
                | "Ok"
                | "Err"
                | "and"
                | "or"
                | "not"
        )
    };

    for line in code.split_inclusive('\n') {
        let bytes = line.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let rest = &line[i..];

            if rest.starts_with("//") {
                push_span(&mut job, rest, p.muted, true);
                break;
            }
            if bytes[i] == b'#'
                && hash_comments
                && !rest.starts_with("#[")
                && !rest.starts_with("#![")
            {
                push_span(&mut job, rest, p.muted, true);
                break;
            }
            if (rest.starts_with("#[") || rest.starts_with("#![")) && !hash_comments {
                if let Some(close) = rest.find(']') {
                    let end = i + close + 1;
                    push_span(&mut job, &line[i..end], p.purple, false);
                    i = end;
                    continue;
                }
            }

            if bytes[i] == b'"' || bytes[i] == b'`' || bytes[i] == b'\'' {
                let delim = bytes[i];
                let mut has_close = delim != b'\'' || !matches!(lang_lower.as_str(), "rs" | "rust");
                let mut j = i + 1;
                if !has_close {
                    // For Rust, check if `'x'` character literal vs lifetime `'a`
                    while j < bytes.len() {
                        if bytes[j] == b'\\' && j + 1 < bytes.len() {
                            j += 2;
                            continue;
                        }
                        if bytes[j] == b'\'' {
                            has_close = (j - i) <= 4;
                            break;
                        }
                        if bytes[j].is_ascii_whitespace() || j - i > 4 {
                            break;
                        }
                        j += 1;
                    }
                    j = i + 1;
                }
                if has_close {
                    while j < bytes.len() {
                        if bytes[j] == b'\\' && j + 1 < bytes.len() {
                            j += 2;
                            continue;
                        }
                        if bytes[j] == delim {
                            j += 1;
                            break;
                        }
                        if bytes[j] == b'\n' {
                            break;
                        }
                        j += 1;
                    }
                    push_span(&mut job, &line[i..j], p.green, false);
                    i = j;
                    continue;
                }
            }

            if bytes[i].is_ascii_digit()
                && (i == 0 || !(bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_'))
            {
                let mut j = i + 1;
                while j < bytes.len()
                    && (bytes[j].is_ascii_alphanumeric()
                        || bytes[j] == b'.'
                        || bytes[j] == b'_')
                {
                    j += 1;
                }
                push_span(&mut job, &line[i..j], p.purple, false);
                i = j;
                continue;
            }

            if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
                let mut j = i + 1;
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                let word = &line[i..j];
                if j < bytes.len() && bytes[j] == b'!' {
                    j += 1;
                    push_span(&mut job, &line[i..j], p.purple, false);
                } else if is_keyword(word) {
                    push_span(&mut job, word, p.purple, false);
                } else if word.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false)
                    && word.len() > 1
                {
                    push_span(&mut job, word, p.accent_hot, false);
                } else {
                    push_span(&mut job, word, p.text, false);
                }
                i = j;
                continue;
            }

            let ch = rest.chars().next().unwrap();
            let next = i + ch.len_utf8();
            push_span(&mut job, &line[i..next], p.text, false);
            i = next;
        }
    }

    job
}

pub fn infer_code_snippet_filename(lang: &str, code: &str) -> String {
    for line in code.lines().take(3) {
        let trimmed = line.trim();
        let comment_rest = trimmed
            .strip_prefix(";;")
            .or_else(|| trimmed.strip_prefix(';'))
            .or_else(|| trimmed.strip_prefix("//"))
            .or_else(|| trimmed.strip_prefix('#'))
            .or_else(|| trimmed.strip_prefix("--"))
            .or_else(|| trimmed.strip_prefix("/*").map(|s| s.trim_end_matches("*/")));
        if let Some(rest) = comment_rest {
            for tok in rest.split_whitespace() {
                let clean = tok.trim_matches(|c: char| matches!(c, ':' | '`' | '\'' | '"' | '(' | ')'));
                if let Some((stem, ext)) = clean.rsplit_once('.') {
                    if !stem.is_empty()
                        && stem.len() <= 48
                        && !ext.is_empty()
                        && ext.len() <= 6
                        && stem
                            .chars()
                            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
                        && ext.chars().all(|c| c.is_ascii_alphanumeric())
                    {
                        return clean.to_string();
                    }
                }
            }
        }
    }

    let ext = match lang.trim().to_ascii_lowercase().as_str() {
        "racket" | "rkt" | "scheme" => "rkt",
        "python" | "py" => "py",
        "rust" | "rs" => "rs",
        "javascript" | "js" => "js",
        "typescript" | "ts" => "ts",
        "c" => "c",
        "cpp" | "c++" | "cxx" => "cpp",
        "java" => "java",
        "go" => "go",
        "html" => "html",
        "css" => "css",
        "json" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "sql" => "sql",
        "tex" | "latex" => "tex",
        "typ" | "typst" => "typ",
        "md" | "markdown" => "md",
        "sh" | "bash" => "sh",
        "ps1" | "powershell" => "ps1",
        _ => "txt",
    };
    format!("snippet.{ext}")
}


pub fn render_diff(ui: &mut egui::Ui, p: &CinderPalette, diff_text: &str, id_key: &str) {
    let lines: Vec<&str> = diff_text.lines().take(1500).collect();
    let line_count = lines.len().max(1);
    let (default_h, natural_h) = code_box_default_height(line_count, 11.5, 240.0, 80.0, 960.0);
    let size_id = ui.make_persistent_id(("diff_size", id_key));
    let (mut cur_h, mut user_resized) = ui
        .data(|d| d.get_temp::<(f32, bool)>(size_id))
        .unwrap_or((default_h, false));
    cur_h = cur_h.clamp(80.0, 960.0);

    Frame::new()
        .fill(p.bg_sidebar)
        .stroke(Stroke::new(1.0_f32, p.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            if natural_h > default_h + 8.0 || user_resized {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new(format!("diff · {line_count} lines"))
                            .size(10.5)
                            .monospace()
                            .color(p.muted),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let is_expanded = cur_h > default_h + 8.0;
                        let toggle_label = if is_expanded { "Collapse" } else { "Expand" };
                        if ghost_button(
                            ui,
                            p,
                            egui::RichText::new(toggle_label).small().color(p.muted),
                        )
                        .clicked()
                        {
                            if is_expanded {
                                cur_h = default_h;
                                user_resized = false;
                            } else {
                                cur_h = natural_h;
                                user_resized = true;
                            }
                        }
                    });
                });
                ui.add_space(2.0);
            }

            let mut scroll = egui::ScrollArea::both()
                .id_salt(("diff_scroll", id_key))
                .max_height(cur_h);
            if user_resized {
                scroll = scroll.min_scrolled_height(cur_h);
            }
            scroll.show(ui, |ui| {
                if user_resized {
                    ui.set_min_height((cur_h - 6.0).max(40.0));
                }
                for line in lines {
                    let color = if line.starts_with('+') && !line.starts_with("+++") {
                        p.green
                    } else if line.starts_with('-') && !line.starts_with("---") {
                        p.red
                    } else if line.starts_with("@@") {
                        p.purple
                    } else {
                        p.muted
                    };
                    ui.label(
                        egui::RichText::new(line)
                            .monospace()
                            .size(11.5)
                            .color(color),
                    );
                }
            });

            if natural_h > default_h + 8.0 || line_count >= 3 || user_resized {
                render_vertical_resize_handle(
                    ui,
                    p,
                    &mut cur_h,
                    &mut user_resized,
                    default_h,
                    natural_h,
                    80.0,
                    960.0,
                    ("diff_handle", id_key),
                );
            }
        });
    ui.data_mut(|d| d.insert_temp(size_id, (cur_h, user_resized)));
}


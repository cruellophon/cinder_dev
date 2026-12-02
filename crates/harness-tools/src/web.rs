use crate::{arg_str, ToolExecutionResult};
use harness_net::{NetworkGate, PrivacyMode};
use regex::{Regex, RegexBuilder};
use reqwest::Method;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn html_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"<[^>]+>").expect("valid tag regex"))
}

fn ddg_link_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        RegexBuilder::new(
            r#"<a[^>]*class="[^"]*result__a[^"]*"[^>]*href="([^"]+)"[^>]*>(.*?)</a>"#,
        )
        .case_insensitive(true)
        .dot_matches_new_line(true)
        .build()
        .expect("valid ddg link regex")
    })
}

fn ddg_snippet_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        RegexBuilder::new(
            r#"<(?:a|div)[^>]*class="[^"]*result__snippet[^"]*"[^>]*>(.*?)</(?:a|div)>"#,
        )
        .case_insensitive(true)
        .dot_matches_new_line(true)
        .build()
        .expect("valid ddg snippet regex")
    })
}

fn html_title_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        RegexBuilder::new(r"(?is)<title[^>]*>(.*?)</title>")
            .build()
            .expect("valid title regex")
    })
}

fn html_strip_blocks_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        RegexBuilder::new(
            r"(?is)<(script|style|noscript|svg)[^>]*>.*?</(script|style|noscript|svg)>",
        )
        .build()
        .expect("valid strip blocks regex")
    })
}

fn html_line_break_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        RegexBuilder::new(
            r"(?is)</?(?:p|div|section|article|header|footer|aside|main|li|tr|h[1-6]|blockquote|pre)[^>]*>|<br\s*/?>|<hr\s*/?>",
        )
        .build()
        .expect("valid block tag regex")
    })
}

fn decode_basic_html_entities(s: &str) -> String {
    let no_tags = html_tag_re().replace_all(s, "");
    let replaced = no_tags
        .replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn unwrap_ddg_href(raw_href: &str) -> Option<String> {
    let clean = raw_href.replace("&amp;", "&").trim().to_string();
    let full = if clean.starts_with("//") {
        format!("https:{clean}")
    } else if clean.starts_with('/') {
        format!("https://duckduckgo.com{clean}")
    } else {
        clean
    };
    let parsed = url::Url::parse(&full).ok()?;
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    if host.contains("duckduckgo.com") {
        for (k, v) in parsed.query_pairs() {
            if k == "uddg" && (v.starts_with("http://") || v.starts_with("https://")) {
                return Some(v.into_owned());
            }
        }
        return None;
    }
    if matches!(parsed.scheme(), "http" | "https") {
        Some(full)
    } else {
        None
    }
}

pub(crate) fn parse_ddg_html_results(html: &str) -> Vec<(String, String, String)> {
    let snippets: Vec<String> = ddg_snippet_re()
        .captures_iter(html)
        .map(|c| decode_basic_html_entities(&c[1]))
        .collect();

    let mut results = Vec::new();
    for (idx, cap) in ddg_link_re().captures_iter(html).enumerate() {
        let Some(url) = unwrap_ddg_href(&cap[1]) else {
            continue;
        };
        let title = decode_basic_html_entities(&cap[2]);
        if title.is_empty() {
            continue;
        }
        let snippet = snippets.get(idx).cloned().unwrap_or_default();
        results.push((title, url, snippet));
        if results.len() >= 6 {
            break;
        }
    }
    results
}

async fn search_wikipedia_api(
    gate: &NetworkGate,
    query: &str,
) -> anyhow::Result<Vec<(String, String, String)>> {
    let filtered_words: Vec<&str> = query
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("wikipedia"))
        .collect();
    let effective_q = if filtered_words.is_empty() {
        query.trim().to_string()
    } else {
        filtered_words.join(" ")
    };
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("action", "query")
        .append_pair("list", "search")
        .append_pair("srsearch", &effective_q)
        .append_pair("utf8", "1")
        .append_pair("format", "json")
        .append_pair("srlimit", "6")
        .finish();
    let api_url = format!("https://en.wikipedia.org/w/api.php?{encoded}");
    let resp = gate
        .request(Method::GET, &api_url, "web_search_wikipedia")?
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let val: Value = resp.json().await.unwrap_or(Value::Null);
    let mut out = Vec::new();
    if let Some(arr) = val["query"]["search"].as_array() {
        for item in arr.iter().take(6) {
            let title = item["title"].as_str().unwrap_or("").trim();
            if title.is_empty() {
                continue;
            }
            let snippet = decode_basic_html_entities(item["snippet"].as_str().unwrap_or(""));
            if let Ok(mut wiki_url) = url::Url::parse("https://en.wikipedia.org") {
                if let Ok(mut segs) = wiki_url.path_segments_mut() {
                    segs.push("wiki").push(&title.replace(' ', "_"));
                }
                out.push((
                    format!("{title} - Wikipedia"),
                    wiki_url.to_string(),
                    snippet,
                ));
            }
        }
    }
    Ok(out)
}

async fn search_duckduckgo_html(
    gate: &NetworkGate,
    query: &str,
) -> anyhow::Result<Vec<(String, String, String)>> {
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("q", query)
        .finish();
    let url = format!("https://html.duckduckgo.com/html/?{encoded}");
    let resp = gate
        .request(Method::GET, &url, "web_search_ddg_html")?
        .header("Accept", "text/html")
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let html = resp.text().await.unwrap_or_default();
    Ok(parse_ddg_html_results(&html))
}

async fn search_duckduckgo_instant(
    gate: &NetworkGate,
    query: &str,
) -> anyhow::Result<Vec<(String, String, String)>> {
    let encoded: String = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("q", query)
        .append_pair("format", "json")
        .append_pair("no_html", "1")
        .finish();
    let url = format!("https://api.duckduckgo.com/?{encoded}");
    let resp = gate
        .request(Method::GET, &url, "web_search_ddg")?
        .send()
        .await?;
    if !resp.status().is_success() {
        return Ok(Vec::new());
    }
    let text = resp.text().await.unwrap_or_default();
    let Ok(val) = serde_json::from_str::<Value>(&text) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    let abstract_txt = val["AbstractText"].as_str().unwrap_or("");
    let abstract_url = val["AbstractURL"].as_str().unwrap_or("");
    if !abstract_txt.is_empty() && !abstract_url.is_empty() {
        let heading = val["Heading"].as_str().unwrap_or("Instant Answer");
        out.push((
            heading.to_string(),
            abstract_url.to_string(),
            abstract_txt.to_string(),
        ));
    }
    if let Some(topics) = val["RelatedTopics"].as_array() {
        for t in topics.iter().take(6) {
            if let (Some(txt), Some(u)) = (t["Text"].as_str(), t["FirstURL"].as_str()) {
                let short_t: String = txt.chars().take(72).collect();
                out.push((short_t, u.to_string(), txt.to_string()));
            }
        }
    }
    Ok(out)
}

fn format_web_search_hits(provider: &str, hits: &[(String, String, String)]) -> String {
    let formatted: Vec<String> = hits
        .iter()
        .map(|(title, url, snippet)| {
            if snippet.trim().is_empty() {
                format!("- **[{title}]({url})**")
            } else {
                format!("- **[{title}]({url})**\n  {snippet}")
            }
        })
        .collect();
    format!(
        "[Live Web Search via {provider} · {} verified result(s)]\n{}\n\n(Cite ONLY these verified URLs; do not invent links.)",
        hits.len(),
        formatted.join("\n\n")
    )
}

pub fn is_non_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(ipv4) => {
            let octets = ipv4.octets();
            let is_this_network = octets[0] == 0; // 0.0.0.0/8
            let is_cgnat = octets[0] == 100 && (octets[1] & 0xC0) == 64; // 100.64.0.0/10
            let is_benchmark = octets[0] == 198 && (octets[1] & 0xFE) == 18; // 198.18.0.0/15
            ipv4.is_loopback()
                || ipv4.is_private()
                || ipv4.is_link_local()
                || ipv4.is_unspecified()
                || ipv4.is_multicast()
                || ipv4.is_broadcast()
                || is_this_network
                || is_cgnat
                || is_benchmark
        }
        std::net::IpAddr::V6(ipv6) => {
            let segs = ipv6.segments();
            let is_unique_local = (segs[0] & 0xfe00) == 0xfc00;
            let is_link_local = (segs[0] & 0xffc0) == 0xfe80;
            let is_site_local = (segs[0] & 0xffc0) == 0xfec0;
            let is_nat64 = segs[0] == 0x0064 && segs[1] == 0xff9b;
            let is_6to4 = segs[0] == 0x2002;
            let is_doc = segs[0] == 0x2001 && segs[1] == 0x0db8;
            let mapped_blocked = ipv6
                .to_ipv4_mapped()
                .is_some_and(|v4| is_non_public_ip(std::net::IpAddr::V4(v4)));
            #[allow(deprecated)]
            let compat_blocked = ipv6
                .to_ipv4()
                .is_some_and(|v4| is_non_public_ip(std::net::IpAddr::V4(v4)));
            ipv6.is_loopback()
                || ipv6.is_unspecified()
                || ipv6.is_multicast()
                || is_unique_local
                || is_link_local
                || is_site_local
                || is_nat64
                || is_6to4
                || is_doc
                || mapped_blocked
                || compat_blocked
        }
    }
}

pub(crate) fn validate_public_fetch_url(raw_url: &str) -> anyhow::Result<url::Url> {
    let cleaned = raw_url
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '<' || c == '>');
    let parsed = url::Url::parse(cleaned)
        .map_err(|e| anyhow::anyhow!("Invalid URL '{raw_url}': {e}"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        anyhow::bail!(
            "Unsupported URL scheme '{}' (only http:// and https:// are allowed).",
            parsed.scheme()
        );
    }

    match parsed.host() {
        None => anyhow::bail!("URL has no host: '{raw_url}'"),
        Some(url::Host::Ipv4(ipv4)) => {
            if is_non_public_ip(std::net::IpAddr::V4(ipv4)) {
                anyhow::bail!(
                    "Private, loopback, CGNAT, or link-local IPv4 targets are blocked: '{raw_url}'"
                );
            }
        }
        Some(url::Host::Ipv6(ipv6)) => {
            if is_non_public_ip(std::net::IpAddr::V6(ipv6)) {
                anyhow::bail!(
                    "Private, loopback, or link-local IPv6 targets are blocked: '{raw_url}'"
                );
            }
        }
        Some(url::Host::Domain(domain)) => {
            let d = domain.trim().trim_end_matches('.').to_ascii_lowercase();
            if d == "localhost"
                || d.ends_with(".localhost")
                || d.ends_with(".local")
                || d.ends_with(".internal")
            {
                anyhow::bail!("Local or internal domain targets are blocked: '{raw_url}'");
            }
        }
    }

    Ok(parsed)
}

type PinnedHostAddrs = Option<(String, Vec<std::net::SocketAddr>)>;

async fn validate_and_resolve_public_url(
    raw_url: &str,
) -> anyhow::Result<(url::Url, PinnedHostAddrs)> {
    let parsed = validate_public_fetch_url(raw_url)?;
    let pinned = if let Some(url::Host::Domain(domain)) = parsed.host() {
        let port = parsed.port_or_known_default().unwrap_or(80);
        let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((domain, port))
            .await
            .map_err(|e| anyhow::anyhow!("DNS resolution failed for '{domain}': {e}"))?
            .collect();
        if addrs.is_empty() {
            anyhow::bail!("DNS returned no addresses for '{domain}'.");
        }
        for addr in &addrs {
            if is_non_public_ip(addr.ip()) {
                anyhow::bail!(
                    "SSRF Guard blocked '{domain}': resolved to non-public IP '{}'",
                    addr.ip()
                );
            }
        }
        Some((domain.to_string(), addrs))
    } else {
        None
    };
    Ok((parsed, pinned))
}

pub(crate) fn github_api_fast_path(url: &url::Url) -> Option<(&'static str, String)> {
    let host = url.host_str()?.trim_end_matches('.').to_ascii_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return None;
    }
    let segs: Vec<&str> = url
        .path_segments()?
        .filter(|s| !s.trim().is_empty())
        .collect();
    match segs.as_slice() {
        [owner, repo, "releases", "tag", tag] => Some((
            "github_release",
            format!("https://api.github.com/repos/{owner}/{repo}/releases/tags/{tag}"),
        )),
        [owner, repo, "releases"] | [owner, repo, "releases", "latest"] => Some((
            "github_releases_list",
            format!("https://api.github.com/repos/{owner}/{repo}/releases?per_page=5"),
        )),
        [owner, repo] => Some((
            "github_readme",
            format!("https://api.github.com/repos/{owner}/{repo}/readme"),
        )),
        _ => None,
    }
}

fn decode_entities_preserving_lines(raw: &str) -> String {
    raw.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#039;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
}

pub(crate) fn html_to_readable_text(html: &str) -> (Option<String>, String) {
    let title = html_title_re()
        .captures(html)
        .map(|c| decode_basic_html_entities(&c[1]))
        .filter(|s| !s.is_empty());

    let no_blocks = html_strip_blocks_re().replace_all(html, " ");
    let with_breaks = html_line_break_re().replace_all(&no_blocks, "\n");
    let no_tags = html_tag_re().replace_all(&with_breaks, " ");
    let decoded = decode_entities_preserving_lines(&no_tags);

    let mut clean_lines: Vec<String> = Vec::new();
    let mut prev_empty = false;
    for line in decoded.lines() {
        let collapsed = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if collapsed.is_empty() {
            if !prev_empty && !clean_lines.is_empty() {
                clean_lines.push(String::new());
            }
            prev_empty = true;
        } else {
            clean_lines.push(collapsed);
            prev_empty = false;
        }
    }
    while clean_lines.last().is_some_and(|l| l.is_empty()) {
        clean_lines.pop();
    }

    (title, clean_lines.join("\n"))
}

fn truncate_chars_boundary(s: &str, max_chars: usize) -> String {
    let total_chars = s.chars().count();
    if total_chars <= max_chars {
        return s.to_string();
    }
    let byte_end = s
        .char_indices()
        .nth(max_chars)
        .map(|(i, _)| i)
        .unwrap_or(s.len());
    format!("{}\n\n... [content truncated]", &s[..byte_end])
}

async fn read_response_bytes_capped(
    resp: reqwest::Response,
    max_bytes: usize,
) -> anyhow::Result<Vec<u8>> {
    use futures_util::StreamExt;
    let mut stream = resp.bytes_stream();
    let mut buf = Vec::new();
    while let Some(chunk_res) = stream.next().await {
        let bytes = chunk_res?;
        let remaining = max_bytes.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        if bytes.len() <= remaining {
            buf.extend_from_slice(&bytes);
        } else {
            buf.extend_from_slice(&bytes[..remaining]);
            break;
        }
    }
    Ok(buf)
}

fn format_github_release_json(rel: &Value) -> String {
    let name = rel["name"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| rel["tag_name"].as_str())
        .unwrap_or("Release");
    let tag = rel["tag_name"].as_str().unwrap_or("");
    let html_url = rel["html_url"].as_str().unwrap_or("");
    let published = rel["published_at"].as_str().unwrap_or("");
    let body = rel["body"].as_str().unwrap_or("").trim();

    let mut out = if tag.is_empty() || name == tag {
        format!("# {name}\n")
    } else {
        format!("# {name} ({tag})\n")
    };
    if !html_url.is_empty() {
        out.push_str(&format!("URL: {html_url}\n"));
    }
    if !published.is_empty() {
        out.push_str(&format!("Published: {published}\n"));
    }
    if !body.is_empty() {
        out.push('\n');
        out.push_str(body);
        out.push('\n');
    }
    if let Some(assets) = rel["assets"].as_array() {
        if !assets.is_empty() {
            out.push_str("\nAssets:\n");
            for a in assets {
                let aname = a["name"].as_str().unwrap_or("asset");
                let size = a["size"].as_u64().unwrap_or(0);
                out.push_str(&format!("- {aname} ({size} bytes)\n"));
            }
        }
    }
    out
}

async fn try_fetch_github_api(
    gate: &NetworkGate,
    kind: &str,
    api_url: &str,
    source_url: &str,
) -> Option<String> {
    let accept = if kind == "github_readme" {
        "application/vnd.github.raw+json"
    } else {
        "application/vnd.github+json"
    };
    let req = gate
        .request(Method::GET, api_url, "fetch_url_github_api")
        .ok()?
        .header("User-Agent", "cinder-ide")
        .header("Accept", accept);
    let resp = tokio::time::timeout(std::time::Duration::from_secs(15), req.send())
        .await
        .ok()?
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = read_response_bytes_capped(resp, 512 * 1024).await.ok()?;
    let raw_text = String::from_utf8_lossy(&bytes).to_string();

    if kind == "github_readme" {
        return Some(format!(
            "[Fetched GitHub README via API · {source_url}]\n\n{}",
            truncate_chars_boundary(&raw_text, 12_000)
        ));
    }

    let val: Value = serde_json::from_str(&raw_text).ok()?;
    let formatted = if kind == "github_release" {
        format_github_release_json(&val)
    } else {
        let arr = val.as_array()?;
        if arr.is_empty() {
            "No published releases found.".to_string()
        } else {
            arr.iter()
                .take(5)
                .map(format_github_release_json)
                .collect::<Vec<_>>()
                .join("\n---\n\n")
        }
    };

    Some(format!(
        "[Fetched GitHub Releases via API · {source_url}]\n\n{}",
        truncate_chars_boundary(&formatted, 12_000)
    ))
}

fn extract_direct_url_from_query(query: &str) -> Option<String> {
    let trimmed = query
        .trim()
        .trim_matches(|c| c == '"' || c == '\'' || c == '`' || c == '<' || c == '>');
    if !trimmed.contains(char::is_whitespace)
        && (trimmed.starts_with("http://") || trimmed.starts_with("https://"))
        && validate_public_fetch_url(trimmed).is_ok()
    {
        return Some(trimmed.to_string());
    }

    let tokens: Vec<&str> = query.split_whitespace().collect();
    if tokens.is_empty() || tokens.len() > 5 {
        return None;
    }
    let mut url_found: Option<String> = None;
    for tok in tokens {
        let clean_tok = tok.trim_matches(|c| {
            c == '"' || c == '\'' || c == '`' || c == '<' || c == '>' || c == ',' || c == '.'
        });
        if (clean_tok.starts_with("http://") || clean_tok.starts_with("https://"))
            && validate_public_fetch_url(clean_tok).is_ok()
        {
            if url_found.is_some() {
                return None;
            }
            url_found = Some(clean_tok.to_string());
        } else {
            let lower = clean_tok.to_ascii_lowercase();
            if !matches!(
                lower.as_str(),
                "go" | "to" | "open" | "read" | "fetch" | "check" | "visit" | "from" | "see"
            ) {
                return None;
            }
        }
    }
    url_found
}

pub(crate) async fn run_fetch_url(
    gate: &NetworkGate,
    args: &Value,
) -> anyhow::Result<ToolExecutionResult> {
    if gate.mode() == PrivacyMode::StrictLocal {
        anyhow::bail!(
            "fetch_url is disabled in Strict Local Mode. Inform the user that they can enable Hybrid Mode in the bottom-left System & Forge Telemetry popover if they want web access; models cannot switch privacy mode."
        );
    }

    let raw_url = arg_str(args, &["url", "query", "href"])
        .ok_or_else(|| anyhow::anyhow!("Missing 'url' argument"))?;
    let (mut parsed, mut pinned) = validate_and_resolve_public_url(raw_url).await?;
    let target_url = parsed.to_string();

    if let Some((kind, api_url)) = github_api_fast_path(&parsed) {
        if let Some(formatted) = try_fetch_github_api(gate, kind, &api_url, &target_url).await {
            return Ok(ToolExecutionResult {
                output: formatted,
                diff: None,
                file_path: None,
                is_error: false,
            });
        }
    }

    let mut hops = 0usize;
    let resp = loop {
        let cur_url = parsed.to_string();
        let pin_ref = pinned.as_ref().map(|(d, a)| (d.as_str(), a.as_slice()));
        let req = gate
            .request_no_redirect_pinned(Method::GET, &cur_url, "fetch_url", pin_ref)?
            .header("User-Agent", "cinder-ide")
            .header(
                "Accept",
                "text/html,text/plain,text/markdown,application/json;q=0.9",
            );
        let r = tokio::time::timeout(std::time::Duration::from_secs(15), req.send())
            .await
            .map_err(|_| anyhow::anyhow!("Fetching '{cur_url}' timed out after 15s"))??;
        if r.status().is_redirection() {
            if hops >= 5 {
                anyhow::bail!("Fetching '{target_url}' exceeded maximum 5 redirects.");
            }
            let loc = r
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| anyhow::anyhow!("Redirect response missing Location header"))?;
            let next_url = parsed
                .join(loc.trim())
                .map_err(|e| anyhow::anyhow!("Invalid redirect target '{loc}': {e}"))?;
            (parsed, pinned) = validate_and_resolve_public_url(next_url.as_str()).await?;
            hops += 1;
            continue;
        }
        break r;
    };
    let status = resp.status();
    if !status.is_success() {
        anyhow::bail!("Fetching '{}' returned HTTP {status}", parsed.as_str());
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let bytes = read_response_bytes_capped(resp, 512 * 1024).await?;
    let raw_text = String::from_utf8_lossy(&bytes).to_string();

    let (title_opt, body) = if content_type.contains("html")
        || raw_text.trim_start().starts_with('<')
    {
        html_to_readable_text(&raw_text)
    } else {
        (None, raw_text)
    };

    let body_trimmed = truncate_chars_boundary(body.trim(), 12_000);
    let mut out = format!("[Fetched URL: {target_url}]\n");
    if let Some(title) = title_opt {
        out.push_str(&format!("Title: {title}\n"));
    }
    out.push('\n');
    out.push_str(&body_trimmed);

    Ok(ToolExecutionResult {
        output: out,
        diff: None,
        file_path: None,
        is_error: false,
    })
}

pub(crate) async fn run_web_search(
    gate: &NetworkGate,
    brave_key: &str,
    args: &Value,
) -> anyhow::Result<ToolExecutionResult> {
    if gate.mode() == PrivacyMode::StrictLocal {
        anyhow::bail!(
            "web_search is disabled in Strict Local Mode. Inform the user that they can enable Hybrid Mode in the bottom-left System & Forge Telemetry popover if they want web search; models cannot switch privacy mode."
        );
    }
    let query = args["query"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("Missing 'query'"))?;

    if let Some(direct_url) = extract_direct_url_from_query(query) {
        return run_fetch_url(gate, &json!({ "url": direct_url })).await;
    }

    if !brave_key.trim().is_empty() {
        let encoded: String = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("q", query)
            .append_pair("count", "6")
            .finish();
        let url = format!("https://api.search.brave.com/res/v1/web/search?{encoded}");
        let resp = gate
            .request(Method::GET, &url, "web_search_brave")?
            .header("X-Subscription-Token", brave_key.trim())
            .header("Accept", "application/json")
            .send()
            .await?;
        if !resp.status().is_success() {
            anyhow::bail!("Brave search HTTP {}", resp.status());
        }
        let val: Value = resp.json().await?;
        let mut hits = Vec::new();
        if let Some(arr) = val["web"]["results"].as_array() {
            for r in arr.iter().take(6) {
                let title = r["title"].as_str().unwrap_or("Result").trim();
                let u = r["url"].as_str().unwrap_or("").trim();
                let desc = r["description"].as_str().unwrap_or("").trim();
                if !u.is_empty() {
                    hits.push((title.to_string(), u.to_string(), desc.to_string()));
                }
            }
        }
        if !hits.is_empty() {
            return Ok(ToolExecutionResult {
                output: format_web_search_hits("Brave Search", &hits),
                diff: None,
                file_path: None,
                is_error: false,
            });
        }
    }

    let prefer_wiki = query.to_ascii_lowercase().contains("wikipedia");
    if prefer_wiki {
        if let Ok(hits) = search_wikipedia_api(gate, query).await {
            if !hits.is_empty() {
                return Ok(ToolExecutionResult {
                    output: format_web_search_hits("Wikipedia API", &hits),
                    diff: None,
                    file_path: None,
                    is_error: false,
                });
            }
        }
        if let Ok(hits) = search_duckduckgo_html(gate, query).await {
            if !hits.is_empty() {
                return Ok(ToolExecutionResult {
                    output: format_web_search_hits("DuckDuckGo", &hits),
                    diff: None,
                    file_path: None,
                    is_error: false,
                });
            }
        }
    } else {
        if let Ok(hits) = search_duckduckgo_html(gate, query).await {
            if !hits.is_empty() {
                return Ok(ToolExecutionResult {
                    output: format_web_search_hits("DuckDuckGo", &hits),
                    diff: None,
                    file_path: None,
                    is_error: false,
                });
            }
        }
        if let Ok(hits) = search_wikipedia_api(gate, query).await {
            if !hits.is_empty() {
                return Ok(ToolExecutionResult {
                    output: format_web_search_hits("Wikipedia API", &hits),
                    diff: None,
                    file_path: None,
                    is_error: false,
                });
            }
        }
    }

    if let Ok(hits) = search_duckduckgo_instant(gate, query).await {
        if !hits.is_empty() {
            return Ok(ToolExecutionResult {
                output: format_web_search_hits("DuckDuckGo Instant", &hits),
                diff: None,
                file_path: None,
                is_error: false,
            });
        }
    }

    anyhow::bail!(
        "Live web search returned no results for '{query}'. Tell the user honestly that web search returned no results — NEVER fabricate URLs or claim a web search succeeded."
    )
}

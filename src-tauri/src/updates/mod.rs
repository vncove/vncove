//! Public release update checks (itch, GitHub Releases, HTML metadata).
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::time::Duration;

use crate::net;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    pub game_id: String,
    pub source: String,
    pub current_version: Option<String>,
    pub remote_version: Option<String>,
    pub remote_url: Option<String>,
    pub has_update: bool,
    pub message: String,
    /// The reader chose to skip this version. Newer versions are reported normally.
    #[serde(default)]
    pub skipped: bool,
}

fn friendly_request_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "The update check timed out. Check your internet connection and try again.".into()
    } else {
        "Couldn’t reach this update source. Check your internet connection and try again, or verify the saved URL.".into()
    }
}

fn http_client() -> Result<reqwest::Client, String> {
    // Browser-like UA — itch Cloudflare is aggressive with short bot tokens.
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(net::redirect_policy())
        .user_agent(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/122.0.0.0 Safari/537.36 VNCove/0.1",
        )
        .build()
        .map_err(|e| e.to_string())
}

pub(crate) fn versions_equal(a: &str, b: &str) -> bool {
    normalize_ver(a) == normalize_ver(b)
}

fn normalize_ver(s: &str) -> String {
    s.trim()
        .trim_start_matches('v')
        .trim_start_matches('V')
        .to_ascii_lowercase()
}

/// Parse leading `major.minor.patch…` numeric segments (stops at first non-number token).
fn parse_version_parts(s: &str) -> Option<Vec<u64>> {
    let s = normalize_ver(s);
    if s.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    let mut num = String::new();
    for c in s.chars() {
        if c.is_ascii_digit() {
            num.push(c);
        } else if c == '.' {
            if num.is_empty() {
                return None;
            }
            parts.push(num.parse().ok()?);
            num.clear();
        } else if c == '-' || c == '_' || c.is_ascii_alphabetic() {
            break;
        } else {
            return None;
        }
    }
    if !num.is_empty() {
        parts.push(num.parse().ok()?);
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts)
    }
}

fn compare_version_parts(a: &[u64], b: &[u64]) -> Ordering {
    let len = a.len().max(b.len());
    for i in 0..len {
        let av = a.get(i).copied().unwrap_or(0);
        let bv = b.get(i).copied().unwrap_or(0);
        match av.cmp(&bv) {
            Ordering::Equal => {}
            o => return o,
        }
    }
    Ordering::Equal
}

/// True when remote is strictly newer than current.
pub(crate) fn remote_is_newer(remote: &str, current: &str) -> bool {
    if versions_equal(remote, current) {
        return false;
    }
    match (parse_version_parts(remote), parse_version_parts(current)) {
        (Some(r), Some(c)) => compare_version_parts(&r, &c) == Ordering::Greater,
        // Without parseable both sides, inequality alone is not trustworthy.
        _ => false,
    }
}

/// Remote label is plausible as a release version for this install.
/// Rejects itch/HTML noise like `813.02` when the game is on `0.17.91`.
pub fn is_plausible_remote_version(remote: &str, current: Option<&str>) -> bool {
    let remote = remote.trim();
    if remote.is_empty() || normalize_scraped_version(remote).is_none() {
        return false;
    }
    let Some(rp) = parse_version_parts(remote) else {
        return false;
    };
    // Standalone noise: huge majors from CSS/download counters (e.g. 813.02)
    if rp.first().copied().unwrap_or(0) >= 100 {
        return false;
    }
    // Reject SVG/coordinate noise: segments >= 200 (like 5.744.266 from itch logo)
    if rp.iter().any(|&seg| seg >= 200) {
        return false;
    }
    if remote == "5.744.266" || remote.contains(".744.266") {
        return false;
    }

    let Some(cur) = current.map(str::trim).filter(|s| !s.is_empty()) else {
        // Without an installed version, allow modest multi-segment labels only.
        return rp.len() >= 2 && rp[0] <= 20;
    };
    let Some(cp) = parse_version_parts(cur) else {
        return rp.len() >= 2 && rp[0] <= 20;
    };
    let r0 = rp.first().copied().unwrap_or(0);
    let c0 = cp.first().copied().unwrap_or(0);

    // Same major, or bump by at most 1 (0.17 → 1.0) is normal for VNs.
    if r0 == c0 {
        return true;
    }
    if r0 == c0.saturating_add(1) {
        return true;
    }
    // Allow 0.x ↔ 0.y freely when both majors are 0.
    if r0 == 0 && c0 == 0 {
        return true;
    }
    false
}

fn finish(
    game_id: &str,
    source: &str,
    url: &str,
    current_version: Option<&str>,
    remote: Option<String>,
    empty_msg: &str,
    ok_msg: &str,
) -> UpdateCheckResult {
    let current = current_version
        .map(|s| s.trim().to_string())
        .filter(|s| parse_version_parts(s).is_some());
    // Drop scraped labels that can't be a real peer of the installed build.
    let remote = remote.filter(|r| {
        if source == "github" {
            // Release tags come directly from the API, independent of HTML noise limits.
            parse_version_parts(r).is_some()
        } else {
            is_plausible_remote_version(r, current.as_deref())
        }
    });
    let has_update = match (&remote, &current) {
        (Some(r), Some(c)) => remote_is_newer(r, c),
        _ => false,
    };
    let message = if has_update {
        match &remote {
            Some(r) => format!("Update available: {r}"),
            None => empty_msg.into(),
        }
    } else if let (Some(r), Some(c)) = (&remote, &current) {
        if versions_equal(r, c) || !remote_is_newer(r, c) {
            format!("You’re on {c} (page shows {r}).")
        } else {
            ok_msg.into()
        }
    } else if let Some(r) = &remote {
        format!("Remote page lists {r} (installed version unknown).")
    } else {
        empty_msg.into()
    };
    UpdateCheckResult {
        game_id: game_id.to_string(),
        source: source.into(),
        current_version: current,
        remote_version: remote,
        remote_url: Some(url.to_string()),
        has_update,
        message,
        skipped: false,
    }
}

/// Fetch a public itch.io project page and try to read a version/label hint.
pub async fn check_itch_url(
    game_id: &str,
    itch_url: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let url = itch_url.trim();
    if url.is_empty() {
        return Err("No itch.io URL set".into());
    }
    let page = net::itch_url(url)?;

    let client = http_client()?;
    let resp = client
        .get(page)
        .send()
        .await
        .map_err(|e| friendly_request_error(&e))?;
    if !resp.status().is_success() {
        return Err(format!("itch returned HTTP {}", resp.status()));
    }
    let body = net::read_page(resp).await?;
    let remote = extract_version_hint(&body, current_version);
    Ok(finish(
        game_id,
        "itch.io",
        url,
        current_version,
        remote,
        "Checked itch page; no clear version label found.",
        "You appear to be on the latest tracked version.",
    ))
}

/// Optional butler/Wharf channel check: `target` like `user/game`, `channel` e.g. `win-x64`.
pub async fn check_itch_wharf(
    game_id: &str,
    page_url: &str,
    target: Option<&str>,
    channel: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let channel = channel.trim();
    if channel.is_empty() {
        return Err("itch Wharf check requires a channel name".into());
    }
    let target = target
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .or_else(|| parse_itch_target(page_url));
    let target = target.ok_or_else(|| {
        "Could not derive itch target (user/game). Set extra channel target or a creator.itch.io URL."
            .to_string()
    })?;

    let api = format!(
        "https://api.itch.io/wharf/latest?target={}&channel_name={}",
        urlencoding_encode(&target),
        urlencoding_encode(channel)
    );
    let client = http_client()?;
    let resp = client
        .get(&api)
        .send()
        .await
        .map_err(|e| friendly_request_error(&e))?;
    if !resp.status().is_success() {
        return Err(format!("wharf returned HTTP {}", resp.status()));
    }
    let body: serde_json::Value = net::read_json(resp).await?;
    if let Some(errs) = body.get("errors").and_then(|e| e.as_array()) {
        if !errs.is_empty() {
            return Err(format!(
                "wharf: {}",
                errs.iter()
                    .filter_map(|v| v.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
    }
    let remote = body
        .get("latest")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let url = page_url.trim();
    let remote_url = if url.is_empty() {
        format!("https://itch.io/{}", target)
    } else {
        url.to_string()
    };
    Ok(finish(
        game_id,
        "itch.io",
        &remote_url,
        current_version,
        remote,
        "Wharf channel has no user-version set.",
        "Wharf reports you are on the latest user-version.",
    ))
}

/// Parse `https://user.itch.io/game` into `user/game`.
pub fn parse_itch_target(url: &str) -> Option<String> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let (host, path) = rest.split_once('/')?;
    if !host.ends_with(".itch.io") {
        return None;
    }
    let user = host.trim_end_matches(".itch.io");
    if user.is_empty() || user == "www" {
        return None;
    }
    let slug = path
        .split('/')
        .find(|s| !s.is_empty())?
        .split('?')
        .next()?
        .trim();
    if slug.is_empty() {
        return None;
    }
    Some(format!("{user}/{slug}"))
}

fn urlencoding_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b'/' => out.push('/'),
            _ => {
                out.push('%');
                out.push_str(&format!("{b:02X}"));
            }
        }
    }
    out
}

/// GitHub Releases latest tag for `https://github.com/owner/repo`.
pub async fn check_github_releases(
    game_id: &str,
    page_url: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let (owner, repo) = parse_github_repo(page_url)
        .ok_or_else(|| "URL is not a github.com owner/repo link".to_string())?;
    let api = format!("https://api.github.com/repos/{owner}/{repo}/releases/latest");
    let client = http_client()?;
    let resp = client
        .get(&api)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| friendly_request_error(&e))?;
    if resp.status().as_u16() == 404 {
        return Err("No GitHub releases found for this repository".into());
    }
    if !resp.status().is_success() {
        return Err(format!("GitHub returned HTTP {}", resp.status()));
    }
    let body: serde_json::Value = net::read_json(resp).await?;
    let remote = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let html_url = body
        .get("html_url")
        .and_then(|v| v.as_str())
        .unwrap_or(page_url);
    Ok(finish(
        game_id,
        "github",
        html_url,
        current_version,
        remote,
        "Could not read a release tag from GitHub.",
        "You appear to be on the latest GitHub release.",
    ))
}

pub fn parse_github_repo(url: &str) -> Option<(String, String)> {
    let url = url.trim();
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let rest = rest.strip_prefix("github.com/")?;
    let mut parts = rest.split('/').filter(|s| !s.is_empty());
    let owner = parts.next()?.to_string();
    let repo = parts
        .next()?
        .trim_end_matches(".git")
        .split('?')
        .next()?
        .to_string();
    // Both go into the API path, so allow only what GitHub allows in names.
    let valid = |s: &str| {
        !s.is_empty()
            && !s.chars().all(|c| c == '.')
            && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if !valid(&owner) || !valid(&repo) {
        return None;
    }
    Some((owner, repo))
}

/// Remove <script>, <style>, and <svg> blocks and HTML tags to prevent scraping internal asset/SVG noise.
fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    let bytes = html.as_bytes();
    let len = bytes.len();
    let lower = html.to_ascii_lowercase();

    while i < len {
        if bytes[i] == b'<' {
            let rest = &html[i..];
            let rest_lower = &lower[i..];
            // Check for skip blocks: <script, <style, <svg
            let skip_tag = if rest_lower.starts_with("<script") {
                Some("</script")
            } else if rest_lower.starts_with("<style") {
                Some("</style")
            } else if rest_lower.starts_with("<svg") {
                Some("</svg")
            } else {
                None
            };

            if let Some(close_tag) = skip_tag {
                // Find closing tag case-insensitively
                if let Some(rel_close) = rest_lower.find(close_tag) {
                    let after_close = i + rel_close + close_tag.len();
                    if let Some(tag_end) = html[after_close..].find('>') {
                        i = after_close + tag_end + 1;
                        out.push(' ');
                        continue;
                    }
                }
                // Never closed, so the rest of the page is inside it.
                break;
            }

            // Normal HTML tag: skip until '>'
            if let Some(end) = rest.find('>') {
                i += end + 1;
                out.push(' ');
                continue;
            }
            // No more tags, so searching on from every `<` is pointless.
            out.push_str(rest);
            break;
        }

        let ch = html[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

/// Heuristics for project HTML: structured fields, then download filenames / body.
fn extract_version_hint(html: &str, current_version: Option<&str>) -> Option<String> {
    let accept = |v: &str| -> Option<String> {
        let clean = normalize_scraped_version(v)?;
        if is_plausible_remote_version(&clean, current_version) {
            Some(clean)
        } else {
            None
        }
    };

    // Prefer explicit structured fields first (highest confidence).
    for marker in [
        "itemprop=\"version\"",
        "itemprop='version'",
        "game_version",
        "data-version",
        "\"version\":",
    ] {
        if let Some(idx) = html.find(marker) {
            let tail = &html[idx..];
            let slice = &tail[..tail.char_indices().nth(240).map_or(tail.len(), |(i, _)| i)];
            if marker == "data-version" {
                if let Some(clean) = scrape_quoted_after(slice, "data-version=").and_then(|v| accept(&v)) {
                    return Some(clean);
                }
            }
            if let Some(v) = scrape_quoted_after(slice, "content=") {
                if let Some(clean) = accept(&v) {
                    return Some(clean);
                }
            }
            if let Some(v) = scrape_quoted_after(slice, ":") {
                if let Some(clean) = accept(&v) {
                    return Some(clean);
                }
            }
            if let Some(v) = scrape_quoted_after(slice, ">") {
                if let Some(clean) = accept(&v) {
                    return Some(clean);
                }
            }
        }
    }

    // Strip <svg>, <script>, <style> and tags before inspecting body text or dotted versions
    let clean_text = strip_html_tags(html);

    // "Version 0.17.91" body labels
    for line in clean_text.lines() {
        for segment in line.split([';', '|', '·', '•', '\t']) {
            let t = segment.trim();
            if t.is_empty() || t.len() > 80 {
                continue;
            }
            let lower = t.to_ascii_lowercase();
            if let Some(rest) = lower
                .strip_prefix("version ")
                .or_else(|| lower.strip_prefix("version:"))
                .or_else(|| lower.strip_prefix("version："))
            {
                let rest_raw = t[t.len().saturating_sub(rest.len())..].trim();
                if let Some(clean) = accept(rest_raw) {
                    return Some(clean);
                }
            }
            if (t.starts_with('v') || t.starts_with('V')) && t.len() >= 4 && t.len() <= 24 {
                if let Some(clean) = accept(t) {
                    return Some(clean);
                }
            }
        }
    }

    // itch upload titles often look like:
    //   RememberTheFlowers - Part I (0.17.9 - Windows)
    // Prefer candidates in the same family as the installed version — not max number on the page.
    best_dotted_version(&clean_text, current_version)
}

/// Score a version candidate for download-page extraction.
fn score_version_candidate(parts: &[u64], current: Option<&[u64]>) -> i64 {
    let mut score = 0i64;
    // Prefer 0.17.91-style multi-segment over 1.0
    score += (parts.len() as i64) * 10;
    // Prefer modest majors
    let major = parts.first().copied().unwrap_or(0) as i64;
    if major <= 5 {
        score += 40;
    } else if major <= 20 {
        score += 10;
    } else {
        score -= 50;
    }
    if let Some(cp) = current {
        let c0 = cp.first().copied().unwrap_or(0) as i64;
        if major == c0 {
            score += 100;
        } else if major == c0 + 1 {
            score += 40;
        } else {
            score -= 80;
        }
        // Prefer closer segment-wise when same major
        if major == c0 && parts.len() >= 2 && cp.len() >= 2 {
            let dist = (parts[1] as i64 - cp[1] as i64).abs();
            score -= dist;
            if compare_version_parts(parts, cp) == Ordering::Greater {
                score += 15;
            }
        }
    }
    score
}

/// Scan page text for `major.minor…` tokens and return the best match for this install.
fn best_dotted_version(html: &str, current_version: Option<&str>) -> Option<String> {
    let current_parts = current_version.and_then(parse_version_parts);
    let mut best: Option<(i64, Vec<u64>, String)> = None;
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        let mut j = i;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        let mut dots = 0u32;
        loop {
            if j >= bytes.len() || bytes[j] != b'.' {
                break;
            }
            let after_dot = j + 1;
            let mut k = after_dot;
            while k < bytes.len() && bytes[k].is_ascii_digit() {
                k += 1;
            }
            if k == after_dot {
                break;
            }
            dots += 1;
            j = k;
        }
        if dots >= 1 {
            if let Ok(raw) = std::str::from_utf8(&bytes[start..j]) {
                if let Some(clean) = normalize_scraped_version(raw) {
                    if is_plausible_remote_version(&clean, current_version) {
                        if let Some(parts) = parse_version_parts(&clean) {
                            let sc = score_version_candidate(&parts, current_parts.as_deref());
                            let better = match &best {
                                None => true,
                                Some((bs, bp, _)) => {
                                    sc > *bs
                                        || (sc == *bs
                                            && compare_version_parts(&parts, bp)
                                                == Ordering::Greater)
                                }
                            };
                            if better {
                                best = Some((sc, parts, clean));
                            }
                        }
                    }
                }
            }
        }
        i = j.max(start + 1);
    }
    best.map(|(_, _, s)| s)
}

fn scrape_quoted_after(s: &str, key: &str) -> Option<String> {
    let idx = s.find(key)?;
    let rest = &s[idx + key.len()..];
    let rest = rest.trim_start();
    let quote = rest.chars().next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

/// Reject noise like plain "1" (common false positives in page HTML).
fn normalize_scraped_version(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() || s.len() > 32 {
        return None;
    }
    let stripped = s.trim_start_matches(['v', 'V']).trim();
    if stripped.is_empty() {
        return None;
    }
    if !stripped
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return None;
    }
    let digits = stripped.chars().filter(|c| c.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    // Pure short numbers (1, 12, 99…) are page noise
    if stripped.chars().all(|c| c.is_ascii_digit()) && stripped.len() <= 3 {
        return None;
    }
    let has_sep = stripped.contains('.') || stripped.contains('-') || stripped.contains('_');
    if !has_sep {
        if stripped.len() < 6 {
            return None;
        }
    } else if stripped.len() < 3 {
        return None;
    }
    // Require at least one `.` for download-filename extraction (0.17.9 style)
    if !stripped.contains('.') {
        return None;
    }
    Some(if s.starts_with('v') || s.starts_with('V') {
        s.to_string()
    } else {
        stripped.to_string()
    })
}

/// Generic page check for non-itch URLs (same heuristics).
pub async fn check_public_url(
    game_id: &str,
    page_url: &str,
    source: &str,
    current_version: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let url = page_url.trim();
    if url.is_empty() {
        return Err("No URL set".into());
    }
    let page = net::public_url(url)?;
    let client = http_client()?;
    let resp = client
        .get(page)
        .send()
        .await
        .map_err(|e| friendly_request_error(&e))?;
    if !resp.status().is_success() {
        return Err(format!("HTTP {}", resp.status()));
    }
    let body = net::read_page(resp).await?;
    let remote = extract_version_hint(&body, current_version);
    Ok(finish(
        game_id,
        source,
        url,
        current_version,
        remote,
        "No clear newer version detected.",
        "You appear to be on the latest tracked version.",
    ))
}

/// Dispatch by check_mode / provider.
pub async fn check_link(
    game_id: &str,
    url: &str,
    provider: &str,
    check_mode: &str,
    extra_json: Option<&str>,
    current_version: Option<&str>,
) -> Result<UpdateCheckResult, String> {
    let mode = check_mode.trim();
    if mode == "none" {
        return Err("This source is open-only (version auto-check disabled)".into());
    }
    if mode == "itch_wharf" || (mode == "html_scrape" && provider == "itch" && wharf_channel(extra_json).is_some())
    {
        if let Some(ch) = wharf_channel(extra_json) {
            let target = wharf_target(extra_json);
            return check_itch_wharf(game_id, url, target.as_deref(), &ch, current_version).await;
        }
        if mode == "itch_wharf" {
            return Err("itch_wharf requires extra_json.channel".into());
        }
    }
    if mode == "github_releases" || provider == "github" {
        return check_github_releases(game_id, url, current_version).await;
    }
    if provider == "itch" || net::itch_url(url).is_ok() {
        return check_itch_url(game_id, url, current_version).await;
    }
    let source = if provider.is_empty() {
        "custom"
    } else {
        provider
    };
    check_public_url(game_id, url, source, current_version).await
}

fn wharf_channel(extra_json: Option<&str>) -> Option<String> {
    let raw = extra_json?.trim();
    if raw.is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    v.get("channel")
        .and_then(|c| c.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn wharf_target(extra_json: Option<&str>) -> Option<String> {
    let raw = extra_json?.trim();
    if raw.is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(raw).ok()?;
    v.get("target")
        .and_then(|c| c.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_of_unclosed_tags_is_read_quickly() {
        for unit in ["<", "<script ", "<svg>"] {
            let page = format!("Version 1.2 {}", unit.repeat(400_000));
            let started = std::time::Instant::now();
            assert!(strip_html_tags(&page).starts_with("Version 1.2"), "{unit}");
            assert!(started.elapsed() < std::time::Duration::from_secs(5), "{unit}");
        }
    }

    #[test]
    fn unreadable_installed_label_cannot_confirm_a_current_install() {
        let result = finish("id", "github", "url", Some("unknown"), Some("v2.0".into()), "", "");
        assert!(!result.has_update);
        assert!(result.current_version.is_none());
        assert!(result.message.contains("installed version unknown"));
    }

    #[test]
    fn release_tags_allow_skipped_majors_and_large_patch_numbers() {
        let result = finish("id", "github", "url", Some("1.0"), Some("v3.1.250".into()), "", "");
        assert!(result.has_update);
    }

    #[test]
    fn multilingual_release_page_prefers_explicit_version() {
        let html = format!(r#"<div data-version="1.4">1.9 {}</div>"#, "物語".repeat(150));
        assert_eq!(extract_version_hint(&html, Some("1.0")).as_deref(), Some("1.4"));
    }

    #[test]
    fn rejects_huge_majors_like_itch_noise() {
        assert!(!is_plausible_remote_version("813.02", Some("0.17.91")));
        assert!(!is_plausible_remote_version("813.02", None));
    }

    #[test]
    fn accepts_same_series_minor_bump() {
        assert!(is_plausible_remote_version("0.18.0", Some("0.17.91")));
        assert!(remote_is_newer("0.18.0", "0.17.91"));
        assert!(!remote_is_newer("0.17.0", "0.17.91"));
    }

    #[test]
    fn best_dotted_prefers_installed_family() {
        let html = r#"
            <span>Downloads: 813.02</span>
            <a>RememberTheFlowers_0.17.91.zip</a>
            <div>Version 0.17.91</div>
        "#;
        let got = extract_version_hint(html, Some("0.17.91"));
        assert_eq!(got.as_deref(), Some("0.17.91"));
    }

    #[test]
    fn normalize_rejects_plain_one() {
        assert!(normalize_scraped_version("1").is_none());
        assert!(normalize_scraped_version("0.17.91").is_some());
    }

    #[test]
    fn rejects_svg_path_coordinates_as_version() {
        assert!(!is_plausible_remote_version("5.744.266", None));
        assert!(!is_plausible_remote_version("5.744.266", Some("1.0")));
    }

    #[test]
    fn test_itch_svg_logo_not_extracted_as_version() {
        let html = r#"
            <div id="view_game_footer" class="footer">
                <svg role="img" height="17" width="20" class="svgicon icon_itchio_new" viewBox="0 0 262.728 235.452">
                    <path d="M31.99 1.365 c5.744.266 11.485.504 11.485-.08v-12.474l14.304.573"/>
                </svg>
            </div>
        "#;
        assert_eq!(extract_version_hint(html, None), None);
        assert_eq!(extract_version_hint(html, Some("1.0")), None);
    }

    #[test]
    fn finish_does_not_declare_update_when_current_version_unknown() {
        let res = finish(
            "test-game",
            "itch.io",
            "https://itch.io/test",
            None,
            Some("1.0".into()),
            "empty",
            "ok",
        );
        assert!(!res.has_update);
        assert!(res.message.contains("installed version unknown"));
    }

    #[test]
    fn github_links_with_odd_owner_or_repo_names_are_rejected() {
        for url in [
            "https://github.com/owner/..",
            "https://github.com/owner/repo#frag",
            "https://github.com/ow%2Fner/repo",
            "https://github.com/owner?x=1/repo",
        ] {
            assert_eq!(parse_github_repo(url), None, "{url}");
        }
        assert_eq!(
            parse_github_repo("https://github.com/some-dev/My.Game_2.git"),
            Some(("some-dev".into(), "My.Game_2".into()))
        );
    }

    /// Serve one HTTP response on loopback and report whether anything connected.
    fn loopback() -> (String, std::sync::Arc<std::sync::atomic::AtomicBool>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap().to_string();
        let hit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let seen = hit.clone();
        std::thread::spawn(move || {
            if let Ok((mut s, _)) = listener.accept() {
                seen.store(true, std::sync::atomic::Ordering::SeqCst);
                let _ = s.read(&mut [0u8; 2048]);
                let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok");
            }
        });
        (addr, hit)
    }

    #[tokio::test]
    async fn update_checks_never_contact_this_computer() {
        for (path, provider) in [("itch.io", "itch"), ("page", "custom")] {
            let (addr, hit) = loopback();
            let url = format!("http://{addr}/{path}");
            assert!(check_link("g", &url, provider, "html_scrape", None, None).await.is_err());
            assert!(!hit.load(std::sync::atomic::Ordering::SeqCst), "{url} was requested");
        }
    }
}


#[tokio::test]
#[ignore = "contacts public release pages"]
async fn live_release_checks() {
    // Set VNCOVE_LIVE_ITCH_PAGE to a game page to check the itch.io reader too.
    let mut pages = vec![("https://github.com/renpy/renpy".to_string(), "github")];
    pages.extend(std::env::var("VNCOVE_LIVE_ITCH_PAGE").ok().map(|url| (url, "itch")));
    for (url, provider) in &pages {
        let result = check_link("test", url, provider, provider, None, Some("1.0")).await;
        let result = result.unwrap();
        assert!(result.has_update, "{url}: {result:?}");
        assert!(result.remote_version.is_some());
    }
}

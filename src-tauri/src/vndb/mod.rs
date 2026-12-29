#![allow(clippy::disallowed_methods, reason = "works in VNCove’s own data folder, which no contained game can write to")]

use serde::{Serialize, Deserialize};
use std::path::Path;
use std::fs;
use std::collections::BTreeSet;
use std::time::Duration;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct VndbResult {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    pub rating: Option<f64>,
    #[serde(default)]
    pub votecount: Option<i64>,
    pub image_url: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub developer: Option<String>,
    pub dev_status_label: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct VndbRelation {
    pub id: String,
    pub title: String,
    /// Human label e.g. "Alternative version"
    pub relation: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VndbDetail {
    pub id: String,
    pub title: String,
    pub description: Option<String>,
    /// 1–10 scale for display
    pub rating: Option<f64>,
    pub cover_image_url: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    pub developer: Option<String>,
    pub publishers: Option<String>,
    /// e.g. "Unknown", "Short (~10h)"
    pub length_label: Option<String>,
    /// in_development | completed | abandoned
    pub dev_status: String,
    pub dev_status_label: String,
    #[serde(default)]
    pub relations: Vec<VndbRelation>,
    #[serde(default)]
    pub itch_url: Option<String>,
    #[serde(default)]
    pub patreon_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct VndbResponse {
    results: Vec<serde_json::Value>,
}

const SEARCH_FIELDS: &str =
    "id, title, description, rating, votecount, image.url, developers.name, devstatus";
const DETAIL_FIELDS: &str = "id, title, description, rating, votecount, image.url, tags.name, tags.spoiler, developers.name, devstatus, length, length_minutes, relations.relation, relations.id, relations.title, extlinks.url";

/// Per-request network bound so VNDB hangs cannot stick UI forever.
const VNDB_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const VNDB_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
/// Cap total work for fuzzy suggest (multiple sequential searches).
const SUGGEST_TOTAL_TIMEOUT: Duration = Duration::from_secs(12);

fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .user_agent(concat!("VNCove/", env!("CARGO_PKG_VERSION")))
        .timeout(VNDB_REQUEST_TIMEOUT)
        .connect_timeout(VNDB_CONNECT_TIMEOUT)
        .build()
        .unwrap_or_else(|_| reqwest::Client::new())
}

fn explicitly_safe(entry: &serde_json::Value) -> bool {
    entry.get("spoiler").and_then(|v| v.as_u64()) == Some(0)
}

/// Strip simple VNDB BBCode like [url=…]…[/url] for readable text.
pub fn clean_bbcode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut depth = 0usize;
    let mut rest = input;
    while let Some((text, tail)) = rest.split_once('[') {
        if depth == 0 {
            out.push_str(text);
        }
        let Some((tag, after)) = tail.split_once(']') else {
            rest = "";
            break;
        };
        match tag.trim().to_ascii_lowercase().as_str() {
            "spoiler" => depth += 1,
            "/spoiler" => depth = depth.saturating_sub(1),
            _ => {}
        }
        rest = after;
    }
    if depth == 0 {
        out.push_str(rest);
    }
    // Normalize whitespace / blank lines
    let cleaned = out
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n");
    cleaned
}

/// Clean synopsis text for display (BBCode + scrape artifacts like trailing `Itch.io]`).
pub fn sanitize_description(input: &str) -> String {
    let cleaned = clean_bbcode(input);
    let mut lines: Vec<&str> = cleaned
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    // Drop trailing storefront crumbs and broken tags
    while let Some(last) = lines.last() {
        let lower = last.to_ascii_lowercase();
        let junk = lower == "itch.io"
            || lower == "itch.io]"
            || lower.ends_with("itch.io]")
            || lower == "patreon"
            || lower == "vndb"
            || lower.starts_with("http://")
            || lower.starts_with("https://")
            || (last.len() <= 12 && last.contains(']') && !last.contains('['));
        if junk {
            lines.pop();
        } else {
            break;
        }
    }
    let mut text = lines.join("\n\n");
    // In-line trailing junk
    for suffix in ["\nItch.io]", " Itch.io]", "Itch.io]", "\nitch.io]", " itch.io]", "itch.io]"] {
        if let Some(stripped) = text.strip_suffix(suffix) {
            text = stripped.trim_end().to_string();
        }
    }
    text.trim().to_string()
}

fn map_devstatus(code: Option<i64>) -> (&'static str, &'static str) {
    match code {
        Some(0) => ("completed", "Finished"),
        Some(1) => ("in_development", "In development"),
        Some(2) => ("abandoned", "Abandoned"),
        _ => ("unknown", "Not set"),
    }
}

fn map_length(length: Option<i64>, minutes: Option<i64>) -> String {
    if let Some(m) = minutes.filter(|&m| m > 0) {
        let hours = (m as f64 / 60.0).round() as i64;
        if hours < 1 {
            return format!("~{m} min");
        }
        return format!("~{hours}h");
    }
    match length {
        Some(1) => "Very short".into(),
        Some(2) => "Short".into(),
        Some(3) => "Medium".into(),
        Some(4) => "Long".into(),
        Some(5) => "Very long".into(),
        _ => "Unknown".into(),
    }
}

fn relation_label(code: &str) -> String {
    match code {
        "seq" => "Sequel".into(),
        "preq" => "Prequel".into(),
        "set" => "Same setting".into(),
        "alt" => "Alternative version".into(),
        "char" => "Shares characters".into(),
        "side" => "Side story".into(),
        "par" => "Parent story".into(),
        "ser" => "Same series".into(),
        "fan" => "Fandisc".into(),
        "orig" => "Original game".into(),
        other => other.to_string(),
    }
}

/// VNDB rating is typically 10–100; store as 1–10 for UI.
fn normalize_rating(r: Option<f64>) -> Option<f64> {
    r.map(|v| {
        if v > 10.0 {
            (v / 10.0 * 10.0).round() / 10.0
        } else {
            (v * 10.0).round() / 10.0
        }
    })
}

fn parse_names(item: &serde_json::Value, key: &str) -> Option<String> {
    item.get(key)
        .and_then(|d| d.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.get("name").and_then(|n| n.as_str()))
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
}

fn parse_relations(item: &serde_json::Value) -> Vec<VndbRelation> {
    item.get("relations")
        .and_then(|r| r.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|rel| {
                    let id = rel.get("id")?.as_str()?.to_string();
                    let title = rel.get("title")?.as_str()?.to_string();
                    let code = rel.get("relation").and_then(|r| r.as_str()).unwrap_or("");
                    Some(VndbRelation {
                        id,
                        title,
                        relation: relation_label(code),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn result_from_item(item: &serde_json::Value) -> Option<VndbResult> {
    let id = item.get("id")?.as_str()?.to_string();
    let title = item
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if id.is_empty() {
        return None;
    }
    let description = item
        .get("description")
        .and_then(|v| v.as_str())
        .map(sanitize_description)
        .filter(|s| !s.is_empty());
    let rating = normalize_rating(item.get("rating").and_then(|r| r.as_f64()));
    let votecount = item.get("votecount").and_then(|v| v.as_i64());
    let image_url = item
        .get("image")
        .and_then(|img| img.get("url"))
        .and_then(|url| url.as_str())
        .map(|s| s.to_string());
    let developer = parse_names(item, "developers");
    let (_, label) = map_devstatus(item.get("devstatus").and_then(|d| d.as_i64()));

    Some(VndbResult {
        id,
        title,
        description,
        rating,
        votecount,
        image_url,
        tags: vec![],
        developer,
        dev_status_label: Some(label.into()),
    })
}

/// What a failed connection is shown as, in place of the HTTP library's own wording.
pub const UNREACHABLE: &str = "VNDB couldn’t be reached. Check your connection and try again.";

async fn post_vn(body: serde_json::Value) -> Result<VndbResponse, String> {
    let res = client()
        .post("https://api.vndb.org/kana/vn")
        .json(&body)
        .send()
        .await
        .map_err(|_| UNREACHABLE.to_string())?;

    if !res.status().is_success() {
        return Err(format!("VNDB unavailable ({})", res.status().as_u16()));
    }

    res.json().await.map_err(|e| e.to_string())
}

/// The page of a game on itch.io, such as `https://studio.itch.io/game`. Not a maker's page or a list.
fn itch_page(url: &reqwest::Url) -> bool {
    let maker = url.host_str().and_then(|host| host.strip_suffix(".itch.io"));
    let mut path = url.path_segments().into_iter().flatten().filter(|part| !part.is_empty());
    maker.is_some_and(|maker| !maker.contains('.') && !matches!(maker, "www" | "api" | "static" | "img")) && path.next().is_some() && path.next().is_none()
}

/// The page of a maker on Patreon, such as `https://www.patreon.com/maker`. Not a single post.
fn patreon_page(url: &reqwest::Url) -> bool {
    let mut path = url.path_segments().into_iter().flatten().filter(|part| !part.is_empty());
    let maker = match path.next() {
        Some("c" | "cw") => path.next(),
        first => first,
    };
    matches!(url.host_str(), Some("patreon.com" | "www.patreon.com"))
        && maker.is_some_and(|name| !matches!(name, "posts" | "login" | "home" | "search" | "join" | "redirect" | "file" | "oauth2"))
}

/// The one address among these VNDB links that `is_page` accepts. With several different ones,
/// such as a demo's and a sequel's, none is certain.
fn only_link<'a>(entries: impl Iterator<Item = &'a serde_json::Value>, is_page: fn(&reqwest::Url) -> bool) -> Option<String> {
    let links = entries.filter_map(|entry| entry.get("extlinks")?.as_array()).flatten();
    let pages: BTreeSet<String> = links
        .filter_map(|link| reqwest::Url::parse(link.get("url")?.as_str()?).ok())
        .filter(|url| {
            let is_plain = url.username().is_empty() && url.password().is_none() && url.port().is_none();
            url.scheme() == "https" && is_plain && is_page(url)
        })
        .map(|url| url.as_str().trim_end_matches('/').to_string())
        .collect();
    let mut pages = pages.into_iter();
    pages.next().filter(|_| pages.next().is_none())
}

/// Whether a release is this VN and nothing else. Patches and fan translations have pages of their own.
fn is_the_game(release: &serde_json::Value) -> bool {
    let is = |field: &str| release.get(field).and_then(|value| value.as_bool());
    let vns = release.get("vns").and_then(|vns| vns.as_array()).map_or(0, Vec::len);
    is("official") == Some(true) && is("patch") == Some(false) && vns == 1
}

/// A title's own page on itch.io and its maker's on Patreon. What VNDB lists for the VN itself comes
/// before what it lists for its releases.
fn store_links(vn: &serde_json::Value, releases: &[serde_json::Value]) -> (Option<String>, Option<String>) {
    let find = |is_page: fn(&reqwest::Url) -> bool| {
        only_link(std::iter::once(vn), is_page)
            .or_else(|| only_link(releases.iter().filter(|release| is_the_game(release)), is_page))
    };
    (find(itch_page), find(patreon_page))
}

async fn fetch_releases(vndb_id: &str) -> Result<Vec<serde_json::Value>, String> {
    let body = serde_json::json!({
        "filters": ["vn", "=", ["id", "=", vndb_id]],
        "fields": "producers.name, producers.publisher, official, patch, vns.id, extlinks.url",
        "results": 100
    });

    let res = client()
        .post("https://api.vndb.org/kana/release")
        .json(&body)
        .send()
        .await
        .map_err(|_| UNREACHABLE.to_string())?;

    if !res.status().is_success() {
        return Ok(Vec::new());
    }

    let json: VndbResponse = res.json().await.map_err(|e| e.to_string())?;
    Ok(json.results)
}

/// Unique publishers from release producers (publisher role).
fn publishers(releases: &[serde_json::Value]) -> Option<String> {
    let mut names: BTreeSet<String> = BTreeSet::new();
    // Prefer stable insertion order later via vec
    let mut ordered: Vec<String> = Vec::new();

    for release in releases {
        if let Some(producers) = release.get("producers").and_then(|p| p.as_array()) {
            for p in producers {
                let is_pub = p.get("publisher").and_then(|v| v.as_bool()).unwrap_or(false);
                if !is_pub {
                    continue;
                }
                if let Some(name) = p.get("name").and_then(|n| n.as_str()) {
                    if names.insert(name.to_string()) {
                        ordered.push(name.to_string());
                    }
                }
            }
        }
    }

    (!ordered.is_empty()).then(|| ordered.join(", "))
}

/// Extract a normalized VNDB ID (`v999999`) from inputs like `v999999`, `V999999`,
/// or `https://vndb.org/v999999`.
pub fn parse_vndb_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(idx) = lower.find("vndb.org/v") {
        let rest = &trimmed[idx + "vndb.org/v".len()..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if !digits.is_empty() {
            return Some(format!("v{digits}"));
        }
    }
    if let Some(rest) = trimmed
        .strip_prefix('v')
        .or_else(|| trimmed.strip_prefix('V'))
    {
        if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
            return Some(format!("v{rest}"));
        }
    }
    None
}

fn rank_search_results(query: &str, results: &mut [VndbResult]) {
    results.sort_by(|a, b| {
        let sa = title_similarity(query, &a.title);
        let sb = title_similarity(query, &b.title);
        // Bucket similarity into 0.05 steps so exact/near-exact title ties
        // (e.g. multiple VNs named "Lantern") are ordered by popularity (votecount desc).
        let ba = (sa * 20.0).round() as i32;
        let bb = (sb * 20.0).round() as i32;
        bb.cmp(&ba)
            .then_with(|| b.votecount.unwrap_or(0).cmp(&a.votecount.unwrap_or(0)))
            .then_with(|| sb.partial_cmp(&sa).unwrap_or(std::cmp::Ordering::Equal))
            .then_with(|| a.title.cmp(&b.title))
    });
}

pub async fn search_vn(query: &str) -> Result<Vec<VndbResult>, String> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Ok(vec![]);
    }

    if let Some(id) = parse_vndb_id(trimmed) {
        let body = serde_json::json!({
            "filters": ["id", "=", id],
            "fields": SEARCH_FIELDS,
            "results": 5
        });
        let json = post_vn(body).await?;
        return Ok(json.results.iter().filter_map(result_from_item).collect());
    }

    let rank_body = serde_json::json!({
        "filters": ["search", "=", trimmed],
        "fields": SEARCH_FIELDS,
        "sort": "searchrank",
        "results": 25
    });

    // Short/common titles like "Lantern" can have dozens of matches. Fetch both VNDB's
    // searchrank and votecount-sorted top 25 in parallel so well-known titles never get
    // crowded out by older or obscure entries.
    let word_count = trimmed.split_whitespace().count();
    let mut merged: std::collections::HashMap<String, VndbResult> =
        std::collections::HashMap::new();

    if word_count <= 3 {
        let pop_body = serde_json::json!({
            "filters": ["search", "=", trimmed],
            "fields": SEARCH_FIELDS,
            "sort": "votecount",
            "reverse": true,
            "results": 25
        });
        let (rank_res, pop_res) = tokio::join!(post_vn(rank_body), post_vn(pop_body));
        let mut any_ok = false;
        let mut last_err = None;
        for res in [rank_res, pop_res] {
            match res {
                Ok(json) => {
                    any_ok = true;
                    for item in json.results.iter().filter_map(result_from_item) {
                        merged.entry(item.id.clone()).or_insert(item);
                    }
                }
                Err(e) => last_err = Some(e),
            }
        }
        if !any_ok {
            return Err(last_err.unwrap_or_else(|| "VNDB search failed".into()));
        }
    } else {
        let json = post_vn(rank_body).await?;
        for item in json.results.iter().filter_map(result_from_item) {
            merged.entry(item.id.clone()).or_insert(item);
        }
    }

    let mut out: Vec<VndbResult> = merged.into_values().collect();
    rank_search_results(trimmed, &mut out);
    out.truncate(25);
    Ok(out)
}

pub async fn get_vn(vndb_id: &str) -> Result<VndbDetail, String> {
    let body = serde_json::json!({
        "filters": ["id", "=", vndb_id],
        "fields": DETAIL_FIELDS
    });

    let json = post_vn(body).await?;
    if json.results.is_empty() {
        return Err("Title not found on VNDB.".into());
    }

    let item = &json.results[0];
    let (dev_status, dev_status_label) =
        map_devstatus(item.get("devstatus").and_then(|d| d.as_i64()));

    let tags = item
        .get("tags")
        .and_then(|t| t.as_array())
        .map(|arr| {
            arr.iter()
                .filter(|tag| explicitly_safe(tag))
                .filter_map(|tag| {
                    tag.get("name")
                        .and_then(|n| n.as_str())
                        .map(|s| s.to_string())
                })
                .take(24)
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let description = item
        .get("description")
        .and_then(|v| v.as_str())
        .map(sanitize_description)
        .filter(|s| !s.is_empty());

    let developer = parse_names(item, "developers");
    let releases = fetch_releases(vndb_id).await?;
    let (itch_url, patreon_url) = store_links(item, &releases);
    // If no publisher list, fall back to developers (common for self-published)
    let publishers = publishers(&releases).or_else(|| developer.clone());

    let length_label = Some(map_length(
        item.get("length").and_then(|l| l.as_i64()),
        item.get("length_minutes").and_then(|l| l.as_i64()),
    ));

    Ok(VndbDetail {
        id: item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or(vndb_id)
            .to_string(),
        title: item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        description,
        rating: normalize_rating(item.get("rating").and_then(|r| r.as_f64())),
        cover_image_url: item
            .get("image")
            .and_then(|img| img.get("url"))
            .and_then(|url| url.as_str())
            .map(|s| s.to_string()),
        tags,
        developer,
        publishers,
        length_label,
        dev_status: dev_status.into(),
        dev_status_label: dev_status_label.into(),
        relations: parse_relations(item),
        itch_url,
        patreon_url,
    })
}

pub struct Cover {
    bytes: Vec<u8>,
    extension: String,
}

pub async fn download_cover(url: &str) -> Result<Cover, String> {
    let image = crate::net::public_url(url)?;
    let res = client().get(image).send().await.map_err(|_| UNREACHABLE.to_string())?;
    if !res.status().is_success() {
        return Err("Couldn’t download cover.".into());
    }
    let bytes = crate::net::read_limited(res, crate::net::MAX_IMAGE_BYTES).await?;
    if bytes.len() < 32 {
        return Err("Cover download was empty.".into());
    }
    // Prefer extension from URL
    let extension = url
        .rsplit('.')
        .next()
        .filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_ascii_alphanumeric()))
        .unwrap_or("jpg")
        .to_string();
    Ok(Cover { bytes, extension })
}

impl Cover {
    #[cfg(test)]
    pub fn of(bytes: &[u8]) -> Self {
        Self { bytes: bytes.to_vec(), extension: "jpg".into() }
    }

    /// Save it for this title and its VNDB entry, and say where. The window keeps showing the picture it
    /// knows for an address, so the cover of another entry gets another one.
    pub fn save(&self, app_data_dir: &Path, game_id: &str, vndb_id: &str) -> Result<String, String> {
        let covers_dir = app_data_dir.join("covers");
        fs::create_dir_all(&covers_dir).map_err(|e| e.to_string())?;
        let filepath = covers_dir.join(format!("{game_id}-{vndb_id}.{}", self.extension));
        fs::write(&filepath, &self.bytes).map_err(|e| e.to_string())?;
        Ok(filepath.to_string_lossy().to_string())
    }
}

// --- Fuzzy VNDB matching ---

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MatchCandidate {
    pub id: String,
    pub title: String,
    pub score: f64,
    pub developer: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub dev_status_label: Option<String>,
    pub matched_query: String,
    #[serde(default)]
    pub rating: Option<f64>,
    #[serde(default)]
    pub votecount: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VndbSuggestion {
    pub extracted_title: String,
    pub query_titles: Vec<String>,
    pub candidates: Vec<MatchCandidate>,
    /// Present when a clear unique match was applied (`auto_link` true)
    pub auto_linked_id: Option<String>,
}

fn normalize_match_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric() || c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Score 0.0–1.0 how well `query` matches a VNDB title.
pub fn title_similarity(query: &str, candidate: &str) -> f64 {
    let q = normalize_match_key(query);
    let c = normalize_match_key(candidate);
    let spaced = similarity_pair(&q, &c);
    // Also compare space-stripped forms so folder slugs match display titles
    let q_c = q.replace(' ', "");
    let c_c = c.replace(' ', "");
    if q_c == q && c_c == c {
        return spaced;
    }
    spaced.max(similarity_pair(&q_c, &c_c))
}

fn similarity_pair(q: &str, c: &str) -> f64 {
    use strsim::{jaro_winkler, normalized_levenshtein};

    if q.is_empty() || c.is_empty() {
        return 0.0;
    }
    if q == c {
        return 1.0;
    }

    // Prefix / containment boosts common short-form queries
    let containment = if c.contains(q) || q.contains(c) {
        let shorter = q.len().min(c.len()) as f64;
        let longer = q.len().max(c.len()) as f64;
        0.15 + 0.35 * (shorter / longer)
    } else {
        0.0
    };

    let jw = jaro_winkler(q, c);
    let lev = normalized_levenshtein(q, c);

    // Token overlap (order-insensitive) — meaningful when spaces remain
    let q_tokens: std::collections::HashSet<_> = q.split_whitespace().collect();
    let c_tokens: std::collections::HashSet<_> = c.split_whitespace().collect();
    let inter = q_tokens.intersection(&c_tokens).count() as f64;
    let union = q_tokens.union(&c_tokens).count() as f64;
    let jaccard = if union > 0.0 { inter / union } else { 0.0 };

    let base = 0.45 * jw + 0.30 * lev + 0.25 * jaccard;
    (base + containment).min(1.0)
}

/// Search VNDB for each query title and rank by fuzzy score.
/// Fails when no search got an answer, so that reads differently from finding nothing.
pub async fn suggest_matches(query_titles: &[String]) -> Result<Vec<MatchCandidate>, String> {
    let search = |q: String| async move { search_vn(&q).await };
    match tokio::time::timeout(SUGGEST_TOTAL_TIMEOUT, suggest_matches_inner(query_titles, search))
        .await
    {
        Ok(result) => result,
        // Offline / hung VNDB: give up rather than hanging the Tauri command
        Err(_) => Err(UNREACHABLE.into()),
    }
}

async fn suggest_matches_inner<S, F>(
    query_titles: &[String],
    search: S,
) -> Result<Vec<MatchCandidate>, String>
where
    S: Fn(String) -> F,
    F: std::future::Future<Output = Result<Vec<VndbResult>, String>>,
{
    let mut best_by_id: std::collections::HashMap<String, MatchCandidate> =
        std::collections::HashMap::new();
    let mut answered = false;
    let mut failure = None;

    // Prefer first (best) extracted titles; stop early once we have a strong match
    for query in query_titles.iter().take(3) {
        let q = query.trim();
        if q.len() < 2 {
            continue;
        }
        let results = match search(q.to_string()).await {
            Ok(results) => results,
            Err(e) => {
                failure = Some(e);
                continue;
            }
        };
        answered = true;
        let mut saw_strong = false;
        for r in results {
            let score = title_similarity(q, &r.title);
            if score < 0.42 {
                continue;
            }
            if score >= 0.92 {
                saw_strong = true;
            }
            let id = r.id.clone();
            let cand = MatchCandidate {
                id: id.clone(),
                title: r.title,
                score,
                developer: r.developer,
                description: r.description,
                image_url: r.image_url,
                dev_status_label: r.dev_status_label,
                matched_query: q.to_string(),
                rating: r.rating,
                votecount: r.votecount,
            };
            best_by_id
                .entry(id)
                .and_modify(|e| {
                    if cand.score > e.score {
                        *e = cand.clone();
                    }
                })
                .or_insert(cand);
        }
        if saw_strong {
            break;
        }
    }

    if let (false, Some(e)) = (answered, failure) {
        return Err(e);
    }

    let mut list: Vec<_> = best_by_id.into_values().collect();
    list.sort_by(|a, b| {
        let ba = (a.score * 20.0).round() as i32;
        let bb = (b.score * 20.0).round() as i32;
        bb.cmp(&ba)
            .then_with(|| b.votecount.unwrap_or(0).cmp(&a.votecount.unwrap_or(0)))
            .then_with(|| {
                b.score
                    .partial_cmp(&a.score)
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.title.cmp(&b.title))
    });
    // Cap list at 20 so common titles (e.g. "Lantern") still surface popular entries
    list.truncate(20);
    Ok(list)
}

/// Whether score is high and clearly ahead of second place.
pub fn should_auto_link(candidates: &[MatchCandidate]) -> Option<&MatchCandidate> {
    let best = candidates.first()?;
    if best.score < 0.88 {
        return None;
    }
    if let Some(second) = candidates.get(1) {
        if best.score - second.score < 0.06 {
            return None;
        }
    }
    Some(best)
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct VndbCharacter {
    pub id: String,
    pub name: String,
    pub original_name: Option<String>,
    pub role: String,
    pub voice_actor: Option<String>,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub blood_type: Option<String>,
    pub height: Option<i32>,
    pub traits: Vec<String>,
}

// Different releases can disagree about a character's identity or role.
fn safe_character_role(item: &serde_json::Value, id: &str) -> Option<String> {
    let mut role = None;
    for vn in item.get("vns")?.as_array()? {
        if vn.get("id")?.as_str()? != id {
            continue;
        }
        let current = vn.get("role")?.as_str()?;
        if !explicitly_safe(vn) || role.is_some_and(|previous| previous != current) {
            return None;
        }
        role = Some(current);
    }
    Some(match role? {
        "main" => "protagonist",
        other => other,
    }.to_string())
}

pub async fn fetch_characters(vndb_id: &str) -> Result<Vec<VndbCharacter>, String> {
    let clean_id = if vndb_id.starts_with('v') {
        vndb_id.to_string()
    } else {
        format!("v{}", vndb_id)
    };

    let body = serde_json::json!({
        "filters": ["vn", "=", ["id", "=", clean_id]],
        "fields": "id, name, original, description, image.url, blood_type, height, vns.id, vns.role, vns.spoiler, traits.name, traits.spoiler",
        "results": 30
    });

    let res = client()
        .post("https://api.vndb.org/kana/character")
        .json(&body)
        .send()
        .await
        .map_err(|_| UNREACHABLE.to_string())?;

    if !res.status().is_success() {
        return Err(format!("VNDB API returned status {}", res.status()));
    }

    let json: serde_json::Value = res
        .json()
        .await
        .map_err(|e| format!("Failed to parse JSON: {}", e))?;
    let results = json
        .get("results")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default();

    let mut characters = Vec::new();
    for item in results {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let name = item
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let original_name = item
            .get("original")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let description = item
            .get("description")
            .and_then(|v| v.as_str())
            .map(clean_bbcode);
        let image_url = item
            .get("image")
            .and_then(|v| v.get("url"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let blood_type = item
            .get("blood_type")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        let height = item.get("height").and_then(|v| v.as_i64()).map(|n| n as i32);

        let Some(role) = safe_character_role(&item, &clean_id) else {
            continue;
        };
        let mut traits = Vec::new();
        if let Some(ts) = item.get("traits").and_then(|v| v.as_array()) {
            for t in ts {
                if let Some(tname) = t.get("name").and_then(|v| v.as_str()) {
                    if explicitly_safe(t) {
                        traits.push(tname.to_string());
                    }
                }
            }
        }

        characters.push(VndbCharacter {
            id,
            name,
            original_name,
            role,
            voice_actor: None,
            description,
            image_url,
            blood_type,
            height,
            traits,
        });
    }

    Ok(characters)
}

#[cfg(test)]
mod match_tests {
    use super::*;

    #[test]
    fn fuzzy_prefers_exactish_title() {
        let a = title_similarity(
            "Afterschool Astronomy",
            "Afterschool Astronomy",
        );
        let b = title_similarity(
            "Afterschool Astronomy",
            "The Teapot Chapter: An Afterschool Astronomy Fan Story",
        );
        assert!(a > 0.95);
        assert!(a > b);
    }

    #[test]
    fn fuzzy_folder_slug_to_title() {
        let s = title_similarity("Afterschool Astronomy", "AfterschoolAstronomy");
        assert!(s > 0.75);
    }
}



#[cfg(test)]
mod tests {
    use super::*;

    fn links(urls: &[&str]) -> serde_json::Value {
        urls.iter().map(|url| serde_json::json!({ "url": url })).collect::<Vec<_>>().into()
    }

    fn release(official: bool, patch: bool, vns: &[&str], urls: &[&str]) -> serde_json::Value {
        let vns: Vec<_> = vns.iter().map(|id| serde_json::json!({ "id": id })).collect();
        serde_json::json!({ "official": official, "patch": patch, "vns": vns, "extlinks": links(urls) })
    }

    #[test]
    fn only_real_store_pages_are_taken_from_vndb() {
        let found = |url: &str| store_links(&serde_json::json!({ "extlinks": links(&[url]) }), &[]);
        assert_eq!(found("https://studio.itch.io/game/"), (Some("https://studio.itch.io/game".into()), None));
        for page in ["https://www.patreon.com/maker", "https://patreon.com/c/maker"] {
            assert_eq!(found(page), (None, Some(page.into())));
        }
        for url in [
            "http://studio.itch.io/game",
            "https://studio.itch.io/",
            "https://itch.io/games/tag-visual-novel",
            "https://api.itch.io/game",
            "https://www.patreon.com/redirect",
            "https://www.patreon.com/oauth2/authorize",
            "https://studio.itch.io/game/devlog/1",
            "https://studio.itch.io.evil.example/game",
            "https://notitch.io/game",
            "https://user@studio.itch.io/game",
            "https://studio.itch.io:8443/game",
            "http://www.patreon.com/maker",
            "https://www.patreon.com/",
            "https://www.patreon.com/posts/1234",
            "https://patreon.com.evil.example/maker",
            "https://evil.example/?https://studio.itch.io/game",
            "javascript:alert(1)",
            "not an address",
        ] {
            assert_eq!(found(url), (None, None), "{url}");
        }
    }

    #[test]
    fn releases_give_a_page_only_if_they_agree_on_it() {
        const OWN: &str = "https://studio.itch.io/game";
        let itch = |releases: &[serde_json::Value]| store_links(&serde_json::json!({}), releases).0;
        let own = || release(true, false, &["v1"], &["https://maker.example/", OWN]);
        assert_eq!(itch(&[own(), release(true, false, &["v1"], &["https://studio.itch.io/game/"])]).as_deref(), Some(OWN));
        assert_eq!(itch(&[own(), release(true, false, &["v1"], &["https://studio.itch.io/demo"])]), None);
        // A patch, a fan translation and a collection say nothing about this game's page.
        const OTHER: &[&str] = &["https://creator.itch.io/thing"];
        let others = [release(true, true, &["v1"], OTHER), release(false, false, &["v1"], OTHER), release(true, false, &["v1", "v2"], OTHER)];
        assert_eq!(itch(&others), None);
        assert_eq!(itch(&[&others[..], &[own()]].concat()).as_deref(), Some(OWN));
        // What the VN itself says comes first.
        assert_eq!(store_links(&serde_json::json!({ "extlinks": links(OTHER) }), &[own()]).0.as_deref(), Some(OTHER[0]));
    }

    #[test]
    fn a_status_vndb_leaves_out_is_not_set() {
        assert_eq!(map_devstatus(None).0, "unknown");
        assert_eq!(map_devstatus(Some(0)).0, "completed");
    }

    #[tokio::test]
    async fn matching_says_so_when_vndb_cannot_be_reached() {
        let titles = ["Broken Novel".to_string()];
        let offline = |_: String| async { Err(UNREACHABLE.to_string()) };
        assert_eq!(
            suggest_matches_inner(&titles, offline).await.unwrap_err(),
            UNREACHABLE
        );

        // An answer with nothing in it is still just no matches.
        let empty = |_: String| async { Ok(Vec::new()) };
        assert!(suggest_matches_inner(&titles, empty).await.unwrap().is_empty());
    }

    #[test]
    fn checks_all_releases_before_importing_cast() {
        let item = serde_json::json!({"vns": [
            {"id":"v1", "role":"main", "spoiler":0},
            {"id":"v1", "role":"main", "spoiler":2},
            {"id":"v2", "role":"main", "spoiler":0}
        ]});
        assert_eq!(safe_character_role(&item, "v1"), None);
        assert_eq!(safe_character_role(&item, "v2").as_deref(), Some("protagonist"));
        assert_eq!(safe_character_role(&item, "v3"), None);
    }

    #[test]
    fn removes_nested_and_unclosed_spoilers() {
        assert_eq!(clean_bbcode("a[Spoiler]x[spoiler]y[/spoiler]z[/spoiler]b"), "ab");
        assert_eq!(sanitize_description("a[spoiler]hidden"), "a");
        assert!(explicitly_safe(&serde_json::json!({"spoiler": 0})));
        for value in [serde_json::json!({}), serde_json::json!({"spoiler": 1}), serde_json::json!({"spoiler": 2})] {
            assert!(!explicitly_safe(&value));
        }
    }

    #[test]
    fn cleans_bbcode_urls() {
        let raw = "Hello [url=https://x.com]world[/url] end.";
        assert_eq!(clean_bbcode(raw), "Hello world end.");
    }

    #[test]
    fn strips_itch_scrape_tails() {
        let raw = "A quiet story about flowers.\nItch.io]";
        assert_eq!(
            sanitize_description(raw),
            "A quiet story about flowers."
        );
    }

    #[test]
    fn normalizes_vndb_rating() {
        assert_eq!(normalize_rating(Some(70.6)), Some(7.1));
        assert_eq!(normalize_rating(Some(8.5)), Some(8.5));
    }

    #[test]
    fn parses_vndb_ids_and_urls() {
        assert_eq!(parse_vndb_id("v9000017"), Some("v9000017".to_string()));
        assert_eq!(parse_vndb_id("  V9012345 "), Some("v9012345".to_string()));
        assert_eq!(
            parse_vndb_id("https://vndb.org/v9002002#main"),
            Some("v9002002".to_string())
        );
        assert_eq!(parse_vndb_id("vndb.org/v9000099/chars"), Some("v9000099".to_string()));
        assert_eq!(parse_vndb_id("999"), None);
        assert_eq!(parse_vndb_id("Salt/pepper soup"), None);
    }

    #[test]
    fn ranks_exact_title_ties_by_votecount_descending() {
        let mut results = vec![
            VndbResult {
                id: "v9000100".into(),
                title: "Lantern".into(),
                description: None,
                rating: Some(6.0),
                votecount: Some(3),
                image_url: None,
                tags: vec![],
                developer: Some("Small Studio".into()),
                dev_status_label: None,
            },
            VndbResult {
                id: "v9018000".into(),
                title: "Lantern".into(),
                description: None,
                rating: Some(8.4),
                votecount: Some(1500),
                image_url: None,
                tags: vec![],
                developer: Some("Lantern Works".into()),
                dev_status_label: None,
            },
            VndbResult {
                id: "v9000200".into(),
                title: "Lanterns of Tomorrow".into(),
                description: None,
                rating: Some(7.5),
                votecount: Some(500),
                image_url: None,
                tags: vec![],
                developer: Some("Other".into()),
                dev_status_label: None,
            },
        ];
        rank_search_results("Lantern", &mut results);
        assert_eq!(results[0].id, "v9018000");
        assert_eq!(results[1].id, "v9000100");
        assert_eq!(results[2].id, "v9000200");
    }
}

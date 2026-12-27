//! Most-used character appearance from what the reader has already seen.
//!
//! Walks story scripts under each label, counts Ren'Py `show <tag> <attrs>` and
//! outfit / pose variables (`$ vand_top = …`), then weights counts by
//! `persistent._seen_ever`.

use std::collections::HashMap;

use super::progress;

#[derive(Debug, Clone, Default)]
pub struct AppearanceBag {
    pub pose: HashMap<String, u32>,
    pub top: HashMap<String, u32>,
    pub bottom: HashMap<String, u32>,
    pub expression: HashMap<String, u32>,
    /// Layeredimage / `show tag a b` attribute bags, in declaration order.
    pub show_combos: HashMap<String, u32>,
    /// Earliest story beat when each pose first appears (day/chapter order).
    pub pose_first: HashMap<String, u32>,
}

impl AppearanceBag {
    pub fn bump(map: &mut HashMap<String, u32>, key: &str, weight: u32) {
        if key.is_empty() || key == "empty" {
            return;
        }
        *map.entry(key.to_ascii_lowercase()).or_default() += weight;
    }

    pub fn mark_first(map: &mut HashMap<String, u32>, key: &str, beat: u32) {
        if key.is_empty() || key == "empty" {
            return;
        }
        let k = key.to_ascii_lowercase();
        match map.get(&k) {
            Some(prev) if *prev <= beat => {}
            _ => {
                map.insert(k, beat);
            }
        }
    }

    pub fn top_key(map: &HashMap<String, u32>) -> Option<&str> {
        map.iter()
            .max_by(|a, b| a.1.cmp(b.1).then_with(|| a.0.cmp(b.0)))
            .map(|(k, _)| k.as_str())
    }

    pub fn preferred_pose(&self) -> Option<&str> {
        Self::top_key(&self.pose)
    }
    pub fn preferred_top(&self) -> Option<&str> {
        Self::top_key(&self.top)
    }
    pub fn preferred_bottom(&self) -> Option<&str> {
        Self::top_key(&self.bottom)
    }
    pub fn preferred_expression(&self) -> Option<&str> {
        Self::top_key(&self.expression)
    }
    pub fn preferred_show_combo(&self) -> Option<&str> {
        Self::top_key(&self.show_combos)
    }

    /// Poses ordered by first appearance in the script (start of game → end).
    pub fn poses_in_story_order(&self) -> Vec<(String, u32)> {
        let mut rows: Vec<(String, u32)> = self.pose_first.iter().map(|(k, v)| (k.clone(), *v)).collect();
        rows.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        rows
    }
}

/// Keyed by image tag or the name in an outfit variable (`vand`, `friend`).
#[derive(Debug, Default)]
pub struct AppearanceIndex {
    pub by_code: HashMap<String, AppearanceBag>,
}

impl AppearanceIndex {
    pub fn bag_mut(&mut self, code: &str) -> &mut AppearanceBag {
        self.by_code.entry(code.to_ascii_lowercase()).or_default()
    }

    pub fn get(&self, code: &str) -> Option<&AppearanceBag> {
        self.by_code.get(&code.to_ascii_lowercase())
    }

    /// Resolve a character's bag from any of their known names / tags / vars.
    pub fn for_character(&self, keys: &[&str]) -> Option<&AppearanceBag> {
        for key in keys {
            if let Some(bag) = self.get(key) {
                return Some(bag);
            }
            if let Some(code) = cast_code_for(self.by_code.keys().map(String::as_str), key) {
                return self.get(code);
            }
        }
        None
    }
}

fn normalize_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// The code among `codes` that stands for `key`, a name, image tag or speaker variable.
/// Games often shorten a name for its folder and variables: `van` for `Vandrel`. The first
/// word of `key` must equal the code, or start with a code of three letters or more and be at
/// most five letters longer. The longest such code wins.
fn cast_code_for<'a>(codes: impl Iterator<Item = &'a str>, key: &str) -> Option<&'a str> {
    let word = normalize_key(key.split(['_', ' ']).next().unwrap_or(key));
    let full = normalize_key(key);
    codes
        .filter(|&code| {
            !code.is_empty()
                && (code == full
                    || code == word
                    || code.len() >= 3 && word.starts_with(code) && word.len() - code.len() <= 5)
        })
        .max_by_key(|&code| (code == full, code == word, code.len(), code))
}

/// Build appearance stats for a game. When `seen` is present, only labels the
/// reader has visited contribute. Without progress only chronology is recorded.
pub fn scan_appearance_usage(ctx: &crate::cores::SaveCtx<'_>, script_contents: &[String]) -> AppearanceIndex {
    let seen = progress::seen_labels(ctx).unwrap_or_default();
    let mut index = AppearanceIndex::default();
    for content in script_contents {
        scan_script(content, Some(&seen), &mut index);
    }
    index
}

/// Day / chapter / epilogue beat from a label name. Lower = earlier in the game.
pub fn story_beat(label: &str, sequence: u32) -> u32 {
    let lower = label.to_ascii_lowercase();
    if lower.contains("epilogue") || lower.contains("ending") || lower.contains("credits") {
        return 9_000 + sequence;
    }
    // Day12_Meeting, day_7, d22, Day12
    if let Some(n) = capture_numbered(&lower, &["day"]) {
        return n;
    }
    // Prefer longer keys first so `chapter` wins over bare digits near `ch`.
    if let Some(n) = capture_numbered(
        &lower,
        &["chapter", "chap", "episode", "week", "part", "act", "cap", "ch", "ep"],
    ) {
        return 100 + n;
    }
    // Compact `d22` / `d7_meeting`
    if let Some(n) = capture_numbered(&lower, &["d"]) {
        return n;
    }
    // Unknown labels keep relative script order in the mid band.
    500 + sequence
}

fn capture_numbered(lower: &str, keys: &[&str]) -> Option<u32> {
    let bytes = lower.as_bytes();
    for key in keys {
        let key_b = key.as_bytes();
        let mut i = 0usize;
        while i + key_b.len() <= bytes.len() {
            if bytes[i..].starts_with(key_b) {
                let before_ok = i == 0 || !bytes[i - 1].is_ascii_alphabetic();
                if before_ok {
                    let mut j = i + key_b.len();
                    while j < bytes.len() && (bytes[j] == b'_' || bytes[j] == b'-') {
                        j += 1;
                    }
                    let start = j;
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        j += 1;
                    }
                    if j > start {
                        if let Ok(n) = std::str::from_utf8(&bytes[start..j])
                            .unwrap_or("")
                            .parse::<u32>()
                        {
                            return Some(n);
                        }
                    }
                }
            }
            i += 1;
        }
    }
    None
}

fn scan_script(content: &str, seen: Option<&progress::SeenLabels>, index: &mut AppearanceIndex) {
    let mut current_label: Option<String> = None;
    let mut label_seq: u32 = 0;
    let mut current_beat: u32 = 500;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        if trimmed.starts_with("label ") {
            let rest = trimmed.trim_start_matches("label ").trim();
            let name = rest
                .split_whitespace()
                .next()
                .unwrap_or("")
                .trim_end_matches(':')
                .trim()
                .to_string();
            if name.is_empty() {
                current_label = None;
            } else {
                label_seq = label_seq.saturating_add(1);
                current_beat = story_beat(&name, label_seq);
                current_label = Some(name);
            }
            continue;
        }

        let weight = match (seen, current_label.as_deref()) {
            (None, _) => 1u32,
            (Some(set), Some(label)) if set.contains(label) => 1,
            (Some(_), Some(_)) => 0,
            // Orphan statements before any label: keep a weak signal.
            (Some(_), None) => 0,
        };

        // `$ vand_top = 'hoodie'` / `$ VANDBOTTOM = "shorts_green"`
        if let Some((var, value)) = parse_assignment(trimmed) {
            let var_l = var.to_ascii_lowercase();
            if let Some(code) = code_from_outfit_var(&var_l) {
                let bag = index.bag_mut(&code);
                let cleaned = strip_outfit_value(&value);
                if var_l.ends_with("top") {
                    if weight > 0 {
                        AppearanceBag::bump(&mut bag.top, &cleaned, weight);
                    }
                } else if var_l.ends_with("bottom") {
                    if weight > 0 {
                        AppearanceBag::bump(&mut bag.bottom, &cleaned, weight);
                    }
                } else if var_l.ends_with("pose") {
                    AppearanceBag::mark_first(&mut bag.pose_first, &cleaned, current_beat);
                    if weight > 0 {
                        AppearanceBag::bump(&mut bag.pose, &cleaned, weight);
                    }
                }
            }
        }

        // `show friend happy` / `show vand casual smile`
        if let Some((tag, attrs)) = parse_show_statement(trimmed) {
            let code = tag.to_lowercase();
            if code.is_empty() {
                continue;
            }
            let bag = index.bag_mut(&code);
            if !attrs.is_empty() {

                if weight > 0 {
                    AppearanceBag::bump(&mut bag.show_combos, &attrs.join(" "), weight);
                }
                for a in &attrs {
                    // Heuristic buckets for freeform attrs.
                    if matches!(
                        a.as_str(),
                        "standing" | "sitting" | "kneeling" | "lying" | "leaning" | "crossed" | "relaxed"
                    ) {
                        AppearanceBag::mark_first(&mut bag.pose_first, a, current_beat);
                        if weight > 0 {
                            AppearanceBag::bump(&mut bag.pose, a, weight);
                        }
                    } else if weight > 0 {
                        if ["top", "shirt", "hoodie", "tank", "sweater", "jacket", "blouse", "dress", "uniform"]
                            .iter()
                            .any(|word| a.contains(word))
                        {
                            AppearanceBag::bump(&mut bag.top, a, weight);
                        } else {
                            AppearanceBag::bump(&mut bag.expression, a, weight);
                        }
                    }
                }
            }
        }
    }
}

fn parse_assignment(trimmed: &str) -> Option<(String, String)> {
    let s = trimmed.strip_prefix('$')?.trim();
    let (lhs, rhs) = s.split_once('=')?;
    let var = lhs.trim();
    if var.is_empty() || var.contains('(') {
        return None;
    }
    let value = strip_quotes(rhs.trim())?;
    Some((var.to_string(), value))
}

fn strip_quotes(s: &str) -> Option<String> {
    let s = s.trim().trim_start_matches('(').trim();
    for q in ['\'', '"'] {
        if let Some(rest) = s.strip_prefix(q) {
            if let Some(end) = rest.find(q) {
                return Some(rest[..end].to_string());
            }
        }
    }
    // bare token before comment / join
    let tok = s
        .split_whitespace()
        .next()?
        .trim_matches(|c| c == ',' || c == ')' || c == '(');
    if tok.is_empty() {
        None
    } else {
        Some(tok.to_string())
    }
}

fn code_from_outfit_var(var_l: &str) -> Option<String> {
    // vandtop / vand_top / tobinbottom / tobin_pose
    let stem = var_l
        .trim_end_matches("top")
        .trim_end_matches("bottom")
        .trim_end_matches("pose")
        .trim_end_matches('_');
    if stem.is_empty() || stem.len() > 8 {
        return None;
    }
    Some(normalize_key(stem))
}

fn strip_outfit_value(v: &str) -> String {
    v.split('_')
        .filter(|p| !matches!(*p, "noshoes" | "shoes" | "apron" | "l" | "r"))
        .collect::<Vec<_>>()
        .join("_")
}

fn parse_show_statement(trimmed: &str) -> Option<(String, Vec<String>)> {
    if !trimmed.starts_with("show ") {
        return None;
    }
    let rest = trimmed.trim_start_matches("show ").trim();
    // skip `show expression` / `show screen` / `show layer`
    let first = rest.split_whitespace().next()?.to_ascii_lowercase();
    if matches!(
        first.as_str(),
        "expression" | "screen" | "layer" | "onlayer" | "scene"
    ) {
        return None;
    }
    let mut parts = Vec::new();
    for tok in rest.split_whitespace() {
        let t = tok.trim_matches(|c| c == ':' || c == ',');
        if t.is_empty() || t.starts_with('#') {
            break;
        }
        let tl = t.to_ascii_lowercase();
        if matches!(
            tl.as_str(),
            "at" | "with" | "as" | "onlayer" | "zorder" | "behind" | "behind:"
        ) {
            break;
        }
        parts.push(tl);
    }
    if parts.is_empty() {
        return None;
    }
    let tag = parts.remove(0);
    Some((tag, parts))
}

/// Words that garment files use, tried in this order when reading history names none.
const TOPS: &[&str] = &["casual", "tshirt", "shirt", "tee", "polo", "tank", "blouse", "sweater", "hoodie", "uniform", "dress"];
const BOTTOMS: &[&str] = &["casual", "shorts", "slacks", "pants", "jeans", "capris", "skirt", "uniform"];

/// Pick art file paths (absolute/virtual) that best match a preferred look, from a folder per
/// character that holds `base/`, `face/` and optionally `clothes/` and `other/`.
pub fn pick_layer_paths(
    candidates: &[(String, String)], // (rel_lower, absolute_path)
    keys: &[&str],
    bag: &AppearanceBag,
) -> Vec<String> {
    let stems: Vec<_> = candidates
        .iter()
        .filter_map(|(rel, path)| Some((rel.rsplit_once('.')?.0, path)))
        .collect();
    let folders: Vec<&str> = stems
        .iter()
        .filter_map(|(stem, _)| stem.rsplit_once("/base/")?.0.rsplit('/').next())
        .collect();
    let Some(code) = keys.iter().find_map(|key| cast_code_for(folders.iter().copied(), key)) else {
        return vec![];
    };
    let expr = bag.preferred_expression().unwrap_or("smile");
    let top = bag.preferred_top().unwrap_or("");
    let bottom = bag.preferred_bottom().unwrap_or("");

    // Stay in one sprite tree. Exact stems keep eyes, trim and other
    // similarly named overlays from standing in for a whole head or garment.
    let Some((root, pose, body, facing)) = [bag.preferred_pose(), Some("relaxed"), Some("standing"), Some("default"), None]
        .into_iter()
        .find_map(|wanted| {
            ["_r", "", "_l"].into_iter().find_map(|side| {
                let folder = format!("/{code}/base/");
                stems.iter().find_map(|(stem, path)| {
                    let (root, file) = stem.split_once(&folder)?;
                    let pose = file.strip_suffix(side)?.strip_suffix("_base")?;
                    wanted.is_none_or(|wanted| wanted == pose).then_some((root, pose, *path, side))
                })
            })
        })
    else {
        return vec![];
    };
    let prefix = format!("{root}/{code}/");
    let parts: HashMap<_, _> = stems
        .iter()
        .filter_map(|(stem, path)| Some((stem.strip_prefix(&prefix)?, *path)))
        .collect();
    let find = |stem: &str| {
        [facing, ""].into_iter().find_map(|side| {
            ["", "_base"].into_iter().find_map(|suffix| {
                parts.get(format!("{stem}{suffix}{side}").as_str()).copied()
            })
        })
    };
    let Some((face, emotion)) = [expr, "smile", "neutral", "normal", "default", "happy"].into_iter().find_map(|emotion| {
        ["face/head", "face/face", "expression/head", "expressions/head"].iter().find_map(|kind| {
            find(&format!("{kind}_{emotion}")).map(|path| (path, emotion))
        })
    }) else { return vec![] };
    let garment = |slot: &str, preferred: &str, defaults: &[&str]| {
        preferred.split('_').take(1).chain(defaults.iter().copied())
            .filter(|item| !item.is_empty())
            .find_map(|item| find(&format!("clothes/{pose}_{slot}_{item}")))
    };
    let top = garment("top", top, TOPS);
    let bottom = garment("bottom", bottom, BOTTOMS);
    if (top.is_none() && parts.keys().any(|key| key.contains("_top_")))
        || (bottom.is_none() && parts.keys().any(|key| key.contains("_bottom_"))) {
        return vec![];
    }
    let hair = |side: &str| find(&format!("other/face_{emotion}_hair_{side}"))
        .or_else(|| find(&format!("other/face_smile_hair_{side}")));
    [hair("back"), Some(body), bottom, top, Some(face), hair("front")]
        .into_iter().flatten().cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modular_look_requires_a_complete_face_and_orders_hair() {
        let mut parts: Vec<_> = ["base/standing_base_r", "face/head_smile_eyes_r",
            "clothes/standing_bottom_shorts_detail_r", "clothes/standing_bottom_shorts_r",
            "clothes/standing_top_sweater_r", "other/face_smile_hair_back_r",
            "other/face_smile_hair_front_r"].into_iter()
            .map(|part| (format!("/art/character/abc/{part}.png"), part.to_owned())).collect();
        let bag = AppearanceBag::default();
        assert!(pick_layer_paths(&parts, &["abc"], &bag).is_empty());
        parts.push(("/art/character/abc/face/face_smile_r.png".into(), "face".into()));
        let want = [
            "other/face_smile_hair_back_r", "base/standing_base_r",
            "clothes/standing_bottom_shorts_r", "clothes/standing_top_sweater_r",
            "face", "other/face_smile_hair_front_r"];
        assert_eq!(pick_layer_paths(&parts, &["abc"], &bag), want);
        // A name that the folder abbreviates finds it too.
        assert_eq!(pick_layer_paths(&parts, &["Abcline Reed"], &bag), want);
        assert!(pick_layer_paths(&parts, &["Abcdefghij"], &bag).is_empty());
    }

    #[test]
    fn a_pose_with_any_name_can_be_layered() {
        let parts: Vec<_> = ["base/waving_base", "face/head_neutral"].into_iter()
            .map(|part| (format!("/images/characters/nell/{part}.png"), part.to_owned())).collect();
        assert_eq!(pick_layer_paths(&parts, &["nell"], &AppearanceBag::default()), ["base/waving_base", "face/head_neutral"]);
    }

    #[test]
    fn scores_outfit_variables_under_seen_labels() {
        let script = r#"
label day1_intro:
    $ vand_pose = 'leaning'
    $ vandtop = 'shirt'

label day7_vand:
    $ vand_pose = 'standing'
    $ vandtop = 'sweater_green'
    $ vandtop = 'sweater_green'
    show vand smile
"#;
        let mut seen = progress::SeenLabels::default();
        seen.names.insert("day7_vand".into());
        let mut index = AppearanceIndex::default();
        scan_script(script, Some(&seen), &mut index);
        let bag = index.for_character(&["Vandrel"]).expect("vand bag");
        assert_eq!(bag.preferred_pose(), Some("standing"));
        assert_eq!(bag.preferred_top(), Some("sweater_green"));
        assert_eq!(bag.preferred_expression(), Some("smile"));
        // day1 was unseen — leaning/shirt must not win
        assert_ne!(bag.preferred_pose(), Some("leaning"));
    }

    #[test]
    fn scores_show_attrs_for_layered_tags() {
        let script = r#"
label meet:
    show friend body cozy calm
    show friend body cozy calm
    show friend body nice sad
"#;
        let mut index = AppearanceIndex::default();
        scan_script(script, None, &mut index);
        let bag = index.for_character(&["friend"]).expect("friend");
        assert_eq!(bag.preferred_show_combo(), Some("body cozy calm"));
    }

    #[test]
    fn records_pose_first_appearance_by_story_beat() {
        let script = r#"
label day1_intro:
    $ vand_pose = 'leaning'
label day7_vand:
    $ vand_pose = 'standing'
label day22_vand:
    $ vand_pose = 'kneeling'
label epilogue_vand:
    $ vand_pose = 'standing'
"#;
        let mut index = AppearanceIndex::default();
        scan_script(script, None, &mut index);
        let bag = index.get("vand").expect("vand");
        assert_eq!(bag.pose_first.get("leaning"), Some(&1));
        assert_eq!(bag.pose_first.get("standing"), Some(&7));
        assert_eq!(bag.pose_first.get("kneeling"), Some(&22));
        let order = bag.poses_in_story_order();
        assert_eq!(order[0].0, "leaning");
        assert_eq!(order[1].0, "standing");
        assert_eq!(order[2].0, "kneeling");
    }

    #[test]
    fn story_beat_parses_day_and_epilogue() {
        assert_eq!(story_beat("Day12_Meeting", 3), 12);
        assert_eq!(story_beat("d7meeting", 1), 7);
        assert!(story_beat("epilogue_meeting", 9) >= 9000);
    }
}

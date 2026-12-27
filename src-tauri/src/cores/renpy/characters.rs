//! Ren'Py character definition parser and dossier extractor.
//!
//! Scans Ren'Py script files (`.rpy`) for character declarations (`define c = Character(...)`)
//! and associates them with available sprite artwork.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::cores::renpy::title::renpy_game_roots;
use crate::cores::SaveCtx;
use crate::game_files::GameFiles;
use crate::db::GameCharacter;

#[derive(Debug, Clone)]
pub struct ExtractedCharacter {
    pub var_name: String,
    pub name: String,
    pub role: String,
    pub color: Option<String>,
    pub image_tag: Option<String>,
    pub window_bg: Option<String>,
    pub sprite_path: Option<String>,
    pub sort_key: usize,
    pub aliases: Option<String>,
    pub revealed_name: Option<String>,
    pub is_met: bool,
    pub met_source: Option<String>,
    pub line_count: usize,
}

/// The game's own story scripts (`.rpy`), skipping the engine's common files, translations
/// and VNCove's injected helpers. Returns the script roots that were searched alongside the
/// file contents. Shared by the character scan and the script length estimate.
pub(crate) fn read_story_scripts(game_path: &Path) -> (Vec<PathBuf>, Vec<String>) {
    read_scripts_reporting(game_path, &|_, _, _| {}, None)
}

/// The story scripts, and the menus of their compiled copies.
pub(super) fn read_story_scripts_and_menus(game_path: &Path) -> (Vec<String>, super::progress::CompiledMenus) {
    let mut compiled = super::progress::ReadDialogue::listing_menus();
    let (_, scripts) = read_scripts_reporting(game_path, &|_, _, _| {}, Some(&mut compiled));
    (scripts, compiled.into_menus())
}

fn read_scripts_reporting(game_path: &Path, report: &dyn Fn(&str, usize, usize), mut dialogue: Option<&mut super::progress::ReadDialogue>) -> (Vec<PathBuf>, Vec<String>) {
    let files = GameFiles::title(game_path);
    let mut roots = renpy_game_roots(game_path);
    if roots.is_empty() && files.is_dir(game_path) {
        roots.push(game_path.to_path_buf());
    }

    let mut script_contents: Vec<String> = Vec::new();

    for root in &roots {
        // Readable scripts first. A compiled script (`.rpyc`) or an archived one only counts
        // when there is no readable script at the same place, so nothing is read twice.
        let mut have: HashSet<String> = HashSet::new();
        let mut compiled: Vec<(String, PathBuf)> = Vec::new();
        let mut archives: Vec<PathBuf> = Vec::new();
        for entry in files
            .walk(root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(7))
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase());
            let rel = path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
            let rel_lower = rel.to_lowercase();
            match ext.as_deref() {
                Some("rpa") => {
                    archives.push(path.to_path_buf());
                    continue;
                }
                Some("rpy") | Some("rpyc") => {}
                _ => continue,
            }
            if super::compiled::is_skipped_script(&rel_lower) || rel_lower.contains("/renpy/") {
                continue;
            }
            let stem = script_stem(&rel_lower);
            if ext.as_deref() == Some("rpyc") {
                compiled.push((stem, path.to_path_buf()));
                continue;
            }
            if let Ok(content) = files.read_to_string(path) {
                have.insert(stem);
                script_contents.push(content);
            }
        }
        // A readable copy supplies the text, but only the compiled counterpart
        // carries persistent statement IDs. Inspect each counterpart once.
        let mut needs_ids = if dialogue.as_ref().is_some_and(|d| d.wants_compiled()) {
            have.clone()
        } else {
            HashSet::new()
        };
        let total = compiled.len();
        for (index, (stem, path)) in compiled.into_iter().enumerate() {
            if index % (total / 100).max(1) == 0 {
                report("Reading compiled scripts", index, total);
            }
            if have.contains(&stem) {
                if needs_ids.contains(&stem) {
                    if let Some(nodes) = files.read(&path).ok().and_then(|b| super::compiled::script_nodes(&b)) {
                        if let Some(history) = dialogue.as_deref_mut() { history.collect(&nodes); }
                        needs_ids.remove(&stem);
                    }
                }
                continue;
            }
            if let Some(source) = files.read(&path).ok().and_then(|b| super::compiled::decode_script(&b, dialogue.as_deref_mut())) {
                have.insert(stem);
                script_contents.push(source);
            }
        }
        // Archives hold paths relative to the game folder; prefer a readable copy inside.
        archives.sort();
        for archive in archives {
            let mut entries = super::compiled::rpa_scripts(&files, &archive);
            entries.sort_by_key(|(name, _)| !name.to_lowercase().ends_with(".rpy"));
            let total = entries.len();
            for (index, (name, bytes)) in entries.into_iter().enumerate() {
                if index % (total / 100).max(1) == 0 {
                    report("Reading archived scripts", index, total);
                }
                let stem = script_stem(&name.to_lowercase());
                let readable = name.to_lowercase().ends_with(".rpy");
                if have.contains(&stem) {
                    if !readable && needs_ids.contains(&stem) {
                        if let Some(nodes) = super::compiled::script_nodes(&bytes) {
                            if let Some(history) = dialogue.as_deref_mut() { history.collect(&nodes); }
                            needs_ids.remove(&stem);
                        }
                    }
                    continue;
                }
                let source = if readable {
                    if dialogue.as_ref().is_some_and(|d| d.wants_compiled()) {
                        needs_ids.insert(stem.clone());
                    }
                    String::from_utf8(bytes).ok()
                } else {
                    super::compiled::decode_script(&bytes, dialogue.as_deref_mut())
                };
                if let Some(source) = source {
                    have.insert(stem);
                    script_contents.push(source);
                }
            }
        }
    }

    (roots, script_contents)
}

/// `scripts/day1.rpyc` and `game/scripts/day1.rpy` name the same script.
fn script_stem(rel_lower: &str) -> String {
    let rel = rel_lower.trim_start_matches("game/");
    rel.strip_suffix(".rpyc").or_else(|| rel.strip_suffix(".rpy")).unwrap_or(rel).to_string()
}

/// Extract character records from Ren'Py game files, without a sandbox or host saves.
#[cfg(test)]
pub fn extract_characters(game_path: &Path, game_id: &str) -> Vec<GameCharacter> {
    let ctx = SaveCtx { game_id, game_path, sandboxed: true, app_data: None };
    extract_characters_with(&ctx, &[], None)
}

/// Extract character records from Ren'Py game files. Also searches `extra_image_roots` (e.g. the Art Shelf's
/// extracted gallery) for portraits. With a `portrait_cache` folder, sprites packed in the
/// game's `.rpa` archives are searched too, and only the chosen portraits are copied there.
pub fn extract_characters_with(
    ctx: &SaveCtx<'_>,
    extra_image_roots: &[PathBuf],
    portrait_cache: Option<&Path>,
) -> Vec<GameCharacter> {
    extract_with_progress(ctx, extra_image_roots, portrait_cache, &|_, _, _| {}, false).characters
}

pub(super) fn extract_with_progress(
    ctx: &SaveCtx<'_>,
    extra_image_roots: &[PathBuf],
    portrait_cache: Option<&Path>,
    report: &dyn Fn(&str, usize, usize),
    estimate_length: bool,
) -> super::super::CharacterScan {
    let SaveCtx { game_path, game_id, .. } = *ctx;
    // The game's own files, and VNCove's folders for its art and portraits.
    let files = &extra_image_roots.iter().map(PathBuf::as_path).chain(portrait_cache)
        .fold(GameFiles::title(game_path), GameFiles::and);
    report("Reading scripts and archives", 0, 0);
    let mut default_vars: HashMap<String, String> = HashMap::new();
    let mut input_defaults: HashMap<String, String> = HashMap::new();
    let mut raw_characters: Vec<ExtractedCharacter> = Vec::new();
    let mut dialogue = super::progress::ReadDialogue::load(ctx);
    let (roots, script_contents) = read_scripts_reporting(game_path, report, Some(&mut dialogue));
    report("Reading character definitions", 0, 0);
    let mut order_idx: usize = 0;

    for content in &script_contents {
        scan_script_context(content, &mut default_vars, &mut input_defaults);
    }

    report("Reading sprite definitions", 0, 0);
    let mut definitions = super::image_defs::Definitions::default();
    for content in &script_contents {
        definitions.scan(content);
    }
    report("Checking saved scenes", 0, 0);
    let saved = super::saved_scene::latest(ctx);
    let mut portrait_info = HashMap::new();

    for content in &script_contents {
        parse_characters_from_source(
            content,
            &default_vars,
            &mut raw_characters,
            &mut order_idx,
            &definitions,
        );
    }

    if raw_characters.is_empty() {
        return Default::default();
    }

    // A `default player_name = "Robin"` names the protagonist even without a renpy.input prompt.
    if !input_defaults.contains_key("player_name") {
        let looks_like_name = |v: &str| {
            !v.is_empty()
                && v.len() <= 32
                && !matches!(v, "None" | "True" | "False" | "name" | "Name" | "player" | "Player")
                && v.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '-' || c == '\'')
        };
        for key in ["player_name", "mc_name", "mc", "player"] {
            if let Some(v) = default_vars.get(key).filter(|v| looks_like_name(v)) {
                input_defaults.insert("player_name".to_string(), v.clone());
                break;
            }
        }
    }

    report("Counting dialogue", 0, 0);
    // Entering a label does not mean the reader traversed every branch in it.
    // Script dialogue establishes cast size and roles only.
    count_script_dialogue_lines(&script_contents, &mut raw_characters);

    report("Checking reading progress", 0, 0);
    let tracked = detect_met_characters(ctx, &mut raw_characters, report, &dialogue);
    let mut final_characters = merge_and_filter_characters(raw_characters, &input_defaults);

    // Fold alternate chat speakers after save detection so either variable counts as met.
    let mut absorbed = HashSet::new();
    for i in 0..final_characters.len() {
        let chat = &final_characters[i];
        let Some(base) = chat_base(&chat.name, &chat.var_name, chat.line_count == 0) else { continue };
        let mut candidates = final_characters.iter().enumerate().filter(|(_, person)| {
            portrait_name(&person.name, &person.var_name).eq_ignore_ascii_case(base)
        });
        if let Some((target, _)) = candidates.next() {
            if candidates.next().is_none() {
                final_characters[target].line_count += final_characters[i].line_count;
                final_characters[target].is_met |= final_characters[i].is_met;
                if final_characters[target].met_source.is_none() {
                    final_characters[target].met_source = final_characters[i].met_source.clone();
                }
                absorbed.insert(i);
            }
        }
    }
    final_characters = final_characters.into_iter().enumerate()
        .filter_map(|(i, c)| (!absorbed.contains(&i)).then_some(c)).collect();

    // A defined speaker with a sliver of the dialogue is a bit part, not main cast.
    let top_lines = final_characters
        .iter()
        .filter(|c| c.role != "protagonist")
        .map(|c| c.line_count)
        .max()
        .unwrap_or(0);
    if top_lines >= 50 {
        for c in final_characters.iter_mut() {
            if c.role == "main" && c.line_count * 100 < top_lines * 3 {
                c.role = "side".to_string();
            }
        }
    }

    // Default order: story role (protagonist → main → supporting), then most dialogue, then name.
    let role_rank = |role: &str| match role {
        "protagonist" => 0,
        "main" => 1,
        "side" => 2,
        _ => 3,
    };
    final_characters.sort_by(|a, b| {
        role_rank(&a.role)
            .cmp(&role_rank(&b.role))
            .then_with(|| b.line_count.cmp(&a.line_count))
            .then_with(|| a.name.cmp(&b.name))
    });

    report("Indexing artwork", 0, 0);
    // Index candidate portrait images once instead of re-walking the tree per character.
    let mut image_roots: Vec<PathBuf> = roots.clone();
    for extra in extra_image_roots {
        if files.is_dir(extra) {
            image_roots.push(extra.clone());
        }
    }
    // Index extra trees once from their root. Re-indexing a gallery as a
    // standalone root strips the directory name used by the portrait filter.
    let mut image_index = build_image_index(files, &image_roots);
    for extra in extra_image_roots {
        image_roots.extend(files.items(extra).iter().filter(|item| item.is_dir()).map(|item| item.path()));
    }
    if portrait_cache.is_some() {
        image_index.extend(build_archive_image_index(files, &roots, &image_index));
    }

    // Ren'Py auto-images use the path without the extension, with spaces for slashes.
    let mut by_path = HashMap::new();
    for entry in &image_index {
        let rel = entry.rel_lower.trim_start_matches('/');
        by_path.insert(rel, &entry.path);
        if let Some(short) = rel.strip_prefix("images/") {
            by_path.insert(short, &entry.path);
        }
    }
    let resolve = |rel: &str| {
        let path = rel.to_lowercase().replace('\\', "/");
        if path.contains(':') && !path.starts_with("auto:") || path.split('/').any(|part| part == "..") {
            return None;
        }
        let key = path.trim_start_matches('/');
        if let Some(name) = key.strip_prefix("auto:") {
            let stem = name.replace(' ', "/");
            return ["png", "webp", "jpg", "jpeg"].iter()
                .find_map(|ext| by_path.get(format!("{stem}.{ext}").as_str()).map(|p| (*p).clone()));
        }
        by_path.get(key).map(|p| (*p).clone()).or_else(|| resolve_layer_path(files, &image_roots, rel))
    };

    // Track claimed sprite paths to avoid duplicate assignments
    let mut claimed_sprites: HashSet<String> = HashSet::new();

    // What the reader has actually seen: most common pose / outfit / expression per cast.
    report("Matching outfits to reading history", 0, 0);
    let appearance = super::appearance::scan_appearance_usage(ctx, &script_contents);
    let appearance_candidates: Vec<(String, String)> = image_index
        .iter()
        .map(|e| {
            (
                e.rel_lower.clone(),
                e.path.to_string_lossy().into_owned(),
            )
        })
        .collect();

    // Locate portraits for characters:
    // 1. Native definitions with saved, seen or default attributes
    // 2. Most-used assembled look from labels the reader has visited
    // 3. Asset directory search with part-penalty and auto-compositing
    let mut tags = HashSet::new();
    let mut shared_tags = HashSet::new();
    for tag in final_characters.iter().filter_map(|person| person.image_tag.as_deref()) {
        let key = normalize_latin(tag);
        if !tags.insert(key.clone()) {
            shared_tags.insert(key);
        }
    }
    let total = final_characters.len();
    report("Matching portraits", 0, total);
    for (index, char_info) in final_characters.iter_mut().enumerate() {
        let mut assigned_sprite: Option<String> = None;
        let tag = char_info.image_tag.as_deref().filter(|tag| !shared_tags.contains(&normalize_latin(tag)));
        let name = portrait_name(&char_info.name, &char_info.var_name);

        let player_tag = input_defaults.get("player_name")
            .filter(|_| char_info.role == "protagonist")
            .map(String::as_str).unwrap_or("");
        let lookup_keys = [
            tag.unwrap_or(""),
            &char_info.var_name,
            name,
            player_tag,
        ];

        // Try complete native appearances in priority order across all identity keys.
        'priority: for source in ["Latest save", "Reading history", "Game default"] {
            for key in lookup_keys.iter().filter(|key| !key.is_empty()) {
                let key = key.to_lowercase();
                let attrs = match source {
                    "Latest save" => match saved.get(&key) {
                        Some(attrs) => attrs.clone(),
                        None => continue,
                    },
                    "Reading history" => match appearance.get(&key).and_then(|bag| bag.preferred_show_combo()) {
                        Some(combo) => combo.split_whitespace().map(String::from).collect(),
                        None => continue,
                    },
                    _ => vec![],
                };
                let Some(plan) = definitions.plan(&key, &attrs) else { continue };
                let Some(paths) = plan.paths.iter().map(|rel| resolve(rel)).collect::<Option<Vec<_>>>() else { continue };
                let resolved: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
                let mut info = format!("Appearance: {source}");
                if resolved.len() > 1 || plan.mirror || plan.size.is_some() || plan.offsets != [(0,0)] {
                    let layout = serde_json::json!({"size":plan.size, "offsets":plan.offsets, "mirror":plan.mirror});
                    info.push_str(&format!(" | SpriteLayout: {layout}"));
                }
                assigned_sprite = Some(if resolved.len() == 1 {
                    resolved[0].to_string()
                } else {
                    format!("composite:{}", resolved.join("|"))
                });
                portrait_info.insert(char_info.sort_key, info);
                break 'priority;
            }
        }

        // A named portrait is already painted and tinted by the game. Prefer it
        // to guessing layers for dynamic outfits when native resolution failed.
        if assigned_sprite.is_none() && name.len() >= 3 {
            let suffix = format!("/portrait/{}_a", name.to_lowercase());
            assigned_sprite = appearance_candidates.iter().find(|(rel, path)| {
                in_character_folder(rel) && !claimed_sprites.contains(path)
                    && rel.rsplit_once('.').is_some_and(|(stem, _)| stem.replace("/portraits/", "/portrait/").ends_with(&suffix))
            }).map(|(_, path)| path.clone());
        }

        // 2. Assembled look the reader has seen most, from layered sprite folders
        if assigned_sprite.is_none() && !name.contains("'s ") && !name.contains("’s ") {
            if let Some(bag) = appearance.for_character(&lookup_keys) {
                let layers = super::appearance::pick_layer_paths(&appearance_candidates, &lookup_keys, bag);
                if layers.len() >= 2 {
                    let spec = format!("composite:{}", layers.join("|"));
                    if !claimed_sprites.contains(&spec) {
                        assigned_sprite = Some(spec);
                    }
                }
            }
        }

        // 3. Fallback to asset search with part-penalty and auto-compositing
        if assigned_sprite.is_none() {
            let mut hints = Vec::new();
            if let Some(bg) = &char_info.window_bg {
                let bg_clean = bg.trim_end_matches("_border").trim_end_matches(".png");
                if bg_clean != "narrator" && !bg_clean.is_empty() {
                    hints.push(bg_clean.to_string());
                }
            }
            if let Some(revealed) = &char_info.revealed_name {
                hints.push(revealed.clone());
            }
            if char_info.role == "protagonist" && char_info.name == "Protagonist" {
                if let Some(prot_name) = input_defaults.get("player_name").or_else(|| input_defaults.get("mc")) {
                    hints.push(prot_name.clone());
                }
            }

            assigned_sprite = find_portrait(files, &image_index, name, tag, &char_info.var_name, &hints, &claimed_sprites);
        }

        if let Some(sprite) = assigned_sprite.as_deref().filter(|s| !s.starts_with("composite:")) {
            assigned_sprite = complete_npc_portrait(sprite, &appearance_candidates);
        }
        if let Some(sprite) = assigned_sprite {
            claimed_sprites.insert(sprite.clone());
            // Archive sprites (and each plate of a composite) are copied out once for the dossier.
            let sprite = materialize_sprite_spec(files, portrait_cache, &image_index, &sprite);
            char_info.sprite_path = sprite;
        }
        if (index + 1) % (total / 100).max(1) == 0 || index + 1 == total {
            report("Matching portraits", index + 1, total);
        }
    }

    // Convert into db::GameCharacter objects
    let mut used_slugs: HashSet<String> = HashSet::new();
    let results: Vec<GameCharacter> = final_characters
        .into_iter()
        .enumerate()
        .map(|(idx, c)| {
            let mut meta_parts = Vec::new();
            if c.line_count > 0 {
                meta_parts.push(format!("Lines: {}", c.line_count));
            }
            meta_parts.push(format!("Ren'Py var: {}", c.var_name));
            if let Some(col) = &c.color {
                meta_parts.push(format!("Color: {}", col));
            }
            // Reading-preferred wardrobe tokens so the Art Shelf can rank assembled looks
            // even when the portrait itself is still a single finished bust.
            let look_keys = [
                c.image_tag.as_deref().filter(|t| !shared_tags.contains(&normalize_latin(t))).unwrap_or(""),
                c.var_name.as_str(),
                c.name.as_str(),
            ];
            if let Some(bag) = appearance.for_character(&look_keys)
                .filter(|_| !c.name.contains("'s ") && !c.name.contains("’s ")) {
                let mut bits = Vec::new();
                if let Some(p) = bag.preferred_pose() {
                    bits.push(p.to_string());
                }
                if let Some(t) = bag.preferred_top() {
                    bits.push(t.to_string());
                }
                if let Some(b) = bag.preferred_bottom() {
                    bits.push(b.to_string());
                }
                if let Some(e) = bag.preferred_expression() {
                    bits.push(e.to_string());
                }
                if !bits.is_empty() {
                    meta_parts.push(format!("Look: {}", bits.join("/")));
                }
                // Chronology for Art Shelf: pose=dayBeat, earliest first (start → end).
                let order = bag.poses_in_story_order();
                if !order.is_empty() {
                    let encoded = order
                        .iter()
                        .map(|(pose, beat)| format!("{pose}:{beat}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    meta_parts.push(format!("LooksOrder: {encoded}"));
                }
            }
            if let Some(info) = portrait_info.remove(&c.sort_key).filter(|_| c.sprite_path.is_some()) {
                meta_parts.push(info);
            }
            if let Some(ref src) = c.met_source {
                meta_parts.push(format!("Met: {}", src));
            }
            if tracked {
                meta_parts.push("Progress: Save dialogue".into());
            }
            let notes = Some(meta_parts.join(" | "));

            let description = match c.role.as_str() {
                "protagonist" => {
                    if c.line_count > 0 {
                        Some(format!("Protagonist and viewpoint character in the story ({} spoken lines).", c.line_count))
                    } else {
                        Some("Protagonist and viewpoint character in the story.".to_string())
                    }
                }
                "primary" | "main" => {
                    if c.line_count > 0 {
                        Some(format!("Featured cast member with {} spoken dialogue lines.", c.line_count))
                    } else {
                        Some("Featured cast member in the visual novel.".to_string())
                    }
                }
                _ => {
                    if c.line_count > 0 {
                        Some(format!("Supporting cast member with {} spoken dialogue lines.", c.line_count))
                    } else {
                        Some("Supporting cast member in the visual novel.".to_string())
                    }
                }
            };

            let slug = c.name
                .to_lowercase()
                .chars()
                .filter(|ch| ch.is_alphanumeric() || *ch == '_')
                .collect::<String>();
            let base_slug = if slug.is_empty() { format!("char-{}", idx) } else { slug };
            // Two names can reduce to the same slug ("Mr. A" / "Mra"); ids must stay unique.
            let mut safe_slug = base_slug.clone();
            let mut n = 2;
            while !used_slugs.insert(safe_slug.clone()) {
                safe_slug = format!("{base_slug}-{n}");
                n += 1;
            }

            GameCharacter {
                id: format!("{}-local-{}", game_id, safe_slug),
                game_id: game_id.to_string(),
                vndb_id: None,
                name: portrait_name(&c.name, &c.var_name).to_string(),
                original_name: None,
                role: c.role,
                voice_actor: None,
                description,
                image_url: c.sprite_path,
                blood_type: None,
                height: None,
                spoiler_level: 0,
                notes,
                sort_order: idx as i64,
                aliases: c.aliases,
                revealed_name: c.revealed_name,
                is_met: c.is_met,
                user_notes: None,
                pinned_save_id: None,
            }
        })
        .collect();

    // Reuse the decoded sources instead of opening every compiled script again.
    let script_length = if estimate_length {
        report("Estimating reading time", 0, 0);
        super::length::estimate_from_sources(&script_contents)
    } else {
        None
    };
    super::super::CharacterScan { characters: results, script_length }
}

fn parse_characters_from_source(
    content: &str,
    default_vars: &HashMap<String, String>,
    out: &mut Vec<ExtractedCharacter>,
    order_idx: &mut usize,
    definitions: &super::image_defs::Definitions,
) {
    let lines: Vec<&str> = content.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        i += 1;
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }

        // Definitions often wrap their keyword arguments over several lines; join them so
        // `color=` / `image=` on later lines are not lost.
        let mut joined: Option<String> = None;
        if trimmed.contains("Character(") && paren_depth(trimmed) > 0 {
            let mut buf = trimmed.to_string();
            let mut extra = 0;
            while i < lines.len() && extra < 16 && paren_depth(&buf) > 0 {
                buf.push(' ');
                buf.push_str(lines[i].trim());
                i += 1;
                extra += 1;
            }
            joined = Some(buf);
        }
        let trimmed = joined.as_deref().unwrap_or(trimmed);

        // Look for `define ... = Character(...)` or `$ ... = Character(...)` or `default ... = Character(...)`
        let s = trimmed
            .trim_start_matches("define")
            .trim_start_matches("default")
            .trim_start_matches('$')
            .trim();

        let (var_name, after_eq) = match s.split_once('=') {
            Some((v, a)) => (v.trim(), a.trim()),
            None => continue,
        };

        // `define character.e = Character(...)` declares `e` in the character namespace.
        let var_name = var_name.strip_prefix("character.").unwrap_or(var_name);

        if !is_valid_ident(var_name) {
            continue;
        }

        let is_dynamic = after_eq.starts_with("DynamicCharacter(");
        let is_char_call = is_dynamic
            || after_eq.starts_with("Character(")
            || after_eq.starts_with("ADVCharacter(")
            || after_eq.starts_with("NVLCharacter(");

        if !is_char_call {
            continue;
        }

        let paren_open = match after_eq.find('(') {
            Some(i) => i,
            None => continue,
        };
        let inner = &after_eq[paren_open + 1..];

        // Parse arguments inside `(...)`
        let (first_arg, kwargs) = parse_call_args(inner);

        // `Character(player_name, ...)`: the name is a variable, not a quoted literal.
        let inner_start = inner.trim_start();
        let bare_name = !inner_start.starts_with(['"', '\'']) && !inner_start.starts_with("_(") && !inner_start.starts_with("__(");
        let raw_name = match first_arg {
            // DynamicCharacter("player_name") names a variable, not a literal.
            Some(name_str) if is_dynamic && is_valid_ident(&name_str) => format!("[{name_str}]"),
            Some(name_str) if bare_name && name_str != "None" => {
                if is_player_name_var(&name_str) {
                    "Protagonist".to_string()
                } else if let Some(v) = default_vars.get(&name_str).filter(|v| !v.is_empty() && *v != "None" && *v != "???") {
                    v.clone()
                } else {
                    // An unresolved variable (`persistent.nickname`) is not a name to show.
                    continue;
                }
            }
            Some(name_str) => name_str,
            None => continue,
        };

        // Older two-window games draw the speaker name as part of the frame.
        // Require a matching declared sprite so generic UI styles never become cast.
        let mut clean_name = sanitize_character_name(&raw_name, var_name, default_vars);
        if clean_name.is_empty() && raw_name.trim().is_empty() {
            if let Some(tag) = kwargs.get("show_who_window_style")
                .and_then(|style| style.strip_prefix("say_"))
                .filter(|tag| tag.len() >= 2 && tag.chars().all(|c| c.is_ascii_alphabetic()))
                .filter(|tag| definitions.plan(tag, &[]).is_some())
            {
                clean_name = tag.to_owned();
                clean_name[..1].make_ascii_uppercase();
            }
        }
        if clean_name.is_empty() {
            continue;
        }

        if is_ignored_character(var_name, &clean_name) {
            continue;
        }

        let color = kwargs.get("who_color").or_else(|| kwargs.get("color")).cloned();
        // Older games name the speaker's side portrait with `show_side_image=` instead.
        let image_tag = kwargs.get("image").or_else(|| kwargs.get("show_side_image")).cloned();
        let window_bg = kwargs.get("window_background").cloned();

        let var_lower = var_name.to_lowercase();
        let name_lower = clean_name.to_lowercase();
        let _what_prefix = kwargs.get("what_prefix").map(|s| s.as_str()).unwrap_or("");

        let is_protagonist = var_lower == "mc"
            || var_lower == "player"
            || var_lower == "protag"
            || var_lower == "y"
            || var_lower == "you"
            || clean_name == "Protagonist"
            || name_lower.contains("protagonist")
            || name_lower == "you";

        let is_side = is_generic_npc_name(&clean_name);

        let role = if is_protagonist {
            "protagonist".to_string()
        } else if is_side {
            "side".to_string()
        } else {
            "main".to_string()
        };

        out.push(ExtractedCharacter {
            var_name: var_name.to_string(),
            name: clean_name,
            role,
            color,
            image_tag,
            window_bg,
            sprite_path: None,
            sort_key: *order_idx,
            aliases: None,
            revealed_name: None,
            is_met: is_protagonist,
            met_source: None,
            line_count: 0,
        });
        *order_idx += 1;
    }
}

/// Net count of unclosed `(` in a line, ignoring parentheses inside string literals.
fn paren_depth(s: &str) -> i32 {
    let mut depth = 0;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for c in s.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match (in_quote, c) {
            (_, '\\') => escaped = true,
            (Some(q), _) if c == q => in_quote = None,
            (Some(_), _) => {}
            (None, '"') | (None, '\'') => in_quote = Some(c),
            (None, '(') => depth += 1,
            (None, ')') => depth -= 1,
            _ => {}
        }
    }
    depth
}

fn scan_script_context(
    content: &str,
    default_vars: &mut HashMap<String, String>,
    input_defaults: &mut HashMap<String, String>,
) {
    for line in content.lines() {
        let trimmed = line.trim();

        // default var = "value"
        if trimmed.starts_with("default ") {
            let after_def = trimmed.trim_start_matches("default").trim();
            if let Some((v, val)) = after_def.split_once('=') {
                let v = v.trim();
                let val = unquote(val.trim());
                if is_valid_ident(v) {
                    default_vars.insert(v.to_string(), val);
                }
            }
        }

        // renpy.input("...", default="...")
        if trimmed.contains("renpy.input(") && trimmed.contains("default=") {
            let var = trimmed.split_once('=').map(|(lhs, _)| lhs.trim()).unwrap_or("");
            if let Some(pos) = trimmed.find("default=") {
                let after = &trimmed[pos + 8..];
                let val = unquote(after.split_terminator([')', ',', '\n']).next().unwrap_or(""));
                if !val.is_empty() && val != "name" && val != "player" && val != "Lastname" {
                    if var == "player_name" || var == "mc" || var.is_empty() {
                        input_defaults.insert("player_name".to_string(), val.clone());
                        input_defaults.insert("mc".to_string(), val);
                    } else if var == "player_lastname" {
                        input_defaults.insert("player_lastname".to_string(), val);
                    }
                }
            }
        }
    }
}

/// Count dialogue lines spoken by each character across all script contents.
fn count_script_dialogue_lines(
    script_contents: &[String],
    characters: &mut [ExtractedCharacter],
) {
    if characters.is_empty() || script_contents.is_empty() {
        return;
    }

    // Map lowercase speaker keys (var_name, image_tag, clean name) to character indices
    // A variable defined several times (per chapter, or once per textbox position) is still
    // one speaker: each key credits a single definition so lines are not counted repeatedly.
    let mut speaker_map: HashMap<String, usize> = HashMap::new();
    for (idx, c) in characters.iter().enumerate() {
        let mut add_key = |key: &str| {
            let k_low = key.to_lowercase();
            if !k_low.is_empty() {
                speaker_map.entry(k_low).or_insert(idx);
            }
        };

        add_key(&c.var_name);
        if let Some(ref tag) = c.image_tag {
            add_key(tag);
        }
        if !c.name.contains(' ') {
            add_key(&c.name);
        }
    }

    let skip_prefixes = [
        "#", "$", "scene ", "show ", "hide ", "define ", "default ", "init ",
        "label ", "jump ", "call ", "play ", "stop ", "queue ", "pause ",
        "with ", "return", "menu:", "python", "transform ", "screen ",
        "image ", "style ", "window ", "renpy.", "camera ",
    ];

    for content in script_contents {
        for line in content.lines() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() {
                continue;
            }

            let lower = trimmed.to_lowercase();
            if skip_prefixes.iter().any(|p| lower.starts_with(p)) {
                continue;
            }

            // Dialogue lines in Ren'Py contain quotes (" or ')
            if !trimmed.contains('"') && !trimmed.contains('\'') {
                continue;
            }

            let first_token = trimmed.split_whitespace().next().unwrap_or("");
            // `a = "text"` inside a python block is an assignment, not `a` speaking.
            if trimmed[first_token.len()..].trim_start().starts_with('=') {
                continue;
            }
            if first_token.starts_with('"') || first_token.starts_with('\'') {
                let unq = unquote(first_token).to_lowercase();
                if let Some(&i) = speaker_map.get(&unq) {
                    characters[i].line_count += 1;
                }
            } else {
                let token_clean = first_token.to_lowercase();
                if let Some(&i) = speaker_map.get(&token_clean) {
                    characters[i].line_count += 1;
                }
            }
        }
    }
}

/// Every definition that shares one display name, with what each of them declared.
struct NameGroup {
    ch: ExtractedCharacter,
    tags: HashSet<String>,
    bgs: HashSet<String>,
    vars: Vec<String>,
}

/// Merge duplicate characters (e.g. Doc & Thistle, Teacher Vesper & Sr Vesper, You & Protagonist)
fn merge_and_filter_characters(
    raw: Vec<ExtractedCharacter>,
    input_defaults: &HashMap<String, String>,
) -> Vec<ExtractedCharacter> {
    // A textbox shared by many differently named speakers ("left panel", "phone panel") says
    // nothing about who is speaking.
    let mut bg_names: HashMap<String, HashSet<String>> = HashMap::new();
    for c in &raw {
        if let Some(bg) = &c.window_bg {
            bg_names.entry(bg.clone()).or_default().insert(c.name.to_lowercase());
        }
    }

    // Pass 1: one group per display name. Games define a speaker once per textbox position
    // or chapter; those are the same character and never a "reveal".
    let mut groups: Vec<NameGroup> = Vec::new();
    for c in raw {
        if is_ignored_character(&c.var_name, &c.name) {
            continue;
        }
        let tag = c.image_tag.as_ref().map(|t| t.to_lowercase());
        let bg = c
            .window_bg
            .clone()
            .filter(|bg| bg != "narrator_border" && bg_names.get(bg).map_or(0, |n| n.len()) <= 2);
        if let Some(g) = groups.iter_mut().find(|g| g.ch.name.eq_ignore_ascii_case(&c.name)) {
            if g.ch.color.is_none() {
                g.ch.color = c.color.clone();
            }
            if g.ch.image_tag.is_none() {
                g.ch.image_tag = c.image_tag.clone();
            }
            if g.ch.window_bg.is_none() {
                g.ch.window_bg = c.window_bg.clone();
            }
            if c.role == "protagonist" {
                g.ch.role = "protagonist".to_string();
            }
            g.ch.is_met |= c.is_met;
            if g.ch.met_source.is_none() {
                g.ch.met_source = c.met_source.clone();
            }
            g.ch.line_count += c.line_count;
            g.tags.extend(tag);
            g.bgs.extend(bg);
            if !g.vars.contains(&c.var_name) {
                g.vars.push(c.var_name.clone());
            }
        } else {
            groups.push(NameGroup {
                tags: tag.into_iter().collect(),
                bgs: bg.into_iter().collect(),
                vars: vec![c.var_name.clone()],
                ch: c,
            });
        }
    }

    // Pass 2: differently named groups that are one person.
    let mut deduplicated: Vec<NameGroup> = Vec::new();
    for g in groups {
        let c = &g.ch;
        let mut merged = false;
        for eg in &mut deduplicated {
            let existing = &mut eg.ch;

            // Player protagonist merge (e.g. "Protagonist" and "You")
            if (existing.name == "Protagonist" && c.name == "You")
                || (existing.name == "You" && c.name == "Protagonist")
            {
                existing.name = "Protagonist".to_string();
                existing.role = "protagonist".to_string();
                if existing.color.is_none() {
                    existing.color = c.color.clone();
                }
                existing.line_count += c.line_count;
                merged = true;
                break;
            }

            // Same specific non-default name colour
            let same_color = match (&existing.color, &c.color) {
                (Some(c1), Some(c2)) => {
                    let norm1 = c1.trim_start_matches('#').to_lowercase();
                    let norm2 = c2.trim_start_matches('#').to_lowercase();
                    norm1 == norm2 && norm1 != "ffffff" && norm1 != "fff" && norm1 != "000000" && norm1 != "000"
                }
                _ => false,
            };

            // A shared name colour alone is weak (games reuse one colour for many NPCs), so
            // require corroboration: same sprite tag, same (character-specific) textbox,
            // related variable names, or exactly one side being a placeholder intro name
            // ("Doc" → "Thistle").
            let same_tag = !eg.tags.is_disjoint(&g.tags);
            let same_window_bg = !eg.bgs.is_disjoint(&g.bgs);
            let related_vars = eg.vars.iter().any(|a| g.vars.iter().any(|b| vars_related(a, b)));
            let intro_pair = is_intro_like(&existing.name) != is_intro_like(&c.name);
            let same_identity = same_color && (same_tag || same_window_bg || intro_pair || related_vars);

            // Shared surname / title variant (e.g. "Teacher Vesper" vs "Sr Vesper")
            let shared_name_stem = has_shared_core_name(&existing.name, &c.name);

            if same_identity || shared_name_stem {
                let name1 = existing.name.clone();
                let name2 = c.name.clone();
                let (lines1, lines2) = (existing.line_count, c.line_count);
                // One name carrying nearly all the dialogue is who the character is; the
                // other is a persona or nickname (a tabletop character, a chat handle), not
                // a story reveal.
                let lopsided = lines1.max(lines2) > 0 && lines1.max(lines2) >= lines1.min(lines2).saturating_mul(5);

                // Progressive reveal: if one name is an introductory title/nickname (like Doc or Chief)
                // and the other is a true identity name (like Thistle or Juniper),
                // preserve the initial known name, and store the true identity in `revealed_name` and `aliases`
                let mut is_reveal = same_identity;
                let (known, revealed) = if is_short_intro_name(&name1) && !is_short_intro_name(&name2) {
                    (name1, name2)
                } else if is_short_intro_name(&name2) && !is_short_intro_name(&name1) {
                    (name2, name1)
                } else if lopsided && same_identity {
                    is_reveal = false;
                    if lines1 >= lines2 { (name1, name2) } else { (name2, name1) }
                } else if is_preferred_name(&name1, &name2) {
                    (name1.clone(), name2)
                } else {
                    (name2.clone(), name1)
                };

                existing.name = known;
                if existing.name != revealed {
                    add_alias(&mut existing.aliases, &revealed);
                    // Only an identity merge is a story reveal; a title variant is just an alias.
                    if is_reveal && existing.revealed_name.is_none() {
                        existing.revealed_name = Some(revealed);
                    }
                }
                if let Some(extra) = &c.aliases {
                    for part in extra.split(',') {
                        add_alias(&mut existing.aliases, part);
                    }
                }
                if c.role == "protagonist" {
                    existing.role = "protagonist".to_string();
                }

                // The portrait tag and variable of whoever speaks most find the better sprite.
                if lines2 > lines1 {
                    existing.var_name = c.var_name.clone();
                    if c.image_tag.is_some() {
                        existing.image_tag = c.image_tag.clone();
                    }
                }
                if existing.image_tag.is_none() {
                    existing.image_tag = c.image_tag.clone();
                }
                if existing.color.is_none() {
                    existing.color = c.color.clone();
                }
                if existing.window_bg.is_none() {
                    existing.window_bg = c.window_bg.clone();
                }
                if c.is_met {
                    existing.is_met = true;
                }
                if existing.met_source.is_none() {
                    existing.met_source = c.met_source.clone();
                }
                existing.line_count += c.line_count;
                eg.tags.extend(g.tags.iter().cloned());
                eg.bgs.extend(g.bgs.iter().cloned());
                eg.vars.extend(g.vars.iter().cloned());
                merged = true;
                break;
            }
        }

        if !merged {
            deduplicated.push(g);
        }
    }
    let mut deduplicated: Vec<ExtractedCharacter> = deduplicated.into_iter().map(|g| g.ch).collect();

    // Rename "Protagonist" if a known character name exists in input defaults
    for c in &mut deduplicated {
        if c.name == "Protagonist" {
            if let Some(in_first) = input_defaults.get("player_name").or_else(|| input_defaults.get("mc")) {
                if let Some(in_last) = input_defaults.get("player_lastname") {
                    c.name = format!("{in_first} {in_last}");
                } else {
                    c.name = in_first.clone();
                }
            }
        }
    }

    deduplicated
}

/// Append `alias` to a comma-separated alias list unless it is empty or already present.
fn add_alias(aliases: &mut Option<String>, alias: &str) {
    let alias = alias.trim();
    if alias.is_empty() {
        return;
    }
    match aliases {
        Some(list) => {
            if !list.split(',').any(|a| a.trim().eq_ignore_ascii_case(alias)) {
                list.push_str(", ");
                list.push_str(alias);
            }
        }
        None => *aliases = Some(alias.to_string()),
    }
}

/// Placeholder names a story uses before revealing who someone is.
fn is_intro_like(name: &str) -> bool {
    is_short_intro_name(name) || is_generic_npc_name(name)
}

/// `doc` / `doc_angry`, `m` / `m_unknown`, `Tam` / `Tam2_pr`: variants of one speaker variable.
fn vars_related(a: &str, b: &str) -> bool {
    let (sa, sb) = (var_stem(a), var_stem(b));
    !sa.is_empty() && sa == sb
}

/// The leading letters of a speaker variable, before any numbering or `_suffix`.
fn var_stem(var: &str) -> String {
    var.to_lowercase().chars().take_while(|c| *c != '_' && !c.is_ascii_digit()).collect()
}

fn has_shared_core_name(a: &str, b: &str) -> bool {
    let a_words: Vec<&str> = a.split_whitespace().collect();
    let b_words: Vec<&str> = b.split_whitespace().collect();
    let titles = ["sr", "mr", "mrs", "ms", "teacher", "principal", "doctor", "doc", "chief", "captain"];
    let generic_roles = [
        "employee", "clerk", "cashier", "worker", "student", "guard", "officer",
        "waiter", "waitress", "bartender", "barista", "receptionist", "nurse",
        "driver", "customer", "patron", "manager", "boss", "stranger", "voice",
        "announcer", "narrator", "man", "woman", "guy", "girl", "boy", "kid",
        "child", "person", "lady", "gentleman", "soldier", "cop", "police",
        "tiger", "wolf", "bear", "lion", "fox", "cat", "dog", "bull", "deer",
        "horse", "dragon",
    ];

    // "Anna Smith" / "John Smith" and "Old Man" / "Young Man" share a word but are different
    // people. Only treat a shared word as the same person when one side is a bare name
    // ("Vesper") or carries a title ("Teacher Vesper" / "Sr Vesper").
    let has_title = |words: &[&str]| words.iter().any(|w| titles.contains(&w.to_lowercase().trim_end_matches('.')));
    if !(a_words.len() == 1 || b_words.len() == 1 || has_title(&a_words) || has_title(&b_words)) {
        return false;
    }

    for w1 in &a_words {
        let w1_low = w1.to_lowercase();
        let w1_low = w1_low.trim_end_matches('.');
        if titles.contains(&w1_low) || generic_roles.contains(&w1_low) || w1_low.len() < 3 {
            continue;
        }
        for w2 in &b_words {
            let w2_low = w2.to_lowercase();
            let w2_low = w2_low.trim_end_matches('.');
            if titles.contains(&w2_low) || generic_roles.contains(&w2_low) || w2_low.len() < 3 {
                continue;
            }
            if w1_low == w2_low {
                return true;
            }
        }
    }
    false
}

fn is_preferred_name(existing: &str, incoming: &str) -> bool {
    let titles = ["sr", "mr", "mrs", "ms", "doc", "chief"];
    let existing_low = existing.to_lowercase();
    let incoming_low = incoming.to_lowercase();

    let existing_is_short_title = titles.iter().any(|t| existing_low.starts_with(t) || existing_low == *t);
    let incoming_is_short_title = titles.iter().any(|t| incoming_low.starts_with(t) || incoming_low == *t);

    if existing_is_short_title && !incoming_is_short_title {
        return false;
    }
    if !existing_is_short_title && incoming_is_short_title {
        return true;
    }
    existing.len() >= incoming.len()
}

fn is_short_intro_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let titles = ["doc", "chief", "doctor", "sr", "mr", "mrs", "ms", "teacher", "principal"];
    titles.contains(&lower.as_str())
}

/// The title's newest saves among `dirs`.
pub(super) fn recent_save_files(files: &GameFiles, dirs: &[PathBuf]) -> Vec<PathBuf> {
    // Newest saves carry the furthest progress; cap the work for libraries with hundreds of slots.
    const MAX_SAVES_SCANNED: usize = 40;
    let mut save_files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for dir in dirs {
        for entry in files.walk(dir).into_iter().flat_map(|walk| walk.max_depth(3)).flatten() {
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            if p.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("save")) == Some(true) {
                let modified = entry
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .unwrap_or(std::time::UNIX_EPOCH);
                save_files.push((modified, p.to_path_buf()));
            }
        }
    }
    save_files.sort_unstable_by(|a, b| b.cmp(a));
    save_files.truncate(MAX_SAVES_SCANNED);

    save_files.into_iter().map(|(_, path)| path).collect()
}

/// Read the title's own saves to find out which characters have been met.
fn detect_met_characters(ctx: &SaveCtx<'_>, characters: &mut [ExtractedCharacter],
    report: &dyn Fn(&str, usize, usize), dialogue: &super::progress::ReadDialogue) -> bool {
    // 1. Protagonists are always met
    for c in characters.iter_mut() {
        if c.role == "protagonist" {
            c.is_met = true;
        }
    }

    let (files, dirs) = super::saves::own_save_dirs(ctx);
    let save_files = recent_save_files(&files, &dirs);
    let mut speaker_saves: HashMap<String, Vec<String>> = HashMap::new();
    let mut var_saves: HashMap<String, Vec<String>> = HashMap::new();
    let total = save_files.len();
    for (index, path) in save_files.into_iter().enumerate() {
        report("Reading saves", index, total);
        let slot_label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.strip_suffix("-LT1").unwrap_or(s).to_string())
            .unwrap_or_else(|| "save".to_string());
        let Some(root) = super::saved_scene::read_log(&files, &path) else { continue };
        let parts = root.items();
        let Some(store) = parts.first() else { continue };
        let mut remember = |value: Option<super::pickle::Value>| {
            if let Some(value) = value {
                if let Some(var) = value.as_str() {
                    let entry = var_saves.entry(var.trim().to_owned()).or_default();
                    if !entry.contains(&slot_label) {
                        entry.push(slot_label.clone());
                    }
                }
            }
        };
        remember(store.get("store._last_say_who"));
        if let Some(log) = parts.get(1).and_then(|rollback| rollback.attr("log")) {
            for entry in log.items() {
                remember(entry.attr("stores").and_then(|stores| stores.get("store"))
                    .and_then(|store| store.get("_last_say_who")));
            }
        }
        // Names in the store include every declared character, even future
        // speakers. Only dialogue history records who actually spoke.
        if let Some(history) = store.get("store._history_list") {
            for entry in history.items() {
                if let Some(who) = entry.attr("who").or_else(|| entry.get("who")) {
                    if let Some(name) = who.as_str() {
                        let list = speaker_saves.entry(name.trim().to_lowercase()).or_default();
                        if !list.contains(&slot_label) {
                            list.push(slot_label.clone());
                        }
                    }
                }
            }
        }
    }
    if total > 0 {
        report("Reading saves", total, total);
    }
    // Reused speaker variables cannot identify a person by themselves.
    let mut owners = HashMap::new();
    let mut shared = HashSet::new();
    for c in characters.iter() {
        if let Some(other) = owners.insert(c.var_name.clone(), c.name.to_lowercase()) {
            if !other.eq_ignore_ascii_case(&c.name) {
                shared.insert(c.var_name.clone());
            }
        }
    }
    let mut heard = false;
    for c in characters {
        if !shared.contains(&c.var_name) && dialogue.heard(&c.var_name) {
            c.is_met = true;
            c.met_source = Some("Reading history".into());
            heard = true;
        }
        let mut matched: Vec<String> = Vec::new();
        if let Some(list) = var_saves.get(&c.var_name).filter(|_| !shared.contains(&c.var_name)) {
            matched.extend(list.iter().cloned());
        }
        if let Some(list) = speaker_saves.get(&c.name.trim().to_lowercase()) {
            for s in list {
                if !matched.contains(s) {
                    matched.push(s.clone());
                }
            }
        }
        if !matched.is_empty() {
            c.is_met = true;
            // `save_files` is newest-first, so the last entry is the earliest save where they spoke.
            let earliest = matched.last().unwrap();
            let src = if matched.len() > 1 {
                format!("Save {earliest} (+{} more)", matched.len() - 1)
            } else {
                format!("Save {earliest}")
            };
            c.met_source = Some(src);
        }
    }
    heard || total > 0
}

/// Check if haystack contains needle as a whole word (not surrounded by alphanumeric or underscore chars).
/// Also handles Python pickle string termination where the string may be immediately followed by
/// the pickle BINPUT opcode `q\xXX`.
pub fn contains_whole_word(haystack: &str, needle: &str) -> bool {
    contains_whole_word_lower(&haystack.to_lowercase(), &needle.trim().to_lowercase())
}

/// [`contains_whole_word`] for inputs that are already lowercase (avoids re-lowercasing a
/// multi-megabyte save log once per character).
fn contains_whole_word_lower(haystack_low: &str, needle_low: &str) -> bool {
    if needle_low.is_empty() || haystack_low.is_empty() {
        return false;
    }
    let haystack_bytes = haystack_low.as_bytes();
    let mut start = 0;
    while let Some(idx) = haystack_low[start..].find(needle_low) {
        let abs_idx = start + idx;
        let end_idx = abs_idx + needle_low.len();

        let left_ok = if abs_idx == 0 {
            true
        } else {
            let prev_byte = haystack_bytes[abs_idx - 1];
            !prev_byte.is_ascii_alphanumeric() && prev_byte != b'_'
        };

        let right_ok = if end_idx >= haystack_bytes.len() {
            true
        } else {
            let next_byte = haystack_bytes[end_idx];
            if !next_byte.is_ascii_alphanumeric() && next_byte != b'_' {
                true
            } else if next_byte == b'q' && end_idx + 1 < haystack_bytes.len() && haystack_bytes[end_idx + 1] < 32 {
                // Pickle BINPUT opcode: `q\xXX`
                true
            } else {
                false
            }
        };

        if left_ok && right_ok {
            return true;
        }

        // Advance to next char boundary
        if let Some((next_char_offset, _)) = haystack_low[abs_idx..].char_indices().nth(1) {
            start = abs_idx + next_char_offset;
        } else {
            break;
        }
    }
    false
}

fn is_generic_npc_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    let generic_tokens = [
        "scientist", "receptionist", "bartender", "mascot", "guard",
        "student", "nurse", "clerk", "waiter", "waitress", "customer",
        "officer", "soldier", "pedestrian", "villager", "crowd", "stranger",
        "worker", "driver", "shopkeeper", "patron", "bystander",
    ];

    for tok in &generic_tokens {
        if lower.starts_with(tok) || lower.contains(&format!(" {tok}")) || lower.ends_with(tok) {
            return true;
        }
    }
    false
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_alphanumeric() || c == '_')
}

/// Parse comma-separated arguments from inside parentheses until matching closing paren.
fn parse_call_args(inner: &str) -> (Option<String>, HashMap<String, String>) {
    let mut first_arg: Option<String> = None;
    let mut kwargs = HashMap::new();

    let mut depth = 0;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut current = String::new();
    let mut args = Vec::new();

    for c in inner.chars() {
        if escaped {
            current.push(c);
            escaped = false;
            continue;
        }
        if c == '\\' {
            current.push(c);
            escaped = true;
            continue;
        }
        if let Some(q) = in_quote {
            current.push(c);
            if c == q {
                in_quote = None;
            }
            continue;
        }
        if c == '"' || c == '\'' {
            in_quote = Some(c);
            current.push(c);
            continue;
        }
        if c == '(' || c == '[' || c == '{' {
            depth += 1;
            current.push(c);
            continue;
        }
        if c == ')' || c == ']' || c == '}' {
            if depth == 0 && c == ')' {
                // End of Character call
                let part = current.trim().to_string();
                if !part.is_empty() {
                    args.push(part);
                }
                break;
            }
            if depth > 0 {
                depth -= 1;
            }
            current.push(c);
            continue;
        }
        if c == ',' && depth == 0 {
            let part = current.trim().to_string();
            if !part.is_empty() {
                args.push(part);
            }
            current.clear();
            continue;
        }
        current.push(c);
    }

    if !current.trim().is_empty() && depth == 0 {
        args.push(current.trim().to_string());
    }

    for arg in args {
        if let Some((k, v)) = arg.split_once('=') {
            let key = k.trim();
            if is_valid_ident(key) && !arg.starts_with('"') && !arg.starts_with('\'') {
                let val = unquote(v.trim());
                kwargs.insert(key.to_string(), val);
                continue;
            }
        }
        if first_arg.is_none() {
            first_arg = Some(unquote(&arg));
        }
    }

    (first_arg, kwargs)
}

fn unquote(s: &str) -> String {
    let s = s.trim();
    let s = s.strip_prefix("_(").or_else(|| s.strip_prefix("__(")).map(|x| x.trim_end_matches(')').trim()).unwrap_or(s);
    if ((s.starts_with('"') && s.ends_with('"')) || (s.starts_with('\'') && s.ends_with('\''))) && s.len() >= 2 {
        return s[1..s.len() - 1].replace("\\\"", "\"").replace("\\'", "'");
    }
    s.to_string()
}

fn sanitize_character_name(raw: &str, var_name: &str, default_vars: &HashMap<String, String>) -> String {
    let mut name = raw.trim().to_string();
    if name == "None" || name.is_empty() {
        if var_name.eq_ignore_ascii_case("mc") || var_name.eq_ignore_ascii_case("player") {
            return "Protagonist".to_string();
        }
        return String::new();
    }

    // Strip Ren'Py text formatting tags like {color=#...}{/color}, {b}{/b}, etc.
    while let Some(open) = name.find('{') {
        if let Some(close) = name[open..].find('}') {
            name.replace_range(open..=open + close, "");
        } else {
            break;
        }
    }

    let name = name.trim();
    // Old-style interpolation `%(player_name)s` is the same placeholder as `[player_name]`.
    let percent_form = name
        .strip_prefix("%(")
        .and_then(|rest| rest.split_once(')'))
        .filter(|(var, tail)| !var.is_empty() && tail.len() <= 1)
        .map(|(var, _)| format!("[{var}]"));
    let name = percent_form.as_deref().unwrap_or(name);
    // A literal that is just the player variable's name (`Character('player_name')`).
    if name.contains('_') && is_player_name_var(name) {
        return "Protagonist".to_string();
    }
    // Handle variable placeholders like "[mc]", "[player_name]", "[mw_name]"
    if name.starts_with('[') && name.ends_with(']') && name.len() > 2 {
        let inner = name[1..name.len() - 1].split('!').next().unwrap_or("").trim();
        if is_player_name_var(inner) {
            return "Protagonist".to_string();
        }

        // Check if there is a known default value for this variable
        if let Some(def_val) = default_vars.get(inner) {
            if def_val == "???" || def_val == "None" || def_val.is_empty() || def_val == "name" {
                return String::new();
            }
            return def_val.clone();
        }

        let humanized = inner
            .replace('_', " ")
            .split_whitespace()
            .map(|word| {
                let mut c = word.chars();
                match c.next() {
                    None => String::new(),
                    Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                }
            })
            .collect::<Vec<_>>()
            .join(" ");
        return humanized;
    }

    name.to_string()
}

/// Variables games use for the name the player typed in.
fn is_player_name_var(var: &str) -> bool {
    let v = var.trim().to_lowercase();
    let v = v.strip_prefix("persistent.").or_else(|| v.strip_prefix("store.")).unwrap_or(&v);
    matches!(
        v,
        "mc" | "player"
            | "player_name"
            | "playername"
            | "mc_name"
            | "mcname"
            | "pname"
            | "povname"
            | "pov_name"
            | "protag_name"
            | "player_first_name"
            | "first_name"
            | "firstname"
    )
}

fn is_ignored_character(var: &str, name: &str) -> bool {
    let var_low = var.to_lowercase();
    let name_low = name.to_lowercase();

    let ignored_vars = [
        "narrator", "centered", "vcentered", "nvl_narrator", "nvl",
        "prompt", "story", "hangman",
        "captcha", "chess", "picross", "text", "box", "bubble",
        "radio", "announcer", "phone", "tv", "intercom", "system",
        "speaker", "alarm", "computer", "broadcast", "vs",
    ];
    if ignored_vars.contains(&var_low.as_str()) {
        return true;
    }

    let ignored_names = [
        "???", "none", "voices", "all", "both", "narrator", "centered",
        "translator", "radio", "announcer", "phone", "tv", "intercom",
        "system", "speaker", "alarm", "computer", "broadcast",
        "name",
    ];
    if ignored_names.contains(&name_low.as_str()) {
        return true;
    }

    // The player's own name, filled in at run time: `Character("[player_name]")`,
    // `Character("%(player_name)s")`, or a name that is just a variable such as `player_name`.
    if name.contains('[') || name.contains("%(") || name.contains('{') {
        return true;
    }
    if name_low.contains('_') && !name_low.contains(' ') && name_low.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_') {
        return true;
    }

    false
}

fn named_asset(asset: &str, key: &str) -> bool {
    let Some(boundary) = asset.char_indices().nth(key.chars().count()) else { return false };
    let (offset, next) = boundary;
    let (prefix, suffix) = asset.split_at(offset);
    normalize_latin(prefix) == key && (!next.is_alphabetic()
        || (next.is_uppercase() && prefix.ends_with(char::is_lowercase))
        || ["default", "neutral", "normal", "happy", "smile", "idle", "portrait"]
            .iter().any(|word| suffix.to_ascii_lowercase().starts_with(word)))
}

// Require independent evidence from both the displayed placeholder and speaker variable.
pub(crate) fn chat_base<'a>(name: &'a str, variable: &'a str, unused: bool) -> Option<&'a str> {
    let plain = name.trim_end_matches(|c: char| c.is_ascii_digit());
    let base = plain.strip_suffix("ChatName").or_else(|| plain.strip_suffix("_chat_name"))?;
    let variable = variable.trim_end_matches(|c: char| c.is_ascii_digit());
    // A leftover, unused chat placeholder can retain an old display name. Only
    // accept a cName variable when the caller also finds a unique real Name.
    if unused {
        if let Some(speaker) = variable.strip_prefix('c').filter(|v| v.starts_with(char::is_uppercase)) {
            return Some(speaker);
        }
    }
    let key = normalize_latin(base);
    let var = normalize_latin(variable);
    (!key.is_empty() && (var == format!("c{key}") || var == format!("chat{key}") || var == format!("{key}chat"))).then_some(base)
}

fn portrait_name<'a>(name: &'a str, variable: &str) -> &'a str {
    name.strip_suffix("Name")
        .filter(|base| base.len() >= 3 && (base.eq_ignore_ascii_case(variable)
            || variable.strip_suffix('T').is_some_and(|root| root.eq_ignore_ascii_case(base))))
        .unwrap_or(name)
}

fn normalize_latin(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' | 'ŷ' => 'y',
            'ñ' => 'n',
            'ç' => 'c',
            _ => c.to_ascii_lowercase(),
        })
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn is_isolated_expression_or_part(fname: &str) -> bool {
    let lower = fname.to_lowercase();
    let stem = match lower.rsplit_once('.') {
        Some((s, _)) => s,
        None => lower.as_str(),
    };

    // Expression codes: e01, e10, e0102, exp_01, face_01, etc.
    if lower.starts_with('e') && lower[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        return true;
    }

    if stem.split(['_', '-', ' ']).any(|part| matches!(part, "hair" | "head" | "body" | "skin")) {
        return true;
    }

    let part_keywords = [
        "expression", "expressions", "face", "faces", "eyes", "eye",
        "mouth", "mouths", "brow", "brows", "eyebrow", "eyebrows",
        "blush", "tears", "sweat", "pupil", "pupils",
        "hair_front", "hair_back",
        "arm_", "_arm", "hand_", "_hand", "leg_", "_leg",
        "acc_", "accessory",
    ];

    for kw in &part_keywords {
        if lower.contains(kw) {
            return true;
        }
    }

    false
}

fn is_complete_or_pose_sprite(fname: &str) -> bool {
    let lower = fname.to_lowercase();

    // P01, P0101 (typical pose layer code)
    if lower.starts_with('p') && lower[1..].chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) {
        return true;
    }

    let full_keywords = [
        "full", "standing", "stand", "portrait", "bust", "default",
        "main", "pose", "sprite", "char", "preview", "idle",
        "normal", "neutral", "base"
    ];

    for kw in &full_keywords {
        if lower.contains(kw) {
            return true;
        }
    }

    false
}

fn try_composite_modular_parts(files: &GameFiles, parent_dir: &Path) -> Option<String> {
    let mut pose_file: Option<PathBuf> = None;
    let mut expr_file: Option<PathBuf> = None;

    if let Ok(entries) = files.list(parent_dir) {
        let mut images: Vec<PathBuf> = entries
            .iter()
            .map(|e| e.path())
            .filter(|p| {
                let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
                ext == "png" || ext == "webp" || ext == "jpg" || ext == "jpeg"
            })
            .collect();

        images.sort();

        for file in &images {
            let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();

            // Look for pose / body file
            if pose_file.is_none()
                && (stem.starts_with("p01")
                    || stem.starts_with("p1")
                    || stem == "body"
                    || stem == "base"
                    || stem.starts_with("body_")
                    || stem.starts_with("base_")
                    || stem == "pose1"
                    || stem == "pose01")
            {
                pose_file = Some(file.clone());
            }

            // Look for neutral / normal expression file
            if expr_file.is_none()
                && (stem.starts_with("e01")
                    || stem.starts_with("e1")
                    || stem == "head"
                    || stem == "face"
                    || stem.starts_with("head_")
                    || stem.starts_with("face_")
                    || stem.contains("normal")
                    || stem.contains("neutral")
                    || stem.contains("smile"))
            {
                expr_file = Some(file.clone());
            }
        }
    }

    if let (Some(pose), Some(expr)) = (pose_file, expr_file) {
        if pose != expr {
            return Some(format!(
                "composite:{}|{}",
                pose.to_string_lossy(),
                expr.to_string_lossy()
            ));
        }
    }

    None
}

fn resolve_layer_path(files: &GameFiles, roots: &[PathBuf], rel_path: &str) -> Option<PathBuf> {
    let clean_rel = rel_path.trim_start_matches('/').trim_start_matches('\\');
    for root in roots {
        let candidates = [
            root.join(clean_rel),
            root.join("images").join(clean_rel),
            root.join("game").join("images").join(clean_rel),
            root.join("game").join(clean_rel),
        ];
        for c in candidates {
            if files.is_file(&c) {
                return Some(c);
            }
        }
    }
    None
}

/// One candidate portrait image, with its path relative to the scan root (lowercase,
/// `/`-separated, leading `/`) so folder filters never match the user's install location.
struct ImageEntry {
    path: PathBuf,
    rel_lower: String,
    /// For an image packed in a `.rpa`: the archive and its entry. `path` is then a
    /// virtual `<archive>/<path inside>` used only for matching.
    archived: Option<(PathBuf, super::compiled::RpaEntry)>,
}

/// Skip GUI, backgrounds, icons, translations and other non-character assets.
fn is_non_character_image(rel_lower: &str) -> bool {
    rel_lower.contains("/gui/")
        || rel_lower.contains("/background")
        || rel_lower.contains("/bg/")
        || rel_lower.starts_with("/tl/")
        || rel_lower.contains("renpy/common")
        || rel_lower.contains("window_icon")
        || rel_lower.contains("textbox")
        || rel_lower.contains("ctc")
        // Event art and galleries: never a portrait, and often explicit.
        || rel_lower.contains("/snapshot")
        || rel_lower.contains("/gallery")
        || rel_lower.contains("/splash")
        || rel_lower.contains("/cg/")
        || rel_lower.contains("/cgs/")
        || rel_lower.contains("/events/")
        || rel_lower.split(|ch: char| !ch.is_ascii_alphanumeric()).any(|token| {
            matches!(token, "scene" | "scenes" | "strip" | "sex" | "nsfw")
        })
        || rel_lower.rsplit('/').next().is_some_and(|f| {
            let stem = f.rsplit_once('.').map_or(f, |(s, _)| s);
            stem.ends_with("_bg") || stem.ends_with("-bg") || stem.contains("background")
        })
}

fn is_portrait_image_ext(name_lower: &str) -> bool {
    [".png", ".webp", ".jpg", ".jpeg"].iter().any(|e| name_lower.ends_with(e))
}

/// Images packed in the game's `.rpa` archives that have no loose copy.
fn build_archive_image_index(files: &GameFiles, roots: &[PathBuf], loose: &[ImageEntry]) -> Vec<ImageEntry> {
    const MAX_IMAGES: usize = 40_000;
    let loose_rel: HashSet<&str> = loose.iter().map(|e| e.rel_lower.as_str()).collect();
    let mut out = Vec::new();
    for root in roots {
        let mut archives: Vec<PathBuf> = files
            .walk(root)
            .into_iter()
            .flat_map(|walk| walk.max_depth(4))
            .filter_map(|e| e.ok())
            .map(|e| e.into_path())
            .filter(|p| p.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("rpa")))
            .collect();
        archives.sort();
        for archive in archives {
            let Some(index) = super::compiled::rpa_index(files, &archive) else { continue };
            let mut entries = index.entries;
            entries.sort_by(|a, b| a.name.cmp(&b.name));
            for entry in entries {
                if out.len() >= MAX_IMAGES {
                    return out;
                }
                let rel_lower = format!("/{}", entry.name.trim_start_matches('/').to_lowercase());
                if !is_portrait_image_ext(&rel_lower) || is_non_character_image(&rel_lower) || loose_rel.contains(rel_lower.as_str()) {
                    continue;
                }
                // Archive paths are relative to `game/`; never let one climb out of it.
                if entry.name.split('/').any(|part| part == "..") {
                    continue;
                }
                out.push(ImageEntry {
                    path: archive.join(entry.name.trim_start_matches('/')),
                    rel_lower,
                    archived: Some((archive.clone(), entry)),
                });
            }
        }
    }
    out
}

/// Copy an archived portrait into `cache`, returning where it now lives.
fn materialize_archived(files: &GameFiles, cache: &Path, entry: &ImageEntry) -> Option<String> {
    let (archive, rpa_entry) = entry.archived.as_ref()?;
    let file_name: String = rpa_entry
        .name
        .trim_start_matches('/')
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let dest = cache.join(file_name);
    if !files.is_file(&dest) {
        let bytes = super::compiled::rpa_read(files, archive, rpa_entry)?;
        files.create_dir_all(cache).ok()?;
        files.write(&dest, &bytes).ok()?;
    }
    Some(dest.to_string_lossy().into_owned())
}

/// Resolve a single path or `composite:a|b|…` so every archived plate lands in the portrait cache.
fn materialize_sprite_spec(
    files: &GameFiles,
    portrait_cache: Option<&Path>,
    image_index: &[ImageEntry],
    sprite: &str,
) -> Option<String> {
    if let Some(rest) = sprite.strip_prefix("composite:") {
        let mut out = Vec::new();
        for part in rest.split('|') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            out.push(materialize_one_path(files, portrait_cache, image_index, part)?);
        }
        if out.len() >= 2 {
            return Some(format!("composite:{}", out.join("|")));
        }
        return out.into_iter().next();
    }
    materialize_one_path(files, portrait_cache, image_index, sprite)
}

fn materialize_one_path(
    files: &GameFiles,
    portrait_cache: Option<&Path>,
    image_index: &[ImageEntry],
    path: &str,
) -> Option<String> {
    match (
        portrait_cache,
        image_index
            .iter()
            .find(|e| e.archived.is_some() && e.path.to_string_lossy() == path),
    ) {
        (Some(cache), Some(entry)) => materialize_archived(files, cache, entry),
        (_, Some(_)) => None,
        (_, None) => Some(path.to_string()),
    }
}

fn build_image_index(files: &GameFiles, roots: &[PathBuf]) -> Vec<ImageEntry> {
    const MAX_IMAGES: usize = 40_000;
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out = Vec::new();
    for root in roots {
        for entry in files.walk(root).into_iter().flat_map(|walk| walk.max_depth(7)).filter_map(|e| e.ok()) {
            if out.len() >= MAX_IMAGES {
                return out;
            }
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            if ext != "png" && ext != "webp" && ext != "jpg" && ext != "jpeg" {
                continue;
            }
            let rel = path.strip_prefix(root).unwrap_or(path);
            let rel_lower = format!("/{}", rel.to_string_lossy().replace('\\', "/").to_lowercase());

            if is_non_character_image(&rel_lower) {
                continue;
            }
            if seen.insert(path.to_path_buf()) {
                out.push(ImageEntry { path: path.to_path_buf(), rel_lower, archived: None });
            }
        }
    }
    out
}

/// A folder of one character's layers, as games name it.
fn in_character_folder(rel: &str) -> bool {
    rel.contains("/character/") || rel.contains("/characters/")
}

/// Some games store all the layers next to the body instead of in slot folders.
fn complete_npc_portrait(path: &str, candidates: &[(String, String)]) -> Option<String> {
    // A bare body in an NPC folder is no portrait. Elsewhere the image found is kept.
    let layered = layer_portrait(path, candidates);
    let npc = candidates.iter().any(|(rel, p)| p == path && rel.contains("/character/npc"));
    layered.or_else(|| (!npc).then(|| path.into()))
}

/// The image with the clothes and head beside it, or `None` when a needed one is missing.
fn layer_portrait(path: &str, candidates: &[(String, String)]) -> Option<String> {
    let Some((rel, _)) = candidates.iter().find(|(_, p)| p == path) else { return Some(path.into()) };
    let Some((dir, file)) = rel.rsplit_once('/') else { return Some(path.into()) };
    if !(in_character_folder(&format!("{dir}/")) || dir.contains("/sprites")) || !file.contains("_base") {
        return Some(path.into());
    }
    let stem = file.rsplit_once('.')?.0;
    let (pose, side) = stem.strip_suffix("_base_r").map(|p| (p, "_r"))
        .or_else(|| stem.strip_suffix("_base_l").map(|p| (p, "_l")))
        .or_else(|| stem.strip_suffix("_base").map(|p| (p, "")))?;
    let prefix = format!("{dir}/");
    let siblings: HashMap<_, _> = candidates.iter().filter_map(|(rel, p)| {
        let file = rel.strip_prefix(&prefix)?;
        (!file.contains('/')).then_some((file.rsplit_once('.')?.0, p.as_str()))
    }).collect();
    let mut layers = vec![path];
    for (slot, choices) in [
        ("bottom", &["slacks", "jeans", "pants", "shorts", "skirt", "workout", ""][..]),
        ("top", &["shirt", "buttondown", "tee", "tshirt", "blouse", "sweater", ""][..]),
    ] {
        let key = format!("{pose}_{slot}");
        if siblings.keys().any(|s| s.starts_with(&key)) {
            layers.push(choices.iter().find_map(|item| {
                let sep = if item.is_empty() { "" } else { "_" };
                siblings.get(format!("{key}{sep}{item}{side}").as_str()).copied()
            })?);
        }
    }
    // A folder shared by minor characters holds heads that belong to different people.
    if !(dir.ends_with("/npc") || dir.ends_with("/npcs")) && siblings.keys().any(|s| s.starts_with("head_")) {
        layers.push(["smile", "smile_base", "neutral", "normal"].iter().find_map(|expr| {
            siblings.get(format!("head_{expr}{side}").as_str()).copied()
        })?);
    }
    Some(if layers.len() > 1 { format!("composite:{}", layers.join("|")) } else { path.into() })
}

/// Search for a character's portrait sprite among indexed game images.
fn find_portrait(
    files: &GameFiles,
    images: &[ImageEntry],
    name: &str,
    tag: Option<&str>,
    var_name: &str,
    hints: &[String],
    claimed: &HashSet<String>,
) -> Option<String> {
    let mut search_keys: Vec<(String, u8)> = Vec::new();

    if let Some(t) = tag {
        let clean = normalize_latin(t);
        if !clean.is_empty() {
            search_keys.push((clean, 1));
        }
    }

    for hint in hints {
        let clean = normalize_latin(hint);
        if clean.len() >= 3 {
            search_keys.push((clean, 2));
        }
    }

    let norm_full_name = normalize_latin(name);
    if norm_full_name.len() >= 3 && norm_full_name != "protagonist" && norm_full_name != "player" {
        search_keys.push((norm_full_name, 2));
    }

    for word in name.split_whitespace() {
        // "Dorian's Mom" is not Dorian: a possessive names someone else.
        if word.ends_with("'s") || word.ends_with("’s") {
            continue;
        }
        let clean = normalize_latin(word);
        if clean.len() >= 3
            && clean != "the"
            && clean != "and"
            && clean != "protagonist"
            && clean != "player"
            && clean != "mr"
            && clean != "ms"
            && clean != "sr"
            && clean != "teacher"
            && clean != "principal"
        {
            search_keys.push((clean, 3));
        }
    }

    let var_clean = normalize_latin(var_name);
    if var_clean.len() >= 3 && var_clean != "mc" && var_clean != "protag" {
        search_keys.push((var_clean, 4));
    } else if var_clean.len() == 2
        && !var_clean.contains(|c: char| c.is_ascii_digit())
        // Common short folder names for something other than a person.
        && !["bg", "cg", "ch", "ep", "ev", "fx", "ss", "ui"].contains(&var_clean.as_str())
    {
        search_keys.push((var_clean, 5));
    }

    if search_keys.is_empty() {
        return None;
    }

    let mut best_candidate: Option<(u16, usize, PathBuf)> = None;

    {
        {
            for entry in images {
                let path = entry.path.as_path();
                let path_str = path.to_string_lossy();
                debug_assert!(!entry.rel_lower.is_empty());

                let fname = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                let parent_str = path.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()).unwrap_or("");

                let parent_norm = normalize_latin(parent_str);
                let stem_norm = normalize_latin(stem);
                let fname_lower = fname.to_lowercase();

                // Modular bodies need their companion head. A failed assembly
                // must not fall back to the same bare torso as a finished image.
                if in_character_folder(&entry.rel_lower) && (entry.rel_lower.contains("/base/")
                    || entry.rel_lower.contains("/portrait/") && fname_lower.starts_with("portrait_")) {
                    continue;
                }
                let is_part = is_isolated_expression_or_part(fname);
                let is_pose = is_complete_or_pose_sprite(fname);

                let part_penalty: u16 = if is_part { 120 } else { 0 };
                // A dedicated portrait / side-image folder beats event art that shares a name.
                let in_portrait_dir = entry.rel_lower.contains("/portrait") || entry.rel_lower.contains("/side/") || entry.rel_lower.contains("/sideimage");
                let location_cost: u16 = if in_portrait_dir { 0 } else { 35 };
                let pose_bonus: u16 = if is_pose { 0 } else { 15 };

                let expr_bonus = if fname_lower.contains("normal")
                    || fname_lower.contains("neutral")
                    || fname_lower.contains("smile")
                    || fname_lower.contains("happy")
                    || fname_lower.contains("default")
                {
                    0
                } else {
                    2
                };

                // A weak match must not reuse another character's portrait.
                if claimed.contains(path_str.as_ref()) { continue; }

                for (key, key_prio) in &search_keys {
                    let mut match_score: Option<u16> = None;

                    // Priority 1: Exact directory match (the parent folder is the character's name)
                    if parent_norm == *key {
                        match_score = Some((*key_prio as u16) * 10 + expr_bonus + part_penalty + pose_bonus);
                    }
                    // A short variable like "mc" is common in unrelated scene filenames.
                    else if (key.len() >= 3 || in_portrait_dir || entry.rel_lower.contains("/sprite"))
                        && (stem_norm == *key || (stem_norm.starts_with(key) && named_asset(stem, key)))
                    {
                        match_score = Some((*key_prio as u16) * 10 + 2 + expr_bonus + part_penalty + pose_bonus);
                    }
                    // Priority 3: Directory starts with key (only if key >= 3)
                    else if key.len() >= 3 && parent_norm.starts_with(key) && named_asset(parent_str, key) {
                        match_score = Some((*key_prio as u16) * 10 + 4 + expr_bonus + part_penalty + pose_bonus);
                    }

                    if let Some(base_score) = match_score {
                        if matches!(crate::art::classify_category(&entry.rel_lower).as_str(), "event" | "cg" | "bg" | "ui") {
                            continue;
                        }
                        let total_score = base_score + location_cost;
                        match &best_candidate {
                            None => best_candidate = Some((total_score, path_str.len(), path.to_path_buf())),
                            Some((best_score, best_len, best_path))
                                if total_score < *best_score
                                    || (total_score == *best_score && (path_str.len(), path) < (*best_len, best_path.as_path())) =>
                            {
                                best_candidate = Some((total_score, path_str.len(), path.to_path_buf()));
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
    }

    if let Some((_, _, path)) = best_candidate {
        // If the candidate's parent directory contains complementary modular parts (e.g. pose + expression, or body + head):
        if let Some(parent) = path.parent() {
            if let Some(composite_spec) = try_composite_modular_parts(files, parent) {
                return (!claimed.contains(&composite_spec)).then_some(composite_spec);
            }
        }
        if path.file_name().and_then(|name| name.to_str()).is_some_and(is_isolated_expression_or_part) {
            return None;
        }
        return Some(path.to_string_lossy().into_owned());
    }

    None
}

#[cfg(test)]
mod tests {
    use std::fs;
    use super::*;

    #[test]
    fn exact_persistent_statement_recovers_a_speaker_after_rollback_expires() {
        use std::io::Write;
        let compressed = |data: &str| {
            let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            zip.write_all(data.as_bytes()).unwrap();
            zip.finish().unwrap()
        };
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        fs::create_dir_all(game.join("saves")).unwrap();
        fs::write(game.join("script.rpy"), "define a = Character('Aria')\ndefine b = Character('Bryn')\ndefine c = Character('Cleo')\nlabel intro:\n    a \"Hi\"\n    b \"Hi\"\n    c \"Hi\"").unwrap();
        let id = |revision, line| format!("(Vgame/script.rpy\nI{revision}\nI{line}\nt");
        let say = |who, revision, line| format!("crenpy.ast\nSay\n)R}}Vname\n{}sVwho\nV{who}\nsVwhat\nVHi\nsb", id(revision, line));
        let nodes = format!("(}}]{}a{}a{}at.", say("a", 42, 1), say("b", 42, 2), say("c", 43, 1));
        fs::write(game.join("script.rpyc"), compressed(&nodes)).unwrap();
        let history = format!("}}V_seen_ever\n}}Vintro\nI01\ns{}I01\nss.", id(42, 1));
        fs::write(game.join("saves/persistent"), compressed(&history)).unwrap();
        let cast = extract_characters(root.path(), "example");
        assert_eq!(cast.len(), 3);
        let met: Vec<_> = cast.iter().filter(|c| c.is_met).map(|c| c.name.as_str()).collect();
        assert_eq!(met, ["Aria"]);
    }

    #[test]
    fn save_variables_and_dialogue_mentions_do_not_unlock_future_speakers() {
        use std::io::Write;
        let root = tempfile::tempdir().unwrap();
        let game = root.path().join("game");
        fs::create_dir_all(game.join("saves")).unwrap();
        fs::write(game.join("script.rpy"), "define a = Character('Aria')\ndefine b = Character('Bryn')\nlabel start:\n    a \"Hi\"\n    b \"Hi\"").unwrap();
        // Both speakers occur in a visited label. Only Aria actually spoke.
        let mut persistent = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        persistent.write_all(b"}V_seen_ever\n}Vstart\nI01\nss.").unwrap();
        fs::write(game.join("saves/persistent"), persistent.finish().unwrap()).unwrap();
        assert!(super::super::progress::seen_labels(&SaveCtx { game_id: "g", game_path: root.path(), sandboxed: true, app_data: None }).unwrap().contains("start"));
        let mut zip = zip::ZipWriter::new(fs::File::create(game.join("saves/1.save")).unwrap());
        zip.start_file("log", zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(b"(}Vstore.b\nVBryn\nsVstore._last_say_what\nVBryn\nsVstore._last_say_who\nVa\ns}t.").unwrap();
        zip.finish().unwrap();
        let cast = extract_characters(root.path(), "example");
        assert!(cast.iter().any(|c| c.name == "Aria" && c.is_met));
        assert!(cast.iter().any(|c| c.name == "Bryn" && !c.is_met));
    }

    #[test]
    fn npc_uses_adjacent_head_and_outfit_or_skips_the_incomplete_base() {
        let mut parts: Vec<_> = ["standing_base", "standing_bottom_slacks", "standing_top_shirt", "head_smile"]
            .into_iter().map(|stem| (format!("/art/character/npc/test/{stem}.png"), stem.to_owned())).collect();
        assert_eq!(complete_npc_portrait("standing_base", &parts).as_deref(),
            Some("composite:standing_base|standing_bottom_slacks|standing_top_shirt|head_smile"));
        parts[3].0 = "/art/character/npc/test/head_smile_eyes.png".into();
        assert!(complete_npc_portrait("standing_base", &parts).is_none());
    }

    #[test]
    fn a_character_folder_keeps_its_image_when_no_layered_portrait_can_be_built() {
        for stems in [
            &["nell_baseball"][..],
            &["nell_base_happy"],
            &["nell_base2"],
            &["nell_base", "head_angry"],
            &["nell_base", "nell_top_cape"],
        ] {
            for folder in ["/images/characters/nell", "/images/sprites", "/art/character/nell"] {
                let parts: Vec<_> = stems.iter().map(|stem| (format!("{folder}/{stem}.png"), stem.to_string())).collect();
                assert_eq!(complete_npc_portrait(stems[0], &parts).as_deref(), Some(stems[0]), "{folder} {stems:?}");
            }
        }
    }

    #[test]
    fn blank_nameplates_require_a_matching_declared_sprite() {
        let script = r#"
image Leo = "Leo.png"
$ l = Character(' ', show_who_window_style="say_leo")
$ u = Character(' ', show_who_window_style="say_unknown")
"#;
        let mut definitions = super::super::image_defs::Definitions::default();
        definitions.scan(script);
        let mut out = Vec::new();
        parse_characters_from_source(script, &HashMap::new(), &mut out, &mut 0, &definitions);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "Leo");
    }

    #[test]
    fn test_parse_character_definitions() {
        let script = r##"
define mc = Character("Pérrin", who_color="#31556b")
define friend = Character('Noémie', who_color="#7a8f3c")
define owl = Character("Ma'éla", who_color="#a8502f")
define mc = Character("Corvin", image="corvin", color="#cdd3b8")
define duo = Character("{color=#e07a5f}Aldous{/color} and {color=#81b29a}Brisa{/color}")
define narrator = Character(None)
define prompt = Character("", what_prefix="> ")
"##;
        let list = Vec::new();
        let default_vars = HashMap::new();
        let mut idx = 0;
        let mut out = list;
        parse_characters_from_source(script, &default_vars, &mut out, &mut idx, &Default::default());

        let map: HashMap<String, ExtractedCharacter> = out.into_iter().map(|c| (c.name.clone(), c)).collect();

        assert!(map.contains_key("Pérrin"));
        assert_eq!(map.get("Pérrin").unwrap().role, "protagonist");
        assert_eq!(map.get("Pérrin").unwrap().color.as_deref(), Some("#31556b"));

        assert!(map.contains_key("Noémie"));
        assert_eq!(map.get("Noémie").unwrap().role, "main");

        assert!(map.contains_key("Ma'éla"));
        assert!(map.contains_key("Corvin"));
        assert_eq!(map.get("Corvin").unwrap().role, "protagonist");
        assert_eq!(map.get("Corvin").unwrap().image_tag.as_deref(), Some("corvin"));

        assert!(map.contains_key("Aldous and Brisa"));

        assert!(!map.contains_key("None"));
        assert!(!map.contains_key(""));
    }

    #[test]
    fn alternate_chat_speakers_keep_the_story_identity_and_layer_order() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let sprites = game.join("images/sprite");
        fs::create_dir_all(&sprites).unwrap();
        for file in ["ariaDefault.png", "ariaNeutral1.png", "ariaHat.png"] {
            fs::write(sprites.join(file), []).unwrap();
        }
        fs::write(game.join("script.rpy"), r#"
define cAria2 = Character("AriaChatName2")
define AriaT = Character("AriaName", image="sprite")
define cAria = Character("AriaChatName")
define cSam = Character("SamChatName")
image sprite ariaNeutral:
    # old pose
    LiveComposite((800,800), (0,0), "sprite ariaDefault", (0,0), "sprite ariaNeutral1", (0,0), "sprite ariaHat")
label start:
    AriaT "Hello"
    cAria "Hi"
    cAria2 "Bye"
"#).unwrap();
        let cast = extract_characters(temp.path(), "game");
        assert_eq!(cast.len(), 2);
        let aria = cast.iter().find(|c| c.name == "Aria").unwrap();
        assert_eq!(aria.id, "game-local-arianame");
        assert!(aria.notes.as_deref().unwrap().contains("Lines: 3"));
        let layers: Vec<_> = aria.image_url.as_deref().unwrap().strip_prefix("composite:").unwrap()
            .split('|').map(|p| Path::new(p).file_name().unwrap().to_str().unwrap()).collect();
        assert_eq!(layers, ["ariaDefault.png", "ariaNeutral1.png", "ariaHat.png"]);
        assert!(chat_base("AriaChatName", "cAriaOther", false).is_none());
        assert_eq!(chat_base("aria_chat_name", "aria_chat", false), Some("aria"));
    }

    #[test]
    fn shared_sprite_tags_use_individual_names() {
        let temp = tempfile::tempdir().unwrap();
        let game = temp.path().join("game");
        let sprites = game.join("images/sprite");
        fs::create_dir_all(&sprites).unwrap();
        for file in ["beaDefault.png", "nimaDefault.png", "sukiaDefault.png", "suki_hair.png", "suki_Base_Skin.png"] {
            fs::write(sprites.join(file), []).unwrap();
        }
        fs::write(game.join("script.rpy"), r#"
define Nima = Character("NimaName", image="sprite")
define Bea = Character("BeaName", image="sprite")
define Suki = Character("SukiName", image="sprite")
"#).unwrap();
        let cast = extract_characters(temp.path(), "game");
        let portrait = |name: &str| cast.iter().find(|c| c.name == name).unwrap().image_url.as_deref();
        assert!(portrait("Nima").unwrap().ends_with("nimaDefault.png"));
        assert!(portrait("Bea").unwrap().ends_with("beaDefault.png"));
        assert_eq!(portrait("Suki"), None);
        assert!(is_non_character_image("art/character/van/special/scene_1/robin.png"));
    }

    #[test]
    fn layered_defaults_clear_unused_choices_between_characters() {
        let mut defs = super::super::image_defs::Definitions::default();
        defs.scan(r#"
layeredimage aldous:
    group face:
        attribute neutral default:
            "aldous/E01.webp"
layeredimage brisa:
    group body:
        attribute pose:
            "brisa/B0201.webp"
    group accessory:
        attribute scarf:
            "brisa/scarf.webp"
        attribute none default Null()
    group face:
        attribute angry default:
            "brisa/E05.webp"
"#);
        assert_eq!(defs.plan("brisa", &[]).unwrap().paths, ["brisa/B0201.webp", "brisa/E05.webp"]);
    }

    #[test]
    fn test_extract_characters_from_dir() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();
        let script = game_dir.join("characters.rpy");
        fs::write(
            &script,
            r##"
define mc = Character("Hero", color="#fff")
define rival = Character("Rival", color="#f00")
"##,
        )
        .unwrap();

        let chars = extract_characters(temp.path(), "test-game");
        assert_eq!(chars.len(), 2);
        assert_eq!(chars[0].name, "Hero");
        assert_eq!(chars[0].role, "protagonist");
        assert_eq!(chars[1].name, "Rival");
        assert_eq!(chars[1].role, "main");
    }

    #[test]
    fn test_dialogue_counting_and_sort_order() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();
        let script = game_dir.join("script.rpy");
        fs::write(
            &script,
            r##"
define mc = Character("Hero", color="#fff")
define bob = Character("Bob", color="#0f0")
define alice = Character("Alice", color="#00f")

label start:
    mc "I am the protagonist."
    bob "Hey there."
    alice "Hello everyone!"
    alice "I talk a lot in this visual novel."
    alice "Another line from Alice."
"##,
        )
        .unwrap();

        let chars = extract_characters(temp.path(), "test-dialogue-sort");
        assert_eq!(chars.len(), 3);

        // 1. Hero is protagonist -> 1st
        assert_eq!(chars[0].name, "Hero");
        assert_eq!(chars[0].role, "protagonist");

        // 2. Alice has 3 lines vs Bob's 1 line -> Alice is sorted before Bob
        assert_eq!(chars[1].name, "Alice");
        assert!(chars[1].notes.as_ref().unwrap().contains("Lines: 3"));
        assert!(chars[1].description.as_ref().unwrap().contains("3 spoken dialogue lines"));

        // 3. Bob has 1 line
        assert_eq!(chars[2].name, "Bob");
        assert!(chars[2].notes.as_ref().unwrap().contains("Lines: 1"));
    }

    #[test]
    fn test_layered_image_parsing_and_part_avoidance() {
        let script = r##"
layeredimage friend:
    group body:
        attribute body default:
            "Friend/body.webp"

    group clothes:
        attribute coat default:
            "Friend/coat.webp"
    group head:
        attribute base default:
            "Friend/base.webp"
        attribute calm:
            "Friend/calm.webp"
"##;
        let mut defs = super::super::image_defs::Definitions::default();
        defs.scan(script);
        let friend_layers = defs.plan("friend", &[]).unwrap().paths;
        assert_eq!(friend_layers.len(), 3);
        assert_eq!(friend_layers[0], "Friend/body.webp");
        assert_eq!(friend_layers[1], "Friend/coat.webp");
        assert_eq!(friend_layers[2], "Friend/base.webp");

        assert!(is_isolated_expression_or_part("E10.webp"));
        assert!(is_isolated_expression_or_part("head.png"));
        assert!(is_isolated_expression_or_part("body.png"));
        assert!(is_complete_or_pose_sprite("P0101.webp"));
        assert!(is_complete_or_pose_sprite("thistle_full.png"));
    }

    #[test]
    fn test_multiline_dynamic_and_namespaced_definitions() {
        let script = r##"
default player_name = "Robin"
define e = Character(
    "Pippa",
    color="#c8ffc8",
    image="pippa",
)
define pc = DynamicCharacter("player_name", color="#ffffff")
define character.s = Character("Juniper (the artist)", color="#ffc8c8")
"##;
        let mut defaults = HashMap::new();
        let mut inputs = HashMap::new();
        scan_script_context(script, &mut defaults, &mut inputs);
        let mut out = Vec::new();
        let mut idx = 0;
        parse_characters_from_source(script, &defaults, &mut out, &mut idx, &Default::default());

        let by_var: HashMap<&str, &ExtractedCharacter> = out.iter().map(|c| (c.var_name.as_str(), c)).collect();
        assert_eq!(by_var["e"].name, "Pippa");
        assert_eq!(by_var["e"].color.as_deref(), Some("#c8ffc8"));
        assert_eq!(by_var["e"].image_tag.as_deref(), Some("pippa"));
        assert_eq!(by_var["pc"].role, "protagonist");
        assert_eq!(by_var["s"].name, "Juniper (the artist)");

        // End to end, the protagonist takes the default player name.
        let temp = tempfile::tempdir().unwrap();
        fs::create_dir_all(temp.path().join("game")).unwrap();
        fs::write(temp.path().join("game/script.rpy"), script).unwrap();
        let chars = extract_characters(temp.path(), "g");
        assert_eq!(chars[0].name, "Robin");
        assert_eq!(chars[0].role, "protagonist");
    }

    #[test]
    fn test_merge_needs_more_than_a_shared_colour_or_surname() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("game");
        fs::create_dir_all(&game_dir).unwrap();
        fs::write(
            game_dir.join("script.rpy"),
            r##"
define a = Character("Anna Smith", color="#88aaff")
define j = Character("John Smith", color="#88aaff")
define doc = Character("Doc", color="#aa3355")
define oda = Character("Thistle", color="#aa3355")
define tm = Character("Teacher Vesper", color="#225511")
define sm = Character("Sr Vesper", color="#119955")
"##,
        )
        .unwrap();

        let chars = extract_characters(temp.path(), "g");
        let names: Vec<&str> = chars.iter().map(|c| c.name.as_str()).collect();
        // Same colour + same surname, but two different people.
        assert!(names.contains(&"Anna Smith") && names.contains(&"John Smith"), "{names:?}");
        // Placeholder intro name + same colour: one person, with a spoiler-guarded reveal.
        let doc = chars.iter().find(|c| c.name == "Doc").expect("Doc kept as the known name");
        assert_eq!(doc.revealed_name.as_deref(), Some("Thistle"));
        assert!(!names.contains(&"Thistle"));
        // Title variants: one person, alias only (not a story reveal).
        let vespers: Vec<_> = chars.iter().filter(|c| c.name.contains("Vesper")).collect();
        assert_eq!(vespers.len(), 1);
        assert!(vespers[0].revealed_name.is_none());
        assert!(vespers[0].aliases.as_deref().unwrap_or("").contains("Vesper"));
        // Ids are unique.
        let ids: HashSet<&str> = chars.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids.len(), chars.len());
        // Generic role nouns ("Clerk") must not merge distinct NPCs ("Busy Clerk").
        assert!(!has_shared_core_name("Busy Clerk", "Clerk"));
        assert!(!has_shared_core_name("Sleepy Wolf", "Wolf"));
    }

    #[test]
    fn test_portrait_filter_ignores_install_location() {
        // An install folder named like a filtered asset folder must not hide every sprite.
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("Backgrounds & GUI").join("bg").join("game");
        fs::create_dir_all(game_dir.join("images/rival")).unwrap();
        fs::create_dir_all(game_dir.join("images/bg")).unwrap();
        fs::write(game_dir.join("images/rival/rival_normal.png"), b"x").unwrap();
        fs::write(game_dir.join("images/bg/rival_room.png"), b"x").unwrap();
        fs::write(game_dir.join("script.rpy"), "define r = Character(\"Rival\", color=\"#f00\")\n").unwrap();

        let chars = extract_characters(&temp.path().join("Backgrounds & GUI").join("bg"), "g");
        assert_eq!(chars.len(), 1);
        let portrait = chars[0].image_url.as_deref().expect("portrait found");
        assert!(portrait.ends_with("rival_normal.png"), "{portrait}");
    }

    #[test]
    fn test_contains_whole_word_boundary_matching() {
        assert!(!contains_whole_word("the boat slid into the dark", "ark"));
        assert!(!contains_whole_word("two dogs bark at the gate", "ark"));
        assert!(!contains_whole_word("the map marks the spot", "ark"));
        assert!(!contains_whole_word("a spark caught the wick", "ark"));
        assert!(contains_whole_word("Ark was standing there", "ark"));
        assert!(contains_whole_word("Who is Ark?", "ark"));
        assert!(contains_whole_word("Yes, Ark.", "ark"));
        assert!(contains_whole_word("q\x19X\x03\x00\x00\x00Arkq\x1b", "ark"));
        assert!(contains_whole_word("Doc: Hello", "doc"));
    }

    #[test]
    fn test_persona_name_is_alias_not_reveal() {
        // A tabletop persona defined under a related variable is an alias of the real
        // character, not a story "reveal" of their true name.
        let mut defs = String::from(
            "define Pel = Character('Pellam', color=\"#c04d10\")\n\
             define Pel_r = Character('Pellam', color=\"#c04d10\", window_background=\"textbox_a.png\")\n\
             define Dor_r = Character('Dorian', color=\"#2a6f97\", window_background=\"textbox_a.png\")\n\
             define Vand_r = Character('Vandrel', color=\"#6a4c93\", window_background=\"textbox_a.png\")\n\
             define Pel2_pr = Character('Zorble', color=\"#c04d10\", window_background=\"textbox_a.png\")\n\
             label start:\n",
        );
        for _ in 0..30 {
            defs.push_str("    Pel \"Hello.\"\n");
        }
        defs.push_str("    Pel2_pr \"I'm a bard.\"\n");
        let mut raw = Vec::new();
        let mut idx = 0;
        parse_characters_from_source(&defs, &HashMap::new(), &mut raw, &mut idx, &Default::default());
        count_script_dialogue_lines(&[defs.clone()], &mut raw);
        let merged = merge_and_filter_characters(raw, &HashMap::new());
        let pellam = merged.iter().find(|c| c.name == "Pellam").expect("Pellam keeps his name");
        assert_eq!(pellam.revealed_name, None);
        assert_eq!(pellam.aliases.as_deref(), Some("Zorble"));
        assert_eq!(pellam.line_count, 31);
        assert!(merged.iter().all(|c| c.name != "Zorble"));
        // A textbox shared by many speakers does not make them one person.
        assert!(merged.iter().any(|c| c.name == "Dorian"));
    }

    #[test]
    fn test_variable_names_and_side_images() {
        let src = "$ MC = Character(player_name, color=\"#ffffff\")\n\
                   define MC_r = Character('%(player_name)s', color=\"#ffffff\")\n\
                   define MC_l = Character('player_name', color=\"#ffffff\")\n\
                   $ X = Character(persistent.nickname, color=\"#123456\")\n\
                   define Rich = Character('Thaddeus', color=\"#e22134\", show_side_image=\"Thaddeus_Portrait\")\n";
        let mut raw = Vec::new();
        let mut idx = 0;
        parse_characters_from_source(src, &HashMap::new(), &mut raw, &mut idx, &Default::default());
        let merged = merge_and_filter_characters(raw, &HashMap::new());
        let names: Vec<&str> = merged.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Protagonist", "Thaddeus"]);
        assert_eq!(merged[1].image_tag.as_deref(), Some("Thaddeus_Portrait"));
    }

    #[test]
    fn test_redefined_speaker_counts_lines_once() {
        let src = "define Pp = Character('Oswin', color=\"#224466\")\n\
                   label a:\n    $ Pp = Character('Oswin', color=\"#224466\")\n    Pp \"One.\"\n    Pp \"Two.\"\n";
        let mut raw = Vec::new();
        let mut idx = 0;
        parse_characters_from_source(src, &HashMap::new(), &mut raw, &mut idx, &Default::default());
        count_script_dialogue_lines(&[src.to_string()], &mut raw);
        let merged = merge_and_filter_characters(raw, &HashMap::new());
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].line_count, 2);
    }

    #[test]
    fn test_portrait_prefers_portrait_folder_over_event_art() {
        let mk = |rel: &str| ImageEntry {
            path: PathBuf::from(format!("/game{rel}")),
            rel_lower: rel.to_lowercase(),
            archived: None,
        };
        let images = vec![
            mk("/art/character/pel/Pellam_Adult/frame01.png"),
            mk("/art/character/xyz/Pellam_Modest.png"),
            mk("/art/character/pel/portrait/Pellam_A.png"),
        ];
        let ambiguous = [mk("/art/character/dor/other/MC_Base.png"), mk("/art/Atrium/mc.png")];
        assert!(find_portrait(&GameFiles::default(), &ambiguous, "Protagonist", None, "mc", &[], &HashSet::new()).is_none());
        let got = find_portrait(&GameFiles::default(), &images, "Pellam", None, "Pel", &[], &HashSet::new()).unwrap();
        assert!(got.ends_with("portrait/Pellam_A.png"), "{got}");
        let claimed = HashSet::from([got]);
        assert!(find_portrait(&GameFiles::default(), &images[2..], "Pellam", None, "Pel", &[], &claimed).is_none());
        assert!(is_non_character_image("/art/character/special/snapshots/pel/x.png"));
        assert!(is_non_character_image("/art/character/dor/doriancellar_bg.png"));
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires local games in VNCOVE_ART_GAMES"]
fn real_native_portraits() {
    let roots = std::env::var_os("VNCOVE_ART_GAMES").unwrap();
    let cache = tempfile::tempdir().unwrap();
    for (i, root) in std::env::split_paths(&roots).enumerate() {
        let dir = cache.path().join(i.to_string());
        let cast = extract_characters_with(&SaveCtx { game_id: "probe", game_path: &root, sandboxed: true, app_data: None }, &[], Some(&dir));
        let mut counts = std::collections::BTreeMap::new();
        for person in &cast {
            let Some(source) = person.notes.as_deref().and_then(|n| n.split("Appearance: ").nth(1))
                .and_then(|s| s.split(" | ").next()) else { continue };
            *counts.entry(source).or_insert(0) += 1;
            let path = person.image_url.as_deref().unwrap();
            if source == "Latest save" { println!("save: {} {}",person.name, path.rsplit('/').next().unwrap()); }
            for item in path.trim_start_matches("composite:").split('|') {
                assert!(Path::new(item).is_file());
            }
        }
        println!("fixture {i}: {} people {counts:?}", cast.len());
        assert!(!cast.is_empty());
    }
}

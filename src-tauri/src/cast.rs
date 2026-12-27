//! Combining cast lists from different sources (VNDB, a local script scan, manual entries)
//! so that syncing one source never throws away what another one contributed.

use crate::db::GameCharacter;

fn norm(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Every name a character is known by, normalized.
fn name_keys(c: &GameCharacter) -> Vec<String> {
    let mut keys = vec![norm(&c.name)];
    if let Some(r) = &c.revealed_name {
        keys.push(norm(r));
    }
    if let Some(a) = &c.aliases {
        keys.extend(a.split(',').map(norm));
    }
    keys.retain(|k| !k.is_empty());
    keys
}

fn given_name(c: &GameCharacter) -> Option<String> {
    let mut words = c.name.split_whitespace();
    let first = words.next()?;
    words.next()?; // only multi-word names have a separate given name
    let n = norm(first);
    (n.chars().count() >= 3).then_some(n)
}

/// Whether two records describe the same character: a shared name / alias / revealed name,
/// or a script that calls "Aria Vance" just "Aria".
pub fn same_person(a: &GameCharacter, b: &GameCharacter) -> bool {
    let (ka, kb) = (name_keys(a), name_keys(b));
    if ka.iter().any(|k| kb.contains(k)) {
        return true;
    }
    let short_form = |full: &GameCharacter, other: &GameCharacter| {
        given_name(full).map(|g| g == norm(&other.name)).unwrap_or(false)
    };
    short_form(a, b) || short_form(b, a)
}

fn add_alias(aliases: &mut Option<String>, alias: &str, own_name: &str) {
    let alias = alias.trim();
    if alias.is_empty() || alias.eq_ignore_ascii_case(own_name) {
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

fn unique_lead(cast: &[GameCharacter]) -> Option<usize> {
    let mut leads = cast.iter().enumerate().filter(|(_, c)| c.role == "protagonist");
    let (index, _) = leads.next()?;
    leads.next().is_none().then_some(index)
}

pub(crate) fn placeholder_pair(primary: &[GameCharacter], secondary: &[GameCharacter]) -> Option<(usize, usize)> {
    unique_lead(primary).zip(unique_lead(secondary))
        .filter(|&(a, b)| primary[a].name == "Protagonist" || secondary[b].name == "Protagonist")
}

/// Merge `secondary` into `primary`. Characters found in both keep the primary record,
/// enriched with whatever only the secondary knew (portrait, met status, aliases, revealed
/// name, scan notes, reader notes). Characters only in `secondary` are appended.
pub fn merge_cast(primary: Vec<GameCharacter>, secondary: Vec<GameCharacter>) -> Vec<GameCharacter> {
    let mut out = primary;
    let primary_len = out.len();

    // A player-named protagonist often has no literal script name. Only
    // resolve the placeholder by role when each source has exactly one lead.
    let lead = placeholder_pair(&out, &secondary);
    for (index, s) in secondary.into_iter().enumerate() {
        let target = out[..primary_len].iter().position(|p| same_person(p, &s))
            .or_else(|| lead.filter(|&(_, b)| b == index).map(|(a, _)| a));
        match target.map(|i| &mut out[i]) {
            Some(p) => {
                if p.image_url.is_none() {
                    p.image_url = s.image_url;
                }
                p.is_met = p.is_met || s.is_met;
                let own = p.name.clone();
                if s.name != "Protagonist" {
                    add_alias(&mut p.aliases, &s.name, &own);
                }
                if let Some(extra) = &s.aliases {
                    for part in extra.split(',') {
                        add_alias(&mut p.aliases, part, &own);
                    }
                }
                if p.revealed_name.is_none() {
                    p.revealed_name = s.revealed_name;
                }
                if p.notes.is_none() {
                    p.notes = s.notes;
                }
                if p.user_notes.is_none() {
                    p.user_notes = s.user_notes;
                }
            }
            None => out.push(s),
        }
    }

    for (i, c) in out.iter_mut().enumerate() {
        c.sort_order = i as i64;
    }
    out
}

/// Who in `cast` is `old` under another entry, if exactly one can be.
pub fn successor<'a>(old: &GameCharacter, cast: &'a [GameCharacter]) -> Option<&'a GameCharacter> {
    let mut same = cast.iter().filter(|c| same_person(c, old));
    match (same.next(), same.next()) {
        (Some(one), None) => Some(one),
        (None, _) => placeholder_pair(cast, std::slice::from_ref(old)).map(|(lead, _)| &cast[lead]),
        _ => None,
    }
}

/// Characters that came from a local script scan (as opposed to VNDB or a manual entry).
pub fn is_local_scan(c: &GameCharacter) -> bool {
    c.vndb_id.is_none() && c.id.contains("-local-")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(id: &str, name: &str) -> GameCharacter {
        GameCharacter {
            id: id.into(),
            game_id: "g".into(),
            vndb_id: None,
            name: name.into(),
            original_name: None,
            role: "main".into(),
            voice_actor: None,
            description: None,
            image_url: None,
            blood_type: None,
            height: None,
            spoiler_level: 0,
            notes: None,
            sort_order: 0,
            aliases: None,
            revealed_name: None,
            is_met: false,
            user_notes: None,
            pinned_save_id: None,
        }
    }

    #[test]
    fn merges_only_an_unambiguous_protagonist_placeholder() {
        let lead = |name: &str| GameCharacter { role: "protagonist".into(), ..ch(name, name) };
        let merged = merge_cast(vec![lead("Orrin")], vec![lead("Protagonist")]);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].name, "Orrin");
        assert!(merged[0].aliases.is_none());
        assert_eq!(merge_cast(vec![lead("Orrin"), lead("Ari")], vec![lead("Protagonist")]).len(), 3);
        assert_eq!(merge_cast(vec![lead("Orrin")], vec![lead("Ari")]).len(), 2);
    }

    #[test]
    fn scan_enriches_vndb_records_instead_of_replacing_them() {
        let mut aria = ch("g-c1", "Aria Vance");
        aria.vndb_id = Some("c1".into());
        aria.description = Some("Chief Navigator.".into());
        let mut brandt = ch("g-c2", "Douglas Brandt");
        brandt.vndb_id = Some("c2".into());
        brandt.image_url = Some("https://example.invalid/brandt.jpg".into());

        let mut local_aria = ch("g-local-aria", "Aria");
        local_aria.image_url = Some("/games/x/images/aria.png".into());
        local_aria.is_met = true;
        local_aria.notes = Some("Lines: 120 | Ren'Py var: a".into());
        let mut local_brandt = ch("g-local-brandt", "Brandt");
        local_brandt.image_url = Some("/games/x/images/brandt.png".into());
        let guard = ch("g-local-guard", "Guard");

        let merged = merge_cast(vec![aria, brandt], vec![local_aria, local_brandt, guard]);

        assert_eq!(merged.len(), 4);
        assert_eq!(merged[0].id, "g-c1");
        assert_eq!(merged[0].description.as_deref(), Some("Chief Navigator."));
        assert_eq!(merged[0].image_url.as_deref(), Some("/games/x/images/aria.png"));
        assert!(merged[0].is_met);
        assert_eq!(merged[0].aliases.as_deref(), Some("Aria"));
        assert_eq!(merged[0].notes.as_deref(), Some("Lines: 120 | Ren'Py var: a"));
        // "Brandt" is a surname, not Douglas Brandt's given name: kept as its own entry
        // rather than guessed at, and the VNDB portrait is untouched.
        assert_eq!(merged[1].image_url.as_deref(), Some("https://example.invalid/brandt.jpg"));
        assert_eq!(merged[2].name, "Brandt");
        assert_eq!(merged[3].name, "Guard");
        assert_eq!(merged.iter().map(|c| c.sort_order).collect::<Vec<_>>(), vec![0, 1, 2, 3]);
    }

    #[test]
    fn matches_on_alias_and_revealed_name() {
        let mut doc = ch("g-local-doc", "Doc");
        doc.revealed_name = Some("Thistle".into());
        let thistle = ch("g-c9", "Thistle");
        assert!(same_person(&doc, &thistle));

        let mut lyra = ch("g-c3", "Lyra");
        lyra.aliases = Some("Unit 7, The AI".into());
        assert!(same_person(&lyra, &ch("x", "unit-7")));
        assert!(!same_person(&lyra, &ch("x", "Lyle")));
    }
}

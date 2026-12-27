import type { GalleryImage, GameCharacter } from '../types';
import { abbreviates, classifyFromName, isSceneBackgroundFilename, SPRITE_PART_WORDS, SPRITE_ROOT_WORDS, UI_WORDS, wordTokens } from './artClassify';
import { classifySpriteKind } from './artLayers';

export function isLocalizedDuplicate(folder: string): boolean {
  return /^tl\/[^/]+(?:\/|$)/i.test(folder.replace(/\\/g, '/'));
}

/** Words that mark an image as a likely spoiler when they appear as a whole word in its path. */
const SPOILER_WORDS = new Set([
  'end', 'ending', 'endings', 'true', 'bad', 'epilogue', 'finale', 'hcg', 'hcgs', 'nsfw', 'adult',
  'event', 'events',
]);

/** Whole-word check: "friend.png" and "weekend.png" are not endings. */
function artLooksSpoilerish(img: GalleryImage): boolean {
  if (img.category === 'event') return true;
  const segments = `${img.folder || ''}/${img.name.replace(/\.\w+$/, '')}`.split('/').filter(Boolean);
  return segments.some((seg) => seg.toLowerCase() === 'h' || wordTokens(seg).some((t) => SPOILER_WORDS.has(t)));
}

/** Floor spoiler from category/path so a stale DB `0` cannot unhide events/endings. */
export function effectiveSpoilerLevel(img: GalleryImage): 0 | 1 | 2 {
  const cat = (img.category || '').toLowerCase();
  let floor: number = img.spoiler_level ?? 0;
  if (cat === 'event') floor = Math.max(floor, 2);
  else if (cat === 'cg') floor = Math.max(floor, 1);
  if (artLooksSpoilerish(img)) {
    // Ending / adult path tokens are major; plain CG floor stays minor.
    const segments = `${img.folder || ''}/${img.name.replace(/\.\w+$/, '')}`
      .split('/')
      .filter(Boolean);
    const major = segments.some(
      (seg) =>
        seg.toLowerCase() === 'h' ||
        wordTokens(seg).some((t) =>
          ['true', 'bad', 'ending', 'endings', 'epilogue', 'finale', 'hcg', 'hcgs', 'nsfw', 'adult'].includes(t)
        )
    );
    floor = Math.max(floor, major || cat === 'event' ? 2 : 1); // major endings / events → 2
  }
  return floor >= 2 ? 2 : floor === 1 ? 1 : 0;
}

export function normalizeImage(img: GalleryImage): GalleryImage {
  const folder = (img.folder || '').replace(/\\/g, '/').replace(/^\.\/?/, '');
  // Path wins over a stale DB category so the shelf stays correct before reclassify runs.
  const category = classifyFromName(`${folder}/${img.name}`).toLowerCase() || 'other';
  const next = { ...img, folder, category };
  return { ...next, spoiler_level: effectiveSpoilerLevel(next) };
}

function normalizeKey(s: string): string {
  return s
    .replace(/ŷ/gi, 'y')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]/g, '');
}

/** Pull `Ren'Py var: Oda` from character notes written by the cast scan. */
function extractRenpyVar(notes: string | null | undefined): string | null {
  if (!notes) return null;
  const m = notes.match(/ren'py var:\s*([^\s|,;]+)/i);
  return m?.[1] || null;
}

/** Folder id under a cast root (`art/character/mord/clothes` → `mord`). */
function castFolderCode(folder: string): string | null {
  const segments = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  for (let i = 0; i < segments.length; i++) {
    const tokens = wordTokens(segments[i]);
    if (!tokens.some((t) => SPRITE_ROOT_WORDS.has(t))) continue;
    // NPC is a shared bucket. The individual may have a subfolder, or
    // be identified only by the filename and the gallery's character link.
    const next = segments[i + (/^npcs?$/i.test(segments[i + 1]) ? 2 : 1)];
    if (!next) return null;
    const nextTokens = wordTokens(next);
    if (nextTokens.some((t) => SPRITE_PART_WORDS.has(t) || UI_WORDS.has(t))) return null;
    const code = normalizeKey(next);
    return code || null;
  }
  return null;
}

export function characterMatchKeys(char: GameCharacter): Array<{ key: string; weight: number }> {
  const keys: Array<{ key: string; weight: number }> = [];
  const push = (raw: string, weight: number, minLen: number) => {
    const key = normalizeKey(raw);
    if (key.length < minLen) return;
    if (
      [
        'the', 'and', 'protagonist', 'player', 'mc', 'protag', 'mr', 'ms', 'nurse', 'guard', 'narrator',
        'art', 'image', 'images', 'sprite', 'sprites', 'char', 'character', 'characters', 'cast',
        'gui', 'ui', 'archive', 'bg', 'cg', 'event', 'scene', 'scenes', 'other', 'special', 'phone',
        'monster', 'static',
      ].includes(key)
    ) {
      return;
    }
    if (!keys.some((k) => k.key === key)) keys.push({ key, weight });
  };
  push(char.name, 100, 3);
  for (const word of char.name.split(/\s+/)) {
    if (word.endsWith("'s") || word.endsWith('’s')) continue;
    push(word, 80, 3);
  }
  for (const a of (char.aliases || '').split(',')) push(a.trim(), 90, 3);
  const renpyVar = extractRenpyVar(char.notes);
  if (renpyVar) {
    const base = normalizeKey(renpyVar.split('_')[0] || renpyVar);
    if (base.length >= 2) push(base, 70, 2);
  }
  return keys;
}

function renpyBaseKey(notes?: string | null): string {
  const renpy = extractRenpyVar(notes || '');
  if (!renpy) return '';
  return normalizeKey(renpy.split('_')[0] || renpy);
}

/** True when this character’s Ren'Py id owns the cast folder (`Oda` → `oda`). */
function renpyOwnsCastCode(notes: string | null | undefined, code: string): boolean {
  return renpyBaseKey(notes) === code;
}

export function imageMatchesKeys(
  img: GalleryImage,
  keys: Array<{ key: string; weight: number }>,
  charId?: string,
  charName?: string,
  charNotes?: string | null
): boolean {
  const cat = (img.category || 'other').toLowerCase();
  if (cat === 'bg' || cat === 'ui') return false;
  const stem = img.name.includes('.') ? img.name.slice(0, img.name.lastIndexOf('.')) : img.name;
  if (isSceneBackgroundFilename(stem)) return false;
  const folder = img.folder || '';
  const code = castFolderCode(folder);

  // character_id links are often wrong across scene packs — when a cast folder
  // is present, require it to agree with this character's keys.
  if (charId && img.character_id && img.character_id === charId) {
    if (!code) return true;
    if (renpyOwnsCastCode(charNotes, code)) return true;
    const agrees = keys.some(({ key, weight }) => {
      if (code === key) return true;
      return weight >= 70 && abbreviates(code, key);
    });
    if (agrees) return true;
    // Fall through — may still match via name tokens if not under a cast tree.
  }
  if (charName && (img.character_name || '').toLowerCase() === charName.toLowerCase()) {
    if (!code) return true;
  }
  if (keys.length === 0) return false;

  const tokens = new Set([...wordTokens(stem), ...folder.split('/').flatMap(wordTokens)]);
  const segments = folder
    .split('/')
    .filter(Boolean)
    .map((s) => normalizeKey(s));

  // Cast-folder code is authoritative: `pel/*` never counts as Vandrel, etc.
  if (code) {
    // Ren'Py owner wins (`oda` folder → Odalys, not the side character also named "Oda").
    if (renpyOwnsCastCode(charNotes, code)) return true;
    for (const { key, weight } of keys) {
      if (code === key) {
        // Bare short display names without matching Ren'Py must not steal cast trees.
        if (key.length <= 3 && charNotes && !renpyOwnsCastCode(charNotes, code)) continue;
        return true;
      }
      // Short cast id ↔ full name (`pel` ↔ `pellam`), name keys only.
      if (weight >= 80 && abbreviates(code, key)) return true;
    }
    return false;
  }

  for (const { key } of keys) {
    if (key.length < 3) continue;
    if (segments.includes(key) || tokens.has(key)) return true;
    const nstem = normalizeKey(stem);
    // Require a token boundary — avoid `dar` matching `darkroom` / `dan` matching `dancing`.
    if (nstem === key || nstem.startsWith(`${key}_`) || nstem.endsWith(`_${key}`)) return true;
  }
  return false;
}

/** CGs, H-events, and cast scene packs — gated by reading progress for soft unlock. */
export function isStoryBeatArt(img: GalleryImage): boolean {
  const cat = (img.category || '').toLowerCase();
  if (cat === 'cg' || cat === 'event') return true;
  if (cat === 'sprite' && classifySpriteKind(img) === 'scene_layer') return true;
  return false;
}

export function artCharacterResolver(characters: GameCharacter[]) {
  const byId = new Map(characters.map((c) => [c.id, c]));
  const byName = new Map(characters.map((c) => [c.name.toLowerCase(), c]));
  // Prefer DB links; only run path heuristics for still-unlinked cast art.
  const keyed = characters.map((char) => ({ char, keys: characterMatchKeys(char) }));

  return (img: GalleryImage): GameCharacter | null => {
    const cat = (img.category || 'other').toLowerCase();
    if (cat === 'bg' || cat === 'ui') return null;
    const stem = img.name.includes('.') ? img.name.slice(0, img.name.lastIndexOf('.')) : img.name;
    if (isSceneBackgroundFilename(stem)) return null;
    // Some games put sprites directly under images/<name> without a sprite root.
    if (cat === 'other') {
      const folder = img.folder?.split('/').filter(Boolean).pop()?.toLowerCase();
      const folderOwner = folder && byName.get(folder);
      if (folderOwner) return folderOwner;
      // Flat source layers such as images/nell blue smile.png often
      // have no stored character or sprite classification. Match below.
    }

    const code = castFolderCode(img.folder || '');
    // Prefer the Ren'Py owner of a cast folder over a weak/wrong character_id link
    // (a scan can link `oda/*` to a side character "Oda" instead of Odalys).
    if (code) {
      const owners = keyed.filter(({ char }) => renpyOwnsCastCode(char.notes, code));
      if (owners.length === 1) return owners[0].char;
      if (owners.length > 1) {
        const byExact = owners.find(({ char }) => renpyBaseKey(char.notes) === code);
        if (byExact) return byExact.char;
      }
    }

    if (img.character_id) {
      const linked = byId.get(img.character_id);
      if (linked) {
        if (!code || renpyOwnsCastCode(linked.notes, code) || imageMatchesKeys(img, characterMatchKeys(linked), linked.id, linked.name, linked.notes)) {
          return linked;
        }
      }
    }
    const named = img.character_name ? byName.get(img.character_name.toLowerCase()) : null;
    if (named) return named;

    for (const { char, keys } of keyed) {
      if (keys.length === 0) continue;
      if (imageMatchesKeys(img, keys, char.id, char.name, char.notes)) return char;
    }
    return null;
  };
}

/** A plain `end` counts only on a CG: a folder of sprite layers can be named for where a chapter ends. */
function isEndingOrExplicit(img: GalleryImage): boolean {
  return effectiveSpoilerLevel(img) === 2 || (img.category || '').toLowerCase() === 'cg' && artLooksSpoilerish(img);
}

/** A scene may include a second person even when its folder has a known owner. */
export function hidesCastArt(img: GalleryImage, owner: GameCharacter | null, hidden: Set<string>): boolean {
  if (owner && hidden.has(owner.id)) return true;
  // An ending or explicit image in a character folder nobody is matched to could be anyone's,
  // including someone not met yet.
  if (!owner && hidden.size > 0 && castFolderCode(img.folder || '') && isEndingOrExplicit(img)) return true;
  if (!img.character_id || !hidden.has(img.character_id)) return false;
  // A dedicated wardrobe folder can correct a stale short-name association.
  // For shared scenes or unresolved assets, retain the additional spoiler guard.
  return !owner || isStoryBeatArt(img) || !castFolderCode(img.folder || '');
}

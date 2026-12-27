/**
 * Path → Art Shelf category. Keep in sync with `art::classify_category` in
 * `src-tauri/src/art/mod.rs`.
 */

export const EVENT_WORDS = new Set([
  'hcg', 'hcgs', 'nsfw', 'adult', 'erotica', 'erotic', 'sex', 'sexual', 'fuck', 'fucking',
  'wank', 'milking', 'hentai', 'bj', 'blowjob', 'handy', 'hump', 'cum', 'oral', 'anal',
]);
export const CG_WORDS = new Set([
  'cg', 'cgs', 'ev', 'event', 'events', 'ending', 'endings', 'scene', 'scenes', 'fullart',
  'fullarts', 'still', 'stills', 'cutin', 'cutins', 'illustration', 'illustrations',
]);
export const BG_WORDS = new Set([
  'bg', 'bgs', 'background', 'backgrounds', 'backdrop', 'backdrops', 'location', 'locations',
]);
export const SPRITE_PART_WORDS = new Set([
  'clothes', 'clothing', 'outfit', 'outfits', 'face', 'faces', 'portrait', 'portraits', 'base',
  'expression', 'expressions', 'body', 'bodies', 'hair', 'eyes', 'mouth', 'mouths', 'accessories',
  'eye', 'brow', 'brows', 'eyebrows', 'bangs', 'accessory', 'heads', 'head',
  'layer', 'layers', 'other',
]);
export const SPRITE_ROOT_WORDS = new Set([
  'sprite', 'sprites', 'char', 'character', 'characters', 'actor', 'actors', 'cast', 'bust', 'busts',
]);
export const UI_WORDS = new Set([
  'gui', 'ui', 'button', 'buttons', 'frame', 'frames', 'menu', 'menus', 'interface', 'hud',
  'icon', 'icons', 'cursor', 'cursors', 'textbox', 'namebox', 'scrollbar', 'slot', 'slots',
  'confirm', 'preference', 'preferences', 'nvl', 'emoji', 'emote', 'emotes',
  'hotspot', 'hotspots',
]);
const UI_BG_CHROME_WORDS = new Set([
  'frame', 'frames', 'slot', 'slots', 'button', 'buttons', 'panel', 'panels', 'textbox', 'namebox',
]);
/**
 * Games often shorten a name for its sprite folder: `van` for Vandrel, `ba` for Baron.
 * `code` and `name` are lowercase letters and digits.
 */
export function abbreviates(code: string, name: string): boolean {
  return code.length >= 2 && code.length <= 4 && name.startsWith(code) && name.length - code.length <= 5;
}

/** Folders that look like lowercase ids but are scene / shared roots, not cast codes. */
const RESERVED_NON_CAST = new Set([
  'special', 'extra', 'extras', 'bonus', 'gallery', 'snapshots', 'intro', 'splash', 'kitchen',
  'menu', 'shared', 'common', 'misc', 'phone', 'static', 'archive', 'images', 'image', 'art',
  // Lowercase scene-pack leaves that otherwise look like cast ids (`dor/strip`).
  'strip', 'date', 'kiss', 'shower', 'sauna', 'massage', 'epilogue', 'prologue',
]);

/** Mirror of Rust `art::word_tokens` — CamelCase + non-alnum splits, plus undivided form. */
export function wordTokens(segment: string): string[] {
  const pieces = segment.split(/[^a-zA-Z0-9]+/).filter(Boolean);
  const raw: string[] = [];
  for (const piece of pieces) {
    const chars = [...piece];
    let start = 0;
    for (let i = 1; i < chars.length; i++) {
      const prev = chars[i - 1];
      const cur = chars[i];
      const next = chars[i + 1];
      const boundary =
        (/[a-z]/.test(prev) && /[A-Z]/.test(cur)) ||
        (/[A-Z]/.test(prev) && /[A-Z]/.test(cur) && next !== undefined && /[a-z]/.test(next)) ||
        (/[a-zA-Z]/.test(prev) && /[0-9]/.test(cur)) ||
        (/[0-9]/.test(prev) && /[a-zA-Z]/.test(cur));
      if (boundary) {
        raw.push(chars.slice(start, i).join(''));
        start = i;
      }
    }
    raw.push(chars.slice(start).join(''));
  }
  const tokens = raw
    .map((t) => t.toLowerCase().replace(/\d+$/, ''))
    .filter(Boolean);
  const whole = segment.replace(/[^a-zA-Z0-9]/g, '').toLowerCase().replace(/\d+$/, '');
  if (whole && !tokens.includes(whole)) tokens.push(whole);
  return tokens;
}

export function hasEventToken(tokens: string[]): boolean {
  if (tokens.some((t) => EVENT_WORDS.has(t))) return true;
  return tokens.some((t) =>
    [...EVENT_WORDS].some((e) => e.length >= 4 && t.length > e.length && t.includes(e))
  );
}

/** Exact wardrobe/expression folder (`clothes`, `face`) — not `Sorrel_Date_Clothes`. */
export function isExactSpritePartFolder(name: string): boolean {
  const norm = name.toLowerCase().replace(/[^a-z0-9]/g, '');
  if (SPRITE_PART_WORDS.has(norm)) return true;
  const tokens = wordTokens(name);
  return tokens.length === 1 && SPRITE_PART_WORDS.has(tokens[0]);
}

/**
 * Short cast folder ids (`sor`, `pel`, `van`, `npc`) — not scene packs like `MordanBanquet`.
 * Codes are lowercase in extracts; CamelCase / Title case names are scene titles.
 */
export function isCastIdFolder(name: string): boolean {
  if (!name || name.length > 16) return false;
  if (!/^[a-z][a-z0-9]*$/.test(name)) return false;
  if (RESERVED_NON_CAST.has(name)) return false;
  if (SPRITE_PART_WORDS.has(name) || SPRITE_ROOT_WORDS.has(name)) return false;
  return true;
}

function stemHasPrefix(stem: string, prefix: string): boolean {
  if (stem.length < prefix.length) return false;
  if (stem.slice(0, prefix.length).toLowerCase() !== prefix.toLowerCase()) return false;
  if (stem.length === prefix.length) return true;
  const next = stem[prefix.length];
  return next === '_' || next === '-' || /[A-Z0-9]/.test(next);
}

/** Mirror of Rust `art::is_scene_background_filename`. */
export function isSceneBackgroundFilename(stem: string): boolean {
  const tokens = wordTokens(stem);
  if (tokens.some((t) => UI_BG_CHROME_WORDS.has(t))) return false;
  if (
    tokens.some((t) => t === 'hover' || t === 'idle') &&
    tokens.some((t) => t === 'background' || t === 'backgrounds' || t === 'bg')
  ) {
    return false;
  }
  if (tokens.some((t) => t === 'background' || t === 'backgrounds' || t === 'backdrop' || t === 'backdrops')) {
    return true;
  }
  if (tokens.some((t) => t === 'bg' || (t.startsWith('bg') && t.length <= 3))) return true;
  return stemHasPrefix(stem, 'bg');
}

function categoryFromDirStrong(dir: string): string | null {
  const tokens = wordTokens(dir);
  if (hasEventToken(tokens)) return 'event';
  if (tokens.some((t) => CG_WORDS.has(t))) return 'cg';
  if (tokens.some((t) => UI_WORDS.has(t))) return 'ui';
  if (tokens.some((t) => BG_WORDS.has(t))) return 'bg';
  if (isExactSpritePartFolder(dir)) return 'sprite';
  return null;
}

function categoryFromFileStrong(tokens: string[]): string | null {
  if (hasEventToken(tokens)) return 'event';
  if (tokens.some((t) => CG_WORDS.has(t))) return 'cg';
  if (tokens.some((t) => UI_WORDS.has(t))) return 'ui';
  if (tokens.some((t) => BG_WORDS.has(t))) return 'bg';
  // Filename wardrobe words alone must not beat scene-pack folders (`…/Date_Clothes/06_Vest`).
  return null;
}

/** Fallback / client-side classify — keep in sync with `art::classify_category`. */
export function classifyFromName(rel: string): string {
  const normalized = rel.replace(/\\/g, '/');
  const segments = normalized.split('/').filter(Boolean);
  const file = segments.pop() || '';
  const stem = file.includes('.') ? file.slice(0, file.lastIndexOf('.')) : file;
  const fileTokens = wordTokens(stem);

  if (isSceneBackgroundFilename(stem)) return 'bg';
  if (fileTokens.some((t) => UI_WORDS.has(t) || UI_BG_CHROME_WORDS.has(t))) return 'ui';
  if (
    fileTokens.includes('hover') ||
    (fileTokens.includes('idle') &&
      (segments.some((d) => d.toLowerCase() === 'gallery') ||
        fileTokens.some((t) => t === 'cg' || t === 'characters' || t === 'part'))) ||
    (fileTokens.includes('locked') &&
      (segments.some((d) => d.toLowerCase() === 'gallery') ||
        fileTokens.some((t) => t === 'cg' || t === 'character' || t === 'characters')))
  ) {
    return 'ui';
  }
  if (/^(?:deleteme|areas$)/i.test(stem)) return 'ui';

  for (const dir of segments) {
    if (dir.toLowerCase() === 'h' || hasEventToken(wordTokens(dir))) return 'event';
  }
  if (stem.toLowerCase() === 'h' || hasEventToken(fileTokens)) return 'event';

  for (let i = segments.length - 1; i >= 0; i--) {
    const cat = categoryFromDirStrong(segments[i]);
    if (cat) return cat;
  }

  const fileCat = categoryFromFileStrong(fileTokens);
  if (fileCat) return fileCat;
  if (fileTokens.some((t) => SPRITE_ROOT_WORDS.has(t))) return 'sprite';
  if (stemHasPrefix(stem, 'cg') || stemHasPrefix(stem, 'ev')) return 'cg';

  for (let i = segments.length - 1; i >= 0; i--) {
    const t = wordTokens(segments[i]);
    if (!t.some((x) => SPRITE_ROOT_WORDS.has(x))) continue;
    const singularTree = t.some((x) => x === 'character' || x === 'char') && !t.includes('characters');
    if (singularTree) {
      let rootAt = -1;
      for (let j = segments.length - 1; j >= 0; j--) {
        const tok = wordTokens(segments[j]);
        if (tok.some((x) => x === 'character' || x === 'char') && !tok.includes('characters')) {
          rootAt = j;
          break;
        }
      }
      if (rootAt >= 0) {
        const after = segments.slice(rootAt + 1);
        if (after.length === 0) return 'sprite';
        if (isCastIdFolder(after[0])) {
          if (after.length === 1) return 'sprite';
          if (after.every((s) => isCastIdFolder(s))) return 'sprite';
          return 'cg';
        }
        const nearest = after[after.length - 1];
        if (
          nearest &&
          !wordTokens(nearest).some((x) => SPRITE_ROOT_WORDS.has(x)) &&
          !isExactSpritePartFolder(nearest)
        ) {
          return 'cg';
        }
      }
    }
    return 'sprite';
  }
  return 'other';
}

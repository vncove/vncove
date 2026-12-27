import { appearanceSource, spriteLayout } from './spriteLayout';
import { GalleryImage, GameCharacter } from '../types';
import { classifySpriteKind } from './artLayers';
import { abbreviates, isExactSpritePartFolder } from './artClassify';

export type LookSelections = Record<string, string>;
export interface AssembledLook {
  layout?: GalleryImage['spriteLayout'];
  previewLayers?: (slot: string, path: string) => GalleryImage[];
  options?: { slot: string; selected: string; choices: GalleryImage[]; allowSeparates?: boolean }[];
  id: string;
  title: string;
  pose: string;
  layers: GalleryImage[];
  /** Higher = closer to reading-preferred wardrobe tokens. */
  score: number;
  /** Story beat when this pose first appears. Lower = earlier. */
  storyBeat: number;
  storyLabel?: string;
  /** `bust` = side portrait stack; `full` = standing sprite stack. */
  kind: 'bust' | 'full';
}

export type LookStorySort = 'start' | 'end';

/** Common posture words. Any other `<pose>_base`-style file still counts as its own pose. */
const POSES = ['standing', 'sitting', 'kneeling', 'lying', 'leaning', 'crossed', 'relaxed'];

const CAST_ROOT = /^(character|characters|char|sprite|sprites|cast|actors?|busts?)$/i;
/** Overlay scraps that should never be the primary garment plate. */
const GARMENT_MOD = /(?:^|_)(?:trim|detail|ribs|cuffs|belt|badge|shade|shadow|overlay)(?:_|$)/i;
const HAIR_PIECE = /(?:mane|hairpiece|hair)(?:_|$)/i;

function stem(name: string): string {
  const i = name.lastIndexOf('.');
  return (i > 0 ? name.slice(0, i) : name).toLowerCase();
}

function natural(a: string, b: string): number {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
}

export function castCodeFromFolder(folder: string): string | null {
  const parts = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  const root = parts.findIndex((p) => CAST_ROOT.test(p));
  if (root < 0 || !parts[root + 1] || isExactSpritePartFolder(parts[root + 1])) return null;
  return parts[root + 1].toLowerCase();
}

function poseOf(name: string): string | null {
  const s = stem(name);
  const numbered = s.match(/(?:^|[_-])pose[_-]?(\d+)(?:[_-]|$)/);
  if (numbered) return `pose${numbered[1]}`;
  for (const pose of POSES) {
    if (s === pose || s.startsWith(`${pose}_`) || s.includes(`_${pose}_`)) return pose;
  }
  const custom = s.match(/^([a-z][a-z0-9]*)_(?:base|top|bottom|shoes?|full|face|head)(?:_|$)/);
  if (custom && !/^(?:head|face|portrait|body|hair|top|bottom|shoes?)$/.test(custom[1])) return custom[1];
  return null;
}

function facing(name: string): 'l' | 'r' | '' {
  const s = stem(name);
  if (/(?:^|[_-])(?:l|left)(?:[_-]|$)/.test(s)) return 'l';
  if (/(?:^|[_-])(?:r|right)(?:[_-]|$)/.test(s)) return 'r';
  return '';
}

function isJunk(name: string): boolean {
  return /trim|shade|shadow|overlay|detail|logo|pubes|frame|old$/i.test(stem(name));
}

function isOrphanBase(name: string): boolean {
  return /^(base\d*|body\d*|empty)$/.test(stem(name));
}

export function portraitPreferenceTokens(
  imageUrl: string | null | undefined,
  notes?: string | null
): string[] {
  const tokens = new Set<string>();
  const add = (raw: string, min = 2) => {
    for (const part of raw.toLowerCase().split(/[^a-z0-9]+/)) {
      if (part.length >= min) tokens.add(part);
    }
  };
  const look = notes?.match(/Look:\s*([^|]+)/i)?.[1];
  if (look) add(look);
  if (!imageUrl) return [...tokens];
  // Dossier thumbs are flattened (`art_character_pel_portrait_Pellam_A`) — not wardrobe signal.
  if (!imageUrl.startsWith('composite:') && /\/portraits\/|art_character_/i.test(imageUrl)) {
    return [...tokens];
  }
  const paths = imageUrl.startsWith('composite:')
    ? imageUrl.slice(10).split('|')
    : [imageUrl];
  for (const p of paths) {
    const file = p.replace(/\\/g, '/').split('/').pop() || '';
    add(stem(file), 3);
    const pose = poseOf(file);
    if (pose) tokens.add(pose);
  }
  return [...tokens];
}

export function parseLooksOrder(notes: string | null | undefined): Map<string, number> {
  const out = new Map<string, number>();
  const raw = notes?.match(/LooksOrder:\s*([^|]+)/i)?.[1];
  if (!raw) return out;
  for (const piece of raw.split(',')) {
    const [pose, beat] = piece.trim().split(':');
    const n = Number(beat);
    if (pose && Number.isFinite(n)) out.set(pose.toLowerCase(), n);
  }
  return out;
}

function labelForBeat(beat: number): string | undefined {
  if (beat <= 0 || (beat >= 500 && beat < 9000)) return undefined;
  if (beat >= 9000) return 'Ending';
  if (beat >= 100) return `Chapter ${beat - 100}`;
  return `Day ${beat}`;
}

function beatFor(pose: string, order: Map<string, number>): number {
  // The game's scripts give the story order. A pose they never set sorts in the middle.
  return order.get(pose) ?? (pose === 'portrait' ? 0 : 500);
}

export function sortLooksByStory(
  looks: AssembledLook[],
  direction: LookStorySort = 'start'
): AssembledLook[] {
  const busts = looks.filter((l) => l.kind === 'bust');
  const full = looks.filter((l) => l.kind === 'full');
  const dir = direction === 'start' ? 1 : -1;
  full.sort(
    (a, b) => dir * (a.storyBeat - b.storyBeat) || b.score - a.score || natural(a.title, b.title)
  );
  busts.sort((a, b) => b.score - a.score || natural(a.title, b.title));
  return [...busts, ...full];
}

function scoreName(name: string, preferred: string[]): number {
  if (!preferred.length) return 0;
  const s = stem(name);
  let n = 0;
  for (const tok of preferred) {
    if (s.includes(tok)) n += POSES.includes(tok) || tok === 'smile' ? 3 : 2;
  }
  return n;
}

/** Prefer core garment plates over cuffs/ribs/belt overlays. */
function scoreGarment(name: string, preferred: string[]): number {
  let n = scoreName(name, preferred);
  const s = stem(name);
  if (GARMENT_MOD.test(s)) n -= 12;
  if (/_base_/.test(name) || /_base(?:_|\.|$)/i.test(name)) n += 2;
  // Mild daywear defaults when Look notes are empty.
  if (!preferred.length) {
    if (/casual|shirt|tee(?:_|$)|tank|polo|hoodie|sweater/.test(s)) n += 1.5;
    else if (/armor|costume|gown|harness/.test(s)) n -= 1;
  }
  // Generic tokens like "base" from a cached portrait can otherwise put
  // underwear ahead of the requested shorts. Explicit picker choices still win.
  if (/(?:^|_)(jock(?:strap)?\d*|underwear|undies|briefs|boxers|boxerbrief|lingerie|bra|panties|thong|speedo|sheer|swim\w*|trunks)(?:_|$)/.test(s)) n -= 30;
  if (/(?:^|_)(shorts|slacks|pants|jeans|capris|skirt)(?:_|$)/.test(s)) n += 4;
  for (const token of preferred) {
    if (![...POSES, 'base', 'top', 'bottom'].includes(token) && s.split('_').includes(token)) n += 5;
  }
  // Prefer fewer tokens (tank_r over tank_something_r).
  n -= Math.max(0, s.split('_').length - 4) * 0.25;
  return n;
}

/** Soft default when Look notes don't name an expression. */
function scoreFace(name: string, preferred: string[]): number {
  let n = scoreName(name, preferred);
  const s = stem(name);
  if (/smile/.test(s)) n += 5;
  else if (/smirk|neutral|beaming/.test(s)) n += 3;
  else if (/concerned|annoyed|grimace|rage|wince/.test(s)) n -= 1;
  return n;
}

function sameCanvas(a: GalleryImage, b: GalleryImage): boolean {
  const fa = facing(a.name);
  const fb = facing(b.name);
  if (fa && fb && fa !== fb) return false;
  if (castCodeFromFolder(a.folder || '') !== castCodeFromFolder(b.folder || '')) return false;
  const aw = a.width || 0;
  const ah = a.height || 0;
  const bw = b.width || 0;
  const bh = b.height || 0;
  if (aw && ah && bw && bh) return Math.abs(aw - bw) <= 8 && Math.abs(ah - bh) <= 8;
  return true;
}

function pickBest(
  list: GalleryImage[],
  preferred: string[],
  anchor?: GalleryImage | null,
  scoreFn: (name: string, preferred: string[]) => number = scoreName
): GalleryImage | null {
  let best: GalleryImage | null = null;
  let bestScore = -Infinity;
  for (const img of list) {
    if (anchor && !sameCanvas(anchor, img)) continue;
    const s = scoreFn(img.name, preferred);
    if (
      !best ||
      s > bestScore ||
      (s === bestScore && natural(img.name, best.name) < 0)
    ) {
      best = img;
      bestScore = s;
    }
  }
  return best;
}

/** Expression key from `face_smile_r` / `head_smile_r` → `smile`. */
function expressionKey(name: string): string {
  const s = stem(name).replace(/^(?:face|head)_/, '');
  return s.replace(/_(?:l|r)$/, '').replace(/old$/, '');
}

function hairMatchesFace(img: GalleryImage, face: GalleryImage): boolean {
  if (!sameCanvas(face, img)) return false;
  const s = stem(img.name);
  if (/\/(hair|bangs)$/i.test(img.folder || '')) return true;
  if (!HAIR_PIECE.test(s) && !/_hair_|_bun_|_ponytail_/.test(s)) return false;
  if (s.includes('old') || /glasses|sunglasses|purse|accessory/.test(s)) return false;
  const expr = expressionKey(face.name);
  if (expr && s.startsWith(`face_${expr}_`)) return true;
  if (expr && s.includes(`_${expr}_`)) return true;
  return false;
}

function isHairBehind(name: string): boolean {
  return /(?:^|_)back(?:_|$)/.test(stem(name));
}

/**
 * Mane / hairpiece plates live in `other/`. Back hair stacks behind the entire body;
 * front mane / bangs stack above — otherwise the back hair blanks the head.
 */
function pickHairLayers(
  extras: GalleryImage[],
  face: GalleryImage,
  preferred: string[]
): { behind: GalleryImage[]; front: GalleryImage[] } {
  let pool = extras.filter((img) => hairMatchesFace(img, face));
  // Some games reuse one matching front/back pair for every expression.
  if (!pool.length) {
    const pairs = extras.filter((img) => sameCanvas(img, face) &&
      /^face_.+_hair_(back|front)(?:_[lr])?$/.test(stem(img.name)));
    if (pairs.length === 2 && pairs.some((img) => isHairBehind(img.name)) &&
        pairs.some((img) => !isHairBehind(img.name)) &&
        new Set(pairs.map((img) => stem(img.name).replace(/_hair_(back|front)/, ''))).size === 1) {
      pool = pairs;
    }
  }
  if (!pool.length) return { behind: [], front: [] };

  const rank = (name: string) => {
    const s = stem(name);
    let n = scoreName(name, preferred);
    if (s.includes('mane') || s.includes('front')) n += 3;
    else if (s.includes('_back')) n += 2;
    else if (s.includes('ponytail') || s.includes('bun')) n += 1;
    return n;
  };

  const behindPool = pool.filter((p) => isHairBehind(p.name));
  const frontPool = pool.filter((p) => !isHairBehind(p.name));
  const behind = pickBest(behindPool, preferred, face, (name) => rank(name));
  const front = pickBest(frontPool, preferred, face, (name) => rank(name));
  return {
    behind: behind ? [behind] : [],
    front: front ? [front] : [],
  };
}

/**
 * One pass over the cast’s sprites → bust composites + full-body pose stacks.
 * Skips tiny finished stills that only look right as dossier avatars.
 */
export function assembleCharacterLooks(
  images: GalleryImage[],
  char: GameCharacter,
  castCodes: string[],
  selections: LookSelections = {}
): AssembledLook[] {
  const codes = new Set(castCodes.map((c) => c.toLowerCase()).filter(Boolean));


  const preferred = portraitPreferenceTokens(char.image_url, char.notes);
  const order = parseLooksOrder(char.notes);
  const looks: AssembledLook[] = [];

  /** Finished side portraits (`Pellam_A.png`). A layered `portrait_base` often has no head. */
  const finishedBusts: GalleryImage[] = [];
  const byPose = new Map<string, { bodies: GalleryImage[]; clothes: GalleryImage[] }>();
  const faces: GalleryImage[] = [];
  const hairExtras: GalleryImage[] = [];
  const features: Record<'eyes' | 'brows' | 'mouth', GalleryImage[]> = { eyes: [], brows: [], mouth: [] };
  const charToken = char.name.toLowerCase().replace(/[^a-z0-9]/g, '');

  for (const img of images) {
    if ((img.category || '').toLowerCase() !== 'sprite') continue;
    const folder = (img.folder || '').replace(/\\/g, '/');
    const code = castCodeFromFolder(folder);
    if (!code || !codes.has(code)) continue;

    const kind = classifySpriteKind(img);
    const nearest = folder.split('/').pop()?.toLowerCase() || '';

    if (nearest === 'portrait' || nearest === 'portraits') {
      const s = stem(img.name);
      // Skip modular portrait_base / portrait_top — headless torsos.
      if (s.startsWith('portrait_')) continue;
      if (
        // Finished stills: Pellam_A, Vandrel_B — keep even when small; they have faces.
        /^[a-z]+_[a-d]$/i.test(s) ||
        (charToken.length >= 3 && s.startsWith(`${charToken}_`) && /^[a-d]$/.test(s.slice(charToken.length + 1)))
      ) {
        finishedBusts.push(img);
      }
      continue;
    }

    if (nearest === 'other' || kind === 'detail') {
      const s = stem(img.name);
      if (isJunk(img.name)) continue;
      if (nearest === 'hair' || nearest === 'bangs' || (s.startsWith('face_') && HAIR_PIECE.test(s))) {
        hairExtras.push(img);
      } else if (/^eyes?$/.test(nearest)) {
        features.eyes.push(img);
      } else if (/^(?:eye)?brows?$/.test(nearest)) {
        features.brows.push(img);
      } else if (/^mouths?$/.test(nearest)) {
        features.mouth.push(img);
      }
      continue;
    }

    if (kind === 'expression') {
      // Plates that draw one feature aren't a whole face.
      const s = stem(img.name);
      if (/_(?:eyes?|mouth|brows?)(?:_|$)/.test(s)) continue;
      if (!isJunk(img.name)) faces.push(img);
      continue;
    }
    if (kind !== 'body' && kind !== 'clothes') continue;
    const plainBase = kind === 'body' && /^(base|body)$/.test(stem(img.name)) && img.width && img.height;
    if (isJunk(img.name) || (kind === 'body' && !plainBase && isOrphanBase(img.name))) continue;
    if (kind === 'clothes' && GARMENT_MOD.test(stem(img.name))) continue;
    const pose = poseOf(img.name) || (plainBase || kind === 'clothes' ? 'default' : null);
    if (!pose) continue;

    let bucket = byPose.get(pose);
    if (!bucket) {
      bucket = { bodies: [], clothes: [] };
      byPose.set(pose, bucket);
    }
    if (kind === 'body') bucket.bodies.push(img);
    else bucket.clothes.push(img);
  }

  // Side portrait: finished stills only. portrait_base+top is often a headless torso — never show that.
  const finished = pickBest(finishedBusts, preferred);
  if (finished) {
    looks.push({
      id: `look:${char.id}:bust`,
      title: 'Portrait',
      pose: 'portrait',
      layers: [finished],
      score: 220 + scoreName(finished.name, preferred),
      storyBeat: 0,
      kind: 'bust',
    });
  }

  for (const [pose, { bodies, clothes }] of byPose) {
    const compatible = (body: GalleryImage, layer: GalleryImage) => {
      if (pose === 'default' && (!layer.width || !layer.height)) return false;
      const layerPose = poseOf(layer.name);
      return (!layerPose || layerPose === pose) && sameCanvas(body, layer);
    };
    const viable = bodies.filter((body) => faces.some((face) => compatible(body, face)));
    const body =
      pickBest(
        viable.filter((b) => stem(b.name).includes(`${pose}_base`)),
        preferred
      ) || pickBest(viable, preferred);
    if (!body) continue;

    // A uniform shirt is a top, even when its name also matches a whole outfit.
    const garments = clothes.filter(item => compatible(body, item));
    const tops = garments.filter(item => /(?:^|_)(?:top|shirt|hoodie|blouse)(?:_|$)/.test(stem(item.name)));
    const bottoms = garments.filter(item => /(?:^|_)(?:bottom|pants|jeans|skirt|shorts)(?:_|$)/.test(stem(item.name)));
    const footwear = garments.filter(item => /shoe/.test(stem(item.name)));
    const suits = garments.filter(item => !tops.includes(item) && !bottoms.includes(item) && !footwear.includes(item)
      && /(?:^|_)(?:full_suit|outfit|dress|uniform|gown|sundress)(?:_|$)/.test(stem(item.name)));
    const expressions = faces.filter(item => compatible(body, item));

    const buildLook = (selections: LookSelections): AssembledLook | null => {
      const options: NonNullable<AssembledLook['options']> = [];
      const choose = (slot: string, choices: GalleryImage[], score = scoreGarment) => {
        const selected = choices.find((item) => item.path === selections[`${pose}:${slot}`])
          ?? pickBest(choices, preferred, body, score);
        if (selected && choices.length > 1) options.push({ slot, selected: selected.path, choices });
        return selected;
      };
      let top = choose('Top', tops);
      let bottom = choose('Bottom', bottoms);
      let shoes = choose('Shoes', footwear);
      const outfit = selections[`${pose}:Outfit`];
      const separates = Boolean(top || bottom);
      const fullSuit = suits.find((item) => item.path === outfit) ??
        (!separates || (outfit === undefined && preferred.some((t) => /suit|tuxedo/.test(t)))
          ? pickBest(suits, preferred, body, scoreGarment) : null);
      if (fullSuit) {
        options.length = 0;
        top = bottom = shoes = null;
      }
      if (suits.length && (separates || suits.length > 1)) {
        options.unshift({ slot: 'Outfit', selected: fullSuit?.path ?? '', choices: suits,
          allowSeparates: separates });
      }
      const face = choose('Expression', expressions, scoreFace);
      // Layered bodies are often drawn without heads — never ship a look that would render headless.
      if (!face) return null;

      const hair = pickHairLayers(hairExtras.filter((part) => compatible(body, part)), face, preferred);
      const facialLayers = Object.values(features).map((parts) =>
        pickBest(parts.filter((part) => compatible(body, part)), preferred, face, scoreFace)
      );

      const wardrobe = fullSuit ? [fullSuit] : [bottom, shoes, top];
      const layers = [...hair.behind, body, ...wardrobe, face, ...facialLayers, ...hair.front]
        .filter((layer): layer is GalleryImage => Boolean(layer));
      if (layers.length < 2) return null;

      const storyBeat = beatFor(pose, order);
      return {
        id: `look:${char.id}:${pose}`,
        title: /^pose\d+$/.test(pose) ? `Pose ${pose.slice(4)}` : pose[0].toUpperCase() + pose.slice(1),
        pose,
        options,
        layers,
        score:
          40 +
          scoreName(`${top?.name || fullSuit?.name || ''} ${face?.name || ''}`, preferred) +
          layers.length +
          hair.behind.length * 2 +
          hair.front.length * 4,
        storyBeat,
        storyLabel: labelForBeat(storyBeat),
        kind: 'full',
      };
    };
    const look = buildLook(selections);
    if (look) {
      look.previewLayers = (slot, path) =>
        buildLook({ ...selections, [`${pose}:${slot}`]: path })?.layers ?? look.layers;
      looks.push(look);
    }
  }

  // The engine adapter can provide an ordered composite even for opaque filenames.
  // Resolve every layer against the caller's visible gallery. Never load an unverified path.
  const source = appearanceSource(char.notes);
  if (char.image_url && (source || (char.image_url.startsWith('composite:') &&
      !looks.some((look) => look.kind === 'full')))) {
    const paths = char.image_url.replace(/^composite:/, '').split('|');
    const layout = spriteLayout(char.notes);
    const resolved = paths.map((path) => {
      const normalized = path.replace(/\\/g, '/');
      const matches = images.filter((img) => {
        if (img.path === path) return true;
        const relative = img.folder ? `${img.folder}/${img.name}` : img.name;
        if (normalized.endsWith(`/${relative}`)) return true;
        // Archive portraits are cached with separators flattened to underscores.
        const flat = relative.replace(/[^a-zA-Z0-9._-]/g, '_');
        return source && (normalized.endsWith(`/${flat}`) || normalized.endsWith(`/images_${flat}`));
      });
      return matches.length === 1 ? matches[0] : null;
    });
    const layers = resolved.filter((img): img is GalleryImage => !!img);
    const anchor = layers[0];
    const aligned = layout ? layout.offsets.length === paths.length :
      anchor?.width && anchor.height && layers.every((img) =>
        img.width === anchor.width && img.height === anchor.height);
    if (layers.length === paths.length && aligned && (source || layers.length >= 2) &&
        layers.every((img) => !img.character_id || img.character_id === char.id)) {
      looks.push({ id: `look:${char.id}:composite`, title: source ?? 'Default', pose: 'composite',
        kind: 'full', layers, layout, score: 1000, storyBeat: 0 });
    }
  }
  return sortLooksByStory(looks, 'start');
}

/** Folder ids that are never a cast wardrobe root (scene dumps / misc). */
const NON_CAST_CODES = new Set([
  'special',
  'gallery',
  'npc',
  'mc',
  'tl',
  'other',
  'extra',
  'extras',
  'snapshots',
]);

const folderKey = (raw: string) => raw.toLowerCase().replace(/[^a-z0-9]/g, '');

const speakerKey = (char: GameCharacter) =>
  folderKey(char.notes?.match(/ren'py var:\s*([^\s|,;]+)/i)?.[1]?.split('_')[0] || '');

/** A character's names, aliases and the words in them. In `Dorian's Mom` only `Mom` is theirs. */
function ownNames(char: GameCharacter): string[] {
  return [char.name, ...(char.aliases || '').split(',')].flatMap((name) => {
    const words = name.trim().split(/\s+/);
    const own = words.filter((word) => !/['’]s$/.test(word));
    return own.length < words.length ? own : [name, ...words];
  }).map(folderKey).filter(Boolean);
}

/** Whether the folder `code` is, or could as well be, `other`'s rather than `char`'s. */
function claimsFolder(other: GameCharacter, char: GameCharacter, code: string, folders: Set<string | null>): boolean {
  const theirs = ownNames(other);
  // Two entries for one person, such as `Pellam` and `Phone Pellam`, are one claim.
  if (theirs.includes(folderKey(char.name)) || ownNames(char).includes(folderKey(other.name))) return false;
  const exact = [speakerKey(other), ...theirs];
  return exact.includes(code) ||
    !exact.some((key) => folders.has(key)) && theirs.some((name) => abbreviates(code, name));
}

/** Resolve cast folder codes for a character from notes + linked art (single place). */
export function castCodesFor(
  char: GameCharacter,
  images: GalleryImage[],
  extraKeys: Array<{ key: string }> = [],
  cast: GameCharacter[] = [],
  /** Every image of the title, when `images` holds only some: it shows who has which folder. */
  gallery: GalleryImage[] = images
): string[] {
  const codes = new Set<string>();
  const push = (raw: string | null | undefined) => {
    const k = folderKey(raw || '');
    // Identity tokens only — never swallow mis-tagged scene folders as cast ids.
    if (k.length >= 2 && !NON_CAST_CODES.has(k)) codes.add(k);
  };
  push(speakerKey(char));
  push(char.name);
  for (const a of (char.aliases || '').split(',')) push(a.trim());
  for (const { key } of extraKeys) push(key);

  // A cast folder that abbreviates a name is this character's too, unless they have a folder
  // of their own or it could be someone else's.
  const folders = new Set(gallery.map((img) => castCodeFromFolder(img.folder || '')));
  if (![...codes].some((code) => folders.has(code))) {
    const names = ownNames(char);
    for (const img of images) {
      const code = castCodeFromFolder(img.folder || '');
      if (code && !NON_CAST_CODES.has(code) && names.some((name) => abbreviates(code, name)) &&
          !cast.some((other) => other.id !== char.id && claimsFolder(other, char, code, folders))) codes.add(code);
    }
  }

  // Linked art is noisy (CGs mis-tagged onto the wrong cast). Only trust the
  // dominant wardrobe / portrait folder — never every stray character_id hit.
  const linkedVotes = new Map<string, number>();
  for (const img of images) {
    if (img.character_id !== char.id) continue;
    const folder = (img.folder || '').replace(/\\/g, '/');
    const code = castCodeFromFolder(folder);
    if (!code || NON_CAST_CODES.has(code)) continue;
    const nearest = folder.split('/').pop()?.toLowerCase() || '';
    const wardrobe = isExactSpritePartFolder(nearest);
    // Flat cast root (`art/character/sor`) counts as light evidence.
    const flatRoot = !wardrobe && folder.split('/').filter(Boolean).length <= 3;
    const w = wardrobe ? 5 : flatRoot ? 2 : 0;
    if (w <= 0) continue;
    linkedVotes.set(code, (linkedVotes.get(code) || 0) + w);
  }
  if (linkedVotes.size > 0) {
    const ranked = [...linkedVotes.entries()].sort((a, b) => b[1] - a[1]);
    const [best, bestN] = ranked[0];
    const identityHit = [...codes].some((c) => c === best || best.startsWith(c) || c.startsWith(best));
    // Prefer name/Ren'Py codes when they disagree with a weak minority tag.
    if (identityHit || codes.size === 0 || bestN >= 10) {
      codes.add(best);
    }
    // Ignore runners-up — those are almost always cross-linked CG packs.
  }

  return [...codes];
}

export function lookToCompositeUrl(look: AssembledLook): string {
  if (look.layers.length === 1) return look.layers[0].path;
  return `composite:${look.layers.map((l) => l.path).join('|')}`;
}

export function lookAsGalleryImage(look: AssembledLook, char: GameCharacter): GalleryImage {
  return {
    id: look.id,
    path: lookToCompositeUrl(look),
    spriteLayout: look.layout,
    name: `${look.title}.png`,
    folder: look.layers[0]?.folder || '',
    category: 'sprite',
    character_id: char.id,
    character_name: char.name,
    spoiler_level: 0,
    is_favorite: false,
    width: look.layout?.size?.[0] ?? look.layers[0]?.width,
    height: look.layout?.size?.[1] ?? look.layers[0]?.height,
    source: 'local',
  };
}

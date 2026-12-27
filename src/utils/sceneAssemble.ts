import { GalleryImage } from '../types';
import { classifySpriteKind, pathLooksLikeScenePack } from './artLayers';

/** UI / debug chrome that must never enter a CG composite. */
const SKIP_LAYER = /^(hotspot|hotspots|hover|idle|test|deleteme|areas|mock)(_|$)/i;

export interface AssembledScene {
  /** Stable id: `assembled:<folder>`. */
  id: string;
  title: string;
  folder: string;
  category: 'cg' | 'event';
  layers: GalleryImage[];
  character_id?: string | null;
  character_name?: string | null;
  spoiler_level: 0 | 1 | 2;
  width?: number | null;
  height?: number | null;
}

/** Re-export so callers don't need artLayers for pack detection. */
export { pathLooksLikeScenePack };
import { naturalCompare, stemOf } from './artStack';

function packTitle(folder: string): string {
  const parts = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  // Prefer the scene-pack leaf (`Vandrel_Workshop`, `MordanBanquet`).
  for (let i = parts.length - 1; i >= 0; i--) {
    const p = parts[i];
    if (/^(clothes|face|base|portrait|other|character|characters|sprites|sprite)$/i.test(p)) continue;
    if (/^[a-z][a-z0-9]{0,5}$/.test(p)) continue; // cast id
    return p.replace(/_/g, ' ');
  }
  return parts[parts.length - 1] || 'Scene';
}

/**
 * Parse `02_Head_A`, `05_ArmLeft_A_Skin`, `04B_07_Mouth`, `VandrelMarket_02_RobinHair`.
 * Returns draw order key + variant letter (A/B/…) when present.
 */
export function parseLayerName(name: string): {
  seq: string;
  slot: string;
  variant: string;
  sortKey: string;
} | null {
  const stem = stemOf(name);
  if (SKIP_LAYER.test(stem)) return null;

  // Leading sequence: 00_Background, 7_Wren_B, 02_Head_A, 04B_07_Mouth (keep leading as sort)
  let m = stem.match(/^(\d{1,2})([A-Za-z])?_(.+)$/);
  if (!m) {
    // Mid-sequence dump: SceneName_02_RobinHair
    m = stem.match(/^(.*?)_(\d{1,2})([A-Za-z])?_(.+)$/);
    if (m) {
      const seq = m[2].padStart(2, '0');
      const rest = m[4];
      const { base, variant } = splitVariant(rest);
      return { seq, slot: base, variant, sortKey: `${seq}_${rest}` };
    }
    // Bare BG / Base in a pack
    if (/^(bg|background|base)$/i.test(stem)) {
      return { seq: '00', slot: stem, variant: '', sortKey: `00_${stem}` };
    }
    return null;
  }

  const seq = m[1].padStart(2, '0');
  const rest = m[3];
  const { base, variant } = splitVariant(rest);
  return { seq, slot: base || rest, variant, sortKey: `${seq}_${rest}` };
}

/** `Head_A` → Head/A; `ArmLeft_A_Skin` → ArmLeft_Skin/A; `Robin_A_Hair` → Robin_Hair/A. */
function splitVariant(rest: string): { base: string; variant: string } {
  const parts = rest.split('_').filter(Boolean);
  const idx = parts.findIndex((p) => /^[A-Za-z]$/.test(p));
  if (idx < 0) return { base: rest, variant: '' };
  const variant = parts[idx].toUpperCase();
  const base = [...parts.slice(0, idx), ...parts.slice(idx + 1)].join('_') || rest;
  return { base, variant };
}

function variantRank(v: string): number {
  if (!v) return 0;
  if (v === 'A') return 1;
  return 10 + v.charCodeAt(0);
}

/**
 * Pick one default stack for a scene pack: bottom→top, preferring unlettered / A variants
 * so Skin+Ink pairs of the same letter both stay.
 */
export function pickDefaultLayers(images: GalleryImage[]): GalleryImage[] {
  type Entry = {
    img: GalleryImage;
    seq: string;
    slot: string;
    variant: string;
    sortKey: string;
  };
  const entries: Entry[] = [];
  for (const img of images) {
    const parsed = parseLayerName(img.name);
    if (!parsed) continue;
    // Skip abstract/alt backgrounds when a real Background exists — handled after.
    entries.push({ img, ...parsed });
  }
  if (entries.length === 0) return [];

  // An Abstract plate is a stand-in backdrop, often numbered above the Background.
  const hasBackground = entries.some((e) => /background/i.test(e.slot));
  const filtered = hasBackground
    ? entries.filter((e) => !/^abstract$/i.test(e.slot))
    : entries;

  // Group by seq|slot — keep best variant per slot.
  const bySlot = new Map<string, Entry>();
  for (const e of filtered) {
    const key = `${e.seq}|${e.slot.toLowerCase()}`;
    const prev = bySlot.get(key);
    if (!prev || variantRank(e.variant) < variantRank(prev.variant)) {
      bySlot.set(key, e);
    } else if (variantRank(e.variant) === variantRank(prev.variant)) {
      if (naturalCompare(e.sortKey, prev.sortKey) < 0) bySlot.set(key, e);
    }
  }

  return [...bySlot.values()]
    .sort((a, b) => naturalCompare(a.sortKey, b.sortKey) || naturalCompare(a.img.name, b.img.name))
    .map((e) => e.img);
}

function packCategory(layers: GalleryImage[]): 'cg' | 'event' {
  if (layers.some((l) => (l.category || '').toLowerCase() === 'event')) return 'event';
  const folder = (layers[0]?.folder || '').toLowerCase();
  if (/fuck|sex|wank|milking|nsfw|hcg|cum|dick|blowjob|thigh/.test(folder)) {
    return 'event';
  }
  return 'cg';
}

function packSpoiler(layers: GalleryImage[]): 0 | 1 | 2 {
  let max = 0;
  for (const l of layers) {
    const s = l.spoiler_level ?? 0;
    if (s > max) max = s;
  }
  if (packCategory(layers) === 'event' && max < 2) return 2;
  if (packCategory(layers) === 'cg' && max < 1) return 1;
  return max as 0 | 1 | 2;
}

function packCharacter(layers: GalleryImage[]): { id?: string | null; name?: string | null } {
  const counts = new Map<string, { id: string; name: string; n: number }>();
  for (const l of layers) {
    if (!l.character_id) continue;
    const cur = counts.get(l.character_id);
    if (cur) cur.n += 1;
    else counts.set(l.character_id, { id: l.character_id, name: l.character_name || '', n: 1 });
  }
  let best: { id: string; name: string; n: number } | null = null;
  for (const v of counts.values()) {
    if (!best || v.n > best.n) best = v;
  }
  return best ? { id: best.id, name: best.name || null } : {};
}

/** Folders that look like scene packs and have enough layers to assemble. */
export function collectScenePacks(images: GalleryImage[]): Map<string, GalleryImage[]> {
  const packs = new Map<string, GalleryImage[]>();
  for (const img of images) {
    const folder = (img.folder || '').replace(/\\/g, '/');
    if (!folder || !pathLooksLikeScenePack(folder)) continue;
    const cat = (img.category || '').toLowerCase();
    // Include bg plates in the pack (BG.png) plus sprite/cg/event layers.
    if (!['sprite', 'cg', 'event', 'bg'].includes(cat)) continue;
    if (cat === 'sprite') {
      const kind = classifySpriteKind(img);
      if (kind !== 'scene_layer' && kind !== 'sprite' && kind !== 'detail' && kind !== 'expression') {
        // Skip clothes/face modular trees that slipped through.
        if (!parseLayerName(img.name)) continue;
      }
    }
    if (SKIP_LAYER.test(stemOf(img.name))) continue;
    const list = packs.get(folder) || [];
    list.push(img);
    packs.set(folder, list);
  }
  return packs;
}

/**
 * Build assembled CG/event previews from numbered layer dumps (scene packs).
 * One default composite per pack (variant A / unlettered).
 */
export function assembleScenes(images: GalleryImage[]): AssembledScene[] {
  const packs = collectScenePacks(images);
  const out: AssembledScene[] = [];
  for (const [folder, members] of packs) {
    const layers = pickDefaultLayers(members);
    if (layers.length < 2) continue;
    const who = packCharacter(layers);
    const w = layers.reduce((m, l) => Math.max(m, l.width || 0), 0) || null;
    const h = layers.reduce((m, l) => Math.max(m, l.height || 0), 0) || null;
    out.push({
      id: `assembled:${folder}`,
      title: packTitle(folder),
      folder,
      category: packCategory(layers),
      layers,
      character_id: who.id,
      character_name: who.name,
      spoiler_level: packSpoiler(layers),
      width: w,
      height: h,
    });
  }
  return out.sort((a, b) => naturalCompare(a.title, b.title));
}

/** Encode layers as a composite: URL the lightbox / portrait UI already understands. */
export function assembledToCompositeUrl(scene: AssembledScene): string {
  return `composite:${scene.layers.map((l) => l.path).join('|')}`;
}

/** Present an assembled scene as a GalleryImage for shared lightbox plumbing. */
export function assembledAsGalleryImage(scene: AssembledScene): GalleryImage {
  return {
    id: scene.id,
    path: assembledToCompositeUrl(scene),
    name: `${scene.title}.png`,
    folder: scene.folder,
    category: scene.category,
    character_id: scene.character_id,
    character_name: scene.character_name,
    spoiler_level: scene.spoiler_level,
    is_favorite: false,
    width: scene.width,
    height: scene.height,
    source: 'local',
  };
}

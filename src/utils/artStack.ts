import { GalleryImage } from '../types';
import { hammingDistanceHex } from './artHash';
import { classifySpriteKind } from './artLayers';

export interface ArtStack {
  id: string;
  /** Representative image shown on the grid card. */
  cover: GalleryImage;
  /** All images in this stack (including `cover`), sorted naturally. */
  items: GalleryImage[];
  /** Human-readable stack label (common stem). */
  label: string;
}

const VARIANT_SUFFIX_WORDS = new Set([
  'day', 'night', 'dusk', 'dawn', 'evening', 'morning', 'afternoon', 'noon', 'sunset', 'sunrise',
  'cloudy', 'rain', 'rainy', 'snow', 'fog', 'storm', 'dark', 'light', 'lit', 'unlit', 'on', 'off',
  'erection', 'soft', 'boner', 'flaccid', 'blush', 'smile', 'happy', 'sad', 'angry', 'neutral',
  'alt', 'clean', 'censored', 'uncensored', 'blur', 'sharp', 'warm', 'cool',
]);

export function stemOf(name: string): string {
  const i = name.lastIndexOf('.');
  return i > 0 ? name.slice(0, i) : name;
}

export function naturalCompare(a: string, b: string): number {
  return a.localeCompare(b, undefined, { numeric: true, sensitivity: 'base' });
}

/**
 * Compute a normalized base key for grouping 99%-similar art variants:
 * - `station_platform_day.png` / `station_platform_night_cloudy.png` → `station_platform`
 * - `HarborMarket.png` / `HarborMarketDusk.png` / `HarborMarketNight.png` → `harbormarket`
 * - `oldlighthouse.png` / `oldlighthouse02.png` / `oldlighthouse05.png` → `oldlighthouse`
 * - `Vandrel_A.png` / `Vandrel_B.png` / `Vandrel_C.png` → `vandrel`
 * - `Orchard4_1.png` / `Orchard4_2.png` / `Orchard4_3.png` → `orchard4`
 */
export function variantBaseKey(img: Pick<GalleryImage, 'name' | 'folder' | 'category'>): string {
  const stem = stemOf(img.name).replace(/(?:[ _-]+copy(?:[ _-]*\d+)?|\s+\(\d+\))$/i, '');

  // Split CamelCase + underscores/hyphens into tokens to strip trailing variant words/letters/numbers.
  const tokens = stem
    .replace(/([a-z])([A-Z])/g, '$1_$2')
    .replace(/([a-zA-Z])(\d+)/g, '$1_$2')
    .split(/[_\-\s]+/)
    .filter(Boolean);

  // Numbers are only variant indexes when no state word was stripped and only once:
  // `dock1_day` / `dock2_day` are different places, `oldlighthouse02` is a variant.
  let strippedWord = false;
  let strippedNum = false;
  while (tokens.length > 1) {
    const last = tokens[tokens.length - 1].toLowerCase();
    if (VARIANT_SUFFIX_WORDS.has(last)) {
      strippedWord = true;
      tokens.pop();
      continue;
    }
    // Single variant letter (`_A`, `_B`, `_C`) or trailing variant index (`02`, `03`, `1`, `2`)
    if (/^[a-z]$/.test(last) && !['l', 'r'].includes(last)) {
      tokens.pop();
      continue;
    }
    if (/^\d{1,3}$/.test(last) && !strippedWord && !strippedNum) {
      strippedNum = true;
      tokens.pop();
      continue;
    }
    break;
  }

  return tokens.join('_').toLowerCase() || stem.toLowerCase();
}

function dimensionsCompatible(a: GalleryImage, b: GalleryImage): boolean {
  if (!a.width || !a.height || !b.width || !b.height) return true;
  // Same dimensions (or within 2% aspect ratio) — 99% similar scenes share canvas size.
  const dw = Math.abs(a.width - b.width);
  const dh = Math.abs(a.height - b.height);
  return dw <= 4 && dh <= 4;
}

function pickCover(items: GalleryImage[]): GalleryImage {
  return [...items].sort((a, b) => {
    if (Boolean(a.is_favorite) !== Boolean(b.is_favorite)) return a.is_favorite ? -1 : 1;
    const sa = a.spoiler_level ?? 0;
    const sb = b.spoiler_level ?? 0;
    if (sa !== sb) return sa - sb;
    // Prefer shorter / base stem (`HarborMarket.png` before `HarborMarketNight.png`, `day` before `night`)
    const aDay = /\bday\b/i.test(a.name) ? 0 : 1;
    const bDay = /\bday\b/i.test(b.name) ? 0 : 1;
    if (aDay !== bDay) return aDay - bDay;
    if (a.name.length !== b.name.length) return a.name.length - b.name.length;
    return naturalCompare(a.name, b.name);
  })[0];
}

/**
 * Group near-identical / variant images in the same folder & category into stacks.
 * Preserves the input order of each stack's first appearance.
 *
 * Groups by:
 * 1. Normalized variant stem (`_day`/`_night`/`_A`/`_02`, etc.)
 * 2. Optional perceptual dHash (`hamming <= 3` out of 64 bits) for arbitrary filenames
 */
export function stackArtImages(
  images: GalleryImage[],
  hashes?: Map<string, string>,
  concealed?: (img: GalleryImage) => boolean
): ArtStack[] {
  const groupKey = (img: GalleryImage) => {
    const folder = (img.folder || '').replace(/\\/g, '/').toLowerCase();
    const category = (img.category || 'other').toLowerCase();
    const kind = category === 'sprite' ? classifySpriteKind(img) : '';
    return `${category}|${folder}|${kind}|${img.character_id || ''}|${img.spoiler_level ?? 0}|${concealed?.(img) ?? false}`;
  };
  const buckets = new Map<string, GalleryImage[]>();
  const order: string[] = [];

  for (const img of images) {
    const base = variantBaseKey(img);
    const key = `${groupKey(img)}|${base}`;

    const existing = buckets.get(key);
    if (!existing) {
      buckets.set(key, [img]);
      order.push(key);
    } else if (dimensionsCompatible(existing[0], img)) {
      existing.push(img);
    } else {
      // Different dimensions -> keep as a separate bucket
      const altKey = `${key}|${img.width}x${img.height}`;
      const alt = buckets.get(altKey);
      if (!alt) {
        buckets.set(altKey, [img]);
        order.push(altKey);
      } else {
        alt.push(img);
      }
    }
  }

  // Optional visual-hash merge for images in the same folder+category with different filenames.
  if (hashes && hashes.size > 0) {
    const groups = new Map<string, { hash: string; items: GalleryImage[] }[]>();
    for (const key of order) {
      const items = buckets.get(key)!;
      const representative = items[0];
      const hash = hashes.get(representative.path);
      if (!hash || /^(?:0{16}|f{16})$/i.test(hash)) continue;
      const group = groupKey(representative);
      const candidates = groups.get(group) || [];
      const match = candidates.find((candidate) =>
        dimensionsCompatible(candidate.items[0], representative) && hammingDistanceHex(hash, candidate.hash) <= 3
      );
      if (match) {
        match.items.push(...items);
        buckets.delete(key);
      } else {
        candidates.push({ hash, items });
        groups.set(group, candidates);
      }
    }
  }

  return order
    .filter((key) => buckets.has(key))
    .map((key) => {
      const items = buckets.get(key)!.sort((a, b) => naturalCompare(a.name, b.name));
      const cover = pickCover(items);
      const base = variantBaseKey(cover).replace(/_/g, ' ');
      return {
        id: `stack:${key}`,
        cover,
        items,
        label: base || stemOf(cover.name),
      };
    });
}

// Collapse only within the current search/filter. A folder view still owns its originals.
export function distinctArt(
  images: GalleryImage[],
  groups: Map<string, number>,
  concealed: (img: GalleryImage) => boolean
): GalleryImage[] {
  if (!groups.size) return images;
  const seen = new Map<string, number>();
  const result: GalleryImage[] = [];
  for (const img of images) {
    const group = groups.get(img.path);
    if (group === undefined) {
      result.push(img);
      continue;
    }
    const key = JSON.stringify([group, img.category, img.character_id ?? img.character_name,
      img.spoiler_level ?? 0, concealed(img)]);
    const index = seen.get(key);
    if (index === undefined) {
      seen.set(key, result.length);
      result.push(img);
    } else if (img.is_favorite && !result[index].is_favorite) {
      result[index] = img;
    }
  }
  return result;
}

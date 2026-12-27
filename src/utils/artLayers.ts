import { GalleryImage } from '../types';

import { SPRITE_PART_WORDS, SPRITE_ROOT_WORDS, isCastIdFolder, wordTokens } from './artClassify';
const CLOTHES_FILE_WORDS = new Set([
  'top', 'bottom', 'shoe', 'shoes', 'shirt', 'pants', 'skirt', 'dress', 'jacket', 'hoodie', 'coat',
  'apron', 'tank', 'polo', 'tie', 'vest', 'blazer', 'yukata', 'armor', 'jock', 'undies', 'shorts',
  'capris', 'outfit', 'clothes', 'clothing', 'sleeve', 'collar', 'sock', 'socks', 'boot', 'boots',
  'jeans', 'slacks', 'briefs', 'chastity', 'manacles', 'loincloth', 'speedo', 'cage', 'coveralls',
  'uniform', 'suit', 'gown', 'costume', 'hat', 'cap',
]);
/** True shading / coloring / accessory overlays (not whole garments). */
const SHADING_FILE_WORDS = new Set([
  'shade', 'shading', 'shadow', 'shadows', 'color', 'colour', 'tint', 'overlay', 'overlays', 'blush',
  'trim', 'highlight', 'highlights', 'lighting', 'light', 'glow', 'sweat', 'tear', 'tears', 'ink',
]);
/** Pieces inside a numbered scene composite (CG layer dumps classified as sprite). */
const SCENE_LAYER_WORDS = new Set([
  'hair', 'mane', 'skin', 'arm', 'arms', 'head', 'face', 'eyes', 'eye', 'mouth', 'overlay', 'shadow',
  'hand', 'hands', 'leg', 'legs', 'feet', 'foot', 'chest', 'dick', 'penis', 'cock', 'cum', 'precum',
  'body', 'base', 'bottom', 'top', 'shoes', 'shoe', 'ink', 'blush', 'sweat', 'tear', 'tears',
  'shade', 'shading', 'trim', 'highlight', 'clothes', 'clothing', 'steam', 'ol', 'iris', 'teeth',
  'line', 'tie', 'shirt', 'pants', 'haze', 'light', 'drip', 'drool', 'erect', 'flaccid', 'boner',
]);
const EXPRESSION_FILE_WORDS = new Set([
  'head', 'face', 'expression', 'eyes', 'mouth', 'brow', 'smile', 'grin', 'angry', 'sad', 'happy',
  'nervous', 'embarrassed', 'annoyed', 'confused', 'mortified', 'rage',
]);

/** Wardrobe / expression / shading pieces vs complete poses. */
export type SpriteKind = 'portrait' | 'expression' | 'body' | 'clothes' | 'detail' | 'sprite' | 'scene_layer';

export const SPRITE_KIND_META: Record<SpriteKind, { label: string; order: number; pill: string }> = {
  portrait: { label: 'Portraits', order: 0, pill: 'Portrait' },
  expression: { label: 'Expressions', order: 1, pill: 'Expression' },
  body: { label: 'Bodies', order: 2, pill: 'Body' },
  clothes: { label: 'Clothes', order: 3, pill: 'Clothes' },
  sprite: { label: 'Sprites', order: 4, pill: 'Sprite' },
  detail: { label: 'Shading & details', order: 5, pill: 'Detail' },
  scene_layer: { label: 'Scene layers', order: 6, pill: 'Layer' },
};

function nearestFolderName(folder: string): string {
  const parts = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  return parts[parts.length - 1] || '';
}

function isUnderCastTree(folder: string): boolean {
  return folder
    .replace(/\\/g, '/')
    .split('/')
    .some((seg) => wordTokens(seg).some((t) => SPRITE_ROOT_WORDS.has(t)));
}

/** True for `clothes` / `face`, false for scene packs that merely mention them (`Sorrel_Date_Clothes`). */
function isExactPartFolder(name: string, parts: string[]): boolean {
  const norm = name.toLowerCase().replace(/[^a-z0-9]/g, '');
  if (parts.includes(norm)) return true;
  const tokens = wordTokens(name);
  return tokens.length === 1 && parts.includes(tokens[0]);
}

function isLayerPartFolder(name: string): boolean {
  return isExactPartFolder(name, [...SPRITE_PART_WORDS]);
}

/** Scene pack folder name (`EventCg`, `Date_Outfits`, `Special`, `ScenePackA`). */
function isScenePackFolder(name: string): boolean {
  if (!name || isLayerPartFolder(name) || isCastIdFolder(name)) return false;
  if (wordTokens(name).some((t) => SPRITE_ROOT_WORDS.has(t))) return false;
  if (['special', 'extra', 'extras', 'bonus', 'gallery'].includes(name.toLowerCase())) return true;
  if (/_/.test(name)) return true;
  if (wordTokens(name).length >= 2) return true;
  // CamelCase scene titles (`BeachEvent`) or long title-cased packs (`Specialscene`).
  if (/[a-z][A-Z]/.test(name)) return true;
  if (name.length >= 12 && /^[A-Z][a-z]+/.test(name)) return true;
  return false;
}

/**
 * A scene pack: `art/character/<id>/<Scene|Special|…>/…` including nested `Epilogue/Tent`.
 * Not: `images/sprites/gorvan` or `images/characters/Brindlo` (the cast folder itself).
 */
export function pathLooksLikeScenePack(folder: string): boolean {
  const parts = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  let root = -1;
  for (let i = 0; i < parts.length; i++) {
    if (wordTokens(parts[i]).some((t) => SPRITE_ROOT_WORDS.has(t))) {
      root = i;
      break;
    }
  }
  if (root < 0) return false;
  const after = parts.slice(root + 1);
  if (after.length === 0) return false;

  // Short cast id style: everything under the id except clothes/face/… is scene territory.
  if (isCastIdFolder(after[0])) {
    const rest = after.slice(1);
    if (rest.length === 0) return false;
    if (rest.length === 1 && isLayerPartFolder(rest[0])) return false;
    return true;
  }

  // Named cast folder style: only deeper scene-pack segments count.
  for (let i = 1; i < after.length; i++) {
    if (isLayerPartFolder(after[i])) return false;
    if (isScenePackFolder(after[i])) return true;
  }
  return isScenePackFolder(after[0]);
}

/** `01_Hair`, `7_Wren_B`, `04B_07_Mouth`, `VandrelMarket_02_RobinHair`, `05_02_RobinHair`. */
function hasSceneSequence(stem: string): boolean {
  if (/^\d{1,2}(?:[A-Za-z])?(?:_|$)/.test(stem)) return true;
  if (/_\d{1,2}(?:[A-Za-z])?_/.test(stem)) return true;
  if (/_\d{1,2}(?:[A-Za-z])?$/.test(stem)) return true;
  return false;
}

function looksLikeSceneLayer(fileTokens: string[]): boolean {
  return fileTokens.some((t) => SCENE_LAYER_WORDS.has(t));
}

/** Drop undivided compounds (`steambase`) when CamelCase/underscore pieces already exist. */
function atomicTokens(tokens: string[]): string[] {
  return tokens.filter(
    (t) => !tokens.some((o) => o !== t && t.length > o.length && t.includes(o))
  );
}

/** Split layered sprite trees so clothes / faces / shading are not mixed with full poses. */
export function classifySpriteKind(img: Pick<GalleryImage, 'name' | 'folder' | 'category'>): SpriteKind {
  const folder = (img.folder || '').replace(/\\/g, '/');
  const nearest = nearestFolderName(folder);
  const stem = img.name.includes('.') ? img.name.slice(0, img.name.lastIndexOf('.')) : img.name;
  const stemLower = stem.toLowerCase();
  const fileTokens = wordTokens(stem);
  const underCast = isUnderCastTree(folder);
  const sequenced = hasSceneSequence(stem);

  // Explicit layer-pack folders first (exact names only).
  if (isExactPartFolder(nearest, ['clothes', 'clothing', 'outfit', 'outfits'])) {
    // Trim / shade / color overlays on garments → shading, not the garment itself.
    if (fileTokens.some((t) => SHADING_FILE_WORDS.has(t))) return 'detail';
    return 'clothes';
  }
  if (isExactPartFolder(nearest, ['hair', 'bangs', 'eye', 'eyes', 'brow', 'brows', 'eyebrows', 'mouth', 'mouths'])) {
    return 'detail';
  }
  if (isExactPartFolder(nearest, ['face', 'faces', 'head', 'heads', 'expression', 'expressions'])) {
    if (fileTokens.some((token) => ['hair', 'bangs', 'eyes', 'mouth', 'brows', 'eyebrows'].includes(token))) return 'detail';
    return 'expression';
  }
  if (isExactPartFolder(nearest, ['base', 'body', 'bodies'])) {
    return 'body';
  }
  if (isExactPartFolder(nearest, ['other', 'accessory', 'accessories', 'layer', 'layers'])) {
    return 'detail';
  }
  if (isExactPartFolder(nearest, ['portrait', 'portraits'])) {
    // Some portrait trees mix finished busts with wardrobe/base layers for the side image.
    if (stemLower.startsWith('portrait_')) {
      if (fileTokens.some((t) => SHADING_FILE_WORDS.has(t))) return 'detail';
      if (fileTokens.some((t) => CLOTHES_FILE_WORDS.has(t))) return 'clothes';
      if (fileTokens.includes('base')) return 'body';
      if (fileTokens.includes('frame') || fileTokens.includes('bg')) return 'detail';
      return 'detail';
    }
    return 'portrait';
  }

  const inScenePack = underCast && pathLooksLikeScenePack(folder);

  // Minigame / gallery chrome / dev placeholders dumped into scene packs.
  if (inScenePack && /^(hover|idle|hotspots?|areas|deleteme|mock_[a-z]$)/i.test(stemLower)) {
    return 'detail';
  }
  // Numbered attack frames are a fight playing out, so they stay with the scene.
  if (inScenePack && /attack\d+$/i.test(stemLower)) {
    return 'scene_layer';
  }
  // Finished portrait stills living beside a scene pack (`RobinPortrait.png`).
  if (inScenePack && (fileTokens.includes('portrait') || /portrait$/i.test(stemLower))) {
    return 'portrait';
  }
  // Expression plates inside a scene (`Mordan_Face_Calm`).
  if (
    inScenePack &&
    fileTokens.includes('face') &&
    !sequenced &&
    !/^mc_/i.test(stemLower) &&
    !fileTokens.some((t) => SCENE_LAYER_WORDS.has(t) && t !== 'face')
  ) {
    return 'expression';
  }

  // Numbered / sequenced composites under a cast tree (including Special/*.png dumps).
  if (inScenePack && sequenced && looksLikeSceneLayer(fileTokens)) {
    return 'scene_layer';
  }

  // Unnumbered layer dumps inside a scene pack: `Wren_Body.png`, `Robin_Pointing_B_Mouth.png`.
  if (inScenePack && looksLikeSceneLayer(fileTokens)) {
    if (/^(?:mc|cum|both)_/i.test(stemLower)) return 'scene_layer';
    const atoms = atomicTokens(fileTokens);
    if (atoms.length > 0 && atoms.every((t) => SCENE_LAYER_WORDS.has(t))) return 'scene_layer';
    if (atoms.includes('base') && atoms.length <= 2) return 'scene_layer';
    if (
      atoms.some((t) =>
        [
          'body', 'head', 'eyes', 'eye', 'mouth', 'hair', 'mane', 'skin', 'arm', 'arms', 'hand',
          'hands', 'leg', 'legs', 'feet', 'foot', 'chest', 'dick', 'penis', 'cock', 'cum',
          'precum', 'overlay', 'shade', 'shadow', 'iris', 'teeth', 'line', 'drip', 'drool',
          'tie',
        ].includes(t)
      )
    ) {
      return 'scene_layer';
    }
  }

  // Standalone shading / coloring overlays on otherwise normal sprite paths.
  if (fileTokens.some((t) => SHADING_FILE_WORDS.has(t))) {
    return 'detail';
  }

  if (
    underCast &&
    (fileTokens.includes('details') ||
      fileTokens.includes('detail') ||
      fileTokens.includes('logo') ||
      fileTokens.includes('acc') ||
      fileTokens.includes('accessory'))
  ) {
    return 'detail';
  }

  // The far and near arm of a side-view layered sprite.
  if (
    underCast &&
    (fileTokens.includes('armfar') || fileTokens.includes('armnear'))
  ) {
    return 'body';
  }

  if (
    fileTokens.some((t) => EXPRESSION_FILE_WORDS.has(t)) &&
    (stemLower.startsWith('head_') || stemLower.startsWith('face_') || fileTokens.includes('expression'))
  ) {
    return 'expression';
  }

  if (
    fileTokens.some((t) => CLOTHES_FILE_WORDS.has(t)) &&
    (/_(?:l|r)$/i.test(stem) ||
      (underCast && !inScenePack && (fileTokens.includes('bottom') || fileTokens.includes('top'))))
  ) {
    if (fileTokens.some((t) => SHADING_FILE_WORDS.has(t))) return 'detail';
    return 'clothes';
  }

  // Flat cast dumps: `art/character/sor/standing_base_r.png` — no base/ subfolder.
  if (
    underCast &&
    !inScenePack &&
    /(?:^|_)base(?:_|\.|$)/i.test(stemLower) &&
    !fileTokens.some((t) => CLOTHES_FILE_WORDS.has(t))
  ) {
    return 'body';
  }

  // Any sequenced file inside a scene pack is a composite piece (`04_Sorrel`, `06_Vest`),
  // not a reusable outfit sprite from clothes/.
  if (inScenePack && sequenced) {
    return 'scene_layer';
  }

  return 'sprite';
}

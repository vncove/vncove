import { expect, it } from 'vitest';
import type { GalleryImage, GameCharacter } from '../types';
import { artCharacterResolver, hidesCastArt } from './artVisibility';

it('protects NPC art and shared scenes even when another character owns the scene folder', () => {
  const cast = [
    { id: 'a', name: 'Aria', notes: "Ren'Py var: ari" },
    { id: 'b', name: 'Bryn', notes: "Ren'Py var: bry" },
  ] as GameCharacter[];
  const resolve = artCharacterResolver(cast);
  const hidden = new Set(['b']);
  const image = (folder: string, name: string, category = 'sprite'): GalleryImage =>
    ({ path: folder + '/' + name, name, folder, character_id: 'b', category });
  const nested = image('art/character/npc/bryn', 'head_smile.png');
  const flat = image('art/character/npc', 'bryn_relaxed.png');
  const scene = image('art/character/ari/snapshots', 'Aria_Bryn.png', 'cg');
  const wardrobe = image('art/character/ari/clothes', 'shirt.png');
  expect(resolve(nested)?.id).toBe('b');
  expect(resolve(flat)?.id).toBe('b');
  expect(resolve(scene)?.id).toBe('a');
  for (const img of [nested, flat, scene]) expect(hidesCastArt(img, resolve(img), hidden)).toBe(true);
  expect(hidesCastArt(wardrobe, resolve(wardrobe), hidden)).toBe(false);
});

it('keeps an ending or explicit image hidden when nobody is matched to its character folder', () => {
  const cast = [
    { id: 'a', name: 'Aria', notes: "Ren'Py var: ari" },
    { id: 'h', name: 'Harker', notes: "Ren'Py var: hk" },
  ] as GameCharacter[];
  const resolve = artCharacterResolver(cast);
  const image = (folder: string, name: string, category = 'cg'): GalleryImage =>
    ({ path: folder + '/' + name, name, folder, category });
  const unmet = new Set(['h']);
  for (const img of [
    image('art/character/zz', 'ending_01.png'),
    image('art/character/zz', 'nsfw_01.png'),
    image('art/character/zz/h', '01.png'),
    image('art/character/zz', 'picnic.png', 'event'),
  ]) {
    expect(resolve(img), img.path).toBeNull();
    expect(hidesCastArt(img, resolve(img), unmet), img.path).toBe(true);
    // With everyone met there is nobody to protect.
    expect(hidesCastArt(img, resolve(img), new Set()), img.path).toBe(false);
  }
  const plain = image('art/character/zz', 'picnic.png');
  // Ordinary sprites in a folder named for the end of a chapter are not endings.
  const chapter = image('art/character/zz_chapter2_end', 'smile.png', 'sprite');
  const cgEnd = image('art/character/zz', 'end_01.png');
  expect(hidesCastArt(cgEnd, resolve(cgEnd), unmet)).toBe(true);
  expect(hidesCastArt(chapter, resolve(chapter), unmet)).toBe(false);
  const known = image('art/character/ari', 'ending_01.png');
  const shared = image('art/scenes', 'ending_01.png');
  for (const img of [plain, known, shared]) expect(hidesCastArt(img, resolve(img), unmet), img.path).toBe(false);
});

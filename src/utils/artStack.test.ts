import { describe, it, expect } from 'vitest';
import { distinctArt, stackArtImages, variantBaseKey } from './artStack';
import { GalleryImage } from '../types';

function makeImg(partial: Partial<GalleryImage> & { name: string }): GalleryImage {
  return {
    path: `/game/${partial.folder || 'bg'}/${partial.name}`,
    folder: partial.folder ?? 'bg',
    category: partial.category ?? 'bg',
    width: partial.width ?? 1920,
    height: partial.height ?? 1080,
    ...partial,
  };
}

describe('artStack', () => {
  it('groups copy suffixes without discarding originals or merging blank, unrelated art', () => {
    const images = ['park.png', 'park (1).png', 'park - Copy.png', 'lake.png'].map((name) => makeImg({ name }));
    const hashes = new Map(images.map((img) => [img.path, '0000000000000000']));
    expect(stackArtImages(images, hashes).map((stack) => stack.items.length)).toEqual([3, 1]);
  });

  it('keeps distinct cast identities and spoiler tiers apart even with matching hashes', () => {
    const images = ['a', 'b', 'c'].map((suffix, index) => makeImg({
      name: `scene_${suffix}.png`, character_id: index ? 'second' : 'first', spoiler_level: index === 2 ? 2 : 0,
    }));
    expect(stackArtImages(images, new Map(images.map((img) => [img.path, 'ffaa00bbccddeeff'])))).toHaveLength(3);
  });

  it('groups time-of-day, weather, and numbered variants into one stack', () => {
    const imgs = [
      makeImg({ name: 'station_platform_night_cloudy.png', folder: 'bg/sor' }),
      makeImg({ name: 'station_platform_day.png', folder: 'bg/sor' }),
      makeImg({ name: 'station_platform_dusk.png', folder: 'bg/sor' }),
      makeImg({ name: 'HarborMarket.png', folder: 'bg/ba' }),
      makeImg({ name: 'HarborMarketNight.png', folder: 'bg/ba' }),
      makeImg({ name: 'oldlighthouse.png', folder: 'images/backgrounds' }),
      makeImg({ name: 'oldlighthouse02.png', folder: 'images/backgrounds' }),
      makeImg({ name: 'oldlighthouse03.png', folder: 'images/backgrounds' }),
    ];

    const stacks = stackArtImages(imgs);
    expect(stacks).toHaveLength(3);
    expect(stacks[0].items).toHaveLength(3);
    expect(stacks[0].cover.name).toBe('station_platform_day.png');
    expect(stacks[1].items).toHaveLength(2);
    expect(stacks[1].cover.name).toBe('HarborMarket.png');
    expect(stacks[2].items).toHaveLength(3);
    expect(stacks[2].cover.name).toBe('oldlighthouse.png');
  });

  it('keeps numbered locations apart but still stacks their time-of-day variants', () => {
    const imgs = [
      makeImg({ name: 'dock1_day.png', folder: 'bg/school' }),
      makeImg({ name: 'dock1_cloudy.png', folder: 'bg/school' }),
      makeImg({ name: 'dock2_day.png', folder: 'bg/school' }),
      makeImg({ name: 'forest_1.png', folder: 'bg/pel' }),
      makeImg({ name: 'forest_2.png', folder: 'bg/pel' }),
      makeImg({ name: 'forest2_1.png', folder: 'bg/pel' }),
    ];
    const stacks = stackArtImages(imgs);
    expect(stacks.map((s) => s.items.length).sort()).toEqual([1, 1, 2, 2]);
  });

  it('keeps distinct scenes or incompatible dimensions separate', () => {
    const imgs = [
      makeImg({ name: 'Vandrel_A.png', folder: 'art/van/portrait', category: 'sprite', width: 600, height: 800 }),
      makeImg({ name: 'Vandrel_B.png', folder: 'art/van/portrait', category: 'sprite', width: 600, height: 800 }),
      makeImg({ name: 'Vandrel_A.png', folder: 'art/van/portrait', category: 'sprite', width: 1920, height: 1080 }),
    ];
    const stacks = stackArtImages(imgs);
    expect(stacks).toHaveLength(2);
    expect(variantBaseKey(imgs[0])).toBe('vandrel');
  });

  it('stacks visually similar dHashes, not names that only share letters', () => {
    const imgs = [
      makeImg({ name: 'sunflower.png', folder: 'images/sprites/nell', category: 'sprite', width: 600, height: 1000 }),
      makeImg({ name: 'sunflight.png', folder: 'images/sprites/nell', category: 'sprite', width: 600, height: 1000 }),
      makeImg({ name: 'scene_morning.png', folder: 'cg', category: 'cg', width: 1920, height: 1080 }),
      makeImg({ name: 'breakfast_still.png', folder: 'cg', category: 'cg', width: 1920, height: 1080 }),
    ];
    const hashes = new Map<string, string>([
      ['/game/cg/scene_morning.png', 'ffffffff00000000'],
      ['/game/cg/breakfast_still.png', 'ffffffff00000001'], // 1-bit difference (98%+ similar)
    ]);

    const stacks = stackArtImages(imgs, hashes);
    expect(stacks.map((s) => s.items.length)).toEqual([1, 1, 2]);
  });
});

it('collapses exact files across folders without crossing visibility or character boundaries', () => {
  const a = makeImg({ name: 'park.png' });
  const b = makeImg({ name: 'alias.png', folder: 'backgrounds', is_favorite: true });
  const c = makeImg({ name: 'park_night.png' });
  const d = makeImg({ name: 'park_day.png', character_id: 'other' });
  const images = [a, b, c, d];
  const copies = new Map(images.map((image) => [image.path, 0]));
  expect(distinctArt(images, copies, (img) => img === c)).toEqual([b, c, d]);
  expect(distinctArt([a], copies, () => false)).toEqual([a]);
  expect(stackArtImages([a, c], undefined, (img) => img === c)).toHaveLength(2);
});

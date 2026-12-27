import { describe, expect, it } from 'vitest';
import { GalleryImage, GameCharacter } from '../types';
import {
  assembleCharacterLooks,
  castCodesFor,
  parseLooksOrder,
  portraitPreferenceTokens,
  sortLooksByStory,
} from './characterAssemble';

const img = (
  folder: string,
  name: string,
  size?: { width: number; height: number }
): GalleryImage => ({
  path: `/${folder}/${name}`,
  name,
  folder,
  category: 'sprite',
  width: size?.width ?? 527,
  height: size?.height ?? 756,
});

const char = (partial: Partial<GameCharacter> = {}): GameCharacter =>
  ({
    id: 'g-local-vandrel',
    game_id: 'g',
    name: 'Vandrel',
    role: 'main',
    spoiler_level: 0,
    sort_order: 0,
    is_met: true,
    notes:
      "Lines: 10 | Ren'Py var: Vand_pr | Look: standing/sweater_green/smile | LooksOrder: waving:1,standing:7",
    ...partial,
  }) as GameCharacter;

describe('portraitPreferenceTokens', () => {
  it('reads Look notes from the character scan', () => {
    const toks = portraitPreferenceTokens(null, char().notes);
    expect(toks).toEqual(expect.arrayContaining(['standing', 'sweater', 'green', 'smile']));
  });

  it('ignores flattened dossier portrait cache paths', () => {
    const toks = portraitPreferenceTokens(
      '/portraits/g/art_character_pel_portrait_Pellam_A.png',
      "Ren'Py var: Pel"
    );
    expect(toks).toEqual([]);
  });
});

describe('parseLooksOrder', () => {
  it('reads pose beats from character notes', () => {
    const order = parseLooksOrder(char().notes);
    expect(order.get('waving')).toBe(1);
    expect(order.get('standing')).toBe(7);
  });
});

describe('assembleCharacterLooks', () => {
  it('previews uniform tops with separates and switches back from a suit intact', () => {
    const garment = (part: string) => img('sprites/van/clothes', `standing_${part}_r.png`);
    const uniform = garment('top_uniform');
    const pants = garment('bottom_pants');
    const shoes = garment('shoes');
    const suit = garment('full_suit');
    const parts = [img('sprites/van/base', 'standing_base_r.png'), garment('top_sweater'),
      pants, shoes, uniform, suit, img('sprites/van/face', 'face_smile_r.png')];
    const assemble = (outfit: string) => assembleCharacterLooks(parts, char(), ['van'], {
      'standing:Top': uniform.path, 'standing:Outfit': outfit,
    })[0];
    const separate = assemble('');
    expect(separate.options?.find(o => o.slot === 'Outfit')?.choices).toEqual([suit]);
    expect(separate.layers).toEqual(expect.arrayContaining([uniform, pants, shoes]));
    const dressed = assemble(suit.path);
    expect(dressed.layers).toEqual([parts[0], suit, parts[6]]);
    expect(separate.previewLayers?.('Outfit', suit.path)).toEqual(dressed.layers);
    expect(dressed.previewLayers?.('Outfit', '')).toEqual(separate.layers);
  });

  it('discovers matching wardrobe plates for custom poses', () => {
    const parts = [img('sprites/van/base', 'bashful_base_r.png'), img('sprites/van/clothes', 'bashful_top_tee_r.png'), img('sprites/van/face', 'face_smile_r.png')];
    expect(assembleCharacterLooks(parts, char(), ['van'])[0].layers).toEqual(parts);
  });

  it('matches numbered poses, direction and separate facial features without mixing cast aliases', () => {
    const layers = [
      img('sprites/van/base', 'pose2_base_left.png'),
      img('sprites/van/base', 'pose2_base_right.png'),
      img('sprites/van/heads', 'pose1_smile_left.png'),
      img('sprites/van/heads', 'pose2_neutral_right.png'),
      img('sprites/van/hair', 'back.png'),
      img('sprites/van/eyes', 'open.png'),
      img('sprites/van/mouth', 'smile.png'),
      img('sprites/van/bangs', 'front.png'),
      img('sprites/van/clothes', 'pose2_top_sweater_left.png'),
      img('sprites/vand/face', 'pose2_smile_left.png'),
    ];
    const looks = assembleCharacterLooks(layers, char(), ['van', 'vand']);
    expect(looks).toHaveLength(1);
    expect(looks[0].layers.map((layer) => layer.name)).toEqual([
      'back.png', 'pose2_base_right.png', 'pose2_neutral_right.png', 'open.png', 'smile.png', 'front.png',
    ]);
  });

  it('only assembles plain bases with a compatible measured face', () => {
    const body = img('sprites/van/body', 'body.png');
    const face = img('sprites/van/faces', 'neutral.png');
    expect(assembleCharacterLooks([body, face], char(), ['van'])[0].layers).toEqual([body, face]);
    expect(assembleCharacterLooks([body, { ...face, width: 90 }], char(), ['van'])).toEqual([]);
  });

  it('builds bust + full looks and sorts full bodies start→end', () => {
    const looks = assembleCharacterLooks(
      [
        img('art/character/van/portrait', 'Vandrel_A.png', { width: 150, height: 150 }),
        img('art/character/van/portrait', 'portrait_base_r.png', { width: 200, height: 200 }),
        img('art/character/van/portrait', 'portrait_top_sweater_base_r.png', {
          width: 200,
          height: 200,
        }),
        img('art/character/van/base', 'standing_base_r.png'),
        img('art/character/van/base', 'waving_base_r.png'),
        img('art/character/van/clothes', 'standing_top_sweater_base_r.png'),
        img('art/character/van/clothes', 'standing_bottom_shorts_base_r.png'),
        img('art/character/van/clothes', 'waving_top_shirt_base_r.png'),
        img('art/character/van/face', 'head_smile_r.png'),
      ],
      char(),
      ['van']
    );

    // Finished still wins over headless modular portrait_base+top.
    const bust = looks.find((l) => l.kind === 'bust')!;
    expect(bust.layers.map((l) => l.name)).toEqual(['Vandrel_A.png']);

    const full = looks.filter((l) => l.kind === 'full');
    expect(full[0].pose).toBe('waving');
    expect(full.map((l) => l.pose).indexOf('waving')).toBeLessThan(
      full.map((l) => l.pose).indexOf('standing')
    );

    const standing = full.find((l) => l.pose === 'standing')!;
    expect(standing.layers.map((l) => l.name)).toEqual([
      'standing_base_r.png',
      'standing_bottom_shorts_base_r.png',
      'standing_top_sweater_base_r.png',
      'head_smile_r.png',
    ]);
    expect(standing.storyLabel).toBe('Day 7');
    expect(sortLooksByStory(looks, 'end').filter((l) => l.kind === 'full')[0].pose).toBe('standing');
  });

  it('stacks Pellam mane from other/ and skips garment overlays', () => {
    const size = { width: 392, height: 713 };
    const pellam = char({
      id: 'g-local-pellam',
      name: 'Pellam',
      notes: "Lines: 1 | Ren'Py var: Pel | Look: standing/sweater/smile",
    });
    const looks = assembleCharacterLooks(
      [
        img('art/character/pel/base', 'standing_base_r.png', size),
        img('art/character/pel/clothes', 'standing_top_sweater_r.png', size),
        img('art/character/pel/clothes', 'standing_top_knit_cuffs_r.png', size),
        img('art/character/pel/clothes', 'standing_bottom_shorts_r.png', size),
        img('art/character/pel/clothes', 'standing_bottom_shorts_detail_r.png', size),
        img('art/character/pel/clothes', 'standing_shoes_r.png', size),
        img('art/character/pel/face', 'face_smile_r.png', size),
        img('art/character/pel/other', 'face_smile_mane_front_r.png', size),
        img('art/character/pel/other', 'face_smile_mane_short_r.png', size),
        // Wrong canvas — must not mix onto standing
        img('art/character/pel/base', 'cycling_base_r.png', { width: 800, height: 713 }),
        img('art/character/pel/clothes', 'cycling_top_sweater_r.png', { width: 800, height: 713 }),
      ],
      pellam,
      ['pel']
    );

    const standing = looks.find((l) => l.pose === 'standing')!;
    expect(standing.layers.map((l) => l.name)).toEqual([
      'standing_base_r.png',
      'standing_bottom_shorts_r.png',
      'standing_shoes_r.png',
      'standing_top_sweater_r.png',
      'face_smile_r.png',
      'face_smile_mane_front_r.png',
    ]);
    expect(standing.layers.some((l) => /cuffs|detail/.test(l.name))).toBe(false);

    // No same-canvas face → skip (would render as a headless torso).
    expect(looks.find((l) => l.pose === 'cycling')).toBeUndefined();
  });

  it('stacks Odalys hair_back under the face and hair_front above', () => {
    const size = { width: 323, height: 713 };
    const odalys = char({
      id: 'g-local-odalys',
      name: 'Odalys',
      notes: "Lines: 1 | Ren'Py var: Oda | Look: standing/cardigan/smile",
    });
    const looks = assembleCharacterLooks(
      [
        img('art/character/oda/base', 'standing_base_r.png', size),
        img('art/character/oda/clothes', 'standing_top_cardigan_r.png', size),
        img('art/character/oda/clothes', 'standing_bottom_jeans_r.png', size),
        img('art/character/oda/clothes', 'standing_shoes_r.png', size),
        img('art/character/oda/face', 'face_smile_r.png', size),
        img('art/character/oda/other', 'face_smile_hair_back_r.png', size),
        img('art/character/oda/other', 'face_smile_hair_front_r.png', size),
      ],
      odalys,
      ['oda']
    );
    expect(looks.find((l) => l.pose === 'standing')?.layers.map((l) => l.name)).toEqual([
      'face_smile_hair_back_r.png',
      'standing_base_r.png',
      'standing_bottom_jeans_r.png',
      'standing_shoes_r.png',
      'standing_top_cardigan_r.png',
      'face_smile_r.png',
      'face_smile_hair_front_r.png',
    ]);
  });

  it('ranks a front hair piece above a bun, with or without an underscore', () => {
    const size = { width: 323, height: 713 };
    const [look] = assembleCharacterLooks(
      [
        img('art/character/oda/base', 'standing_base_r.png', size),
        img('art/character/oda/face', 'face_smile_r.png', size),
        img('art/character/oda/other', 'face_smile_hair_bun_r.png', size),
        img('art/character/oda/other', 'face_smile_wispfront_hair_r.png', size),
      ],
      char({ name: 'Odalys', notes: "Ren'Py var: Oda" }),
      ['oda']
    );
    expect(look.layers.map((l) => l.name)).toContain('face_smile_wispfront_hair_r.png');
    expect(look.layers.map((l) => l.name)).not.toContain('face_smile_hair_bun_r.png');
  });

  it('assembles flat cast dumps (Sorrel-style, no base/clothes folders)', () => {
    const size = { width: 500, height: 750 };
    const sorrel = char({
      id: 'g-local-sorrel',
      name: 'Sorrel',
      notes: "Lines: 1 | Ren'Py var: So | Look: standing/smile",
    });
    const looks = assembleCharacterLooks(
      [
        img('art/character/sor', 'standing_base_r.png', size),
        img('art/character/sor', 'standing_top_sweater_r.png', size),
        img('art/character/sor', 'standing_bottom_shorts_r.png', size),
        img('art/character/sor', 'face_smile_r.png', size),
        img('art/character/sor/portrait', 'Sorrel_A.png', { width: 150, height: 150 }),
      ],
      sorrel,
      ['sor', 'so']
    );

    expect(looks.find((l) => l.kind === 'bust')?.layers.map((l) => l.name)).toEqual([
      'Sorrel_A.png',
    ]);
    const standing = looks.find((l) => l.pose === 'standing')!;
    expect(standing.layers.map((l) => l.name)).toEqual([
      'standing_base_r.png',
      'standing_bottom_shorts_r.png',
      'standing_top_sweater_r.png',
      'face_smile_r.png',
    ]);
  });

  it('skips orphan default mixes', () => {
    const looks = assembleCharacterLooks(
      [
        img('art/character/van/base', 'base1.png', { width: 463, height: 750 }),
        img('art/character/van/face', 'head_smile_r.png'),
      ],
      char(),
      ['van']
    );
    expect(looks.filter((l) => l.kind === 'full')).toHaveLength(0);
  });
});

describe('castCodesFor', () => {
  it('ignores cross-linked CG packs so Pellam does not inherit Vandrel/Sorrel codes', () => {
    const pellam = char({
      id: 'g-local-pellam',
      name: 'Pellam',
      aliases: 'Zorble',
      notes: "Lines: 1 | Ren'Py var: Pel | Look: standing/sweater/smile",
    });
    const tagged = (folder: string, name: string): GalleryImage => ({
      ...img(folder, name),
      character_id: pellam.id,
    });
    const codes = castCodesFor(
      pellam,
      [
        tagged('art/character/pel/base', 'standing_base_r.png'),
        tagged('art/character/pel/face', 'face_smile_r.png'),
        tagged('art/character/pel/portrait', 'Pellam_A.png'),
        // Mis-tagged scene packs living under other cast trees
        tagged('art/character/van/Special', '01_Base.png'),
        tagged('art/character/sor/Sorrel_Date_Clothes', '04_Sorrel.png'),
        tagged('art/character/ba/clothes', 'standing_top_longshirt_base_r.png'),
        tagged('art/character/xyz', 'whatever.png'),
      ],
      [{ key: 'pellam' }, { key: 'pel' }]
    );
    expect(codes).toEqual(expect.arrayContaining(['pel', 'pellam']));
    expect(codes).not.toEqual(expect.arrayContaining(['van']));
    expect(codes).not.toEqual(expect.arrayContaining(['sor']));
    expect(codes).not.toEqual(expect.arrayContaining(['ba']));
    expect(codes).not.toEqual(expect.arrayContaining(['xyz']));
  });
});

it('uses the ordered adapter composite only when every layer is available and aligned', () => {
  const a = img('assets', '002.png');
  const b = img('assets', '001.png');
  const person = char({ image_url: 'composite:/game/assets/002.png|/game/assets/001.png' });
  expect(assembleCharacterLooks([b, a], person, [])[0].layers).toEqual([a, b]);
  expect(assembleCharacterLooks([b], person, [])).toEqual([]);
  expect(assembleCharacterLooks([b, { ...a, width: 9 }], person, [])).toEqual([]);
});

it('changes expression and clothes without carrying choices into another pose', () => {
  const body = img('sprites/van/base', 'standing_base_r.png');
  const face = img('sprites/van/face', 'head_smile_r.png');
  const sad = img('sprites/van/face', 'head_sad_r.png');
  const top = img('sprites/van/clothes', 'standing_top_tee_r.png');
  const sweater = img('sprites/van/clothes', 'standing_top_sweater_r.png');
  const other = img('sprites/van/clothes', 'waving_top_sweater_r.png');
  const [look] = assembleCharacterLooks([body, face, sad, top, sweater, other], char(), ['van'],
    { 'standing:Expression': sad.path, 'standing:Top': top.path });
  expect(look.layers).toEqual([body, top, sad]);
  expect(look.options?.find((o) => o.slot === 'Top')?.choices).toEqual([top, sweater]);
});

it('keeps a unique shared hair pair on alternate expressions without covering the neck', () => {
  const body = img('sprites/oda/base', 'standing_base_r.png');
  const face = img('sprites/oda/face', 'face_worried.png');
  const back = img('sprites/oda/other', 'face_smile_hair_back_r.png');
  const front = img('sprites/oda/other', 'face_smile_hair_front_r.png');
  const [look] = assembleCharacterLooks([body, face, front, back], char({ name: 'Odalys' }), ['oda']);
  expect(look.layers).toEqual([back, body, face, front]);
});

it('keeps native offset plates in script order and requires every visible source', () => {
  const body = img('images/actor', 'body.png');
  const eyes = img('images/actor', 'eyes.png', { width: 80, height: 20 });
  const actor = char({
    image_url: 'composite:/cache/images_actor_body.png|/cache/images_actor_eyes.png',
    notes: 'Appearance: Latest save | SpriteLayout: {"size":[527,756],"offsets":[[0,0],[90,31]],"mirror":false}',
  });
  const [look] = assembleCharacterLooks([eyes, body], actor, []);
  expect(look.layers).toEqual([body, eyes]);
  expect(look.title).toBe('Latest save');
  expect(look.layout?.offsets[1]).toEqual([90,31]);
  expect(assembleCharacterLooks([body], actor, [])).toEqual([]);
});

it('retains a native flip on a single resolved sprite', () => {
  const doc = img('images/sprites/doc', 'zqxbrlp.png');
  const actor = char({ image_url: doc.path,
    notes: 'Appearance: Latest save | SpriteLayout: {"size":null,"offsets":[[0,0]],"mirror":true}' });
  expect(assembleCharacterLooks([doc], actor, [])[0].layout?.mirror).toBe(true);
});

it('keeps complete shorts and heads ahead of garment details and detached eyes', () => {
  const part = (folder: string, file: string) => img(`art/character/mord/${folder}`, file);
  const shorts = part('clothes', 'standing_bottom_shorts_r.png');
  const alternate = part('clothes', 'standing_bottom_briefs_base_r.png');
  const head = part('face', 'head_smile_r.png');
  const pieces = [part('base', 'standing_base_r.png'), alternate, shorts, head,
    part('face', 'head_smile_eyes_r.png'), part('clothes', 'standing_bottom_shorts_detail_r.png')];
  const person = char({ name: 'Mordan', notes: 'Look: standing/sweater_grey/slacks_red/smile',
    image_url: 'composite:/standing_base_r.png|/standing_bottom_shorts_detail_r.png' });
  const [look] = assembleCharacterLooks(pieces, person, ['mord']);
  expect(look.layers).toEqual([pieces[0], shorts, head]);
  const [manual] = assembleCharacterLooks(pieces, person, ['mord'], { 'standing:Bottom': alternate.path });
  expect(manual.layers).toContain(alternate);
});

describe('castCodesFor with a shortened folder', () => {
  const person = (id: string, name: string, notes = '') => char({ id, name, notes, aliases: '' });
  const marisol = person('s', 'Marisol', "Ren'Py var: mar");
  const marko = person('k', 'Marko');
  const ian = person('i', 'Ian');
  const dad = person('d', "Ian's Dad");
  const cast = [marisol, marko, ian, dad];
  const art = ['mar', 'marko', 'ian', 'pel'].map((code) => img(`images/characters/${code}/base`, 'standing_base.png'));
  const codes = (who: GameCharacter, images = art, people = cast) => castCodesFor(who, images, [], people, images);

  it('does not give one character the folder of another', () => {
    expect(codes(marko)).toContain('marko');
    expect(codes(marko)).not.toContain('mar');
    expect(codes(dad)).not.toContain('ian');
    // The owner keeps it, and so does Ian's Dad’s son.
    expect(codes(marisol)).toContain('mar');
    expect(codes(ian)).toContain('ian');
  });

  it('skips a shortened folder for a character with a full-name one', () => {
    expect(codes(marko, art, [marko])).not.toContain('mar');
  });

  it('gives a shortened folder to nobody when two characters could claim it', () => {
    const shared = art.filter((i) => i.folder !== 'images/characters/marko/base');
    const martin = person('t', 'Martin');
    const marina = person('n', 'Marina');
    expect(codes(martin, shared, [martin, marina])).not.toContain('mar');
    expect(codes(marina, shared, [martin, marina])).not.toContain('mar');
    // Two entries for one person are not two claims.
    const pellam = person('l', 'Pellam');
    expect(codes(pellam, art, [pellam, person('p', 'Phone Pellam')])).toContain('pel');
  });

  it('never shortens a possessive name to the owner', () => {
    expect(codes(dad, art, [dad])).not.toContain('ian');
  });
});

import { describe, expect, it } from 'vitest';
import { classifySpriteKind } from './artLayers';

const img = (folder: string, name: string) => ({
  path: `/${folder}/${name}`,
  name,
  folder,
  category: 'sprite' as const,
});

describe('classifySpriteKind', () => {
  it('splits layered trees', () => {
    expect(classifySpriteKind(img('art/character/mord/clothes', 'shirt.png'))).toBe('clothes');
    expect(classifySpriteKind(img('art/character/ba/face', 'head_grin_r.png'))).toBe('expression');
    expect(classifySpriteKind(img('art/character/van/base', 'standing_base_r.png'))).toBe('body');
    expect(classifySpriteKind(img('art/character/pel/other', 'head_annoyed_glasses_r.png'))).toBe(
      'detail'
    );
    expect(classifySpriteKind(img('art/character/van/portrait', 'Vandrel_A.png'))).toBe('portrait');
    expect(classifySpriteKind(img('art/character/van/portrait', 'portrait_top_shirt_base_r.png'))).toBe(
      'clothes'
    );
    expect(classifySpriteKind(img('art/character/van/portrait', 'portrait_base_r.png'))).toBe('body');
  });

  it('moves garment trim / shade overlays out of Clothes', () => {
    expect(
      classifySpriteKind(img('art/character/van/clothes', 'waving_bottom_shorts_trim_r.png'))
    ).toBe('detail');
    expect(
      classifySpriteKind(img('art/character/van/clothes', 'shrug_top_shirt_base_r.png'))
    ).toBe('clothes');
    expect(
      classifySpriteKind(img('art/character/van/portrait', 'portrait_top_shirt_trim_r.png'))
    ).toBe('detail');
  });

  it('keeps whole poses as full sprites', () => {
    expect(classifySpriteKind(img('images/sprites/pib', 'pib_smile.png'))).toBe('sprite');
    expect(classifySpriteKind(img('images/sprites/gorvan', 'idle.png'))).toBe('sprite');
    expect(classifySpriteKind(img('images/sprites/captain', 'zqxvmtw.png'))).toBe('sprite');
  });

  it('classifies flat cast dumps as body/clothes/expression', () => {
    expect(classifySpriteKind(img('art/character/sor', 'standing_base_r.png'))).toBe('body');
    expect(classifySpriteKind(img('art/character/sor', 'standing_top_sweater_r.png'))).toBe('clothes');
    expect(classifySpriteKind(img('art/character/sor', 'face_smile_r.png'))).toBe('expression');
  });

  it('marks numbered and mid-sequence scene composites as scene layers', () => {
    expect(
      classifySpriteKind(img('art/character/sor/Sorrel_Date_Clothes', '02_RobinHair.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/sor/Sorrel_Date_Clothes', '01_RobinSkin.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special/Vandrel_Workshop', '04_Robin_A_Hair.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special', 'VandrelMarket_02_RobinHair.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special', 'VandrelMarket_03_RobinEyes.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/sor/SorrelParade', 'SorrelParade_02_RobinEyes.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/sor/Sorrel_Stargazing', '04B_07_Mouth.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special/Vandreladultb', '05_RobinFaceCalm_Ink.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special/Vandrel_ShowerDuet', '00_Base.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/van/Special/Vandrel_ShowerDuet', '02_VandrelBody.png'))
    ).toBe('scene_layer');
    expect(classifySpriteKind(img('art/character/mord/MordanShower', 'MC_Hair.png'))).toBe(
      'scene_layer'
    );
    expect(classifySpriteKind(img('art/character/mord/MordanShower', 'MC_Eyes.png'))).toBe(
      'scene_layer'
    );
    expect(classifySpriteKind(img('art/character/mord/MordanSauna', 'Steam_Base.png'))).toBe(
      'scene_layer'
    );
    expect(
      classifySpriteKind(img('art/character/pel/Pellam_Kayaking', '03_RobinClothes.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/sor/Sorrel_Date_Clothes', '04_Sorrel.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/sor/Sorrel_Date_Clothes', '06_Vest.png'))
    ).toBe('scene_layer');
    expect(
      classifySpriteKind(img('art/character/pel/Pellam_Epilogue/Balcony', '02_RobinHair_A.png'))
    ).toBe('scene_layer');
    expect(classifySpriteKind(img('art/character/pel/Regatta', '01_Base.png'))).toBe(
      'scene_layer'
    );
  });

  it('detects shading / coloring overlays', () => {
    expect(classifySpriteKind(img('images/sprites/aria', 'aria_blush_overlay.png'))).toBe('detail');
    expect(classifySpriteKind(img('images/sprites/aria', 'aria_shade.png'))).toBe('detail');
  });
});

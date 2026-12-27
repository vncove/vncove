import { describe, expect, it } from 'vitest';
import {
  classifyFromName,
  isCastIdFolder,
  isExactSpritePartFolder,
} from './artClassify';

describe('classifyFromName', () => {
  it('keeps classic Ren\'Py folders', () => {
    expect(classifyFromName('images/cgs/Ch01/sunset.png')).toBe('cg');
    expect(classifyFromName('images/backgrounds/lab.png')).toBe('bg');
    expect(classifyFromName('images/sprites/marisol/blush.png')).toBe('sprite');
    expect(classifyFromName('gui/button/idle.png')).toBe('ui');
  });

  it('keeps wardrobe folders under cast ids as sprites', () => {
    expect(classifyFromName('art/character/mord/clothes/shirt.png')).toBe('sprite');
    expect(classifyFromName('art/character/sor/head_smile_r.png')).toBe('sprite');
    expect(classifyFromName('art/character/sor/standing_base_r.png')).toBe('sprite');
    expect(classifyFromName('art/character/Thanks.png')).toBe('sprite');
  });

  it('does not treat CamelCase / Special packs as cast-id sprites', () => {
    expect(classifyFromName('art/character/mord/MordanBanquet/01_Hair.png')).toBe('cg');
    expect(classifyFromName('art/character/van/Special/VandrelMarket_02_RobinHair.png')).toBe('cg');
    expect(classifyFromName('art/character/sor/Sorrel_Date_Clothes/02_RobinHair.png')).toBe('cg');
    expect(classifyFromName('art/character/special/intro/LakeKiss/01.png')).toBe('cg');
    expect(classifyFromName('art/character/mord/Mordan_Sunset/01.png')).toBe('cg');
    expect(classifyFromName('art/character/special/snapshots/dor/Dorian_01.png')).toBe('cg');
    expect(classifyFromName('art/character/npc/wendel/idle.png')).toBe('sprite');
    expect(classifyFromName('art/character/dor/strip/01_Base.png')).toBe('cg');
  });

  it('marks adult packs as events', () => {
    expect(classifyFromName('art/character/mord/MordanNsfw/01.png')).toBe('event');
    expect(classifyFromName('art/character/dor/DorianHcg/01.png')).toBe('event');
    expect(classifyFromName('art/character/van/Special/Vandreladultb/05_RobinFaceCalm_Ink.png')).toBe(
      'event'
    );
    expect(classifyFromName('art/character/pel/Pellam_Showernsfw/09_Overlay.png')).toBe('event');
  });

  it('keeps scene plates as backgrounds', () => {
    expect(classifyFromName('art/character/mord/MordanShower/BG.png')).toBe('bg');
    expect(classifyFromName('art/character/mord/MordanBanquet/00_Background.png')).toBe('bg');
  });
});

describe('cast / part folder helpers', () => {
  it('accepts lowercase cast codes only', () => {
    expect(isCastIdFolder('sor')).toBe(true);
    expect(isCastIdFolder('gorvan')).toBe(true);
    expect(isCastIdFolder('MordanBanquet')).toBe(false);
    expect(isCastIdFolder('Special')).toBe(false);
    expect(isCastIdFolder('special')).toBe(false);
    expect(isCastIdFolder('intro')).toBe(false);
  });

  it('requires exact wardrobe folders', () => {
    expect(isExactSpritePartFolder('clothes')).toBe(true);
    expect(isExactSpritePartFolder('face')).toBe(true);
    expect(isExactSpritePartFolder('Sorrel_Date_Clothes')).toBe(false);
  });
});

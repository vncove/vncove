import { describe, expect, it } from 'vitest';
import { GalleryImage } from '../types';
import {
  assembleScenes,
  parseLayerName,
  pickDefaultLayers,
} from './sceneAssemble';

const img = (
  folder: string,
  name: string,
  extra: Partial<GalleryImage> = {}
): GalleryImage => ({
  path: `/${folder}/${name}`,
  name,
  folder,
  category: 'sprite',
  ...extra,
});

describe('parseLayerName', () => {
  it('reads leading sequence + variant letter', () => {
    expect(parseLayerName('02_Head_A.png')).toEqual({
      seq: '02',
      slot: 'Head',
      variant: 'A',
      sortKey: '02_Head_A',
    });
    expect(parseLayerName('05_ArmLeft_A_Skin.png')).toEqual({
      seq: '05',
      slot: 'ArmLeft_Skin',
      variant: 'A',
      sortKey: '05_ArmLeft_A_Skin',
    });
    expect(parseLayerName('04_Robin_A_Hair.png')).toEqual({
      seq: '04',
      slot: 'Robin_Hair',
      variant: 'A',
      sortKey: '04_Robin_A_Hair',
    });
  });

  it('reads mid-sequence dump names', () => {
    expect(parseLayerName('VandrelMarket_02_RobinHair.png')).toEqual({
      seq: '02',
      slot: 'RobinHair',
      variant: '',
      sortKey: '02_RobinHair',
    });
  });

  it('skips hotspot / hover / idle chrome', () => {
    expect(parseLayerName('Hotspot_01.png')).toBeNull();
    expect(parseLayerName('hover.png')).toBeNull();
    expect(parseLayerName('idle.png')).toBeNull();
    expect(parseLayerName('Notes.png')).toBeNull();
  });
});

describe('pickDefaultLayers', () => {
  it('keeps Skin+Ink of the same letter and prefers A over B', () => {
    const folder = 'art/character/van/Special/Vandrel_Workshop';
    const layers = pickDefaultLayers([
      img(folder, '00_Background.png'),
      img(folder, '01_Robin_A.png'),
      img(folder, '01_Robin_B.png'),
      img(folder, '05_ArmLeft_A_Skin.png'),
      img(folder, '05_ArmLeft_B_Skin.png'),
      img(folder, '06_ArmLeft_A_Ink.png'),
      img(folder, '06_ArmLeft_B_Ink.png'),
      img(folder, 'Hotspot_01.png'),
      img(folder, 'hover.png'),
    ]);
    expect(layers.map((l) => l.name)).toEqual([
      '00_Background.png',
      '01_Robin_A.png',
      '05_ArmLeft_A_Skin.png',
      '06_ArmLeft_A_Ink.png',
    ]);
  });

  it('leaves an Abstract plate off when there is a Background', () => {
    const folder = 'art/character/mord/MordanBanquet';
    const layers = pickDefaultLayers([
      img(folder, '00_Background.png'),
      img(folder, '01_Abstract.png'),
      img(folder, '01_Mordan.png'),
      img(folder, '02_Head_A.png'),
      img(folder, '02_Head_B.png'),
    ]);
    expect(layers.map((l) => l.name)).toEqual([
      '00_Background.png',
      '01_Mordan.png',
      '02_Head_A.png',
    ]);
  });

  it('keeps an Abstract plate that is the only backdrop', () => {
    const folder = 'art/character/mord/MordanBanquet';
    const layers = pickDefaultLayers([img(folder, '00_Abstract.png'), img(folder, '01_Mordan.png')]);
    expect(layers.map((l) => l.name)).toEqual(['00_Abstract.png', '01_Mordan.png']);
  });
});

describe('assembleScenes', () => {
  it('builds one composite per scene pack', () => {
    const folder = 'art/character/van/Special/PierKiss';
    const scenes = assembleScenes([
      img(folder, '00_Background.png'),
      img(folder, '01_Robin_A_Body.png'),
      img(folder, '01_Robin_B_Body.png'),
      img(folder, '02_Vandrel.png'),
      img(folder, '03_Robin_A_Hair.png'),
      img('art/character/van/clothes', 'shirt.png'),
      img('images/cg', 'ending01.png', { category: 'cg' }),
    ]);
    expect(scenes).toHaveLength(1);
    expect(scenes[0].title).toBe('PierKiss');
    expect(scenes[0].layers.map((l) => l.name)).toEqual([
      '00_Background.png',
      '01_Robin_A_Body.png',
      '02_Vandrel.png',
      '03_Robin_A_Hair.png',
    ]);
    expect(scenes[0].id).toBe(`assembled:${folder}`);
  });

  it('marks adult pack folders as event', () => {
    const folder = 'art/character/van/Special/Vandrelnsfwb';
    const scenes = assembleScenes([
      img(folder, '00_Base.png'),
      img(folder, '05_RobinFaceCalm_Ink.png'),
    ]);
    expect(scenes).toHaveLength(1);
    expect(scenes[0].category).toBe('event');
    expect(scenes[0].spoiler_level).toBe(2);
  });
});

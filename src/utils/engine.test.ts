import { describe, it, expect } from 'vitest';
import { engineLabel, capsForEngine, ENGINE_LABELS } from './engine';
import { isPlatformMac, isICloudSyncSupported, isTranslationSupported } from './paths';

describe('engine utils', () => {
  it('formats engine labels correctly', () => {
    expect(engineLabel('renpy')).toBe("Ren'Py");
    expect(engineLabel('godot')).toBe("Godot");
    expect(engineLabel('unity')).toBe("Unity");
    expect(engineLabel(null)).toBe("Other");
    expect(engineLabel('unknown')).toBe("unknown");
    expect(ENGINE_LABELS.renpy).toBe("Ren'Py");
  });

  it('provides capabilities for renpy', () => {
    const caps = capsForEngine('renpy');
    expect(caps.saves_supported).toBe(true);
    expect(caps.host_runtime_match).toBe(true);
    expect(caps.fonts_layer).toBe(true);
    expect(caps.art_gallery).toBe(true);
    expect(caps.music_extractor).toBe(true);
    expect(caps.translate_batch).toBe(isPlatformMac());
  });

  it('provides capabilities for unity and godot', () => {
    const unityCaps = capsForEngine('unity');
    expect(unityCaps.saves_supported).toBe(true);
    expect(unityCaps.override_annoyances).toBe(true);
    expect(unityCaps.host_runtime_match).toBe(false);

    const godotCaps = capsForEngine('godot');
    expect(godotCaps.saves_supported).toBe(true);
    expect(godotCaps.override_annoyances).toBe(true);
    expect(godotCaps.host_runtime_match).toBe(false);
  });

  it('provides capabilities for rpgmaker, kirikiri, tyrano, and other', () => {
    const rpgCaps = capsForEngine('rpgmaker');
    expect(rpgCaps.saves_supported).toBe(true);
    expect(rpgCaps.continue_supported).toBe(false);

    const kiriCaps = capsForEngine('kirikiri');
    expect(kiriCaps.saves_supported).toBe(false);

    const tyranoCaps = capsForEngine('tyrano');
    expect(tyranoCaps.saves_supported).toBe(false);

    const otherCaps = capsForEngine('other');
    expect(otherCaps.saves_supported).toBe(false);
  });

  it('gates macOS-only features correctly', () => {
    expect(isICloudSyncSupported()).toBe(isPlatformMac());
    expect(isTranslationSupported()).toBe(isPlatformMac());
  });
});

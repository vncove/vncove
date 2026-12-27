import { CoreCapabilities, CoreInfo, EngineId } from '../types';
import { safeInvoke } from '../hooks/useTauri';

/** Fallback labels when catalog hasn’t loaded. */
export const ENGINE_LABELS: Record<EngineId, string> = {
  renpy: "Ren'Py",
  rpgmaker: 'RPG Maker',
  unity: 'Unity',
  kirikiri: 'KiriKiri',
  tyrano: 'Tyrano',
  godot: 'Godot',
  other: 'Other',
};

export const DEFAULT_ENGINE_ORDER: EngineId[] = [
  'renpy',
  'rpgmaker',
  'unity',
  'kirikiri',
  'tyrano',
  'godot',
  'other',
];

export function engineLabel(id: string | null | undefined, catalog?: CoreInfo[]): string {
  if (!id) return 'Other';
  const fromCat = catalog?.find((c) => c.id === id)?.label;
  if (fromCat) return fromCat;
  return ENGINE_LABELS[id as EngineId] ?? id;
}

export function capsForEngine(id: string | null | undefined, catalog?: CoreInfo[]): CoreCapabilities {
  const found = catalog?.find((c) => c.id === id)?.capabilities;
  if (found) return found;
  const isMac = typeof navigator === 'undefined' || /mac|darwin/i.test(navigator.userAgent);
  if (id === 'renpy') {
    return {
      saves_supported: true,
      continue_supported: true,
      load_slot_supported: true,
      runtime_pin: true,
      a11y_tts: true,
      override_annoyances: true,
      progress_dialogue: false,
      progress_manual: true,
      host_runtime_match: true,
      translate_batch: isMac,
      fonts_layer: true,
      art_gallery: true,
      music_extractor: true,
      character_scan: true,
    };
  }
  if (id === 'rpgmaker') {
    return {
      saves_supported: true,
      continue_supported: false,
      load_slot_supported: false,
      runtime_pin: false,
      a11y_tts: false,
      override_annoyances: false,
      progress_dialogue: false,
      progress_manual: true,
      host_runtime_match: false,
      translate_batch: false,
      fonts_layer: false,
      art_gallery: false,
      music_extractor: false,
    };
  }
  if (id === 'godot' || id === 'unity') {
    return {
      saves_supported: true,
      continue_supported: false,
      load_slot_supported: false,
      runtime_pin: false,
      a11y_tts: false,
      override_annoyances: true,
      progress_dialogue: false,
      progress_manual: true,
      host_runtime_match: false,
      translate_batch: false,
      fonts_layer: false,
      art_gallery: false,
      music_extractor: false,
    };
  }
  return {
    saves_supported: false,
    continue_supported: false,
    load_slot_supported: false,
    runtime_pin: false,
    a11y_tts: false,
    override_annoyances: false,
    progress_dialogue: false,
    progress_manual: true,
    host_runtime_match: false,
    translate_batch: false,
    fonts_layer: false,
    art_gallery: false,
    music_extractor: false,
  };
}

let catalogCache: CoreInfo[] | null = null;

export async function loadCoresCatalog(): Promise<CoreInfo[]> {
  if (catalogCache) return catalogCache;
  try {
    const list = await safeInvoke<CoreInfo[]>('get_cores_catalog');
    catalogCache = list ?? fallbackCatalog();
  } catch {
    catalogCache = fallbackCatalog();
  }
  return catalogCache;
}

function fallbackCatalog(): CoreInfo[] {
  return DEFAULT_ENGINE_ORDER.map((id) => ({
    id,
    label: ENGINE_LABELS[id],
    capabilities: capsForEngine(id),
  }));
}

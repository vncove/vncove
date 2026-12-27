import type { SaveSlot } from '../types';

// Only numeric engine slots are safe to display. Keep original IDs and paths for IPC.
export function safeSlot(id?: string | null) {
  return id && /^(?:(?:auto|quick)-)?\d+(?:-\d+)*$/i.test(id) ? id : null;
}

export function concealedSave(save: SaveSlot, index: number): SaveSlot {
  const slot = safeSlot(save.is_backup ? save.display_name : save.load_slot_id);
  const persistent = (save.kind || '').toLowerCase() === 'persistent' || /(^|[\\/])persistent$/i.test(save.slot_name || '');
  // Game-wide data has no story position, so its fixed label is not a spoiler.
  const title = persistent ? 'Game-wide data' : slot ? `Slot ${slot}` : `${!save.is_backup ? 'Save' : save.kind === 'file' ? 'Old file' : 'Backup'} ${index + 1}`;
  return { ...save, display_name: title, slot_name: title, screenshot: null, page_name: null, save_dir: null };
}

import { describe, expect, it } from 'vitest';
import { concealedSave } from './spoilerSave';
import type { SaveSlot } from '../types';

const base = { id: 'a', game_id: 'g', file_path: '/x', is_backup: false } as unknown as SaveSlot;

describe('concealedSave', () => {
  it('labels persistent data consistently instead of numbering it', () => {
    expect(concealedSave({ ...base, slot_name: 'persistent' }, 3).display_name).toBe('Game-wide data');
  });
  it('keeps numeric slots and hides other names', () => {
    expect(concealedSave({ ...base, slot_name: 'Chapter 4: Betrayal', load_slot_id: '1-1' }, 0).display_name).toBe('Slot 1-1');
    expect(concealedSave({ ...base, slot_name: 'Chapter 4: Betrayal' }, 1).display_name).toBe('Save 2');
    const old = { ...base, slot_name: 'x', display_name: 'endings/betrayal.png', is_backup: true, kind: 'file' };
    expect(concealedSave(old, 0)).toMatchObject({ display_name: 'Old file 1', slot_name: 'Old file 1' });
  });
});

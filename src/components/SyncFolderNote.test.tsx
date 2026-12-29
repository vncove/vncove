import { render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';
import * as tauri from '../hooks/useTauri';
import { SyncFolderNote } from './SyncFolderNote';

afterEach(() => vi.restoreAllMocks());

it.each([
  [{ path: '/cloud/Top/Saves', is_inner: true, unseen: null }, 'VNCove uses the Saves folder in it: /cloud/Top/Saves'],
  [{ path: '/cloud/Top', is_inner: false, unseen: '/cloud/Top/Saves' }, /uses \/cloud\/Top and doesn’t see the saves in \/cloud\/Top\/Saves\./],
])('says which folder is used (%#)', async (folder, text) => {
  vi.spyOn(tauri, 'safeInvoke').mockResolvedValue(folder);
  render(<SyncFolderNote path="/cloud/Top" />);
  expect(await screen.findByRole('note')).toHaveTextContent(text);
});

it('says nothing if the chosen folder is the one', async () => {
  const invoke = vi.spyOn(tauri, 'safeInvoke').mockResolvedValue({ path: '/cloud/Top', is_inner: false, unseen: null });
  render(<SyncFolderNote path="/cloud/Top" />);
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledWith('get_sync_folder', { path: '/cloud/Top' }));
  expect(screen.queryByRole('note')).toBeNull();
});

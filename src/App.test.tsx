import { act, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { expect, it, vi } from 'vitest';
import App from './App';
import { MOCK_GAMES } from './data/mockData';
import * as tauri from './hooks/useTauri';
import { useLibraryStore } from './stores/libraryStore';
import { useUiPrefsStore } from './stores/uiPrefsStore';

const heard = vi.hoisted(() => new Map<string, (event: { payload: unknown }) => void>());
vi.mock('@tauri-apps/api/event', () => ({
  listen: async (name: string, handler: (event: { payload: unknown }) => void) => {
    heard.set(name, handler);
    return () => {};
  },
}));

it('shows a slow cover on the open game page when it arrives, and what an import kept', async () => {
  const game = { ...MOCK_GAMES[0], id: 'slow', title: 'Paper Lighthouse', cover_image: '/covers/old.jpg' };
  vi.spyOn(tauri, 'safeInvoke').mockImplementation((async (command: string) =>
    command === 'get_game' ? game : command === 'get_all_games' ? [game] : null) as typeof tauri.safeInvoke);
  vi.spyOn(tauri, 'isTauri').mockReturnValue(true);
  (window as any).__TAURI_INTERNALS__.convertFileSrc = (path: string) => `asset:${path}`;
  useUiPrefsStore.setState({ hasCompletedSetup: true, spoilerAccess: { covers: true, saves: true } });
  useLibraryStore.setState({ games: [game] });
  const { container } = render(<MemoryRouter initialEntries={['/game/slow']}><App /></MemoryRouter>);
  await screen.findAllByText('Paper Lighthouse');
  await vi.waitFor(() => expect(container.innerHTML).toContain('/covers/old.jpg'));

  act(() => heard.get('vncove-cover-arrived')!({ payload: { ...game, notes: 'stale', cover_image: '/covers/new.jpg' } }));
  expect(container.innerHTML).toContain('/covers/new.jpg');
  expect(container.innerHTML).not.toContain('/covers/old.jpg');
  expect(useLibraryStore.getState().games).toEqual([{ ...game, cover_image: '/covers/new.jpg' }]);

  act(() => heard.get('vncove-import-note')!({ payload: 'Both versions of a save were kept.' }));
  expect(screen.getByText('Both versions of a save were kept.')).toBeVisible();
});

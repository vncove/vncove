import { afterEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Library } from './Library';
import { MOCK_GAMES } from '../data/mockData';
import { useLibraryStore } from '../stores/libraryStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import * as paths from '../utils/paths';
import * as tauri from '../hooks/useTauri';
import * as toast from '../utils/toast';

vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

afterEach(() => {
  vi.restoreAllMocks();
  useLibraryStore.setState(useLibraryStore.getInitialState());
});

it('distinguishes failed checks from no updates and lets readers toggle results explicitly', async () => {
  const notify = vi.spyOn(toast, 'showToast').mockImplementation(() => {});
  useLibraryStore.setState({
    games: MOCK_GAMES,
    fetchGames: vi.fn(),
    fetchPendingUpdates: vi.fn(),
    fetchLibraryPath: vi.fn(),
  });
  const original = tauri.safeInvoke;
  let failed = true;
  vi.spyOn(tauri, 'safeInvoke').mockImplementation(async (command, args) => {
    if (command !== 'check_all_game_updates') return original(command, args);
    if (!failed) useLibraryStore.setState({ pendingUpdateIds: [MOCK_GAMES[0].id] });
    return { checked: 2, errors: failed ? 2 : 0, found: failed ? 0 : 1, results: [] } as any;
  });
  render(<MemoryRouter><Library /></MemoryRouter>);
  const check = screen.getByRole('button', { name: 'Check library for updates' });
  fireEvent.click(check);
  await waitFor(() => expect(notify).toHaveBeenCalledWith(expect.stringContaining('2 update checks failed'), 'error'));
  expect(screen.getByText('Some titles need attention')).toBeVisible();
  failed = false;
  fireEvent.click(screen.getByText('Check again'));
  fireEvent.click(await screen.findByText('Later'));
  const toggle = await screen.findByRole('button', { name: 'Filter by updates (1 in library)' });
  expect(useLibraryStore.getState().hasUpdateOnly).toBe(false);
  fireEvent.click(toggle);
  expect(useLibraryStore.getState().hasUpdateOnly).toBe(true);
  fireEvent.click(toggle);
  expect(useLibraryStore.getState().hasUpdateOnly).toBe(false);
});

it('shows progress immediately and waits for a choice before opening the update wizard', async () => {
  const game = MOCK_GAMES[0];
  useLibraryStore.setState({
    games: [game], fetchGames: vi.fn(), fetchPendingUpdates: vi.fn(), fetchLibraryPath: vi.fn(),
  });
  const original = tauri.safeInvoke;
  let finish!: (value: any) => void;
  const pending = new Promise<any>(resolve => { finish = resolve; });
  vi.spyOn(tauri, 'safeInvoke').mockImplementation((command, args) => {
    if (command !== 'check_all_game_updates') return original(command, args);
    args?.onProgress.onmessage([0, 1, game.title]);
    return pending;
  });
  const { openUrl: open } = await import('@tauri-apps/plugin-opener');
  render(<MemoryRouter><Library /></MemoryRouter>);
  fireEvent.click(screen.getByRole('button', { name: 'Check library for updates' }));
  expect(screen.getByRole('progressbar', { name: 'Library scan' })).toBeVisible();
  expect(screen.getByText(`Checking ${game.title}`)).toBeVisible();
  fireEvent.click(screen.getByText('Hide progress'));
  fireEvent.click(screen.getByText('View check progress…'));
  const url = 'https://github.com/studio/game/releases/tag/v2.0';
  finish({ checked: 1, found: 1, errors: 0, results: [{
    game_id: game.id, current_version: '1.0', remote_version: '2.0', remote_url: url, has_update: true,
  }] });
  const update = await screen.findByRole('button', { name: `Update ${game.title}` });
  expect(screen.getByText('Later')).toBeVisible();
  expect(open).not.toHaveBeenCalled();
  fireEvent.click(update);
  expect(await screen.findByText('Update title')).toBeVisible();
  expect(screen.getByTitle(url)).toBeVisible();
  await waitFor(() => expect(open).toHaveBeenCalledWith(url));
});

it('uses the unified Import Spark saves label in the library header and empty state', () => {
  vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
  useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'spark' });
  useLibraryStore.setState({
    games: [],
    loading: false,
    fetchGames: vi.fn(),
    fetchPendingUpdates: vi.fn(),
    fetchLibraryPath: vi.fn(),
  });
  render(<MemoryRouter><Library /></MemoryRouter>);

  const sparkButtons = screen.getAllByRole('button', { name: 'Import Spark saves' });
  expect(sparkButtons).toHaveLength(2);
  expect(screen.queryByRole('button', { name: /Pull Cloud Saves/i })).toBeNull();
  expect(screen.queryByRole('button', { name: /Pull from iCloud Saves/i })).toBeNull();
});

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { safeInvoke } from '../hooks/useTauri';
import type { Game } from '../types';
import { showToast } from '../utils/toast';
import { useLaunchStore } from './launchStore';
import { useUiPrefsStore } from './uiPrefsStore';

const fetchGames = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));
const minimize = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/window', () => ({ getCurrentWindow: () => ({ minimize }) }));
vi.mock('../utils/toast', () => ({ showToast: vi.fn() }));
vi.mock('../hooks/useTauri', () => ({ isTauri: () => true, safeInvoke: vi.fn() }));
vi.mock('./readingHabitsStore', () => ({
  useReadingHabitsStore: { getState: () => ({ fetchStats: vi.fn() }) },
}));
vi.mock('./libraryStore', () => ({
  useLibraryStore: { getState: () => ({ fetchGames }) },
}));

const session = { gameId: 'game', pid: 42, path: '/game', ready: true };
const invoke = vi.mocked(safeInvoke);

describe('post-play portrait refresh', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    fetchGames.mockReset();
    invoke.mockReset().mockImplementation(async (cmd) => cmd === 'refresh_played_portraits');
    useLaunchStore.setState({ running: { game: session }, portraitRevision: {} });
  });

  afterEach(() => {
    useLaunchStore.getState().markExited('game', false);
    vi.useRealTimers();
  });

  it('refreshes once after two confirmed dead polls and invalidates only this game', async () => {
    useLaunchStore.getState().startWatch(session);
    await vi.advanceTimersByTimeAsync(1000);
    expect(invoke).not.toHaveBeenCalledWith('refresh_played_portraits', expect.anything());
    await vi.advanceTimersByTimeAsync(3000);
    useLaunchStore.getState().markExited('game');
    expect(invoke.mock.calls.filter(([cmd]) => cmd === 'refresh_played_portraits'))
      .toEqual([['refresh_played_portraits', { gameId: 'game' }]]);
    expect(invoke).toHaveBeenCalledWith('end_play_session_cmd', { gameId: 'game' });
    expect(useLaunchStore.getState().portraitRevision).toEqual({ game: 1 });
  });

  it('skips failed starts and inconclusive watcher errors', async () => {
    useLaunchStore.setState({ running: { game: { ...session, ready: false } } });
    useLaunchStore.getState().markExited('game');
    invoke.mockRejectedValue(new Error('watcher unavailable'));
    useLaunchStore.setState({ running: { game: session } });
    useLaunchStore.getState().startWatch(session);
    await vi.advanceTimersByTimeAsync(5000);
    expect(invoke).not.toHaveBeenCalledWith('refresh_played_portraits', expect.anything());
    expect(useLaunchStore.getState().portraitRevision).toEqual({});
  });

  it('waits for one round of checks before it starts the next', async () => {
    let open = 0;
    let most = 0;
    invoke.mockImplementation(async (cmd) => {
      if (!cmd.startsWith('title_')) return false;
      most = Math.max(most, (open += 1));
      await new Promise((done) => setTimeout(done, 5000));
      open -= 1;
      return false;
    });
    useLaunchStore.getState().startWatch(session);
    await vi.advanceTimersByTimeAsync(60_000);
    expect(most).toBe(1);
    expect(useLaunchStore.getState().running).toEqual({});
    // Two rounds of two questions, and none left waiting.
    expect(invoke.mock.calls.filter(([cmd]) => cmd.startsWith('title_'))).toHaveLength(4);
  });

  it('still saves progress every 30 seconds when the checks are slow', async () => {
    invoke.mockImplementation(async (cmd) => {
      if (cmd.startsWith('title_')) await new Promise((done) => setTimeout(done, 700));
      return true;
    });
    useLaunchStore.getState().startWatch(session);
    await vi.advanceTimersByTimeAsync(63_000);
    expect(invoke.mock.calls.filter(([cmd]) => cmd === 'heartbeat_play_session')).toHaveLength(2);
  });

  const pin = [{ id: 'game', pinned_runtime: '/sdks/7.8.3' }];
  it.each([
    ['closed after 10 seconds', { secs: 10 }, []],
    ['open for 35 seconds', { secs: 35 }, pin],
    ['still loading after 35 seconds', { secs: 35, loading: 20 }, []],
    ['open for 35 seconds after it loaded', { secs: 60, loading: 20 }, pin],
    ['given another runtime by the reader meanwhile', { secs: 35, chosen: '/sdks/7.4.2' }, []],
  ] as const)(
    'pins an SDK that was tried only once the game has stayed open: %s', async (_, { secs, loading = 0, chosen = null }: { secs: number; loading?: number; chosen?: string | null }, pinned) => {
      const started = Date.now();
      const loaded = () => Date.now() - started >= loading * 1000;
      let open = true;
      const answers: Record<string, () => unknown> = {
        launch_game: () => ({ confirmed: true, soft_confirm: loading > 0, pid: 42, message: 'ok' }),
        get_game: () => ({ id: 'game', pinned_runtime: chosen }),
        title_is_running: () => open,
        title_appears_ready: () => open && loaded(),
      };
      invoke.mockImplementation(async (cmd) => answers[cmd]?.());
      useLaunchStore.setState({ running: {}, phase: 'idle' });
      const game = { id: 'game', title: 'Title', path: '/game', engine: 'renpy', pinned_runtime: null } as unknown as Game;
      await useLaunchStore.getState().openTitle(game, { runtime: '/sdks/7.8.3' });
      await vi.advanceTimersByTimeAsync(secs * 1000);
      open = false;
      await vi.advanceTimersByTimeAsync(40_000);
      const updates = invoke.mock.calls.filter(([cmd]) => cmd === 'update_game').map(([, args]) => args?.game);
      expect(updates).toEqual(pinned);
      expect(fetchGames).toHaveBeenCalledTimes(1 + pinned.length);
    });

  it('pins the SDK later if it could not be saved at first', async () => {
    let failures = 1;
    const answers: Record<string, () => unknown> = {
      launch_game: () => ({ confirmed: true, soft_confirm: false, pid: 42, message: 'ok' }),
      get_game: () => ({ id: 'game', pinned_runtime: null }),
      update_game: () => { if (failures-- > 0) throw 'The library is busy.'; },
      title_is_running: () => true,
      title_appears_ready: () => true,
    };
    invoke.mockImplementation(async (cmd) => answers[cmd]?.());
    useLaunchStore.setState({ running: {}, phase: 'idle' });
    const game = { id: 'game', title: 'Title', path: '/game', engine: 'renpy', pinned_runtime: null } as unknown as Game;
    await useLaunchStore.getState().openTitle(game, { runtime: '/sdks/7.8.3' });
    const updates = () => invoke.mock.calls.filter(([cmd]) => cmd === 'update_game').length;
    await vi.advanceTimersByTimeAsync(35_000);
    expect(updates()).toBe(1);
    await vi.advanceTimersByTimeAsync(35_000);
    expect(updates()).toBe(2);
    await vi.advanceTimersByTimeAsync(70_000);
    expect(updates()).toBe(2);
  });

  it('keeps trying the same SDK after a question about saves', async () => {
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'launch_game' && args?.loadSlot) throw 'SAVE_NOT_TRUSTED';
      return cmd === 'launch_game' ? { confirmed: false, message: 'stopped here' } : undefined;
    });
    useLaunchStore.setState({ running: {}, phase: 'idle' });
    const game = { id: 'game', title: 'Title', path: '/game', engine: 'renpy' } as unknown as Game;
    await useLaunchStore.getState().openTitle(game, { slot: '1-1', runtime: '/sdks/7.8.3' });
    expect(useLaunchStore.getState().phase).toBe('saves');
    await useLaunchStore.getState().reopen({ slot: null });
    const launches = invoke.mock.calls.filter(([cmd]) => cmd === 'launch_game').map(([, args]) => args);
    expect(launches).toEqual(['1-1', null].map((loadSlot) => ({ id: 'game', loadSlot, approval: null, runtime: '/sdks/7.8.3' })));
    useLaunchStore.getState().dismiss();
  });
});

describe('minimize while reading', () => {
  const open = async () => {
    invoke.mockReset().mockResolvedValue({ confirmed: true, soft_confirm: false, pid: 42, message: 'ok' });
    useLaunchStore.setState({ running: {}, phase: 'idle' });
    await useLaunchStore.getState().openTitle({ id: 'game', title: 'Title', path: '/game' } as Game);
    useLaunchStore.getState().markExited('game', false);
  };

  beforeEach(() => {
    vi.mocked(showToast).mockReset();
    minimize.mockReset().mockResolvedValue(undefined);
    useUiPrefsStore.setState({ minimizeOnLaunch: true });
  });

  afterEach(() => useUiPrefsStore.setState({ minimizeOnLaunch: false }));

  it('minimizes the window once the title is open', async () => {
    await open();
    expect(minimize).toHaveBeenCalledOnce();
    expect(showToast).not.toHaveBeenCalled();
  });

  it('says so when the window can’t be minimized, and still counts the title as open', async () => {
    minimize.mockRejectedValue('window.minimize not allowed');
    await open();
    expect(showToast).toHaveBeenCalledWith('The title is open, but VNCove couldn’t minimize its own window.');
    expect(useLaunchStore.getState().phase).toBe('idle');
  });
});

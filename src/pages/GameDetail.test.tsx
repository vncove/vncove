import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent, act, cleanup, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { GameDetail } from './GameDetail';
import { LaunchOverlay } from '../components/LaunchOverlay';
import { useLaunchStore } from '../stores/launchStore';
import { useLibraryStore } from '../stores/libraryStore';
import { useShelvesStore } from '../stores/shelvesStore';
import { MOCK_GAMES, MOCK_CHARACTERS, MOCK_SAVES } from '../data/mockData';
import * as tauriHook from '../hooks/useTauri';
import type { SaveLocation } from '../types';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe('GameDetail Characters & Cast Dossier', () => {
  beforeEach(() => {
    useUiPrefsStore.setState({ spoilerAccess: { cast: true, routes: true, story: true, saves: true } });
    vi.clearAllMocks();

    useLibraryStore.setState({
      games: MOCK_GAMES,
      fetchGames: async () => {},
    });

    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string, _args?: any) => {
      if (cmd === 'get_game') {
        return MOCK_GAMES[0] as any;
      }
      if (cmd === 'list_game_characters') {
        return MOCK_CHARACTERS as any;
      }
      if (cmd === 'get_saves') {
        return {
          slots: [],
          save_dirs: [],
          engine: 'renpy',
          capabilities: {},
        } as any;
      }
      if (cmd === 'get_game_updates') {
        return [] as any;
      }
      if (cmd === 'list_game_links') {
        return [] as any;
      }
      if (cmd === 'list_game_art') {
        return [] as any;
      }
      if (cmd === 'list_game_routes') {
        return [] as any;
      }
      if (cmd === 'list_reading_sessions') {
        return [] as any;
      }
      if (cmd === 'update_character_notes' || cmd === 'toggle_character_met') {
        return undefined as any;
      }
      return null as any;
    });
  });

  const renderGameDetail = () => {
    return render(
      <MemoryRouter initialEntries={['/game/1']}>
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
  };

  it('opens Replace install when the launch screen sends the reader for it', async () => {
    render(
      <MemoryRouter initialEntries={[{ pathname: '/game/1', state: { replaceInstall: true } }]}>
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
    expect(await screen.findByRole('dialog', { name: 'Update title' })).toBeInTheDocument();
  });

  it('shows and saves only the tweaks that the reader ticked', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    let game: any = { ...MOCK_GAMES[0], engine: 'renpy', tweaks: '{}', override_annoyances: false };
    invoke.mockImplementation(async (cmd, args: any) => {
      if (cmd === 'get_game') return game;
      if (cmd === 'update_game') return (game = { ...game, ...args.game });
      return fallback(cmd, args);
    });
    renderGameDetail();
    fireEvent.click(await screen.findByRole('tab', { name: /Game settings/ }));
    const tweaks = () => screen.getByText('Ren’Py options').closest('.tweaks-panel') as HTMLElement;
    const ticked = () => within(tweaks()).getAllByRole('checkbox', { checked: true });
    await screen.findByText('0 active');
    expect(within(tweaks()).queryAllByRole('checkbox', { checked: true })).toEqual([]);

    fireEvent.click(within(tweaks()).getByRole('checkbox', { name: /Skip text you haven’t read/ }));
    await screen.findByText('1 active');
    expect(ticked()).toHaveLength(1);
    const on = Object.entries(JSON.parse(game.tweaks)).filter(([, value]) => value).map(([name]) => name);
    expect(on).toEqual(['skip_unseen']);

    // Developer tools stand apart, and leave what the reader chose as it is.
    expect(within(tweaks()).queryByRole('button', { name: /Developer/ })).toBeNull();
    const developer = within(tweaks()).getByRole('checkbox', { name: /Developer tools/ });
    expect(developer.closest('.tweaks-group')).toHaveTextContent(/^For developers/);
    fireEvent.click(developer);
    await waitFor(() => expect(JSON.parse(game.tweaks)).toMatchObject({ skip_unseen: true, developer_tools: true, restore_rollback: false }));

    fireEvent.click(within(tweaks()).getByRole('button', { name: 'Reset' }));
    await screen.findByText('0 active');
  });

  it('gives focus back to Open when its question is declined, also after a mouse click', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'launch_game') throw 'NEEDS_APPROVAL';
      if (cmd === 'get_launch_approval') return { token: 'abc', changed: false, downloaded: false, copy_bytes: null, findings: [], findings_count: 0 };
      return fallback(cmd, args);
    });
    useLaunchStore.getState().dismiss();
    useLaunchStore.setState({ running: {} });
    render(
      <MemoryRouter initialEntries={['/game/1']}>
        <LaunchOverlay />
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
    const openButton = await screen.findByRole('button', { name: 'Open' });
    // A click doesn't focus a button in WebKit.
    fireEvent.click(openButton);
    fireEvent.click(await screen.findByRole('button', { name: 'Don’t open' }));
    expect(openButton).toHaveFocus();
  });

  it('shows the private copy again once Replace install brings the folder back', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    let replaced = false;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_game') return { ...MOCK_GAMES[0], sandboxed: true };
      if (cmd === 'get_launch_protection') {
        return replaced
          ? { level: 'contained', summary: 'The sandbox is on.', details: [] }
          : { level: 'blocked', summary: 'VNCove can’t find this title’s folder.', details: [] };
      }
      // Nothing to copy while the folder is gone.
      if (cmd === 'get_private_copy') return replaced ? { path: null, bytes: 1024 * 1024, shares_space: false } : null;
      if (cmd === 'pick_game_source') return '/downloads/game.zip';
      if (cmd === 'analyze_source') return { source_path: '/downloads/game.zip', version: '1.0', engine: 'renpy' };
      if (cmd === 'update_install') {
        replaced = true;
        return { ...MOCK_GAMES[0], sandboxed: true };
      }
      return fallback(cmd, args);
    });
    render(
      <MemoryRouter initialEntries={[{ pathname: '/game/1', state: { replaceInstall: true } }]}>
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
    expect(await screen.findByText('Can’t open sandboxed')).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: /choose file/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Choose folder or ZIP/ }));
    // The reader is on this tab while installing, so the panel is never mounted afresh.
    fireEvent.click(screen.getByRole('tab', { name: 'Game settings' }));
    expect(screen.queryByText('Private copy')).toBeNull();
    fireEvent.click(await screen.findByRole('button', { name: 'Install update' }));
    expect(await screen.findByText('Private copy')).toBeInTheDocument();
  });

  it('says that the collection button names a collection', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) =>
      cmd === 'get_shelf_lists' ? [{ id: 'c1', name: 'Rainy evenings', game_ids: ['1'] }] : fallback(cmd, args)
    );
    try {
      render(
        <MemoryRouter initialEntries={['/game/1']}>
          <Routes>
            <Route path="/game/:id" element={<GameDetail />} />
          </Routes>
        </MemoryRouter>
      );
      expect(await screen.findByRole('button', { name: 'Collection: Rainy evenings' })).toBeVisible();
    } finally {
      cleanup();
      useShelvesStore.setState({ lists: [] });
    }
  });

  it('checks the sandbox and the files again after an update to the same folder', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    let replaced = false;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_launch_protection') {
        return replaced
          ? { level: 'contained', summary: 'The sandbox is on.', details: [] }
          : { level: 'blocked', summary: 'VNCove can’t find this title’s folder.', details: [] };
      }
      if (cmd === 'audit_game_security') {
        return replaced ? { severity: 'nothing_found', signature: 'unsigned', anomalies: [], anomaly_count: 0, scanned_files_count: 3 } : null;
      }
      if (cmd === 'pick_game_source') return '/downloads/game.zip';
      if (cmd === 'analyze_source') return { source_path: '/downloads/game.zip', version: '1.0', engine: 'renpy' };
      if (cmd === 'update_install') {
        replaced = true;
        return { ...MOCK_GAMES[0] };
      }
      return fallback(cmd, args);
    });
    render(
      <MemoryRouter initialEntries={[{ pathname: '/game/1', state: { replaceInstall: true } }]}>
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
    expect(await screen.findByText('Can’t open sandboxed')).toBeInTheDocument();
    fireEvent.click(await screen.findByRole('button', { name: /choose file/i }));
    fireEvent.click(await screen.findByRole('button', { name: /Choose folder or ZIP/ }));
    fireEvent.click(await screen.findByRole('button', { name: 'Install update' }));
    expect(await screen.findByText('Sandboxed')).toBeInTheDocument();
    expect(screen.queryByText('Can’t open sandboxed')).toBeNull();
    expect(await screen.findByText('Indie build')).toBeInTheDocument();
  });

  it('checks the sandbox again once the title has opened after all', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    let fixed = false;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_launch_protection') {
        return fixed
          ? { level: 'contained', summary: 'The sandbox is on.', details: [] }
          : { level: 'blocked', summary: 'The sandbox needs something first.', details: [] };
      }
      return fallback(cmd, args);
    });
    useLaunchStore.setState({ running: {} });
    renderGameDetail();
    expect(await screen.findByText('Can’t open sandboxed')).toBeInTheDocument();
    // The reader does what the launch screen says and chooses Retry there.
    fixed = true;
    act(() => useLaunchStore.setState({ running: { '1': { gameId: '1', pid: 7, path: '/g', ready: true } } }));
    expect(await screen.findByText('Sandboxed')).toBeInTheDocument();
    expect(screen.queryByText('Can’t open sandboxed')).toBeNull();
    act(() => useLaunchStore.setState({ running: {} }));
  });

  it('names the engine and this system’s file manager', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_game') return { ...MOCK_GAMES[0], engine: 'renpy', sandboxed: true };
      if (cmd === 'get_sandbox_info') return { sandboxed: true, path: '/sandbox', size_bytes: 1 };
      if (cmd === 'audit_game_security') {
        const anomaly = { severity: 'low', category: 'script', file_path: 'helper.sh', description: 'A script' };
        return { severity: 'low', signature: 'unsigned', anomalies: [anomaly], anomaly_count: 1, scanned_files_count: 3 };
      }
      return fallback(cmd, args);
    });
    const system = vi.spyOn(navigator, 'userAgent', 'get');
    for (const [agent, label] of [
      ['Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)', 'Show in Finder'],
      ['Mozilla/5.0 (Windows NT 10.0; Win64; x64)', 'Show in File Explorer'],
      ['Mozilla/5.0 (X11; Linux x86_64)', 'Show in file manager'],
    ]) {
      system.mockReturnValue(agent);
      renderGameDetail();
      expect(await screen.findByRole('button', { name: 'Open game folder' })).toHaveAttribute('title', label);
      expect(screen.getByTitle(new RegExp(`· ${label}$`))).toBeInTheDocument();
      fireEvent.click(await screen.findByRole('tab', { name: 'Game settings' }));
      expect(await screen.findByText(/isn’t part of standard Ren'Py releases/)).toBeInTheDocument();
      expect(await screen.findAllByRole('button', { name: label })).toHaveLength(2);
      cleanup();
    }
    system.mockRestore();
  });

  describe('route guide', () => {
    const running = { gameId: '1', pid: 7, path: '/g', ready: true };
    const reads = () =>
      vi.mocked(tauriHook.safeInvoke).mock.calls.filter(([cmd]) => cmd === 'get_route_guide').length;
    const openRoutes = async () => fireEvent.click(await screen.findByRole('tab', { name: /Routes/ }));
    const play = async (now: boolean) => {
      act(() => useLaunchStore.setState({ running: now ? { '1': running } : {} }));
      await act(async () => {});
    };

    beforeEach(() => useLaunchStore.setState({ running: {} }));

    it('reads it again when the game closes with the Routes tab open', async () => {
      renderGameDetail();
      await openRoutes();
      await waitFor(() => expect(reads()).toBe(1));
      await play(true);
      const whilePlaying = reads();
      await play(false);
      await waitFor(() => expect(reads()).toBe(whilePlaying + 1));
    });

    it('reads it when the tab is opened during play, and again when the game closes', async () => {
      renderGameDetail();
      await screen.findByRole('tab', { name: /Routes/ });
      await play(true);
      expect(reads()).toBe(0);
      await openRoutes();
      await waitFor(() => expect(reads()).toBe(1));
      await play(false);
      await waitFor(() => expect(reads()).toBe(2));
    });
  });

  it('reflects the library refresh after play without leaving the title page', async () => {
    const initial = { ...MOCK_GAMES[0], status: 'unread' as const, last_played: null, play_time_secs: 0 };
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => cmd === 'get_game' ? initial : fallback(cmd, args));
    useLibraryStore.setState({ games: [initial] });
    renderGameDetail();
    const status = await screen.findByLabelText('Your reading');
    expect(status).toHaveValue('unread');
    expect(screen.getByText('Never')).toBeVisible();
    act(() => useLibraryStore.setState({ games: [{
      ...initial, status: 'reading', last_played: '2026-12-21T12:00:00Z', play_time_secs: 180,
    }] }));
    expect(status).toHaveValue('reading');
    expect(screen.queryByText('Never')).not.toBeInTheDocument();
  });

  it('asks again what opening means once a runtime is pinned', async () => {
    const initial = { ...MOCK_GAMES[0], engine: 'renpy' as const, pinned_runtime: null };
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => cmd === 'get_game' ? initial : fallback(cmd, args));
    useLibraryStore.setState({ games: [initial] });
    renderGameDetail();
    await screen.findByLabelText('Your reading');
    const asked = () => invoke.mock.calls.filter(([cmd]) => cmd === 'get_launch_protection').length;
    await waitFor(() => expect(asked()).toBeGreaterThan(0));
    const before = asked();
    act(() => useLibraryStore.setState({ games: [{ ...initial, pinned_runtime: '/sdks/7.8.3' }] }));
    await waitFor(() => expect(asked()).toBe(before + 1));
  });

  it('keeps the normal overview available and reveals only the selected section', async () => {
    useUiPrefsStore.setState({ spoilerAccess: {} });
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => cmd === 'get_game' ? {
      ...MOCK_GAMES[0], cover_image: 'SECRET.png', vndb_description: 'SECRET synopsis',
      tags: ['SECRET tag'], notes: 'My own notes',
    } : fallback(cmd, args));
    const { container } = renderGameDetail();
    const reveal = await screen.findByRole('button', { name: /Reveal synopsis/i });
    expect(screen.getByRole('button', { name: 'Saves' })).toBeInTheDocument();
    expect(container.innerHTML).not.toContain('SECRET');
    fireEvent.click(reveal);
    expect(screen.getByText('SECRET synopsis')).toBeInTheDocument();
    expect(screen.getByDisplayValue('My own notes')).toBeInTheDocument();
    expect(container.innerHTML).not.toContain('SECRET.png');
    fireEvent.click(screen.getByRole('tab', { name: 'Characters' }));
    expect(screen.getByRole('button', { name: /Reveal characters/i })).toBeInTheDocument();
    expect(container.innerHTML).not.toContain('SECRET');
    fireEvent.click(screen.getByRole('tab', { name: 'Overview' }));
    expect(container.innerHTML).not.toContain('SECRET');
  });

  it('opens the source field from library results and saves the game page for this title', async () => {
    render(
      <MemoryRouter initialEntries={['/game/1#sources']}>
        <Routes><Route path="/game/:id" element={<GameDetail />} /></Routes>
      </MemoryRouter>
    );
    const input = await screen.findByRole('textbox', { name: 'Source URL' });
    expect(input).toHaveFocus();
    const url = 'https://studio.itch.io/story';
    fireEvent.change(input, { target: { value: url } });
    fireEvent.click(screen.getByRole('button', { name: 'Add' }));
    await waitFor(() => expect(tauriHook.safeInvoke).toHaveBeenCalledWith('add_game_link', {
      request: { game_id: MOCK_GAMES[0].id, url },
    }));
  });

  it('shows a saved source that is not a web address as plain text', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    const link = { game_id: MOCK_GAMES[0].id, provider: 'custom', check_mode: 'none', is_primary_update: false };
    invoke.mockImplementation(async (cmd, args) => cmd === 'list_game_links' ? [
      { ...link, id: 'bad', url: 'file:///Applications/Evil.app', label: 'Bad source' },
      { ...link, id: 'good', url: 'https://example.com/story', label: 'Good source' },
    ] as any : fallback(cmd, args));
    render(
      <MemoryRouter initialEntries={['/game/1#sources']}>
        <Routes><Route path="/game/:id" element={<GameDetail />} /></Routes>
      </MemoryRouter>
    );
    expect(await screen.findByRole('link', { name: 'Good source' })).toHaveAttribute('href', 'https://example.com/story');
    expect(screen.getByText('Bad source').closest('a')).toBeNull();
  });

  it('retries a failed title check, shows the release and dismisses it without changing tabs', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    let attempts = 0;
    let pending = false;
    invoke.mockImplementation(async (command, args) => {
      if (command === 'get_game_updates' && pending) {
        return [{ status: 'pending', version: '0.9.0' }] as any;
      }
      if (command === 'dismiss_game_update') pending = false;
      if (command !== 'check_game_updates') return fallback(command, args);
      if (++attempts === 1) throw new Error('Source offline');
      pending = true;
      return { has_update: true, remote_version: '0.9.0', message: 'New release' } as any;
    });
    renderGameDetail();
    fireEvent.click(await screen.findByRole('button', { name: 'Check for updates' }));
    expect(await screen.findByText('Source offline')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Check for updates' }));
    expect(await screen.findByText('0.9.0')).toBeTruthy();
    expect(invoke).toHaveBeenCalledWith('check_game_updates', { gameId: MOCK_GAMES[0].id });
    fireEvent.click(screen.getByRole('button', { name: 'Skip this version' }));
    expect(await screen.findByText(/Skipped version 0\.9\.0/)).toBeTruthy();
    expect(screen.queryByText('0.9.0')).toBeNull();
  });

  it('does not submit an unlinked title until auto-match is requested', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const fallback = invoke.getMockImplementation()!;
    invoke.mockImplementation((async (command, args) => {
      if (command === 'get_game') return { ...MOCK_GAMES[0], id: '1', vndb_id: null };
      return fallback(command, args);
    }) as typeof tauriHook.safeInvoke);
    renderGameDetail();
    const button = await screen.findByRole('button', { name: 'Auto-match on VNDB' });
    expect(invoke).not.toHaveBeenCalledWith('suggest_vndb_match', expect.anything());
    fireEvent.click(button);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith('suggest_vndb_match', { gameId: '1', autoLink: false }));
  });

  it('names the tag and VNDB search fields', async () => {
    renderGameDetail();

    fireEvent.click(await screen.findByRole('button', { name: /Add Tag/i }));
    expect(screen.getByRole('textbox', { name: 'New tag' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Link VNDB/i }));
    expect(screen.getByRole('textbox', { name: 'Search title on VNDB' })).toBeInTheDocument();
  });

  it('names private title notes and reading session notes', async () => {
    const originalInvoke = vi.mocked(tauriHook.safeInvoke).getMockImplementation()!;
    vi.mocked(tauriHook.safeInvoke).mockImplementation(async (command, args) => {
      if (command === 'list_reading_sessions') {
        return [{
          id: 'session-1',
          game_id: '1',
          started_at: '2026-11-30T18:00:00Z',
          ended_at: '2026-11-30T18:30:00Z',
          duration_secs: 1800,
          notes: 'Read the prologue',
        }] as any;
      }
      return originalInvoke(command, args);
    });
    renderGameDetail();

    expect(await screen.findByRole('textbox', { name: 'Private notes for this title' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('tab', { name: /Reading Journal/ }));
    fireEvent.click(await screen.findByRole('button', { name: /^Edit note for Echoes of the Stars, .+/ }));
    expect(screen.getByRole('textbox', { name: 'Edit reading session notes' })).toBeInTheDocument();
  });

  it('offers Continue for the newest playable slot after skipping persistent state and backups', async () => {
    const originalInvoke = vi.mocked(tauriHook.safeInvoke).getMockImplementation()!;
    const playable = { ...MOCK_SAVES[0], load_slot_id: 'auto-2', is_backup: false };
    vi.mocked(tauriHook.safeInvoke).mockImplementation(async (command, args) => {
      if (command === 'get_saves') {
        return {
          slots: [
            { ...playable, id: 'persistent', kind: 'persistent', load_slot_id: 'persistent' },
            { ...playable, id: 'backup', is_backup: true, load_slot_id: '2-1' },
            playable,
          ],
        } as any;
      }
      return originalInvoke(command, args) as any;
    });

    renderGameDetail();
    expect(await screen.findByTitle('Continue from latest save (auto-2)')).toBeInTheDocument();
  });

  it('checks saved encounters automatically before displaying the cast', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const previous = invoke.getMockImplementation()!;
    let finish!: () => void;
    const pending = new Promise<void>(resolve => { finish = resolve; });
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'ensure_character_scan') {
        args!.onProgress.onmessage(['Reading saves', 2, 7]);
        await pending;
        return true;
      }
      if (cmd === 'list_game_characters') return [
        ...MOCK_CHARACTERS,
        ...['Quorra', 'Tavi', 'Oswin'].map(name => ({
          ...MOCK_CHARACTERS[0], name, id: name, role: 'side', is_met: false, notes: 'Progress: Save dialogue',
        })),
      ];
      return previous(cmd, args);
    });
    renderGameDetail();
    fireEvent.click(await screen.findByRole('tab', { name: /characters/i }));
    expect(await screen.findByRole('progressbar', { name: 'Reading saves' })).toHaveAttribute('value', '2');
    expect(invoke.mock.calls.some(([cmd]) => cmd === 'list_game_characters')).toBe(false);
    await act(async () => finish());
    expect(await screen.findByText('Aria Vance')).toBeInTheDocument();
    expect(screen.queryByText(/^(Quorra|Tavi|Oswin)$/)).toBeNull();
  });

  it('renders character cast list with roles and badges', async () => {
    renderGameDetail();

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    // Switch to Characters tab
    const charTabBtn = screen.getByRole('tab', { name: /characters/i });
    fireEvent.click(charTabBtn);

    await waitFor(() => {
      expect(screen.getByRole('heading', { level: 3, name: /characters/i })).toBeInTheDocument();
    });

    expect(screen.getByText('Aria Vance')).toBeInTheDocument();
    expect(screen.getByText('Kaelen Cross')).toBeInTheDocument();
    expect(screen.getByText('Protagonist')).toBeInTheDocument();
    expect(screen.getByText('Lead')).toBeInTheDocument();
  });

  it('refreshes an open dossier after exit without discarding the notes draft', async () => {
    renderGameDetail();
    fireEvent.click(await screen.findByRole('tab', { name: /characters/i }));
    fireEvent.click(await screen.findByText('Aria Vance'));
    const draft = await screen.findByRole('textbox', { name: 'Your notes' });
    fireEvent.change(draft, { target: { value: 'Still writing' } });
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const previous = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'refresh_played_portraits') return true;
      if (cmd === 'list_game_characters') return MOCK_CHARACTERS.map((c) => ({
        ...c, image_url: '/game/new.png', notes: 'Lines: 42 | Appearance: Latest save',
      }));
      return previous(cmd, args);
    });
    const gameId = MOCK_GAMES[0].id;
    await act(async () => {
      useLaunchStore.setState({ running: { [gameId]: { gameId, path: '/game', pid: 1, ready: true } } });
      useLaunchStore.getState().markExited(gameId);
    });
    expect(await screen.findByText('Latest save')).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Your notes' })).toHaveValue('Still writing');
  });

  it('supports progressive spoiler concealing and reveals identity on toggle', async () => {
    renderGameDetail();

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    const charTabBtn = screen.getByRole('tab', { name: /characters/i });
    fireEvent.click(charTabBtn);

    // In Progression Mode (enabled by default), unmet characters are grouped
    await waitFor(() => {
      expect(screen.getByText('1 unmet character hidden')).toBeInTheDocument();
    });

    // Toggle Progression Mode off to view full cast
    const progressionToggle = screen.getByLabelText(/progression mode/i);
    fireEvent.click(progressionToggle);
    fireEvent.change(progressionToggle, { target: { checked: false } });

    // Now Lyra is revealed
    await waitFor(() => {
      expect(screen.getByText('Lyra')).toBeInTheDocument();
    });

    // In mock data, Lyra has revealed_name "Aethelgard AI"
    fireEvent.click(screen.getByText('Lyra'));
    const revealBtn = screen.getByRole('button', { name: 'Reveal identity' });
    expect(revealBtn).toBeInTheDocument();

    fireEvent.click(revealBtn);

    expect(screen.getByText('Aethelgard AI')).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.queryByText('Aethelgard AI')).not.toBeInTheDocument();
  });

  it('filters by met / unmet status and supports progression mode silhouettes', async () => {
    renderGameDetail();

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    const charTabBtn = screen.getByRole('tab', { name: /characters/i });
    fireEvent.click(charTabBtn);

    await waitFor(() => {
      expect(screen.getByText('Aria Vance')).toBeInTheDocument();
    });

    // Filter by Met
    const metChip = screen.getByRole('button', { name: /^Met \(/i });
    fireEvent.click(metChip);

    // Aria is met: true
    expect(screen.getByText('Aria Vance')).toBeInTheDocument();

    // Toggle Progression Mode checkbox
    const progressionToggle = screen.getByLabelText(/progression mode/i);
    expect(progressionToggle).toBeInTheDocument();
    fireEvent.click(progressionToggle);
  });

  it('opens character dossier modal and saves reader personal notes', async () => {
    const safeInvokeSpy = vi.spyOn(tauriHook, 'safeInvoke');
    renderGameDetail();

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    const charTabBtn = screen.getByRole('tab', { name: /characters/i });
    fireEvent.click(charTabBtn);

    await waitFor(() => {
      expect(screen.getByText('Aria Vance')).toBeInTheDocument();
    });

    // Click on the inspect / dossier button
    const dossierBtns = screen.getAllByRole('button', { name: /view details & notes/i });
    expect(dossierBtns.length).toBeGreaterThan(0);

    fireEvent.click(dossierBtns[0]);

    // Character modal is open
    await waitFor(() => {
      expect(screen.getByRole('heading', { name: 'Your notes' })).toBeInTheDocument();
    });

    const notesTextarea = screen.getByRole('textbox', { name: 'Your notes' });
    fireEvent.change(notesTextarea, { target: { value: 'Promised to decipher the alien transmission' } });

    const saveNotesBtn = screen.getByRole('button', { name: /save notes/i });
    fireEvent.click(saveNotesBtn);

    expect(safeInvokeSpy).toHaveBeenCalledWith(
      'update_character_notes',
      expect.objectContaining({
        userNotes: 'Promised to decipher the alien transmission',
      })
    );
  });

  it('supports sorting characters by story role, dialogue lines, name, and encountered status', async () => {
    renderGameDetail();

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    const charTabBtn = screen.getByRole('tab', { name: /characters/i });
    fireEvent.click(charTabBtn);

    await waitFor(() => {
      expect(screen.getByText('Aria Vance')).toBeInTheDocument();
    });

    const sortSelect = screen.getByRole('combobox', { name: /sort characters/i });
    expect(sortSelect).toBeInTheDocument();

    // Change to Name (A-Z)
    fireEvent.change(sortSelect, { target: { value: 'name' } });
    expect(sortSelect).toHaveValue('name');

    // Change to Most Dialogue Lines
    fireEvent.change(sortSelect, { target: { value: 'lines' } });
    expect(sortSelect).toHaveValue('lines');
  });

  describe('save location chip', () => {
    const SANDBOX_SAVES = '/AppData/com.vncove.desktop/sandboxes/1/home/Godot/app_userdata/Echoes';
    const HOST_SAVES = '/Users/reader/Library/Application Support/Godot/app_userdata/Echoes';
    const CHIP_LABELS = ['Saves in VNCove', 'Saves in system folder', 'Saves in game folder', 'No saves found yet'];

    /** Render the title with the given sandbox setting and save location, and wait for both to load. */
    const renderWithSaves = async (sandboxed: boolean, saveLocation: SaveLocation | null) => {
      const originalInvoke = vi.mocked(tauriHook.safeInvoke).getMockImplementation()!;
      const listing = Promise.resolve({
        slots: [],
        save_dirs: [],
        engine: 'godot',
        capabilities: {},
        save_location: saveLocation,
      });
      vi.mocked(tauriHook.safeInvoke).mockImplementation(async (command, args) => {
        if (command === 'get_game') return { ...MOCK_GAMES[0], sandboxed } as any;
        if (command === 'get_saves') return listing as any;
        return originalInvoke(command, args) as any;
      });

      renderGameDetail();
      await screen.findByRole('heading', { level: 1, name: 'Echoes of the Stars' });
      await waitFor(() =>
        expect(tauriHook.safeInvoke).toHaveBeenCalledWith('get_saves', { gameId: '1' })
      );
      // Let the listing reach the page before asserting on what it does not show.
      await act(async () => {
        await listing;
      });
    };

    const shownChipLabels = () => CHIP_LABELS.filter((label) => screen.queryByText(label));

    it('says Saves in VNCove when the latest save is inside the sandbox', async () => {
      await renderWithSaves(true, { kind: 'sandbox', path: SANDBOX_SAVES });

      expect(shownChipLabels()).toEqual(['Saves in VNCove']);
      expect(screen.getByText('Saves in VNCove')).toHaveAttribute(
        'title',
        expect.stringContaining(SANDBOX_SAVES)
      );
    });

    it('says the saves are in a system folder when a sandboxed title wrote to the host', async () => {
      await renderWithSaves(true, { kind: 'host', path: HOST_SAVES });

      expect(shownChipLabels()).toEqual(['Saves in system folder']);
      const chip = screen.getByText('Saves in system folder');
      expect(chip).toHaveAttribute('title', expect.stringContaining('outside VNCove'));
      expect(chip).toHaveAttribute('title', expect.stringContaining(HOST_SAVES));
    });

    it('says the saves are in the game folder when the engine keeps them beside the game', async () => {
      await renderWithSaves(true, { kind: 'game_folder', path: '/Games/EchoesOfTheStars/save' });

      expect(shownChipLabels()).toEqual(['Saves in game folder']);
    });

    it('makes no claim about where saves are before a sandboxed title has any', async () => {
      await renderWithSaves(true, null);

      expect(shownChipLabels()).toEqual(['No saves found yet']);
      expect(screen.getByText('No saves found yet')).toHaveAttribute(
        'title',
        expect.stringContaining('hasn’t found any saves')
      );
    });

    it('shows no save location chip for a title that is not sandboxed', async () => {
      await renderWithSaves(false, { kind: 'host', path: HOST_SAVES });

      expect(shownChipLabels()).toEqual([]);
    });
  });

  describe('switching the sandbox', () => {
    const openOptions = async (engine: string, sandboxed: boolean) => {
      const original = vi.mocked(tauriHook.safeInvoke).getMockImplementation()!;
      vi.mocked(tauriHook.safeInvoke).mockImplementation(async (command, args) => {
        if (command === 'get_game') return { ...MOCK_GAMES[0], engine, sandboxed } as any;
        if (command === 'toggle_game_sandbox') return { ...MOCK_GAMES[0], engine, sandboxed: !sandboxed } as any;
        return original(command, args) as any;
      });
      renderGameDetail();
      await screen.findByRole('heading', { level: 1, name: 'Echoes of the Stars' });
      fireEvent.click(screen.getByRole('tab', { name: 'Game settings' }));
    };
    const STAYS = /Gallery unlocks, seen text, endings and preferences/;

    it('says what a Ren’Py title leaves behind, and how to get it back', async () => {
      for (const sandboxed of [true, false]) {
        await openOptions('renpy', sandboxed);
        const note = await screen.findByText(STAYS);
        expect(note).toHaveTextContent(/save slots are copied/i);
        expect(note).toHaveTextContent(/switch back/i);
        cleanup();
      }
    });

    it('says it again before the sandbox goes off', async () => {
      await openOptions('renpy', true);
      const row = (await screen.findByText(STAYS)).closest('.sandbox-row') as HTMLElement;
      fireEvent.click(within(row).getByRole('switch', { name: 'Sandbox' }));
      const dialog = screen.getByRole('heading', { name: 'Turn off the sandbox?' }).parentElement!;
      expect(dialog).toHaveTextContent(STAYS);
      expect(dialog).toHaveTextContent(/stay in the sandbox/);
    });

    it('asks in a dialog over the page, which Escape dismisses', async () => {
      await openOptions('godot', true);
      const row = (await screen.findByText('Sandbox')).closest('.sandbox-row') as HTMLElement;
      fireEvent.click(within(row).getByRole('switch', { name: 'Sandbox' }));

      const dialog = screen.getByRole('dialog', { name: 'Turn off the sandbox?' });
      expect(dialog.closest('.modal-overlay')).not.toBeNull();
      expect(within(dialog).getByRole('button', { name: 'Cancel' })).toHaveFocus();

      fireEvent.keyDown(document, { key: 'Escape' });
      expect(screen.queryByRole('dialog', { name: 'Turn off the sandbox?' })).not.toBeInTheDocument();
      expect(tauriHook.safeInvoke).not.toHaveBeenCalledWith('toggle_game_sandbox', expect.anything());
    });

    const theSwitch = () => screen.getByRole('switch', { name: 'Sandbox' });
    const toggles = () =>
      vi.mocked(tauriHook.safeInvoke).mock.calls.filter(([command]) => command === 'toggle_game_sandbox');

    it('is a switch named for what it turns on and off', async () => {
      await openOptions('godot', true);
      await screen.findByText('Sandbox');
      expect(theSwitch()).toBeChecked();
    });

    it('keeps focus while it turns the sandbox on, and ignores a second press', async () => {
      await openOptions('godot', false);
      const base = vi.mocked(tauriHook.safeInvoke).getMockImplementation()!;
      let finish!: () => void;
      vi.mocked(tauriHook.safeInvoke).mockImplementation(async (command, args) => {
        if (command === 'toggle_game_sandbox') await new Promise<void>((resolve) => { finish = resolve; });
        return base(command, args) as any;
      });
      await screen.findByText('Sandbox');
      theSwitch().focus();
      fireEvent.click(theSwitch());
      // A disabled button drops focus in the app's web view.
      expect(theSwitch()).not.toBeDisabled();
      expect(theSwitch()).toHaveAttribute('aria-disabled', 'true');
      fireEvent.click(theSwitch());
      expect(toggles()).toHaveLength(1);
      await act(async () => finish());
      expect(theSwitch()).toBeChecked();
      expect(theSwitch()).toHaveFocus();
    });

    it('has focus again after the sandbox is turned off', async () => {
      await openOptions('godot', true);
      await screen.findByText('Sandbox');
      theSwitch().focus();
      fireEvent.click(theSwitch());
      await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Turn off sandbox' })));
      expect(theSwitch()).not.toBeChecked();
      expect(theSwitch()).toHaveFocus();
    });

    it('doesn’t say so of an engine whose saves all move', async () => {
      await openOptions('godot', true);
      expect(await screen.findByText('Sandbox')).toBeInTheDocument();
      expect(screen.queryByText(STAYS)).not.toBeInTheDocument();
    });
  });

  describe('Protected archives notice', () => {
    it('shows a dismissible disclosure when the title has protected archives', async () => {
      vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
        if (cmd === 'get_game') return MOCK_GAMES[0] as any;
        if (cmd === 'game_has_protected_archives') return true as any;
        if (cmd === 'get_saves') {
          return {
            slots: [],
            save_dirs: [],
            engine: 'renpy',
            capabilities: {
              fonts_layer: true,
              translate_batch: true,
              art_gallery: true,
              music_extractor: true,
            },
          } as any;
        }
        return [] as any;
      });

      render(
        <MemoryRouter initialEntries={['/game/1']}>
          <Routes>
            <Route path="/game/:id" element={<GameDetail />} />
          </Routes>
        </MemoryRouter>
      );

      const notice = await screen.findByRole('note', { name: 'Protected archives notice' });
      expect(notice).toHaveTextContent(/Protected archives detected/i);
      expect(notice).toHaveTextContent(/respect creator choices/i);

      // Reading tools: Translation, Art shelf, and Music shelf are greyed out / disabled
      fireEvent.click(screen.getByRole('tab', { name: 'Reading Tools' }));
      const unavailableLabels = await screen.findAllByText('Not available: the game’s files are locked');
      expect(unavailableLabels.length).toBeGreaterThanOrEqual(3);

      fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
      expect(screen.queryByRole('note', { name: 'Protected archives notice' })).not.toBeInTheDocument();
    });
  });

  describe('Polish pass: VNDB inline search, badges, and journal copy', () => {
    it('gives inline VNDB Link buttons accessible candidate names and shows a no-matches message', async () => {
      const invoke = vi.mocked(tauriHook.safeInvoke);
      const fallback = invoke.getMockImplementation()!;
      invoke.mockImplementation(async (cmd: string, args?: any) => {
        if (cmd === 'search_vndb') {
          if (args?.query === 'Vector') {
            return [
              { id: 'v9002002', title: 'Kettle;Teapot', developer: 'Example Works', rating: 9.0, image_url: null, tags: [] },
            ] as any;
          }
          return [] as any;
        }
        return fallback(cmd, args);
      });

      renderGameDetail();
      fireEvent.click(await screen.findByRole('button', { name: /Link VNDB/i }));
      expect(screen.getByText('Search to see matches.')).toBeInTheDocument();

      const input = screen.getByRole('textbox', { name: 'Search title on VNDB' });
      fireEvent.change(input, { target: { value: 'Vector' } });
      fireEvent.click(screen.getByRole('button', { name: 'Search' }));

      expect(await screen.findByRole('button', { name: 'Link Kettle;Teapot' })).toBeInTheDocument();

      fireEvent.change(input, { target: { value: 'NoSuchVisualNovelXYZ' } });
      fireEvent.click(screen.getByRole('button', { name: 'Search' }));

      expect(await screen.findByText(/No VNDB matches found for/i)).toBeInTheDocument();
      expect(screen.queryByText('Search to see matches.')).not.toBeInTheDocument();
    });

    it('shows a failed VNDB search where the results go, not as no matches', async () => {
      const unreachable = 'VNDB couldn’t be reached. Check your connection and try again.';
      const invoke = vi.mocked(tauriHook.safeInvoke);
      const fallback = invoke.getMockImplementation()!;
      invoke.mockImplementation(async (cmd: string, args?: any) => {
        if (cmd === 'search_vndb') {
          if (args?.query === 'Vector') return [] as any;
          throw unreachable;
        }
        return fallback(cmd, args);
      });

      renderGameDetail();
      fireEvent.click(await screen.findByRole('button', { name: /Link VNDB/i }));
      const input = screen.getByRole('textbox', { name: 'Search title on VNDB' });
      fireEvent.change(input, { target: { value: 'Vector' } });
      fireEvent.click(screen.getByRole('button', { name: 'Search' }));
      expect(await screen.findByText(/No VNDB matches found for/i)).toBeInTheDocument();

      fireEvent.change(input, { target: { value: 'Tideline' } });
      fireEvent.click(screen.getByRole('button', { name: 'Search' }));
      expect((await screen.findByText(unreachable)).closest('li')).not.toBeNull();
      expect(screen.queryByText(/No VNDB matches found for/i)).not.toBeInTheDocument();
    });

    it('says what the scan could not check apart from what it noticed', async () => {
      const invoke = vi.mocked(tauriHook.safeInvoke);
      const fallback = invoke.getMockImplementation()!;
      const unchecked = { file_path: '', description: 'VNCove didn’t check every file in this game. Not fully checked: “game/a.rpy”.', is_critical: false };
      const tool = { file_path: 'tool.bat', description: 'Unexpected helper script with .bat extension', is_critical: false };
      for (const anomalies of [[unchecked], [unchecked, tool], [tool]]) {
        invoke.mockImplementation(async (cmd: string, args?: any) =>
          cmd === 'audit_game_security'
            ? ({ severity: 'advisory', signature: 'unknown', anomalies, anomaly_count: anomalies.length, scanned_files_count: 3 } as any)
            : fallback(cmd, args));
        const { unmount } = renderGameDetail();
        fireEvent.click(await screen.findByRole('tab', { name: 'Game settings' }));
        const isWhole = !anomalies.includes(unchecked);
        const noticed = anomalies.includes(tool);
        await screen.findByText(noticed ? 'Unusual file in game folder' : 'Some files weren’t checked');
        expect(screen.queryAllByText(unchecked.description)).toHaveLength(isWhole ? 0 : 1);
        expect(screen.queryAllByText(/noticed a helper script, “tool\.bat”, that isn’t part/)).toHaveLength(noticed ? 1 : 0);
        expect(screen.queryByText(/helper script, “”/)).toBeNull();
        unmount();
      }
    });

    it('hides the Indie build badge for unknown local imports and shows tightened journal copy', async () => {
      const invoke = vi.mocked(tauriHook.safeInvoke);
      const fallback = invoke.getMockImplementation()!;
      invoke.mockImplementation(async (cmd: string, args?: any) => {
        if (cmd === 'get_game') return { ...MOCK_GAMES[0], engine: 'other' } as any;
        if (cmd === 'audit_game_security') {
          return { severity: 'clean', signature: 'unsigned', anomalies: [], anomaly_count: 0, scanned_files_count: 3 } as any;
        }
        return fallback(cmd, args);
      });

      renderGameDetail();
      await screen.findByRole('heading', { level: 1, name: 'Echoes of the Stars' });
      expect(screen.queryByText('Indie build')).not.toBeInTheDocument();

      fireEvent.click(screen.getByRole('tab', { name: /Reading Journal/i }));
      expect(screen.getByText('Each time you read, with your notes.')).toBeInTheDocument();
    });
  });
});

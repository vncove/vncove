import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { SaveManager } from './SaveManager';
import * as tauriHook from '../hooks/useTauri';
import { MOCK_GAMES, MOCK_SPARK_DIFFS } from '../data/mockData';
import * as paths from '../utils/paths';
import * as toast from '../utils/toast';
import type { SaveLocation } from '../types';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe('SaveManager Dual-Column Diffing', () => {
  beforeEach(() => {
    useUiPrefsStore.setState({ spoilerAccess: { saves: true }, cloudSyncEnabled: true, cloudSyncPlatform: 'spark', cloudSyncPath: '' });
    vi.clearAllMocks();
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    // Platform-gated (macOS only); force on so the test passes on Linux CI.
    vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') {
        return MOCK_GAMES[0] as any;
      }
      if (cmd === 'get_saves') {
        return {
          slots: [
            {
              id: 'local-1-1',
              game_id: '1',
              slot_name: '1-1-LT1.save',
              file_path: '/path/1-1-LT1.save',
              screenshot: null,
              timestamp: '2023-10-25T14:30:00Z',
              is_backup: false,
              display_name: 'Slot 1-1',
              kind: 'manual',
              size_bytes: 421000,
            },
          ],
          save_dirs: ['/path/to/saves'],
          engine: 'renpy',
          capabilities: { load_slot_supported: true },
        } as any;
      }
      if (cmd === 'detect_spark_sync_status') {
        return {
          icloud_detected: true,
          detected_path: '/iCloud/Spark',
          remote_save_count: 5,
          local_save_count: 4,
        } as any;
      }
      if (cmd === 'get_spark_slot_diffs') {
        return MOCK_SPARK_DIFFS as any;
      }
      if (cmd === 'resolve_spark_slot') {
        return 'Applied save from Spark iOS' as any;
      }
      return null as any;
    });
  });

  describe('the More menu', () => {
    const show = async () => {
      render(<MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>);
      return screen.findByRole('button', { name: 'More' });
    };

    it('is absent until its button is clicked, and goes away on a second click', async () => {
      const more = await show();
      expect(screen.queryByText('Export progress…')).not.toBeInTheDocument();
      expect(more).toHaveAttribute('aria-haspopup', 'menu');
      expect(more).toHaveAttribute('aria-expanded', 'false');
      fireEvent.click(more);
      expect(more).toHaveAttribute('aria-expanded', 'true');
      expect(within(screen.getByRole('menu', { name: 'More' })).getAllByRole('menuitem').map((i) => i.textContent))
        .toEqual(['Import progress…', 'Export progress…']);
      fireEvent.click(more);
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      // Safari doesn't focus a button that is clicked.
      expect(more).toHaveFocus();
    });

    it('closes on a press outside it, but not on one inside', async () => {
      fireEvent.click(await show());
      fireEvent.mouseDown(screen.getByRole('menuitem', { name: 'Export progress…' }));
      expect(screen.getByRole('menu')).toBeInTheDocument();
      fireEvent.mouseDown(document.body);
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    });

    it('closes with Escape and gives the focus back', async () => {
      const more = await show();
      fireEvent.click(more);
      expect(screen.getByRole('menuitem', { name: 'Import progress…' })).toHaveFocus();
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(more).toHaveFocus();
    });

    it('closes when an item is chosen, does it, and gives the focus back', async () => {
      const more = await show();
      fireEvent.click(more);
      fireEvent.click(screen.getByRole('menuitem', { name: 'Export progress…' }));
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
      expect(more).toHaveFocus();
      await waitFor(() => expect(tauriHook.safeInvoke).toHaveBeenCalledWith('pick_export_file', expect.anything()));
    });

    it('still closes with Escape while its items can’t be used', async () => {
      const invoke = vi.mocked(tauriHook.safeInvoke);
      const original = invoke.getMockImplementation()!;
      invoke.mockImplementation((cmd, args) => cmd === 'pick_export_file' ? new Promise(() => {}) : original(cmd, args));
      const more = await show();
      fireEvent.click(more);
      fireEvent.click(screen.getByRole('menuitem', { name: 'Export progress…' }));
      await waitFor(() => expect(tauriHook.safeInvoke).toHaveBeenCalledWith('pick_export_file', expect.anything()));
      fireEvent.click(more);
      expect(screen.getByRole('menuitem', { name: 'Export progress…' })).toBeDisabled();
      fireEvent.keyDown(document.activeElement!, { key: 'Escape' });
      expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    });
  });

  it('keeps the Backup button focusable while the backup runs', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd, args) => cmd === 'backup_save' ? new Promise(() => {}) : original(cmd, args));
    render(<MemoryRouter initialEntries={['/game/1/saves']}>
      <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
    </MemoryRouter>);
    const backup = await screen.findByRole('button', { name: 'Back up' });
    fireEvent.click(backup);
    fireEvent.click(backup);
    expect(backup).not.toBeDisabled();
    expect(backup).toHaveAttribute('aria-disabled', 'true');
    expect(invoke.mock.calls.filter(([cmd]) => cmd === 'backup_save')).toHaveLength(1);
  });

  it('keeps the page mounted, and focus in place, when saves reload after a backup', async () => {
    render(<MemoryRouter initialEntries={['/game/1/saves']}>
      <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
    </MemoryRouter>);
    const backup = await screen.findByRole('button', { name: 'Back up' });
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    // A real reload takes long enough to render its loading state.
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'get_saves') await new Promise((done) => setTimeout(done, 20));
      return original(cmd, args);
    });
    backup.focus();
    fireEvent.click(backup);
    await waitFor(() => expect(backup).toHaveAttribute('aria-disabled', 'false'));
    expect(backup).toHaveFocus();
  });

  it('conceals save metadata while preserving backup paths and load actions', async () => {
    useUiPrefsStore.setState({ spoilerAccess: {} });
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => cmd === 'get_saves' ? {
      slots: [{ id: 'a', load_slot_id: '1-2', display_name: 'SECRET end', slot_name: 'SECRET.save',
        file_path: '/SECRET.save', screenshot: 'SECRET.png', kind: 'manual', timestamp: '2025-01-01' }],
      capabilities: { load_slot_supported: true },
    } : original(cmd, args));
    const { container } = render(<MemoryRouter initialEntries={['/game/1/saves']}>
      <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
    </MemoryRouter>);
    await screen.findByRole('button', { name: 'Load this save' });
    expect(container.innerHTML).not.toContain('SECRET');
    fireEvent.click(screen.getByRole('button', { name: /Backup|Back up/i }));
    expect(invoke).toHaveBeenCalledWith('backup_save', { gameId: '1', savePath: '/SECRET.save' });
    fireEvent.click(await screen.findByRole('button', { name: /Reveal save names/i }));
    expect(await screen.findByRole('heading', { name: 'SECRET end' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Hide save names/i }));
    expect(container.innerHTML).not.toContain('SECRET');
  });

  it('keeps identical saves out of Differences and offers no overwrite actions', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd, args) => cmd === 'get_spark_slot_diffs'
      ? Promise.resolve(MOCK_SPARK_DIFFS.filter((d) => d.status === 'in_sync'))
      : original(cmd, args));
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Compare & sync' }));
    expect(await screen.findByText('All saves match. Nothing to resolve.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show all saves' }));
    expect(screen.getByText('Identical contents')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Use .* copy/i })).not.toBeInTheDocument();
  });

  it('starts with current saves and keeps backup selection when returning from Compare', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd, args) => cmd === 'get_saves'
      ? Promise.resolve({ slots: [
          { id: 'bk', slot_name: 'archive.save', is_backup: true, timestamp: '2026-01-02', file_path: '/archive.save' },
          { id: 'now', slot_name: 'current.save', is_backup: false, timestamp: '2026-01-01', file_path: '/current.save' },
        ], save_dirs: [] })
      : original(cmd, args));
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>
    );
    expect(await screen.findByRole('option', { name: /current.save/ })).toBeInTheDocument();
    expect(screen.getAllByRole('option', { selected: true }).some(o => o.textContent?.includes('archive.save'))).toBe(false);
    fireEvent.click(screen.getByRole('button', { name: /Backups/ }));
    fireEvent.click(screen.getByRole('button', { name: 'Grid' }));
    fireEvent.click(screen.getByRole('button', { name: 'Compare & sync' }));
    fireEvent.click(screen.getByRole('button', { name: 'Back to saves' }));
    expect(screen.getByRole('button', { name: 'Grid' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: 'Restore backup' })).toBeInTheDocument();
  });

  it('keeps old files from an update apart from saves and their backups', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd, args) => cmd === 'get_saves'
      ? Promise.resolve({ slots: [
          { id: 'old', slot_name: 'local-1_notes.xyz', display_name: 'a/b/notes.xyz', kind: 'file', is_backup: true, timestamp: '2026-01-03', file_path: '/b/local-1_notes.xyz' },
          { id: 'bk', slot_name: 'archive.save', kind: 'backup', is_backup: true, timestamp: '2026-01-02', file_path: '/b/archive.save' },
          { id: 'now', slot_name: 'current.save', is_backup: false, timestamp: '2026-01-01', file_path: '/current.save' },
        ], save_dirs: [] })
      : original(cmd, args));
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>
    );
    expect(await screen.findByRole('option', { name: /current.save/ })).toBeInTheDocument();
    expect(screen.queryByRole('option', { name: /notes.xyz|archive.save/ })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Backups/ }));
    expect(screen.queryByRole('option', { name: /notes.xyz|current.save/ })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Old files/ }));
    expect(screen.getByRole('option', { name: /a\/b\/notes.xyz/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Restore file' }));
    expect(screen.getByText(/Put this file back in the game’s folder/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    expect(invoke).toHaveBeenCalledWith('restore_save', { gameId: '1', backupPath: '/b/local-1_notes.xyz' });
  });

  it('searches full paths and clears pending restore when switching views', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation((cmd, args) => cmd === 'get_saves'
      ? Promise.resolve({ slots: [{ id: 'bk', slot_name: 'slot.save', is_backup: true,
          timestamp: '2026-01-01T00:00:00Z', file_path: '/archives/slot.save' }], save_dirs: [] })
      : original(cmd, args));
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>
    );
    fireEvent.change(await screen.findByRole('searchbox'), { target: { value: '/archives/' } });
    fireEvent.click(screen.getByRole('button', { name: 'Restore backup' }));
    expect(screen.getByRole('button', { name: 'Cancel' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Grid' }));
    expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Restore backup' }));
    fireEvent.click(screen.getByRole('button', { name: 'Restore' }));
    expect(invoke).toHaveBeenCalledWith('restore_save', { gameId: '1', backupPath: '/archives/slot.save' });
    await screen.findByRole('button', { name: 'Restore backup' });
  });

  it('says before a sync that a slot deleted on one device can come back from the other', async () => {
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
      </MemoryRouter>
    );
    fireEvent.click(await screen.findByRole('button', { name: 'Compare & sync' }));
    const sync = await screen.findByRole('button', { name: 'Sync all' });
    await waitFor(() => expect(sync).toBeEnabled());
    fireEvent.click(sync);
    await waitFor(() => expect(confirm).toHaveBeenCalledWith(expect.stringMatching(/comes back if the other device still has it/)));
    expect(invoke).not.toHaveBeenCalledWith('sync_saves_with_spark', expect.anything());

    confirm.mockReturnValue(true);
    fireEvent.click(sync);
    await waitFor(() => expect(invoke).toHaveBeenCalledWith('sync_saves_with_spark', expect.objectContaining({ gameId: '1' })));
  });

  it('says why titles that share a sync folder can’t sync, also while save names are hidden', async () => {
    useUiPrefsStore.setState({ spoilerAccess: { saves: false } });
    const why = 'Another title in your library has the same sync folder as “Paper Lantern”, so their saves would mix. Rename one of the two, then try again.';
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    let error = why;
    invoke.mockImplementation((cmd, args) => cmd === 'get_spark_slot_diffs' ? Promise.reject(error) : original(cmd, args));
    render(<MemoryRouter initialEntries={['/game/1/saves']}>
      <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
    </MemoryRouter>);
    fireEvent.click(await screen.findByRole('button', { name: 'Compare & sync' }));
    expect(await screen.findByText(/Could not compare saves/)).toHaveTextContent(why);
    expect(screen.getByRole('button', { name: 'Sync all' })).toBeDisabled();
    // Any other error can hold the name of a save.
    error = 'Cannot read 1-1-LT1.save';
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(screen.queryByText(/same sync folder/)).toBeNull());
    expect(await screen.findByText(/Could not compare saves/)).not.toHaveTextContent('1-1-LT1');
  });

  it('says when saving one slot to Spark makes a new folder', async () => {
    const said = 'Pushed local save to Spark iOS (1 file(s) updated). Made a new folder, “Re_Wind”; to use one you already have, rename the title to match it.';
    const showToast = vi.spyOn(toast, 'showToast');
    const invoke = vi.mocked(tauriHook.safeInvoke);
    const original = invoke.getMockImplementation()!;
    invoke.mockImplementation(async (cmd, args) => {
      if (cmd === 'detect_spark_sync_status') return { icloud_detected: true, detected_path: '/iCloud/Spark/Re_Wind', remote_save_count: 0, local_save_count: 1 } as any;
      if (cmd === 'get_spark_slot_diffs') return [{ ...MOCK_SPARK_DIFFS[0], status: 'local_only', remote_slot: null }] as any;
      if (cmd === 'resolve_spark_slot') return said as any;
      return original(cmd, args);
    });
    render(<MemoryRouter initialEntries={['/game/1/saves']}>
      <Routes><Route path="/game/:id/saves" element={<SaveManager />} /></Routes>
    </MemoryRouter>);
    fireEvent.click(await screen.findByRole('button', { name: 'Compare & sync' }));
    fireEvent.click(await screen.findByRole('button', { name: /Upload to Spark/i }));
    await waitFor(() => expect(showToast).toHaveBeenCalledWith(said, 'success'));
  });

  it('shows actions only for differences and confirms overwrites', async () => {
    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes>
          <Route path="/game/:id/saves" element={<SaveManager />} />
        </Routes>
      </MemoryRouter>
    );

    // Wait for game and saves to load
    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
    });

    expect(await screen.findByRole('button', { name: 'Compare & sync' })).toBeInTheDocument();

    expect(screen.queryByRole('button', { name: 'Cloud Sync' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Compare & sync' }));
    expect(await screen.findByText('Compare saves')).toBeInTheDocument();
    expect(screen.queryByRole('searchbox')).not.toBeInTheDocument();
    expect(screen.queryByLabelText('Sort saves')).not.toBeInTheDocument();

    // Check columns
    expect(screen.getAllByText('This device').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Spark').length).toBeGreaterThan(0);

    // Check delta badges
    expect(screen.getByText(/Spark is 2h ahead/i)).toBeInTheDocument();
    expect(screen.getByText(/Local is 45m ahead/i)).toBeInTheDocument();

    // Check action buttons
    const resolveBtns = screen.getAllByRole('button', { name: /Use Spark copy/i });
    expect(resolveBtns.length).toBeGreaterThan(0);

    const keepBtns = screen.getAllByRole('button', { name: /Use local copy/i });
    expect(keepBtns.length).toBeGreaterThan(0);

    fireEvent.click(resolveBtns[0]);
    expect(screen.getByText('Replace the local save with the Spark copy?')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(tauriHook.safeInvoke).not.toHaveBeenCalledWith('resolve_spark_slot', expect.anything());

    fireEvent.click(screen.getByRole('button', { name: /In Sync/i }));
    expect(screen.queryByRole('button', { name: /Use Spark copy|Use local copy|Upload to Spark|Download to this device/i })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Back to saves' }));
    expect(screen.getByRole('searchbox')).toBeInTheDocument();
  });
});

describe('SaveManager save location label', () => {
  const SANDBOX_SAVES = '/AppData/com.vncove.desktop/sandboxes/1/home/Godot/app_userdata/Echoes';
  const HOST_SAVES = '/Users/reader/Library/Application Support/Godot/app_userdata/Echoes';
  const LABELS = ['Saves in VNCove', 'Saves in system folder', 'Saves in game folder', 'No saves found yet'];

  /** Render the Saves page with the given sandbox setting and save location, and wait for it to load. */
  const renderWithSaves = async (sandboxed: boolean, saveLocation: SaveLocation | null) => {
    vi.clearAllMocks();
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(false);
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') return { ...MOCK_GAMES[0], sandboxed } as any;
      if (cmd === 'get_saves') {
        return {
          slots: [],
          // The backend checks the sandbox folder first and the host folder second.
          save_dirs: [SANDBOX_SAVES, HOST_SAVES],
          engine: 'godot',
          capabilities: {},
          save_location: saveLocation,
        } as any;
      }
      return null as any;
    });

    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes>
          <Route path="/game/:id/saves" element={<SaveManager />} />
        </Routes>
      </MemoryRouter>
    );
    await screen.findByText('Echoes of the Stars');
  };

  const shownLabels = () => LABELS.filter((label) => screen.queryByText(label));
  /** The line that carries the label, so a path is matched there and not in the folder list. */
  const labelLine = (label: string) => within(screen.getByText(label).closest('p')!);

  it('says Saves in VNCove with the sandbox folder when the latest save is inside the sandbox', async () => {
    await renderWithSaves(true, { kind: 'sandbox', path: SANDBOX_SAVES });

    expect(shownLabels()).toEqual(['Saves in VNCove']);
    expect(labelLine('Saves in VNCove').getByRole('button', { name: SANDBOX_SAVES })).toBeInTheDocument();
  });

  it('shows the host folder, not the sandbox, when a sandboxed title wrote to the host', async () => {
    await renderWithSaves(true, { kind: 'host', path: HOST_SAVES });

    expect(shownLabels()).toEqual(['Saves in system folder']);
    const line = labelLine('Saves in system folder');
    expect(line.getByRole('button', { name: HOST_SAVES })).toBeInTheDocument();
    expect(line.queryByText(SANDBOX_SAVES)).not.toBeInTheDocument();
  });

  it('shows the game folder when the engine keeps saves beside the game', async () => {
    await renderWithSaves(true, { kind: 'game_folder', path: '/Games/EchoesOfTheStars/save' });

    expect(shownLabels()).toEqual(['Saves in game folder']);
    expect(
      labelLine('Saves in game folder').getByRole('button', { name: '/Games/EchoesOfTheStars/save' })
    ).toBeInTheDocument();
  });

  it('makes no claim about where saves are before a sandboxed title has any', async () => {
    await renderWithSaves(true, null);

    expect(shownLabels()).toEqual(['No saves found yet']);
    const line = labelLine('No saves found yet');
    expect(line.getByText(/No saves found yet/)).toBeInTheDocument();
    expect(line.queryByRole('button')).not.toBeInTheDocument();
  });

  it('shows no save location label for a title that is not sandboxed', async () => {
    await renderWithSaves(false, { kind: 'host', path: HOST_SAVES });

    expect(shownLabels()).toEqual([]);
  });
});

describe('SaveManager loading and error resilience', () => {
  beforeEach(() => {
    useUiPrefsStore.setState({ spoilerAccess: { saves: true } });
    vi.clearAllMocks();
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
  });

  it('reaches the loaded state even when detect_spark_sync_status never resolves', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') return MOCK_GAMES[0] as any;
      if (cmd === 'get_saves') {
        return {
          slots: [],
          save_dirs: ['/path/to/saves'],
          engine: 'renpy',
          capabilities: { load_slot_supported: true },
        } as any;
      }
      if (cmd === 'detect_spark_sync_status') {
        return new Promise(() => {});
      }
      return null as any;
    });

    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes>
          <Route path="/game/:id/saves" element={<SaveManager />} />
        </Routes>
      </MemoryRouter>
    );

    expect(await screen.findByText('Echoes of the Stars')).toBeInTheDocument();
    expect(screen.queryByText('Loading saves…')).not.toBeInTheDocument();
  });

  it('leaves the loading state and shows an error alert when get_saves fails', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') return MOCK_GAMES[0] as any;
      if (cmd === 'get_saves') throw new Error('Timed out while loading saves.');
      return null as any;
    });

    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes>
          <Route path="/game/:id/saves" element={<SaveManager />} />
        </Routes>
      </MemoryRouter>
    );

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Timed out while loading saves.');
    expect(within(alert).getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.queryByText('Loading saves…')).not.toBeInTheDocument();
    errorSpy.mockRestore();
  });

  it('leaves the loading state and shows an error alert when get_game fails', async () => {
    const errorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') throw new Error('Database busy');
      return null as any;
    });

    render(
      <MemoryRouter initialEntries={['/game/1/saves']}>
        <Routes>
          <Route path="/game/:id/saves" element={<SaveManager />} />
        </Routes>
      </MemoryRouter>
    );

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Database busy');
    expect(screen.getByRole('button', { name: 'Try again' })).toBeInTheDocument();
    expect(screen.queryByText('Loading saves…')).not.toBeInTheDocument();
    errorSpy.mockRestore();
  });

});

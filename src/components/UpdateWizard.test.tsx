import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, waitFor, fireEvent } from '@testing-library/react';
import { UpdateWizard } from './UpdateWizard';
import { Game } from '../types';
import * as tauriHook from '../hooks/useTauri';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

describe('UpdateWizard - Old Version Retention', () => {
  const baseGame: Game = {
    id: 'game-uuid-1',
    title: 'Test VN',
    path: '/library/TestVN_v1',
    engine: 'renpy',
    cover_image: null,
    vndb_id: null,
    status: 'reading',
    dev_status: 'in_development',
    rating: null,
    notes: null,
    date_added: '2026-01-01T00:00:00Z',
    last_played: null,
    play_time_secs: 100,
    version: '1.0',
    last_update_check_at: null,
    itch_url: null,
    patreon_url: null,
    vndb_rating: null,
    vndb_description: null,
    developer: 'Studio A',
    publishers: null,
    vndb_length: null,
    vndb_relations: null,
    sandboxed: false,
    managed_install: true,
    block_network: false,
    pinned_runtime: null,
    override_annoyances: false,
    a11y_tts: false,
    a11y_fonts: false,
    a11y_translate: false,
    auto_extract_art: false,
    auto_extract_music: false,
    tags: [],
    keep_old_versions: 'ask',
  };

  let invokeCalls: { cmd: string; args: any }[] = [];

  beforeEach(() => {
    invokeCalls = [];
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string, args?: any) => {
      invokeCalls.push({ cmd, args });
      if (cmd === 'analyze_source') {
        return {
          source_path: args?.path || '/downloads/TestVN_v2.zip',
          engine: 'renpy',
          version: '2.0',
          suggested_title: 'Test VN',
        } as any;
      }
      if (cmd === 'update_install') {
        return {
          ...baseGame,
          version: args?.request?.version || '2.0',
          path: '/library/TestVN_v2',
          keep_old_versions: args?.request?.keep_old_versions,
        } as any;
      }
      return null as any;
    });
  });

  it('renders retention toggle and preference dropdown in review step', async () => {
    render(
      <UpdateWizard
        isOpen={true}
        game={baseGame}
        onClose={() => {}}
        onComplete={() => {}}
        initialSourcePath="/downloads/TestVN_v2.zip"
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Keep previous version on disk')).toBeInTheDocument();
    });

    const preferenceSelect = screen.getByLabelText('Preference for this title') as HTMLSelectElement;
    expect(preferenceSelect).toBeInTheDocument();
    expect(preferenceSelect.value).toBe('ask');

    const toggle = screen.getByRole('checkbox', { name: /Keep previous version on disk/i }) as HTMLInputElement;
    expect(toggle).toBeInTheDocument();
  });

  it('initializes as checked when game policy is "always"', async () => {
    const alwaysGame = { ...baseGame, keep_old_versions: 'always' as const };
    render(
      <UpdateWizard
        isOpen={true}
        game={alwaysGame}
        onClose={() => {}}
        onComplete={() => {}}
        initialSourcePath="/downloads/TestVN_v2.zip"
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Keep previous version on disk')).toBeInTheDocument();
    });

    const toggle = screen.getByRole('checkbox', { name: /Keep previous version on disk/i }) as HTMLInputElement;
    const preferenceSelect = screen.getByLabelText('Preference for this title') as HTMLSelectElement;

    expect(toggle.checked).toBe(true);
    expect(preferenceSelect.value).toBe('always');
  });

  it('initializes as unchecked when game policy is "never"', async () => {
    const neverGame = { ...baseGame, keep_old_versions: 'never' as const };
    render(
      <UpdateWizard
        isOpen={true}
        game={neverGame}
        onClose={() => {}}
        onComplete={() => {}}
        initialSourcePath="/downloads/TestVN_v2.zip"
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Keep previous version on disk')).toBeInTheDocument();
    });

    const toggle = screen.getByRole('checkbox', { name: /Keep previous version on disk/i }) as HTMLInputElement;
    const preferenceSelect = screen.getByLabelText('Preference for this title') as HTMLSelectElement;

    expect(toggle.checked).toBe(false);
    expect(preferenceSelect.value).toBe('never');
  });

  it('updates toggle when preference dropdown changes', async () => {
    render(
      <UpdateWizard
        isOpen={true}
        game={baseGame}
        onClose={() => {}}
        onComplete={() => {}}
        initialSourcePath="/downloads/TestVN_v2.zip"
      />
    );

    await waitFor(() => {
      expect(screen.getByLabelText('Preference for this title')).toBeInTheDocument();
    });

    const preferenceSelect = screen.getByLabelText('Preference for this title') as HTMLSelectElement;
    const toggle = screen.getByRole('checkbox', { name: /Keep previous version on disk/i }) as HTMLInputElement;

    fireEvent.change(preferenceSelect, { target: { value: 'always' } });
    expect(toggle.checked).toBe(true);

    fireEvent.change(preferenceSelect, { target: { value: 'never' } });
    expect(toggle.checked).toBe(false);
  });

  it('requests install-time detection instead of retaining the old version when ZIP preview has none', async () => {
    const source = '/downloads/TidelineRe-1.1-mac.zip';
    vi.mocked(tauriHook.safeInvoke).mockResolvedValueOnce({ source_path: source, version: null, engine: 'renpy' });
    render(<UpdateWizard isOpen game={baseGame} onClose={vi.fn()} onComplete={vi.fn()} initialSourcePath={source} />);
    expect(await screen.findByLabelText('Version')).toHaveValue('');
    fireEvent.click(screen.getByText('Install update'));
    await waitFor(() => expect(tauriHook.safeInvoke).toHaveBeenCalledWith('update_install', {
      request: expect.objectContaining({ source_path: source, version: null }),
    }));
  });

  it('sends keep_old_version and keep_old_versions to update_install', async () => {
    const onComplete = vi.fn();
    render(
      <UpdateWizard
        isOpen={true}
        game={baseGame}
        onClose={() => {}}
        onComplete={onComplete}
        initialSourcePath="/downloads/TestVN_v2.zip"
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Install update')).toBeInTheDocument();
    });

    const toggle = screen.getByRole('checkbox', { name: /Keep previous version on disk/i }) as HTMLInputElement;
    const preferenceSelect = screen.getByLabelText('Preference for this title') as HTMLSelectElement;

    // Check toggle and select 'always'
    fireEvent.click(toggle);
    expect(toggle.checked).toBe(true);
    fireEvent.change(preferenceSelect, { target: { value: 'always' } });

    const installBtn = screen.getByText('Install update');
    fireEvent.click(installBtn);

    await waitFor(() => {
      expect(onComplete).toHaveBeenCalled();
    });

    const installCall = invokeCalls.find((c) => c.cmd === 'update_install');
    expect(installCall).toBeDefined();
    expect(installCall?.args?.request?.version).toBe('2.0');
    expect(installCall?.args?.request?.keep_old_version).toBe(true);
    expect(installCall?.args?.request?.keep_old_versions).toBe('always');
  });
});

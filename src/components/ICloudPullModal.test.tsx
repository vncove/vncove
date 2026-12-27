import { describe, it, expect, vi, beforeEach } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { ICloudPullModal } from './ICloudPullModal';
import * as tauriHook from '../hooks/useTauri';
import * as paths from '../utils/paths';
import { showToast } from '../utils/toast';
import { useUiPrefsStore } from '../stores/uiPrefsStore';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

vi.mock('../utils/toast', () => ({ showToast: vi.fn() }));

describe('ICloudPullModal', () => {
  const mockCandidates = [
    {
      folder_name: 'TheLanternKeeper',
      title: 'The Lantern Keeper',
      engine: 'renpy',
      save_count: 3,
      latest_save_time: '2026-10-27T12:00:00Z',
      itch_url: 'https://example.com/lantern',
      already_in_library: true,
      is_installed: false,
      local_game_id: 'game-1',
      has_screenshot: true,
    },
    {
      folder_name: 'ColorsOfDawn',
      title: 'Colors of Dawn',
      engine: 'renpy',
      save_count: 5,
      latest_save_time: null,
      itch_url: 'https://example.com/dawn',
      already_in_library: true,
      is_installed: true,
      local_game_id: 'game-2',
      has_screenshot: false,
    },
    {
      folder_name: 'PathsNotTaken',
      title: 'Paths Not Taken',
      engine: 'renpy',
      save_count: 2,
      latest_save_time: null,
      itch_url: 'https://example.com/paths',
      already_in_library: false,
      is_installed: false,
      local_game_id: null,
      has_screenshot: false,
    },
  ];

  beforeEach(() => {
    vi.mocked(showToast).mockClear();
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
    useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'spark', cloudSyncPath: '' });
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'scan_icloud_spark_games') {
        return mockCandidates as any;
      }
      return null as any;
    });
  });

  it('stays closed when sync is off', () => {
    useUiPrefsStore.setState({ cloudSyncEnabled: false });
    const { container } = render(<ICloudPullModal isOpen={true} onClose={() => {}} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('renders nothing when closed', () => {
    const { container } = render(<ICloudPullModal isOpen={false} onClose={() => {}} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('displays candidate status clearly (installed vs missing build vs cloud saves available)', async () => {
    render(<ICloudPullModal isOpen={true} onClose={() => {}} />);

    await waitFor(() => {
      expect(screen.getByText('The Lantern Keeper')).toBeInTheDocument();
    });

    // The Lantern Keeper has saves linked but build is missing:
    expect(screen.getByText(/Saves copied · No game files/)).toBeInTheDocument();
    expect(screen.getAllByText('Download game')).toHaveLength(2);

    // Colors of Dawn is fully installed:
    expect(screen.getByText('Ready to open')).toBeInTheDocument();

    // Paths Not Taken is not in library:
    expect(screen.getByText('Not in your library yet')).toBeInTheDocument();
    expect(screen.getByText('Copy saves only')).toBeInTheDocument();
  });

  it('offers no download for a title without an itch.io address', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (command: string) =>
      (command === 'scan_icloud_spark_games'
        ? [{ folder_name: 'SongOfTheTides', title: 'Song of the Tides', engine: 'renpy', save_count: 1,
            already_in_library: false, is_installed: false, has_screenshot: false }]
        : null) as any);
    render(<ICloudPullModal isOpen={true} onClose={() => {}} />);

    await waitFor(() => expect(screen.getByText('Song of the Tides')).toBeInTheDocument());
    expect(screen.queryByText(/Download (game|all)/)).not.toBeInTheDocument();
    expect(screen.getByText('Copy saves only')).toBeInTheDocument();
    expect(screen.getByText('Copy saves only (1)')).toBeInTheDocument();
  });

  async function pullAll(button: string, result: object) {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (command: string) =>
      (command === 'scan_icloud_spark_games' ? mockCandidates : result) as any);
    render(<ICloudPullModal isOpen={true} onClose={() => {}} />);
    fireEvent.click(await screen.findByText(button));
  }

  it('shows what failed, and does not call it a success', async () => {
    await pullAll('Download all (2)', {
      copied: 1,
      downloaded: 0,
      failed: [
        { title: 'The Lantern Keeper', saves_copied: true, reason: 'No download found.' },
        { title: 'Paths Not Taken', saves_copied: false, reason: 'No room left.' },
      ],
    });
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('Copied the saves for The Lantern Keeper, but couldn’t download the game: No download found.');
    expect(alert).toHaveTextContent('Couldn’t copy the saves for Paths Not Taken: No room left.');
    expect(vi.mocked(showToast).mock.calls).toEqual([['Copied saves for 1 title', 'info']]);
  });

  it('says nothing worked when nothing did', async () => {
    await pullAll('Copy saves only (1)', {
      copied: 0,
      downloaded: 0,
      failed: [{ title: 'Paths Not Taken', saves_copied: false, reason: 'No room left.' }],
    });
    expect(await screen.findByRole('alert')).toHaveTextContent('No room left.');
    expect(showToast).not.toHaveBeenCalled();
  });

  it('counts the downloaded games like the button does', async () => {
    await pullAll('Download all (2)', { copied: 3, downloaded: 2, failed: [] });
    await waitFor(() =>
      expect(showToast).toHaveBeenCalledWith('Downloaded 2 games and copied saves for 3 titles', 'success'));
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as useTauriModule from '../hooks/useTauri';
import { Game, TrackItem } from '../types';
import { MusicShelf } from './MusicShelf';

const mockGame: Game = {
  id: 'game-music-1',
  title: 'Paper Harbor',
  engine: 'renpy',
  path: '/games/paper_harbor',
  status: 'reading',
  dev_status: 'completed',
  rating: 5,
  notes: null,
  date_added: '2026-01-01',
  play_time_secs: 3600,
  sandboxed: false,
  managed_install: false,
  block_network: false,
  override_annoyances: false,
  a11y_tts: false,
  a11y_fonts: false,
  a11y_translate: false,
  auto_extract_art: false,
  auto_extract_music: true,
  cover_image: null,
  vndb_id: 'v999999',
  last_played: null,
  version: '1.2',
  itch_url: null,
  patreon_url: null,
  vndb_rating: 8.2,
  vndb_description: 'A quiet lighthouse mystery',
  developer: 'Lantern Works',
  publishers: null,
  vndb_length: null,
  vndb_relations: null,
  pinned_runtime: null,
  last_update_check_at: null,
  tweaks: null,
  keep_old_versions: 'ask',
  route_tracking_mode: null,
  tags: ['nostalgia', 'mystery'],
};

const mockTracks: TrackItem[] = [
  {
    path: '/app_data/music/game-music-1/bgm/01_lamp_room_waltz.ogg',
    name: '01_lamp_room_waltz.ogg',
    title: 'Lamp Room Waltz',
    folder: 'bgm',
    category: 'bgm',
    format: 'ogg',
    duration_secs: 185,
    size_bytes: 3_500_000,
  },
  {
    path: '/app_data/music/game-music-1/vocal/op_theme.mp3',
    name: 'op_theme.mp3',
    title: 'Opening Theme',
    folder: 'vocal',
    category: 'vocal',
    format: 'mp3',
    duration_secs: 240,
    size_bytes: 5_200_000,
  },
  {
    path: '/app_data/music/game-music-1/sfx/door_chime.wav',
    name: 'door_chime.wav',
    title: 'Door Chime',
    folder: 'sfx',
    category: 'sfx',
    format: 'wav',
    duration_secs: 8,
    size_bytes: 45_000,
  },
];

describe('MusicShelf Page', () => {
  let pauseSpy: ReturnType<typeof vi.fn>;
  let playSpy: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    useUiPrefsStore.setState({ spoilerAccess: { music: true } });
    vi.restoreAllMocks();

    pauseSpy = vi.fn();
    playSpy = vi.fn().mockResolvedValue(undefined);

    // Mock HTMLAudioElement methods
    window.HTMLMediaElement.prototype.play = playSpy as unknown as () => Promise<void>;
    window.HTMLMediaElement.prototype.pause = pauseSpy as unknown as () => void;
    window.HTMLMediaElement.prototype.load = vi.fn();

    vi.spyOn(useTauriModule, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'get_game') return mockGame;
      if (cmd === 'list_game_music') return mockTracks;
      if (cmd === 'extract_game_music') return mockTracks;
      if (cmd === 'open_game_music_folder') return undefined;
      return null;
    });
  });

  afterEach(() => {
    vi.restoreAllMocks();
  });

  function renderMusicShelf(gameId = 'game-music-1') {
    return render(
      <MemoryRouter initialEntries={[`/game/${gameId}/music`]}>
        <Routes>
          <Route path="/game/:id/music" element={<MusicShelf />} />
        </Routes>
      </MemoryRouter>
    );
  }

  it('renders soundtrack tracks and categorization counters', async () => {
    renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
      expect(screen.getByText('Opening Theme')).toBeInTheDocument();
      expect(screen.getByText('Door Chime')).toBeInTheDocument();
    });

    // Check heading
    expect(screen.getByText('Music Shelf')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Back to game' })).toBeInTheDocument();

    // Check categories in sidebar
    expect(screen.getByRole('button', { name: /Background music/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Songs and themes/i })).toBeInTheDocument();
  });

  it('clears revealed folder names and searches when hiding music again', async () => {
    useUiPrefsStore.setState({ spoilerAccess: {} });
    const { container } = renderMusicShelf();
    fireEvent.click(await screen.findByRole('button', { name: /Reveal track names/i }));
    fireEvent.click(await screen.findByTitle('vocal'));
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Opening Theme' } });
    fireEvent.click(screen.getByRole('button', { name: /Hide track names/i }));
    expect(screen.getByRole('searchbox')).toHaveValue('');
    expect(screen.getByRole('heading', { name: 'All tracks' })).toBeInTheDocument();
    expect(container.innerHTML).not.toContain('Opening Theme');
  });

  it('filters tracks by category and search query', async () => {
    renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
    });

    // Filter by Vocal category
    fireEvent.click(screen.getByRole('button', { name: /Songs and themes/i }));
    expect(screen.getByText('Opening Theme')).toBeInTheDocument();
    expect(screen.queryByText('Lamp Room Waltz')).not.toBeInTheDocument();

    // Reset to All and search
    fireEvent.click(screen.getByRole('button', { name: /All Tracks/i }));
    const searchInput = screen.getByPlaceholderText(/Search tracks…/i);
    fireEvent.change(searchInput, { target: { value: 'chime' } });

    expect(screen.getByText('Door Chime')).toBeInTheDocument();
    expect(screen.queryByText('Lamp Room Waltz')).not.toBeInTheDocument();
  });

  it('starts playback on track selection and exposes dock controls', async () => {
    renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
    });

    // Click track row to play
    fireEvent.click(screen.getByText('Lamp Room Waltz'));

    const dock = screen.getByRole('complementary', { name: 'Soundtrack player' });
    const shelf = document.querySelector('.musics-page');
    expect(shelf).toBeInTheDocument();
    expect(shelf).not.toContainElement(dock);
    await waitFor(() => {
      expect(dock).toBeInTheDocument();
      expect(playSpy).toHaveBeenCalled();
    });

    // Toggle play/pause using the dock control
    const playPauseBtn = within(dock).getByRole('button', { name: /^(Pause|Play)$/i });
    fireEvent.click(playPauseBtn);
  });

  it('hides empty categories and removes the shelf only after confirmation', async () => {
    const invokeSpy = vi.spyOn(useTauriModule, 'safeInvoke');
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
    });

    // No voice tracks were extracted, so the Voice Clips category isn't offered.
    expect(screen.queryByRole('button', { name: /Voice Clips/i })).not.toBeInTheDocument();

    // Declining the confirmation leaves everything in place.
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    await waitFor(() => {
      expect(confirmSpy).toHaveBeenCalled();
    });
    expect(invokeSpy).not.toHaveBeenCalledWith('clear_game_music', expect.anything());
    expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();

    confirmSpy.mockReturnValue(true);
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith('clear_game_music', { gameId: 'game-music-1' });
      expect(screen.getByText('No music extracted yet')).toBeInTheDocument();
    });
  });

  it('re-extracts with the voice option and stops playback first', async () => {
    const invokeSpy = vi.spyOn(useTauriModule, 'safeInvoke');
    renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
    });

    fireEvent.click(screen.getByText('Lamp Room Waltz'));
    expect(screen.getByRole('complementary', { name: 'Soundtrack player' })).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText(/Include voice clips/i));
    fireEvent.click(screen.getByRole('button', { name: /Re-extract/i }));

    await waitFor(() => {
      expect(invokeSpy).toHaveBeenCalledWith('extract_game_music', {
        gameId: 'game-music-1',
        includeVoice: true,
      });
    });
    // Files are being replaced on disk, so the player is closed.
    expect(pauseSpy).toHaveBeenCalled();
    expect(screen.queryByRole('complementary', { name: 'Soundtrack player' })).not.toBeInTheDocument();
  });

  it('cleans up and stops audio on unmount (Option A page-scoped behavior)', async () => {
    const { unmount } = renderMusicShelf();

    await waitFor(() => {
      expect(screen.getByText('Lamp Room Waltz')).toBeInTheDocument();
    });

    fireEvent.click(screen.getByText('Lamp Room Waltz'));

    // Unmount component (simulate user navigating away)
    unmount();

    expect(pauseSpy).toHaveBeenCalled();
  });
});

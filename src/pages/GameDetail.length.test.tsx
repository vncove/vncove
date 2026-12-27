import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { cleanup, render, screen, waitFor, fireEvent, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { GameDetail } from './GameDetail';
import { useLibraryStore } from '../stores/libraryStore';
import { MOCK_GAMES } from '../data/mockData';
import { safeInvoke } from '../hooks/useTauri';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

// Runs against the browser mock layer (no Tauri), so it also proves the mocked
// `set_game_length_override` and `estimate_game_script_length` commands work.
describe('GameDetail story length', () => {
  const game = MOCK_GAMES[0]; // Ren'Py, reading, 5.5h played, no VNDB length

  const resetLength = () => {
    game.length_override_minutes = null;
    game.script_length_minutes = null;
    game.script_word_count = null;
    game.progress_offset_minutes = null;
  };

  const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
  let tauriInternals: unknown;

  beforeEach(() => {
    // The shared test setup fakes a Tauri window; drop it so safeInvoke uses the mock layer.
    tauriInternals = w.__TAURI_INTERNALS__;
    delete w.__TAURI_INTERNALS__;
    resetLength();
    useLibraryStore.setState({ games: MOCK_GAMES, fetchGames: async () => {} });
  });
  afterEach(() => {
    resetLength();
    w.__TAURI_INTERNALS__ = tauriInternals;
  });

  const renderDetail = async () => {
    render(
      <MemoryRouter initialEntries={[`/game/${game.id}`]}>
        <Routes>
          <Route path="/game/:id" element={<GameDetail />} />
        </Routes>
      </MemoryRouter>
    );
    await waitFor(() => expect(screen.getByText('Your progress')).toBeInTheDocument());
  };

  const bar = () => screen.getByRole('progressbar', { name: 'Story progress' });

  it('shows an honest unknown state instead of a placeholder bar', async () => {
    await renderDetail();

    expect(screen.getByText('Length unknown.')).toBeInTheDocument();
    expect(screen.getByText(/no percentage yet/i)).toBeInTheDocument();
    expect(bar()).not.toHaveAttribute('aria-valuenow');
    expect(bar()).toHaveAttribute('aria-valuetext', 'Length unknown');
    expect(screen.queryByText(/remaining/)).not.toBeInTheDocument();
  });

  it('says when a title has only its saves, and offers the ways to add the game', async () => {
    const address = game.itch_url;
    try {
      for (const itch_url of [null, 'https://example.itch.io/paper-boat']) {
        Object.assign(game, { missing_build: true, itch_url });
        await renderDetail();
        const banner = within(screen.getByRole('region', { name: 'Game files missing' }));
        expect(banner.queryAllByRole('button', { name: 'Download game' })).toHaveLength(itch_url ? 1 : 0);
        expect(screen.queryAllByRole('button', { name: 'Download' })).toHaveLength(itch_url ? 1 : 0);
        fireEvent.click(banner.getByRole('button', { name: 'Add game files…' }));
        expect(screen.getByText('Update title')).toBeInTheDocument();
        cleanup();
      }
    } finally {
      Object.assign(game, { missing_build: undefined, itch_url: address });
    }
  });

  it('says that VNDB has no length only for a title that is linked to VNDB', async () => {
    const linked = game.vndb_id;
    try {
      game.vndb_id = 'v999999';
      await renderDetail();
      expect(screen.getByText(/VNDB has no length for this title\./)).toBeInTheDocument();
      cleanup();
      game.vndb_id = null;
      await renderDetail();
      expect(screen.queryByText(/VNDB has no length/)).not.toBeInTheDocument();
      expect(screen.getByText(/VNCove can look up a length once this title is linked to VNDB\./)).toBeInTheDocument();
    } finally {
      game.vndb_id = linked;
    }
  });

  it('estimates from the script, then lets a manual length take over and be cleared', async () => {
    await renderDetail();

    // Script estimate: 90,000 words at 180 wpm = 500 min; 5.5h played = 66%.
    fireEvent.click(screen.getByRole('button', { name: 'Estimate from script' }));
    await waitFor(() =>
      expect(screen.getByText(/Estimated from this game.s script: ~8h 20m/)).toBeInTheDocument()
    );
    expect(screen.getByText(/90,000 words of dialogue and narration\s+at 180 words per minute/)).toBeInTheDocument();
    expect(bar()).toHaveAttribute('aria-valuenow', '66');
    expect(screen.getByText('~2h 50m remaining')).toBeInTheDocument();

    // Manual override: 11h beats the script estimate; 5.5h played = 50%.
    fireEvent.click(screen.getByRole('button', { name: 'Set length' }));
    fireEvent.change(screen.getByLabelText('Typical length in hours'), { target: { value: '11' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(screen.getByText('Your length: 11h')).toBeInTheDocument());
    expect(bar()).toHaveAttribute('aria-valuenow', '50');
    expect(screen.getByText('~5h 30m remaining')).toBeInTheDocument();

    // Round trip: the override is stored on the game and comes back from get_game.
    const stored = await safeInvoke<typeof game>('get_game', { id: game.id });
    expect(stored.length_override_minutes).toBe(660);

    // Clearing falls back to the script estimate.
    fireEvent.click(screen.getByRole('button', { name: 'Clear my length' }));
    await waitFor(() =>
      expect(screen.getByText(/Estimated from this game.s script: ~8h 20m/)).toBeInTheDocument()
    );
    expect(bar()).toHaveAttribute('aria-valuenow', '66');
    expect((await safeInvoke<typeof game>('get_game', { id: game.id })).length_override_minutes).toBeNull();
  });

  it('lets the reader set where they are when play time does not match', async () => {
    await renderDetail();
    // No length yet: there is nothing to place a percentage against.
    expect(screen.queryByRole('button', { name: 'Set my progress' })).not.toBeInTheDocument();

    // 20h length; 5.5h tracked = 28%. The reader is really 80% through.
    fireEvent.click(screen.getByRole('button', { name: 'Set length' }));
    fireEvent.change(screen.getByLabelText('Typical length in hours'), { target: { value: '20' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(bar()).toHaveAttribute('aria-valuenow', '28'));

    fireEvent.click(screen.getByRole('button', { name: 'Set my progress' }));
    fireEvent.change(screen.getByLabelText('How far through are you? (%)'), { target: { value: '80' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(bar()).toHaveAttribute('aria-valuenow', '80'));
    expect(screen.getByText('~4h remaining')).toBeInTheDocument();
    expect(screen.getByText('Includes 10h 30m read outside VNCove')).toBeInTheDocument();
    expect((await safeInvoke<typeof game>('get_game', { id: game.id })).progress_offset_minutes).toBe(630);

    fireEvent.click(screen.getByRole('button', { name: 'Use tracked time only' }));
    await waitFor(() => expect(bar()).toHaveAttribute('aria-valuenow', '28'));
    expect(game.progress_offset_minutes).toBeNull();
  });

  it('rejects a nonsensical manual length', async () => {
    await renderDetail();

    fireEvent.click(screen.getByRole('button', { name: 'Set length' }));
    fireEvent.change(screen.getByLabelText('Typical length in hours'), { target: { value: '0' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));

    expect(screen.getByLabelText('Typical length in hours')).toBeInTheDocument();
    expect(game.length_override_minutes).toBeNull();
  });
});

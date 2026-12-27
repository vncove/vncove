import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { MOCK_GAMES } from '../data/mockData';
import * as tauriHook from '../hooks/useTauri';
import type { Game, TrackItem } from '../types';
import { MusicShelf } from './MusicShelf';

// Where the Music Shelf control on the game page
// leads, for a title whose adapter sets `music_extractor`. `MusicShelf` is rendered as is.
//
// Unlike the game page, this page never sees the adapter's flags. It reads
// `capsForEngine(game.engine)`, the static per-engine table in `src/utils/engine.ts`.

const GAME_ID = 'sample-1';

const TRACK: TrackItem = {
  path: '/app_data/music/sample-1/01_main_theme.ogg',
  name: '01_main_theme.ogg',
  title: 'Main Theme',
  folder: '',
  category: 'bgm',
  format: 'ogg',
  duration_secs: null,
  size_bytes: 80_000,
};

function sampleGame(engine: string): Game {
  const base = MOCK_GAMES.find((g) => g.engine === 'other')!;
  return { ...base, id: GAME_ID, title: 'Sample Story', engine: engine as Game['engine'] };
}

function serveShelf(engine: string, tracks: TrackItem[]) {
  const game = sampleGame(engine);
  const invoke = async (command: string): Promise<unknown> => {
    if (command === 'get_game') return game;
    if (command === 'list_game_music' || command === 'extract_game_music') return tracks;
    return null;
  };
  return vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(invoke as typeof tauriHook.safeInvoke);
}

function renderShelf() {
  return render(
    <MemoryRouter initialEntries={[`/game/${GAME_ID}/music`]}>
      <Routes>
        <Route path="/game/:id/music" element={<MusicShelf />} />
      </Routes>
    </MemoryRouter>
  );
}

const UNAVAILABLE = 'Music extraction isn’t available for this engine yet';

describe('MusicShelf for an adapter that sets music_extractor', () => {
  beforeEach(() => {
    window.HTMLMediaElement.prototype.play = vi.fn().mockResolvedValue(undefined);
    window.HTMLMediaElement.prototype.pause = vi.fn();
    window.HTMLMediaElement.prototype.load = vi.fn();
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // 'other' is the ID the sample adapter has to borrow today; 'sample' is unknown to the
  // frontend. Neither has `music_extractor` in the static table.
  describe.each(['other', 'sample'])('with engine ID "%s"', (engine) => {
    it('lists the tracks the adapter extracted and can extract again', async () => {
      const invoke = serveShelf(engine, [TRACK]);
      renderShelf();

      expect(await screen.findByText('Track 1')).toBeInTheDocument();
      expect(screen.queryByText('Main Theme')).toBeNull();
      fireEvent.click(screen.getByRole('button', { name: /Reveal track names and folders/i }));
      expect(await screen.findByText('Main Theme')).toBeInTheDocument();
      expect(screen.queryByText(UNAVAILABLE)).not.toBeInTheDocument();

      fireEvent.click(screen.getByRole('button', { name: /Re-extract/i }));
      await waitFor(() =>
        expect(invoke).toHaveBeenCalledWith('extract_game_music', {
          gameId: GAME_ID,
          includeVoice: false,
        })
      );
    });

    // Known gap, described in docs/ENGINE_MODULES.md. The adapter supports
    // extraction, but with an empty shelf the page consults the static table and turns the
    // reader away. When the page reads the adapter's flags instead, this test should expect
    // the "Extract music" button.
    it('known gap: does not offer the first extraction, because the static table lacks the engine', async () => {
      serveShelf(engine, []);
      renderShelf();

      expect(await screen.findByRole('heading', { name: UNAVAILABLE })).toBeInTheDocument();
      expect(screen.queryByRole('button', { name: /Extract music/i })).not.toBeInTheDocument();
    });
  });

  it('offers the first extraction for an engine the static table lists', async () => {
    serveShelf('renpy', []);
    renderShelf();

    expect(await screen.findByRole('button', { name: /Extract music/i })).toBeInTheDocument();
    expect(screen.queryByText(UNAVAILABLE)).not.toBeInTheDocument();
  });
});

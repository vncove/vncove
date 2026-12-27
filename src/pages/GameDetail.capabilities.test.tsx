import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { GameDetail } from './GameDetail';
import { useLibraryStore } from '../stores/libraryStore';
import { MOCK_GAMES } from '../data/mockData';
import * as tauriHook from '../hooks/useTauri';
import type { CoreCapabilities, Game, SavesListing } from '../types';
// The catalog entry of the sample adapter in `src-tauri/tests/sample_adapter_contract.rs`.
// A Rust test asserts the adapter serializes to exactly this file.
import sampleCoreInfo from '../../src-tauri/tests/fixtures/sample_adapter_core_info.json';

vi.mock('@tauri-apps/api/event', () => ({
  listen: vi.fn().mockResolvedValue(() => {}),
}));

// The game page shows a control because the title's adapter set its capability flag, with no
// edit to the page. `GameDetail` is rendered as is.

/** What the sample adapter reports: the placeholder plus `music_extractor`. */
const SAMPLE_CAPS: CoreCapabilities = sampleCoreInfo.capabilities;
/** What an adapter that sets nothing reports (`CoreCapabilities::placeholder()` in Rust). */
const PLACEHOLDER_CAPS: CoreCapabilities = { ...SAMPLE_CAPS, music_extractor: false };

const GAME_ID = 'sample-1';

function sampleGame(engine: string): Game {
  const base = MOCK_GAMES.find((g) => g.engine === 'other')!;
  return { ...base, id: GAME_ID, title: 'Sample Story', engine: engine as Game['engine'] };
}

/** Serve one title whose saves listing carries the adapter's capability flags. */
function serveGame(engine: string, capabilities: CoreCapabilities) {
  const game = sampleGame(engine);
  useLibraryStore.setState({ games: [game], fetchGames: async () => {} });
  const listing: SavesListing = { slots: [], save_dirs: [], engine, capabilities, note: null };
  const invoke = async (command: string): Promise<unknown> => {
    if (command === 'get_game') return game;
    if (command === 'get_saves') return listing;
    if (command.startsWith('list_')) return [];
    return null;
  };
  return vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(invoke as typeof tauriHook.safeInvoke);
}

function renderDetail() {
  return render(
    <MemoryRouter initialEntries={[`/game/${GAME_ID}`]}>
      <Routes>
        <Route path="/game/:id" element={<GameDetail />} />
        <Route path="/game/:id/music" element={<p>Music Shelf route</p>} />
      </Routes>
    </MemoryRouter>
  );
}

/** Wait until the page has applied the capabilities from the saves listing. */
async function waitForCapabilities(invoke: ReturnType<typeof serveGame>) {
  await screen.findByRole('heading', { name: 'Sample Story' });
  await waitFor(() => expect(invoke).toHaveBeenCalledWith('get_saves', { gameId: GAME_ID }));
  await act(async () => {});
}

const toolsTab = () => screen.queryByRole('tab', { name: 'Reading Tools' });
const toolsPanel = () => screen.getByRole('region', { name: 'Reading tools' });
const openBuildTab = () => fireEvent.click(screen.getByRole('tab', { name: 'Game settings' }));

const AUTO_EXTRACT_MUSIC = 'Add new music to the Music Shelf when the game updates';
const KEEP_ART = 'Add new art to the Art Shelf when the game updates';

/** The label each Reading Tools row shows, by the flag that gates it. */
const TOOL_ROWS = {
  fonts_layer: 'Fonts',
  translate_batch: 'Translation',
  art_gallery: 'Art shelf',
  music_extractor: 'Music shelf',
} as const;

describe('GameDetail capability gating', () => {
  beforeEach(() => {
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
  });
  afterEach(() => {
    vi.restoreAllMocks();
  });

  // 'other' is the ID the sample adapter has to borrow today. 'sample' is an ID the frontend
  // has never heard of: no label, no entry in the static capability table.
  describe.each(['other', 'sample'])('for a title with engine ID "%s"', (engine) => {
    it('shows the Music Shelf control when the adapter sets music_extractor', async () => {
      const invoke = serveGame(engine, SAMPLE_CAPS);
      renderDetail();
      await waitForCapabilities(invoke);

      fireEvent.click(await screen.findByRole('tab', { name: 'Reading Tools' }));
      const panel = within(toolsPanel());
      expect(panel.getByText(TOOL_ROWS.music_extractor)).toBeInTheDocument();
      expect(panel.getByText('Not set up yet')).toBeInTheDocument();

      // Only the row for the flag that is set.
      expect(panel.queryByText(TOOL_ROWS.fonts_layer)).not.toBeInTheDocument();
      expect(panel.queryByText(TOOL_ROWS.translate_batch)).not.toBeInTheDocument();
      expect(panel.queryByText(TOOL_ROWS.art_gallery)).not.toBeInTheDocument();

      // The control leads to the Music Shelf.
      fireEvent.click(panel.getByRole('button', { name: 'Set up… Music Shelf for Sample Story' }));
      expect(await screen.findByText('Music Shelf route')).toBeInTheDocument();
    });

    it('shows the soundtrack option when the adapter sets music_extractor', async () => {
      const invoke = serveGame(engine, SAMPLE_CAPS);
      renderDetail();
      await waitForCapabilities(invoke);

      openBuildTab();
      expect(await screen.findByLabelText(AUTO_EXTRACT_MUSIC)).toBeInTheDocument();
      expect(screen.queryByLabelText(KEEP_ART)).not.toBeInTheDocument();
    });

    it('hides both when the adapter leaves the flag unset', async () => {
      const invoke = serveGame(engine, PLACEHOLDER_CAPS);
      renderDetail();
      await waitForCapabilities(invoke);

      expect(toolsTab()).not.toBeInTheDocument();
      openBuildTab();
      expect(screen.queryByLabelText(AUTO_EXTRACT_MUSIC)).not.toBeInTheDocument();
      expect(screen.queryByLabelText(KEEP_ART)).not.toBeInTheDocument();
    });
  });

  it('follows the adapter, not the engine ID, once the saves listing arrives', async () => {
    // The static table gives 'renpy' every reading tool. An adapter that reports none wins.
    const invoke = serveGame('renpy', PLACEHOLDER_CAPS);
    renderDetail();
    await waitForCapabilities(invoke);

    await waitFor(() => expect(toolsTab()).not.toBeInTheDocument());
    openBuildTab();
    expect(screen.queryByLabelText(AUTO_EXTRACT_MUSIC)).not.toBeInTheDocument();
  });

  it.each(Object.keys(TOOL_ROWS) as (keyof typeof TOOL_ROWS)[])(
    'shows only its own Reading Tools row when %s is the one flag set',
    async (flag) => {
      const invoke = serveGame('sample', { ...PLACEHOLDER_CAPS, [flag]: true });
      renderDetail();
      await waitForCapabilities(invoke);

      fireEvent.click(await screen.findByRole('tab', { name: 'Reading Tools' }));
      const panel = within(toolsPanel());
      for (const [rowFlag, label] of Object.entries(TOOL_ROWS)) {
        if (rowFlag === flag) expect(panel.getByText(label)).toBeInTheDocument();
        else expect(panel.queryByText(label)).not.toBeInTheDocument();
      }
    }
  );
});

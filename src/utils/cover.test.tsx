import { cleanup, render, screen } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { GameCard } from '../components/GameCard';
import { MOCK_GAMES } from '../data/mockData';
import { GameDetail } from '../pages/GameDetail';
import { spoilerLevels, useUiPrefsStore } from '../stores/uiPrefsStore';
import { isSaveScreenshot } from './cover';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

const id = '0f8fad5b-d9cb-469f-a165-70867728950e';
const screenshot = `/data/covers/${id}.png`;
const fromVndb = `/data/covers/${id}.jpg`;
const game = MOCK_GAMES[0];
const before = game.cover_image;

// Without a Tauri window, the detail page reads the mock data.
const w = window as unknown as { __TAURI_INTERNALS__?: unknown };
let internals: unknown;
beforeEach(() => {
  internals = w.__TAURI_INTERNALS__;
  delete w.__TAURI_INTERNALS__;
});
afterEach(() => {
  cleanup();
  game.cover_image = before;
  w.__TAURI_INTERNALS__ = internals;
});

const shows = (cover: string) => document.body.innerHTML.includes(cover);

test('only a cover that VNCove made from a save counts as a screenshot', () => {
  expect(isSaveScreenshot(screenshot)).toBe(true);
  expect(isSaveScreenshot(`C:\\data\\covers\\${id}.png`)).toBe(true);
  for (const other of [fromVndb, '/games/Paper Boat/game/images/covers/front.png', null, undefined])
    expect(isSaveScreenshot(other)).toBe(false);
});

test.each([
  ['Strict', false, false],
  ['Balanced', false, true],
  ['Light', true, true],
])('%s: a cover from a save shows only with save previews', async (level, save, vndb) => {
  useUiPrefsStore.setState({ spoilerAccess: spoilerLevels[level] });
  for (const [cover, visible] of [[screenshot, save], [fromVndb, vndb]] as const) {
    game.cover_image = cover;
    render(<MemoryRouter><GameCard game={game} /></MemoryRouter>);
    expect(shows(cover)).toBe(visible);
    cleanup();

    render(
      <MemoryRouter initialEntries={[`/game/${game.id}`]}>
        <Routes><Route path="/game/:id" element={<GameDetail />} /></Routes>
      </MemoryRouter>,
    );
    await screen.findByText('Your progress');
    expect(shows(cover)).toBe(visible);
    // Covers that the reader can reveal are only the normal ones.
    expect(Boolean(screen.queryByRole('button', { name: 'Reveal cover art' }))).toBe(cover === fromVndb && !vndb);
    cleanup();
  }
});

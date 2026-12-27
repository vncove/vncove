import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { expect, test, vi } from 'vitest';
import { MOCK_GAMES, MOCK_SAVES } from '../data/mockData';
import { GameCard } from './GameCard';

vi.mock('../hooks/useTauri', async (load) => ({
  ...await load<typeof import('../hooks/useTauri')>(),
  safeInvoke: async () => ({ slots: [{ ...MOCK_SAVES[0], load_slot_id: '1-1', is_backup: false }] }),
}));

test('featured actions identify the title when several cards can resume', async () => {
  render(<MemoryRouter>{['One', 'Two'].map(title =>
    <GameCard key={title} featured game={{ ...MOCK_GAMES[0], id: title, title }} />
  )}</MemoryRouter>);
  for (const title of ['One', 'Two']) {
    expect(await screen.findByRole('button', { name: 'Continue ' + title })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Main menu for ' + title })).toBeInTheDocument();
  }
});

test('Download is offered only for a title with an address to download from', () => {
  const game = { ...MOCK_GAMES[0], title: 'Paper Boat', missing_build: true };
  const { rerender } = render(<MemoryRouter><GameCard featured game={{ ...game, itch_url: null }} /></MemoryRouter>);
  expect(screen.queryByRole('button', { name: 'Download Paper Boat' })).toBeNull();
  expect(screen.getAllByRole('button', { name: 'Open Paper Boat' }).length).toBeGreaterThan(0);
  rerender(<MemoryRouter><GameCard featured game={{ ...game, itch_url: 'https://example.itch.io/paper-boat' }} /></MemoryRouter>);
  expect(screen.getAllByRole('button', { name: 'Download Paper Boat' }).length).toBeGreaterThan(0);
});

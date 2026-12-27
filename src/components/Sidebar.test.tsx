import { act, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { expect, test } from 'vitest';
import { MOCK_GAMES } from '../data/mockData';
import { useLibraryStore } from '../stores/libraryStore';
import { Sidebar } from './Sidebar';

test('counts one title as one title', () => {
  const show = (games: typeof MOCK_GAMES) => act(() => useLibraryStore.setState({ games, fetchGames: async () => {} }));
  show(MOCK_GAMES.slice(0, 1));
  render(<MemoryRouter><Sidebar /></MemoryRouter>);
  expect(screen.getByTitle(/^1 title · /)).toHaveTextContent('1title');
  show(MOCK_GAMES.slice(0, 2));
  expect(screen.getByTitle(/^2 titles · /)).toHaveTextContent('2titles');
});

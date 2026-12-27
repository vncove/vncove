import { expect, it } from 'vitest';
import { matchesFilters, type ShelfFilters } from '../utils/libraryFilter';
import { workLabel, type WorkStatus } from '../utils/statusCopy';
import { MOCK_GAMES } from '../data/mockData';

const filters: ShelfFilters = {
  searchQuery: '', statusFilter: 'all', engineFilter: 'all', workStatusFilter: 'unknown',
  tagFilters: [], ratingFilter: 'all', hasUpdateOnly: false, unlinkedOnly: false,
  listGameIds: null, updateIds: new Set(),
};

it('filters the library to titles whose development status is not set', () => {
  expect(matchesFilters({ ...MOCK_GAMES[0], dev_status: 'unknown' }, filters)).toBe(true);
  expect(matchesFilters({ ...MOCK_GAMES[0], dev_status: 'completed' }, filters)).toBe(false);
});

it('labels a missing status as not set', () => {
  for (const mode of ['chip', 'form'] as const) {
    expect(workLabel(undefined as unknown as WorkStatus, mode)).toBe('Not set');
  }
});

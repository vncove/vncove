import { describe, it, expect, vi } from 'vitest';
import { safeInvoke } from '../hooks/useTauri';
import { normalizeGame, useLibraryStore } from './libraryStore';

vi.mock('../hooks/useTauri', () => ({ isTauri: () => true, safeInvoke: vi.fn() }));

describe('fetchGames', () => {
  it('shows titles that share a name, and each only once', async () => {
    const games = [
      { id: 'new', title: 'Paper Lantern' },
      { id: 'read', title: ' paper lantern', play_time_secs: 480 },
      { id: 'read', title: ' paper lantern', play_time_secs: 480 },
    ];
    vi.mocked(safeInvoke).mockImplementation(async (cmd) => (cmd === 'get_all_games' ? games : []));
    await useLibraryStore.getState().fetchGames();
    expect(useLibraryStore.getState().games.map((g) => g.id)).toEqual(['new', 'read']);
  });
});

describe('normalizeGame', () => {
  it('keeps route tracking mode and the length and progress settings', () => {
    const g = normalizeGame({
      id: 'g1',
      title: 'Paths Not Taken',
      route_tracking_mode: 'romance',
      length_override_minutes: 720,
      script_length_minutes: 2240,
      script_word_count: 403197,
      progress_offset_minutes: 630,
    });
    expect(g.route_tracking_mode).toBe('romance');
    expect(g.length_override_minutes).toBe(720);
    expect(g.script_length_minutes).toBe(2240);
    expect(g.script_word_count).toBe(403197);
    expect(g.progress_offset_minutes).toBe(630);
  });

  it('defaults them to null when the backend omits them', () => {
    const g = normalizeGame({ id: 'g2' });
    expect(g.route_tracking_mode).toBeNull();
    expect(g.length_override_minutes).toBeNull();
    expect(g.progress_offset_minutes).toBeNull();
  });
});

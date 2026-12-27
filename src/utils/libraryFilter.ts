import type { Game } from '../types';

export type SortField =
  | 'title'
  | 'last_played'
  | 'date_added'
  | 'rating'
  | 'play_time'
  | 'developer';

export type RatingFilter = 'all' | 'rated' | 'unrated' | '3' | '4' | '5';

export interface ShelfFilters {
  searchQuery: string;
  statusFilter: string;
  engineFilter: string;
  workStatusFilter: string;
  tagFilters: string[];
  ratingFilter: RatingFilter;
  hasUpdateOnly: boolean;
  unlinkedOnly: boolean;
  /** When set, only games in this custom list. */
  listGameIds: string[] | null;
  updateIds: Set<string>;
}

function pathBasename(p: string): string {
  const parts = p.replace(/\\/g, '/').split('/');
  return parts[parts.length - 1] || p;
}

export function matchesSearch(game: Game, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  if (game.title.toLowerCase().includes(q)) return true;
  if ((game.developer || '').toLowerCase().includes(q)) return true;
  if ((game.notes || '').toLowerCase().includes(q)) return true;
  if ((game.version || '').toLowerCase().includes(q)) return true;
  if ((game.vndb_id || '').toLowerCase().includes(q)) return true;
  if (pathBasename(game.path || '').toLowerCase().includes(q)) return true;
  if ((game.tags || []).some((t) => t.toLowerCase().includes(q))) return true;
  return false;
}

export function matchesFilters(game: Game, f: ShelfFilters): boolean {
  if (!matchesSearch(game, f.searchQuery)) return false;
  if (f.statusFilter !== 'all' && game.status !== f.statusFilter) return false;
  if (f.engineFilter !== 'all' && game.engine !== f.engineFilter) return false;
  if (f.workStatusFilter !== 'all' && game.dev_status !== f.workStatusFilter) return false;
  if (f.tagFilters.length > 0) {
    const tags = game.tags || [];
    const hit = f.tagFilters.some((t) => tags.includes(t));
    if (!hit) return false;
  }
  if (f.ratingFilter === 'rated' && game.rating == null) return false;
  if (f.ratingFilter === 'unrated' && game.rating != null) return false;
  if (f.ratingFilter === '3' || f.ratingFilter === '4' || f.ratingFilter === '5') {
    const min = Number(f.ratingFilter);
    if ((game.rating ?? 0) < min) return false;
  }
  if (f.hasUpdateOnly && !f.updateIds.has(game.id)) return false;
  if (f.unlinkedOnly && game.vndb_id) return false;
  if (f.listGameIds != null && !f.listGameIds.includes(game.id)) return false;
  return true;
}

export function sortGames(
  games: Game[],
  sortBy: SortField,
  sortOrder: 'asc' | 'desc'
): Game[] {
  const sorted = [...games].sort((a, b) => {
    let comparison = 0;
    switch (sortBy) {
      case 'title':
        comparison = a.title.localeCompare(b.title);
        break;
      case 'developer':
        comparison = (a.developer || '').localeCompare(b.developer || '');
        break;
      case 'rating':
        comparison = (a.rating || 0) - (b.rating || 0);
        break;
      case 'play_time':
        comparison = (a.play_time_secs || 0) - (b.play_time_secs || 0);
        break;
      case 'date_added':
        comparison =
          new Date(a.date_added || 0).getTime() - new Date(b.date_added || 0).getTime();
        break;
      case 'last_played':
        comparison =
          (a.last_played ? new Date(a.last_played).getTime() : 0) -
          (b.last_played ? new Date(b.last_played).getTime() : 0);
        break;
    }
    return sortOrder === 'asc' ? comparison : -comparison;
  });
  return sorted;
}

export function collectPopularTags(games: Game[], limit = 24): { tag: string; count: number }[] {
  const counts = new Map<string, number>();
  for (const g of games) {
    for (const t of g.tags || []) {
      counts.set(t, (counts.get(t) || 0) + 1);
    }
  }
  return [...counts.entries()]
    .map(([tag, count]) => ({ tag, count }))
    .sort((a, b) => b.count - a.count || a.tag.localeCompare(b.tag))
    .slice(0, limit);
}

export function formatLastPlayed(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const now = Date.now();
  const diff = now - d.getTime();
  const day = 86400000;
  if (diff < day) return 'Today';
  if (diff < 2 * day) return 'Yesterday';
  if (diff < 14 * day) return `${Math.floor(diff / day)}d ago`;
  return d.toLocaleDateString(undefined, { month: 'short', day: 'numeric', year: 'numeric' });
}

/** A date and time without seconds, in the reader's own format. */
export function formatDateTime(iso: string): string {
  return new Date(iso).toLocaleString(undefined, { dateStyle: 'medium', timeStyle: 'short' });
}

/** Compact play-time for cards and meta (e.g. "6h 30m", "45m", "—"). */
export function formatPlayTime(secs: number | null | undefined): string {
  const total = Math.max(0, Math.floor(secs ?? 0));
  if (total === 0) return '—';
  // Match the journal, which shows short sessions in seconds.
  if (total < 60) return `${total}s`;
  const hours = Math.floor(total / 3600);
  const mins = Math.floor((total % 3600) / 60);
  if (hours > 0 && mins > 0) return `${hours}h ${mins}m`;
  if (hours > 0) return `${hours}h`;
  return `${mins}m`;
}

export function formatCheckTime(iso: string | null | undefined): string | null {
  if (!iso) return null;
  try {
    const d = new Date(iso);
    if (Number.isNaN(d.getTime())) return null;
    return d.toLocaleString(undefined, {
      month: 'short',
      day: 'numeric',
      hour: 'numeric',
      minute: '2-digit',
    });
  } catch {
    return null;
  }
}

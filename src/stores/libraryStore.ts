import { create } from 'zustand';
import { DetectedUpdate, Game, UpdateGame } from '../types';
import { safeInvoke } from '../hooks/useTauri';
import { formatError } from '../utils/paths';
import type { RatingFilter } from '../utils/libraryFilter';

export type DeleteMode = 'game' | 'all';

interface LibraryState {
  games: Game[];
  searchQuery: string;
  statusFilter: string;
  engineFilter: string;
  workStatusFilter: string;
  tagFilters: string[];
  ratingFilter: RatingFilter;
  hasUpdateOnly: boolean;
  unlinkedOnly: boolean;
  /** Active custom list filter (null = all titles). */
  activeListId: string | null;
  libraryPath: string;
  loading: boolean;
  error: string | null;
  /** Game IDs with a pending remote update. */
  pendingUpdateIds: string[];

  fetchGames: () => Promise<void>;
  fetchPendingUpdates: () => Promise<void>;
  /** Show a cover that was still loading when the title was linked to VNDB. */
  showCover: (game: Pick<Game, 'id' | 'cover_image'>) => void;
  updateGame: (game: UpdateGame) => Promise<Game | null>;
  deleteGame: (id: string, deleteMode?: DeleteMode) => Promise<void>;
  clearError: () => void;

  setSearchQuery: (query: string) => void;
  setStatusFilter: (status: string) => void;
  setEngineFilter: (engine: string) => void;
  setWorkStatusFilter: (status: string) => void;
  setTagFilters: (tags: string[]) => void;
  toggleTagFilter: (tag: string) => void;
  setRatingFilter: (r: RatingFilter) => void;
  setHasUpdateOnly: (v: boolean) => void;
  setUnlinkedOnly: (v: boolean) => void;
  setActiveListId: (id: string | null) => void;
  clearFilters: () => void;

  setLibraryPath: (path: string) => Promise<void>;
  fetchLibraryPath: () => Promise<void>;
}

export function normalizeGame(raw: any): Game {
  return {
    id: raw.id,
    title: raw.title ?? 'Untitled',
    engine: raw.engine ?? 'other',
    path: raw.path ?? '',
    cover_image: raw.cover_image ?? null,
    vndb_id: raw.vndb_id ?? null,
    status: raw.status ?? 'unread',
    dev_status: raw.dev_status ?? 'unknown',
    rating: raw.rating ?? null,
    notes: raw.notes ?? null,
    date_added: raw.date_added ?? new Date().toISOString(),
    last_played: raw.last_played ?? null,
    play_time_secs: raw.play_time_secs ?? raw.playtime_seconds ?? 0,
    version: raw.version ?? null,
    itch_url: raw.itch_url ?? null,
    patreon_url: raw.patreon_url ?? null,
    last_update_check_at: raw.last_update_check_at ?? null,
    vndb_rating: raw.vndb_rating ?? null,
    vndb_description: raw.vndb_description ?? null,
    developer: raw.developer ?? null,
    publishers: raw.publishers ?? null,
    vndb_length: raw.vndb_length ?? null,
    vndb_relations: raw.vndb_relations ?? null,
    sandboxed: Boolean(raw.sandboxed),
    managed_install: Boolean(raw.managed_install),
    missing_build: Boolean(raw.missing_build),
    block_network: Boolean(raw.block_network),
    pinned_runtime: raw.pinned_runtime ?? raw.renpy_sdk ?? null,
    override_annoyances: Boolean(raw.override_annoyances),
    a11y_tts: Boolean(raw.a11y_tts),
    a11y_fonts: Boolean(raw.a11y_fonts),
    a11y_translate: Boolean(raw.a11y_translate),
    auto_extract_art: Boolean(raw.auto_extract_art),
    auto_extract_music: Boolean(raw.auto_extract_music),
    tweaks: raw.tweaks ?? null,
    keep_old_versions: raw.keep_old_versions ?? 'ask',
    route_tracking_mode: raw.route_tracking_mode ?? null,
    route_spoiler_policy: raw.route_spoiler_policy ?? null,
    length_override_minutes: raw.length_override_minutes ?? null,
    progress_offset_minutes: raw.progress_offset_minutes ?? null,
    script_length_minutes: raw.script_length_minutes ?? null,
    script_word_count: raw.script_word_count ?? null,
    tags: Array.isArray(raw.tags) ? raw.tags : [],
  };
}

export const useLibraryStore = create<LibraryState>((set, get) => ({
  games: [],
  searchQuery: '',
  statusFilter: 'all',
  engineFilter: 'all',
  workStatusFilter: 'all',
  tagFilters: [],
  ratingFilter: 'all',
  hasUpdateOnly: false,
  unlinkedOnly: false,
  activeListId: null,
  libraryPath: '',
  loading: false,
  error: null,
  pendingUpdateIds: [],

  clearError: () => set({ error: null }),

  showCover: ({ id, cover_image }) =>
    set({ games: get().games.map((g) => (g.id === id ? { ...g, cover_image } : g)) }),

  fetchPendingUpdates: async () => {
    try {
      const list = await safeInvoke<DetectedUpdate[]>('get_pending_updates');
      const games = get().games;
      const gameMap = new Map(games.map((g) => [g.id, g]));
      const valid = (list || []).filter((u) => {
        if (!u.version || u.version === '5.744.266' || u.version.includes('.744.266')) {
          return false;
        }
        const g = gameMap.get(u.game_id);
        if (g && (!g.version || !g.version.trim())) {
          return false;
        }
        return true;
      });
      const ids = Array.from(new Set(valid.map((u) => u.game_id)));
      set({ pendingUpdateIds: ids });
    } catch {
      set({ pendingUpdateIds: [] });
    }
  },

  fetchGames: async () => {
    const hadGames = get().games.length > 0;
    set({ loading: !hadGames, error: null });
    try {
      const games = await safeInvoke<Game[]>('get_all_games');
      const normalized = (games || []).map(normalizeGame);
      const seenIds = new Set<string>();
      const uniqueGames: Game[] = [];
      for (const g of normalized) {
        if (!g.id || seenIds.has(g.id)) continue;
        seenIds.add(g.id);
        uniqueGames.push(g);
      }
      set({
        games: uniqueGames,
        loading: false,
      });
      void get().fetchPendingUpdates();
    } catch (e) {
      console.error('Failed to fetch games', e);
      set({ loading: false, error: formatError(e) });
    }
  },

  updateGame: async (gameUpdate: UpdateGame) => {
    set({ error: null });
    try {
      const updatedGame = await safeInvoke<Game>('update_game', { game: gameUpdate });
      if (updatedGame) {
        const g = normalizeGame(updatedGame);
        set((state) => ({
          games: state.games.map((x) => (x.id === g.id ? g : x)),
        }));
        return g;
      }
      return null;
    } catch (e) {
      console.error('Failed to update game', e);
      set({ error: formatError(e) });
      return null;
    }
  },

  deleteGame: async (id: string, deleteMode: DeleteMode = 'game') => {
    set({ error: null });
    try {
      await safeInvoke('delete_game', { id, deleteMode });
      set((state) => ({
        games: state.games.filter((g) => g.id !== id),
      }));
    } catch (e) {
      console.error('Failed to delete game', e);
      set({ error: formatError(e) });
      throw e instanceof Error ? e : new Error(formatError(e));
    }
  },

  setSearchQuery: (query) => set({ searchQuery: query }),
  setStatusFilter: (status) => set({ statusFilter: status }),
  setEngineFilter: (engine) => set({ engineFilter: engine }),
  setWorkStatusFilter: (workStatusFilter) => set({ workStatusFilter }),
  setTagFilters: (tagFilters) => set({ tagFilters }),
  toggleTagFilter: (tag) =>
    set((state) => {
      const has = state.tagFilters.includes(tag);
      return {
        tagFilters: has
          ? state.tagFilters.filter((t) => t !== tag)
          : [...state.tagFilters, tag],
      };
    }),
  setRatingFilter: (ratingFilter) => set({ ratingFilter }),
  setHasUpdateOnly: (hasUpdateOnly) => set({ hasUpdateOnly }),
  setUnlinkedOnly: (unlinkedOnly) => set({ unlinkedOnly }),
  setActiveListId: (activeListId) => set({ activeListId }),
  /** Clears search/filters only — keeps the active collection selection. */
  clearFilters: () =>
    set({
      searchQuery: '',
      statusFilter: 'all',
      engineFilter: 'all',
      workStatusFilter: 'all',
      tagFilters: [],
      ratingFilter: 'all',
      hasUpdateOnly: false,
      unlinkedOnly: false,
    }),

  fetchLibraryPath: async () => {
    try {
      const path = await safeInvoke<string | null>('get_library_path');
      if (path) set({ libraryPath: path });
    } catch (e) {
      console.error('Failed to fetch library path', e);
      set({ error: formatError(e) });
    }
  },

  setLibraryPath: async (path: string) => {
    set({ error: null });
    try {
      await safeInvoke('set_library_path', { path });
      set({ libraryPath: path });
    } catch (e) {
      console.error('Failed to set library path', e);
      set({ error: formatError(e) });
    }
  },
}));

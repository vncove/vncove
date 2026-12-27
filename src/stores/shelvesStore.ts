import { create } from 'zustand';
import { safeInvoke, isTauri } from '../hooks/useTauri';
import { formatError } from '../utils/paths';

export interface ShelfList {
  id: string;
  name: string;
  position: number;
  created_at: string;
  game_ids: string[];
}

interface ShelvesState {
  lists: ShelfList[];
  loading: boolean;
  error: string | null;
  fetchLists: () => Promise<void>;
  createList: (name: string) => Promise<ShelfList | null>;
  renameList: (id: string, name: string) => Promise<void>;
  deleteList: (id: string) => Promise<void>;
  addGamesToList: (listId: string, gameIds: string[]) => Promise<void>;
  removeGamesFromList: (listId: string, gameIds: string[]) => Promise<void>;
}

function normalizeList(raw: any): ShelfList {
  return {
    id: raw.id,
    name: raw.name ?? 'Untitled',
    position: raw.position ?? 0,
    created_at: raw.created_at ?? new Date().toISOString(),
    game_ids: Array.isArray(raw.game_ids)
      ? raw.game_ids
      : Array.isArray(raw.gameIds)
        ? raw.gameIds
        : [],
  };
}

export const useShelvesStore = create<ShelvesState>((set, get) => ({
  lists: [],
  loading: false,
  error: null,

  fetchLists: async () => {
    set({ loading: true, error: null });
    try {
      const lists = await safeInvoke<ShelfList[]>('get_shelf_lists');
      set({
        lists: (lists || []).map(normalizeList),
        loading: false,
        error: null,
      });
    } catch (e) {
      console.error('Failed to fetch collections', e);
      set({ loading: false, error: formatError(e), lists: isTauri() ? [] : get().lists });
    }
  },

  createList: async (name: string) => {
    try {
      const list = await safeInvoke<ShelfList>('create_shelf_list', { name: name.trim() });
      if (list) {
        const n = normalizeList(list);
        set((s) => ({
          lists: s.lists.some((x) => x.id === n.id) ? s.lists : [...s.lists, n],
          error: null,
        }));
        return n;
      }
      return null;
    } catch (e) {
      console.error('Failed to create collection', e);
      set({ error: formatError(e) });
      return null;
    }
  },

  renameList: async (id, name) => {
    try {
      const list = await safeInvoke<ShelfList>('rename_shelf_list', {
        id,
        name: name.trim(),
      });
      if (list) {
        const n = normalizeList(list);
        set((s) => ({ lists: s.lists.map((l) => (l.id === id ? n : l)), error: null }));
      }
    } catch (e) {
      set({ error: formatError(e) });
    }
  },

  deleteList: async (id) => {
    try {
      await safeInvoke('delete_shelf_list', { id });
      set((s) => ({ lists: s.lists.filter((l) => l.id !== id), error: null }));
    } catch (e) {
      set({ error: formatError(e) });
      throw e;
    }
  },

  addGamesToList: async (listId, gameIds) => {
    try {
      // Send both casings — Tauri converts; mocks read either
      const list = await safeInvoke<ShelfList>('add_games_to_shelf_list', {
        listId,
        list_id: listId,
        gameIds,
        game_ids: gameIds,
      });
      if (list) {
        const n = normalizeList(list);
        set((s) => ({
          lists: s.lists.map((l) => (l.id === listId ? n : l)),
          error: null,
        }));
      } else {
        await get().fetchLists();
      }
    } catch (e) {
      console.error('Failed to add to collection', e);
      set({ error: formatError(e) });
      throw e instanceof Error ? e : new Error(formatError(e));
    }
  },

  removeGamesFromList: async (listId, gameIds) => {
    try {
      const list = await safeInvoke<ShelfList>('remove_games_from_shelf_list', {
        listId,
        list_id: listId,
        gameIds,
        game_ids: gameIds,
      });
      if (list) {
        const n = normalizeList(list);
        set((s) => ({
          lists: s.lists.map((l) => (l.id === listId ? n : l)),
          error: null,
        }));
      } else {
        await get().fetchLists();
      }
    } catch (e) {
      console.error('Failed to remove from collection', e);
      set({ error: formatError(e) });
      throw e instanceof Error ? e : new Error(formatError(e));
    }
  },
}));

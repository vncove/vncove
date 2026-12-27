import { create } from 'zustand';

export type CollectionEditorSession =
  | { kind: 'create'; preselectIds?: string[] }
  | { kind: 'manage'; listId: string }
  | { kind: 'assign'; gameId: string };

interface CollectionEditorState {
  session: CollectionEditorSession | null;
  openCreate: (preselectIds?: string[]) => void;
  openManage: (listId: string) => void;
  openAssign: (gameId: string) => void;
  close: () => void;
}

export const useCollectionEditorStore = create<CollectionEditorState>((set) => ({
  session: null,
  openCreate: (preselectIds) =>
    set({ session: { kind: 'create', preselectIds: preselectIds ?? [] } }),
  openManage: (listId) => set({ session: { kind: 'manage', listId } }),
  openAssign: (gameId) => set({ session: { kind: 'assign', gameId } }),
  close: () => set({ session: null }),
}));

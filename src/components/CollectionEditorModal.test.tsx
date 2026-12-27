import { afterEach, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MOCK_GAMES } from '../data/mockData';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { useLibraryStore } from '../stores/libraryStore';
import { CollectionEditorModal } from './CollectionEditorModal';

afterEach(() => {
  useCollectionEditorStore.getState().close();
});

it('names the new collection field when assigning a game to a collection', () => {
  useLibraryStore.setState({ games: MOCK_GAMES });
  useCollectionEditorStore.getState().openAssign(MOCK_GAMES[0].id);

  render(<CollectionEditorModal />);

  expect(screen.getByRole('textbox', { name: 'New collection name' })).toBeInTheDocument();
});

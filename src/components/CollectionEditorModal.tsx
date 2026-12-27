import { useEffect, useMemo, useState } from 'react';
import { ModalDialog } from './ModalDialog';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { useLibraryStore } from '../stores/libraryStore';
import { useShelvesStore } from '../stores/shelvesStore';
import { useCoverUrl } from '../utils/cover';
import { showToast } from '../utils/toast';
import './CollectionEditorModal.css';

function sortByTitle(a: { title: string }, b: { title: string }) {
  return a.title.localeCompare(b.title, undefined, { sensitivity: 'base' });
}

export function CollectionEditorModal() {
  const coverFor = useCoverUrl();
  const session = useCollectionEditorStore((s) => s.session);
  const close = useCollectionEditorStore((s) => s.close);
  const games = useLibraryStore((s) => s.games);
  const setActiveListId = useLibraryStore((s) => s.setActiveListId);
  const lists = useShelvesStore((s) => s.lists);
  const createList = useShelvesStore((s) => s.createList);
  const addGamesToList = useShelvesStore((s) => s.addGamesToList);
  const removeGamesFromList = useShelvesStore((s) => s.removeGamesFromList);

  const [name, setName] = useState('');
  const [query, setQuery] = useState('');
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [newAssignName, setNewAssignName] = useState('');

  const isOpen = session != null;
  const manageList =
    session?.kind === 'manage'
      ? lists.find((l) => l.id === session.listId) ?? null
      : null;
  const assignGame =
    session?.kind === 'assign'
      ? games.find((g) => g.id === session.gameId) ?? null
      : null;

  useEffect(() => {
    if (!session) return;
    setError(null);
    setQuery('');
    setBusy(false);
    setNewAssignName('');
    if (session.kind === 'create') {
      setName('');
      setSelected(new Set(session.preselectIds ?? []));
    } else if (session.kind === 'manage') {
      const list = useShelvesStore.getState().lists.find((l) => l.id === session.listId);
      setName(list?.name ?? '');
      setSelected(new Set(list?.game_ids ?? []));
    } else {
      setName('');
      setSelected(new Set());
    }
  }, [session]);

  const filteredGames = useMemo(() => {
    const q = query.trim().toLowerCase();
    const list = [...games].sort(sortByTitle);
    if (!q) return list;
    return list.filter(
      (g) =>
        g.title.toLowerCase().includes(q) ||
        (g.developer || '').toLowerCase().includes(q)
    );
  }, [games, query]);

  const toggle = (id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectVisible = () => {
    setSelected((prev) => {
      const next = new Set(prev);
      for (const g of filteredGames) next.add(g.id);
      return next;
    });
  };

  const clearVisible = () => {
    setSelected((prev) => {
      const next = new Set(prev);
      for (const g of filteredGames) next.delete(g.id);
      return next;
    });
  };

  const handleClose = () => {
    if (busy) return;
    close();
  };

  const submitCreateOrManage = async () => {
    if (!session || session.kind === 'assign') return;
    const trimmed = name.trim();
    if (!trimmed) {
      setError('Give the collection a name.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      if (session.kind === 'create') {
        const list = await createList(trimmed);
        if (!list) throw new Error('Could not create collection');
        const ids = [...selected];
        if (ids.length > 0) await addGamesToList(list.id, ids);
        setActiveListId(list.id);
        showToast(
          ids.length
            ? `“${list.name}” created with ${ids.length} title${ids.length === 1 ? '' : 's'}`
            : `“${list.name}” created`,
          'success'
        );
        close();
        return;
      }

      // manage
      if (!manageList) throw new Error('Collection not found');
      if (trimmed !== manageList.name) {
        await useShelvesStore.getState().renameList(manageList.id, trimmed);
      }
      const current = new Set(manageList.game_ids);
      const toAdd = [...selected].filter((id) => !current.has(id));
      const toRemove = manageList.game_ids.filter((id) => !selected.has(id));
      if (toAdd.length) await addGamesToList(manageList.id, toAdd);
      if (toRemove.length) await removeGamesFromList(manageList.id, toRemove);
      setActiveListId(manageList.id);
      showToast(`Updated “${trimmed}”`, 'success');
      close();
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Something went wrong');
    } finally {
      setBusy(false);
    }
  };

  const toggleAssign = async (listId: string, on: boolean) => {
    if (!session || session.kind !== 'assign') return;
    setBusy(true);
    setError(null);
    try {
      const list = lists.find((l) => l.id === listId);
      if (!list) return;
      if (on) {
        await addGamesToList(listId, [session.gameId]);
        showToast(`Added to “${list.name}”`, 'success');
      } else {
        await removeGamesFromList(listId, [session.gameId]);
        showToast(`Removed from “${list.name}”`, 'info');
      }
    } catch {
      setError('Could not update collection');
    } finally {
      setBusy(false);
    }
  };

  const createAndAssign = async () => {
    if (!session || session.kind !== 'assign') return;
    const trimmed = newAssignName.trim();
    if (!trimmed) {
      setError('Give the new collection a name.');
      return;
    }
    setBusy(true);
    setError(null);
    try {
      const list = await createList(trimmed);
      if (!list) throw new Error('Could not create collection');
      await addGamesToList(list.id, [session.gameId]);
      setNewAssignName('');
      showToast(`Added to “${list.name}”`, 'success');
    } catch (e) {
      setError(e instanceof Error ? e.message : 'Could not create collection');
    } finally {
      setBusy(false);
    }
  };

  if (!isOpen || !session) return null;

  if (session.kind === 'assign') {
    const title = assignGame ? `Collections` : 'Collections';
    const subtitle = assignGame
      ? `Add “${assignGame.title}” to any collection`
      : 'Add this title to collections';
    return (
      <ModalDialog
        isOpen
        title={title}
        subtitle={subtitle}
        onClose={handleClose}
        busy={busy}
        className="collection-editor-modal"
      >
        {error && <p className="modal-error">{error}</p>}
        <div className="collection-assign-list" role="list">
          {lists.length === 0 && (
            <p className="collection-editor-empty">No collections yet. Create one below.</p>
          )}
          {lists.map((l) => {
            const on = l.game_ids.includes(session.gameId);
            return (
              <label key={l.id} className="collection-assign-row" role="listitem">
                <input
                  type="checkbox"
                  checked={on}
                  disabled={busy}
                  onChange={(e) => void toggleAssign(l.id, e.target.checked)}
                />
                <span className="collection-assign-name">{l.name}</span>
                <span className="collection-assign-n">{l.game_ids.length}</span>
              </label>
            );
          })}
        </div>
        <div className="collection-assign-new">
          <input
            type="text"
            value={newAssignName}
            onChange={(e) => setNewAssignName(e.target.value)}
            placeholder="New collection name"
            aria-label="New collection name"
            disabled={busy}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void createAndAssign();
              }
            }}
          />
          <button
            type="button"
            className="btn-secondary"
            disabled={busy || !newAssignName.trim()}
            onClick={() => void createAndAssign()}
          >
            Create &amp; add
          </button>
        </div>
        <div className="collection-editor-foot">
          <button type="button" className="btn-primary" onClick={handleClose} disabled={busy}>
            Done
          </button>
        </div>
      </ModalDialog>
    );
  }

  const heading =
    session.kind === 'create'
      ? 'New collection'
      : manageList
        ? `Edit “${manageList.name}”`
        : 'Edit collection';
  const subtitle =
    session.kind === 'create'
      ? 'Name it, then choose which titles belong in it.'
      : 'Update the name and which titles are included.';

  return (
    <ModalDialog
      isOpen
      title={heading}
      subtitle={subtitle}
      onClose={handleClose}
      busy={busy}
      className="collection-editor-modal"
    >
      {error && <p className="modal-error">{error}</p>}

      <label className="collection-editor-field">
        <span>Name</span>
        <input
          type="text"
          value={name}
          onChange={(e) => setName(e.target.value)}
          placeholder="e.g. To play, Favorites…"
          disabled={busy}
          autoComplete="off"
        />
      </label>

      <div className="collection-editor-pick-head">
        <label className="collection-editor-search">
          <span className="sr-only">Search titles</span>
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search titles…"
            disabled={busy}
          />
        </label>
        <div className="collection-editor-pick-actions">
          <button type="button" className="btn-outline" onClick={selectVisible} disabled={busy}>
            Select shown
          </button>
          <button type="button" className="btn-outline" onClick={clearVisible} disabled={busy}>
            Clear shown
          </button>
        </div>
      </div>

      <p className="collection-editor-count" aria-live="polite">
        {selected.size} selected
        {games.length > 0 ? ` · ${games.length} in library` : ''}
      </p>

      <div className="collection-pick-list" role="list">
        {filteredGames.length === 0 ? (
          <p className="collection-editor-empty">
            {games.length === 0
              ? 'Your library is empty. Add titles first, or create an empty collection.'
              : 'No titles match that search.'}
          </p>
        ) : (
          filteredGames.map((g) => {
            const cover = coverFor(g.cover_image);
            const on = selected.has(g.id);
            return (
              <label
                key={g.id}
                className={`collection-pick-row${on ? ' is-on' : ''}`}
                role="listitem"
              >
                <input
                  type="checkbox"
                  checked={on}
                  disabled={busy}
                  onChange={() => toggle(g.id)}
                />
                <span className="collection-pick-thumb" aria-hidden>
                  {cover ? (
                    <img src={cover} alt="" />
                  ) : (
                    <span>{(g.title?.[0] || '?').toUpperCase()}</span>
                  )}
                </span>
                <span className="collection-pick-meta">
                  <span className="collection-pick-title">{g.title}</span>
                  {g.developer && (
                    <span className="collection-pick-dev">{g.developer}</span>
                  )}
                </span>
              </label>
            );
          })
        )}
      </div>

      <div className="collection-editor-foot">
        <button type="button" className="btn-outline" onClick={handleClose} disabled={busy}>
          Cancel
        </button>
        <button
          type="button"
          className="btn-primary"
          onClick={() => void submitCreateOrManage()}
          disabled={busy}
        >
          {busy
            ? 'Saving…'
            : session.kind === 'create'
              ? selected.size
                ? `Create with ${selected.size}`
                : 'Create empty'
              : 'Save'}
        </button>
      </div>
    </ModalDialog>
  );
}

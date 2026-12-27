import { getCloudSync, SYNC_WARNING, useCloudSync } from '../utils/cloudSync';
import { useEffect, useState } from 'react';
import { NavLink, useLocation, useNavigate } from 'react-router-dom';
import { useLibraryStore } from '../stores/libraryStore';
import { useShelvesStore, type ShelfList } from '../stores/shelvesStore';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { ContextMenu, type ContextMenuItem } from './ContextMenu';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { formatError } from '../utils/paths';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useReadingHabitsStore } from '../stores/readingHabitsStore';
import { useLaunchStore } from '../stores/launchStore';
import { IconBook, IconCloud, IconHelpCircle, IconPlus, IconSettings, IconClock, IconFlame } from './Icons';
import './Sidebar.css';

export function Sidebar() {
  const games = useLibraryStore((state) => state.games);
  const activeListId = useLibraryStore((s) => s.activeListId);
  const setActiveListId = useLibraryStore((s) => s.setActiveListId);
  const lists = useShelvesStore((s) => s.lists);
  const fetchLists = useShelvesStore((s) => s.fetchLists);
  const deleteList = useShelvesStore((s) => s.deleteList);
  const openCreate = useCollectionEditorStore((s) => s.openCreate);
  const openManage = useCollectionEditorStore((s) => s.openManage);

  const total = games.length;
  const reading = games.filter((g) => g.status === 'reading').length;
  const streakDays = useReadingHabitsStore((s) => s.streakDays);
  const getActiveSession = useLaunchStore((s) => s.getActiveSession);
  const isReadingActive = Boolean(getActiveSession());

  const location = useLocation();
  const navigate = useNavigate();
  const onLibraryHome = location.pathname === '/';
  const onTitlePage = location.pathname.startsWith('/game/');
  const onLibrary = onLibraryHome || onTitlePage;

  // Only the library page loads the games, so opening or reloading the app on any other
  // page left the rail reading "0 titles" with every collection empty.
  useEffect(() => {
    const store = useLibraryStore.getState();
    if (!onLibraryHome && store.games.length === 0) void store.fetchGames();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const [busy, setBusy] = useState(false);
  const cloud = useCloudSync();
  const [syncing, setSyncing] = useState(false);
  const [menu, setMenu] = useState<{
    x: number;
    y: number;
    list: ShelfList;
  } | null>(null);

  const handleCloudSync = async () => {
    if (!isTauri()) {
      showToast('Cloud sync requires the desktop app', 'info');
      return;
    }
    setSyncing(true);
    try {
      const { customPath, isSpark } = cloud;
      const stillEnabled = () => {
        const current = getCloudSync();
        return current.enabled && current.customPath === customPath && current.isSpark === isSpark;
      };
      const targets: { gameId: string; path: string }[] = [];
      for (const game of games.filter(g => g.engine === 'renpy')) {
        if (!stillEnabled()) return;
        const status = await safeInvoke<{ detected_path: string | null; local_save_count: number; remote_save_count: number }>(
          'detect_spark_sync_status', { gameId: game.id, customPath }
        );
        if (!status?.detected_path) {
          showToast('Sync folder unavailable. Check the folder in Settings.', 'error');
          return;
        }
        if (status.remote_save_count || (!isSpark && status.local_save_count)) {
          targets.push({ gameId: game.id, path: status.detected_path });
        }
      }
      if (!targets.length) {
        showToast(isSpark ? 'No matching Spark saves found' : 'No Ren’Py saves found', 'info');
        return;
      }
      const destinations = targets.map(t => t.path);
      if (new Set(destinations.map(p => p.toLowerCase())).size !== destinations.length) {
        showToast('Multiple titles share a sync folder. Review each title in Save Manager.', 'error');
        return;
      }
      if (!stillEnabled() || !await confirmAction(
        `Sync saves in both directions for ${targets.length} ${targets.length === 1 ? 'title' : 'titles'}? ${SYNC_WARNING}\n\n${destinations.join('\n')}`,
        { title: 'Sync saves', okLabel: 'Sync saves', cancelLabel: 'Cancel' }
      )) return;
      let unresolved = 0;
      let heldBack = 0;
      for (const { gameId } of targets) {
        if (!stillEnabled()) return;
        const result = await safeInvoke<{ unresolved: number; held_back: number }>('sync_saves_with_spark', { gameId, customPath });
        unresolved += result.unresolved;
        heldBack += result.held_back;
      }
      window.dispatchEvent(new Event('vncove-saves-synced'));
      const notes = [
        unresolved && `Review ${unresolved} tied ${unresolved === 1 ? 'file' : 'files'} in Compare & sync.`,
        heldBack && `${heldBack} ${heldBack === 1 ? 'slot' : 'slots'} that a restore removed stayed on the other device. Compare & sync can bring ${heldBack === 1 ? 'it' : 'them'} back.`,
      ].filter(Boolean);
      showToast(notes.join(' ') || `Synced ${targets.length} ${targets.length === 1 ? 'title' : 'titles'}`, notes.length ? 'info' : 'success');
      await useLibraryStore.getState().fetchGames();
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setSyncing(false);
    }
  };

  useEffect(() => {
    void fetchLists();
  }, [fetchLists]);

  const goLibrary = (listId: string | null) => {
    setActiveListId(listId);
    if (location.pathname !== '/') navigate('/');
  };

  const remove = async (list: ShelfList) => {
    const ok = await confirmAction(
      `Delete collection “${list.name}”?\n\nTitles stay in your library.`,
      { title: 'Delete collection', kind: 'warning', okLabel: 'Delete', cancelLabel: 'Cancel' }
    );
    if (!ok) {
      return;
    }
    setBusy(true);
    try {
      await deleteList(list.id);
      if (activeListId === list.id) setActiveListId(null);
      showToast('Collection deleted', 'info');
    } finally {
      setBusy(false);
    }
  };

  const menuItems = (list: ShelfList): ContextMenuItem[] => [
    {
      id: 'edit',
      label: 'Edit collection…',
      onSelect: () => openManage(list.id),
    },
    {
      id: 'delete',
      label: 'Delete',
      danger: true,
      onSelect: () => void remove(list),
    },
  ];

  return (
    <aside className="rail" aria-label="VNCove navigation">
      <NavLink
        to="/"
        className="rail-brand"
        end
        title="VNCove"
        onClick={() => setActiveListId(null)}
      >
        <img className="rail-mark" src="/favicon.svg" alt="" />
        <span className="rail-word">VNCove</span>
      </NavLink>

      <nav className="rail-nav" aria-label="Primary">
        <button
          type="button"
          className={`rail-link${onLibraryHome && !activeListId ? ' is-active' : ''}${
            onTitlePage && !activeListId ? ' is-context' : ''
          }`}
          onClick={() => goLibrary(null)}
          title={onTitlePage ? 'Back to all titles' : 'All titles'}
        >
          <span className="rail-ico" aria-hidden>
            <IconBook size={18} />
          </span>
          <span className="rail-label">Library</span>
        </button>
        <NavLink
          to="/journal"
          className={({ isActive }) => `rail-link${isActive ? ' is-active' : ''}`}
          title="Reading Journal & Habits"
        >
          <span className="rail-ico" aria-hidden>
            <IconClock size={18} />
          </span>
          <span className="rail-label">Journal</span>
          {isReadingActive ? (
            <span className="rail-live-indicator" title="Reading now">
              <span className="rail-live-dot" />
            </span>
          ) : streakDays > 0 ? (
            <span className="rail-streak-chip" title={`${streakDays} day streak!`}>
              <IconFlame size={11} filled />
              <span>{streakDays}d</span>
            </span>
          ) : null}
        </NavLink>
        <NavLink
          to="/settings"
          className={({ isActive }) => `rail-link${isActive ? ' is-active' : ''}`}
        >
          <span className="rail-ico" aria-hidden>
            <IconSettings size={18} />
          </span>
          <span className="rail-label">Settings</span>
        </NavLink>
        <button
          type="button"
          className="rail-link"
          onClick={() => useUiPrefsStore.getState().openHelpModal()}
          title="Help & Shortcuts (?)"
        >
          <span className="rail-ico" aria-hidden>
            <IconHelpCircle size={18} />
          </span>
          <span className="rail-label">Help</span>
        </button>
      </nav>

      <section className="rail-collections" aria-label="Collections">
        <h2 className="rail-section-label">Collections</h2>
        <div className="rail-collections-list">
          {lists.map((l) => (
            <button
              key={l.id}
              type="button"
              className={`rail-collection${onLibrary && activeListId === l.id ? ' is-active' : ''}`}
              onClick={() => goLibrary(l.id)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ x: e.clientX, y: e.clientY, list: l });
              }}
              title="Right-click to edit or delete"
            >
              <span className="rail-collection-name">{l.name}</span>
              <span className="rail-collection-n">{l.game_ids.length}</span>
            </button>
          ))}
          <button
            type="button"
            className="rail-collection rail-collection-new"
            onClick={() => openCreate()}
            disabled={busy}
          >
            <span className="rail-collection-name">New collection</span>
            <span className="rail-collection-n" aria-hidden>
              <IconPlus size={12} />
            </span>
          </button>
        </div>
      </section>

      <div className="rail-foot">
        {cloud.enabled && (
          <button
            type="button"
            className="rail-sync-btn"
            onClick={() => void handleCloudSync()}
            disabled={syncing}
            title={cloud.isSpark ? "Sync matching Spark saves (preview)" : "Sync Ren’Py saves with your external folder"}
          >
            <span className="rail-sync-icon" aria-hidden>
              <IconCloud size={15} />
            </span>
            <span className="rail-sync-label">{syncing ? 'Syncing…' : cloud.isSpark ? 'Cloud Sync' : 'Sync saves'}</span>
          </button>
        )}
        <div
          className="rail-count"
          title={`${total} ${total === 1 ? 'title' : 'titles'} · ${reading} currently reading`}
        >
          <span className="rail-count-n">{total}</span>
          <span className="rail-count-l">{total === 1 ? 'title' : 'titles'}</span>
        </div>
      </div>

      {menu && (
        <ContextMenu
          x={menu.x}
          y={menu.y}
          items={menuItems(menu.list)}
          onClose={() => setMenu(null)}
        />
      )}
    </aside>
  );
}

import { MenuButton } from '../components/MenuButton';
import { SaveHistory } from '../components/SaveHistory';
import { SYNC_WARNING, useCloudSync } from '../utils/cloudSync';
import { concealedSave, safeSlot } from '../utils/spoilerSave';
import { useVisitReveal } from '../components/Spoilers';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useParams, useNavigate } from 'react-router-dom';
import { safeInvoke, isTauri } from '../hooks/useTauri';
import { Game, SaveSlot, SavesListing, SaveLocation, SparkSlotDiff } from '../types';
import { formatDateTime } from '../utils/libraryFilter';
import { toAssetUrl, formatError } from '../utils/paths';
import { confirmAction } from '../utils/confirm';
import { showToast } from '../utils/toast';
import { useLaunchStore } from '../stores/launchStore';
import { useReadingHabitsStore } from '../stores/readingHabitsStore';
import { capsForEngine } from '../utils/engine';
import { sandboxSaveCopy } from '../utils/saveSlots';
import {
  IconCloud,
  IconChevronDown,
  IconRefresh,
  IconDesktop,
  IconMobile,
  IconCheck,
  IconChevronLeft,
} from '../components/Icons';
import './SaveManager.css';

type KindFilter = 'all' | 'manual' | 'auto' | 'quick' | 'backup' | 'file' | 'persistent' | 'other';
type SortKey = 'newest' | 'oldest' | 'name' | 'playtime';
type ViewMode = 'list' | 'grid' | 'diff';
type DiffFilter = 'all' | 'divergent' | 'in_sync';

function formatBytes(n?: number): string {
  if (n == null || n <= 0) return '';
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${(n / (1024 * 1024)).toFixed(1)} MB`;
}

function formatSlotTime(secs?: number | null): string {
  if (secs == null || secs <= 0) return '';
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (h > 0) return `${h}h ${m}m`;
  return `${m}m`;
}

function formatWhen(iso: string): string {
  if (!iso) return 'Unknown';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return 'Unknown';
  const now = Date.now();
  const diff = now - d.getTime();
  const day = 86400000;
  if (diff >= 0 && d.toDateString() === new Date(now).toDateString()) {
    return d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' }) + ' today';
  }
  if (diff >= 0 && diff < 7 * day) {
    return d.toLocaleDateString(undefined, {
      weekday: 'short',
      hour: 'numeric',
      minute: '2-digit',
    });
  }
  return d.toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    year: d.getFullYear() !== new Date().getFullYear() ? 'numeric' : undefined,
    hour: 'numeric',
    minute: '2-digit',
  });
}

function saveKind(save: SaveSlot): Exclude<KindFilter, 'all'> {
  if (save.is_backup) return save.kind === 'file' ? 'file' : 'backup';
  const k = (save.kind || '').toLowerCase();
  if (k === 'auto') return 'auto';
  if (k === 'quick') return 'quick';
  if (k === 'persistent') return 'persistent';
  if (k === 'slot' || k === 'manual' || k === 'save') return 'manual';
  // Heuristic from filename when kind is missing/other
  const name = (save.slot_name || '').toLowerCase();
  if (name.startsWith('auto')) return 'auto';
  if (name.startsWith('quick')) return 'quick';
  if (name.includes('persistent')) return 'persistent';
  if (name.endsWith('.save')) return 'manual';
  return 'other';
}

function displayTitle(save: SaveSlot): string {
  if (save.is_backup && safeSlot(save.display_name)) return `Slot ${save.display_name}`;
  return save.display_name || save.slot_name || 'Save';
}

/** What to call one of them. */
function kindBadge(k: KindFilter): string {
  return k === 'backup' ? 'Backup' : k === 'file' ? 'Old file' : kindLabel(k);
}

/** An old file isn't a save, but one that an update found in the previous version. */
function restoreQuestion(k: KindFilter): string {
  return k === 'file'
    ? 'Put this file back in the game’s folder? If the game has another file there, that one becomes a backup.'
    : 'Replace current save data with this backup?';
}

function kindLabel(k: KindFilter): string {
  switch (k) {
    case 'all':
      return 'All';
    case 'manual':
      return 'Manual';
    case 'auto':
      return 'Auto';
    case 'quick':
      return 'Quick';
    case 'backup':
      return 'Backups';
    case 'file':
      return 'Old files';
    case 'persistent':
      return 'Persistent';
    case 'other':
      return 'Other';
  }
}

/** The one error here that names no save, so it can be read while save names are hidden. */
const SHARED_SYNC_FOLDER = /^Another title in your library has the same sync folder/;

export function SaveManager() {
  const { enabled, customPath, isSpark } = useCloudSync();
  const remoteLabel = isSpark ? 'Spark' : 'external folder';
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const openTitle = useLaunchStore((s) => s.openTitle);
  const [game, setGame] = useState<Game | null>(null);
  const [showSaves, savesToggle] = useVisitReveal('saves', id, () => setQuery(''));
  const [rawSaves, setSaves] = useState<SaveSlot[]>([]);
  const saves = useMemo(() => showSaves ? rawSaves : rawSaves.map((save, index) => ({ ...concealedSave(save, index), kind: saveKind(save) })), [rawSaves, showSaves]);
  const [saveDirs, setSaveDirs] = useState<string[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const [canLoad, setCanLoad] = useState(false);
  const [loading, setLoading] = useState(true);
  const [loadedId, setLoadedId] = useState<string>();
  const [error, setError] = useState<string | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [confirmRestoreId, setConfirmRestoreId] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);

  const [query, setQuery] = useState('');
  const [kindFilter, setKindFilter] = useState<KindFilter>('all');
  const [sortKey, setSortKey] = useState<SortKey>('newest');
  const lastView = useRef<'list' | 'grid'>('list');
  const [viewMode, setViewMode] = useState<ViewMode>('list');
  const [saveLocation, setSaveLocation] = useState<SaveLocation | null>(null);
  const sandboxSaves = sandboxSaveCopy(saveLocation);
  const [progressBusy, setProgressBusy] = useState(false);
  const [sparkStatus, setSparkStatus] = useState<{
    icloud_detected: boolean;
    detected_path?: string | null;
    remote_save_count: number;
    local_save_count: number;
  } | null>(null);

  const [rawDiffs, setSparkDiffs] = useState<SparkSlotDiff[]>([]);
  const sparkDiffs = useMemo(() => showSaves ? rawDiffs : rawDiffs.map((diff, index) => ({
    ...diff, display_name: diff.slot_key === 'persistent' ? 'Game-wide data'
      : `Slot ${safeSlot(diff.slot_key) ?? index + 1}`,
    local_slot: diff.local_slot && concealedSave(diff.local_slot, index),
    remote_slot: diff.remote_slot && concealedSave(diff.remote_slot, index),
  })), [rawDiffs, showSaves]);
  const [diffFilter, setDiffFilter] = useState<DiffFilter>('divergent');
  const [replacement, setReplacement] = useState<{ key: string; action: 'pull_spark' | 'push_local' } | null>(null);
  const matchedCount = sparkDiffs.filter(d => d.status === 'in_sync').length;
  const canSync = sparkDiffs.some(d => ['local_only', 'spark_only', 'local_newer', 'spark_newer'].includes(d.status));
  const [resolvingKey, setResolvingKey] = useState<string | null>(null);
  const [diffsLoading, setDiffsLoading] = useState(false);

  const [diffError, setDiffError] = useState<string | null>(null);
  const diffRequest = useRef(0);
  const loadSparkDiffs = async () => {
    if (!id || !enabled) return;
    const request = ++diffRequest.current;
    setReplacement(null);
    setDiffError(null);
    setDiffsLoading(true);
    try {
      const diffs = await safeInvoke<SparkSlotDiff[]>('get_spark_slot_diffs', { gameId: id, customPath });
      if (request === diffRequest.current) setSparkDiffs(diffs ?? []);
    } catch (e) {
      if (request !== diffRequest.current) return;
      setSparkDiffs([]);
      setDiffError(formatError(e));
    } finally {
      if (request === diffRequest.current) setDiffsLoading(false);
    }
  };

  const handleResolveSlot = async (diff: SparkSlotDiff, action: 'pull_spark' | 'push_local' | 'keep_both') => {
    if (!enabled || !id || resolvingKey || progressBusy || diff.status === 'in_sync' || diff.status === 'unreadable') return;
    const slotKey = diff.slot_key;
    if (action !== 'keep_both' && diff.local_slot && diff.remote_slot &&
        (replacement?.key !== slotKey || replacement.action !== action)) {
      setReplacement({ key: slotKey, action });
      return;
    }
    setReplacement(null);
    setResolvingKey(slotKey);
    try {
      const msg = await safeInvoke<string>('resolve_spark_slot', {
        gameId: id,
        slotName: slotKey,
        customPath,
        action,
      });
      void useReadingHabitsStore.getState().syncCloudReadingTime(id);
      const createdRemote = action === 'push_local' && isSpark && sparkStatus?.remote_save_count === 0;
      showToast(
        action === 'keep_both'
          ? 'Both versions pinned in History. Neither live slot changed.'
          : msg?.includes('Made a new folder')
            ? msg
          : createdRemote
            ? 'Saved to Spark in iCloud Drive. It will appear when you install this game in Spark on iPhone.'
            : (showSaves && isSpark && msg) || (action === 'pull_spark' ? `Applied save from ${remoteLabel}` : `Saved local slot to ${remoteLabel}`),
        'success',
      );
      await load();
    } catch (e) {
      showToast(showSaves ? `Failed to resolve slot: ${formatError(e)}` : 'Failed to resolve slot.', 'error');
    } finally {
      setResolvingKey(null);
    }
  };


  const loadSeqRef = useRef(0);

  const loadSparkStatus = async (gameId: string, seq: number) => {
    if (!enabled) return;
    try {
      const status = await safeInvoke<any>('detect_spark_sync_status', { gameId, customPath });
      if (loadSeqRef.current !== seq) return;
      setSparkStatus(status);
    } catch {
      if (loadSeqRef.current !== seq) return;
      setSparkStatus(null);
    }
  };

  const load = async (recoverSlot?: string | null) => {
    const seq = ++loadSeqRef.current;
    if (!id) {
      setGame(null);
      setSaves([]);
      setError('No title selected.');
      setLoading(false);
      return;
    }
    setLoading(true);
    setError(null);
    try {
      const gameData = await safeInvoke<Game | null>('get_game', { id });
      if (loadSeqRef.current !== seq) return;
      if (!gameData) {
        setGame(null);
        setSaves([]);
        return;
      }
      setGame({
        ...gameData,
        status: gameData.status ?? 'unread',
        dev_status: gameData.dev_status ?? 'unknown',
        tags: gameData.tags ?? [],
      });
      const listing = await safeInvoke<SavesListing>('get_saves', { gameId: id });
      if (loadSeqRef.current !== seq) return;
      setSaves(listing?.slots ?? []);
      if (recoverSlot) {
        const recovered = listing.slots.find(s => !s.is_backup && s.load_slot_id === recoverSlot);
        setSelectedId(recovered?.id ?? null);
        setKindFilter('all');
        setQuery('');
        setSortKey('newest');
        setViewMode('list');
      }
      setSaveDirs(listing?.save_dirs ?? []);
      setNote(listing?.note ?? null);
      const caps = listing?.capabilities ?? capsForEngine(gameData.engine);
      setCanLoad(Boolean(caps.load_slot_supported));
      setSaveLocation(listing?.save_location ?? null);
      // Probe iCloud / Spark status in the background so a stalled iCloud
      // container or macOS TCC prompt never blocks leaving "Loading saves…".
      if (gameData.engine === 'renpy') void loadSparkStatus(id, seq);
      if (viewMode === 'diff') void loadSparkDiffs();
    } catch (e) {
      if (loadSeqRef.current !== seq) return;
      setError(formatError(e));
      console.error(e);
    } finally {
      if (loadSeqRef.current === seq) {
        setLoading(false);
        setLoadedId(id);
      }
    }
  };

  useEffect(() => {
    void load();
    return () => {
      loadSeqRef.current += 1;
      diffRequest.current += 1;
    };
  }, [id]);

  // A sync started elsewhere (the sidebar) can change slots shown here.
  const loadRef = useRef(load);
  loadRef.current = load;
  useEffect(() => {
    const refresh = () => void loadRef.current();
    window.addEventListener('vncove-saves-synced', refresh);
    return () => window.removeEventListener('vncove-saves-synced', refresh);
  }, []);

  useEffect(() => {
    setConfirmRestoreId(null);
  }, [selectedId, viewMode, kindFilter, query]);

  const counts = useMemo(() => {
    const c: Record<Exclude<KindFilter, 'all'>, number> = {
      manual: 0,
      auto: 0,
      quick: 0,
      backup: 0,
      file: 0,
      persistent: 0,
      other: 0,
    };
    for (const s of saves) {
      c[saveKind(s)] += 1;
    }
    return c;
  }, [saves]);

  const currentCount = saves.length - counts.backup - counts.file;
  const isCurrentKind = kindFilter !== 'backup' && kindFilter !== 'file';
  const activeKind = (isCurrentKind ? currentCount > 0 : counts[kindFilter] > 0) ? kindFilter
    : currentCount ? 'all' : counts.backup ? 'backup' : counts.file ? 'file' : kindFilter;
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    let list = saves.filter((s) => {
      const kind = saveKind(s);
      if (activeKind === 'all' ? s.is_backup : kind !== activeKind) return false;
      if (q) {
        const hay = [
          s.display_name,
          s.slot_name,
          showSaves ? s.load_slot_id : safeSlot(s.load_slot_id),
          s.kind,
          s.save_dir,
          showSaves ? s.file_path : null,
          kind,
        ]
          .filter(Boolean)
          .join(' ')
          .toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });

    list = [...list].sort((a, b) => {
      switch (sortKey) {
        case 'oldest':
          return (a.timestamp || '').localeCompare(b.timestamp || '');
        case 'name':
          return displayTitle(a).localeCompare(displayTitle(b), undefined, {
            numeric: true,
            sensitivity: 'base',
          });
        case 'playtime':
          return (b.play_time_secs ?? 0) - (a.play_time_secs ?? 0);
        case 'newest':
        default:
          return (b.timestamp || '').localeCompare(a.timestamp || '');
      }
    });
    return list;
  }, [saves, activeKind, query, sortKey, showSaves]);

  // Keep selection valid
  useEffect(() => {
    if (filtered.length === 0) {
      setSelectedId(null);
      return;
    }
    if (!selectedId || !filtered.some((s) => s.id === selectedId)) {
      setSelectedId(filtered[0].id);
    }
  }, [filtered, selectedId]);

  const selected = filtered.find((s) => s.id === selectedId) ?? null;

  const handleBackup = async (save: SaveSlot) => {
    if (!id || busyId === save.id) return;
    setBusyId(save.id);
    setError(null);
    try {
      await safeInvoke('backup_save', {
        gameId: id,
        savePath: save.file_path,
      });
      await load();
      showToast('Backup created', 'success');
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showSaves ? msg : 'Save operation failed.', 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleRestore = async (save: SaveSlot) => {
    if (!id) return;
    setBusyId(save.id);
    setError(null);
    try {
      await safeInvoke('restore_save', {
        gameId: id,
        backupPath: save.file_path,
      });
      setConfirmRestoreId(null);
      await load();
      showToast(saveKind(save) === 'file' ? 'File restored' : 'Save restored', 'success');
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showSaves ? msg : 'Save operation failed.', 'error');
    } finally {
      setBusyId(null);
    }
  };

  const handleLoad = (save: SaveSlot) => {
    if (!game) return;
    const slot = save.load_slot_id;
    if (!slot) {
      showToast('This save can’t be loaded automatically', 'error');
      return;
    }
    void openTitle(game, { slot });
  };

  const handleCopyPath = async (path: string) => {
    try {
      await navigator.clipboard.writeText(path);
      showToast('Path copied', 'success');
    } catch {
      showToast(showSaves ? path : 'Could not copy path', 'info');
    }
  };

  const handleExportProgress = async () => {
    if (!id || !game) return;
    setProgressBusy(true);
    setError(null);
    try {
      if (!isTauri()) {
        showToast('Export progress requires the desktop app', 'info');
        return;
      }
      const dest = await safeInvoke<string | null>('pick_export_file', {
        name: `${game.title.replace(/[^\w\-]+/g, '_')}_progress.zip`,
      });
      if (!dest) return;
      const count = await safeInvoke<number>('export_game_progress', { gameId: id, destPath: dest });
      showToast(`Exported ${count} ${count === 1 ? 'file' : 'files'}`, 'success');
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showSaves ? msg : 'Save operation failed.', 'error');
    } finally {
      setProgressBusy(false);
    }
  };

  const handleImportProgress = async () => {
    if (!id) return;
    setProgressBusy(true);
    setError(null);
    try {
      if (!isTauri()) {
        showToast('Import progress requires the desktop app', 'info');
        return;
      }
      const selected = await safeInvoke<string | null>('pick_file', { wanted: 'progress' });
      if (!selected) return;
      if (!await confirmAction('Imported saves go into Backups. Existing saves and backups are kept. Restore a backup to replace a live save.', {
        title: 'Import progress?', okLabel: 'Import progress',
      })) return;
      await safeInvoke('import_game_progress', { gameId: id, sourcePath: selected });
      await load();
      setQuery('');
      setKindFilter('backup');
      setViewMode('list');
      showToast('Progress imported. Check Backups for imported slots.', 'success');
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showSaves ? msg : 'Save operation failed.', 'error');
    } finally {
      setProgressBusy(false);
    }
  };

  const handleSyncSpark = async () => {
    if (!enabled || !id) return;
    if (!await confirmAction(`Sync these saves in both directions? ${SYNC_WARNING}`, {
      title: 'Sync saves', okLabel: 'Sync saves', cancelLabel: 'Cancel',
    })) return;
    setProgressBusy(true);
    setError(null);
    try {
      const res = await safeInvoke<{ pulled: number; pushed: number; conflicts: number; unresolved: number; held_back: number; message: string }>('sync_saves_with_spark', {
        gameId: id,
        customPath,
      });
      void useReadingHabitsStore.getState().syncCloudReadingTime(id);
      await load();
      showToast(res.message || 'Sync complete', res.unresolved || res.held_back ? 'info' : 'success');
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showSaves ? msg : 'Save operation failed.', 'error');
    } finally {
      setProgressBusy(false);
    }
  };

  const filteredDiffs = useMemo(() => {
    return sparkDiffs.filter((d) => {
      if (diffFilter === 'divergent') {
        return d.status !== 'in_sync';
      }
      if (diffFilter === 'in_sync') return d.status === 'in_sync';
      return true;
    });
  }, [sparkDiffs, diffFilter]);

  const filterChips: { id: KindFilter; count?: number }[] = (
    [
      { id: 'all' as const, count: currentCount },
      { id: 'manual' as const, count: counts.manual },
      { id: 'auto' as const, count: counts.auto },
      { id: 'quick' as const, count: counts.quick },
      { id: 'backup' as const, count: counts.backup },
      { id: 'file' as const, count: counts.file },
      { id: 'persistent' as const, count: counts.persistent },
    ] as const
  ).filter((c) => c.count > 0 || c.id === activeKind);

  // Only the first load replaces the page. A reload keeps it mounted so focus stays put.
  if (loading && loadedId !== id) {
    return <div className="save-page">Loading saves…</div>;
  }
  if (!game) {
    return (
      <div className="save-page">
        <p role={error ? 'alert' : undefined}>
          {(showSaves && error) || 'Title unavailable. Return to the library and try again.'}
        </p>
        <div className="save-head-actions">
          {error && id && (
            <button type="button" className="btn-primary" onClick={() => void load()}>
              Try again
            </button>
          )}
          <button type="button" className="btn-secondary" onClick={() => navigate('/')}>
            Back to library
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="save-page">
      <header className="save-head">
        <div>
          <button
            type="button"
            className="btn-outline save-head-back"
            onClick={() => navigate(`/game/${game.id}`)}
          >
            <IconChevronLeft size={14} /> Back to game
          </button>
          <h1>{game.title}</h1>
        </div>
        <div className="save-head-actions">
          {savesToggle}
          <button type="button" className="btn-outline save-refresh" aria-label="Refresh" title="Refresh"
            onClick={() => void load()}>
            <IconRefresh size={16} />
          </button>
          <MenuButton label="More" className="btn-outline save-more" items={[
            { label: 'Import progress…', disabled: progressBusy || resolvingKey !== null, onSelect: () => void handleImportProgress() },
            { label: 'Export progress…', disabled: progressBusy || resolvingKey !== null, onSelect: () => void handleExportProgress() },
          ]}>
            More <IconChevronDown size={14} />
          </MenuButton>
        </div>
      </header>

      <div className="save-section">
        <h2>{viewMode === 'diff' ? 'Compare saves' : 'Saves'}</h2>
        {viewMode === 'diff' ? (
          <>
            <button type="button" className="save-back" onClick={() => { setReplacement(null); setViewMode(lastView.current); }}>
              <IconChevronLeft size={14} /> Back to saves
            </button>
            {sparkStatus?.icloud_detected && (
              <button type="button" className="btn-secondary save-sync"
                disabled={progressBusy || resolvingKey !== null || diffsLoading || !!diffError || !canSync || !!replacement}
                onClick={() => void handleSyncSpark()}>
                <IconCloud size={16} /> {progressBusy ? 'Syncing…' : 'Sync all'}
              </button>
            )}
          </>
        ) : enabled && game.engine === 'renpy' && (
          <button type="button" className="btn-secondary save-sync"
            onClick={() => {
              lastView.current = viewMode;
              setViewMode('diff');
              void loadSparkDiffs();
            }}>
            <IconCloud size={16} /> Compare &amp; sync
          </button>
        )}
      </div>

      {game.engine === 'renpy' && isTauri() && viewMode !== 'diff' && (
        <SaveHistory gameTitle={game.title} key={game.id} gameId={game.id} reveal={showSaves} onChanged={load} />
      )}

      {game.sandboxed && (
        <p className="save-sandbox-meta">
          <span className="save-sandbox-meta-label" title={sandboxSaves.detail}>
            {sandboxSaves.label}
          </span>
          {saveLocation ? (
            <button
              type="button"
              className={`save-sandbox-meta-path${showSaves ? '' : ' is-label'}`}
              title="Copy path"
              onClick={() => void handleCopyPath(saveLocation.path)}
            >
              {showSaves ? saveLocation.path : 'Copy save folder path'}
            </button>
          ) : (
            <span>{sandboxSaves.detail}</span>
          )}
        </p>
      )}

      {error && (
        <div className="save-alert" role="alert">
          <span>{showSaves ? error : 'Save operation failed. Reveal save names to see technical details.'}</span>
          <button type="button" className="btn-outline" onClick={() => void load()}>
            Try again
          </button>
          <button type="button" className="btn-outline" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      {showSaves && note && <p className="save-note">{note}</p>}

      {viewMode !== 'diff' && (
        <div className="save-toolbar">
          <label className="save-search">
            <span className="sr-only">Search saves</span>
            <input
              type="search"
              placeholder={showSaves ? "Search by name, slot or file…" : "Search by slot or type…"}
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
          <div className="save-toolbar-meta">
            <select
              className="filter-select save-sort"
              value={sortKey}
              onChange={(e) => setSortKey(e.target.value as SortKey)}
              aria-label="Sort saves"
            >
              <option value="newest">Newest first</option>
              <option value="oldest">Oldest first</option>
              <option value="name">Name</option>
              <option value="playtime">Play time</option>
            </select>

            <div className="save-view-toggle" role="group" aria-label="View mode">
              <button
                type="button"
                className={viewMode === 'list' ? 'is-on' : ''}
                onClick={() => setViewMode('list')}
                aria-pressed={viewMode === 'list'}
              >
                List
              </button>
              <button
                type="button"
                className={viewMode === 'grid' ? 'is-on' : ''}
                onClick={() => setViewMode('grid')}
                aria-pressed={viewMode === 'grid'}
              >
                Grid
              </button>
            </div>
          </div>
          {filterChips.length > 1 && <div className="save-kind-row" role="group" aria-label="Filter by type">
            {filterChips.map((c) => (
              <button
                key={c.id}
                type="button"
                className={`save-kind-chip${activeKind === c.id ? ' is-on' : ''}`}
                onClick={() => setKindFilter(c.id)}
                aria-pressed={activeKind === c.id}
              >
                {c.id === 'all' && counts.backup + counts.file ? 'Current' : kindLabel(c.id)}
                {typeof c.count === 'number' && <span className="save-kind-n">{c.count}</span>}
              </button>
            ))}
          </div>}
        </div>
      )}

      {viewMode !== 'diff' && showSaves && saveDirs.length > 0 && (
        <details className="save-dirs-fold">
          <summary>
            {saveDirs.length} folder{saveDirs.length === 1 ? '' : 's'} checked
          </summary>
          <ul>
            {saveDirs.map((d) => (
              <li key={d}>
                <button
                  type="button"
                  className="save-dir-link"
                  onClick={() => void handleCopyPath(d)}
                  title="Copy path"
                >
                  {d}
                </button>
              </li>
            ))}
          </ul>
        </details>
      )}

      {viewMode === 'diff' ? (
        <div className="spark-diff-view" role="region" aria-label="Save slot comparisons">
          {sparkStatus?.detected_path && (
            <p className="save-sync-description" style={{ overflowWrap: 'anywhere' }}>
              {isSpark ? 'Spark (preview)' : 'External folder'} · {sparkStatus.detected_path}
            </p>
          )}
          {isSpark && sparkStatus?.icloud_detected && sparkStatus.remote_save_count === 0 && (
            <p className="save-sync-description">
              Not in Spark on iPhone yet. Uploading saves creates this game&apos;s folder in iCloud Drive so they&apos;ll be ready when you install it in Spark.
            </p>
          )}
          {(!sparkStatus?.icloud_detected || canSync || sparkDiffs.some(d => d.status === 'conflict')) && <p className="save-sync-description">
            {sparkStatus?.icloud_detected
              ? canSync
                ? 'Sync all adds missing saves and keeps the newer copy. For matching timestamps, choose which copy to keep.'
                : 'These saves have the same timestamp but different contents. Choose which copy to keep.'
              : 'Sync folder unavailable. Check the folder in Settings and refresh.'}
          </p>}
          {sparkStatus?.icloud_detected && !diffError && sparkDiffs.length > 0 && <div className="spark-diff-header-bar">
            <div className="spark-diff-filter-chips" role="toolbar" aria-label="Filter diffs">
              {(['divergent', 'in_sync', 'all'] as const).map(filter => {
                const count = filter === 'all' ? sparkDiffs.length
                  : filter === 'in_sync' ? matchedCount : sparkDiffs.length - matchedCount;
                return (
                  <button key={filter} type="button" aria-pressed={diffFilter === filter}
                    className={`save-kind-chip${diffFilter === filter ? ' is-on' : ''}`}
                    onClick={() => { setReplacement(null); setDiffFilter(filter); }}>
                    {filter === 'all' ? 'All' : filter === 'in_sync' ? 'In sync' : 'Differences'} ({count})
                  </button>
                );
              })}
            </div>
          </div>}

          {diffsLoading || !sparkStatus?.icloud_detected ? (
            diffsLoading && <div className="save-empty">Checking saves…</div>
          ) : diffError ? (
            <div className="save-alert" role="alert">
              Could not compare saves. {(showSaves || SHARED_SYNC_FOLDER.test(diffError)) && diffError}
              <button type="button" className="btn-outline" onClick={() => void loadSparkDiffs()}>Try again</button>
            </div>
          ) : filteredDiffs.length === 0 ? (
            <div className="save-empty">
              {sparkDiffs.length === 0 ? 'No saves found on either device.'
                : diffFilter === 'divergent' ? 'All saves match. Nothing to resolve.'
                : 'No saves match this filter.'}
              {sparkDiffs.length > 0 && diffFilter !== 'all' && (
                <>
                  {' '}
                  <button type="button" className="save-hint-link" onClick={() => setDiffFilter('all')}>
                    Show all saves
                  </button>
                </>
              )}
            </div>
          ) : (
            <div className="spark-diff-list">
              {filteredDiffs.map((diff) => (
                <article key={diff.slot_key} className="spark-diff-card">
                  <header>
                    <h3>{diff.display_name}</h3>
                    <span className={`spark-diff-status-pill status-${diff.status}`}>
                      {diff.status === 'in_sync' && <IconCheck size={14} />}
                      {diff.status === 'in_sync' ? 'Identical contents' : isSpark ? diff.delta_description : diff.delta_description.replace(/Spark/g, 'External folder')}
                    </span>
                  </header>
                  {diff.slot_key === 'persistent' && (
                    <span className="save-comparison-note">Gallery and endings stay on their original device.</span>
                  )}
                  {(['local', 'spark'] as const).map(side => {
                    const local = side === 'local';
                    const slot = local ? diff.local_slot : diff.remote_slot;
                    const action = local ? 'push_local' : 'pull_spark';
                    const paired = diff.local_slot && diff.remote_slot;
                    const label = local
                      ? (paired ? 'Use local copy' : `Upload to ${remoteLabel}`)
                      : (paired ? `Use ${remoteLabel} copy` : 'Download to this device');
                    return (
                      <div key={side} className="spark-diff-side">
                        <strong className="spark-diff-side-tag">
                          {local ? <IconDesktop size={15} /> : <IconMobile size={15} />}
                          {local ? 'This device' : (isSpark ? 'Spark' : 'External folder')}
                        </strong>
                        {slot?.screenshot && (
                          <img src={toAssetUrl(slot.screenshot) || slot.screenshot} alt="" loading="lazy" />
                        )}
                        <span>{slot ? [formatWhen(slot.timestamp), formatSlotTime(slot.play_time_secs)].filter(Boolean).join(' · ') : 'No save'}</span>
                        {slot && diff.slot_key !== 'persistent' && sparkStatus?.icloud_detected && diff.status !== 'in_sync' &&
                          diff.status !== 'unreadable' && replacement?.key !== diff.slot_key && (
                          <button type="button" className="btn-secondary"
                            disabled={resolvingKey !== null || progressBusy}
                            onClick={() => void handleResolveSlot(diff, action)}>
                            {resolvingKey === diff.slot_key ? 'Updating…' : label}
                          </button>
                        )}
                      </div>
                    );
                  })}
                  {diff.local_slot && diff.remote_slot && diff.slot_key !== 'persistent' &&
                    diff.status !== 'in_sync' && diff.status !== 'unreadable' && !replacement && (
                    <div className="spark-confirm">
                      <span>Pin both versions in History without changing either device. Future syncs may still update live slots.</span>
                      <button type="button" className="btn-secondary" disabled={!!resolvingKey || progressBusy}
                        onClick={() => void handleResolveSlot(diff, 'keep_both')}>Keep both</button>
                    </div>
                  )}
                  {replacement?.key === diff.slot_key && (
                    <div className="spark-confirm" role="group" aria-label="Confirm replacement">
                      <span>{replacement.action === 'pull_spark'
                        ? `Replace the local save with the ${remoteLabel} copy?`
                        : `Replace the ${remoteLabel} save with the local copy?`}</span>
                      <button className="btn-outline" type="button" onClick={() => setReplacement(null)}>Cancel</button>
                      <button className="btn-primary" type="button"
                        onClick={() => void handleResolveSlot(diff, replacement.action)}>Replace save</button>
                    </div>
                  )}
                </article>
              ))}
            </div>
          )}
        </div>
      ) : saves.length === 0 ? (
        <div className="save-empty">
          {saveDirs.length > 0
            ? 'No saves found yet. Save in the game, then refresh.'
            : 'No save locations are known for this engine yet.'}
        </div>
      ) : filtered.length === 0 ? (
        <div className="save-empty">
          No saves match this filter.
          {query && (
            <>
              {' '}
              <button type="button" className="save-hint-link" onClick={() => setQuery('')}>
                Clear search
              </button>
            </>
          )}
          {currentCount > 0 && activeKind !== 'all' && (
            <>
              {' · '}
              <button type="button" className="save-hint-link" onClick={() => setKindFilter('all')}>
                Show all types
              </button>
            </>
          )}
        </div>
      ) : viewMode === 'list' ? (
        <div className="save-split">
          <div className="save-list" role="listbox" aria-label="Saves">
            {filtered.map((save) => {
              const thumb = toAssetUrl(save.screenshot) || save.screenshot;
              const title = displayTitle(save);
              const kind = saveKind(save);
              const on = selectedId === save.id;
              return (
                <button
                  key={save.id}
                  type="button"
                  role="option"
                  aria-selected={on}
                  className={`save-row${on ? ' is-selected' : ''}`}
                  onClick={() => setSelectedId(save.id)}
                >
                  {thumb && <div className="save-row-thumb">
                    <img src={thumb} alt="" loading="lazy" />
                  </div>}
                  <div className="save-row-main">
                    <div className="save-row-title">
                      <span className="save-row-name">{title}</span>
                      {kind !== 'manual' && (
                        <span className={`save-kind-badge save-kind-${kind}`}>{kindBadge(kind)}</span>
                      )}
                    </div>
                    <div className="save-row-meta">
                      <span>{formatWhen(save.timestamp)}</span>
                      {formatSlotTime(save.play_time_secs) && (
                        <span>{formatSlotTime(save.play_time_secs)}</span>
                      )}
                      {showSaves && save.load_slot_id && <span className="save-row-slot">{save.load_slot_id}</span>}
                    </div>
                  </div>
                </button>
              );
            })}
          </div>

          <aside className="save-detail" aria-live="polite">
            {selected ? (
              <SaveDetailPanel
                showSaves={showSaves}
                save={selected}
                canLoad={canLoad}
                busyId={busyId}
                confirmRestoreId={confirmRestoreId}
                onSelectRestore={setConfirmRestoreId}
                onLoad={handleLoad}
                onBackup={handleBackup}
                onRestore={handleRestore}
                onCopyPath={handleCopyPath}
              />
            ) : (
              <p className="save-detail-empty">Select a save</p>
            )}
          </aside>
        </div>
      ) : (
        <div className="saves-grid">
          {filtered.map((save) => {
            const thumb = toAssetUrl(save.screenshot) || save.screenshot;
            const title = displayTitle(save);
            const kind = saveKind(save);
            const play = formatSlotTime(save.play_time_secs);
            return (
              <article key={save.id} className="save-tile">
                {thumb && <div className="save-shot"><img src={thumb} alt="" loading="lazy" /></div>}
                <div className="save-body">
                  <div className="save-row-title">
                    <h3>{title}</h3>
                    {kind !== 'manual' && (
                      <span className={`save-kind-badge save-kind-${kind}`}>
                        {kindBadge(kind)}
                      </span>
                    )}
                  </div>
                  <div className="save-meta">
                    <span>{formatWhen(save.timestamp)}</span>
                    {play && <span>{play}</span>}
                    {formatBytes(save.size_bytes) && <span>{formatBytes(save.size_bytes)}</span>}
                  </div>
                  <div className="save-actions">
                    {canLoad && !save.is_backup && kind !== 'persistent' && Boolean(save.load_slot_id) && (
                      <button
                        type="button"
                        className="btn-secondary"
                        disabled={busyId === save.id}
                        onClick={() => handleLoad(save)}
                      >
                        Load
                      </button>
                    )}
                    {save.is_backup ? (
                      confirmRestoreId === save.id ? (
                        <div className="save-restore-confirm">
                          <p>{restoreQuestion(kind)}</p>
                          <div className="save-restore-actions">
                            <button
                              type="button"
                              className="btn-secondary"
                              disabled={busyId === save.id}
                              onClick={() => void handleRestore(save)}
                            >
                              {busyId === save.id ? '…' : 'Restore'}
                            </button>
                            <button
                              type="button"
                              className="btn-outline"
                              onClick={() => setConfirmRestoreId(null)}
                            >
                              Cancel
                            </button>
                          </div>
                        </div>
                      ) : (
                        <button
                          type="button"
                          className="btn-outline"
                          onClick={() => setConfirmRestoreId(save.id)}
                        >
                          {kind === 'file' ? 'Restore file' : 'Restore backup'}
                        </button>
                      )
                    ) : (
                      kind !== 'persistent' && (
                        <button
                          type="button"
                          className="btn-outline"
                          aria-disabled={busyId === save.id}
                          aria-label={busyId === save.id ? 'Backing up' : undefined}
                          onClick={() => void handleBackup(save)}
                        >
                          {busyId === save.id ? '…' : 'Back up'}
                        </button>
                      )
                    )}
                  </div>
                </div>
              </article>
            );
          })}
        </div>
      )}
    </div>
  );
}

function SaveDetailPanel({
  showSaves,
  save,
  canLoad,
  busyId,
  confirmRestoreId,
  onSelectRestore,
  onLoad,
  onBackup,
  onRestore,
  onCopyPath,
}: {
  showSaves: boolean;
  save: SaveSlot;
  canLoad: boolean;
  busyId: string | null;
  confirmRestoreId: string | null;
  onSelectRestore: (id: string | null) => void;
  onLoad: (s: SaveSlot) => void;
  onBackup: (s: SaveSlot) => void;
  onRestore: (s: SaveSlot) => void;
  onCopyPath: (path: string) => void;
}) {
  const thumb = toAssetUrl(save.screenshot) || save.screenshot;
  const title = displayTitle(save);
  const kind = saveKind(save);
  const play = formatSlotTime(save.play_time_secs);
  const size = formatBytes(save.size_bytes);
  const loadable = canLoad && !save.is_backup && kind !== 'persistent' && Boolean(save.load_slot_id);

  return (
    <>
      {thumb && (
        <div className="save-detail-shot">
          <img src={thumb} alt="" />
        </div>
      )}
      <div className="save-detail-body">
        <div className="save-detail-title-row">
          <h2>{title}</h2>
          {kind !== 'manual' && (
            <span className={`save-kind-badge save-kind-${kind}`}>{kindBadge(kind)}</span>
          )}
        </div>
        <div className="save-detail-actions">
          {loadable && (
            <button
              type="button"
              className="btn-primary"
              disabled={busyId === save.id}
              onClick={() => onLoad(save)}
            >
              Load this save
            </button>
          )}
          {save.is_backup ? (
            confirmRestoreId === save.id ? (
              <div className="save-restore-confirm">
                <p>{restoreQuestion(kind)}</p>
                <div className="save-restore-actions">
                  <button
                    type="button"
                    className="btn-secondary"
                    disabled={busyId === save.id}
                    onClick={() => void onRestore(save)}
                  >
                    {busyId === save.id ? '…' : 'Restore'}
                  </button>
                  <button type="button" className="btn-outline" onClick={() => onSelectRestore(null)}>
                    Cancel
                  </button>
                </div>
              </div>
            ) : (
              <button type="button" className="btn-outline" onClick={() => onSelectRestore(save.id)}>
                {kind === 'file' ? 'Restore file' : 'Restore backup'}
              </button>
            )
          ) : (
            kind !== 'persistent' && (
              <button
                type="button"
                className="btn-outline"
                aria-disabled={busyId === save.id}
                aria-label={busyId === save.id ? 'Backing up' : undefined}
                onClick={() => void onBackup(save)}
              >
                {busyId === save.id ? '…' : 'Back up'}
              </button>
            )
          )}
        </div>
        <dl className="save-detail-facts">
          <dt>Saved</dt>
          <dd>{save.timestamp ? formatDateTime(save.timestamp) : 'Unknown'}</dd>
          {showSaves && save.load_slot_id && (
            <>
              <dt>Slot</dt>
              <dd>
                <code>{save.load_slot_id}</code>
              </dd>
            </>
          )}
          {play && (
            <>
              <dt>Played when saved</dt>
              <dd>{play}</dd>
            </>
          )}
          {size && (
            <>
              <dt>Size</dt>
              <dd>{size}</dd>
            </>
          )}
          {save.save_dir && (
            <>
              <dt>Folder</dt>
              <dd>
                <button
                  type="button"
                  className="save-dir-link"
                  onClick={() => onCopyPath(save.save_dir!)}
                >
                  {save.save_dir}
                </button>
              </dd>
            </>
          )}
          <dt>File</dt>
          <dd>
            <button
              type="button"
              className={`save-dir-link${showSaves ? '' : ' is-label'}`}
              onClick={() => onCopyPath(save.file_path)}
            >
              {showSaves ? save.file_path.split(/[\\/]/).pop() || save.slot_name : 'Copy file path'}
            </button>
          </dd>
        </dl>
      </div>
    </>
  );
}

import { useCloudSync } from '../utils/cloudSync';
import { Channel } from '@tauri-apps/api/core';
import { LibraryUpdatesDialog, type CheckProgress } from '../components/LibraryUpdatesDialog';
import { useEffect, useMemo, useState, useCallback, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router-dom';
import { runLibraryUpdateCheck } from '../hooks/useAutoUpdateChecks';
import { useLibraryStore } from '../stores/libraryStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useShelvesStore } from '../stores/shelvesStore';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { GameCard } from '../components/GameCard';
import { GameCardSkeleton } from '../components/GameCardSkeleton';
import { SearchBar } from '../components/SearchBar';
import { VirtualShelf } from '../components/VirtualShelf';
import { ImportModal } from '../components/ImportModal';
import { BatchImportModal } from '../components/BatchImportModal';
import { VndbMatchModal } from '../components/VndbMatchModal';
import { ICloudPullModal } from '../components/ICloudPullModal';
import { UpdateWizard } from '../components/UpdateWizard';
import { Game } from '../types';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import type { BatchUpdateCheckResult } from '../types';
import { showToast } from '../utils/toast';
import {
  matchesFilters,
  sortGames,
  collectPopularTags,
} from '../utils/libraryFilter';
import { formatError, openInFileManager } from '../utils/paths';
import { IconHelpCircle } from '../components/Icons';
import './Library.css';

const READING_PREVIEW = 6;

function isImportPath(p: string): boolean {
  if (!p) return false;
  if (/\.(rar|7z)$/i.test(p)) return false;
  return true;
}

export function Library() {
  const navigate = useNavigate();
  const {
    games,
    fetchGames,
    loading,
    error,
    clearError,
    searchQuery,
    statusFilter,
    engineFilter,
    workStatusFilter,
    tagFilters,
    ratingFilter,
    hasUpdateOnly,
    unlinkedOnly,
    activeListId,
    setActiveListId,
    clearFilters,
    pendingUpdateIds,
    fetchPendingUpdates,
    libraryPath,
    fetchLibraryPath,
  } = useLibraryStore();

  const showStory = useUiPrefsStore(s => s.spoilerAccess.story === true);
  const viewMode = useUiPrefsStore((s) => s.viewMode);
  const sortBy = useUiPrefsStore((s) => s.sortBy);
  const sortOrder = useUiPrefsStore((s) => s.sortOrder);
  const cloud = useCloudSync();

  const lists = useShelvesStore((s) => s.lists);
  const fetchLists = useShelvesStore((s) => s.fetchLists);

  const [isImportOpen, setIsImportOpen] = useState(false);
  const [isBatchImportOpen, setIsBatchImportOpen] = useState(false);
  const [batchInitialPaths, setBatchInitialPaths] = useState<string[] | null>(null);
  const [vndbMatchQueue, setVndbMatchQueue] = useState<Game[]>([]);
  const [importQueue, setImportQueue] = useState<string[]>([]);
  const importQueueRef = useRef<string[]>([]);
  const multiImportSession = useRef(false);
  const [importSourcePath, setImportSourcePath] = useState<string | null>(null);
  const [queueRemaining, setQueueRemaining] = useState(0);
  const [updateTarget, setUpdateTarget] = useState<Game | null>(null);
  const [updateSourcePath, setUpdateSourcePath] = useState<string | null>(null);
  const [showAllReading, setShowAllReading] = useState(false);
  const [checkingAll, setCheckingAll] = useState(false);
  const [isICloudModalOpen, setIsICloudModalOpen] = useState(false);
  /** Titles from Spark to look up on VNDB, once the reader has closed the list of what failed. */
  const [sparkMatches, setSparkMatches] = useState<Game[]>([]);
  const [matchSpark, setMatchSpark] = useState(true);
  /** The same choice, kept for each time the window is open. An import that is still going on when
      the window closes goes by the choice it closed with, not by the next one, which starts ticked. */
  const sparkWindow = useRef({ wantsMatch: true });
  const chooseSparkMatch = (wanted: boolean) => {
    sparkWindow.current.wantsMatch = wanted;
    setMatchSpark(wanted);
  };
  const closeSparkWindow = () => {
    setIsICloudModalOpen(false);
    setSparkMatches([]);
    sparkWindow.current = { wantsMatch: true };
    setMatchSpark(true);
  };

  const updateIds = useMemo(() => new Set(pendingUpdateIds), [pendingUpdateIds]);

  useEffect(() => {
    importQueueRef.current = importQueue;
    setQueueRemaining(importQueue.length);
  }, [importQueue]);

  useEffect(() => {
    fetchGames();
    void fetchLists();
    void fetchPendingUpdates();
    void fetchLibraryPath();
  }, [fetchGames, fetchLists, fetchPendingUpdates, fetchLibraryPath]);

  // Drop stale list selection if the list was deleted
  useEffect(() => {
    if (activeListId && lists.length > 0 && !lists.some((l) => l.id === activeListId)) {
      setActiveListId(null);
    }
  }, [activeListId, lists, setActiveListId]);

  const listGameIds = useMemo(() => {
    if (!activeListId) return null;
    const list = lists.find((l) => l.id === activeListId);
    return list ? list.game_ids : [];
  }, [activeListId, lists]);

  const activeList = useMemo(
    () => (activeListId ? lists.find((l) => l.id === activeListId) ?? null : null),
    [activeListId, lists]
  );

  const hasBrowseNarrowing =
    Boolean(searchQuery.trim()) ||
    statusFilter !== 'all' ||
    engineFilter !== 'all' ||
    workStatusFilter !== 'all' ||
    tagFilters.length > 0 ||
    ratingFilter !== 'all' ||
    hasUpdateOnly ||
    unlinkedOnly ||
    Boolean(activeListId);

  const filteredGames = useMemo(() => {
    const filtered = games.filter((g) =>
      matchesFilters({ ...g, tags: showStory ? g.tags : [] }, {
        searchQuery,
        statusFilter,
        engineFilter,
        workStatusFilter,
        tagFilters: showStory ? tagFilters : [],
        ratingFilter,
        hasUpdateOnly,
        unlinkedOnly,
        listGameIds,
        updateIds,
      })
    );
    return sortGames(filtered, sortBy, sortOrder);
  }, [
    games,
    showStory,
    searchQuery,
    statusFilter,
    engineFilter,
    workStatusFilter,
    tagFilters,
    ratingFilter,
    hasUpdateOnly,
    unlinkedOnly,
    listGameIds,
    updateIds,
    sortBy,
    sortOrder,
  ]);

  // Quick-access rail only when browsing the full shelf (not narrowed)
  const readingRail = useMemo(() => {
    if (hasBrowseNarrowing) return [];
    const reading = games.filter((g) => g.status === 'reading');
    reading.sort((a, b) => {
      const ta = a.last_played ? new Date(a.last_played).getTime() : 0;
      const tb = b.last_played ? new Date(b.last_played).getTime() : 0;
      return tb - ta;
    });
    return reading;
  }, [games, hasBrowseNarrowing]);

  const readingShown = useMemo(() => {
    if (showAllReading || readingRail.length <= READING_PREVIEW) return readingRail;
    return readingRail.slice(0, READING_PREVIEW);
  }, [readingRail, showAllReading]);

  // Main shelf: when showing currently-reading rail, omit those ids to avoid double listing
  const shelfGames = useMemo(() => {
    if (readingRail.length === 0 || hasBrowseNarrowing) return filteredGames;
    const readingIds = new Set(readingRail.map((g) => g.id));
    return filteredGames.filter((g) => !readingIds.has(g.id));
  }, [filteredGames, readingRail, hasBrowseNarrowing]);

  const popularTags = useMemo(() => collectPopularTags(games, 24), [games]);

  const openBatchImport = useCallback((paths: string[] | null = null) => {
    setBatchInitialPaths(paths && paths.length > 0 ? paths : null);
    setIsBatchImportOpen(true);
  }, []);

  const openImportQueue = useCallback((paths: string[]) => {
    const valid = paths.filter(isImportPath);
    if (valid.length === 0) return;
    if (valid.length > 1) {
      openBatchImport(valid);
      return;
    }
    const single = valid[0];
    if (isTauri()) {
      void safeInvoke<boolean>('check_folder_is_batch', { path: single })
        .then((isBatch) => {
          if (isBatch) {
            openBatchImport([single]);
          } else {
            multiImportSession.current = false;
            setImportQueue([]);
            setImportSourcePath(single);
            setIsImportOpen(true);
          }
        })
        .catch(() => {
          multiImportSession.current = false;
          setImportQueue([]);
          setImportSourcePath(single);
          setIsImportOpen(true);
        });
      return;
    }
    multiImportSession.current = false;
    setImportQueue([]);
    setImportSourcePath(single);
    setIsImportOpen(true);
  }, [openBatchImport]);

  useEffect(() => {
    // Pause Library's global drag-drop listener whenever an import modal is open
    // so drops aren't handled twice simultaneously.
    if (!isTauri() || isImportOpen || isBatchImportOpen || vndbMatchQueue.length > 0) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { getCurrentWebview } = await import('@tauri-apps/api/webview');
        const un = await getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type !== 'drop') return;
          const paths = (event.payload.paths ?? []).filter(isImportPath);
          if (paths.length === 0) return;
          openImportQueue(paths);
        });
        if (cancelled) void Promise.resolve(un() as unknown).catch(() => {});
        else unlisten = un;
      } catch {
        /* ignore */
      }
    })();
    return () => {
      cancelled = true;
      if (unlisten) void Promise.resolve(unlisten() as unknown).catch(() => {});
    };
  }, [openImportQueue, isImportOpen, isBatchImportOpen, vndbMatchQueue.length]);

  const location = useLocation();
  useEffect(() => {
    const mode = location.state?.importMode;
    if (mode !== 'single' && mode !== 'batch') return;
    // Consume the route request once, so Back never reopens an old dialog.
    navigate('/', { replace: true, state: null });
    if (isImportOpen || isBatchImportOpen) return;
    if (mode === 'batch') openBatchImport(null);
    else setIsImportOpen(true);
  }, [location.state, navigate, openBatchImport, isImportOpen, isBatchImportOpen]);

  const advanceImportQueue = useCallback(() => {
    setImportQueue((q) => {
      if (q.length === 0) {
        setImportSourcePath(null);
        setIsImportOpen(false);
        multiImportSession.current = false;
        return q;
      }
      const [next, ...rest] = q;
      setImportSourcePath(next);
      setIsImportOpen(true);
      return rest;
    });
  }, []);

  const handleImportComplete = async (game: Game) => {
    await fetchGames();
    void fetchPendingUpdates();
    void fetchLists();
    const remaining = importQueueRef.current.length;
    if (remaining > 0) {
      showToast(`${remaining} left in import queue`, 'info');
      advanceImportQueue();
      return;
    }
    setImportSourcePath(null);
    setIsImportOpen(false);
    if (multiImportSession.current) {
      multiImportSession.current = false;
      showToast('Import queue finished', 'success');
      return;
    }
    if (game?.id) {
      navigate(`/game/${game.id}`);
    }
  };

  const [checkOpen, setCheckOpen] = useState(false);
  const [progress, setProgress] = useState<CheckProgress | null>(null);
  const [checkResult, setCheckResult] = useState<BatchUpdateCheckResult | null>(null);
  const [checkError, setCheckError] = useState<string | null>(null);
  const [downloadUrl, setDownloadUrl] = useState<string | null>(null);

  const handleCheckAllUpdates = async () => {
    setCheckOpen(true);
    if (checkingAll) return;
    setProgress(null);
    setCheckError(null);
    setCheckResult(null);
    setCheckingAll(true);
    setAdoptableUpdates([]);
    try {
      const onProgress = isTauri() ? new Channel<CheckProgress>(setProgress) : undefined;
      // Shares the automatic check's run, so a manual check never duplicates one in progress.
      const res = isTauri()
        ? await runLibraryUpdateCheck(onProgress)
        : await safeInvoke<BatchUpdateCheckResult>('check_all_game_updates', { onProgress });
      if (!res) throw new Error('Update check did not return a result.');
      setCheckResult(res);
      await fetchPendingUpdates();
      const { checked, found, errors } = res;

      const currentGames = useLibraryStore.getState().games;
      const gamesMap = new Map(currentGames.map((g) => [g.id, g]));
      const unknownVerMatches: { game_id: string; title: string; version: string }[] = [];
      for (const item of res?.results || []) {
        if (!item.current_version && item.remote_version && item.remote_version.trim()) {
          const g = gamesMap.get(item.game_id);
          if (g && (!g.version || !g.version.trim())) {
            unknownVerMatches.push({
              game_id: item.game_id,
              title: g.title,
              version: item.remote_version.trim(),
            });
          }
        }
      }
      if (unknownVerMatches.length > 0) {
        setAdoptableUpdates(unknownVerMatches);
      }

      if (checked && errors === checked) {
        showToast(`All ${checked} update checks failed. Check your connection and source links.`, 'error');
      } else if (found) {
        showToast(`${found} update${found === 1 ? '' : 's'} available`, 'success');
      }
    } catch (e) {
      setCheckError(formatError(e));
    } finally {
      setCheckingAll(false);
    }
  };

  const [adoptableUpdates, setAdoptableUpdates] = useState<
    { game_id: string; title: string; version: string }[]
  >([]);
  const [adoptingBusy, setAdoptingBusy] = useState(false);

  const handleAdoptAll = async () => {
    if (adoptableUpdates.length === 0) return;
    setAdoptingBusy(true);
    try {
      const count = await safeInvoke<number>('adopt_all_remote_versions', {
        items: adoptableUpdates.map((u) => ({ game_id: u.game_id, version: u.version })),
      });
      showToast(
        `Saved the version of ${count} title${count === 1 ? '' : 's'}`,
        'success'
      );
      setAdoptableUpdates([]);
      await fetchGames();
      await fetchPendingUpdates();
    } catch (e) {
      showToast(e instanceof Error ? e.message : String(e), 'error');
    } finally {
      setAdoptingBusy(false);
    }
  };

  const openImport = (path?: string | null) => {
    if (path) openImportQueue([path]);
    else {
      multiImportSession.current = false;
      setImportQueue([]);
      setImportSourcePath(null);
      setIsImportOpen(true);
    }
  };

  const onHtmlDrop = (e: React.DragEvent) => {
    e.preventDefault();
    if (isTauri()) return;
    const files = Array.from(e.dataTransfer.files || []);
    const paths = files
      .map((f) => (f as File & { path?: string }).path)
      .filter((p): p is string => Boolean(p && isImportPath(p)));
    if (paths.length === 0) return;
    openImportQueue(paths);
  };

  const handleOpenLibraryFolder = async () => {
    let p = libraryPath;
    if (!p) {
      try {
        p = (await safeInvoke<string | null>('get_library_path')) ?? '';
      } catch {
        p = '';
      }
    }
    if (!p) {
      showToast('Library folder not set or not found', 'error');
      return;
    }
    try {
      await openInFileManager(p);
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const isEmptyLibrary = games.length === 0;
  const isEmptyList = Boolean(activeList) && (activeList?.game_ids.length ?? 0) === 0;
  const isEmptyFilter = !isEmptyLibrary && !isEmptyList && filteredGames.length === 0;

  return (
    <div
      className="library"
      onDragOver={(e) => {
        e.preventDefault();
      }}
      onDrop={onHtmlDrop}
    >
      <header className="library-top">
        <div className="library-identity">
          <p className="library-kicker">{activeList && 'Collection'}</p>
          <h1 className="library-title">{activeList ? activeList.name : 'Library'}</h1>
        </div>
        {!isEmptyLibrary && (
          <div className="library-update-actions" role="group" aria-label="Library updates">
            <button
              type="button"
              className="btn-outline"
              title="Check every linked title, including titles outside the current view"
              onClick={() => void handleCheckAllUpdates()}
              aria-haspopup="dialog"
            >
              {checkingAll ? 'View check progress…' : 'Check library for updates'}
            </button>
            {!checkingAll && !checkOpen && (checkResult || checkError) && (
              <button type="button" className="btn-outline" onClick={() => setCheckOpen(true)}>
                Last results
              </button>
            )}
            {(pendingUpdateIds.length > 0 || hasUpdateOnly) && (
              <button
                type="button"
                className="library-updates-pill"
                onClick={() => useLibraryStore.getState().setHasUpdateOnly(!hasUpdateOnly)}
                aria-pressed={hasUpdateOnly}
                aria-label={`Filter by updates (${pendingUpdateIds.length} in library)`}
                title={hasUpdateOnly ? 'Remove update filter' : 'Filter this view by available updates'}
              >
                <span className="library-updates-count">{pendingUpdateIds.length}</span>
                update{pendingUpdateIds.length === 1 ? '' : 's'}
              </button>
            )}
          </div>
        )}
        <div className="library-top-actions">
          {activeList && (
            <button
              type="button"
              className="btn-outline"
              onClick={() => useCollectionEditorStore.getState().openManage(activeList.id)}
            >
              Edit collection
            </button>
          )}
          {cloud.enabled && cloud.isSpark && (
            <button
              type="button"
              className="btn-outline"
              onClick={() => setIsICloudModalOpen(true)}
              title="Import visual novels and saves from Spark (iCloud Drive)"
            >
              Import Spark saves
            </button>
          )}
          <button
            type="button"
            className="btn-outline library-open-folder"
            onClick={() => void handleOpenLibraryFolder()}
            title="Open your library folder"
          >
            Open folder
          </button>
          <button type="button" className="btn-primary library-add" onClick={() => openImport()}>
            Add title
          </button>
          <button
            type="button"
            className="nav-help-btn"
            onClick={() => useUiPrefsStore.getState().openHelpModal()}
            title="Help and shortcuts (?)"
            aria-label="Help and shortcuts"
          >
            <IconHelpCircle size={18} />
          </button>
        </div>
      </header>

      {adoptableUpdates.length > 0 && (
        <div className="library-alert library-notice" role="region" aria-label="Missing version numbers">
          <div>
            <strong>
              {adoptableUpdates.length === 1
                ? '1 title has no version number'
                : `${adoptableUpdates.length} titles have no version number`}
            </strong>
            <p>
              The latest versions online are {adoptableUpdates.slice(0, 3).map(u => `${u.title} ${u.version}`).join(', ')}{adoptableUpdates.length > 3 ? ' and more' : ''}. If that’s what you have, save them, and VNCove can tell you when there’s a newer one.
            </p>
          </div>
          <div className="library-alert-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => void handleAdoptAll()}
              disabled={adoptingBusy}
            >
              {adoptingBusy ? 'Saving…' : adoptableUpdates.length === 1 ? 'I have this version' : 'I have these versions'}
            </button>
            <button
              type="button"
              className="btn-outline"
              onClick={() => setAdoptableUpdates([])}
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      {!isEmptyLibrary && (
        <SearchBar resultCount={filteredGames.length} popularTags={popularTags} />
      )}

      {error && (
        <div className="library-alert" role="alert">
          <p>{error}</p>
          <div className="library-alert-actions">
            <button
              type="button"
              className="btn-secondary"
              onClick={() => {
                clearError();
                void fetchGames();
              }}
            >
              Retry
            </button>
            <button type="button" className="btn-outline" onClick={clearError}>
              Dismiss
            </button>
          </div>
        </div>
      )}

      {loading ? (
        <GameCardSkeleton count={6} compact={viewMode === 'list'} />
      ) : isEmptyLibrary ? (
        <div className="library-empty library-empty-hero">
          <div className="empty-shelf" aria-hidden>
            <span />
            <span />
            <span />
          </div>
          <h2>Nothing in your library yet</h2>
          <p>
            {cloud.enabled && cloud.isSpark
              ? 'Add a game from a folder or ZIP file, or bring in your Spark saves from iCloud Drive.'
              : 'Add a game from a folder or ZIP file.'}
          </p>
          <div className="library-empty-actions">
            <button type="button" className="btn-primary" onClick={() => openImport()}>
              Add your first title
            </button>
            <button type="button" className="btn-outline" onClick={() => openBatchImport(null)}>
              Add several titles…
            </button>
            <button type="button" className="btn-outline" onClick={() => void handleOpenLibraryFolder()}>
              Open library folder
            </button>
            {cloud.enabled && cloud.isSpark && (
              <button type="button" className="btn-outline" onClick={() => setIsICloudModalOpen(true)}>
                Import Spark saves
              </button>
            )}
          </div>
        </div>
      ) : isEmptyList ? (
        <div className="library-empty library-empty-hero">
          <h2>This collection is empty</h2>
          <p>Pick titles from your library to add them here.</p>
          <div className="library-empty-actions">
            <button
              type="button"
              className="btn-primary"
              onClick={() => {
                if (activeListId) {
                  useCollectionEditorStore.getState().openManage(activeListId);
                }
              }}
            >
              Add titles
            </button>
            <button type="button" className="btn-secondary" onClick={() => setActiveListId(null)}>
              Back to all titles
            </button>
          </div>
        </div>
      ) : isEmptyFilter ? (
        <div className="library-empty library-empty-hero">
          <h2>No titles match</h2>
          <p>Try clearing search or filters to see more of your library.</p>
          <button type="button" className="btn-secondary" onClick={clearFilters}>
            Clear filters
          </button>
        </div>
      ) : (
        <div className={`library-bento${viewMode === 'list' ? ' is-list' : ''}`}>
          {readingShown.length > 0 && (
            <section className="bento-reading" aria-label="Currently reading">
              <div className="bento-reading-head">
                <h2>Currently reading</h2>
                <div className="bento-reading-actions">
                  <span>{readingRail.length} unfinished</span>
                  {readingRail.length > READING_PREVIEW && (
                    <button
                      type="button"
                      className="btn-outline bento-show-all"
                      onClick={() => setShowAllReading((v) => !v)}
                    >
                      {showAllReading ? 'Show fewer' : `Show all (${readingRail.length})`}
                    </button>
                  )}
                </div>
              </div>
              {viewMode === 'grid' ? (
                <div className="bento-reading-row">
                  {readingShown.map((game, i) => (
                    <div
                      key={game.id}
                      className="bento-reading-item"
                      style={{ animationDelay: `${Math.min(i, 6) * 50}ms` }}
                    >
                      <GameCard
                        game={game}
                        featured
                        hasUpdate={updateIds.has(game.id)}
                      />
                    </div>
                  ))}
                </div>
              ) : (
                <div className="shelf-list bento-reading-list">
                  {readingShown.map((game) => (
                    <GameCard
                      key={game.id}
                      game={game}
                      compact
                      hasUpdate={updateIds.has(game.id)}
                    />
                  ))}
                </div>
              )}
            </section>
          )}

          {(shelfGames.length > 0 || (!readingRail.length && filteredGames.length > 0)) && (
            <section className="bento-shelf" aria-label="Full library">
              <div className="shelf-label">
                <h2>
                  {activeList
                    ? 'In this collection'
                    : readingRail.length > 0
                      ? 'Also in your library'
                      : 'Titles'}
                </h2>
                <span>{shelfGames.length}</span>
              </div>
              <VirtualShelf
                games={shelfGames}
                mode={viewMode}
                updateIds={updateIds}
              />
            </section>
          )}
        </div>
      )}

      <ImportModal
        isOpen={isImportOpen}
        initialSourcePath={importSourcePath}
        onClose={() => {
          if (queueRemaining > 0) {
            const ok = window.confirm(
              `Cancel the rest of the import queue (${queueRemaining} left)?`
            );
            if (!ok) return;
          }
          setIsImportOpen(false);
          setImportSourcePath(null);
          setImportQueue([]);
          multiImportSession.current = false;
        }}
        onComplete={handleImportComplete}
        onOpenExisting={(g) => {
          if (importQueueRef.current.length > 0) {
            showToast(`“${g.title}” is already in your library, skipping`, 'info');
            advanceImportQueue();
            return;
          }
          setIsImportOpen(false);
          setImportSourcePath(null);
          navigate(`/game/${g.id}`);
        }}
        onUpdateExisting={(g, sourcePath) => {
          // Pause queue for intentional update; user continues remaining after wizard
          setIsImportOpen(false);
          setImportSourcePath(null);
          setUpdateTarget(g);
          setUpdateSourcePath(sourcePath);
        }}
        onSwitchToBatch={(paths) => openBatchImport(paths ?? null)}
      />
      <BatchImportModal
        isOpen={isBatchImportOpen}
        initialPaths={batchInitialPaths}
        onClose={() => {
          setIsBatchImportOpen(false);
          setBatchInitialPaths(null);
        }}
        onComplete={async (summary, startVndbMatch) => {
          await fetchGames();
          void fetchPendingUpdates();
          void fetchLists();
          if (startVndbMatch && summary?.importedGames?.length > 0) {
            setVndbMatchQueue(summary.importedGames);
          }
        }}
      />
      <VndbMatchModal
        isOpen={vndbMatchQueue.length > 0}
        games={vndbMatchQueue}
        onClose={() => setVndbMatchQueue([])}
        onLinked={() => {
          void fetchGames();
        }}
      />
      <ICloudPullModal
        isOpen={isICloudModalOpen && cloud.enabled && cloud.isSpark}
        matchVndb={matchSpark}
        onMatchVndb={chooseSparkMatch}
        hasMatchesWaiting={sparkMatches.length > 0}
        onClose={() => {
          if (sparkWindow.current.wantsMatch) setVndbMatchQueue(sparkMatches);
          closeSparkWindow();
        }}
        onSuccess={async ({ hasFailures, added: ids }) => {
          const from = sparkWindow.current;
          await fetchGames();
          // Never by what the library has more of now: that can be from an import that wasn't to be looked up.
          const added = useLibraryStore.getState().games.filter((g) => ids.includes(g.id) && !g.vndb_id);
          if (from !== sparkWindow.current) {
            // Closed while the library loaded. What waited until then is already in the queue.
            if (from.wantsMatch && added.length > 0) setVndbMatchQueue((queue) => [...queue, ...added]);
            return;
          }
          const matches = [...sparkMatches, ...added];
          if (hasFailures || matches.length === 0 || !from.wantsMatch) {
            setSparkMatches(matches);
            return;
          }
          closeSparkWindow();
          setVndbMatchQueue(matches);
        }}
      />
      {checkOpen && (
        <LibraryUpdatesDialog
          games={games}
          progress={progress}
          result={checkResult}
          error={checkError}
          onClose={() => setCheckOpen(false)}
          onRetry={handleCheckAllUpdates}
          onUpdate={(game, url) => {
            setCheckOpen(false);
            setDownloadUrl(url);
            setUpdateTarget(game);
          }}
        />
      )}
      {updateTarget && (
        <UpdateWizard
          isOpen
          game={updateTarget}
          initialSourcePath={updateSourcePath}
          downloadUrl={downloadUrl}
          remoteVersion={!updateSourcePath ? checkResult?.results.find(item => item.game_id === updateTarget.id)?.remote_version : null}
          onClose={() => {
            setDownloadUrl(null);
            setUpdateTarget(null);
            setUpdateSourcePath(null);
            if (importQueueRef.current.length > 0) {
              advanceImportQueue();
            }
          }}
          onComplete={async (g) => {
            setDownloadUrl(null);
            setUpdateTarget(null);
            setUpdateSourcePath(null);
            setCheckResult(null);
            await fetchGames();
            void fetchPendingUpdates();
            if (importQueueRef.current.length > 0) {
              showToast('Update applied. Continuing the import queue', 'info');
              advanceImportQueue();
              return;
            }
            if (g?.id && !multiImportSession.current) navigate(`/game/${g.id}`);
          }}
        />
      )}
    </div>
  );
}

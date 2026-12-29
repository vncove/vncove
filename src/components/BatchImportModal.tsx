import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { useShelvesStore } from '../stores/shelvesStore';
import {
  BatchImportFailure,
  BatchImportProgress,
  BatchImportRequest,
  BatchImportSummary,
  BatchScanCandidate,
  BatchScanProgress,
  BatchScanSummary,
} from '../types';
import { engineLabel } from '../utils/engine';
import { showToast } from '../utils/toast';
import { IconDropTray, IconFolder } from './Icons';
import { ModalDialog } from './ModalDialog';
import './BatchImportModal.css';

type Step = 'pick' | 'scanning' | 'review' | 'importing' | 'summary';
type FilterTab = 'all' | 'new' | 'updates' | 'installed' | 'low';

interface BatchImportModalProps {
  isOpen: boolean;
  onClose: () => void;
  /** Optional paths to scan immediately when opened (e.g. from multi-drop or folder pick). */
  initialPaths?: string[] | null;
  /** Called after one or more games are imported so Library can refresh and optionally launch VNDB matching. */
  onComplete: (summary: BatchImportSummary, startVndbMatch?: boolean) => void | Promise<void>;
}

function detach(un: () => void) {
  try {
    void Promise.resolve(un() as unknown).catch(() => {});
  } catch {
    /* ignore */
  }
}

function statusBadgeLabel(c: BatchScanCandidate): string {
  switch (c.status) {
    case 'new':
      return c.confidence === 'low' ? 'Unrecognized' : 'New';
    case 'already_installed':
      return 'In library';
    case 'update':
      return 'Update';
    case 'demo_upgrade':
      return 'Full version of demo';
    case 'demo_companion':
      return 'Demo';
    case 'locked':
      return 'Has a password';
    default:
      return c.status;
  }
}

export function BatchImportModal({
  isOpen,
  onClose,
  initialPaths = null,
  onComplete,
}: BatchImportModalProps) {
  const lists = useShelvesStore((s) => s.lists);

  const [step, setStep] = useState<Step>('pick');
  const [isDragging, setIsDragging] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [manualPath, setManualPath] = useState('');
  const [showPastePath, setShowPastePath] = useState(false);

  // Scanning state
  const scanIdRef = useRef<string | null>(null);
  const cancelRequestedRef = useRef(false);
  const [scanProgress, setScanProgress] = useState<BatchScanProgress | null>(null);
  const [scanCancelled, setScanCancelled] = useState(false);
  const [candidates, setCandidates] = useState<BatchScanCandidate[]>([]);
  const [unsupportedArchives, setUnsupportedArchives] = useState<string[]>([]);

  // Review & triage state
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [titleOverrides, setTitleOverrides] = useState<Record<string, string>>({});
  const [filterTab, setFilterTab] = useState<FilterTab>('all');
  const [searchText, setSearchText] = useState('');

  // Batch options
  const [copyFolders, setCopyFolders] = useState(false);
  const [sandboxed, setSandboxed] = useState(true);
  const [matchVndbAfter, setMatchVndbAfter] = useState(true);
  /** What the reader called a different game than the title that has saves for it. */
  const [otherGames, setOtherGames] = useState<Set<string>>(new Set());
  const [collectionId, setCollectionId] = useState<string>('');

  // Importing & summary state
  const [importProgress, setImportProgress] = useState<BatchImportProgress | null>(null);
  const [summary, setSummary] = useState<BatchImportSummary | null>(null);
  const [cancelling, setCancelling] = useState(false);

  const lastInitialKey = useRef<string | null>(null);

  const resetAll = useCallback(() => {
    scanIdRef.current = null;
    cancelRequestedRef.current = false;
    setStep('pick');
    setError(null);
    setManualPath('');
    setShowPastePath(false);
    setScanProgress(null);
    setScanCancelled(false);
    setCandidates([]);
    setUnsupportedArchives([]);
    setSelectedIds(new Set());
    setTitleOverrides({});
    setFilterTab('all');
    setSearchText('');
    setCopyFolders(false);
    setSandboxed(true);
    setMatchVndbAfter(true);
    setOtherGames(new Set());
    setCollectionId('');
    setImportProgress(null);
    setSummary(null);
    setCancelling(false);
  }, []);

  const startScan = useCallback(async (paths: string[]) => {
    const cleaned = paths.map((p) => p.trim()).filter(Boolean);
    if (cleaned.length === 0) return;

    const scanId = `scan-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    scanIdRef.current = scanId;
    cancelRequestedRef.current = false;
    setError(null);
    setScanCancelled(false);
    setCandidates([]);
    setUnsupportedArchives([]);
    setSelectedIds(new Set());
    setTitleOverrides({});
    setScanProgress({
      scanId,
      scannedDirs: 0,
      foundCount: 0,
      unsupportedArchives: 0,
      currentPath: cleaned[0],
    });
    setStep('scanning');
    setCancelling(false);

    try {
      const res = await safeInvoke<BatchScanSummary>('scan_batch_sources', {
        paths: cleaned,
        scanId,
      });
      if (scanIdRef.current !== scanId) return;

      const found = res?.candidates ?? [];
      setCandidates(found);
      setUnsupportedArchives(res?.unsupportedArchives ?? []);
      setScanCancelled(Boolean(res?.cancelled || cancelRequestedRef.current));
      setSelectedIds(new Set(found.filter((c) => c.selected_by_default).map((c) => c.id)));
      setFilterTab('all');
      setStep('review');
    } catch (e) {
      if (scanIdRef.current !== scanId) return;
      setError(e instanceof Error ? e.message : String(e));
      setStep('pick');
    } finally {
      setCancelling(false);
    }
  }, []);

  // Reset or auto-start scan when modal opens
  useEffect(() => {
    if (!isOpen) {
      lastInitialKey.current = null;
      return;
    }
    const key = initialPaths && initialPaths.length > 0 ? initialPaths.join('\0') : '__empty__';
    if (lastInitialKey.current === key) return;
    lastInitialKey.current = key;
    resetAll();
    if (initialPaths && initialPaths.length > 0) {
      void startScan(initialPaths);
    }
  }, [isOpen, initialPaths, resetAll, startScan]);

  // Listen to backend streaming events while modal is open
  useEffect(() => {
    if (!isOpen || !isTauri()) return;
    let cancelled = false;
    const unlisteners: Array<() => void> = [];

    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        const u1 = await listen<BatchScanProgress>('batch-scan-progress', (ev) => {
          const p = ev.payload;
          if (p && p.scanId === scanIdRef.current) {
            setScanProgress(p);
          }
        });
        const u2 = await listen<BatchScanCandidate>('batch-scan-item', (ev) => {
          const item = ev.payload;
          if (!item) return;
          setScanProgress((prev) =>
            prev ? { ...prev, foundCount: prev.foundCount + 1 } : prev
          );
        });
        const u3 = await listen<BatchImportProgress>('batch-import-progress', (ev) => {
          if (ev.payload) setImportProgress(ev.payload);
        });
        if (cancelled) {
          detach(u1);
          detach(u2);
          detach(u3);
        } else {
          unlisteners.push(u1, u2, u3);
        }
      } catch {
        /* ignore outside Tauri */
      }
    })();

    return () => {
      cancelled = true;
      for (const u of unlisteners) detach(u);
    };
  }, [isOpen]);

  // Native drag-and-drop support directly on the pick screen (multiple ZIPs or folders)
  useEffect(() => {
    if (!isOpen || !isTauri() || step !== 'pick') return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { getCurrentWebview } = await import('@tauri-apps/api/webview');
        const un = await getCurrentWebview().onDragDropEvent((event) => {
          if (event.payload.type === 'over') {
            setIsDragging(true);
            return;
          }
          if (event.payload.type === 'leave') {
            setIsDragging(false);
            return;
          }
          if (event.payload.type === 'drop') {
            setIsDragging(false);
            const paths = event.payload.paths ?? [];
            if (paths.length > 0) void startScan(paths);
          }
        });
        if (cancelled) detach(un);
        else unlisten = un;
      } catch {
        /* ignore */
      }
    })();
    return () => {
      cancelled = true;
      if (unlisten) detach(unlisten);
    };
  }, [isOpen, step, startScan]);

  const counts = useMemo(() => {
    let newCount = 0;
    let updatesCount = 0;
    let installedCount = 0;
    let lowCount = 0;
    for (const c of candidates) {
      if (c.status === 'locked') continue;
      if (c.status === 'already_installed' || c.status === 'demo_companion') {
        installedCount++;
      } else if (c.status === 'update' || c.status === 'demo_upgrade') {
        updatesCount++;
      } else if (c.confidence === 'low') {
        lowCount++;
      } else {
        newCount++;
      }
    }
    return { all: candidates.length, newCount, updatesCount, installedCount, lowCount };
  }, [candidates]);

  const visibleCandidates = useMemo(() => {
    const q = searchText.trim().toLowerCase();
    return candidates.filter((c) => {
      if (filterTab === 'new' && !(c.status === 'new' && c.confidence === 'high')) return false;
      if (filterTab === 'updates' && !(c.status === 'update' || c.status === 'demo_upgrade'))
        return false;
      if (
        filterTab === 'installed' &&
        !(c.status === 'already_installed' || c.status === 'demo_companion')
      )
        return false;
      if (filterTab === 'low' && !(c.status === 'new' && c.confidence === 'low')) return false;
      if (q) {
        const displayTitle = (titleOverrides[c.id] ?? c.title).toLowerCase();
        if (
          !displayTitle.includes(q) &&
          !c.relative_path.toLowerCase().includes(q) &&
          !c.engine.toLowerCase().includes(q)
        ) {
          return false;
        }
      }
      return true;
    });
  }, [candidates, filterTab, searchText, titleOverrides]);

  const selectedList = useMemo(
    () => candidates.filter((c) => selectedIds.has(c.id)),
    [candidates, selectedIds]
  );

  const selectedFolderCount = useMemo(
    () => selectedList.filter((c) => !c.is_zip).length,
    [selectedList]
  );
  const selectedZipCount = selectedList.length - selectedFolderCount;

  if (!isOpen) return null;

  const handlePickFolder = async () => {
    if (!isTauri()) {
      setShowPastePath(true);
      return;
    }
    try {
      const picked = await safeInvoke<string | null>('pick_game_folder');
      if (picked) {
        await startScan([picked]);
      }
    } catch {
      setError('Could not open the folder picker.');
    }
  };

  const handlePickZips = async () => {
    if (!isTauri()) {
      setShowPastePath(true);
      return;
    }
    try {
      const picked = await safeInvoke<string[]>('pick_batch_zips');
      if (picked && picked.length > 0) {
        await startScan(picked);
      }
    } catch {
      setError('Could not open the file picker.');
    }
  };

  const handleCancelScan = async () => {
    if (!scanIdRef.current) return;
    cancelRequestedRef.current = true;
    setCancelling(true);
    try {
      await safeInvoke('cancel_batch_scan', { scanId: scanIdRef.current });
    } catch {
      /* ignore */
    }
  };

  const toggleOne = (id: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const selectVisible = () => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const c of visibleCandidates) if (c.status !== 'locked') next.add(c.id);
      return next;
    });
  };

  const deselectVisible = () => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      for (const c of visibleCandidates) next.delete(c.id);
      return next;
    });
  };

  const runCommit = async (itemsToImport: BatchScanCandidate[]) => {
    if (itemsToImport.length === 0) return;
    setError(null);
    setCancelling(false);
    setStep('importing');
    setImportProgress({
      completed: 0,
      total: itemsToImport.length,
      currentTitle: itemsToImport[0].title,
      stage: itemsToImport[0].is_zip ? 'extracting' : copyFolders ? 'copying' : 'importing',
      succeeded: 0,
      failed: 0,
    });

    const req: BatchImportRequest = {
      items: itemsToImport.map((c) => ({
        source_path: c.source_path,
        title: (titleOverrides[c.id] ?? c.title).trim() || c.title,
        engine: c.engine,
        version: c.version,
        is_zip: c.is_zip,
        join_game_id: c.joins && !otherGames.has(c.id) ? c.joins.id : null,
      })),
      copy_folders: copyFolders,
      sandboxed,
      collection_id: collectionId || null,
      auto_match_vndb: false,
    };

    try {
      const res = await safeInvoke<BatchImportSummary>('commit_batch_import', { request: req });
      setSummary(res);
      const importedCount = res?.importedGames?.length ?? 0;
      const failureCount = res?.failures?.length ?? 0;
      const shouldMatch = matchVndbAfter && importedCount > 0 && failureCount === 0 && !res?.cancelled;
      await onComplete(res, shouldMatch);

      if (failureCount === 0 && !res?.cancelled) {
        if (!shouldMatch) {
          showToast(
            `Added ${importedCount} title${importedCount === 1 ? '' : 's'}`,
            'success'
          );
        }
        onClose();
        return;
      }
      setStep('summary');
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setStep('review');
    } finally {
      setCancelling(false);
    }
  };

  const handleCancelImport = async () => {
    setCancelling(true);
    try {
      await safeInvoke('cancel_batch_import');
    } catch {
      /* ignore */
    }
  };

  const handleRetryFailures = async (failures: BatchImportFailure[]) => {
    const failedPaths = new Set(failures.map((f) => f.sourcePath));
    const retryItems = candidates.filter((c) => failedPaths.has(c.source_path));
    if (retryItems.length > 0) {
      await runCommit(retryItems);
    }
  };

  const itemFraction =
    importProgress && importProgress.itemTotal && importProgress.itemTotal > 0
      ? Math.min(1, (importProgress.itemCurrent ?? 0) / importProgress.itemTotal)
      : 0;
  const pct =
    importProgress && importProgress.total > 0
      ? Math.min(
          100,
          Math.round(((importProgress.completed + itemFraction) / importProgress.total) * 100)
        )
      : 0;
  const itemPct =
    importProgress && importProgress.itemTotal && importProgress.itemTotal > 0
      ? Math.min(100, Math.round(itemFraction * 100))
      : null;

  const subtitle =
    step === 'pick'
      ? 'Choose a folder or several ZIP files'
      : step === 'scanning'
        ? 'Looking for games…'
        : step === 'review'
          ? scanCancelled
            ? candidates.length === 0
              ? 'Scan stopped'
              : `Scan stopped · ${candidates.length} found · ${selectedList.length} selected`
            : `${candidates.length} found · ${selectedList.length} selected`
          : step === 'importing'
            ? `Adding ${importProgress?.completed ?? 0} of ${importProgress?.total ?? 0}`
            : 'Results';

  return (
    <ModalDialog
      isOpen={isOpen}
      title="Add several titles"
      subtitle={subtitle}
      onClose={onClose}
      busy={step === 'importing'}
      className="batch-import-modal"
    >
      {error && (
        <p className="modal-error" role="alert">
          {error}
        </p>
      )}

      {step === 'pick' && (
        <div className="batch-pick-body">
          <div
            className={`drop-zone ${isDragging ? 'dragging' : ''}`}
            onDragOver={(e) => {
              e.preventDefault();
              setIsDragging(true);
            }}
            onDragLeave={() => setIsDragging(false)}
            onDrop={(e) => {
              e.preventDefault();
              setIsDragging(false);
              if (isTauri()) return;
              const files = Array.from(e.dataTransfer.files || []);
              const paths = files
                .map((f) => (f as File & { path?: string }).path)
                .filter((p): p is string => Boolean(p));
              if (paths.length > 0) void startScan(paths);
            }}
          >
            <span className="drop-icon" aria-hidden>
              <IconDropTray size={24} />
            </span>
            <h3>{isDragging ? 'Release to scan' : 'Drop folders or ZIP files here'}</h3>
            <p>
              Choose several ZIP files at once, or scan a folder to find the games and ZIP files
              inside it.
            </p>
            <div className="drop-actions">
              <button
                type="button"
                className="submit-btn drop-choose"
                onClick={() => void handlePickZips()}
              >
                Choose ZIP files…
              </button>
              <button
                type="button"
                className="cancel-btn drop-choose"
                onClick={() => void handlePickFolder()}
              >
                <IconFolder size={15} />
                Scan a folder…
              </button>
            </div>
          </div>

          <div className="import-secondary">
            {!showPastePath ? (
              <button type="button" className="linkish" onClick={() => setShowPastePath(true)}>
                Paste a folder path…
              </button>
            ) : (
              <div className="manual-input-group">
                <input
                  type="text"
                  className="manual-path-input"
                  aria-label="Full path to library folder"
                  placeholder="/path/to/Visual Novels"
                  value={manualPath}
                  onChange={(e) => setManualPath(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && void startScan([manualPath])}
                  autoFocus
                />
                <div className="manual-input-actions">
                  <button
                    type="button"
                    className="cancel-btn"
                    onClick={() => setShowPastePath(false)}
                  >
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="submit-btn"
                    onClick={() => void startScan([manualPath])}
                    disabled={!manualPath.trim()}
                  >
                    Scan folder
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {step === 'scanning' && (
        <div className="batch-scanning-body">
          <div className="batch-scan-pulse" aria-hidden />
          <h3>Looking for games…</h3>
          <p className="batch-scan-stats">
            <strong>{scanProgress?.foundCount ?? 0}</strong> found ·{' '}
            {scanProgress?.scannedDirs ?? 0} folders checked
          </p>
          {scanProgress?.currentPath && (
            <p className="batch-scan-path" title={scanProgress.currentPath}>
              {scanProgress.currentPath}
            </p>
          )}
          <div className="batch-scan-actions">
            <button
              type="button"
              className="cancel-btn"
              onClick={() => void handleCancelScan()}
              disabled={cancelling}
            >
              {cancelling ? 'Stopping…' : 'Stop scan'}
            </button>
          </div>
        </div>
      )}

      {step === 'review' && (
        <div className="batch-review-body">
          {candidates.length === 0 ? (
            <div className="batch-empty">
              <p>
                {scanCancelled
                  ? 'Scan stopped.'
                  : 'No games or ZIP files were found in that folder.'}
              </p>
              {unsupportedArchives.length > 0 && (
                <p className="batch-unsupported-note">
                  Found {unsupportedArchives.length} <code>.rar</code> or <code>.7z</code> file
                  {unsupportedArchives.length === 1 ? '' : 's'}. Extract them first, then scan again.
                </p>
              )}
              <div className="batch-footer-actions">
                <button type="button" className="submit-btn" onClick={() => setStep('pick')}>
                  Choose another folder
                </button>
              </div>
            </div>
          ) : (
            <>
              <div className="batch-toolbar">
                <div className="batch-filter-pills" role="tablist" aria-label="Filter discovered titles">
                  <button
                    type="button"
                    role="tab"
                    aria-selected={filterTab === 'all'}
                    className={`batch-pill ${filterTab === 'all' ? 'active' : ''}`}
                    onClick={() => setFilterTab('all')}
                  >
                    All ({counts.all})
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={filterTab === 'new'}
                    className={`batch-pill ${filterTab === 'new' ? 'active' : ''}`}
                    onClick={() => setFilterTab('new')}
                  >
                    New ({counts.newCount})
                  </button>
                  {counts.updatesCount > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={filterTab === 'updates'}
                      className={`batch-pill ${filterTab === 'updates' ? 'active' : ''}`}
                      onClick={() => setFilterTab('updates')}
                    >
                      Updates ({counts.updatesCount})
                    </button>
                  )}
                  {counts.installedCount > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={filterTab === 'installed'}
                      className={`batch-pill ${filterTab === 'installed' ? 'active' : ''}`}
                      onClick={() => setFilterTab('installed')}
                    >
                      In library ({counts.installedCount})
                    </button>
                  )}
                  {counts.lowCount > 0 && (
                    <button
                      type="button"
                      role="tab"
                      aria-selected={filterTab === 'low'}
                      className={`batch-pill ${filterTab === 'low' ? 'active' : ''}`}
                      onClick={() => setFilterTab('low')}
                    >
                      Unrecognized ({counts.lowCount})
                    </button>
                  )}
                </div>

                <div className="batch-search-row">
                  <input
                    type="search"
                    className="batch-search-input"
                    aria-label="Filter discovered titles"
                    placeholder="Filter by title, folder or engine"
                    value={searchText}
                    onChange={(e) => setSearchText(e.target.value)}
                  />
                  <div className="batch-select-btns">
                    <button type="button" className="linkish" onClick={selectVisible}>
                      Select visible
                    </button>
                    <span aria-hidden>·</span>
                    <button type="button" className="linkish" onClick={deselectVisible}>
                      Clear
                    </button>
                  </div>
                </div>
              </div>

              {unsupportedArchives.length > 0 && (
                <div className="batch-unsupported-banner" role="note">
                  Skipped {unsupportedArchives.length} unsupported archive
                  {unsupportedArchives.length === 1 ? '' : 's'} (<code>.rar</code> /{' '}
                  <code>.7z</code>). Extract them first to include them.
                </div>
              )}

              <ul className="batch-list" aria-label="Discovered titles">
                {visibleCandidates.map((c, i) => {
                  const checked = selectedIds.has(c.id);
                  const displayTitle = titleOverrides[c.id] ?? c.title;
                  return (
                    <li
                      key={c.id}
                      className={`batch-row ${checked ? 'selected' : ''} batch-row-${c.status}`}
                    >
                      <label className="batch-row-check">
                        <input
                          type="checkbox"
                          checked={checked}
                          disabled={c.status === 'locked'}
                          aria-describedby={c.status === 'locked' ? `batch-reason-${i}` : undefined}
                          onChange={() => toggleOne(c.id)}
                          aria-label={`Select ${displayTitle}`}
                        />
                      </label>
                      <div className="batch-row-main">
                        <div className="batch-row-title-line">
                          <input
                            type="text"
                            className="batch-title-input"
                            aria-label={`Title for ${c.relative_path}`}
                            value={displayTitle}
                            onChange={(e) =>
                              setTitleOverrides((prev) => ({
                                ...prev,
                                [c.id]: e.target.value,
                              }))
                            }
                          />
                          <span className={`batch-status-badge status-${c.status}`}>
                            {statusBadgeLabel(c)}
                          </span>
                          {c.duplicate_in_batch && (
                            <span
                              className="batch-status-badge status-dup"
                              title="Multiple folders/archives in this scan share this title"
                            >
                              Duplicate in folder
                            </span>
                          )}
                        </div>
                        <div className="batch-row-meta">
                          <span className="batch-meta-chip">{engineLabel(c.engine)}</span>
                          {c.version && <span className="batch-meta-chip">v{c.version}</span>}
                          {c.is_zip && <span className="batch-meta-chip chip-zip">ZIP</span>}
                          <span className="batch-meta-path" title={c.source_path}>
                            {c.relative_path}
                          </span>
                        </div>
                        {c.match_reason && <p id={`batch-reason-${i}`} className="batch-row-reason">{c.match_reason}</p>}
                        {c.joins && (
                          <label className="batch-opt batch-row-join">
                            <input
                              type="checkbox"
                              checked={!otherGames.has(c.id)}
                              onChange={(e) => {
                                const next = new Set(otherGames);
                                if (e.target.checked) next.delete(c.id);
                                else next.add(c.id);
                                setOtherGames(next);
                              }}
                            />
                            <span>
                              Add it to “{c.joins.title}”, which has your saves. Untick if it’s a different game.
                            </span>
                          </label>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>

              <div className="batch-options-panel">
                <div className="batch-options-grid">
                  {selectedFolderCount > 0 && (
                    <label className="batch-opt">
                      <input
                        type="checkbox"
                        checked={copyFolders}
                        onChange={(e) => setCopyFolders(e.target.checked)}
                      />
                      <span>
                        Copy folders into my library folder{' '}
                        <em className="batch-opt-hint">(otherwise VNCove plays them where they are)</em>
                      </span>
                    </label>
                  )}
                  <label className="batch-opt">
                    <input
                      type="checkbox"
                      checked={sandboxed}
                      onChange={(e) => setSandboxed(e.target.checked)}
                    />
                    <span>Run each game in a sandbox (recommended)</span>
                  </label>
                  <label className="batch-opt">
                    <input
                      type="checkbox"
                      checked={matchVndbAfter}
                      onChange={(e) => setMatchVndbAfter(e.target.checked)}
                    />
                    <span>Find covers and details on VNDB afterwards</span>
                  </label>
                  {lists.length > 0 && (
                    <label className="batch-opt batch-opt-select">
                      <span>Add to collection</span>
                      <select
                        value={collectionId}
                        onChange={(e) => setCollectionId(e.target.value)}
                      >
                        <option value="">None</option>
                        {lists.map((l) => (
                          <option key={l.id} value={l.id}>
                            {l.name}
                          </option>
                        ))}
                      </select>
                    </label>
                  )}
                </div>
                {selectedZipCount > 0 && (
                  <p className="batch-zip-note">
                    {selectedZipCount} ZIP file{selectedZipCount === 1 ? '' : 's'} will unpack
                    into your library folder.
                  </p>
                )}
              </div>

              <div className="batch-footer">
                <button type="button" className="cancel-btn" onClick={() => setStep('pick')}>
                  Scan another folder
                </button>
                <div className="batch-footer-actions">
                  <button type="button" className="cancel-btn" onClick={onClose}>
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="submit-btn"
                    disabled={selectedList.length === 0}
                    onClick={() => void runCommit(selectedList)}
                  >
                    Add {selectedList.length} title{selectedList.length === 1 ? '' : 's'}
                  </button>
                </div>
              </div>
            </>
          )}
        </div>
      )}

      {step === 'importing' && (
        <div className="batch-importing-body">
          <h3>
            {importProgress?.stage === 'extracting'
              ? 'Unpacking ZIP…'
              : importProgress?.stage === 'copying'
                ? 'Copying folder…'
                : 'Adding titles to your library…'}
          </h3>
          <p className="batch-import-current">
            {importProgress?.currentTitle || 'Working…'}
            {itemPct !== null ? ` (${itemPct}%)` : ''}
          </p>
          <div className="batch-progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
            <div className="batch-progress-fill" style={{ width: `${pct}%` }} />
          </div>
          <p className="batch-import-counts">
            {importProgress?.completed ?? 0} of {importProgress?.total ?? 0} done
            {importProgress && importProgress.failed > 0 ? ` · ${importProgress.failed} failed` : ''}
          </p>
          <div className="batch-scan-actions">
            <button
              type="button"
              className="cancel-btn"
              onClick={() => void handleCancelImport()}
              disabled={cancelling}
            >
              {cancelling ? 'Stopping…' : 'Stop after this one'}
            </button>
          </div>
        </div>
      )}

      {step === 'summary' && summary && (
        <div className="batch-summary-body">
          <h3>
            {summary.cancelled ? 'Stopped early' : 'Finished adding titles'}
          </h3>
          <p className="batch-summary-stats">
            <strong>{summary.importedGames.length}</strong> added
            {summary.failures.length > 0 ? (
              <>
                {' · '}
                <strong className="batch-fail-count">{summary.failures.length} failed</strong>
              </>
            ) : null}
          </p>
          {summary.vndbEnrichmentStarted && (
            <p className="batch-opt-hint">
              Finding covers and details on VNDB in the background.
            </p>
          )}
          {summary.failures.length > 0 && (
            <ul className="batch-failures-list" aria-label="Failed imports">
              {summary.failures.map((f) => (
                <li key={f.sourcePath} className="batch-failure-row">
                  <strong>{f.title}</strong>
                  <span>{f.error}</span>
                </li>
              ))}
            </ul>
          )}
          <div className="batch-footer">
            {summary.failures.length > 0 ? (
              <button
                type="button"
                className="submit-btn"
                onClick={() => void handleRetryFailures(summary.failures)}
              >
                Retry {summary.failures.length} failed
              </button>
            ) : (
              <span />
            )}
            <div className="batch-footer-actions">
              {summary.importedGames.length > 0 && (
                <button
                  type="button"
                  className="cancel-btn"
                  onClick={() => {
                    void onComplete(summary, true);
                    onClose();
                  }}
                >
                  Match {summary.importedGames.length} on VNDB
                </button>
              )}
              <button
                type="button"
                className={summary.failures.length > 0 ? 'cancel-btn' : 'submit-btn'}
                onClick={onClose}
              >
                Done
              </button>
            </div>
          </div>
        </div>
      )}
    </ModalDialog>
  );
}

import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useEffect, useRef, useState } from 'react';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import {
  CommitImportRequest,
  defaultFeatureOptions,
  FindImportMatchesRequest,
  Game,
  ImportLibraryMatch,
  MatchCandidate,
  SourcePreview,
  UpgradeDemoResult,
  VndbResult,
  VndbSuggestion,
} from '../types';
import { IconCheck, IconDropTray } from './Icons';
import { ModalDialog } from './ModalDialog';
import { engineLabel } from '../utils/engine';
import { formatError, looksLikeAbsolutePath } from '../utils/paths';
import { WORK_OPTIONS, type WorkStatus } from '../utils/statusCopy';
import { showToast } from '../utils/toast';
import './ImportModal.css';

type Step = 'source' | 'duplicate' | 'identity' | 'details' | 'install' | 'installing';
type IdentityMode = 'choose' | 'vndb';

interface DisplayVndbMatch {
  id: string;
  title: string;
  developer?: string | null;
  image_url?: string | null;
  dev_status_label?: string | null;
  rating?: number | null;
  votecount?: number | null;
  score?: number;
}

/** Normalize `v999999`, `V999999`, `999999`, or `https://vndb.org/v999999` into `v999999`. */
function normalizeManualVndbId(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const urlMatch = trimmed.match(/vndb\.org\/v(\d+)/i);
  if (urlMatch) return `v${urlMatch[1]}`;
  const idMatch = trimmed.match(/^v?(\d+)$/i);
  if (idMatch) return `v${idMatch[1]}`;
  return null;
}

interface ImportModalProps {
  isOpen: boolean;
  onClose: () => void;
  onComplete: (game: Game) => void | Promise<void>;
  /** Pre-fill source and start analyze when opened. */
  initialSourcePath?: string | null;
  /** Open the update wizard for an existing shelf title with this source. */
  onUpdateExisting?: (game: Game, sourcePath: string) => void;
  /** Navigate to an existing title (duplicate path). */
  onOpenExisting?: (game: Game) => void;
  /** Switch to batch import modal (optionally pre-populated with dropped/picked paths). */
  onSwitchToBatch?: (paths?: string[]) => void;
}

interface ProgressPayload {
  stage?: string;
  current?: number;
  total?: number;
  message?: string;
}

function dropFilePath(file: File): string | null {
  const anyFile = file as File & { path?: string };
  if (anyFile.path && looksLikeAbsolutePath(anyFile.path)) {
    return anyFile.path;
  }
  return null;
}

/**
 * Outside the Tauri webview (tests, the browser preview) there is no event bridge to detach
 * from. Unlistening then fails, and it fails asynchronously, so a try/catch alone leaves an
 * unhandled rejection behind.
 */
function detach(un: () => void) {
  try {
    void Promise.resolve(un() as unknown).catch(() => {});
  } catch {
    /* nothing to detach */
  }
}

export function ImportModal({
  isOpen,
  onClose,
  onComplete,
  initialSourcePath = null,
  onUpdateExisting,
  onOpenExisting,
  onSwitchToBatch,
}: ImportModalProps) {
  const showCovers = useUiPrefsStore(s => s.spoilerAccess.covers === true);
  const [step, setStep] = useState<Step>('source');
  const [isDragging, setIsDragging] = useState(false);
  const [manualPath, setManualPath] = useState('');
  const [showPastePath, setShowPastePath] = useState(false);
  const [localError, setLocalError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [progressMessage, setProgressMessage] = useState('Working…');
  const [progressPct, setProgressPct] = useState(0);

  const [preview, setPreview] = useState<SourcePreview | null>(null);
  const [libraryMatches, setLibraryMatches] = useState<ImportLibraryMatch[]>([]);
  const [identityMode, setIdentityMode] = useState<IdentityMode>('choose');
  const [candidates, setCandidates] = useState<MatchCandidate[]>([]);
  const [bestMatchId, setBestMatchId] = useState<string | null>(null);
  const [selectedVndb, setSelectedVndb] = useState<string | null>(null);
  const [matchLoading, setMatchLoading] = useState(false);
  const [vndbQuery, setVndbQuery] = useState('');
  const [vndbResults, setVndbResults] = useState<VndbResult[]>([]);
  const [hasManualSearch, setHasManualSearch] = useState(false);
  const [searching, setSearching] = useState(false);
  const [showManualId, setShowManualId] = useState(false);
  const [manualVndbId, setManualVndbId] = useState('');
  const [attachingId, setAttachingId] = useState(false);
  const [brokenThumbs, setBrokenThumbs] = useState<Record<string, boolean>>({});

  const [title, setTitle] = useState('');
  const [titleExplicit, setTitleExplicit] = useState(false);
  const [developer, setDeveloper] = useState('');
  /** What the game's files say, or the reader typed, before a VNDB match replaced it. */
  const beforeMatch = useRef<{ title: string; titleExplicit: boolean; developer: string } | null>(null);
  const [version, setVersion] = useState('');
  const [devStatus, setDevStatus] = useState<WorkStatus>('unknown');
  const [notes, setNotes] = useState('');
  const [itchUrl, setItchUrl] = useState('');
  const [patreonUrl, setPatreonUrl] = useState('');
  /** Folder imports only — copy into library vs leave in place. */
  const [copyIntoLibrary, setCopyIntoLibrary] = useState(false);
  const [sandboxed, setSandboxed] = useState(true);
  // Every hook must run before the `if (!isOpen) return null` below: a hook declared after
  // it changes the hook count when the dialog opens, and React unmounts the whole app.
  const [upgradingDemo, setUpgradingDemo] = useState(false);
  const [isAnotherGame, setIsAnotherGame] = useState(false);

  const busyRef = useRef(false);
  const sourceRevision = useRef(0);
  const lastQueuedPath = useRef<string | null>(null);

  useEffect(() => {
    busyRef.current = busy;
  }, [busy]);

  const resetForm = () => {
    sourceRevision.current++;
    setStep('source');
    setLocalError(null);
    setShowPastePath(false);
    setManualPath('');
    setPreview(null);
    setLibraryMatches([]);
    setIsAnotherGame(false);
    setIdentityMode('choose');
    setCandidates([]);
    setBestMatchId(null);
    setSelectedVndb(null);
    beforeMatch.current = null;
    setVndbResults([]);
    setHasManualSearch(false);
    setShowManualId(false);
    setManualVndbId('');
    setAttachingId(false);
    setBrokenThumbs({});
    setTitle('');
    setTitleExplicit(false);
    setDeveloper('');
    setVersion('');
    setDevStatus('unknown');
    setNotes('');
    setItchUrl('');
    setPatreonUrl('');
    setCopyIntoLibrary(false);
    setSandboxed(true);
    setBusy(false);
    setProgressPct(0);
    setMatchLoading(false);
    setSearching(false);
  };

  useEffect(() => {
    if (!isOpen) {
      lastQueuedPath.current = null;
      return;
    }
    // Opening with no prefill path — clean slate once
    if (!initialSourcePath && lastQueuedPath.current == null) {
      resetForm();
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || !initialSourcePath) return;
    if (lastQueuedPath.current === initialSourcePath) return;
    lastQueuedPath.current = initialSourcePath;
    resetForm();
    void beginWithPath(initialSourcePath);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, initialSourcePath]);

  useEffect(() => {
    if (!isOpen || !isTauri()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        const un = await listen<ProgressPayload>('import-progress', (event) => {
          const p = event.payload || {};
          if (p.message) setProgressMessage(p.message);
          if (p.total && p.total > 0 && typeof p.current === 'number') {
            setProgressPct(Math.min(100, Math.round((p.current / p.total) * 100)));
          } else if (p.stage === 'done') {
            setProgressPct(100);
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
  }, [isOpen]);

  useEffect(() => {
    if (!isOpen || !isTauri() || step !== 'source') return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { getCurrentWebview } = await import('@tauri-apps/api/webview');
        const un = await getCurrentWebview().onDragDropEvent((event) => {
          if (busyRef.current) return;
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
            if (paths.length > 1 && onSwitchToBatch) {
              onClose();
              onSwitchToBatch(paths);
              return;
            }
            if (paths.length === 1) {
              const single = paths[0];
              if (onSwitchToBatch) {
                void safeInvoke<boolean>('check_folder_is_batch', { path: single })
                  .then((isBatch) => {
                    if (isBatch) {
                      onClose();
                      onSwitchToBatch([single]);
                    } else {
                      void beginWithPath(single);
                    }
                  })
                  .catch(() => {
                    void beginWithPath(single);
                  });
              } else {
                void beginWithPath(single);
              }
            }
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
      unlisten?.();
    };
  }, [isOpen, step]);

  if (!isOpen) return null;

  const checkLibraryMatches = async (
    sourcePath: string,
    matchTitle: string,
    matchVersion: string | null,
    vndbId: string | null
  ) => {
    try {
      const req: FindImportMatchesRequest = {
        source_path: sourcePath,
        title: matchTitle || null,
        version: matchVersion,
        vndb_id: vndbId,
      };
      return (await safeInvoke<ImportLibraryMatch[]>('find_import_matches', { request: req })) || [];
    } catch {
      return [];
    }
  };

  const beginWithPath = async (path: string) => {
    const trimmed = path.trim();
    if (!trimmed || busyRef.current) return;
    if (/\.(rar|7z)$/i.test(trimmed)) {
      setLocalError('Only ZIP files are supported. Extract the archive first, then add the folder.');
      return;
    }
    if (!looksLikeAbsolutePath(trimmed) && isTauri()) {
      setLocalError('Couldn’t open that file. Try Choose instead.');
      return;
    }
    setLocalError(null);
    setBusy(true);
    setProgressMessage('Reading…');
    try {
      const p = await safeInvoke<SourcePreview>('analyze_source', { path: trimmed });
      sourceRevision.current++;
      setIsAnotherGame(false);
      setIdentityMode('choose');
      setCandidates([]);
      setBestMatchId(null);
      setSelectedVndb(null);
      beforeMatch.current = null;
      setVndbResults([]);
      setHasManualSearch(false);
      setShowManualId(false);
      setManualVndbId('');
      setAttachingId(false);
      setBrokenThumbs({});
      setSearching(false);
      setMatchLoading(false);
      setPreview(p);
      setTitle(p.title || '');
      setTitleExplicit(false);
      setVersion(p.version || '');
      setDeveloper(p.developer || '');
      setVndbQuery(p.title || '');
      setCopyIntoLibrary(Boolean(p.is_zip));

      // Known shelf cards first — path/title/VNDB can mark duplicate or update.
      const matches = await checkLibraryMatches(
        p.source_path,
        p.title || '',
        p.version,
        null
      );
      if (matches.length > 0) {
        setLibraryMatches(matches);
        setStep('duplicate');
        setBusy(false);
        return;
      }

      setStep('identity');
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const lookupTitles = (() => {
    const base = preview?.query_titles?.length ? preview.query_titles : [preview?.title || ''];
    const edited = title.trim();
    if (titleExplicit && edited) {
      return [edited, ...base.filter((q) => q.trim() && q.toLowerCase() !== edited.toLowerCase())];
    }
    return base.filter((q) => q.trim());
  })();

  const startVndbMatch = async () => {
    setIdentityMode('vndb');
    setHasManualSearch(false);
    setVndbResults([]);
    setShowManualId(false);
    setLocalError(null);
    if (!lookupTitles.length) {
      setCandidates([]);
      setBestMatchId(null);
      setShowManualId(true);
      return;
    }
    const revision = sourceRevision.current;
    setMatchLoading(true);
    try {
      const suggestion = await safeInvoke<VndbSuggestion>('suggest_vndb_for_queries', {
        queries: lookupTitles,
      });
      if (revision !== sourceRevision.current) return;
      const list = suggestion?.candidates ?? [];
      setCandidates(list);
      const topBestId =
        suggestion?.auto_linked_id ??
        (list.length > 0 && list[0].score >= 0.88 ? list[0].id : null);
      setBestMatchId(topBestId);
      if (topBestId) {
        const best = list.find((c) => c.id === topBestId);
        if (best) pickCandidate(best);
      } else if (list.length === 0) {
        setShowManualId(true);
      }
    } catch (e) {
      if (revision === sourceRevision.current) {
        setLocalError(formatError(e));
        setShowManualId(true);
      }
    } finally {
      if (revision === sourceRevision.current) setMatchLoading(false);
    }
  };

  const continueAsNewImport = () => {
    setLibraryMatches([]);
    setIsAnotherGame(true);
    setIdentityMode('choose');
    setStep('identity');
  };

  const handleSearch = async () => {
    if (!vndbQuery.trim() || searching || matchLoading) return;
    const revision = sourceRevision.current;
    setSearching(true);
    setHasManualSearch(true);
    setBestMatchId(null);
    setLocalError(null);
    try {
      const results = await safeInvoke<VndbResult[]>('search_vndb', {
        query: vndbQuery.trim(),
      });
      if (revision === sourceRevision.current) {
        const list = results || [];
        setVndbResults(list);
        if (list.length === 1) {
          pickCandidate(list[0]);
        } else if (list.length === 0) {
          setShowManualId(true);
        }
      }
    } catch (e) {
      if (revision === sourceRevision.current) {
        setLocalError(e instanceof Error ? e.message : String(e));
        setShowManualId(true);
      }
    } finally {
      if (revision === sourceRevision.current) setSearching(false);
    }
  };

  const handleAttachManualId = async () => {
    const normalized = normalizeManualVndbId(manualVndbId);
    if (!normalized) {
      setLocalError('Enter a valid VNDB ID like v999999 or a vndb.org/v999999 link.');
      return;
    }
    const revision = sourceRevision.current;
    setAttachingId(true);
    setLocalError(null);
    try {
      const results = await safeInvoke<VndbResult[]>('search_vndb', {
        query: normalized,
      });
      if (revision !== sourceRevision.current) return;
      if (results && results.length > 0) {
        setHasManualSearch(true);
        setVndbResults(results);
        pickCandidate(results[0]);
      } else {
        setSelectedVndb(normalized);
      }
    } catch {
      if (revision === sourceRevision.current) {
        setSelectedVndb(normalized);
      }
    } finally {
      if (revision === sourceRevision.current) setAttachingId(false);
    }
  };

  const pickCandidate = (c: MatchCandidate | VndbResult | DisplayVndbMatch) => {
    setSelectedVndb(c.id);
    const own = (beforeMatch.current ??= { title, titleExplicit, developer });
    setTitle(c.title || own.title);
    setTitleExplicit(Boolean(c.title) || own.titleExplicit);
    setDeveloper(('developer' in c && c.developer) || own.developer);
  };

  const forgetMatch = () => {
    setSelectedVndb(null);
    const own = beforeMatch.current;
    if (!own) return;
    beforeMatch.current = null;
    setTitle(own.title);
    setTitleExplicit(own.titleExplicit);
    setDeveloper(own.developer);
  };

  const displayMatches: DisplayVndbMatch[] = (hasManualSearch ? vndbResults : candidates).slice(0, 25);

  const afterIdentity = () => {
    if (!selectedVndb) setStep('details');
    else goInstallStep();
  };

  const goInstallStep = () => {
    // Zip always managed; folders get a one-shot “copy into library” choice.
    if (preview && !preview.is_zip) {
      setStep('install');
    } else {
      void finish();
    }
  };

  const finish = async () => {
    if (!preview) return;
    setStep('installing');
    setBusy(true);
    setProgressPct(5);
    setProgressMessage(preview.is_zip ? 'Unpacking…' : 'Saving…');
    setLocalError(null);
    try {
      // Runtime toggles live on the game page — only process-bound flags here.
      const options = {
        ...defaultFeatureOptions(true),
        sandboxed,
        managed_install: preview.is_zip || copyIntoLibrary,
        pinned_runtime: null,
        override_annoyances: false,
        a11y_tts: false,
        a11y_fonts: false,
        a11y_translate: false,
        auto_extract_art: false,
        auto_extract_music: false,
      };
      const req: CommitImportRequest = {
        source_path: preview.source_path,
        title: titleExplicit ? title.trim() : '',
        engine: preview.engine,
        version: version.trim() || null,
        developer: developer.trim() || null,
        dev_status: devStatus,
        notes: notes.trim() || null,
        vndb_id: selectedVndb,
        itch_url: itchUrl.trim() || null,
        patreon_url: patreonUrl.trim() || null,
        options,
        is_another_game: isAnotherGame,
      };
      const game = await safeInvoke<Game>('commit_import', { request: req });
      setProgressPct(100);
      await onComplete(game);
      onClose();
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e));
      setStep(preview.is_zip ? 'identity' : 'install');
    } finally {
      setBusy(false);
    }
  };


  const handleUpgradeDemo = async (demoGame: Game) => {
    if (!preview) return;
    setUpgradingDemo(true);
    setLocalError(null);
    try {
      const res = await safeInvoke<UpgradeDemoResult>('upgrade_demo_to_full', {
        demoGameId: demoGame.id,
        fullGamePath: preview.source_path,
        archiveDemo: true,
      });
      if (res && res.game) {
        showToast(
          `Replaced the demo with the full game, and kept ${res.saves_transferred} save${res.saves_transferred === 1 ? '' : 's'} and your reading time.`,
          'success'
        );
        await onComplete(res.game);
        onClose();
      } else {
        throw new Error('Upgrade did not return a valid game');
      }
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e));
    } finally {
      setUpgradingDemo(false);
    }
  };

  const handlePickMultipleZips = async () => {
    if (!onSwitchToBatch) return;
    if (!isTauri()) {
      onClose();
      onSwitchToBatch();
      return;
    }
    try {
      const paths = await safeInvoke<string[]>('pick_batch_zips');
      if (paths && paths.length > 0) {
        onClose();
        onSwitchToBatch(paths);
      }
    } catch {
      setLocalError('Couldn’t open the file picker.');
    }
  };

  const handlePickBatchFolder = async () => {
    if (!onSwitchToBatch) return;
    if (!isTauri()) {
      onClose();
      onSwitchToBatch();
      return;
    }
    try {
      const folder = await safeInvoke<string | null>('pick_game_folder');
      if (folder) {
        onClose();
        onSwitchToBatch([folder]);
      }
    } catch {
      setLocalError('Couldn’t open the folder picker.');
    }
  };

  const handleChoose = async () => {
    if (!isTauri()) {
      setShowPastePath(true);
      return;
    }
    try {
      const path = await safeInvoke<string | null>('pick_game_source');
      if (path) await beginWithPath(path);
    } catch {
      setLocalError('Couldn’t open the file picker.');
    }
  };

  const stepLabel =
    step === 'source'
      ? 'Choose a game'
      : step === 'duplicate'
        ? 'Already in your library?'
        : step === 'identity'
          ? 'Which game is it?'
          : step === 'details'
            ? 'Details'
            : step === 'install'
              ? 'How to add it'
              : 'Adding';

  return (
    <ModalDialog
      isOpen={isOpen}
      title="Add title"
      subtitle={`${stepLabel}${preview?.engine ? ` · ${engineLabel(preview.engine)}` : ''}`}
      onClose={onClose}
      busy={busy && step === 'installing'}
      focusKey={`${step}:${identityMode}`}
      className="wizard-modal"
    >
        {localError && (
          <p className="modal-error" role="alert">
            {localError}
          </p>
        )}

        {step === 'duplicate' && (
          <div className="wizard-body">
            <p className="wizard-hint">
              {libraryMatches.some((m) => m.match_kind === 'demo_upgrade')
                ? 'You already have the demo of this game. You can replace it with the full game and keep your saves, backups and reading time.'
                : 'You may already have this game. If this is a newer version, use it as an update.'}
            </p>
            <ul className="wizard-shelf-matches">
              {libraryMatches.map((m) => {
                const isDemoUpgrade = m.match_kind === 'demo_upgrade';
                const isDuplicate = m.match_kind === 'duplicate';
                const isCompanion = m.match_kind === 'demo_companion';

                return (
                  <li
                    key={m.game.id}
                    className={`wizard-shelf-match ${isDemoUpgrade ? 'wizard-shelf-match-demo-upgrade' : ''}`}
                  >
                    <div className="wizard-shelf-match-main">
                      {isDemoUpgrade && (
                        <span className="wizard-shelf-badge wizard-shelf-badge-demo-upgrade">
                          Full version of your demo
                        </span>
                      )}
                      {isDuplicate && (
                        <span className="wizard-shelf-badge wizard-shelf-badge-duplicate">
                          Already added
                        </span>
                      )}
                      {isCompanion && (
                        <span className="wizard-shelf-badge wizard-shelf-badge-companion">
                          Demo
                        </span>
                      )}
                      <strong>{m.game.title}</strong>
                      <span className="cand-meta">
                        {[
                          m.game.version ? `v${m.game.version}` : null,
                          engineLabel(m.game.engine),
                          isDemoUpgrade
                            ? 'Demo in library'
                            : isDuplicate
                              ? 'Same game'
                              : isCompanion
                                ? 'Full game in library'
                                : m.match_kind,
                        ]
                          .filter(Boolean)
                          .join(' · ')}
                      </span>
                      <span className="wizard-shelf-reason">{m.reason}</span>
                    </div>
                    <div className="wizard-shelf-match-actions">
                      {isDemoUpgrade ? (
                        <button
                          type="button"
                          className="submit-btn"
                          onClick={() => void handleUpgradeDemo(m.game)}
                          disabled={upgradingDemo || !preview}
                        >
                          {upgradingDemo
                            ? 'Replacing…'
                            : 'Replace demo and keep saves'}
                        </button>
                      ) : (
                        <>
                          <button
                            type="button"
                            className="submit-btn"
                            onClick={() => {
                              if (preview && onUpdateExisting) {
                                onUpdateExisting(m.game, preview.source_path);
                                onClose();
                              }
                            }}
                            disabled={!onUpdateExisting || !preview}
                          >
                            Use as update
                          </button>
                          <button
                            type="button"
                            className="cancel-btn"
                            onClick={() => {
                              if (onOpenExisting) {
                                onOpenExisting(m.game);
                                onClose();
                              } else {
                                onClose();
                              }
                            }}
                          >
                            Open existing
                          </button>
                        </>
                      )}
                    </div>
                  </li>
                );
              })}
            </ul>
            <div className="wizard-nav wizard-nav-stack">
              <button type="button" className="cancel-btn" onClick={continueAsNewImport}>
                {libraryMatches.some((m) => m.match_kind === 'demo_upgrade')
                  ? 'Keep both, without copying saves'
                  : 'It’s a different game, add it'}
              </button>
              <button type="button" className="cancel-btn" onClick={() => setStep('source')}>
                Back
              </button>
            </div>
          </div>
        )}

        {step === 'source' && (
          <>
            <div
              className={`drop-zone ${isDragging ? 'dragging' : ''}`}
              onDragOver={(e) => {
                e.preventDefault();
                setIsDragging(true);
              }}
              onDragLeave={() => setIsDragging(false)}
              onDrop={async (e) => {
                e.preventDefault();
                setIsDragging(false);
                if (isTauri()) {
                  const path = dropFilePath(e.dataTransfer.files[0]);
                  if (path) await beginWithPath(path);
                  else setLocalError('Couldn’t drop that file. Try Choose instead.');
                }
              }}
            >
              <span className="drop-icon" aria-hidden>
                <IconDropTray size={24} />
              </span>
              <h3>{isDragging ? 'Release to continue' : 'Drop a game here'}</h3>
              <p>
                {onSwitchToBatch
                  ? 'A folder or ZIP file. You can also drop several at once.'
                  : 'A folder or ZIP file'}
              </p>
              <div className="drop-actions">
                <button
                  type="button"
                  className="browse-btn drop-choose"
                  onClick={() => void handleChoose()}
                  disabled={busy}
                >
                  Choose folder or ZIP…
                </button>
              </div>
            </div>
            {onSwitchToBatch && (
              <div className="import-batch-strip">
                <span className="import-batch-label">Adding several games?</span>
                <div className="import-batch-actions">
                  <button
                    type="button"
                    className="cancel-btn"
                    onClick={() => void handlePickMultipleZips()}
                    disabled={busy}
                  >
                    Choose ZIP files…
                  </button>
                  <button
                    type="button"
                    className="cancel-btn"
                    onClick={() => void handlePickBatchFolder()}
                    disabled={busy}
                  >
                    Scan a folder…
                  </button>
                </div>
              </div>
            )}
            <div className="import-secondary">
              {!showPastePath ? (
                <button type="button" className="linkish" onClick={() => setShowPastePath(true)}>
                  Paste a path…
                </button>
              ) : (
                <div className="manual-input-group">
                  <input
                    type="text"
                    className="manual-path-input"
                    aria-label="Full path to the folder or ZIP file"
                    placeholder="Full path to the folder or ZIP file"
                    value={manualPath}
                    onChange={(e) => setManualPath(e.target.value)}
                    onKeyDown={(e) => e.key === 'Enter' && void beginWithPath(manualPath)}
                    autoFocus
                  />
                  <div className="manual-input-actions">
                    <button type="button" className="cancel-btn" onClick={() => setShowPastePath(false)}>
                      Cancel
                    </button>
                    <button
                      type="button"
                      className="submit-btn"
                      onClick={() => void beginWithPath(manualPath)}
                    >
                      Next
                    </button>
                  </div>
                </div>
              )}
            </div>
          </>
        )}

        {step === 'identity' && identityMode === 'choose' && (
          <div className="wizard-body">
            <div className="wizard-detected-box">
              <div className="wizard-detected-head">
                <label htmlFor="import-detected-title">
                  Title
                </label>
                <span className="cand-meta">
                  {preview?.is_zip ? 'found in the ZIP file' : 'found in the game’s files'}
                  {preview?.version ? ` · v${preview.version}` : ''}
                </span>
              </div>
              <input
                id="import-detected-title"
                className="wizard-detected-input"
                value={title}
                onChange={(e) => {
                  const next = e.target.value;
                  setTitle(next);
                  setTitleExplicit(true);
                  if (beforeMatch.current) Object.assign(beforeMatch.current, { title: next, titleExplicit: true });
                  setVndbQuery(next);
                }}
                placeholder="Game title"
              />
              <small className="wizard-hint">
                Change it if it looks wrong.
              </small>
            </div>

            <div className="wizard-choice-list">
              <button
                type="button"
                className="wizard-choice-card wizard-choice-primary"
                onClick={() => void startVndbMatch()}
              >
                <span className="wizard-choice-title">Find it on VNDB</span>
                <span className="wizard-choice-desc">
                  Fills in the cover, synopsis and other details. Sends{' '}
                  <strong>{lookupTitles.length ? lookupTitles.join(' · ') : 'your search text'}</strong>{' '}
                  to vndb.org.
                </span>
              </button>

              <button
                type="button"
                className="wizard-choice-card"
                onClick={() => {
                  forgetMatch();
                  setLocalError(null);
                  setStep('details');
                }}
              >
                <span className="wizard-choice-title">Fill in the details myself</span>
                <span className="wizard-choice-desc">
                  Nothing is sent.
                </span>
              </button>
            </div>

            <div className="wizard-nav">
              <button type="button" className="cancel-btn" onClick={() => setStep('source')}>
                Back
              </button>
            </div>
          </div>
        )}

        {step === 'identity' && identityMode === 'vndb' && (
          <div className="wizard-body">
            <div className="wizard-search">
              <input
                aria-label="Search VNDB"
                value={vndbQuery}
                onChange={(e) => setVndbQuery(e.target.value)}
                placeholder="Title or VNDB ID (v999999)"
                onKeyDown={(e) => e.key === 'Enter' && void handleSearch()}
              />
              <button
                type="button"
                className="submit-btn"
                onClick={() => void handleSearch()}
                disabled={searching || matchLoading || !vndbQuery.trim()}
              >
                {searching ? '…' : 'Search'}
              </button>
            </div>

            {(matchLoading || searching) && (
              <div className="wizard-vndb-loading" role="status" aria-live="polite">
                <div className="import-spinner import-spinner-sm" aria-hidden />
                <span>Searching VNDB…</span>
              </div>
            )}

            {!matchLoading && !searching && displayMatches.length > 0 && (
              <ul className="wizard-candidates wizard-candidates-visual">
                {displayMatches.map((c) => {
                  const isSelected = selectedVndb === c.id;
                  const isBest = bestMatchId === c.id;
                  const meta = [
                    c.developer,
                    c.dev_status_label,
                    typeof c.rating === 'number' ? `Rating ${c.rating.toFixed(1)}` : null,
                    typeof c.votecount === 'number' && c.votecount > 0
                      ? `${c.votecount.toLocaleString()} votes`
                      : null,
                    c.id,
                  ]
                    .filter(Boolean)
                    .join(' · ');

                  return (
                    <li key={c.id}>
                      <button
                        type="button"
                        className={`wizard-cand-card ${isSelected ? 'active' : ''}`}
                        onClick={() => pickCandidate(c)}
                        aria-pressed={isSelected}
                      >
                        <div className="wizard-cand-thumb" aria-hidden>
                          {showCovers && c.image_url && !brokenThumbs[c.id] ? (
                            <img
                              src={c.image_url}
                              alt=""
                              loading="lazy"
                              onError={() =>
                                setBrokenThumbs((prev) => ({ ...prev, [c.id]: true }))
                              }
                            />
                          ) : (
                            <span className="wizard-cand-thumb-fallback">VN</span>
                          )}
                        </div>
                        <div className="wizard-cand-info">
                          <div className="wizard-cand-title-row">
                            <span className="cand-title">{c.title}</span>
                            {isBest && <span className="wizard-match-pill">Best match</span>}
                          </div>
                          {meta && <span className="cand-meta">{meta}</span>}
                        </div>
                        {isSelected && (
                          <span className="wizard-cand-check" aria-hidden>
                            <IconCheck size={16} />
                          </span>
                        )}
                      </button>
                    </li>
                  );
                })}
              </ul>
            )}

            {!matchLoading && !searching && displayMatches.length === 0 && !localError && (
              <div className="wizard-empty-match">
                <p>No matches found on VNDB.</p>
                <span>
                  Try a shorter title or a VNDB ID, or fill in the details yourself.
                </span>
              </div>
            )}

            {selectedVndb && !displayMatches.some((m) => m.id === selectedVndb) && (
              <div className="wizard-attached-id">
                <span>
                  VNDB ID: <strong>{selectedVndb}</strong>
                </span>
                <button
                  type="button"
                  className="linkish"
                  onClick={forgetMatch}
                >
                  Clear
                </button>
              </div>
            )}

            {showManualId ? (
              <div className="wizard-manual-id">
                <label htmlFor="import-manual-vndb-id" className="wizard-manual-id-label">
                  VNDB ID or link
                </label>
                <div className="wizard-search">
                  <input
                    id="import-manual-vndb-id"
                    aria-label="VNDB ID"
                    value={manualVndbId}
                    onChange={(e) => setManualVndbId(e.target.value)}
                    placeholder="e.g. v999999 or https://vndb.org/v999999"
                    onKeyDown={(e) => e.key === 'Enter' && void handleAttachManualId()}
                  />
                  <button
                    type="button"
                    className="cancel-btn"
                    onClick={() => void handleAttachManualId()}
                    disabled={attachingId || !manualVndbId.trim()}
                  >
                    {attachingId ? '…' : 'Use this ID'}
                  </button>
                </div>
              </div>
            ) : (
              !matchLoading &&
              !searching && (
                <button
                  type="button"
                  className="linkish wizard-inline-link"
                  onClick={() => setShowManualId(true)}
                >
                  I have a VNDB ID
                </button>
              )
            )}

            <div className="wizard-nav wizard-nav-identity">
              <button
                type="button"
                className="cancel-btn"
                onClick={() => {
                  setLocalError(null);
                  setIdentityMode('choose');
                }}
              >
                Back
              </button>
              <div className="wizard-nav-right">
                <button
                  type="button"
                  className="cancel-btn"
                  onClick={() => {
                    forgetMatch();
                    setLocalError(null);
                    setStep('details');
                  }}
                >
                  Fill in myself
                </button>
                <button
                  type="button"
                  className="submit-btn"
                  onClick={afterIdentity}
                  disabled={!selectedVndb || matchLoading || searching}
                >
                  Next
                </button>
              </div>
            </div>
          </div>
        )}

        {step === 'details' && (
          <div className="wizard-body">
            <label className="wizard-field">
              Title
              <input
                value={title}
                onChange={(e) => {
                  setTitle(e.target.value);
                  setTitleExplicit(true);
                }}
              />
            </label>
            <label className="wizard-field">
              Developer
              <input value={developer} onChange={(e) => setDeveloper(e.target.value)} />
            </label>
            <label className="wizard-field">
              Version
              <input value={version} onChange={(e) => setVersion(e.target.value)} />
            </label>
            <label className="wizard-field">
              Game status
              <select
                value={devStatus}
                onChange={(e) => setDevStatus(e.target.value as WorkStatus)}
              >
                {WORK_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
              <small className="wizard-hint">Is the story finished, or is the creator still working on it?</small>
            </label>
            <label className="wizard-field">
              Notes
              <textarea value={notes} onChange={(e) => setNotes(e.target.value)} rows={2} />
            </label>
            <label className="wizard-field">
              itch.io URL
              <input value={itchUrl} onChange={(e) => setItchUrl(e.target.value)} placeholder="https://….itch.io/…" />
            </label>
            <label className="wizard-field">
              Patreon / other URL
              <input value={patreonUrl} onChange={(e) => setPatreonUrl(e.target.value)} />
            </label>
            <div className="wizard-nav">
              <button type="button" className="cancel-btn" onClick={() => setStep('identity')}>
                Back
              </button>
              <button type="button" className="submit-btn" onClick={goInstallStep}>
                Next
              </button>
            </div>
          </div>
        )}

        {step === 'install' && preview && (
          <div className="wizard-body">
            <p className="wizard-hint">
              Adding folder <strong>{preview.source_path}</strong>
            </p>
            <div className="wizard-option-group">
              <label className="wizard-check">
                <input
                  type="checkbox"
                  checked={sandboxed}
                  onChange={(e) => setSandboxed(e.target.checked)}
                />
                Run in a sandbox
              </label>
              <p className="wizard-hint">
                Recommended. The game can’t read your documents, saved passwords or other games, and can’t connect to the internet until you allow it on the title’s page. On a Mac, it can still ask macOS to open a web page or another app, which could send information out. Its saves are kept in VNCove. No sandbox stops everything, so still be careful where you get games.
              </p>
              {!sandboxed && (
                <p className="wizard-hint warn">
                  When off, the game can read, change and delete anything you can, and use the internet. Its saves go to your system folders. Turn it off only for games you trust.
                </p>
              )}
            </div>
            <div className="wizard-option-group">
              <label className="wizard-check">
                <input
                  type="checkbox"
                  checked={copyIntoLibrary}
                  onChange={(e) => setCopyIntoLibrary(e.target.checked)}
                />
                Copy into my library folder
              </label>
              <p className="wizard-hint">
                {copyIntoLibrary
                  ? 'VNCove makes its own copy and plays that. The folder you chose isn’t changed.'
                  : 'VNCove plays the game from the folder it’s in now, so keep that folder where it is.'}
              </p>
            </div>
            <p className="wizard-hint">
              You can change fonts, text size and other options on the game’s page afterwards.
            </p>
            <div className="wizard-nav">
              <button
                type="button"
                className="cancel-btn"
                onClick={() => setStep(selectedVndb ? 'identity' : 'details')}
              >
                Back
              </button>
              <button type="button" className="submit-btn" onClick={() => void finish()} disabled={busy}>
                Add to library
              </button>
            </div>
          </div>
        )}

        {step === 'installing' && (
          <div className="import-progress" role="status" aria-live="polite">
            <div className="import-spinner" aria-hidden />
            <h3>{progressMessage}</h3>
            <div className="progress-bar-track">
              <div className="progress-bar-fill" style={{ width: `${Math.max(progressPct, 4)}%` }} />
            </div>
          </div>
        )}
    </ModalDialog>
  );
}

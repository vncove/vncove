import { useCloudSync } from '../utils/cloudSync';
import { useEffect, useState, useRef } from 'react';
import { safeInvoke, isTauri } from '../hooks/useTauri';
import { ICloudSparkGameCandidate, ICloudDownloadProgress, Game, SparkPullReport } from '../types';
import { ModalDialog } from './ModalDialog';
import { showToast } from '../utils/toast';
import { formatError } from '../utils/paths';
import { openExternalUrl } from '../utils/externalUrl';
import { IconCheck, IconAlertTriangle } from './Icons';
import { SyncFolderNote } from './SyncFolderNote';
import './BatchImportModal.css';
import './ICloudPullModal.css';

interface ICloudPullModalProps {
  isOpen: boolean;
  onClose: () => void;
  /** After something was added or downloaded. */
  /** `added` has the IDs of the titles that are new in the library. */
  onSuccess?: (result: { hasFailures: boolean; added: string[] }) => void;
  /** Whether the reader wants new titles looked up on VNDB, and whether some still wait for that. */
  matchVndb: boolean;
  onMatchVndb: (wanted: boolean) => void;
  hasMatchesWaiting?: boolean;
}

/** What the backend answers when the reader stopped a download. */
const CANCELLED = 'DOWNLOAD_CANCELLED';

function count(n: number, word: string) {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

/** What worked, or null if nothing did. */
function pulledMessage({ copied, downloaded }: SparkPullReport) {
  const saves = `opied saves for ${count(copied, 'title')}`;
  if (downloaded > 0) return `Downloaded ${count(downloaded, 'game')} and c${saves}`;
  return copied > 0 ? `C${saves}` : null;
}

export function ICloudPullModal({
  isOpen, onClose, onSuccess, matchVndb, onMatchVndb, hasMatchesWaiting = false,
}: ICloudPullModalProps) {
  const { enabled, isSpark, customPath } = useCloudSync();
  const [candidates, setCandidates] = useState<ICloudSparkGameCandidate[]>([]);
  const [loading, setLoading] = useState(false);
  const [pulling, setPulling] = useState<string | null>(null);
  /** The running import or download, by an id of its own, so that Cancel can't stop a later one. */
  const [download, setDownload] = useState<{ id: string; isStopping: boolean } | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [failed, setFailed] = useState<SparkPullReport['failed']>([]);
  const [progressMap, setProgressMap] = useState<Record<string, ICloudDownloadProgress>>({});
  const unlistenRef = useRef<(() => void) | null>(null);

  const fetchCandidates = async () => {
    if (!enabled || !isSpark || !isTauri()) return;
    setLoading(true);
    setError(null);
    try {
      const list = await safeInvoke<ICloudSparkGameCandidate[]>('scan_icloud_spark_games', { customPath });
      setCandidates(list || []);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    let cancelled = false;
    if (isOpen && enabled && isSpark) {
      setFailed([]);
      void fetchCandidates();

      // Listen for background download and extraction progress
      if (isTauri() && typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window) {
        import('@tauri-apps/api/event').then(({ listen }) => {
          if (cancelled) return;
          listen<ICloudDownloadProgress>('icloud-download-progress', (event) => {
            const p = event.payload;
            setProgressMap((prev) => ({
              ...prev,
              [p.folder_name]: p,
              [p.title]: p,
            }));
          }).then((unlisten) => {
            if (cancelled) {
              unlisten();
            } else {
              unlistenRef.current = unlisten;
            }
          }).catch(() => {});
        }).catch(() => {});
      }
    }

    return () => {
      cancelled = true;
      if (unlistenRef.current) {
        unlistenRef.current();
        unlistenRef.current = null;
      }
    };
  }, [isOpen, enabled, isSpark, customPath]);

  /** Success is for a copy where nothing failed. What failed stays in the window. */
  const report = (result: SparkPullReport, message: string | null) => {
    setFailed(result.failed);
    if (result.cancelled) showToast(message ? `Stopped. ${message}` : 'Stopped', 'info');
    else if (message) showToast(message, result.failed.length > 0 ? 'info' : 'success');
  };

  /** Run one import or download, which Cancel can stop. `work` gives what failed and what is new. */
  const run = async (key: string, work: (downloadId: string) => Promise<Pick<SparkPullReport, 'failed' | 'added'>>) => {
    const id = crypto.randomUUID();
    setPulling(key);
    setDownload({ id, isStopping: false });
    setFailed([]);
    setProgressMap({});
    try {
      const { failed: failures, added } = await work(id);
      await fetchCandidates();
      onSuccess?.({ hasFailures: failures.length > 0, added });
    } catch (e) {
      if (e === CANCELLED) showToast('Download cancelled', 'info');
      else showToast(formatError(e), 'error');
    } finally {
      setPulling(null);
      setDownload(null);
    }
  };

  const cancelButton = download && (
    <button
      type="button"
      className="icloud-link-btn icloud-cancel-btn"
      disabled={download.isStopping}
      onClick={() => {
        setDownload({ ...download, isStopping: true });
        void safeInvoke('cancel_game_download', { downloadId: download.id }).catch(() => {});
      }}
    >
      {download.isStopping ? 'Stopping…' : 'Cancel'}
    </button>
  );

  const handlePullOne = (candidate: ICloudSparkGameCandidate, downloadBuild: boolean) =>
    run(candidate.folder_name, async (downloadId) => {
      const result = await safeInvoke<SparkPullReport>('pull_icloud_spark_game', {
        customPath,
        folderName: candidate.folder_name,
        downloadBuild,
        downloadId,
      });
      report(result, `Copied saves for ${candidate.title}`);
      return result;
    });

  const handleDownloadExistingBuild = (candidate: ICloudSparkGameCandidate) =>
    run(candidate.folder_name, async (downloadId) => {
      await safeInvoke<Game>('download_game_build', { gameId: candidate.local_game_id, downloadId });
      showToast(`${candidate.title} is ready to open`, 'success');
      return { failed: [], added: [] };
    });

  const handlePullAll = (downloadBuilds: boolean) =>
    run('__all__', async (downloadId) => {
      const result = await safeInvoke<SparkPullReport>('pull_all_icloud_spark_games', {
        customPath,
        downloadBuilds,
        downloadId,
      });
      report(result, pulledMessage(result));
      return result;
    });

  const unimportedCount = candidates.filter((c) => !c.already_in_library).length;
  const uninstalledCount = candidates.filter((c) => !c.is_installed).length;
  // A build can only be fetched for a title whose itch.io address the reader saved.
  const downloadableCount = candidates.filter((c) => !c.is_installed && c.itch_url).length;
  const isGlobalBusy = Boolean(pulling);

  return (
    <ModalDialog
      isOpen={isOpen && enabled && isSpark}
      title="Import Spark saves"
      subtitle={customPath || "iCloud Drive · Spark preview"}
      onClose={onClose}
      busy={isGlobalBusy}
      className="icloud-pull-modal"
    >
      <div className="icloud-pull-intro">
        <p>
          Copy saves into your library. VNCove can also download the game itself if the title has an
          itch.io address. To add an address, edit the title’s details.
        </p>
      </div>

      <SyncFolderNote path={customPath} />

      {error && (
        <p className="modal-error" role="alert">
          {error}
        </p>
      )}

      {failed.length > 0 && (
        <div className="modal-error" role="alert">
          {failed.map((f, i) => (
            <p key={i} className="icloud-pull-failure">
              {f.saves_copied
                ? `Copied the saves for ${f.title}, but couldn’t download the game: `
                : `Couldn’t copy the saves for ${f.title}: `}
              {f.reason}
            </p>
          ))}
        </div>
      )}

      {loading ? (
        <p className="settings-help">Looking for Spark saves…</p>
      ) : candidates.length === 0 ? (
        <p className="settings-help">No saves found in the selected Spark folder.</p>
      ) : (
        <>
          <div className="icloud-pull-banner">
            <div>
              <span className="icloud-pull-stat">
                {candidates.length} visual novel{candidates.length === 1 ? '' : 's'} found
              </span>
              <span className="settings-help" style={{ display: 'block', margin: 0 }}>
                {uninstalledCount === 0
                  ? 'All of them are ready to open'
                  : `${uninstalledCount} ${uninstalledCount === 1 ? 'has' : 'have'} no game files yet`}
              </span>
            </div>
            {uninstalledCount > 0 && (
              <div className="icloud-banner-actions">
                {pulling === '__all__' && cancelButton}
                {downloadableCount > 0 && (
                  <button
                    type="button"
                    className="submit-btn"
                    disabled={isGlobalBusy}
                    onClick={() => void handlePullAll(true)}
                    title="Download every game that has an itch.io address, and copy all saves"
                  >
                    {pulling === '__all__'
                      ? 'Downloading…'
                      : `Download all (${downloadableCount})`}
                  </button>
                )}
                {unimportedCount > 0 && (
                  <button
                    type="button"
                    className="browse-btn"
                    disabled={isGlobalBusy}
                    onClick={() => void handlePullAll(false)}
                    title="Copy the saves without downloading any games"
                  >
                    Copy saves only ({unimportedCount})
                  </button>
                )}
              </div>
            )}
          </div>

          {(unimportedCount > 0 || hasMatchesWaiting) && (
            <label className="batch-opt icloud-match-option">
              <input
                type="checkbox"
                checked={matchVndb}
                onChange={(e) => onMatchVndb(e.target.checked)}
              />
              <span>Find covers and details on VNDB afterwards</span>
            </label>
          )}

          <div className="icloud-candidates-list">
            {candidates.map((c) => {
              const activeProgress =
                progressMap[c.folder_name] ||
                progressMap[c.title] ||
                (c.local_game_id ? progressMap[c.local_game_id] : undefined);
              const isItemBusy = pulling === c.folder_name || (pulling === '__all__' && !c.is_installed);

              return (
                <div key={c.folder_name} className="icloud-candidate-card">
                  <div className="icloud-candidate-top">
                    <div className="icloud-candidate-info">
                      <div className="icloud-candidate-headline">
                        <span className="icloud-candidate-title">{c.title}</span>
                        {c.is_installed ? (
                          <span className="icloud-badge-installed">
                            <IconCheck size={12} /> Ready to open
                          </span>
                        ) : c.already_in_library ? (
                          <span className="icloud-badge-missing">
                            <IconAlertTriangle size={12} /> Saves copied · No game files
                          </span>
                        ) : (
                          <span className="icloud-badge-unimported">Not in your library yet</span>
                        )}
                      </div>

                      <div className="icloud-candidate-meta">
                        <span>
                          {c.save_count} save file{c.save_count === 1 ? '' : 's'}
                        </span>
                        <span>·</span>
                        <span>Ren&apos;Py</span>
                        {c.latest_save_time && (
                          <>
                            <span>·</span>
                            <span>Latest: {new Date(c.latest_save_time).toLocaleDateString()}</span>
                          </>
                        )}
                        {c.itch_url && (
                          <>
                            <span>·</span>
                            <button
                              type="button"
                              className="icloud-link-btn"
                              onClick={() => void openExternalUrl(c.itch_url!)}
                            >
                              itch.io
                            </button>
                          </>
                        )}
                      </div>
                    </div>

                    <div className="icloud-candidate-actions">
                      {c.is_installed ? null : c.already_in_library ? (
                        c.itch_url && <button
                          type="button"
                          className="submit-btn"
                          disabled={isGlobalBusy}
                          onClick={() => void handleDownloadExistingBuild(c)}
                        >
                          {isItemBusy ? 'Downloading…' : 'Download game'}
                        </button>
                      ) : (
                        <div className="icloud-action-group">
                          {c.itch_url && (
                            <button
                              type="button"
                              className="submit-btn"
                              disabled={isGlobalBusy}
                              onClick={() => void handlePullOne(c, true)}
                              title="Download the game from itch.io and copy its saves"
                            >
                              {isItemBusy ? 'Downloading…' : 'Download game'}
                            </button>
                          )}
                          <button
                            type="button"
                            className="browse-btn"
                            disabled={isGlobalBusy}
                            onClick={() => void handlePullOne(c, false)}
                            title="Add it to your library with its saves, without the game"
                          >
                            Copy saves only
                          </button>
                        </div>
                      )}
                    </div>
                  </div>

                  {activeProgress && isItemBusy && (
                    <div className="icloud-progress-box">
                      <div className="icloud-progress-track">
                        <div
                          className="icloud-progress-bar"
                          style={{ width: `${Math.min(100, Math.max(2, activeProgress.percent))}%` }}
                        />
                      </div>
                      <div className="icloud-progress-detail">
                        <span>{activeProgress.message}</span>
                        <span className="icloud-progress-end">
                          <span className="icloud-progress-pct">
                            {Math.round(activeProgress.percent)}%
                          </span>
                          {pulling !== '__all__' && activeProgress.can_cancel && cancelButton}
                        </span>
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </>
      )}

      <div className="wizard-nav">
        <button type="button" className="cancel-btn" onClick={onClose} disabled={isGlobalBusy}>
          Close
        </button>
      </div>
    </ModalDialog>
  );
}

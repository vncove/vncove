import { useEffect, useRef, useState } from 'react';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { updateVersionWarning } from '../utils/versionCompare';
import { WORK_OPTIONS } from '../utils/statusCopy';
import {
  Game,
  optionsFromGame,
  SourcePreview,
  UpdateInstallRequest,
  KeepOldVersionsPolicy,
} from '../types';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { engineLabel } from '../utils/engine';
import { looksLikeAbsolutePath } from '../utils/paths';
import { openExternalUrl } from '../utils/externalUrl';
import { ModalDialog } from './ModalDialog';
import './ImportModal.css';

interface UpdateWizardProps {
  isOpen: boolean;
  game: Game;
  onClose: () => void;
  onComplete: (game: Game) => void | Promise<void>;
  /** Prefill source and jump to review (from duplicate-import handoff). */
  initialSourcePath?: string | null;
  /** Public release / store page to open for download. */
  downloadUrl?: string | null;
  /** Version string detected on the remote page, if any. */
  remoteVersion?: string | null;
}

type Step = 'download' | 'source' | 'review' | 'installing';

function hostLabel(url: string): string {
  try {
    const host = new URL(url).hostname.replace(/^www\./, '');
    if (host.includes('itch.io')) return 'itch.io';
    if (host.includes('patreon.com')) return 'Patreon';
    if (host.includes('github.com')) return 'GitHub';
    return host;
  } catch {
    return 'download page';
  }
}

export function UpdateWizard({
  isOpen,
  game,
  onClose,
  onComplete,
  initialSourcePath = null,
  downloadUrl = null,
  remoteVersion = null,
}: UpdateWizardProps) {
  const releaseUrl = (downloadUrl || game.itch_url || game.patreon_url || '').trim() || null;
  const [step, setStep] = useState<Step>('source');
  const [localError, setLocalError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<SourcePreview | null>(null);
  const [title, setTitle] = useState(game.title);
  const [version, setVersion] = useState('');
  const [developer, setDeveloper] = useState(game.developer || '');
  const [devStatus, setDevStatus] = useState(game.dev_status);
  const [progressMessage, setProgressMessage] = useState('Updating…');
  const defaultPolicy = useUiPrefsStore((s) => s.defaultKeepOldVersions);
  const [keepOldVersionsPolicy, setKeepOldVersionsPolicy] = useState<KeepOldVersionsPolicy>('ask');
  const [keepOldVersion, setKeepOldVersion] = useState<boolean>(false);
  const [pageOpened, setPageOpened] = useState(false);
  const prefApplied = useRef(false);
  const autoOpened = useRef(false);

  useEffect(() => {
    if (!isOpen) {
      prefApplied.current = false;
      autoOpened.current = false;
      return;
    }
    setLocalError(null);
    setTitle(game.title);
    setVersion('');
    setDeveloper(game.developer || '');
    setDevStatus(game.dev_status);
    const effectivePolicy: KeepOldVersionsPolicy =
      (game.keep_old_versions as KeepOldVersionsPolicy) || defaultPolicy || 'ask';
    setKeepOldVersionsPolicy(effectivePolicy);
    if (effectivePolicy === 'always') {
      setKeepOldVersion(true);
    } else if (effectivePolicy === 'never') {
      setKeepOldVersion(false);
    } else {
      setKeepOldVersion(defaultPolicy === 'always');
    }
    setBusy(false);
    setPageOpened(false);
    setProgressMessage('Updating…');

    if (initialSourcePath && !prefApplied.current) {
      prefApplied.current = true;
      void beginWithPath(initialSourcePath);
      return;
    }
    if (!initialSourcePath) {
      setPreview(null);
      const url = (downloadUrl || game.itch_url || game.patreon_url || '').trim();
      if (url) {
        setStep('download');
        if (!autoOpened.current) {
          autoOpened.current = true;
          void openExternalUrl(url).then(() => setPageOpened(true)).catch(() => {
            setLocalError('Couldn’t open the download page. Try Open page again.');
          });
        }
      } else {
        setStep('source');
      }
    }
    // beginWithPath is stable enough for open handoff; avoid re-run on its identity.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, game.id, initialSourcePath, downloadUrl]);

  useEffect(() => {
    if (!isOpen || !isTauri()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        const un = await listen<{ message?: string }>('import-progress', (event) => {
          if (event.payload?.message) setProgressMessage(event.payload.message);
        });
        if (cancelled) un();
        else unlisten = un;
      } catch {
        /* ignore */
      }
    })();
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, [isOpen]);

  const beginWithPath = async (path: string) => {
    const trimmed = path.trim();
    if (!trimmed) return;
    if (!looksLikeAbsolutePath(trimmed) && isTauri()) {
      setLocalError('Couldn’t open that file. Try Choose instead.');
      return;
    }
    setBusy(true);
    setLocalError(null);
    try {
      const p = await safeInvoke<SourcePreview>('analyze_source', { path: trimmed });
      setPreview(p);
      setVersion(p.version || '');
      setStep('review');
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleOpenPage = async () => {
    if (!releaseUrl) return;
    setLocalError(null);
    try {
      await openExternalUrl(releaseUrl);
      setPageOpened(true);
    } catch {
      setLocalError('Couldn’t open the download page.');
    }
  };

  const handleChoose = async () => {
    if (!isTauri()) return;
    try {
      const path = await safeInvoke<string | null>('pick_game_source');
      if (path) await beginWithPath(path);
    } catch {
      setLocalError('Couldn’t open the file picker.');
    }
  };

  const finish = async () => {
    if (!preview) return;
    setStep('installing');
    setBusy(true);
    setLocalError(null);
    try {
      const options = optionsFromGame(game);
      const req: UpdateInstallRequest = {
        game_id: game.id,
        source_path: preview.source_path,
        title: title.trim() || game.title,
        version: version.trim() || null,
        developer: developer.trim() || null,
        dev_status: devStatus,
        vndb_id: game.vndb_id,
        itch_url: game.itch_url,
        patreon_url: game.patreon_url,
        options,
        keep_old_version: keepOldVersion,
        keep_old_versions: keepOldVersionsPolicy,
      };
      const updated = await safeInvoke<Game>('update_install', { request: req });
      await onComplete(updated);
      onClose();
    } catch (e) {
      setLocalError(e instanceof Error ? e.message : String(e));
      setStep('review');
    } finally {
      setBusy(false);
    }
  };

  const subtitleParts = [
    game.title,
    game.version ? `current ${game.version}` : null,
    remoteVersion ? `available ${remoteVersion}` : null,
  ].filter(Boolean);

  return (
    <ModalDialog
      isOpen={isOpen}
      title="Update title"
      subtitle={subtitleParts.join(' · ')}
      onClose={onClose}
      busy={busy && step === 'installing'}
      className="wizard-modal"
    >
      {localError && (
        <p className="modal-error" role="alert">
          {localError}
        </p>
      )}

      {step === 'download' && releaseUrl && (
        <div className="wizard-body">
          <ol className="wizard-steps">
            <li className={pageOpened ? 'is-done' : 'is-active'}>
              <span className="wizard-step-n">1</span>
              <div className="wizard-step-copy">
                <strong>Download from {hostLabel(releaseUrl)}</strong>
                <p>
                  {pageOpened
                    ? 'Opened in your browser. Download the new version, then come back here.'
                    : 'VNCove opens the download page so you can get the new version.'}
                </p>
              </div>
            </li>
            <li className={pageOpened ? 'is-active' : ''}>
              <span className="wizard-step-n">2</span>
              <div className="wizard-step-copy">
                <strong>Install the file you downloaded</strong>
                <p>Choose the new ZIP file or folder. Your saves and options stay.</p>
              </div>
            </li>
          </ol>

          <div className="wizard-nav wizard-nav-stack">
            <button
              type="button"
              className={pageOpened ? 'cancel-btn' : 'submit-btn'}
              onClick={() => void handleOpenPage()}
            >
              {pageOpened ? 'Open page again' : 'Open download page'}
            </button>
            <button
              type="button"
              className={pageOpened ? 'submit-btn' : 'cancel-btn'}
              onClick={() => {
                setStep('source');
                setLocalError(null);
              }}
            >
              I’ve downloaded it. Choose file…
            </button>
            <button type="button" className="cancel-btn" onClick={onClose}>
              Cancel
            </button>
          </div>
          <p className="wizard-url-hint" title={releaseUrl}>
            {releaseUrl.replace(/^https?:\/\//, '')}
          </p>
        </div>
      )}

      {step === 'source' && (
        <div className="wizard-body">
          <p className="wizard-hint">
            {releaseUrl
              ? 'Choose the ZIP file or folder you downloaded. Your saves, sandbox and options stay.'
              : 'No download link saved. Choose a newer ZIP file or folder. Your saves, sandbox and options stay.'}
          </p>
          <div className="wizard-nav wizard-nav-stack">
            <button type="button" className="submit-btn" onClick={() => void handleChoose()} disabled={busy}>
              Choose folder or ZIP…
            </button>
            {releaseUrl ? (
              <button
                type="button"
                className="cancel-btn"
                onClick={() => {
                  setStep('download');
                  setLocalError(null);
                }}
              >
                Back
              </button>
            ) : (
              <button type="button" className="cancel-btn" onClick={onClose}>
                Cancel
              </button>
            )}
          </div>
        </div>
      )}

      {step === 'review' && preview && (
        <div className="wizard-body">
          <p className="wizard-hint">
            New source: <strong>{preview.source_path}</strong>
            <br />
            {engineLabel(preview.engine)}
            {preview.version ? ` · version ${preview.version}` : ''}
            {game.version ? ` (was ${game.version})` : ''}
          </p>
          {(() => {
            const warning = updateVersionWarning(version.trim() || preview.version, game.version, remoteVersion);
            return warning && <p className="wizard-hint warn" role="alert">{warning}</p>;
          })()}
          <label className="wizard-field">
            Title
            <input value={title} onChange={(e) => setTitle(e.target.value)} />
          </label>
          <label className="wizard-field">
            Version
            <input value={version} placeholder="Detect during install" onChange={(e) => setVersion(e.target.value)} />
          </label>
          <label className="wizard-field">
            Developer
            <input value={developer} onChange={(e) => setDeveloper(e.target.value)} />
          </label>
          <label className="wizard-field">
            Game status
            <select
              value={devStatus}
              onChange={(e) => setDevStatus(e.target.value as Game['dev_status'])}
            >
              {WORK_OPTIONS.map((opt) => (
                <option key={opt.value} value={opt.value}>{opt.label}</option>
              ))}
            </select>
          </label>

          <div className="wizard-retention-panel">
            <label className="wizard-check">
              <input
                type="checkbox"
                checked={keepOldVersion}
                onChange={(e) => {
                  const checked = e.target.checked;
                  setKeepOldVersion(checked);
                  if (checked && keepOldVersionsPolicy === 'never') {
                    setKeepOldVersionsPolicy('ask');
                  } else if (!checked && keepOldVersionsPolicy === 'always') {
                    setKeepOldVersionsPolicy('ask');
                  }
                }}
              />
              <span className="wizard-check-copy">
                <strong>Keep previous version on disk</strong>
                <small>
                  Keeps the old folder so you can go back to it if something breaks.
                </small>
              </span>
            </label>

            <label className="wizard-field">
              Preference for this title
              <select
                value={keepOldVersionsPolicy}
                onChange={(e) => {
                  const p = e.target.value as KeepOldVersionsPolicy;
                  setKeepOldVersionsPolicy(p);
                  if (p === 'always') {
                    setKeepOldVersion(true);
                  } else if (p === 'never') {
                    setKeepOldVersion(false);
                  }
                }}
              >
                <option value="ask">Ask me every time</option>
                <option value="always">Never delete for this title (always keep)</option>
                <option value="never">Delete every time for this title</option>
              </select>
            </label>
          </div>

          <div className="wizard-nav">
            <button type="button" className="cancel-btn" onClick={() => setStep('source')}>
              Back
            </button>
            <button type="button" className="submit-btn" onClick={() => void finish()} disabled={busy}>
              Install update
            </button>
          </div>
        </div>
      )}

      {step === 'installing' && (
        <div className="import-progress" role="status">
          <div className="import-spinner" aria-hidden />
          <h3>{progressMessage}</h3>
          <div className="progress-bar-track">
            <div className="progress-bar-fill" style={{ width: '55%' }} />
          </div>
        </div>
      )}
    </ModalDialog>
  );
}

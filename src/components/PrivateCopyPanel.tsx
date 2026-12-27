import { useCallback, useEffect, useState } from 'react';
import { safeInvoke } from '../hooks/useTauri';
import { useLaunchStore } from '../stores/launchStore';
import { Game, PrivateCopy } from '../types';
import { formatError, openInFileManager } from '../utils/paths';
import { showToast } from '../utils/toast';
import './ProtectionPanel.css';

/** With a space that doesn't break the line. */
export function megabytes(bytes: number): string {
  return `${Math.max(1, Math.round(bytes / (1024 * 1024)))}\u00a0MB`;
}

/** The backend's answer when History can't take a reset back. */
const TOO_MUCH_TO_KEEP = 'TOO_MUCH_TO_KEEP';

/** The copy that a sandboxed title runs from when its story changes its own files. Nothing for one
 * whose sandbox is `blocked`, since that doesn't open at all. */
export function PrivateCopyPanel({ game, blocked = false, installs = 0 }: {
  game: Game;
  blocked?: boolean;
  /** Asked again when this changes: a reinstall can bring back a folder that was missing. */
  installs?: number;
}) {
  const [copy, setCopy] = useState<PrivateCopy | null>(null);
  const [asking, setAsking] = useState(false);
  const [tooMuch, setTooMuch] = useState(false);
  const [busy, setBusy] = useState(false);
  const { id, sandboxed } = game;
  // The first launch makes the copy.
  const phase = useLaunchStore((s) => s.phase);

  const load = useCallback(
    () => safeInvoke<PrivateCopy | null>('get_private_copy', { gameId: id }).catch(() => null),
    [id]
  );
  useEffect(() => {
    let current = true;
    void load().then((found) => current && setCopy(found?.bytes ? found : null));
    return () => {
      current = false;
    };
  }, [load, sandboxed, phase, installs]);

  if (!sandboxed || blocked || !copy) return null;
  const { path } = copy;

  const close = () => {
    setAsking(false);
    setTooMuch(false);
  };
  const reset = async () => {
    setBusy(true);
    try {
      await safeInvoke('reset_private_copy', { gameId: id, anyway: tooMuch });
      showToast('The game’s files will be back as installed the next time you open it', 'success');
      close();
    } catch (e) {
      if (formatError(e) === TOO_MUCH_TO_KEEP) setTooMuch(true);
      else showToast(formatError(e), 'error');
    } finally {
      setBusy(false);
    }
  };
  const show = () => openInFileManager(path ?? '').catch((e) => showToast(formatError(e), 'error'));

  return (
    <div className="protection-panel is-contained" role="group" aria-label="Private copy">
      <p className="protection-copy-text">
        <strong>Private copy</strong>
      </p>
      {path === null ? (
        <p className="protection-copy-text">
          {`This game changes its own files as part of the story. VNCove makes a private copy of it the first time you open it, so the installed game stays as it is. The copy takes up to ${megabytes(copy.bytes)}.`}
        </p>
      ) : (
        <>
          <p className="protection-copy-text">
            {`This game changes its own files as part of the story, so it runs from a private copy. ${
              copy.shares_space
                ? 'The copy shares its space with the installed game, so it takes little of its own.'
                : `The copy takes up to ${megabytes(copy.bytes)}.`
            }`}
          </p>
          <p className="protection-copy-text">
            If the story asks you to look at the game’s files or change them, do that in this copy.
          </p>
          {asking ? (
            <>
              <p className="protection-copy-text">
                {tooMuch
                  ? 'The story changed more than History can keep, so a reset can’t be undone. The changed files would be lost. Your saves and progress stay.'
                  : 'Put the game’s files back as they were installed? Your saves and progress stay, and some games then offer to start over. History keeps the files from before.'}
              </p>
              <div className="sandbox-meta-row">
                <button type="button" className="sandbox-reveal-btn" disabled={busy} onClick={() => void reset()}>
                  {tooMuch ? 'Reset anyway' : 'Reset'}
                </button>
                <button type="button" className="sandbox-reveal-btn" disabled={busy} onClick={close}>
                  Cancel
                </button>
              </div>
            </>
          ) : (
            <div className="sandbox-meta-row">
              <button type="button" className="sandbox-reveal-btn" onClick={() => void show()}>
                Show its files
              </button>
              <button type="button" className="sandbox-reveal-btn" onClick={() => setAsking(true)}>
                Reset the copy
              </button>
            </div>
          )}
        </>
      )}
    </div>
  );
}

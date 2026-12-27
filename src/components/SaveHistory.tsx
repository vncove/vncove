import { useEffect, useRef, useState } from 'react';
import { safeInvoke } from '../hooks/useTauri';
import { useLaunchStore } from '../stores/launchStore';
import { formatDateTime } from '../utils/libraryFilter';
import { formatError } from '../utils/paths';
import { safeSlot } from '../utils/spoilerSave';
import { showToast } from '../utils/toast';
import './SaveHistory.css';

type Slot = { index: number; slot: string; label: string | null; auto: boolean; missing: boolean; second_copy?: boolean };
type Moment = {
  id: number;
  at: string;
  reason: string;
  pinned: boolean;
  slots: Slot[];
  progress: boolean;
  single: boolean;
};
type Listing = { moments: Moment[]; undo: string | null; selected: string | null; notice?: string | null };
const views = ['All sessions', 'Earlier autosaves', 'Missing slots', 'Pinned'] as const;
type View = (typeof views)[number];
type Props = { gameTitle?: string; gameId: string; reveal: boolean; onChanged: (slot: string | null) => Promise<void> };

/** A question takes the focus, and comes into view with its answers. */
const focusOnMount = (element: HTMLElement | null) => {
  element?.focus({ preventScroll: true });
  element?.parentElement?.scrollIntoView?.({ block: 'nearest' });
};

// Fixed messages from save_history that contain no slot labels, scene text or paths.
const SAFE_HISTORY_ERRORS = new Set([
  'These saves already match.',
  'Close the game first.',
  'VNCove is still busy with this title. Try again in a moment.',
  'The original save folder is unavailable. No changes made.',
  'No available slot',
  'No saves or progress found yet.',
  'Saves have changed since this restore. Use History to recover a copy instead.',
  'Choose an empty slot for a device copy.',
  'Open the game once to create its save folder.',
  'No matching saves in that moment',
  'The save folders changed. Copy an individual slot instead.',
  'A save folder uses a symbolic link. No files changed.',
  'A save changed while copying. Try again.',
  'Saves changed during restore. Please retry.',
  'A slot changed. Its new contents were kept.',
  'Restore verification failed. Your safety copy is in History.',
]);

function historyErrorMessage(error: unknown, reveal: boolean): string {
  const message = formatError(error);
  // The backend adds this to the reason when a restore stops halfway.
  const reason = message.replace(' A safety copy is available in History. Check the live slots before continuing.', '');
  if (reveal || SAFE_HISTORY_ERRORS.has(reason)) return message;
  return 'Could not complete the save operation. Close the game and try again.';
}

function Thumbnail({ gameId, moment, index }: { gameId: string; moment: number; index: number }) {
  const [url, setUrl] = useState('');
  useEffect(() => {
    let active = true;
    let objectUrl = '';
    void safeInvoke<ArrayBuffer>('history_screenshot', { gameId, moment, index })
      .then((bytes) => {
        if (!active || !bytes?.byteLength) return;
        objectUrl = URL.createObjectURL(new Blob([bytes], { type: 'image/png' }));
        setUrl(objectUrl);
      })
      .catch(() => {
        /* Ren’Py saves can omit previews. */
      });
    return () => {
      active = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [gameId, moment, index]);
  return url ? <img src={url} width={104} alt="" /> : null;
}

export function SaveHistory({ gameTitle, gameId, reveal, onChanged }: Props) {
  const running = useLaunchStore((s) => Boolean(s.running[gameId]));
  const [data, setData] = useState<Listing>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [view, setView] = useState<View>('All sessions');
  const [expanded, setExpanded] = useState<number | null>(null);
  const [confirm, setConfirm] = useState('');
  const dialog = useRef<HTMLDialogElement>(null);
  const request = useRef(0);
  const historyBtn = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLButtonElement | null>(null);
  const trigger = useRef<HTMLButtonElement | null>(null);
  const refocusTrigger = useRef(false);
  const [announcement, setAnnouncement] = useState('');
  function ask(key: string, button: HTMLButtonElement) {
    trigger.current = button;
    setConfirm(key);
  }
  async function run(action: string, moment?: number, index?: number) {
    const seq = ++request.current;
    const confirmed = action === 'restore' || action === 'progress';
    setBusy(true);
    setError('');
    setConfirm('');
    setAnnouncement('');
    try {
      const next = await safeInvoke<Listing>('save_history', { gameId, action, moment, index });
      if (seq !== request.current) return;
      setData(next);
      if (action === 'capture') setAnnouncement('Safety copy made.');
      if (['undo', 'restore', 'copy', 'progress'].includes(action)) {
        dialog.current?.close();
        focusOpener();
        if (next.notice) showToast(next.notice, 'info');
        else showToast(
          next.selected
            ? 'Recovered to Save ' + next.selected + '. Existing slots are unchanged.'
            : action === 'undo'
              ? 'Restore undone.'
              : 'Restored. Your safety copy is in History.',
          'success',
        );
        await onChanged(next.selected);
      }
    } catch (e) {
      if (seq === request.current) {
        if (confirmed) refocusTrigger.current = true;
        setError(historyErrorMessage(e, reveal));
      }
    } finally {
      if (seq === request.current) setBusy(false);
    }
  }
  useEffect(() => {
    if (!busy && refocusTrigger.current) {
      refocusTrigger.current = false;
      trigger.current?.focus();
    }
  }, [busy]);
  useEffect(() => {
    void run('list');
    return () => {
      request.current++;
    };
  }, [gameId, running]);
  function open(next: View, button?: HTMLButtonElement | null) {
    opener.current = button ?? historyBtn.current;
    setExpanded(null);
    setView(next);
    setConfirm('');
    dialog.current?.showModal();
  }
  function focusOpener() {
    const target = opener.current?.isConnected ? opener.current : historyBtn.current;
    target?.focus();
  }
  function handleDialogClose() {
    setConfirm('');
    focusOpener();
  }
  const latest = data?.moments[0];
  const undo = data?.undo && (
    <button className="btn-secondary" disabled={busy || running} onClick={() => void run('undo')}>
      Undo {data.undo}
    </button>
  );
  const filtered =
    data?.moments
      .map((m) => ({
        ...m,
        slots: m.slots.filter((s) =>
          view === 'Earlier autosaves' ? s.auto : view === 'Missing slots' ? s.missing : true,
        ),
      }))
      .filter((m) => (view === 'Pinned' ? m.pinned : view === 'All sessions' || m.slots.length > 0)) ??
    [];
  return (
    <div className="history-bar">
      <span>
        {latest
          ? 'Last safety copy · ' + formatDateTime(latest.at)
          : busy
            ? 'Checking save history…'
            : 'No safety copy yet'}
      </span>
      <button
        ref={historyBtn}
        className="btn-secondary"
        onClick={(e) => open('All sessions', e.currentTarget)}
      >
        History
      </button>
      {data?.moments.some((m) => m.slots.some((s) => s.auto)) && (
        <button className="btn-secondary" onClick={(e) => open('Earlier autosaves', e.currentTarget)}>
          Earlier autosaves
        </button>
      )}
      {undo}
      {error && <span role="alert">{error}</span>}
      <dialog
        className="history-dialog"
        ref={dialog}
        aria-label="Save history"
        onClose={handleDialogClose}
      >
        <div className="history-bar history-head">
          <h2>Save history</h2>
          <button className="btn-secondary" onClick={() => dialog.current?.close()}>
            Back to saves
          </button>
        </div>
        <p>
          Local copies include saves, autosaves, quicksaves and game progress. They stay on this device.
          Pinned sessions are easy to find.
        </p>
        <div className="history-bar">
          {views.map((v) => (
            <button
              className="btn-secondary"
              aria-pressed={view === v}
              key={v}
              onClick={() => {
                setView(v);
                setConfirm('');
              }}
            >
              {v}
            </button>
          ))}
        </div>
        <div className="history-bar">
          <button
            className="btn-secondary"
            disabled={running}
            aria-disabled={busy}
            onClick={() => {
              if (!busy) void run('capture');
            }}
          >
            Make safety copy
          </button>
          {undo}
        </div>
        <p className="sr-only" role="status">{announcement}</p>
        {running && <p>Close the game before restoring saves.</p>}
        {error && <p role="alert">{error}</p>}
        {view === 'Missing slots' && (
          <p>These slots are no longer in the game. Recovering one creates a new manual save.</p>
        )}
        {!filtered.length && <p>{busy ? 'Checking copies…' : 'No matching history yet.'}</p>}
        {filtered.map((m) => (
          <details key={m.id + '-' + view} open={expanded === m.id}>
            <summary
              onClick={(e) => {
                e.preventDefault();
                setConfirm('');
                setExpanded(expanded === m.id ? null : m.id);
              }}
            >
              {m.pinned ? 'Pinned · ' : ''}
              {m.reason} · {formatDateTime(m.at)} · {m.slots.length} {m.slots.length === 1 ? 'save' : 'saves'}
            </summary>
            <div className="history-bar">
              <button className="btn-secondary" disabled={busy} onClick={() => void run('pin', m.id)}>
                {m.pinned ? 'Unpin' : 'Pin'}
              </button>
              {!m.single && view !== 'Earlier autosaves' && view !== 'Missing slots' && (
                <>
                  {m.slots.length > 0 && (
                    <button
                      className="btn-secondary"
                      disabled={busy || running}
                      onClick={(e) => ask('restore' + m.id, e.currentTarget)}
                    >
                      Restore all saves
                    </button>
                  )}
                  {m.progress && (
                    <button
                      className="btn-secondary"
                      disabled={busy || running}
                      onClick={(e) => ask('progress' + m.id, e.currentTarget)}
                    >
                      Restore gallery and endings
                    </button>
                  )}
                </>
              )}
            </div>
            {(['restore', 'progress'] as const).map(
              (a) =>
                confirm === a + m.id && (
                  <div key={a} className="history-question">
                    <p ref={focusOnMount} tabIndex={-1}>
                      {a === 'restore'
                        ? 'Replace all current slots with this session. Slots missing from this session will only be in History. If you sync, the other device still has them, and one saved there again comes back. Gallery and endings stay unchanged.'
                        : 'Replace game progress, including gallery and endings. Save slots stay unchanged.'}{' '}
                      A safety copy is made first.
                    </p>
                    <div className="history-bar">
                      <button
                        className="btn-primary"
                        disabled={busy || running}
                        onClick={() => void run(a, m.id)}
                      >
                        Confirm restore
                      </button>
                      <button className="btn-secondary" onClick={() => {
                        trigger.current?.focus();
                        setConfirm('');
                      }}>
                        Cancel
                      </button>
                    </div>
                  </div>
                ),
            )}
            {expanded === m.id &&
              m.slots.map((s, i) => (
                <div className="history-bar" key={s.index}>
                  {reveal && <Thumbnail gameId={gameId} moment={m.id} index={s.index} />}
                  <span>
                    Save {reveal ? s.slot : (safeSlot(s.slot) ?? i + 1)}
                    {s.second_copy ? ' · Ren’Py’s second copy' : ''}
                    {reveal && s.label ? ' · ' + s.label : ''}
                  </span>
                  <button
                    className="btn-secondary"
                    disabled={busy || running}
                    aria-label={`Recover to empty slot from save ${reveal ? s.slot : (safeSlot(s.slot) ?? i + 1)}${s.second_copy ? ', Ren’Py’s second copy' : ''}, ${m.reason}, ${formatDateTime(m.at)}${gameTitle ? ' for ' + gameTitle : ''}`}
                    onClick={() => void run('copy', m.id, s.index)}
                  >
                    Recover to empty slot
                  </button>
                </div>
              ))}
          </details>
        ))}
      </dialog>
    </div>
  );
}

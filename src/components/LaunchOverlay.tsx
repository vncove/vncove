import { useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router-dom';
import { GAME_MISSING, NO_GAME_FILES, useLaunchStore } from '../stores/launchStore';
import { useReadingHabitsStore } from '../stores/readingHabitsStore';
import { safeInvoke } from '../hooks/useTauri';
import { megabytes } from './PrivateCopyPanel';
import { LaunchApproval, RenpySdk, SuitedRuntime } from '../types';
import { formatError, isPlatformMac } from '../utils/paths';
import { capsForEngine } from '../utils/engine';
import { FOCUSABLE } from '../utils/dialogFocus';
import { showToast } from '../utils/toast';
import { onSdkProgress, type SdkProgress } from '../utils/sdkDownload';
import { IconClock, IconCheck, IconPlay } from './Icons';
import './LaunchOverlay.css';

const TIPS = [
  'Save often in unfinished builds. Crashes happen.',
  'Ren’Py: Ctrl+S quick-save, Ctrl+L quick-load (when the title allows it).',
  'Hold Ctrl to skip dialogue in many Ren’Py titles.',
  'Fullscreen is often F or Alt+Enter, depending on the engine.',
  'The title page shows what a game can reach on your computer, and where its saves are.',
  'Rate or jot notes on the title page when you take a break.',
];

/**
 * The errors that another Ren’Py SDK may get past: there is no engine for this computer, the engine
 * is broken or won’t start here, or the game closed at once. Everything else (a game that is still
 * open, a file without permission, a full disk) would stop an SDK too. Each one starts the message,
 * because the rest can hold the names of files.
 */
const SDK_CAN_HELP = new RegExp([
  '^This Windows game (was made with|may open with|needs Wine)',
  '^You last played this Windows game with',
  '^This title looks like a Windows build',
  '^Wine launch failed',
  '^This Ren.Py (title is a Mac build|title has no Linux version|runtime is incomplete)',
  '^Couldn.t find a (way to open|Windows executable for) this Ren.Py title',
  '^Ren.Py SDK not found or incomplete',
  '^The game closed right after it started',
  // The computer can't run the engine: macOS, Linux, and two of Windows.
  '^Couldn.t start .*(\\(os error (86|193|216)\\)|Exec format error \\(os error 8\\))$',
].join('|'));

/** These errors are worded to be read as they are. They say what to change. */
const ABOUT_SANDBOX = /bubblewrap|sandbox/i;
function phaseCopy(phase: string, hasPid: boolean) {
  switch (phase) {
    case 'starting':
      return {
        status: 'Opening…',
        detail: 'Starting the title in another window.',
      };
    case 'confirming':
      return {
        status: 'Almost there…',
        detail: 'Waiting for the game window. It isn’t open yet.',
      };
    case 'ready':
      return {
        status: 'Reading in another window',
        detail: hasPid
          ? 'This screen stays until you quit the title. Return to VNCove anytime.'
          : 'Return to VNCove anytime. VNCove can’t always tell when this one quits.',
      };
    case 'failed':
      return {
        status: 'Couldn’t open',
        detail: 'Try again, or open Details if you need technical notes.',
      };
    default:
      return { status: '', detail: '' };
  }
}

function approvalCopy(approval: LaunchApproval | null, sandboxed: boolean) {
  const mark = approval?.downloaded ? ' Your computer marked it as downloaded from the internet.' : '';
  // In the words of the title page. macOS leaves this open; see docs/THREAT_MODEL.md.
  const gap = sandboxed && isPlatformMac() ? ' The game can ask macOS to open a web page or another installed app, which then runs outside the sandbox.' : '';
  const reach = sandboxed ? '' : ' The sandbox is off for this title, so it can reach everything you can.';
  return approval?.changed
    ? {
        status: 'This game’s files have changed',
        detail: `They aren’t the ones you approved. An update or a mod does this. So can playing with the sandbox off, when a game may rewrite some of its own files. Open it only if you know what changed them.${reach}`,
      }
    : {
        status: 'Open this game for the first time?',
        detail: `VNCove can’t tell whether a game is harmful. Open it only if you trust where you got it.${mark}${gap}${reach}`,
      };
}

/** Which findings the open list has. VNCove gets only the most serious ones of very many. */
function findingsShown({ findings, findings_count: total }: LaunchApproval) {
  return total > findings.length
    ? `the first ${findings.length} of ${total.toLocaleString()} findings`
    : `all ${total} findings`;
}

function savesCopy(problem: string | null, slot: string | null) {
  return problem === null
    ? {
        status: 'This save was made somewhere else',
        detail: `It may come from another computer, or from before you changed this title’s sandbox. A save can run code, so load it only if you trust where it came from. To use it, open the main menu and load slot ${slot} from its own Load screen. The game asks you there first.`,
      }
    : {
        status: 'Some saves may be missing from the sandbox',
        detail: 'VNCove turned the sandbox on for this title, but couldn’t copy all its saves into it. They are safe where they were. Try again, or open the main menu, where the game’s own Load screen shows which saves are there. Some of those may be older copies.',
      };
}

function shouldOfferPinnedRuntime(
  phase: string,
  engine: string | undefined,
  error: string | null
): boolean {
  if (phase !== 'failed') return false;
  const caps = capsForEngine(engine);
  return (caps.runtime_pin || caps.host_runtime_match) && SDK_CAN_HELP.test(error ?? '');
}

function formatSessionDuration(secs: number): string {
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = secs % 60;
  if (h > 0) {
    return `${h}h ${String(m).padStart(2, '0')}m ${String(s).padStart(2, '0')}s`;
  }
  return `${String(m).padStart(2, '0')}:${String(s).padStart(2, '0')}`;
}

export function LaunchOverlay() {
  const navigate = useNavigate();
  const phase = useLaunchStore((s) => s.phase);
  const game = useLaunchStore((s) => s.game);
  const requestedSlot = useLaunchStore((s) => s.requestedSlot);
  const logs = useLaunchStore((s) => s.logs);
  const error = useLaunchStore((s) => s.error);
  const verbose = useLaunchStore((s) => s.verbose);
  const result = useLaunchStore((s) => s.result);
  const dismiss = useLaunchStore((s) => s.dismiss);
  const setVerbose = useLaunchStore((s) => s.setVerbose);
  const openTitle = useLaunchStore((s) => s.openTitle);
  const approval = useLaunchStore((s) => s.approval);
  const approveAndOpen = useLaunchStore((s) => s.approveAndOpen);
  const savesProblem = useLaunchStore((s) => s.savesProblem);
  const reopen = useLaunchStore((s) => s.reopen);

  const [tipIndex, setTipIndex] = useState(0);
  const tips = game?.engine === 'renpy' ? TIPS : TIPS.filter((tip) => !tip.includes('Ren’Py'));
  const [sdks, setSdks] = useState<RenpySdk[]>([]);
  const [sdkPath, setSdkPath] = useState('');
  const [madeWith, setMadeWith] = useState<string | null>(null);
  const [suits, setSuits] = useState(false);
  const [lastPlayedOn, setLastPlayedOn] = useState<string | null>(null);
  const [inCatalog, setInCatalog] = useState(true);
  const [download, setDownload] = useState<SuitedRuntime['download']>(null);
  /** The version being downloaded. It goes on if the reader closes this screen. */
  const [downloading, setDownloading] = useState<string | null>(null);
  const [progress, setProgress] = useState<SdkProgress | null>(null);
  const [downloadError, setDownloadError] = useState<string | null>(null);
  const [showsAll, setShowsAll] = useState(false);
  const [elapsedSecs, setElapsedSecs] = useState(0);

  const dailyGoalMinutes = useReadingHabitsStore((s) => s.dailyGoalMinutes);
  const todaySecs = useReadingHabitsStore((s) => s.todaySecs);
  const getActiveSession = useLaunchStore((s) => s.getActiveSession);

  const onlySaves = phase === 'failed' && error === NO_GAME_FILES;
  const missing = onlySaves || (phase === 'failed' && error === GAME_MISSING);
  const fetchStats = useReadingHabitsStore((s) => s.fetchStats);
  // Today's total isn't kept across a restart, so read it when this screen needs it.
  useEffect(() => {
    if (phase === 'ready') void fetchStats();
  }, [phase, fetchStats]);

  const offerSdk = !missing && shouldOfferPinnedRuntime(phase, game?.engine, error);

  useEffect(() => {
    if (phase !== 'ready' || !game) {
      setElapsedSecs(0);
      return;
    }
    const tick = () => {
      const active = getActiveSession();
      if (active && active.gameId === game.id) {
        setElapsedSecs(active.elapsedSecs);
      }
    };
    tick();
    const t = window.setInterval(tick, 1000);
    return () => window.clearInterval(t);
  }, [phase, game?.id, getActiveSession]);

  useEffect(() => {
    if (phase === 'idle') return;
    setTipIndex(Math.floor(Math.random() * tips.length));
    const t = window.setInterval(() => {
      setTipIndex((i) => (i + 1) % tips.length);
    }, 14000);
    return () => window.clearInterval(t);
  }, [phase, game?.id]);

  useEffect(() => {
    setDownload(null);
    setDownloadError(null);
    if (!offerSdk || !game) return;
    let current = true;
    void Promise.all([
      safeInvoke<RenpySdk[]>('list_renpy_sdks'),
      safeInvoke<SuitedRuntime>('suited_renpy_sdk', { gameId: game.id }),
    ])
      .catch(() => [[], null] as const)
      .then(([list, suited]) => {
        if (!current) return;
        setSdks([...(list || [])]);
        // An SDK of another series would only crash, so then the reader picks.
        setSdkPath(suited?.path ?? '');
        setSuits(Boolean(suited?.path));
        setInCatalog(suited?.in_catalog ?? true);
        setDownload(suited?.download ?? null);
        setMadeWith(suited?.version ?? null);
        setLastPlayedOn(suited?.newer_than_registered ?? null);
      });
    return () => {
      current = false;
    };
  }, [offerSdk, game?.id]);

  useEffect(() => {
    if (!downloading) return;
    setProgress(null);
    return onSdkProgress(setProgress);
  }, [downloading]);

  useEffect(() => setShowsAll(false), [approval]);

  const open = phase !== 'idle' && game !== null;
  const asking = phase === 'approval' || phase === 'saves';
  // A question or an error: something to answer, so it takes focus and Escape.
  const answering = asking || phase === 'failed';
  const panelRef = useRef<HTMLDivElement>(null);
  /** The answer that changes nothing, or Retry after an error. */
  const primaryRef = useRef<HTMLButtonElement>(null);
  const opener = useRef<HTMLElement | null>(null);

  // Read as this screen is asked for. By the time it renders, Open is disabled and has lost focus.
  useEffect(() => useLaunchStore.subscribe((next, previous) => {
    if (previous.phase !== 'idle' || next.phase === 'idle') return;
    const active = document.activeElement;
    // Retry and "Open game" close this screen and open it again. Open is still where it began.
    if (panelRef.current?.contains(active)) return;
    opener.current = active instanceof HTMLElement && active !== document.body ? active : null;
  }), []);

  useEffect(() => {
    if (open) return;
    const target = opener.current;
    opener.current = null;
    if (target?.isConnected) target.focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    (answering ? primaryRef.current : panelRef.current)?.focus();
  }, [open, phase, game?.id]);

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      const panel = panelRef.current;
      // A dialog above this one has already used the key.
      if (!panel || e.defaultPrevented) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        // Only ever the answer that changes nothing. A title that is opening or running is left as it is.
        if (answering) dismiss();
        return;
      }
      if (e.key !== 'Tab') return;
      const controls = panel.querySelectorAll<HTMLElement>(FOCUSABLE);
      const first = controls[0];
      const last = controls[controls.length - 1];
      const active = document.activeElement;
      if (active === panel || !panel.contains(active) || active === (e.shiftKey ? first : last)) {
        e.preventDefault();
        (e.shiftKey ? last : first)?.focus();
      }
    };
    const onFocus = (e: FocusEvent) => {
      const target = e.target as Element;
      // A <dialog> shown as modal (Help) is above this screen and keeps its own focus.
      if (panelRef.current?.contains(target) || target.closest?.('dialog[open]')) return;
      (primaryRef.current ?? panelRef.current)?.focus();
    };
    document.addEventListener('keydown', onKey, true);
    document.addEventListener('focusin', onFocus);
    return () => {
      document.removeEventListener('keydown', onKey, true);
      document.removeEventListener('focusin', onFocus);
    };
  }, [open, answering, dismiss]);

  if (phase === 'idle' || !game) return null;

  const hasPid = result?.pid != null;
  const { status, detail } =
    phase === 'approval' ? approvalCopy(approval, game.sandboxed)
    : phase === 'saves' ? savesCopy(savesProblem, requestedSlot)
    : onlySaves ? {
      status: 'No game files yet',
      detail: game.itch_url
        ? 'VNCove has only the saves for this title. Download the game on its page, or add a folder or ZIP you already have.'
        : 'VNCove has only the saves for this title. To read it here, add the game’s folder or ZIP.',
    }
    : missing ? {
      status: 'Couldn’t open',
      detail: 'VNCove can’t find this title’s folder. It may have been moved, renamed or deleted.',
    }
    : phaseCopy(phase, hasPid);
  // Screen readers give this with the dialog and with the focused button, so the reason is heard.
  const describedBy = answering ? 'launch-status launch-detail launch-more' : undefined;
  const busy = phase === 'starting' || phase === 'confirming';

  /** No SDK of the game's series, and none to download. */
  const nowhere = Boolean(madeWith) && !suits && !inCatalog;
  const retryWithSdk = () => {
    dismiss();
    void openTitle(game, { slot: requestedSlot, runtime: sdkPath });
  };

  const downloadAndOpen = async (version: string) => {
    setDownloading(version);
    setDownloadError(null);
    /** The reader hasn’t closed this error or gone on to something else. */
    const isWaiting = () => {
      const now = useLaunchStore.getState();
      return now.phase === 'failed' && now.game?.id === game.id;
    };
    try {
      const sdk = await safeInvoke<RenpySdk>('download_renpy_sdk', { version });
      if (isWaiting()) {
        dismiss();
        void openTitle(game, { slot: requestedSlot, runtime: sdk.path });
      } else {
        showToast(`Ren’Py ${version} installed`, 'success');
      }
    } catch (e) {
      if (isWaiting()) setDownloadError(formatError(e));
      else showToast(formatError(e), 'error');
    } finally {
      setDownloading(null);
    }
  };

  const goRegisterSdk = () => {
    dismiss();
    navigate('/settings#settings-renpy-sdk');
  };

  return (
    <div className="launch-overlay">
      <div className="launch-scrim" aria-hidden />
      <div
        ref={panelRef}
        className="launch-panel"
        role={answering ? 'alertdialog' : 'dialog'}
        aria-modal="true"
        // "Opening…" is part of the name, to be heard as focus arrives. A live region is not: the
        // screen reader drops it while it announces the dialog.
        aria-labelledby={phase === 'starting' ? 'launch-title launch-status' : 'launch-title'}
        aria-describedby={describedBy}
        tabIndex={-1}
      >
        <p className="launch-kicker">VNCove</p>
        <h1 id="launch-title" className="launch-title">
          {game.title}
        </h1>

        <p id="launch-status" className="launch-status" aria-hidden={!answering || undefined}>
          {status}
        </p>
        {/* Progress is announced here. It can't be the line above: WebKit leaves a live region out of
            a description, and one that only appears with its text isn't announced. */}
        <p className="sr-only" role="status">{answering || phase === 'starting' ? '' : status}</p>
        {detail && <p id="launch-detail" className="launch-detail">{detail}</p>}

        {busy && (
          <div className="launch-pulse" aria-hidden>
            <span />
            <span />
            <span />
          </div>
        )}

        {phase === 'ready' && (() => {
          const totalTodayMins = Math.round(todaySecs / 60);
          const isGoalMet = todaySecs >= dailyGoalMinutes * 60;
          const targetSecs = Math.max(1, dailyGoalMinutes * 60);
          const progressPct = Math.min(100, Math.round((todaySecs / targetSecs) * 100));

          return (
            <div className="launch-reading-hud">
              <div className="launch-alive" aria-hidden>
                <span className="launch-alive-dot" />
                <span>Reading now</span>
                <span className="launch-timer-live">
                  <IconClock size={12} /> {formatSessionDuration(elapsedSecs)}
                </span>
              </div>
              <div className="launch-habit-meter">
                <div className="launch-habit-meter-labels">
                  <span className="launch-habit-today" title="Saved reading time updates every 30 seconds">Today: <strong>{totalTodayMins}m</strong> / {dailyGoalMinutes}m</span>
                  <span className={`launch-habit-target ${isGoalMet ? 'is-met' : ''}`}>
                    {isGoalMet ? (
                      <>
                        <IconCheck size={12} /> Daily goal reached!
                      </>
                    ) : (
                      `${Math.max(1, dailyGoalMinutes - totalTodayMins)}m remaining`
                    )}
                  </span>
                </div>
                <div
                  className="launch-habit-track"
                  role="progressbar"
                  aria-valuenow={progressPct}
                  aria-valuemin={0}
                  aria-valuemax={100}
                >
                  <div
                    className={`launch-habit-fill ${isGoalMet ? 'is-complete' : ''}`}
                    style={{ width: `${progressPct}%` }}
                  />
                </div>
              </div>
            </div>
          );
        })()}

        {phase === 'approval' && (
          <div id="launch-more" className="launch-approval">
            {approval && approval.findings.length > 0 ? (
              <>
                <p>VNCove’s scan noticed:</p>
                {/* Not a list: WebKit leaves list items out of a description, so VoiceOver would skip them. */}
                <div className="launch-findings">
                  {approval.findings.slice(0, 5).map((finding, i) => (
                    <p key={i}>{finding}</p>
                  ))}
                </div>
                {approval.findings_count > 5 && <p>And {(approval.findings_count - 5).toLocaleString()} more.</p>}
              </>
            ) : (
              <p>VNCove’s scan noticed nothing unusual. That doesn’t mean the game is harmless.</p>
            )}
            {approval?.copy_bytes ? (
              <p>
                {`This game changes its own files as part of the story, so VNCove runs it from a private copy. The copy takes up to ${megabytes(approval.copy_bytes)}.`}
              </p>
            ) : null}
            <p>VNCove asks again only if the game’s files change.</p>
          </div>
        )}
        {/* Apart from the text above, which is read out with the question. */}
        {phase === 'approval' && approval && approval.findings.length > 5 && (
          <>
            <button type="button" className="btn-secondary launch-all-toggle" aria-expanded={showsAll} onClick={() => setShowsAll(!showsAll)}>
              {showsAll ? 'Hide findings' : `Show ${findingsShown(approval)}`}
            </button>
            {showsAll && (
              <div className="launch-all-findings" role="region" aria-label={findingsShown(approval).replace(/^./, (letter) => letter.toUpperCase())} tabIndex={0}>
                <ul>
                  {approval.findings.map((finding, i) => <li key={i}>{finding}</li>)}
                </ul>
              </div>
            )}
          </>
        )}

        {phase === 'saves' && savesProblem !== null && (
          <p id="launch-more" className="launch-error">{savesProblem}</p>
        )}

        {phase === 'failed' && error && !missing && (
          <p id="launch-more" className="launch-error">
            {verbose || ABOUT_SANDBOX.test(error) ? error : 'Open Details to see the error. Logs may contain game filenames or story text.'}
          </p>
        )}

        {offerSdk && (
          <div className="launch-sdk-panel">
            <p className="launch-sdk-copy">
              {madeWith
                ? `This game was made with Ren’Py ${madeWith}${nowhere ? ', and VNCove has no SDK for that version.' : '. '}`
                : sdks.length > 0 && 'VNCove can’t tell which version of Ren’Py this game was made with. '}
              {nowhere
                ? sdks.length > 0 && ' You can still try one of yours, but the game will probably not open.'
                : sdks.length === 0 && !download
                ? 'Install or register a Ren’Py SDK in Settings, then retry.'
                : lastPlayedOn
                  ? `You last played this game with Ren’Py ${lastPlayedOn}, and an older version may not load its saves. ${download ? `VNCove can download Ren’Py ${download.version} from renpy.org (about ${download.approx_mb} MB).` : 'Add that version or a newer one of the same series in Settings, or choose an SDK to retry.'}`
                : download
                  ? `VNCove can run it with Ren’Py ${download.version}, which it downloads from renpy.org (about ${download.approx_mb} MB).`
                : madeWith && !suits
                  ? 'It needs an SDK of the same series, and none of your SDKs is. Download one, then retry.'
                  : 'Choose an SDK of the same series to retry. If the game stays open for 30 seconds, VNCove keeps using that version for it.'}
            </p>
            {!suits && download && (
              <button
                type="button"
                className="btn-primary"
                // Not `disabled`, which would drop the keyboard's place.
                aria-disabled={downloading !== null}
                onClick={() => {
                  if (!downloading) void downloadAndOpen(download.version);
                }}
              >
                {downloading ? 'Downloading…' : `Download Ren’Py ${download.version} and open`}
              </button>
            )}
            {/* Always here, or its text isn't announced. Each percent would be too much to hear. */}
            <p className="sr-only" role="status">{downloading && `Downloading Ren’Py ${downloading}…`}</p>
            {downloading && (
              <p className="launch-sdk-copy">
                {progress?.message ?? `Downloading Ren’Py ${downloading}…`}{progress?.pct != null && ` ${progress.pct}%`}
              </p>
            )}
            {downloadError && <p className="launch-sdk-copy" role="alert">{downloadError}</p>}
            {sdks.length > 0 && (
              <>
                <label className="launch-sdk-field">
                  <span className="sr-only">Ren’Py SDK</span>
                  <select
                    className="filter-select"
                    value={sdkPath}
                    onChange={(e) => setSdkPath(e.target.value)}
                  >
                    {!sdkPath && <option value="">Choose an SDK</option>}
                    {sdks.map((s) => (
                      <option key={s.id} value={s.path}>
                        {s.label}
                      </option>
                    ))}
                  </select>
                </label>
                <button
                  type="button"
                  className={download ? 'btn-secondary' : 'btn-primary'}
                  disabled={!sdkPath || downloading !== null}
                  onClick={retryWithSdk}
                >
                  Retry with this SDK
                </button>
              </>
            )}
            {!suits && !nowhere && !download && (
              <button type="button" className={sdks.length > 0 ? 'btn-secondary' : 'btn-primary'} onClick={goRegisterSdk}>
                Download an SDK in Settings
              </button>
            )}
          </div>
        )}

        {(phase === 'ready' || busy) && (
          <div className="launch-tip" key={tipIndex}>
            <p>{tips[tipIndex % tips.length]}</p>
          </div>
        )}

        <div className="launch-actions">
          {phase === 'failed' && !onlySaves && (
            <button
              ref={primaryRef}
              aria-describedby={describedBy}
              type="button"
              className="btn-secondary launch-primary-action"
              onClick={() => {
                const g = game;
                dismiss();
                void openTitle(g, { slot: requestedSlot });
              }}
            >
              Retry
            </button>
          )}
          <button
            type="button"
            className="btn-secondary launch-primary-action"
            onClick={dismiss}
            ref={asking || onlySaves ? primaryRef : undefined}
            aria-describedby={asking || onlySaves ? describedBy : undefined}
            key={asking ? 'decline' : 'return'}
          >
            {asking ? 'Don’t open' : 'Return to library'}
          </button>
          {phase === 'saves' && savesProblem !== null && (
            <button type="button" className="btn-secondary" onClick={() => void reopen({})}>
              Try again
            </button>
          )}
          {phase === 'approval' ? (
            <button type="button" className="launch-approve" onClick={() => void approveAndOpen()}>
              <IconPlay size={14} />
              Open game
            </button>
          ) : phase === 'saves' ? (
            <button
              type="button"
              className="btn-outline"
              onClick={() => void reopen(savesProblem === null ? { slot: null } : { slot: null, withoutSaves: true })}
            >
              Open the main menu
            </button>
          ) : missing ? (
            <button
              type="button"
              className="btn-outline"
              onClick={() => {
                dismiss();
                navigate(`/game/${game.id}`, { state: { replaceInstall: true } });
              }}
            >
              {onlySaves ? 'Add game files…' : 'Replace game files…'}
            </button>
          ) : (
            <button
              type="button"
              className="btn-outline"
              onClick={() => setVerbose(!verbose)}
              aria-expanded={verbose}
            >
              {verbose ? 'Hide details' : 'Details'}
            </button>
          )}
        </div>

        {verbose && (
          <pre className="launch-log" aria-label="Launch details">
            {logs.length === 0 ? 'No technical details yet.' : logs.join('\n')}
          </pre>
        )}
      </div>
    </div>
  );
}

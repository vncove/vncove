import { useVisitReveal } from '../components/Spoilers';
import { useCallback, useEffect, useMemo, useRef, useState, startTransition } from 'react';
import { useNavigate, useParams } from 'react-router-dom';
import { safeInvoke, isTauri } from '../hooks/useTauri';
import { Game, TextUnit } from '../types';
import { formatError } from '../utils/paths';
import { useCoverUrl } from '../utils/cover';
import { showToast } from '../utils/toast';
import { IconChevronLeft } from '../components/Icons';
import './TranslateWorkflow.css';

/** Persist in-progress translation map to localStorage so a page reload can resume. */
const CHECKPOINT_KEY = (gameId: string) => `vncove-tl-checkpoint-${gameId}`;
function saveCheckpoint(gameId: string, data: { map: Record<string, string>; sourceLang: string; targetLang: string }) {
  try { localStorage.setItem(CHECKPOINT_KEY(gameId), JSON.stringify(data)); } catch { /* storage full */ }
}
function loadCheckpoint(gameId: string): { map: Record<string, string>; sourceLang: string; targetLang: string } | null {
  try {
    const raw = localStorage.getItem(CHECKPOINT_KEY(gameId));
    if (!raw) return null;
    return JSON.parse(raw) as { map: Record<string, string>; sourceLang: string; targetLang: string };
  } catch { return null; }
}
function clearCheckpoint(gameId: string) {
  try { localStorage.removeItem(CHECKPOINT_KEY(gameId)); } catch { /* ignore */ }
}

type StepId = 'setup' | 'scan' | 'translate' | 'review' | 'install' | 'done';

const STEPS: { id: StepId; label: string }[] = [
  { id: 'setup', label: 'Languages' },
  { id: 'scan', label: 'Scan' },
  { id: 'translate', label: 'Translate' },
  { id: 'review', label: 'Review' },
  { id: 'install', label: 'Install' },
  { id: 'done', label: 'Done' },
];

const LANGS = [
  { id: 'ja', label: 'Japanese' },
  { id: 'en', label: 'English' },
  { id: 'zh-Hans', label: 'Chinese (Simplified)' },
  { id: 'zh-Hant', label: 'Chinese (Traditional)' },
  { id: 'ko', label: 'Korean' },
  { id: 'es', label: 'Spanish' },
  { id: 'fr', label: 'French' },
  { id: 'de', label: 'German' },
  { id: 'pt', label: 'Portuguese' },
  { id: 'it', label: 'Italian' },
  { id: 'ru', label: 'Russian' },
  { id: 'vi', label: 'Vietnamese' },
  { id: 'th', label: 'Thai' },
];

interface TranslateProgress {
  job_id?: string;
  phase: string;
  done: number;
  total: number;
  message: string;
  sample_source?: string | null;
  sample_target?: string | null;
}

interface ProcessLog {
  id: string;
  text: string;
  tone?: 'ok' | 'warn' | 'err' | 'muted';
}

function stepIndex(id: StepId): number {
  return STEPS.findIndex((s) => s.id === id);
}

function lineCount(count: number, modifier = '') {
  return `${count} ${modifier}${count === 1 ? 'line' : 'lines'}`;
}

function uniqueSources(units: TextUnit[]): string[] {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const u of units) {
    const s = u.source?.trim();
    if (!s || seen.has(s)) continue;
    seen.add(s);
    out.push(s);
  }
  return out;
}

export function TranslateWorkflow() {
  const coverFor = useCoverUrl();
  const { id: gameId } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [showDialogue, dialogueToggle] = useVisitReveal('dialogue', gameId);
  const activeJob = useRef<string | null>(null);
  const mounted = useRef(false);

  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      const jobId = activeJob.current;
      activeJob.current = null;
      if (jobId) void safeInvoke('cancel_apple_translate', { jobId }).catch(() => {});
    };
  }, [gameId]);

  const [game, setGame] = useState<Game | null>(null);
  const [step, setStep] = useState<StepId>('setup');
  const [sourceLang, setSourceLang] = useState('ja');
  const [targetLang, setTargetLang] = useState('en');
  const [appleOk, setAppleOk] = useState<boolean | null>(null);
  const [units, setUnits] = useState<TextUnit[]>([]);
  const [map, setMap] = useState<Record<string, string>>({});
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [progress, setProgress] = useState<TranslateProgress | null>(null);
  const [logs, setLogs] = useState<ProcessLog[]>([]);
  const [installedLines, setInstalledLines] = useState(0);
  const [hasCheckpoint, setHasCheckpoint] = useState(false);
  const logSeq = useRef(0);
  const busyRef = useRef(false);

  // Check for a saved checkpoint (from a previous interrupted translation)
  useEffect(() => {
    if (!gameId) return;
    const ck = loadCheckpoint(gameId);
    if (ck && Object.keys(ck.map).length > 0) {
      setHasCheckpoint(true);
    }
  }, [gameId]);

  // Warn user before navigating away mid-translation
  useEffect(() => {
    const handler = (e: BeforeUnloadEvent) => {
      if (busyRef.current) {
        e.preventDefault();
        e.returnValue = '';
      }
    };
    window.addEventListener('beforeunload', handler);
    return () => window.removeEventListener('beforeunload', handler);
  }, []);

  const sources = useMemo(() => uniqueSources(units), [units]);
  const mappedCount = useMemo(
    () => Object.values(map).filter((t) => t.trim().length > 0).length,
    [map]
  );
  const previewPairs = useMemo(() => {
    return (sources.length ? sources : Object.keys(map))
      .filter((s) => map[s]?.trim())
      .slice(0, 12)
      .map((s) => ({ source: s, target: map[s] }));
  }, [sources, map]);

  const pushLog = useCallback((text: string, tone?: ProcessLog['tone']) => {
    logSeq.current += 1;
    const id = `l${logSeq.current}`;
    // Repeated progress events (the helper reports completion more than once) add no information.
    setLogs((prev) => prev[prev.length - 1]?.text === text ? prev : [...prev.slice(-80), { id, text, tone }]);
  }, []);

  useEffect(() => {
    if (!gameId) return;
    let cancelled = false;
    (async () => {
      try {
        const g = await safeInvoke<Game>('get_game', { id: gameId });
        if (!cancelled) setGame(g);
      } catch (e) {
        if (!cancelled) setError(formatError(e));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [gameId]);

  useEffect(() => {
    let cancelled = false;
    (async () => {
      try {
        const ok = await safeInvoke<boolean>('apple_translate_available', {});
        if (!cancelled) setAppleOk(Boolean(ok));
      } catch {
        if (!cancelled) setAppleOk(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    if (!isTauri()) return;
    let unlisten: (() => void) | undefined;
    let cancelled = false;
    let raf = 0;
    let pending: TranslateProgress | null = null;

    const flush = () => {
      raf = 0;
      if (!pending) return;
      const snap = pending;
      pending = null;
      startTransition(() => setProgress(snap));
    };

    (async () => {
      try {
        const { listen } = await import('@tauri-apps/api/event');
        const un = await listen<TranslateProgress>('translate-progress', (event) => {
          const p = event.payload;
          if (cancelled || !p?.job_id || p.job_id !== activeJob.current) return;
          // Only counters belong in the log. Arbitrary helper text may contain dialogue.
          const message = p.done > 0 && p.total > 0
            ? `Apple Translate · ${p.done} of ${lineCount(p.total)}`
            : p.phase === 'preparing' ? 'Preparing Apple Translate…' : 'Translating…';
          pending = {
            phase: p.phase || pending?.phase || 'translating',
            done: p.done > 0 ? p.done : pending?.done ?? 0,
            total: p.total > 0 ? p.total : pending?.total ?? 0,
            message,
            sample_source: p.sample_source ?? pending?.sample_source,
            sample_target: p.sample_target ?? pending?.sample_target,
          };
          if (p.done && (p.done === p.total || p.done % 25 === 0)) pushLog(message, 'muted');
          if (!raf) {
            raf = window.requestAnimationFrame(flush);
          }
        });
        if (cancelled) un();
        else unlisten = un;
      } catch {
        /* browser */
      }
    })();
    return () => {
      cancelled = true;
      if (raf) window.cancelAnimationFrame(raf);
      unlisten?.();
    };
  }, [pushLog]);

  const backToGame = () => {
    if (gameId) navigate(`/game/${gameId}`);
    else navigate('/');
  };

  const runScan = async () => {
    if (!gameId || busyRef.current) return;
    busyRef.current = true;
    setBusy(true);
    setError(null);
    setProgress(null);
    setStep('scan');
    setUnits([]);
    setMap({});
    setLogs([]);
    pushLog('Looking for Ren’Py dialogue in game scripts…');
    try {
      const result = await safeInvoke<TextUnit[]>('extract_text_units', { gameId });
      if (!mounted.current) return;
      const list = result || [];
      setUnits(list);
      const uniq = uniqueSources(list);
      if (uniq.length === 0) {
        setError(
          'No dialogue found in separate .rpy files. This game’s scripts are probably packed in an archive (.rpa) or compiled (.rpyc), and VNCove can’t read those for translation yet. You can still import a finished translation file (.json).'
        );
        pushLog('Nothing to translate.', 'warn');
        setStep('setup');
        return;
      }
      pushLog(`Found ${lineCount(list.length, 'dialogue ')} (${uniq.length} unique).`, 'ok');
      setStep('translate');
      await runApple(uniq);
    } catch (e) {
      if (!mounted.current) return;
      const msg = showDialogue ? formatError(e) : 'Could not scan the scripts. Check that the game folder is accessible.';
      setError(msg);
      pushLog(msg, 'err');
      setStep('setup');
      showToast(`${msg}`, 'error');
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const runApple = async (texts: string[]) => {
    setStep('translate');
    setProgress({
      phase: 'preparing',
      done: 0,
      total: texts.length,
      message: 'Preparing Apple Translate…',
    });
    pushLog(
      `Sending ${lineCount(texts.length)} to Apple Translate on this Mac…`
    );
    const jobId = crypto.randomUUID();
    activeJob.current = jobId;
    try {
      const out = await safeInvoke<string[]>('run_apple_translate_batch', {
        request: {
          job_id: jobId,
          source: sourceLang,
          target: targetLang,
          texts,
        },
      });
      if (activeJob.current !== jobId) return;
      if (!out || out.length !== texts.length) {
        throw new Error(
          `Apple Translate returned ${out?.length ?? 0} lines, expected ${texts.length}`
        );
      }
      const next: Record<string, string> = {};
      texts.forEach((s, i) => {
        const t = (out[i] || '').trim();
        if (t) next[s] = t;
      });
      setMap(next);
      if (gameId) {
        saveCheckpoint(gameId, { map: next, sourceLang, targetLang });
        setHasCheckpoint(true);
      }
      pushLog(`Apple Translate finished · ${lineCount(Object.keys(next).length)}.`, 'ok');
      setProgress({
        phase: 'done',
        done: texts.length,
        total: texts.length,
        message: 'Apple Translate finished',
      });
      setStep('review');
    } catch (e) {
      if (activeJob.current !== jobId) return;
      const msg = showDialogue ? formatError(e) : 'Apple Translate could not finish. Check that both languages are downloaded in System Settings → General → Language & Region → Translation Languages, or import a translation file.';
      setError(msg);
      pushLog(msg, 'err');
      pushLog('Download both languages in System Settings → General → Language & Region → Translation Languages and try again, or import a translation file instead.', 'warn');
      setStep('setup');
      showToast(msg, 'error');
    } finally {
      if (activeJob.current === jobId) activeJob.current = null;
    }
  };

  const handleImportJson = async () => {
    try {
      const selected = await safeInvoke<string | null>('pick_file', { wanted: 'translation_map' });
      if (!mounted.current || !selected) return;
      setBusy(true);
      pushLog('Reading the translation file…');
      const parsed = await safeInvoke<Record<string, string>>('read_string_map_file', {
        path: selected,
      });
      if (!mounted.current) return;
      if (!parsed || typeof parsed !== 'object') {
        showToast('This file isn’t a translation file. It should list each original line with its translation.', 'error');
        return;
      }
      // If we haven't scanned, still install from the map keys as-is
      if (units.length === 0) {
        setMap(parsed);
        pushLog(`Imported ${lineCount(Object.keys(parsed).length)}.`, 'ok');
        setStep('review');
      } else {
        setMap((prev) => ({ ...prev, ...parsed }));
        pushLog(`Added ${lineCount(Object.keys(parsed).length)} from the file.`, 'ok');
        setStep('review');
      }
      setError(null);
    } catch (e) {
      if (mounted.current) showToast(showDialogue ? `Import failed: ${formatError(e)}` : 'Could not read the translation file. Check that it’s valid JSON.', 'error');
    } finally {
      setBusy(false);
    }
  };

  const handleInstall = async () => {
    if (!gameId || busyRef.current) return;
    const pairs = Object.entries(map)
      .filter(([, t]) => t.trim().length > 0)
      .map(([s, t]) => [s, t.trim()] as [string, string]);
    if (pairs.length === 0) {
      showToast('No translated lines to install', 'info');
      return;
    }
    busyRef.current = true;
    setBusy(true);
    setStep('install');
    setError(null);
    pushLog(`Adding ${lineCount(pairs.length)} to the game…`);
    try {
      await safeInvoke('apply_translation', {
        request: {
          game_id: gameId,
          lang: targetLang.trim() || 'en',
          units: pairs,
        },
      });
      if (!mounted.current) return;
      setInstalledLines(pairs.length);
      if (gameId) {
        clearCheckpoint(gameId);
        setHasCheckpoint(false);
      }
      pushLog('Installed. The translation is on the next time you open the game.', 'ok');
      setStep('done');
      showToast(`Translation ready · ${lineCount(pairs.length)}`, 'success');
    } catch (e) {
      if (!mounted.current) return;
      const msg = showDialogue ? formatError(e) : 'Could not install the translation. Check that the game folder is writable.';
      setError(msg);
      pushLog(msg, 'err');
      setStep('review');
      showToast(`Install failed: ${msg}`, 'error');
    } finally {
      busyRef.current = false;
      setBusy(false);
    }
  };

  const startAgain = () => {
    if (gameId) {
      clearCheckpoint(gameId);
      setHasCheckpoint(false);
    }
    setStep('setup');
    setUnits([]);
    setMap({});
    setLogs([]);
    setProgress(null);
    setError(null);
    setInstalledLines(0);
  };

  const handleResumeCheckpoint = () => {
    if (!gameId) return;
    const ck = loadCheckpoint(gameId);
    if (!ck) return;
    setSourceLang(ck.sourceLang);
    setTargetLang(ck.targetLang);
    setMap(ck.map);
    setStep('review');
    pushLog(`Loaded ${lineCount(Object.keys(ck.map).length, 'translated ')} from last time.`, 'ok');
  };

  const activeIdx = stepIndex(step);
  const pct =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.done / progress.total) * 100))
      : step === 'done'
        ? 100
        : step === 'review' || step === 'install'
          ? 100
          : 0;

  if (!gameId) {
    return (
      <div className="tlw-page">
        <p className="tlw-error">Missing game.</p>
      </div>
    );
  }

  return (
    <div className="tlw-page">
      <header className="tlw-head">
        <button type="button" className="btn-outline tlw-back" onClick={backToGame}>
          <IconChevronLeft size={14} /> Back to game
        </button>
        <div className="tlw-title-block">
          <p className="tlw-kicker">Translation setup</p>
          <h1>{game?.title || 'Game'}</h1>
          <p className="tlw-lede">
            Translate this game with Apple Translate. It runs on your Mac, and works offline once both languages
            are downloaded. The translation is added next to the original script, so you can turn it off at any time.
          </p>
        </div>
        {coverFor(game?.cover_image) ? (
          <img
            className="tlw-cover"
            src={coverFor(game?.cover_image)!}
            alt=""
            draggable={false}
          />
        ) : null}
      </header>

      <ol className="tlw-steps" aria-label="Setup steps">
        {STEPS.map((s, i) => {
          const state =
            i < activeIdx ? 'done' : i === activeIdx ? 'current' : 'todo';
          return (
            <li key={s.id} className={`tlw-step tlw-step--${state}`} aria-current={state === 'current' ? 'step' : undefined}>
              <span className="tlw-step-n">{i + 1}</span>
              <span className="tlw-step-label">{s.label}</span>
            </li>
          );
        })}
      </ol>

      <div className="tlw-layout">
        <section className="tlw-panel" aria-live="polite">
          {step === 'setup' && (
            <>
              <h2>Choose languages</h2>
              <p className="tlw-panel-lede">
                This works only for games that come with separate .rpy script files, and many released
                games don’t. If your Mac asks for a language, download both languages in System Settings → General → Language & Region → Translation Languages first.
              </p>

              <div className="tlw-lang-grid">
                <label className="tlw-field">
                  <span>The game is in</span>
                  <select
                    className="filter-select"
                    value={sourceLang}
                    onChange={(e) => setSourceLang(e.target.value)}
                    disabled={busy}
                  >
                    {LANGS.map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.label}
                      </option>
                    ))}
                  </select>
                </label>
                <label className="tlw-field">
                  <span>Translate to</span>
                  <select
                    className="filter-select"
                    value={targetLang}
                    onChange={(e) => setTargetLang(e.target.value)}
                    disabled={busy}
                  >
                    {LANGS.map((l) => (
                      <option key={l.id} value={l.id}>
                        {l.label}
                      </option>
                    ))}
                  </select>
                </label>
              </div>

              <div
                className={`tlw-apple-banner ${
                  appleOk === false ? 'is-warn' : appleOk ? 'is-ok' : ''
                }`}
              >
                <strong>Apple Translate</strong>
                {appleOk === null && <p>Checking availability…</p>}
                {appleOk === true && (
                  <p>Ready on this Mac. The first translation can take a little longer to start.</p>
                )}
                {appleOk === false && (
                  <p>
                    Apple Translate needs macOS 15 or later and Apple’s Command Line Tools. To install
                    the tools, run xcode-select --install in Terminal, then open this page again. You
                    can still use a finished translation file (.json).
                  </p>
                )}
              </div>

              {error && (
                <div className="tlw-error-box">
                  <p>{error}</p>
                </div>
              )}

              <div className="tlw-actions">
                <button
                  type="button"
                  className="btn-primary"
                  disabled={busy || sourceLang === targetLang || appleOk === false}
                  onClick={() => void runScan()}
                >
                  {busy ? 'Working…' : 'Start translating'}
                </button>
                {hasCheckpoint && (
                  <button
                    type="button"
                    className="btn-outline"
                    disabled={busy}
                    onClick={handleResumeCheckpoint}
                  >
                    Continue saved translation
                  </button>
                )}
                <button
                  type="button"
                  className="btn-outline"
                  disabled={busy}
                  onClick={() => void handleImportJson()}
                >
                  Import translation file…
                </button>
              </div>
            </>
          )}

          {(step === 'scan' || step === 'translate') && (
            <>
              <h2>{step === 'scan' ? 'Scanning scripts' : 'Translating'}</h2>
              <p className="tlw-panel-lede">
                {step === 'scan'
                  ? 'Reading the dialogue and menus in the game’s scripts…'
                  : 'Your Mac is translating each line. Stay on this page until it’s done.'}
              </p>

              <div className="tlw-progress-block">
                <div className="tlw-progress-meta">
                  <span>{progress?.message || (step === 'scan' ? 'Scanning…' : 'Translating…')}</span>
                  <span>
                    {progress && progress.total > 0
                      ? `${progress.done} / ${progress.total}`
                      : busy
                        ? '…'
                        : ''}
                  </span>
                </div>
                <div className="tlw-progress-track" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
                  <div className="tlw-progress-fill" style={{ width: `${pct}%` }} />
                </div>
              </div>

              {step === 'translate' && dialogueToggle}
              {showDialogue && (progress?.sample_source || progress?.sample_target) && (
                <div className="tlw-sample">
                  {progress.sample_source && (
                    <div>
                      <span className="tlw-sample-label">Source</span>
                      <p>{progress.sample_source}</p>
                    </div>
                  )}
                  {progress.sample_target && (
                    <div>
                      <span className="tlw-sample-label">Translation</span>
                      <p>{progress.sample_target}</p>
                    </div>
                  )}
                </div>
              )}

              <p className="tlw-hint">Leaving this page stops the translation. Nothing is added to the game until you install it.</p>
            </>
          )}

          {step === 'review' && (
            <>
              <h2>Check the translation</h2>
              <p className="tlw-panel-lede">
                {lineCount(mappedCount, 'translated ')} ready for <strong>{LANGS.find(l => l.id === targetLang)?.label ?? targetLang}</strong>
                {sources.length > 0 ? ` · ${lineCount(sources.length, 'different ')} found` : ''}.
              </p>

              {dialogueToggle}
              {showDialogue && <div className="tlw-preview">
                {previewPairs.length === 0 ? (
                  <p className="tlw-empty">No lines to show yet. Import a translation file or start over.</p>
                ) : (
                  previewPairs.map((p) => (
                    <div key={p.source} className="tlw-pair">
                      <p className="tlw-pair-src">{p.source}</p>
                      <p className="tlw-pair-dst">{p.target}</p>
                    </div>
                  ))
                )}
              </div>}

              {error && (
                <div className="tlw-error-box">
                  <p>{error}</p>
                </div>
              )}

              <div className="tlw-actions">
                <button
                  type="button"
                  className="btn-primary"
                  disabled={busy || mappedCount === 0}
                  onClick={() => void handleInstall()}
                >
                  Install and turn on
                </button>
                <button type="button" className="btn-outline" disabled={busy} onClick={startAgain}>
                  Start over
                </button>
                <button
                  type="button"
                  className="btn-outline"
                  disabled={busy}
                  onClick={() => void handleImportJson()}
                >
                  Add from a file…
                </button>
              </div>
            </>
          )}

          {step === 'install' && (
            <>
              <h2>Installing</h2>
              <p className="tlw-panel-lede">Adding the translation to the game folder…</p>
              <div className="tlw-progress-track">
                <div className="tlw-progress-fill tlw-progress-fill--pulse" style={{ width: '70%' }} />
              </div>
            </>
          )}

          {step === 'done' && (
            <>
              <h2>Ready to read</h2>
              <p className="tlw-panel-lede">
                {lineCount(installedLines || mappedCount)} in{' '}
                <strong>{LANGS.find(l => l.id === targetLang)?.label ?? targetLang}</strong>. The translation is on
                the next time you open the game. You can turn it off in Reading tools.
              </p>
              <div className="tlw-actions">
                <button type="button" className="btn-primary" onClick={backToGame}>
                  Back to game
                </button>
                <button type="button" className="btn-outline" onClick={startAgain}>
                  Translate again
                </button>
              </div>
            </>
          )}
        </section>

        <aside className="tlw-log" aria-label="Progress">
          <h3>Progress</h3>
          {logs.length === 0 ? (
            <p className="tlw-log-empty">Each step is listed here once you start.</p>
          ) : (
            <ul>
              {logs.map((l) => (
                <li key={l.id} className={l.tone ? `tone-${l.tone}` : undefined}>
                  {l.text}
                </li>
              ))}
            </ul>
          )}
        </aside>
      </div>
    </div>
  );
}

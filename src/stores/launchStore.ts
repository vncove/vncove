import { showToast } from '../utils/toast';
import { create } from 'zustand';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { Game, LaunchApproval, LaunchProgressPayload, LaunchResult, UpdateGame } from '../types';
import { formatError } from '../utils/paths';
import { useUiPrefsStore } from './uiPrefsStore';
import { useReadingHabitsStore } from './readingHabitsStore';
import { useLibraryStore } from './libraryStore';

export type LaunchPhase = 'idle' | 'starting' | 'approval' | 'saves' | 'confirming' | 'ready' | 'failed';

/** Backend error when the reader must approve a download before it opens. */
const NEEDS_APPROVAL = 'NEEDS_APPROVAL';
/** Backend error when the engine would ask about the save that Continue should load. */
const SAVE_NOT_TRUSTED = 'SAVE_NOT_TRUSTED';
/** Start of the backend error, with the reason, when saves couldn't be copied into the sandbox. */
const SAVES_LEFT_BEHIND = 'SAVES_LEFT_BEHIND: ';
/** Backend error when the title's folder isn't where the library has it. */
export const GAME_MISSING = 'GAME_MISSING';
/** Backend error when a title has only its saves. */
export const NO_GAME_FILES = 'NO_GAME_FILES';

export interface RunningTitle {
  gameId: string;
  pid: number | null;
  path: string;
  /** Only true after engine/window readiness — drives the “Running” label. */
  ready: boolean;
  /** Timestamp (ms) when reading session became active */
  startedAt?: number;
  /** An SDK that the reader is trying in place of `pinned`. It is pinned once the title has stayed open. */
  trial?: { runtime: string; pinned: string | null };
}

const watchTimers = new Map<string, ReturnType<typeof setInterval>>();

function clearWatch(gameId: string) {
  const t = watchTimers.get(gameId);
  if (t != null) {
    window.clearInterval(t);
    watchTimers.delete(gameId);
  }
}

function clearAllWatches() {
  watchTimers.forEach((t) => window.clearInterval(t));
  watchTimers.clear();
}

/** Keep an SDK that worked, unless the reader has pinned something else meanwhile. */
async function pinRuntime(id: string, { runtime, pinned }: { runtime: string; pinned: string | null }) {
  const now = await safeInvoke<Game>('get_game', { id });
  if ((now.pinned_runtime ?? null) !== pinned) return;
  const game: UpdateGame = { id, pinned_runtime: runtime };
  await safeInvoke('update_game', { game });
  // The title's page asks again what opening it means.
  await useLibraryStore.getState().fetchGames();
}

interface LaunchState {
  phase: LaunchPhase;
  requestedSlot: string | null;
  /** The reader chose to open the title without the saves that aren't in its sandbox. */
  withoutSaves: boolean;
  /** An SDK to try for this launch, in place of the pinned one. */
  runtime: string | null;
  game: Game | null;
  verbose: boolean;
  logs: string[];
  error: string | null;
  result: LaunchResult | null;
  /** Set while `phase` is `approval`. */
  approval: LaunchApproval | null;
  /** Set while `phase` is `saves`: why some are missing, or null if the save isn't trusted. */
  savesProblem: string | null;
  running: Record<string, RunningTitle>;
  portraitRevision: Record<string, number>;
  isRunning: (gameId: string) => boolean;
  getActiveSession: () => { gameId: string; elapsedSecs: number } | null;
  /**
   * Open a title. Pass `slot` only for Continue / Load (engine load id,
   * e.g. Ren'Py `1-1`). Omit for main menu Open.
   */
  openTitle: (game: Game, opts?: { slot?: string | null; approval?: string; withoutSaves?: boolean; runtime?: string | null }) => Promise<void>;
  /** The reader said yes to the files `approval` describes. */
  approveAndOpen: () => Promise<void>;
  /** Open the title again after a question about its saves, with a different answer. */
  reopen: (change: { slot?: null; withoutSaves?: true }) => Promise<void>;
  dismiss: () => void;
  setVerbose: (v: boolean) => void;
  appendLog: (line: string) => void;
  markExited: (gameId: string, confirmed?: boolean) => void;
  startWatch: (entry: RunningTitle) => void;
}

export const useLaunchStore = create<LaunchState>((set, get) => ({
  phase: 'idle',
  requestedSlot: null,
  withoutSaves: false,
  runtime: null,
  game: null,
  verbose: false,
  logs: [],
  error: null,
  result: null,
  approval: null,
  savesProblem: null,
  running: {},
  portraitRevision: {},

  isRunning: (gameId) => Boolean(get().running[gameId]?.ready),

  getActiveSession: () => {
    const runningEntries = Object.values(get().running).filter((r) => r.ready && r.startedAt);
    if (runningEntries.length === 0) return null;
    const first = runningEntries[0];
    const elapsedSecs = Math.max(0, Math.floor((Date.now() - (first.startedAt || Date.now())) / 1000));
    return { gameId: first.gameId, elapsedSecs };
  },

  setVerbose: (v) => set({ verbose: v }),

  appendLog: (line) =>
    set((s) => ({
      logs: [...s.logs.slice(-80), line],
    })),

  markExited: (gameId, confirmed = true) => {
    const session = get().running[gameId];
    if (!session) return;
    clearWatch(gameId);
    if (isTauri() && confirmed && session.ready) {
      void safeInvoke<boolean>('refresh_played_portraits', { gameId })
        .then((changed) => {
          if (changed) set((s) => ({
            portraitRevision: {
              ...s.portraitRevision,
              [gameId]: (s.portraitRevision[gameId] ?? 0) + 1,
            },
          }));
        })
        .catch((error) => console.warn('Could not refresh portraits after play', error));
    }
    if (isTauri()) {
      void safeInvoke('end_play_session_cmd', { gameId })
        .then(() => {
          void useReadingHabitsStore.getState().fetchStats();
          void useLibraryStore.getState().fetchGames();
        })
        .catch(() => showToast('Could not finish the session. Check Save history before playing again.'));
    }
    set((s) => {
      const next = { ...s.running };
      delete next[gameId];
      const clearOverlay = s.game?.id === gameId && s.phase !== 'idle';
      return {
        running: next,
        ...(clearOverlay
          ? {
              phase: 'idle' as const,
              game: null,
              logs: [],
              error: null,
              result: null,
              verbose: false,
            }
          : {}),
      };
    });
  },

  startWatch: (entry) => {
    if (!isTauri()) return;
    clearWatch(entry.gameId);

    let readyStreak = 0;
    let deadStreak = 0;
    let errorStreak = 0;
    let unsavedSecs = 0;
    let trial = entry.trial;
    let readySecs = 0;
    let checkpointWarning = false;
    let isChecking = false;

    const timer = window.setInterval(() => {
      unsavedSecs += 1;
      if (get().running[entry.gameId]?.ready) readySecs += 1;
      // A slow computer may take longer than a second to answer. Asking again meanwhile would pile up.
      if (isChecking) return;
      isChecking = true;
      void (async () => {
        const current = get().running[entry.gameId];
        if (!current) {
          clearWatch(entry.gameId);
          return;
        }
        try {
          // Every 30 seconds while ready, checkpoint active session delta to SQLite
          if (current.ready && unsavedSecs >= 30) {
            unsavedSecs = 0;
            void safeInvoke('heartbeat_play_session', { gameId: entry.gameId })
              .then(() => {
                void useReadingHabitsStore.getState().fetchStats();
              })
              .catch(() => {
                if (!checkpointWarning) showToast('Session checkpoint failed. Check Save history and free disk space.');
                checkpointWarning = true;
              });
          }

          const ready = await safeInvoke<boolean>('title_appears_ready', {
            pid: current.pid,
            gamePath: current.path,
          });
          const alive = await safeInvoke<boolean>('title_is_running', {
            pid: current.pid,
            gamePath: current.path,
          });

          if (get().running[entry.gameId] !== current) return;
          errorStreak = 0;
          if (ready) {
            readyStreak += 1;
            deadStreak = 0;
            if (trial && readySecs >= 30) {
              const tried = trial;
              trial = undefined;
              void pinRuntime(entry.gameId, tried).catch((error) => {
                console.warn('Could not pin the SDK', error);
                // Try again in another 30 seconds.
                trial = tried;
                readySecs = 0;
              });
            }
            if (readyStreak >= 2 && !current.ready) {
              set((s) => ({
                running: {
                  ...s.running,
                  [entry.gameId]: {
                    ...current,
                    ready: true,
                    startedAt: current.startedAt || Date.now(),
                  },
                },
              }));
            }
            return;
          }

          readyStreak = 0;

          // Still loading — leave ready false (Open/Opening… on cards).
          if (alive) { deadStreak = 0; return; }

          deadStreak += 1;
          if (deadStreak >= 2) {
            get().markExited(entry.gameId);
          }
        } catch {
          if (get().running[entry.gameId] !== current) return;
          deadStreak = 0;
          readyStreak = 0;
          errorStreak += 1;
          if (errorStreak >= 4) get().markExited(entry.gameId, false);
        }
      })().finally(() => {
        isChecking = false;
      });
    }, 1000);
    watchTimers.set(entry.gameId, timer);
  },

  approveAndOpen: async () => {
    const { phase, game, requestedSlot, withoutSaves, runtime, approval } = get();
    if (phase !== 'approval' || !game || !approval) return;
    get().dismiss();
    await get().openTitle(game, { slot: requestedSlot, withoutSaves, runtime, approval: approval.token });
  },

  reopen: async (change) => {
    const { phase, game, requestedSlot, withoutSaves, runtime } = get();
    if (phase !== 'saves' || !game) return;
    get().dismiss();
    await get().openTitle(game, { slot: requestedSlot, withoutSaves, runtime, ...change });
  },

  dismiss: () => {
    set({
      phase: 'idle',
      approval: null,
      savesProblem: null,
      game: null,
      logs: [],
      error: null,
      result: null,
      verbose: false,
    });
  },

  openTitle: async (game, opts) => {
    const loadSlot = opts?.slot?.trim() || null;
    const existing = get().running[game.id];

    // Already tracking this title → focus that session (do not auto-load a new slot).
    if (existing && get().phase === 'idle' && !loadSlot) {
      if (isTauri()) {
        try {
          const still = await safeInvoke<boolean>('title_is_running', {
            pid: existing.pid,
            gamePath: existing.path || game.path,
          });
          if (!still) {
            get().markExited(game.id);
          } else {
            // Re-verify UI readiness for label.
            let ready = existing.ready;
            try {
              ready = await safeInvoke<boolean>('title_appears_ready', {
                pid: existing.pid,
                gamePath: existing.path || game.path,
              });
            } catch {
              /* keep */
            }
            if (ready !== existing.ready) {
              set((s) => ({
                running: {
                  ...s.running,
                  [game.id]: { ...existing, ready },
                },
              }));
            }
            set({
              phase: 'ready',
              game,
              logs: [ready ? 'Title is already open.' : 'Title is still loading…'],
              error: null,
              result: {
                pid: existing.pid,
                program: '',
                confirmed: ready,
                soft_confirm: !ready,
                message: ready ? 'Already open' : 'Still loading',
              },
              verbose: false,
            });
            if (!ready) get().startWatch({ ...existing, path: existing.path || game.path });
            return;
          }
        } catch {
          /* relaunch */
        }
      }
    }

    if (get().phase !== 'idle' && get().game?.id === game.id) {
      return;
    }

    clearWatch(game.id);
    set((s) => {
      const next = { ...s.running };
      delete next[game.id];
      return {
        phase: 'starting' as const,
        requestedSlot: loadSlot,
        withoutSaves: Boolean(opts?.withoutSaves),
        runtime: opts?.runtime ?? null,
        game,
        logs: [],
        error: null,
        result: null,
        running: next,
      };
    });

    let unlisten: (() => void) | undefined;
    try {
      if (isTauri()) {
        const { listen } = await import('@tauri-apps/api/event');
        unlisten = await listen<LaunchProgressPayload>('launch-progress', (event) => {
          const msg = event.payload?.message;
          if (msg) {
            get().appendLog(msg);
            if (event.payload?.stage === 'confirm') {
              set({ phase: 'confirming' });
            }
          }
        });
      }

      get().appendLog(
        loadSlot
          ? `Opening “${game.title}” (load ${loadSlot})…`
          : `Opening “${game.title}”…`
      );
      const result = await safeInvoke<LaunchResult>('launch_game', {
        id: game.id,
        loadSlot: loadSlot || null,
        approval: opts?.approval ?? null,
        ...(opts?.withoutSaves ? { withoutSaves: true } : {}),
        ...(opts?.runtime ? { runtime: opts.runtime } : {}),
      });
      set({ result });
      if (result?.message && get().logs[get().logs.length - 1] !== result.message) get().appendLog(result.message);

      if (result?.confirmed) {
        // Backend only confirms after UI/engine readiness — safe to show Running.
        const entry: RunningTitle = {
          gameId: game.id,
          pid: result.pid ?? null,
          path: game.path || '',
          ready: !result.soft_confirm,
          startedAt: !result.soft_confirm ? Date.now() : undefined,
          trial: opts?.runtime ? { runtime: opts.runtime, pinned: game.pinned_runtime ?? null } : undefined,
        };
        set((s) => ({
          phase: 'ready' as const,
          running: {
            ...s.running,
            [game.id]: entry,
          },
        }));
        get().startWatch(entry);

        // Minimize after a firm ready (not soft-confirm loading state).
        if (!result.soft_confirm && useUiPrefsStore.getState().minimizeOnLaunch) {
          get().dismiss();
          try {
            if (isTauri()) {
              const { getCurrentWindow } = await import('@tauri-apps/api/window');
              await getCurrentWindow().minimize();
            }
          } catch (e) {
            console.error('Could not minimize the window', e);
            showToast('The title is open, but VNCove couldn’t minimize its own window.');
          }
        }
      } else {
        set({
          phase: 'failed',
          error:
            result?.message ||
            'VNCove couldn’t confirm the title opened. Look for a window, or try Open again.',
        });
      }
    } catch (e) {
      const msg = formatError(e);
      if (msg === NEEDS_APPROVAL) {
        try {
          const approval = await safeInvoke<LaunchApproval>('get_launch_approval', { gameId: game.id });
          set({ phase: 'approval', approval });
        } catch (reason) {
          set({ phase: 'failed', error: formatError(reason) });
        }
        return;
      }
      if (msg === SAVE_NOT_TRUSTED || msg.startsWith(SAVES_LEFT_BEHIND)) {
        const problem = msg === SAVE_NOT_TRUSTED ? null : msg.slice(SAVES_LEFT_BEHIND.length);
        set({ phase: 'saves', savesProblem: problem });
        return;
      }
      if (msg === GAME_MISSING || msg === NO_GAME_FILES) {
        set({ phase: 'failed', error: msg });
        return;
      }
      get().appendLog(`Error: ${msg}`);
      set({ phase: 'failed', error: msg });
    } finally {
      unlisten?.();
    }
  },
}));

if (import.meta.hot) {
  import.meta.hot.dispose(() => {
    clearAllWatches();
  });
}

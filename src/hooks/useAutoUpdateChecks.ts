import { Channel } from '@tauri-apps/api/core';
import { useEffect, useRef } from 'react';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { useLibraryStore } from '../stores/libraryStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import type { BatchUpdateCheckResult } from '../types';

/** How often we re-evaluate whether a check is due (not how often we hit the network). */
const POLL_MS = 15 * 60 * 1000;
/** After a failed run (offline, every source erroring), wait this long before trying again. */
export const FAILURE_BACKOFF_MS = 60 * 60 * 1000;

/** Shared by automatic and manual checks so the library is never checked twice at once. */
let inFlight: Promise<BatchUpdateCheckResult | null> | null = null;
let lastFailureAt = 0;

export function isLibraryUpdateCheckRunning() {
  return inFlight !== null;
}

/** True when a run produced no usable answer and should count as a failure. */
export function checkFailed(res: BatchUpdateCheckResult | null) {
  return !res || (res.checked > 0 && res.errors === res.checked);
}

/** Decide whether an automatic run is due. Exported for tests. */
export function autoCheckDue(now: number, lastSuccessIso: string | null, intervalHours: number, failureAt: number) {
  if (failureAt && now - failureAt < FAILURE_BACKOFF_MS) return false;
  const last = lastSuccessIso ? Date.parse(lastSuccessIso) : 0;
  const intervalMs = Math.max(1, intervalHours) * 60 * 60 * 1000;
  return !(last && Number.isFinite(last) && now - last < intervalMs);
}

/**
 * Run one library-wide check. Any successful run, automatic or manual, resets the automatic
 * schedule, and the library is refreshed so badges and "Checked …" times stay current.
 */
export function runLibraryUpdateCheck(onProgress?: Channel<[number, number, string]>) {
  if (inFlight) return inFlight;
  inFlight = (async () => {
    try {
      const res = await safeInvoke<BatchUpdateCheckResult>('check_all_game_updates', {
        onProgress: onProgress ?? new Channel(() => {}),
      });
      if (checkFailed(res)) {
        lastFailureAt = Date.now();
      } else {
        lastFailureAt = 0;
        useUiPrefsStore.getState().setLastAutoUpdateCheckAt(new Date().toISOString());
      }
      const library = useLibraryStore.getState();
      await Promise.all([library.fetchPendingUpdates(), library.fetchGames()]);
      return res;
    } catch (e) {
      lastFailureAt = Date.now();
      throw e;
    } finally {
      inFlight = null;
    }
  })();
  return inFlight;
}

/**
 * Background library update checks when enabled in Settings.
 * Runs on launch (if due) and periodically while VNCove is open.
 */
export function useAutoUpdateChecks() {
  const enabled = useUiPrefsStore((s) => s.autoCheckUpdates);
  const intervalHours = useUiPrefsStore((s) => s.autoCheckUpdatesIntervalHours);
  const lastAt = useUiPrefsStore((s) => s.lastAutoUpdateCheckAt);
  const lastAtRef = useRef(lastAt);
  lastAtRef.current = lastAt;

  useEffect(() => {
    if (!enabled || !isTauri()) return;

    const runIfDue = () => {
      if (inFlight || !autoCheckDue(Date.now(), lastAtRef.current, intervalHours, lastFailureAt)) return;
      runLibraryUpdateCheck().catch(() => {});
    };

    // Defer slightly so cold start library load can finish first.
    const boot = window.setTimeout(runIfDue, 8_000);
    const id = window.setInterval(runIfDue, POLL_MS);
    return () => {
      window.clearTimeout(boot);
      window.clearInterval(id);
    };
  }, [enabled, intervalHours]);
}

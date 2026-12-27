import { Game } from '../types';

/**
 * Reading pace assumed by the script length estimate. Mirrors
 * `READING_WORDS_PER_MINUTE` in `src-tauri/src/cores/renpy/length.rs`.
 */
export const SCRIPT_READING_WPM = 180;

/** Where the length used for progress and "remaining" came from. */
export type StoryLengthSource = 'manual' | 'vndb' | 'script';

export interface StoryLength {
  secs: number;
  source: StoryLengthSource;
}

export type VelocityGame = Pick<Game, 'status' | 'play_time_secs' | 'vndb_length'> &
  Partial<Pick<Game, 'length_override_minutes' | 'script_length_minutes' | 'progress_offset_minutes'>>;

export interface ReadingVelocityInfo {
  estimatedTotalSecs: number | null;
  progressPct: number;
  remainingSecs: number | null;
  formattedRemaining: string | null;
  formattedProgress: string;
  hasEstimate: boolean;
  /** Which length was used; null when the length is unknown. */
  lengthSource: StoryLengthSource | null;
  /** Story time counted towards progress: tracked play time plus the reader's adjustment. */
  storySecs: number;
  /** The reader's adjustment in seconds (0 when none). */
  adjustmentSecs: number;
}

/**
 * Maps VNDB length strings or descriptors to median story seconds.
 */
export function estimateStoryDurationSecs(vndbLength: string | null | undefined): number | null {
  if (!vndbLength) return null;
  const l = vndbLength.toLowerCase();

  if (l.includes('very short') || l.includes('< 2')) {
    return 1.5 * 3600; // 1.5 hours
  }
  if (l.includes('very long') || l.includes('> 50')) {
    return 65 * 3600; // 65 hours
  }
  if (l.includes('short') || l.includes('2 - 10') || l.includes('2-10')) {
    return 6 * 3600; // 6 hours
  }
  if (l.includes('long') || l.includes('30 - 50') || l.includes('30-50')) {
    return 40 * 3600; // 40 hours
  }
  if (l.includes('medium') || l.includes('10 - 30') || l.includes('10-30')) {
    return 20 * 3600; // 20 hours
  }

  // Attempt to parse explicit hours if formatted like "15 hours" or "15h"
  const match = l.match(/(\d+(?:\.\d+)?)\s*(?:hours|hrs|h)/);
  if (match) {
    const hours = parseFloat(match[1]);
    if (!Number.isNaN(hours) && hours > 0) {
      return Math.round(hours * 3600);
    }
  }

  return null;
}

function positiveMinutes(v: number | null | undefined): number | null {
  return typeof v === 'number' && Number.isFinite(v) && v > 0 ? v : null;
}

/**
 * The story length to measure progress against. Precedence: the reader's manual
 * override, then VNDB's typical length, then the estimate from the game's script.
 * Returns null when none of them is known.
 */
export function resolveStoryLength(
  game: Pick<VelocityGame, 'vndb_length' | 'length_override_minutes' | 'script_length_minutes'>
): StoryLength | null {
  const manual = positiveMinutes(game.length_override_minutes);
  if (manual != null) return { secs: Math.round(manual * 60), source: 'manual' };

  const vndb = estimateStoryDurationSecs(game.vndb_length);
  if (vndb != null) return { secs: vndb, source: 'vndb' };

  const script = positiveMinutes(game.script_length_minutes);
  if (script != null) return { secs: Math.round(script * 60), source: 'script' };

  return null;
}

/**
 * Story time counted towards progress: tracked play time plus the reader's adjustment for
 * reading done elsewhere (or minus, when tracked time overstates it). Never negative.
 */
export function storyTimeSecs(game: Pick<VelocityGame, 'play_time_secs' | 'progress_offset_minutes'>): number {
  const played = Math.max(0, game.play_time_secs || 0);
  const offset = Number.isFinite(game.progress_offset_minutes) ? (game.progress_offset_minutes as number) * 60 : 0;
  return Math.max(0, played + offset);
}

/**
 * The adjustment (minutes) that puts a reader at `pct` percent of a story of `lengthSecs`,
 * given the play time tracked so far. Later play time keeps adding on top.
 */
export function offsetMinutesForPercent(pct: number, lengthSecs: number, playTimeSecs: number): number {
  const target = (Math.min(100, Math.max(0, pct)) / 100) * lengthSecs;
  return (target - Math.max(0, playTimeSecs || 0)) / 60;
}

/**
 * Format raw seconds into a friendly concise reading time (e.g. "1h 45m" or "45m").
 */
export function formatDurationHours(secs: number): string {
  if (secs <= 0) return '0m';
  const hours = Math.floor(secs / 3600);
  const mins = Math.floor((secs % 3600) / 60);

  if (hours > 0 && mins > 0) {
    return `${hours}h ${mins}m`;
  }
  if (hours > 0) {
    return `${hours}h`;
  }
  return `${mins}m`;
}

/**
 * Compute reading velocity, completion percentage, and estimated time remaining.
 */
export function calculateReadingVelocity(game: VelocityGame): ReadingVelocityInfo {
  const isFinished = game.status === 'finished';
  const tracked = Math.max(0, game.play_time_secs || 0);
  const played = storyTimeSecs(game);
  const adjustmentSecs = played - tracked;
  const length = resolveStoryLength(game);
  const estimatedTotal = length?.secs ?? null;
  const lengthSource = length?.source ?? null;

  if (isFinished) {
    return {
      estimatedTotalSecs: estimatedTotal,
      progressPct: 100,
      remainingSecs: 0,
      formattedRemaining: 'Completed',
      formattedProgress: `Finished (${formatDurationHours(tracked)} read)`,
      hasEstimate: estimatedTotal != null,
      lengthSource,
      storySecs: played,
      adjustmentSecs,
    };
  }

  if (estimatedTotal == null) {
    // No length to measure against: report time read and no percentage at all,
    // rather than a made-up bar.
    return {
      estimatedTotalSecs: null,
      progressPct: 0,
      remainingSecs: null,
      formattedRemaining: null,
      formattedProgress: played > 0 ? `${formatDurationHours(played)} read` : 'Unread',
      hasEstimate: false,
      lengthSource: null,
      storySecs: played,
      adjustmentSecs,
    };
  }

  // Story time (play time plus any adjustment) against the chosen length. Automatic estimates stop at 95%, explicit adjustments at 99%, until marked
  // finished, so a long session never shows 100% prematurely.
  const rawPct = Math.round((played / estimatedTotal) * 100);
  const progressPct = Math.min(game.progress_offset_minutes == null ? 95 : 99, Math.max(played > 0 ? 1 : 0, rawPct));

  const remainingSecs = Math.max(0, estimatedTotal - played);
  const formattedRemaining = remainingSecs > 0 ? `~${formatDurationHours(remainingSecs)} remaining` : 'Near completion';

  return {
    estimatedTotalSecs: estimatedTotal,
    progressPct,
    remainingSecs,
    formattedRemaining,
    formattedProgress: `${formatDurationHours(played)} of ~${formatDurationHours(estimatedTotal)} (${progressPct}%)`,
    hasEstimate: true,
    lengthSource,
    storySecs: played,
    adjustmentSecs,
  };
}

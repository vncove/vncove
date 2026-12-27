import type { Game } from '../types';

export type ReadingStatus = Game['status'];
export type WorkStatus = Game['dev_status'];

const READING_LABELS: Record<ReadingStatus, string> = {
  unread: 'Unread',
  reading: 'Reading',
  finished: 'Finished',
  on_hold: 'On hold',
  dropped: 'Dropped',
};

const WORK_CHIP: Record<WorkStatus, string> = {
  unknown: 'Not set',
  in_development: 'In development',
  completed: 'Story complete',
  abandoned: 'No longer updated',
};

const WORK_FORM: Record<WorkStatus, string> = {
  unknown: 'Not set',
  in_development: 'In development',
  completed: 'Story complete (authors done)',
  abandoned: 'No longer updated by authors',
};

export function readingLabel(s: ReadingStatus): string {
  return READING_LABELS[s] ?? READING_LABELS.unread;
}

export function workLabel(s: WorkStatus, mode: 'chip' | 'form' = 'chip'): string {
  if (mode === 'form') return WORK_FORM[s] ?? WORK_FORM.unknown;
  return WORK_CHIP[s] ?? WORK_CHIP.unknown;
}

/** Whether a work-status chip should appear on dense shelf cards. */
export function showWorkChipOnCard(s: WorkStatus | null | undefined): boolean {
  return s === 'in_development' || s === 'abandoned';
}

export const READING_OPTIONS: { value: ReadingStatus; label: string }[] = (
  Object.keys(READING_LABELS) as ReadingStatus[]
).map((value) => ({ value, label: READING_LABELS[value] }));

export const WORK_OPTIONS: { value: WorkStatus; label: string }[] = (
  Object.keys(WORK_FORM) as WorkStatus[]
).map((value) => ({ value, label: WORK_FORM[value] }));

/**
 * When showing VNDB-sourced freestyle labels, never use bare "Finished" for work
 * (that word is reserved for your reading progress).
 */
export function normalizeWorkDisplayLabel(raw: string | null | undefined): string | null {
  if (raw == null) return null;
  const t = raw.trim();
  if (!t) return null;
  const lower = t.toLowerCase();
  if (lower === 'finished' || lower === 'complete' || lower === 'completed') {
    return 'Story complete';
  }
  if (
    lower === 'in development' ||
    lower === 'in-development' ||
    lower === 'developing' ||
    lower === 'wip'
  ) {
    return 'In development';
  }
  if (lower === 'abandoned' || lower === 'cancelled' || lower === 'canceled') {
    return 'No longer updated';
  }
  if (lower === 'dropped') {
    return 'No longer updated';
  }
  return t;
}

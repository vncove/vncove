import { describe, expect, it } from 'vitest';
import { FAILURE_BACKOFF_MS, autoCheckDue, checkFailed } from './useAutoUpdateChecks';

const HOUR = 60 * 60 * 1000;
const now = Date.parse('2026-12-15T12:00:00Z');

describe('automatic update checks', () => {
  it('runs on first launch and after the interval', () => {
    expect(autoCheckDue(now, null, 24, 0)).toBe(true);
    expect(autoCheckDue(now, new Date(now - 2 * HOUR).toISOString(), 24, 0)).toBe(false);
    expect(autoCheckDue(now, new Date(now - 25 * HOUR).toISOString(), 24, 0)).toBe(true);
  });

  it('backs off after a failure instead of retrying every poll', () => {
    expect(autoCheckDue(now, null, 6, now - 15 * 60 * 1000)).toBe(false);
    expect(autoCheckDue(now, null, 6, now - FAILURE_BACKOFF_MS - 1)).toBe(true);
  });

  it('treats a run where every source errored as a failure', () => {
    const base = { found: 0, failures: [], results: [] };
    expect(checkFailed({ ...base, checked: 3, errors: 3 })).toBe(true);
    expect(checkFailed({ ...base, checked: 3, errors: 1 })).toBe(false);
    expect(checkFailed({ ...base, checked: 0, errors: 0 })).toBe(false);
    expect(checkFailed(null)).toBe(true);
  });
});

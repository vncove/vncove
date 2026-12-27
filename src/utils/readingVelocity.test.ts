import { describe, it, expect } from 'vitest';
import {
  estimateStoryDurationSecs,
  formatDurationHours,
  calculateReadingVelocity,
  resolveStoryLength,
  offsetMinutesForPercent,
} from './readingVelocity';

describe('readingVelocity', () => {
  it('parses VNDB length bands accurately', () => {
    expect(estimateStoryDurationSecs('Very short (< 2 hours)')).toBe(5400);
    expect(estimateStoryDurationSecs('Short (2 - 10 hours)')).toBe(21600);
    expect(estimateStoryDurationSecs('Medium (10 - 30 hours)')).toBe(72000);
    expect(estimateStoryDurationSecs('Long (30 - 50 hours)')).toBe(144000);
    expect(estimateStoryDurationSecs('Very long (> 50 hours)')).toBe(234000);
  });

  it('formats durations cleanly', () => {
    expect(formatDurationHours(3600)).toBe('1h');
    expect(formatDurationHours(5400)).toBe('1h 30m');
    expect(formatDurationHours(1200)).toBe('20m');
    expect(formatDurationHours(0)).toBe('0m');
  });

  it('calculates progress and remaining time for in-progress titles', () => {
    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 36000, // 10 hours
      vndb_length: 'Medium (10 - 30 hours)', // 20 hours
    });

    expect(res.progressPct).toBe(50);
    expect(res.remainingSecs).toBe(36000);
    expect(res.formattedRemaining).toBe('~10h remaining');
    expect(res.formattedProgress).toContain('10h of ~20h (50%)');
  });

  it('marks finished titles as 100%', () => {
    const res = calculateReadingVelocity({
      status: 'finished',
      play_time_secs: 72000,
      vndb_length: 'Medium (10 - 30 hours)',
    });

    expect(res.progressPct).toBe(100);
    expect(res.remainingSecs).toBe(0);
    expect(res.formattedRemaining).toBe('Completed');
  });

  it('handles games without VNDB length gracefully', () => {
    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 7200,
      vndb_length: null,
    });

    expect(res.hasEstimate).toBe(false);
    expect(res.formattedProgress).toBe('2h read');
    expect(res.formattedRemaining).toBeNull();
    // No placeholder bar: unknown length means no percentage.
    expect(res.progressPct).toBe(0);
    expect(res.lengthSource).toBeNull();
  });

  describe('length precedence', () => {
    const all = {
      length_override_minutes: 12 * 60,
      vndb_length: 'Medium (10 - 30 hours)',
      script_length_minutes: 500,
    };

    it('prefers the manual override over VNDB and the script estimate', () => {
      expect(resolveStoryLength(all)).toEqual({ secs: 12 * 3600, source: 'manual' });
    });

    it('falls back to VNDB when there is no override', () => {
      expect(resolveStoryLength({ ...all, length_override_minutes: null })).toEqual({
        secs: 20 * 3600,
        source: 'vndb',
      });
    });

    it('falls back to the script estimate when there is no override or VNDB length', () => {
      expect(
        resolveStoryLength({ ...all, length_override_minutes: null, vndb_length: null })
      ).toEqual({ secs: 500 * 60, source: 'script' });
      // An unparseable VNDB label is not a length either.
      expect(
        resolveStoryLength({ ...all, length_override_minutes: null, vndb_length: 'Unknown' })
      ).toEqual({ secs: 500 * 60, source: 'script' });
    });

    it('is unknown when nothing is set, and ignores zero or negative values', () => {
      expect(resolveStoryLength({ vndb_length: null })).toBeNull();
      expect(
        resolveStoryLength({ vndb_length: null, length_override_minutes: 0, script_length_minutes: -5 })
      ).toBeNull();
    });
  });

  it('measures real progress against a script estimate', () => {
    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 2 * 3600,
      vndb_length: null,
      script_length_minutes: 500, // 8h 20m
    });

    expect(res.lengthSource).toBe('script');
    expect(res.progressPct).toBe(24);
    expect(res.formattedRemaining).toBe('~6h 20m remaining');
    expect(res.formattedProgress).toBe('2h of ~8h 20m (24%)');
  });

  it.each([0, 35, 98, 99])('keeps %i percent on a short story after a manual adjustment', (pct) => {
    const progress = calculateReadingVelocity({
      status: 'reading', play_time_secs: 330, vndb_length: null, script_length_minutes: 4,
      progress_offset_minutes: offsetMinutesForPercent(pct, 240, 330),
    });
    expect(progress.progressPct).toBe(pct);
  });

  it('credits reading done elsewhere on top of tracked play time', () => {
    // 1h tracked in VNCove, but the reader skipped ahead to 60% of a 20h story.
    const offset = offsetMinutesForPercent(60, 20 * 3600, 3600);
    expect(offset).toBe(11 * 60);

    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 3600,
      vndb_length: 'Medium (10 - 30 hours)',
      progress_offset_minutes: offset,
    });
    expect(res.progressPct).toBe(60);
    expect(res.adjustmentSecs).toBe(11 * 3600);
    expect(res.formattedRemaining).toBe('~8h remaining');

    // Two more hours of play move on from there.
    const later = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 3 * 3600,
      vndb_length: 'Medium (10 - 30 hours)',
      progress_offset_minutes: offset,
    });
    expect(later.progressPct).toBe(70);
  });

  it('accepts a negative adjustment without going below zero', () => {
    expect(offsetMinutesForPercent(10, 20 * 3600, 5 * 3600)).toBe(-180);
    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 3600,
      vndb_length: 'Medium (10 - 30 hours)',
      progress_offset_minutes: -600,
    });
    expect(res.storySecs).toBe(0);
    expect(res.progressPct).toBe(0);
  });

  it('lets a manual override replace the VNDB length in progress', () => {
    const res = calculateReadingVelocity({
      status: 'reading',
      play_time_secs: 6 * 3600,
      vndb_length: 'Medium (10 - 30 hours)',
      length_override_minutes: 12 * 60,
    });

    expect(res.lengthSource).toBe('manual');
    expect(res.progressPct).toBe(50);
    expect(res.formattedRemaining).toBe('~6h remaining');
  });
});

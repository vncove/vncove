import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import {
  useReadingHabitsStore,
  computeWeekDays,
  getLocalDateKey,
  calculateStreak,
} from './readingHabitsStore';

describe('readingHabitsStore', () => {
  beforeEach(() => {
    useReadingHabitsStore.setState({
      dailyGoalMinutes: 30,
      stats: [],
      todaySecs: 0,
      streakDays: 0,
      recentSessions: [],
      loading: false,
    });
  });

  it('initializes with default 30 minute daily goal', () => {
    const state = useReadingHabitsStore.getState();
    expect(state.dailyGoalMinutes).toBe(30);
    expect(state.streakDays).toBe(0);
  });

  it('updates daily goal within valid bounds', () => {
    const { setDailyGoalMinutes } = useReadingHabitsStore.getState();
    setDailyGoalMinutes(45);
    expect(useReadingHabitsStore.getState().dailyGoalMinutes).toBe(45);

    // Below min (5) clamps to 5
    setDailyGoalMinutes(2);
    expect(useReadingHabitsStore.getState().dailyGoalMinutes).toBe(5);

    // Above max (240) clamps to 240
    setDailyGoalMinutes(300);
    expect(useReadingHabitsStore.getState().dailyGoalMinutes).toBe(240);
  });

  it('computes 7-day week strip accurately', () => {
    const today = new Date();
    const todayKey = getLocalDateKey(today);
    const stats = [{ date: todayKey, total_secs: 1800, session_count: 1 }];
    const week = computeWeekDays(stats, 1800);

    expect(week).toHaveLength(7);
    const todayEntry = week.find((w) => w.isToday);
    expect(todayEntry).toBeDefined();
    expect(todayEntry?.isMet).toBe(true);
    expect(todayEntry?.mins).toBe(30);
  });

  it('calculates streaks with local date evaluation', () => {
    const now = new Date();
    const yesterday = new Date(now);
    yesterday.setDate(yesterday.getDate() - 1);

    const stats = [
      { date: getLocalDateKey(now), total_secs: 1800, session_count: 1 },
      { date: getLocalDateKey(yesterday), total_secs: 1800, session_count: 1 },
    ];

    const streak = calculateStreak(stats, 1800);
    expect(streak).toBe(2);
  });

  it('does not count a day twice late in the evening or just after midnight', () => {
    // Near midnight the UTC date differs from the local one in most time zones.
    for (const [h, m] of [[23, 30], [0, 30]]) {
      vi.useFakeTimers();
      vi.setSystemTime(new Date(2026, 10, 16, h, m));
      try {
        const now = new Date();
        const yesterday = new Date(now);
        yesterday.setDate(yesterday.getDate() - 1);
        const stats = [
          { date: getLocalDateKey(now), total_secs: 1800, session_count: 1 },
          { date: getLocalDateKey(yesterday), total_secs: 1800, session_count: 1 },
        ];
        expect(calculateStreak(stats, 1800)).toBe(2);
        expect(computeWeekDays(stats, 1800).filter((d) => d.isToday)).toHaveLength(1);
      } finally {
        vi.useRealTimers();
      }
    }
  });

  describe('streaks in a time zone behind UTC', () => {
    // 19:00 in Chicago on Nov 13 is already 01:00 UTC on Nov 14, so UTC and
    // local calendar days disagree. Streaks must follow the local day.
    // Node re-reads process.env.TZ when it changes, so stubbing it works mid-run.
    beforeEach(() => {
      vi.stubEnv('TZ', 'America/Chicago');
      vi.useFakeTimers();
      vi.setSystemTime(new Date('2026-11-14T01:00:00Z')); // 2026-11-13 19:00 CST
    });

    afterEach(() => {
      vi.useRealTimers();
      vi.unstubAllEnvs();
    });

    it('uses the local calendar day in the evening', () => {
      expect(new Date().getHours()).toBe(19);
      expect(getLocalDateKey()).toBe('2026-11-13');
    });

    it('counts today and yesterday by their local dates', () => {
      const stats = [
        { date: '2026-11-13', total_secs: 1800, session_count: 1 },
        { date: '2026-11-12', total_secs: 1800, session_count: 1 },
      ];
      expect(calculateStreak(stats, 1800)).toBe(2);
    });

    it('does not count a stat keyed by the UTC date as today', () => {
      // A UTC "today" key (Nov 14) must not stand in for the local day.
      const stats = [{ date: '2026-11-14', total_secs: 1800, session_count: 1 }];
      expect(calculateStreak(stats, 1800)).toBe(0);
    });

    it('marks the local day as today in the week strip', () => {
      const week = computeWeekDays(
        [{ date: '2026-11-13', total_secs: 1800, session_count: 1 }],
        1800,
      );
      const today = week.filter((w) => w.isToday);
      expect(today).toHaveLength(1);
      expect(today[0].date).toBe('2026-11-13');
      expect(today[0].isMet).toBe(true);
    });
  });

  it('handles empty stats gracefully without crashing', async () => {
    await useReadingHabitsStore.getState().fetchStats();
    expect(useReadingHabitsStore.getState().loading).toBe(false);
  });
});

import { getCloudSync } from '../utils/cloudSync';
import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import type { DailyReadingStat, ReadingSession, CloudReconcileResult } from '../types';

export interface WeekDayStat {
  date: string;
  dayLabel: string; // 'M', 'T', 'W', 'T', 'F', 'S', 'S'
  dayShort: string; // 'Mon', 'Tue', ...
  dayNum: number;   // 1..31
  secs: number;
  mins: number;
  isToday: boolean;
  isMet: boolean;
  pct: number;
}

export function getLocalDateKey(d: Date = new Date()): string {
  const year = d.getFullYear();
  const month = String(d.getMonth() + 1).padStart(2, '0');
  const day = String(d.getDate()).padStart(2, '0');
  return `${year}-${month}-${day}`;
}

export function computeWeekDays(stats: DailyReadingStat[], targetSecs: number): WeekDayStat[] {
  const map = new Map<string, number>();
  for (const s of stats || []) {
    map.set(s.date, (map.get(s.date) || 0) + s.total_secs);
  }

  const now = new Date();
  const todayLocal = getLocalDateKey(now);

  // Find Monday of the current week (ISO week: Monday = 1, Sunday = 7)
  const currentDay = now.getDay(); // 0 is Sun, 1 is Mon...
  const distanceToMonday = (currentDay + 6) % 7;

  const monday = new Date(now);
  monday.setDate(now.getDate() - distanceToMonday);

  const dayLabels = ['M', 'T', 'W', 'T', 'F', 'S', 'S'];
  const dayShorts = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];
  const weekDays: WeekDayStat[] = [];

  for (let i = 0; i < 7; i++) {
    const d = new Date(monday);
    d.setDate(monday.getDate() + i);
    const dateKey = getLocalDateKey(d);
    // Stats are keyed by local day (the backend groups with 'localtime'). Falling back to the
    // UTC date counted the next day's reading twice in the evening west of UTC.
    const secs = map.get(dateKey) || 0;
    const mins = Math.round(secs / 60);
    const isToday = dateKey === todayLocal;
    const isMet = targetSecs > 0 && secs >= targetSecs;
    const pct = targetSecs > 0 ? Math.min(100, Math.round((secs / targetSecs) * 100)) : 0;

    weekDays.push({
      date: dateKey,
      dayLabel: dayLabels[i],
      dayShort: dayShorts[i],
      dayNum: d.getDate(),
      secs,
      mins,
      isToday,
      isMet,
      pct,
    });
  }

  return weekDays;
}

export function calculateStreak(stats: DailyReadingStat[], targetSecs: number): number {
  if (!stats || stats.length === 0) return 0;

  // Map of date -> total_secs
  const map = new Map<string, number>();
  for (const s of stats) {
    map.set(s.date, (map.get(s.date) || 0) + s.total_secs);
  }

  let streak = 0;
  const now = new Date();

  const todayLocal = getLocalDateKey(now);
  const todayRead = map.get(todayLocal) || 0;

  const minThreshold = Math.min(600, targetSecs);
  if (todayRead >= minThreshold) streak++;
  const checkDate = new Date(now);
  checkDate.setDate(checkDate.getDate() - 1);

  // Iterate backwards day by day
  for (let i = 0; i < 365; i++) {
    const keyLocal = getLocalDateKey(checkDate);
    const daySecs = map.get(keyLocal) || 0;
    // Count as streak if met daily target or at least 10 minutes (600s)
    if (daySecs >= minThreshold) {
      streak++;
      checkDate.setDate(checkDate.getDate() - 1);
    } else {
      break;
    }
  }

  return streak;
}

interface ReadingHabitsState {
  dailyGoalMinutes: number;
  stats: DailyReadingStat[];
  todaySecs: number;
  streakDays: number;
  weekDays: WeekDayStat[];
  recentSessions: ReadingSession[];
  loading: boolean;
  setDailyGoalMinutes: (mins: number) => void;
  fetchStats: () => Promise<void>;
  syncCloudReadingTime: (gameId?: string) => Promise<CloudReconcileResult | null>;
}

export const useReadingHabitsStore = create<ReadingHabitsState>()(
  persist(
    (set, get) => ({
      dailyGoalMinutes: 30,
      stats: [],
      todaySecs: 0,
      streakDays: 0,
      weekDays: computeWeekDays([], 30 * 60),
      recentSessions: [],
      loading: false,

      setDailyGoalMinutes: (mins) => {
        const dailyGoalMinutes = Math.max(5, Math.min(240, mins));
        const { stats } = get();
        const targetSecs = dailyGoalMinutes * 60;
        set({
          dailyGoalMinutes,
          streakDays: calculateStreak(stats, targetSecs),
          weekDays: computeWeekDays(stats, targetSecs),
        });
      },

      fetchStats: async () => {
        set({ loading: true });
        try {
          if (!isTauri()) {
            const { stats, dailyGoalMinutes } = get();
            const targetSecs = dailyGoalMinutes * 60;
            set({
              loading: false,
              weekDays: computeWeekDays(stats, targetSecs),
            });
            return;
          }

          const [stats, sessions] = await Promise.all([
            safeInvoke<DailyReadingStat[]>('get_daily_reading_stats', { days: 365 }),
            safeInvoke<ReadingSession[]>('list_reading_sessions', { limit: 100 }),
          ]);

          const safeStats = stats || [];
          const now = new Date();
          const todayLocal = getLocalDateKey(now);
          const todayItem = safeStats.find((s) => s.date === todayLocal);
          const todaySecs = todayItem ? todayItem.total_secs : 0;
          const targetSecs = get().dailyGoalMinutes * 60;
          const streakDays = calculateStreak(safeStats, targetSecs);
          const weekDays = computeWeekDays(safeStats, targetSecs);

          set({
            stats: safeStats,
            todaySecs,
            streakDays,
            weekDays,
            recentSessions: sessions || [],
            loading: false,
          });
        } catch (e) {
          console.error('Failed to fetch reading habits stats', e);
          set({ loading: false });
        }
      },

      syncCloudReadingTime: async (gameId?: string) => {
        try {
          const { enabled, customPath } = getCloudSync();
          if (!enabled) return null;
          const res = await safeInvoke<CloudReconcileResult>('reconcile_cloud_reading_time', { gameId, customPath });
          if (res) {
            await get().fetchStats();
            return res;
          }
          return null;
        } catch (e) {
          console.error('Failed to reconcile cloud reading time', e);
          return null;
        }
      },
    }),
    {
      name: 'vncove-reading-habits',
      partialize: (state) => ({ dailyGoalMinutes: state.dailyGoalMinutes }),
    }
  )
);
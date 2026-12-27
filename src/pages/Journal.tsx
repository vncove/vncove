import { useEffect, useState, useMemo, useRef } from 'react';
import { Link } from 'react-router-dom';
import { useReadingHabitsStore, getLocalDateKey } from '../stores/readingHabitsStore';
import { useLibraryStore } from '../stores/libraryStore';
import { useLaunchStore } from '../stores/launchStore';
import { safeInvoke } from '../hooks/useTauri';
import { ReadingSession } from '../types';
import {
  IconFlame,
  IconCheck,
  IconClock,
  IconTrash,
  IconBook,
  IconEdit,
  IconPlus,
  IconSearch,
  IconX,
  IconCloud,
} from '../components/Icons';
import { CoverImage } from '../components/CoverImage';
import { getTitlePalette } from '../utils/palette';
import { formatError } from '../utils/paths';
import { useCoverUrl } from '../utils/cover';
import { useCloudSync } from '../utils/cloudSync';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import './Journal.css';

const GOAL_PRESETS = [15, 20, 30, 45, 60];
const MANUAL_PRESETS = [15, 30, 45, 60, 90, 120];

function formatTimeOnly(iso: string): string {
  try {
    return new Date(iso).toLocaleTimeString(undefined, {
      hour: 'numeric',
      minute: '2-digit',
    });
  } catch {
    return '';
  }
}

function formatSessionDateHeader(iso: string): string {
  try {
    const d = new Date(iso);
    const now = new Date();
    const dMid = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
    const nowMid = new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();
    const diffDays = Math.round((nowMid - dMid) / (24 * 3600 * 1000));

    if (diffDays === 0) return 'Today';
    if (diffDays === 1) return 'Yesterday';
    if (diffDays > 1 && diffDays < 7) {
      return d.toLocaleDateString(undefined, { weekday: 'long', month: 'short', day: 'numeric' });
    }
    return d.toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
  } catch {
    return 'Recent';
  }
}

function validMinutes(value: string) {
  const mins = Number(value);
  return Number.isInteger(mins) && mins >= 1 && mins <= 1440;
}

function formatTotalMinsLabel(totalSecs: number): string {
  if (totalSecs > 0 && totalSecs < 60) return `${totalSecs}s`;
  const mins = Math.round(totalSecs / 60);
  if (mins < 60) return `${mins}m`;
  const h = Math.floor(mins / 60);
  const remM = mins % 60;
  return remM > 0 ? `${h}h ${remM}m` : `${h}h`;
}

/** Any goal the presets don't cover. Enter or leaving the field saves it. */
function CustomGoalInput() {
  const goal = useReadingHabitsStore((s) => s.dailyGoalMinutes);
  const setGoal = useReadingHabitsStore((s) => s.setDailyGoalMinutes);
  const saved = GOAL_PRESETS.includes(goal) ? '' : String(goal);
  const [draft, setDraft] = useState(saved);
  useEffect(() => setDraft(saved), [saved]);

  const save = () => {
    const mins = Math.round(Number(draft));
    if (mins > 0) setGoal(mins);
    // The store keeps goals within 5 to 240 minutes, so show what it kept.
    const kept = useReadingHabitsStore.getState().dailyGoalMinutes;
    setDraft(GOAL_PRESETS.includes(kept) ? '' : String(kept));
  };

  return (
    <input
      type="number"
      min={5}
      max={240}
      value={draft}
      aria-label="Custom daily goal in minutes, from 5 to 240"
      onChange={(e) => setDraft(e.target.value)}
      onKeyDown={(e) => { if (e.key === 'Enter') save(); }}
      onBlur={save}
    />
  );
}

export function Journal() {
  const {
    dailyGoalMinutes,
    todaySecs,
    streakDays,
    weekDays,
    recentSessions,
    stats,
    setDailyGoalMinutes,
    fetchStats,
  } = useReadingHabitsStore();

  const games = useLibraryStore((s) => s.games);
  const fetchGames = useLibraryStore((s) => s.fetchGames);
  const getActiveSession = useLaunchStore((s) => s.getActiveSession);

  // Tab: 'log' (Reading Log) or 'habits' (Habits & Trends)
  const coverFor = useCoverUrl();
  const [activeTab, setActiveTab] = useState<'log' | 'habits'>('log');

  // Filters for Reading Log
  const [searchQuery, setSearchQuery] = useState('');
  const [selectedGameId, setSelectedGameId] = useState('all');
  const [notesOnly, setNotesOnly] = useState(false);

  // Active running session
  const [activeSession, setActiveSession] = useState<{ gameId: string; elapsedSecs: number } | null>(null);

  // Manual logging modal / form state
  const [isLoggingManual, setIsLoggingManual] = useState(false);
  const [manualGameId, setManualGameId] = useState('');
  const [manualMins, setManualMins] = useState('30');
  const [manualNotes, setManualNotes] = useState('');

  // Inline editing state
  const [editingSessionId, setEditingSessionId] = useState<string | null>(null);
  // The entry whose Edit button gets focus back once its editor closes.
  const refocusSession = useRef<string | null>(null);
  const [editingMins, setEditingMins] = useState('');
  const [editingNotes, setEditingNotes] = useState('');

  // Heatmap lookback range (90 days, 180 days, 365 days)
  const [heatmapRange, setHeatmapRange] = useState<90 | 180 | 365>(90);

  const sync = useCloudSync();
  const [isSyncingCloud, setIsSyncingCloud] = useState(false);
  const syncCloudReadingTime = useReadingHabitsStore((s) => s.syncCloudReadingTime);

  const handleSyncCloud = async () => {
    setIsSyncingCloud(true);
    try {
      const res = await syncCloudReadingTime();
      await fetchGames();
      if (res && res.sessions_created > 0) {
        showToast(res.message, 'success');
      } else if (res) {
        showToast(res.message, 'info');
      }
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setIsSyncingCloud(false);
    }
  };

  useEffect(() => {
    void fetchStats();
  }, [fetchStats]);

  // Track live reading session
  useEffect(() => {
    const update = () => setActiveSession(getActiveSession());
    update();
    const t = window.setInterval(update, 1000);
    return () => window.clearInterval(t);
  }, [getActiveSession]);

  const gamesMap = useMemo(() => new Map(games.map((g) => [g.id, g])), [games]);
  const activeGame = activeSession ? gamesMap.get(activeSession.gameId) : null;

  // Initialize manual game ID if available
  useEffect(() => {
    if (!manualGameId && games.length > 0) {
      setManualGameId(games[0].id);
    }
  }, [games, manualGameId]);

  // Calculate totals
  const totalLibrarySecs = useMemo(() => {
    return games.reduce((acc, g) => acc + (g.play_time_secs || 0), 0);
  }, [games]);

  // The database already includes the current session up to its latest heartbeat.
  const effectiveTodaySecs = todaySecs;
  const targetSecs = Math.max(1, dailyGoalMinutes * 60);
  const todayPct = Math.min(100, Math.round((effectiveTodaySecs / targetSecs) * 100));
  const isGoalMet = effectiveTodaySecs >= targetSecs;
  const streakThreshold = Math.min(10, dailyGoalMinutes);
  const streakHint = todaySecs >= streakThreshold * 60
    ? 'Today counts toward your streak'
    : `Read ${streakThreshold} minutes in a day to ${streakDays ? 'keep' : 'start'} your streak`;

  // SVG Ring Geometry
  const radius = 38;
  const stroke = 6.5;
  const normalizedRadius = radius - stroke * 0.5;
  const circumference = normalizedRadius * 2 * Math.PI;
  const strokeDashoffset = circumference - (todayPct / 100) * circumference;

  // Mini ring for ribbon (20px radius)
  const miniRadius = 20;
  const miniStroke = 4;
  const miniNormRadius = miniRadius - miniStroke * 0.5;
  const miniCircumference = miniNormRadius * 2 * Math.PI;
  const miniOffset = miniCircumference - (todayPct / 100) * miniCircumference;

  // Filtered sessions for Reading Log
  const filteredSessions = useMemo(() => {
    return recentSessions.filter((s) => {
      if (selectedGameId !== 'all' && s.game_id !== selectedGameId) {
        return false;
      }
      if (notesOnly && (!s.notes || s.notes.trim().length === 0)) {
        return false;
      }
      if (searchQuery.trim()) {
        const q = searchQuery.toLowerCase().trim();
        const game = gamesMap.get(s.game_id);
        const titleMatch = game?.title?.toLowerCase().includes(q);
        const notesMatch = s.notes?.toLowerCase().includes(q);
        if (!titleMatch && !notesMatch) return false;
      }
      return true;
    });
  }, [recentSessions, selectedGameId, notesOnly, searchQuery, gamesMap]);

  // Group filtered sessions chronologically by day
  const groupedSessions = useMemo(() => {
    const groups: { header: string; dateKey: string; sessions: ReadingSession[]; totalSecs: number }[] = [];
    const map = new Map<string, { header: string; dateKey: string; sessions: ReadingSession[]; totalSecs: number }>();

    for (const s of filteredSessions) {
      const d = new Date(s.started_at);
      const dateKey = !isNaN(d.getTime()) ? getLocalDateKey(d) : 'unknown';
      const header = !isNaN(d.getTime()) ? formatSessionDateHeader(s.started_at) : 'Earlier';

      let group = map.get(dateKey);
      if (!group) {
        group = { header, dateKey, sessions: [], totalSecs: 0 };
        map.set(dateKey, group);
        groups.push(group);
      }
      group.sessions.push(s);
      group.totalSecs += s.duration_secs || 0;
    }

    return groups;
  }, [filteredSessions]);

  const filteredTotalSecs = useMemo(() => {
    return filteredSessions.reduce((acc, s) => acc + (s.duration_secs || 0), 0);
  }, [filteredSessions]);

  // Heatmap generation (Adaptive lookback: 90 days, 180 days, 365 days)
  const { heatmapWeeks, heatmapInsights } = useMemo(() => {
    const statMap = new Map<string, number>();
    for (const s of stats || []) {
      statMap.set(s.date, (statMap.get(s.date) || 0) + s.total_secs);
    }

    const now = new Date();
    now.setHours(0, 0, 0, 0);
    const firstDay = new Date(now);
    firstDay.setDate(now.getDate() - heatmapRange + 1);
    const leadingDays = (firstDay.getDay() + 6) % 7;
    const startMonday = new Date(firstDay);
    startMonday.setDate(firstDay.getDate() - leadingDays);
    const weeksCount = Math.ceil((leadingDays + heatmapRange) / 7);

    interface HeatmapCell {
      date: string;
      mins: number;
      secs: number;
      level: number;
      label: string;
      isToday: boolean;
      outsideRange: boolean;
      dayOfWeek: number;
    }

    interface HeatmapWeek {
      weekIndex: number;
      monthLabel?: string;
      days: HeatmapCell[];
    }

    const weeks: HeatmapWeek[] = [];
    let lastMonth = -1;

    let activeDaysCount = 0;
    let totalEligibleDays = 0;
    let periodTotalSecs = 0;
    let bestDaySecs = 0;
    let bestDayDate = '';

    for (let w = 0; w < weeksCount; w++) {
      const weekMonday = new Date(startMonday);
      weekMonday.setDate(startMonday.getDate() + w * 7);

      const days: HeatmapCell[] = [];
      let weekMonthLabel: string | undefined = undefined;

      for (let d = 0; d < 7; d++) {
        const cellDate = new Date(weekMonday);
        cellDate.setDate(weekMonday.getDate() + d);

        const y = cellDate.getFullYear();
        const m = String(cellDate.getMonth() + 1).padStart(2, '0');
        const day = String(cellDate.getDate()).padStart(2, '0');
        const key = `${y}-${m}-${day}`;

        const isToday = cellDate.getTime() === now.getTime();
        const outsideRange = cellDate < firstDay || cellDate > now;

        const secs = !outsideRange ? (statMap.get(key) || 0) : 0;
        const mins = Math.round(secs / 60);

        let level = 0;
        if (!outsideRange) {
          if (mins >= 60) level = 4;
          else if (mins >= 30) level = 3;
          else if (mins >= 15) level = 2;
          else if (secs > 0) level = 1;
        }

        const dateFormatted = cellDate.toLocaleDateString(undefined, {
          month: 'short',
          day: 'numeric',
          year: 'numeric',
        });

        const label = outsideRange
          ? `${dateFormatted} (outside the dates shown)`
          : secs > 0
          ? `${dateFormatted}: ${formatTotalMinsLabel(secs)} read${secs >= dailyGoalMinutes * 60 ? ' (goal met)' : ''}`
          : `${dateFormatted}: no reading recorded`;

        if (!outsideRange) {
          totalEligibleDays++;
          if (secs > 0) {
            activeDaysCount++;
            periodTotalSecs += secs;
            if (secs > bestDaySecs) {
              bestDaySecs = secs;
              bestDayDate = cellDate.toLocaleDateString(undefined, {
                month: 'short',
                day: 'numeric',
              });
            }
          }
        }

        // Detect month label on the first day of month or first column
        if (cellDate.getMonth() !== lastMonth) {
          lastMonth = cellDate.getMonth();
          if (!weekMonthLabel) {
            weekMonthLabel = cellDate.toLocaleDateString(undefined, { month: 'short' });
          }
        }

        days.push({
          date: key,
          mins,
          secs,
          level,
          label,
          isToday,
          outsideRange,
          dayOfWeek: d,
        });
      }

      weeks.push({
        weekIndex: w,
        monthLabel: weekMonthLabel,
        days,
      });
    }

    const activeDaysPct = totalEligibleDays > 0
      ? Math.round((activeDaysCount / totalEligibleDays) * 100)
      : 0;

    const activeDayAvgSecs = activeDaysCount > 0 ? Math.round(periodTotalSecs / activeDaysCount) : 0;

    return {
      heatmapWeeks: weeks,
      heatmapInsights: {
        activeDaysCount,
        totalEligibleDays,
        activeDaysPct,
        periodTotalSecs,
        activeDayAvgSecs,
        bestDaySecs,
        bestDayDate,
      },
    };
  }, [stats, heatmapRange, dailyGoalMinutes]);

  // Novels sorted by playtime
  const topNovels = useMemo(() => {
    return [...games]
      .filter((g) => (g.play_time_secs || 0) > 0)
      .sort((a, b) => (b.play_time_secs || 0) - (a.play_time_secs || 0))
      .slice(0, 10);
  }, [games]);

  const handleCreateManualSession = async () => {
    if (!manualGameId || !validMinutes(manualMins)) return;
    try {
      const now = new Date();
      const durSecs = Number(manualMins) * 60;
      const started = new Date(now.getTime() - durSecs * 1000);
      const session: ReadingSession = {
        id: crypto.randomUUID ? crypto.randomUUID() : `sess_${Date.now()}`,
        game_id: manualGameId,
        started_at: started.toISOString(),
        ended_at: now.toISOString(),
        duration_secs: durSecs,
        notes: manualNotes.trim() || null,
      };

      await safeInvoke('log_reading_session', { session });
      setIsLoggingManual(false);
      setManualNotes('');
      await fetchStats();
      await fetchGames();
      showToast(`Added ${manualMins} minutes of reading`, 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleSaveSessionEdit = async (session: ReadingSession) => {
    if (!validMinutes(editingMins)) return;
    try {
      await safeInvoke('update_reading_session_cmd', {
        id: session.id,
        // Editing just the note must preserve an automatically timed session's seconds.
        durationSecs: Number(editingMins) === Math.max(1, Math.round(session.duration_secs / 60))
          ? session.duration_secs : Number(editingMins) * 60,
        notes: editingNotes.trim() || null,
      });
      refocusSession.current = session.id;
      setEditingSessionId(null);
      await fetchStats();
      await fetchGames();
      showToast('Session updated', 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleDeleteSession = async (sessionId: string) => {
    const ok = await confirmAction(
      'Delete this reading session? Its time is taken off your total playtime.',
      { title: 'Delete reading session', kind: 'warning', okLabel: 'Delete', cancelLabel: 'Cancel' }
    );
    if (!ok) return;
    try {
      await safeInvoke('delete_reading_session', { id: sessionId });
      await fetchStats();
      await fetchGames();
      showToast('Session deleted', 'info');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const periodFigures = [
    ['Days read', String(heatmapInsights.activeDaysCount), `of ${heatmapInsights.totalEligibleDays} days`],
    ['Time read', formatTotalMinsLabel(heatmapInsights.periodTotalSecs), `in the last ${heatmapRange} days`],
    ['Average', formatTotalMinsLabel(heatmapInsights.activeDayAvgSecs), 'on days you read'],
    ['Longest day', heatmapInsights.bestDaySecs > 0 ? formatTotalMinsLabel(heatmapInsights.bestDaySecs) : '—',
      heatmapInsights.bestDayDate || 'Nothing recorded yet'],
  ].map(([label, value, detail]) => (
    <div key={label} className="heatmap-metric-card">
      <span className="heatmap-metric-title">{label}</span>
      <span className="heatmap-metric-val">{value}</span>
      <span className="heatmap-metric-sub">{detail}</span>
    </div>
  ));

  return (
    <div className="journal-page">
      <div className="journal-container">
        {/* Page Header */}
        <header className="journal-header">
          <div className="journal-header-left">
            <h1 className="journal-title">Journal</h1>
            <p className="journal-subtitle">
              Your reading sessions, notes and habits.
            </p>
          </div>
          <div className="journal-header-actions">
            {sync.enabled && <button
              type="button"
              className="btn-outline"
              onClick={() => void handleSyncCloud()}
              disabled={isSyncingCloud}
              title={`Import reading time from ${sync.customPath ?? 'Spark in iCloud Drive'}`}
            >
              <IconCloud size={15} />
              <span>{isSyncingCloud ? 'Importing…' : 'Import reading time'}</span>
            </button>}
            <button
              type="button"
              className="btn-primary btn-log-session-top"
              aria-expanded={activeTab === 'log' && isLoggingManual}
              onClick={() => {
                setActiveTab('log');
                setIsLoggingManual(activeTab !== 'log' || !isLoggingManual);
              }}
            >
              <IconPlus size={15} />
              <span>Add reading time</span>
            </button>
          </div>
        </header>

        {/* Compact Habit Ribbon (Always Visible) */}
        <div className="journal-ribbon-grid">
          {/* Item 1: Today's Goal Ring */}
          <div className="journal-ribbon-item">
            <div className="ribbon-ring-box">
              <svg
                aria-hidden="true"
                width={miniRadius * 2}
                height={miniRadius * 2}
                viewBox={`0 0 ${miniRadius * 2} ${miniRadius * 2}`}
                className="ribbon-ring-svg"
              >
                <circle
                  className="today-ring-bg"
                  strokeWidth={miniStroke}
                  r={miniNormRadius}
                  cx={miniRadius}
                  cy={miniRadius}
                />
                <circle
                  className={`today-ring-progress ${isGoalMet ? 'is-complete' : ''}`}
                  strokeWidth={miniStroke}
                  strokeDasharray={miniCircumference}
                  strokeDashoffset={miniOffset}
                  strokeLinecap="round"
                  r={miniNormRadius}
                  cx={miniRadius}
                  cy={miniRadius}
                  transform={`rotate(-90 ${miniRadius} ${miniRadius})`}
                  style={{ opacity: todayPct > 0 ? 1 : 0 }}
                />
              </svg>
              <div className="ribbon-ring-center">
                {isGoalMet ? (
                  <IconCheck size={14} className="today-ring-check" />
                ) : (
                  <span className="ribbon-ring-pct">{todayPct}%</span>
                )}
              </div>
            </div>
            <div className="ribbon-info">
              <span className="ribbon-label">Today’s reading</span>
              <span className="ribbon-value">
                {formatTotalMinsLabel(effectiveTodaySecs)} <small>/ {dailyGoalMinutes}m</small>
              </span>
              <span className={`ribbon-status ${isGoalMet ? 'is-achieved' : ''}`}>
                {isGoalMet ? (
                  <>
                    <IconCheck size={12} /> Daily Goal Achieved!
                  </>
                ) : (
                  `${Math.max(1, Math.ceil((dailyGoalMinutes * 60 - effectiveTodaySecs) / 60))}m remaining`
                )}
              </span>
            </div>
          </div>

          {/* Item 2: Streak */}
          <div className="journal-ribbon-item">
            <div className="ribbon-icon-circle streak-circle">
              <IconFlame size={20} className="journal-flame-icon" />
            </div>
            <div className="ribbon-info">
              <span className="ribbon-label">Reading streak</span>
              <span className="ribbon-value">
                <span>{streakDays}</span> <small>{streakDays === 1 ? 'day' : 'days'}</small>
              </span>
              <span className="ribbon-sub">
                {streakHint}
              </span>
            </div>
          </div>

          {/* Item 3: Library Reading Hours */}
          <div className="journal-ribbon-item">
            <div className="ribbon-icon-circle">
              <IconClock size={20} style={{ color: 'var(--accent)' }} />
            </div>
            <div className="ribbon-info">
              <span className="ribbon-label">Total playtime</span>
              <span className="ribbon-value">{formatTotalMinsLabel(totalLibrarySecs)}</span>
              <span className="ribbon-sub">Across {games.length} {games.length === 1 ? 'visual novel' : 'visual novels'}</span>
            </div>
          </div>

          {/* Item 4: Total Sessions Recorded */}
          <div className="journal-ribbon-item">
            <div className="ribbon-icon-circle">
              <IconBook size={20} style={{ color: 'var(--ink)' }} />
            </div>
            <div className="ribbon-info">
              <span className="ribbon-label">Sessions recorded</span>
              <span className="ribbon-value">{recentSessions.length}</span>
              <span className="ribbon-sub">In your journal</span>
            </div>
          </div>
        </div>

        {/* Tab Navigation */}
        <div className="journal-tabs-bar" role="tablist">
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'log'}
            className={`journal-tab-btn ${activeTab === 'log' ? 'is-active' : ''}`}
            onClick={() => setActiveTab('log')}
          >
            <IconBook size={16} />
            <span>Reading Log</span>
            <span className="journal-tab-badge">{recentSessions.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={activeTab === 'habits'}
            className={`journal-tab-btn ${activeTab === 'habits' ? 'is-active' : ''}`}
            onClick={() => setActiveTab('habits')}
          >
            <IconClock size={16} />
            <span>Habits & Trends</span>
          </button>
        </div>

        {/* =========================================================================
            TAB 1: READING LOG VIEW
           ========================================================================= */}
        {activeTab === 'log' && (
          <div className="journal-log-tab-content">
            {/* Live active session banner */}
            {activeSession && activeGame && (
              <div className="journal-live-card">
                <div className="live-card-thumb">
                  {coverFor(activeGame.cover_image) ? (
                    <CoverImage src={coverFor(activeGame.cover_image)!} alt="" className="novel-time-img" />
                  ) : (
                    <div className={`novel-time-placeholder ${getTitlePalette(activeGame.title)}`}>
                      <span>{(activeGame.title[0] || '?').toUpperCase()}</span>
                    </div>
                  )}
                </div>
                <div className="live-card-body">
                  <div className="live-card-status">
                    <span className="live-pulse-dot" />
                    <span>Reading now</span>
                  </div>
                  <Link to={`/game/${activeGame.id}`} className="live-card-title">
                    {activeGame.title}
                  </Link>
                  <span className="live-card-hint">Updates every 30 seconds</span>
                </div>
                <div className="live-card-timer">
                  <span className="live-timer-clock">
                    <IconClock size={12} /> {Math.floor(activeSession.elapsedSecs / 60)}m {activeSession.elapsedSecs % 60}s
                  </span>
                </div>
              </div>
            )}

            {/* Manual Entry Form / Composer */}
            {isLoggingManual && (
              <div className="journal-manual-form-card">
                <div className="manual-form-header">
                  <h4>Add reading time</h4>
                  <p className="manual-form-sub">
                    For reading you did somewhere else, such as on your phone.
                  </p>
                </div>

                <div className="manual-form-fields">
                  <div className="manual-field-group">
                    <label className="manual-field-label">Visual novel</label>
                    <select
                      value={manualGameId}
                      onChange={(e) => setManualGameId(e.target.value)}
                      aria-label="Visual novel"
                      className="filter-select manual-field-input"
                    >
                      {games.map((g) => (
                        <option key={g.id} value={g.id}>
                          {g.title}
                        </option>
                      ))}
                    </select>
                  </div>

                  <div className="manual-field-group">
                    <label className="manual-field-label">Minutes read</label>
                    <div className="manual-preset-row">
                      <input
                        type="number"
                        min={1}
                        max={1440}
                        value={manualMins}
                        onChange={(e) => setManualMins(e.target.value)}
                        placeholder="Minutes"
                        aria-label="Minutes read"
                        className="manual-field-input manual-mins-input"
                      />
                      <div className="manual-preset-chips">
                        {MANUAL_PRESETS.map((p) => (
                          <button
                            key={p}
                            type="button"
                            className={`preset-chip-btn ${Number(manualMins) === p ? 'is-active' : ''}`}
                            onClick={() => setManualMins(String(p))}
                          >
                            {p}m
                          </button>
                        ))}
                      </div>
                    </div>
                  </div>

                  <div className="manual-field-group">
                    <label className="manual-field-label" htmlFor="journal-manual-notes">
                      Notes (optional)
                    </label>
                    <textarea
                      id="journal-manual-notes"
                      placeholder="What did you think?"
                      value={manualNotes}
                      onChange={(e) => setManualNotes(e.target.value)}
                      rows={3}
                      className="manual-field-textarea"
                    />
                  </div>
                </div>

                {!manualGameId && <p role="alert">Add a title to your library first.</p>}
                {!validMinutes(manualMins) && <p role="alert">Enter a whole number of minutes from 1 to 1,440.</p>}
                <div className="manual-form-actions">
                  <button
                    type="button"
                    className="btn-primary"
                    disabled={!manualGameId || !validMinutes(manualMins)}
                    onClick={() => void handleCreateManualSession()}
                  >
                    Save
                  </button>
                  <button
                    type="button"
                    className="btn-outline"
                    onClick={() => setIsLoggingManual(false)}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}

            {/* Filter & Search Bar */}
            <div className="journal-filter-bar">
              <div className="journal-search-box">
                <IconSearch size={15} className="journal-search-icon" />
                <input
                  type="text"
                  placeholder="Search titles or notes…"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  className="journal-search-input"
                  aria-label="Search reading log"
                />
                {searchQuery && (
                  <button
                    type="button"
                    className="journal-search-clear"
                    onClick={() => setSearchQuery('')}
                    aria-label="Clear search"
                    title="Clear search"
                  >
                    <IconX size={13} />
                  </button>
                )}
              </div>

              <div className="journal-filter-controls">
                <select
                  value={selectedGameId}
                  onChange={(e) => setSelectedGameId(e.target.value)}
                  className="filter-select journal-filter-select"
                  aria-label="Filter by visual novel"
                >
                  <option value="all">All visual novels ({games.length})</option>
                  {games.map((g) => (
                    <option key={g.id} value={g.id}>
                      {g.title}
                    </option>
                  ))}
                </select>

                <button
                  type="button"
                  className={`journal-notes-filter-btn ${notesOnly ? 'is-active' : ''}`}
                  aria-pressed={notesOnly}
                  onClick={() => setNotesOnly((v) => !v)}
                  title="Show only sessions with notes"
                >
                  <IconEdit size={12} /> With notes
                </button>
              </div>
            </div>

            {/* Summary Counts Bar */}
            <div className="journal-log-summary-bar">
              <span className="log-summary-count">
                {filteredSessions.length} {filteredSessions.length === 1 ? 'session' : 'sessions'}
              </span>
              <span className="log-summary-duration">
                {formatTotalMinsLabel(filteredTotalSecs)} read
              </span>
            </div>

            {/* Grouped Chronological Stream */}
            {filteredSessions.length === 0 ? (
              <div className="journal-empty-card">
                <div className="journal-empty-icon" aria-hidden="true">
                  <IconBook size={32} />
                </div>
                <h3>{recentSessions.length === 0 ? 'No reading sessions yet' : 'No matching sessions'}</h3>
                <p>
                  {recentSessions.length === 0
                    ? 'Open a visual novel from your library and VNCove records the time here. You can also add reading you did somewhere else.'
                    : 'Try another search, or clear the filters.'}
                </p>
                {recentSessions.length === 0 ? (
                  <button
                    type="button"
                    className="btn-primary"
                    onClick={() => setIsLoggingManual(true)}
                  >
                    <IconPlus size={13} /> Add reading time
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn-outline"
                    onClick={() => {
                      setSearchQuery('');
                      setSelectedGameId('all');
                      setNotesOnly(false);
                    }}
                  >
                    Clear filters
                  </button>
                )}
              </div>
            ) : (
              <div className="journal-timeline-container">
                {groupedSessions.map((group) => (
                  <section key={group.dateKey} className="journal-date-group">
                    <div className="journal-date-header">
                      <h3 className="journal-date-title">{group.header}</h3>
                      <span className="journal-date-total">
                        {formatTotalMinsLabel(group.totalSecs)} read
                      </span>
                    </div>

                    <div className="journal-entries-list">
                      {group.sessions.map((s) => {
                        const game = gamesMap.get(s.game_id);
                        const title = game?.title || 'Unknown title';
                        const durMins = Math.max(1, Math.round(s.duration_secs / 60));
                        const coverUrl = coverFor(game?.cover_image);
                        const titlePalette = getTitlePalette(title);
                        const initial = (title[0] || '?').toUpperCase();
                        const sessionName = `${title}, ${new Date(s.started_at).toLocaleString()}`;
                        const isEditing = editingSessionId === s.id;
                        const syncSource = s.notes?.startsWith('Synced from external folder')
                          ? 'External folder'
                          : s.notes?.startsWith('Synced from Spark iOS') ? 'Spark iOS' : null;

                        return (
                          <article key={s.id} className="journal-entry-card">
                            <div className="journal-entry-thumb">
                              {coverUrl ? (
                                <CoverImage src={coverUrl} alt="" className="novel-time-img" />
                              ) : (
                                <div className={`novel-time-placeholder ${titlePalette}`} aria-hidden>
                                  <span>{initial}</span>
                                </div>
                              )}
                            </div>

                            <div className="journal-entry-body">
                              {isEditing ? (
                                <div className="journal-inline-edit-form">
                                  <div className="edit-form-row">
                                    <label className="edit-duration-label">
                                      Duration (mins):
                                      <input
                                        type="number"
                                        autoFocus
                                        min={1}
                                        max={1440}
                                        value={editingMins}
                                        onChange={(e) => setEditingMins(e.target.value)}
                                        className="edit-duration-input"
                                      />
                                    </label>
                                  </div>
                                  <textarea
                                    value={editingNotes}
                                    onChange={(e) => setEditingNotes(e.target.value)}
                                    placeholder="Add a note…"
                                    aria-label="Session notes"
                                    rows={3}
                                    className="edit-notes-textarea"
                                  />
                                  {!validMinutes(editingMins) && <p role="alert">Enter a whole number of minutes from 1 to 1,440.</p>}
                                  <div className="edit-actions-row">
                                    <button
                                      type="button"
                                      className="btn-primary btn-sm"
                                      disabled={!validMinutes(editingMins)}
                                      onClick={() => void handleSaveSessionEdit(s)}
                                    >
                                      Save
                                    </button>
                                    <button
                                      type="button"
                                      className="btn-ghost btn-sm"
                                      onClick={() => {
                                        refocusSession.current = s.id;
                                        setEditingSessionId(null);
                                      }}
                                    >
                                      Cancel
                                    </button>
                                  </div>
                                </div>
                              ) : (
                                <>
                                  <div className="journal-entry-top">
                                    <div className="entry-title-wrap">
                                      {game ? (
                                        <Link to={`/game/${game.id}`} className="journal-entry-title">
                                          {title}
                                        </Link>
                                      ) : (
                                        <span className="journal-entry-title">{title}</span>
                                      )}
                                    </div>
                                    <div className="entry-top-right">
                                      {syncSource && (
                                        <span className="journal-entry-cloud-tag" title={`Reading time imported from ${syncSource}`}>
                                          <IconCloud size={11} />
                                          <span>{syncSource}</span>
                                        </span>
                                      )}
                                      <span className="journal-entry-duration-pill">
                                        <IconClock size={11} /> {formatTotalMinsLabel(s.duration_secs)}
                                      </span>
                                    </div>
                                  </div>

                                  <div className="journal-entry-meta">
                                    <span>{formatTimeOnly(s.started_at)}</span>
                                  </div>

                                  {s.notes ? (
                                    <div className="journal-entry-note-box">
                                      <span className="note-quote-mark" aria-hidden>“</span>
                                      <p className="journal-entry-notes-text">{s.notes}</p>
                                    </div>
                                  ) : (
                                    <button
                                      type="button"
                                      className="btn-add-note-inline"
                                      aria-label={`Add a note for ${sessionName}`}
                                      onClick={() => {
                                        setEditingSessionId(s.id);
                                        setEditingMins(String(durMins));
                                        setEditingNotes('');
                                      }}
                                    >
                                      + Add a note
                                    </button>
                                  )}

                                  <div className="journal-entry-footer-actions">
                                    <button
                                      type="button"
                                      className="btn-entry-action"
                                      aria-label={`Edit ${sessionName}`}
                                      ref={(button) => {
                                        if (!button || refocusSession.current !== s.id) return;
                                        refocusSession.current = null;
                                        button.focus();
                                      }}
                                      onClick={() => {
                                        setEditingSessionId(s.id);
                                        setEditingMins(String(durMins));
                                        setEditingNotes(s.notes || '');
                                      }}
                                    >
                                      <IconEdit size={13} />
                                      <span>Edit</span>
                                    </button>
                                    <button
                                      type="button"
                                      className="btn-entry-action btn-entry-delete"
                                      aria-label={`Delete ${sessionName}`}
                                      onClick={() => void handleDeleteSession(s.id)}
                                      title="Delete session"
                                    >
                                      <IconTrash size={13} />
                                      <span>Delete</span>
                                    </button>
                                  </div>
                                </>
                              )}
                            </div>
                          </article>
                        );
                      })}
                    </div>
                  </section>
                ))}
              </div>
            )}
          </div>
        )}

        {/* =========================================================================
            TAB 2: HABITS & TRENDS VIEW
           ========================================================================= */}
        {activeTab === 'habits' && (
          <div className="journal-habits-tab-content">
            {/* Hero Grid */}
            <div className="journal-hero-grid">
              <div className="journal-card journal-today-card">
                <div className="today-ring-section">
                  <div className="today-ring-box">
                    <svg
                      aria-hidden="true"
                      width={radius * 2}
                      height={radius * 2}
                      viewBox={`0 0 ${radius * 2} ${radius * 2}`}
                      className="today-ring-svg"
                    >
                      <circle
                        className="today-ring-bg"
                        strokeWidth={stroke}
                        r={normalizedRadius}
                        cx={radius}
                        cy={radius}
                      />
                      <circle
                        className={`today-ring-progress ${isGoalMet ? 'is-complete' : ''}`}
                        strokeWidth={stroke}
                        strokeDasharray={circumference}
                        strokeDashoffset={strokeDashoffset}
                        strokeLinecap="round"
                        r={normalizedRadius}
                        cx={radius}
                        cy={radius}
                        transform={`rotate(-90 ${radius} ${radius})`}
                        style={{ opacity: todayPct > 0 ? 1 : 0 }}
                      />
                    </svg>
                    <div className="today-ring-center">
                      {isGoalMet ? (
                        <IconCheck size={24} className="today-ring-check" />
                      ) : (
                        <span className="today-ring-pct">{todayPct}%</span>
                      )}
                    </div>
                  </div>

                  <div className="today-info-box">
                    <span className="today-info-kicker">Today’s reading</span>
                    <div className="today-info-reading">
                      {formatTotalMinsLabel(effectiveTodaySecs)} <span className="today-info-target">/ {dailyGoalMinutes}m goal</span>
                    </div>
                    <div className={`today-status-chip ${isGoalMet ? 'is-achieved' : ''}`}>
                      {isGoalMet ? (
                        <>
                          <IconCheck size={12} /> Daily Goal Achieved!
                        </>
                      ) : (
                        `${Math.max(1, Math.ceil((dailyGoalMinutes * 60 - effectiveTodaySecs) / 60))}m remaining today`
                      )}
                    </div>
                  </div>
                </div>

                <div className="today-goal-adjust">
                  <div className="today-adjust-header">
                    <span id="daily-goal-label">Daily goal</span>
                    <div className="journal-preset-chips" role="group" aria-labelledby="daily-goal-label">
                      {GOAL_PRESETS.map((m) => (
                        <button
                          key={m}
                          type="button"
                          className={`journal-preset-chip ${dailyGoalMinutes === m ? 'is-active' : ''}`}
                          aria-pressed={dailyGoalMinutes === m}
                          onClick={() => setDailyGoalMinutes(m)}
                        >
                          {m}m
                        </button>
                      ))}
                      <label className={`journal-goal-custom ${GOAL_PRESETS.includes(dailyGoalMinutes) ? '' : 'is-active'}`}>
                        Custom
                        <CustomGoalInput />
                        min
                      </label>
                    </div>
                  </div>
                </div>
              </div>

              {/* Stats Column */}
              <div className="journal-stats-col">
                <div className="journal-metric-box">
                  <span className="journal-metric-label">Reading streak</span>
                  <div className="journal-metric-value">
                    <IconFlame size={24} className="journal-flame-icon" />
                    <span>{streakDays} <small style={{ fontSize: '15px' }}>{streakDays === 1 ? 'day' : 'days'}</small></span>
                  </div>
                  <span className="journal-metric-sub">
                    {streakHint}
                  </span>
                </div>

                <div className="journal-metric-box">
                  <span className="journal-metric-label">Total playtime</span>
                  <div className="journal-metric-value">
                    <IconClock size={22} style={{ color: 'var(--accent)' }} />
                    <span>{formatTotalMinsLabel(totalLibrarySecs)}</span>
                  </div>
                  <span className="journal-metric-sub">
                    Across {games.length} {games.length === 1 ? 'visual novel' : 'visual novels'}
                  </span>
                </div>
              </div>
            </div>

            {/* Week-at-a-glance Habit Strip */}
            <div className="journal-card journal-week-card">
              <div className="journal-card-header">
                <h2 className="journal-card-title">This week</h2>
                <span className="journal-card-caption">Days you met your goal</span>
              </div>
              <div className="journal-week-grid">
                {weekDays.map((d) => (
                  <div
                    key={d.date}
                    className={`journal-week-day ${d.isToday ? 'is-today' : ''}`}
                  >
                    <span className="journal-week-day-name">{d.dayShort}</span>
                    <div
                      className={`journal-week-day-badge ${
                        d.isMet ? 'is-met' : d.secs > 0 ? 'is-partial' : ''
                      }`}
                    >
                      {d.isMet ? (
                        <IconCheck size={14} />
                      ) : d.secs > 0 ? (
                        formatTotalMinsLabel(d.secs)
                      ) : (
                        '—'
                      )}
                    </div>
                    <span className={d.secs > 0 ? 'journal-week-day-mins' : 'sr-only'}>
                      {d.secs > 0 ? formatTotalMinsLabel(d.secs) : 'No reading'}
                    </span>
                  </div>
                ))}
              </div>
            </div>

            {/* Reading Activity Heatmap & Period Insights */}
            <div className="journal-card journal-heatmap-card">
              <div className="journal-card-header journal-heatmap-header">
                <div>
                  <h2 className="journal-card-title">
                    Reading activity
                  </h2>
                  <span className="journal-card-caption">How much you read each day</span>
                </div>
                <div className="heatmap-range-selector" role="group" aria-label="Dates shown">
                  <button
                    type="button"
                    className={`heatmap-range-btn ${heatmapRange === 90 ? 'is-active' : ''}`}
                    onClick={() => setHeatmapRange(90)}
                  >
                    90 Days
                  </button>
                  <button
                    type="button"
                    className={`heatmap-range-btn ${heatmapRange === 180 ? 'is-active' : ''}`}
                    onClick={() => setHeatmapRange(180)}
                  >
                    6 Months
                  </button>
                  <button
                    type="button"
                    className={`heatmap-range-btn ${heatmapRange === 365 ? 'is-active' : ''}`}
                    onClick={() => setHeatmapRange(365)}
                  >
                    1 Year
                  </button>
                </div>
              </div>

              {heatmapRange > 90 && <div className="heatmap-insights-panel is-strip">{periodFigures}</div>}

              <div className={`journal-heatmap-content ${heatmapRange > 90 ? 'is-wide' : ''}`}>
                {/* Calendar Matrix */}
                <div className="heatmap-matrix-wrapper">
                  {/* Month header row */}
                  <div className="heatmap-months-row">
                    <div className="heatmap-weekday-spacer" aria-hidden />
                    <div className="heatmap-months-track">
                      {heatmapWeeks.map((week, idx) => (
                        <div key={idx} className="heatmap-month-col">
                          {/* A label is wider than a column, so skip one that would run into the next. */}
                          {week.monthLabel && !heatmapWeeks[idx + 1]?.monthLabel && !heatmapWeeks[idx + 2]?.monthLabel ? (
                            <span className="heatmap-month-label">{week.monthLabel}</span>
                          ) : null}
                        </div>
                      ))}
                    </div>
                  </div>

                  {/* Body row: Weekday labels + grid */}
                  <div className="heatmap-body-row">
                    <div className="heatmap-weekdays-col" aria-hidden>
                      <span>Mon</span>
                      <span className="day-spacer" />
                      <span>Wed</span>
                      <span className="day-spacer" />
                      <span>Fri</span>
                      <span className="day-spacer" />
                      <span>Sun</span>
                    </div>

                    <div className="heatmap-scroll-container">
                      <div
                        className="heatmap-grid"
                        role="img"
                        aria-label="Reading activity heatmap"
                        style={{
                          gridTemplateColumns: `repeat(${heatmapWeeks.length}, 13px)`,
                        }}
                      >
                        {heatmapWeeks.map((week) =>
                          week.days.map((cell) => (
                            <div
                              key={cell.date}
                              className={`heatmap-cell ${cell.outsideRange ? 'level-future' : `level-${cell.level}`}`}
                              title={cell.label}
                            />
                          ))
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Footer legend */}
                  <div className="heatmap-footer">
                    <span className="heatmap-period-label">
                      Last {heatmapRange} days ({heatmapWeeks.length} weeks)
                    </span>
                    <div className="heatmap-legend">
                      <span>Less</span>
                      <span className="heatmap-legend-cell heatmap-cell level-0" title="0 minutes" />
                      <span className="heatmap-legend-cell heatmap-cell level-1" title="1-14 minutes" />
                      <span className="heatmap-legend-cell heatmap-cell level-2" title="15-29 minutes" />
                      <span className="heatmap-legend-cell heatmap-cell level-3" title="30-59 minutes" />
                      <span className="heatmap-legend-cell heatmap-cell level-4" title="60+ minutes" />
                      <span>More</span>
                    </div>
                  </div>
                </div>

                {heatmapRange === 90 && <div className="heatmap-insights-panel is-grid">{periodFigures}</div>}
              </div>
            </div>

            {/* Time by Visual Novel */}
            <div className="journal-card">
              <div className="journal-card-header">
                <h2 className="journal-card-title">Reading time by title</h2>
              </div>

              {topNovels.length === 0 ? (
                <p style={{ color: 'var(--ink-faint)', fontSize: '13px' }}>
                  No reading time yet. It appears here after you read something.
                </p>
              ) : (
                <div className="novel-time-list">
                  {topNovels.map((g) => {
                    const coverUrl = coverFor(g.cover_image);
                    const titlePalette = getTitlePalette(g.title);
                    const initial = (g.title[0] || '?').toUpperCase();
                    const novelPct = totalLibrarySecs > 0
                      ? Math.round(((g.play_time_secs || 0) / totalLibrarySecs) * 100)
                      : 0;

                    return (
                      <div key={g.id} className="novel-time-item">
                        <div className="novel-time-thumb">
                          {coverUrl ? (
                            <CoverImage src={coverUrl} alt="" className="novel-time-img" />
                          ) : (
                            <div className={`novel-time-placeholder ${titlePalette}`}>
                              <span>{initial}</span>
                            </div>
                          )}
                        </div>
                        <div className="novel-time-body">
                          <div className="novel-time-top">
                            <Link to={`/game/${g.id}`} className="novel-time-title" title={g.title}>
                              {g.title}
                            </Link>
                            <span className="novel-time-duration">
                              {formatTotalMinsLabel(g.play_time_secs || 0)}
                            </span>
                          </div>
                          <div className="novel-time-bar-track">
                            <div
                              className="novel-time-bar-fill"
                              style={{ width: `${novelPct}%` }}
                              title={`${novelPct}% of all your reading time`}
                            />
                          </div>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </div>
        )}
      </div>
    </div>
  );
}

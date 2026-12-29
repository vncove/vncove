import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, act, fireEvent } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Journal } from './Journal';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useLaunchStore } from '../stores/launchStore';
import { calculateStreak, getLocalDateKey } from '../stores/readingHabitsStore';
import { useReadingHabitsStore, computeWeekDays } from '../stores/readingHabitsStore';
import { useLibraryStore } from '../stores/libraryStore';
import { MOCK_GAMES } from '../data/mockData';

describe('Journal Page', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    useUiPrefsStore.setState({ cloudSyncEnabled: false });
    useLaunchStore.setState({ running: {} });

    const todayKey = new Date().toISOString().slice(0, 10);
    const stats = [{ date: todayKey, total_secs: 1800, session_count: 1 }];

    useReadingHabitsStore.setState({
      dailyGoalMinutes: 30,
      stats,
      todaySecs: 1800,
      streakDays: 5,
      weekDays: computeWeekDays(stats, 1800),
      recentSessions: [
        {
          id: 'sess-1',
          game_id: '1',
          started_at: new Date().toISOString(),
          ended_at: new Date().toISOString(),
          duration_secs: 1800,
          notes: 'Finished common route prologue',
        },
      ],
      loading: false,
      fetchStats: async () => {},
    });

    useLibraryStore.setState({
      games: MOCK_GAMES,
      fetchGames: async () => {},
    });
  });

  it('renders header, habit ring, and streak metrics', async () => {
    await act(async () => {
      render(
        <MemoryRouter>
          <Journal />
        </MemoryRouter>
      );
    });

    expect(screen.getByRole('heading', { name: 'Journal', level: 1 })).toBeInTheDocument();
    expect(screen.getByText(/Your reading sessions, notes and habits/)).toBeInTheDocument();
    expect(screen.getByText('5')).toBeInTheDocument();
    expect(screen.getByText('days')).toBeInTheDocument();
    expect(screen.getByText(/Daily Goal Achieved!/i)).toBeInTheDocument();
  });

  it('renders reading sessions list with game title and session notes by default', async () => {
    await act(async () => {
      render(
        <MemoryRouter>
          <Journal />
        </MemoryRouter>
      );
    });

    expect(screen.getByText(/^\d+ sessions?$/)).toBeInTheDocument();
    expect(screen.getByText(/Finished common route prologue/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add reading time' })).toBeInTheDocument();
    expect(screen.getByPlaceholderText(/Search titles or notes/i)).toBeInTheDocument();
  });

  it('switches to Habits & Trends tab and renders weekly consistency strip and reading activity', async () => {
    await act(async () => {
      render(
        <MemoryRouter>
          <Journal />
        </MemoryRouter>
      );
    });

    const habitsTab = screen.getByRole('tab', { name: /Habits & Trends/i });
    expect(habitsTab).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(habitsTab);
    });

    expect(screen.getByText('This week')).toBeInTheDocument();
    for (const once of ['Today’s reading', 'Reading streak', 'Total playtime']) {
      expect(screen.getAllByText(once)).toHaveLength(1);
    }
    expect(screen.getByRole('heading', { name: 'Reading activity' })).toBeInTheDocument();
    expect(screen.getByText('of 90 days')).toBeInTheDocument();
    expect(screen.getByLabelText(/Reading activity heatmap/i)).toBeInTheDocument();
    expect(screen.getByText('Days read')).toBeInTheDocument();
    expect(screen.getByText('Time read')).toBeInTheDocument();
    expect(screen.getByText('Reading time by title')).toBeInTheDocument();

    // Toggle range selector to 6 Months (180d)
    const btn6m = screen.getByRole('button', { name: /6 Months/i });
    await act(async () => {
      fireEvent.click(btn6m);
    });
    expect(screen.getByText('of 180 days')).toBeInTheDocument();

    // Toggle range selector to 1 Year (365d)
    const btn1y = screen.getByRole('button', { name: /1 Year/i });
    await act(async () => {
      fireEvent.click(btn1y);
    });
    expect(screen.getByText('of 365 days')).toBeInTheDocument();

    // Toggle back to 90 Days
    const btn90d = screen.getByRole('button', { name: /90 Days/i });
    await act(async () => {
      fireEvent.click(btn90d);
    });
    expect(screen.getByText('of 90 days')).toBeInTheDocument();
  });

  it('opens and closes the manual session logging form', async () => {
    await act(async () => {
      render(
        <MemoryRouter>
          <Journal />
        </MemoryRouter>
      );
    });

    const logBtn = screen.getByRole('button', { name: 'Add reading time' });
    await act(async () => {
      fireEvent.click(logBtn);
    });

    expect(screen.getByRole('heading', { name: 'Add reading time' })).toBeInTheDocument();
    expect(screen.getByLabelText(/Minutes read/i)).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: /^Notes/ })).toBeInTheDocument();

    const cancelBtn = screen.getByRole('button', { name: /^Cancel$/i });
    await act(async () => {
      fireEvent.click(cancelBtn);
    });

    expect(screen.queryByRole('heading', { name: 'Add reading time' })).not.toBeInTheDocument();
  });

  it('names the notes field when editing a session', async () => {
    render(
      <MemoryRouter>
        <Journal />
      </MemoryRouter>
    );

    expect(screen.getByRole('button', { name: 'With notes' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: /^Delete Echoes of the Stars, .+/ })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /^Edit Echoes of the Stars, .+/ }));

    expect(screen.getByRole('textbox', { name: 'Session notes' })).toBeInTheDocument();
  });

  it('triggers cloud saves sync and renders Spark iOS badge for synced sessions', async () => {
    const ua = vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Macintosh');
    useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'spark' });
    const syncMock = vi.fn().mockResolvedValue({
      updated_games: 1,
      total_added_secs: 120,
      details: [{ game_id: '1', added_secs: 120, highest_save_secs: 1920, source_slot: 'Slot 1-1' }],
    });

    useReadingHabitsStore.setState({
      syncCloudReadingTime: syncMock,
      recentSessions: [
        {
          id: 'sess-cloud',
          game_id: '1',
          started_at: new Date().toISOString(),
          ended_at: new Date().toISOString(),
          duration_secs: 120,
          notes: 'Synced from Spark iOS iCloud (Slot 1-1)',
        },
      ],
    });

    await act(async () => {
      render(
        <MemoryRouter>
          <Journal />
        </MemoryRouter>
      );
    });

    expect(screen.getByText('Spark iOS')).toBeInTheDocument();

    const syncBtn = screen.getByRole('button', { name: /Import reading time/i });
    await act(async () => {
      fireEvent.click(syncBtn);
    });

    expect(syncMock).toHaveBeenCalledTimes(1);
    ua.mockRestore();
  });

  it('opens the log from Habits and retains invalid minute drafts without saving', () => {
    render(<MemoryRouter><Journal /></MemoryRouter>);
    fireEvent.click(screen.getByRole('tab', { name: /Habits & Trends/i }));
    fireEvent.click(screen.getByRole('button', { name: 'Add reading time' }));
    const input = screen.getByLabelText('Minutes read');
    const save = screen.getByText('Save');
    for (const value of ['-1', '0', '0.5', '9999', '']) {
      fireEvent.change(input, { target: { value } });
      expect(input).toHaveValue(value ? Number(value) : null);
      expect(screen.getByRole('alert')).toHaveTextContent('1,440');
      expect(save).toBeDisabled();
    }
    fireEvent.change(input, { target: { value: '1440' } });
    expect(save).toBeEnabled();
    expect(screen.queryByText('Import reading time')).toBeNull();
  });

  it('rejects out-of-range edits and treats a short entry and its total consistently', () => {
    const session = useReadingHabitsStore.getState().recentSessions[0];
    useReadingHabitsStore.setState({recentSessions: [{...session, duration_secs: 12}]});
    render(<MemoryRouter><Journal /></MemoryRouter>);
    expect(screen.getAllByText('12s read')[0]).toBeInTheDocument();
    expect(screen.getByText('12s')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Edit'));
    const input = screen.getByRole('spinbutton');
    fireEvent.change(input, { target: { value: '1441' } });
    expect(screen.getByText('Save')).toBeDisabled();
    fireEvent.change(input, { target: { value: '1' } });
    expect(screen.getByText('Save')).toBeEnabled();
  });

  it('does not add a live session to its checkpointed time', () => {
    useLaunchStore.setState({ running: { '1': {
      gameId: '1', ready: true, path: '', pid: 1, startedAt: Date.now() - 330000,
    } } });
    useReadingHabitsStore.setState({ todaySecs: 330 });
    render(<MemoryRouter><Journal /></MemoryRouter>);
    expect(screen.getByText('6m')).toBeInTheDocument();
    expect(screen.queryByText('11m')).toBeNull();
    expect(screen.getByText(/Read 10 minutes in a day/)).toBeInTheDocument();
    expect(calculateStreak([{ date: getLocalDateKey(), total_secs: 600, session_count: 1 }], 1800)).toBe(1);
  });

  it('moves focus into the entry editor and back to Edit on cancel', async () => {
    await act(async () => { render(<MemoryRouter><Journal /></MemoryRouter>); });
    fireEvent.click(screen.getByRole('button', { name: /^Edit / }));
    expect(screen.getByLabelText(/Duration/)).toHaveFocus();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('button', { name: /^Edit / })).toHaveFocus();
  });

  it('takes a daily goal the presets do not cover', () => {
    useReadingHabitsStore.setState({ dailyGoalMinutes: 30 });
    render(<MemoryRouter><Journal /></MemoryRouter>);
    fireEvent.click(screen.getByRole('tab', { name: /Habits & Trends/i }));
    const goal = screen.getByRole('spinbutton', { name: /Custom daily goal/ });
    expect(goal).toHaveValue(null);
    fireEvent.change(goal, { target: { value: '75' } });
    fireEvent.keyDown(goal, { key: 'Enter' });
    expect(useReadingHabitsStore.getState().dailyGoalMinutes).toBe(75);
    fireEvent.change(goal, { target: { value: '900' } });
    fireEvent.blur(goal);
    expect(goal).toHaveValue(240);
    fireEvent.click(screen.getByRole('button', { name: '30m' }));
    expect(goal).toHaveValue(null);
  });
});

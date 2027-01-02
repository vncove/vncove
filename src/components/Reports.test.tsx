import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../App';
import { useReportsStore } from '../stores/reportsStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import type { Problem, Reports } from '../types';
import { ErrorBoundary } from './ErrorBoundary';
import { PrivacySettings } from './PrivacySettings';
import { ReportProblemDialog } from './ReportProblemDialog';
import { SetupWizardModal } from './SetupWizardModal';
import { ToastHost } from './ToastHost';

const backend = vi.hoisted(() => ({ invoke: vi.fn(), opened: vi.fn(), tauri: false }));
vi.mock('../hooks/useTauri', () => ({ isTauri: () => backend.tauri, safeInvoke: backend.invoke }));
vi.mock('../utils/externalUrl', async (original) => ({
  ...(await original<typeof import('../utils/externalUrl')>()),
  openExternalUrl: backend.opened,
}));

const OFF: Reports = {
  crash: false, usage: false, waiting: [], sent: [], contacted: false, deletion_waiting: false, sends: true,
};
const PROBLEM: Problem = {
  computer: { app_version: '0.9.0', system: 'macos', system_version: '27', processor: 'aarch64' },
  unexpected: true,
  crashed_version: '0.8.0',
  crashes: [{ fault: 'unwrap_none', place: 'src/saves/mod.rs:12', trace: ['vncove::saves::restore'] }],
};

let reports: Reports;
let problem: Problem | null;
const chosen = () => backend.invoke.mock.calls.filter(([command]) => command === 'choose_reports').map(([, args]) => args);
const called = (command: string) => backend.invoke.mock.calls.filter(([name]) => name === command).length;

beforeEach(() => {
  reports = { ...OFF };
  problem = null;
  backend.tauri = false;
  backend.opened.mockReset();
  backend.invoke.mockReset();
  backend.invoke.mockImplementation(async (command: string, args?: Partial<Reports>) => {
    if (command === 'get_reports') return reports;
    if (command === 'choose_reports') return (reports = { ...reports, ...args });
    if (command === 'delete_report_data') return (reports = { ...OFF, deletion_waiting: true });
    if (command === 'get_problem') return problem;
    if (command === 'get_all_games' || command.startsWith('list_') || command.startsWith('get_shelf')) return [];
    return null;
  });
  useReportsStore.setState({ reports: null, problem: null });
  useUiPrefsStore.setState({ isSetupWizardOpen: false, hasCompletedSetup: false });
});
afterEach(() => vi.restoreAllMocks());

describe('the choice on the first setup screen', () => {
  const open = (hasCompletedSetup = false) => {
    useUiPrefsStore.setState({ isSetupWizardOpen: true, hasCompletedSetup });
    render(<><SetupWizardModal /><ToastHost /></>);
  };

  it('starts unticked, and going on saves nothing', () => {
    open();
    expect(screen.getByRole('group', { name: 'Help improve the beta' })).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: 'Send crash reports' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' })).not.toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(chosen()).toEqual([]);
  });

  it('saves nothing before the reader leaves the step', () => {
    open();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    expect(chosen()).toEqual([]);
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(chosen()).toEqual([{ crash: true, usage: false }]);
  });

  it('saves what is ticked when the tour is skipped', () => {
    open();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' }));
    fireEvent.click(screen.getByRole('button', { name: 'Skip tour' }));
    expect(chosen()).toEqual([{ crash: false, usage: true }]);
  });

  it('can be taken back with Back, and is not saved again without a change', () => {
    open();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(screen.getByRole('checkbox', { name: 'Send crash reports' })).toBeChecked();
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(chosen()).toHaveLength(1);
    fireEvent.click(screen.getByRole('button', { name: 'Back' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    fireEvent.click(screen.getByRole('button', { name: 'Skip tour' }));
    expect(chosen()[1]).toEqual({ crash: false, usage: false });
  });

  it('is not asked again when the tour is opened later', () => {
    open(true);
    expect(screen.queryByText('Help improve the beta')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(chosen()).toEqual([]);
  });

  it('explains what is sent, and says when it could not save', async () => {
    open();
    const what = screen.getByRole('button', { name: 'What’s sent?' });
    expect(what).toHaveAttribute('aria-expanded', 'false');
    expect(screen.getByText(/never which|Never:/)).not.toBeVisible();
    fireEvent.click(what);
    expect(what).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Never:')).toBeVisible();
    expect(screen.getByText(/PostHog.*keeps messages for a year/)).toBeVisible();
    backend.invoke.mockRejectedValue('VNCove couldn’t save this choice.');
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
    expect(await screen.findByText('VNCove couldn’t save this choice.')).toBeInTheDocument();
  });
});

describe('Settings → Privacy', () => {
  const show = async () => {
    render(<><PrivacySettings /><ToastHost /></>);
    await waitFor(() => expect(screen.getByRole('checkbox', { name: 'Send crash reports' })).toBeEnabled());
  };
  const sent = { event: 'app_opened', uuid: 'u', timestamp: 't', properties: { result: 'normal' } };

  it('changes one switch without the other', async () => {
    await show();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' }));
    await waitFor(() => expect(chosen()).toEqual([{ crash: false, usage: true }]));
    fireEvent.click(await screen.findByRole('checkbox', { name: 'Send crash reports' }));
    await waitFor(() => expect(chosen()[1]).toEqual({ crash: true, usage: true }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' }));
    await waitFor(() => expect(chosen()[2]).toEqual({ crash: true, usage: false }));
  });

  it('turns the last switch off at once when nothing was sent', async () => {
    reports = { ...OFF, crash: true };
    await show();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    await waitFor(() => expect(chosen()).toEqual([{ crash: false, usage: false }]));
    expect(screen.getByRole('button', { name: 'Delete my data' })).toBeDisabled();
  });

  it('offers deletion with the last switch, while it is still possible', async () => {
    reports = { ...OFF, crash: true, contacted: true, sent: [sent] };
    await show();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    expect(screen.getByRole('dialog', { name: 'Turn reports off?' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.getByRole('checkbox', { name: 'Send crash reports' })).toBeChecked();
    expect(chosen()).toEqual([]);
    fireEvent.click(screen.getByRole('checkbox', { name: 'Send crash reports' }));
    fireEvent.click(screen.getByRole('button', { name: 'Turn off and delete what was sent' }));
    await waitFor(() => expect(called('delete_report_data')).toBe(1));
    expect(await screen.findByRole('checkbox', { name: 'Send crash reports' })).not.toBeChecked();
    expect(screen.getByText(/as soon as it can connect/)).toHaveTextContent('up to two weeks');
  });

  it('offers deletion as soon as the first message leaves', async () => {
    await show();
    const remove = screen.getByRole('button', { name: 'Delete my data' });
    vi.useFakeTimers();
    try {
      await act(async () => { fireEvent.click(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' })); });
      expect(remove).toBeDisabled();
      reports = { ...reports, contacted: true };
      await act(() => vi.advanceTimersByTimeAsync(2000));
      expect(remove).toBeEnabled();
      const loads = called('get_reports');
      await act(() => vi.advanceTimersByTimeAsync(10000));
      expect(called('get_reports')).toBe(loads);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each([
    ['only crash reports are on', { crash: true }],
    ['this build sends nothing', { usage: true, sends: false }],
  ])('doesn’t keep asking when %s', async (_, state) => {
    reports = { ...OFF, ...state };
    vi.useFakeTimers();
    try {
      await act(async () => { render(<PrivacySettings />); });
      const loads = called('get_reports');
      await act(() => vi.advanceTimersByTimeAsync(20000));
      expect(called('get_reports')).toBe(loads);
    } finally {
      vi.useRealTimers();
    }
  });

  it('asks one at a time, and stops when Settings closes', async () => {
    reports = { ...OFF, usage: true };
    vi.useFakeTimers();
    try {
      let page!: ReturnType<typeof render>;
      await act(async () => { page = render(<PrivacySettings />); });
      const loads = called('get_reports');
      let answer!: (value: Reports) => void;
      backend.invoke.mockImplementationOnce(() => new Promise((done) => { answer = done; }));
      await act(() => vi.advanceTimersByTimeAsync(20000));
      expect(called('get_reports')).toBe(loads + 1);
      await act(async () => answer(reports));
      await act(() => vi.advanceTimersByTimeAsync(2000));
      expect(called('get_reports')).toBe(loads + 2);
      page.unmount();
      await act(() => vi.advanceTimersByTimeAsync(20000));
      expect(called('get_reports')).toBe(loads + 2);
    } finally {
      vi.useRealTimers();
    }
  });

  it.each(['before', 'during'])('ignores an answer asked for %s a choice', async (when) => {
    reports = { ...OFF, usage: true };
    await show();
    const old = reports;
    const { load, choose } = useReportsStore.getState();
    let answer!: (value: Reports) => void;
    let saved!: (value: Reports) => void;
    const late = () => backend.invoke.mockImplementationOnce(() => new Promise((done) => { answer = done; }));
    const save = () => backend.invoke.mockImplementationOnce(() => new Promise((done) => { saved = done; }));
    await act(async () => {
      let loading: Promise<void>;
      let choosing: Promise<void>;
      if (when === 'before') {
        late(); loading = load();
        save(); choosing = choose({ crash: false, usage: false });
      } else {
        save(); choosing = choose({ crash: false, usage: false });
        late(); loading = load();
      }
      saved({ ...OFF });
      await choosing;
      answer(old);
      await loading;
    });
    expect(screen.getByRole('checkbox', { name: 'Share anonymous usage counts' })).not.toBeChecked();
  });

  it('asks before it deletes', async () => {
    reports = { ...OFF, usage: true, contacted: true };
    await show();
    fireEvent.click(screen.getByRole('button', { name: 'Delete my data' }));
    expect(called('delete_report_data')).toBe(0);
    const dialog = screen.getByRole('dialog', { name: 'Delete your data?' });
    fireEvent.click(Array.from(dialog.querySelectorAll('button')).find((b) => b.textContent === 'Delete my data')!);
    await waitFor(() => expect(called('delete_report_data')).toBe(1));
  });

  it('shows the exact messages', async () => {
    reports = { ...OFF, usage: true, contacted: true, sent: [sent], waiting: [{ ...sent, uuid: 'w' }] };
    await show();
    const button = screen.getByRole('button', { name: 'Show what was sent' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(button);
    expect(JSON.parse(screen.getByRole('region', { name: 'Messages' }).textContent!)).toEqual([sent, { ...sent, uuid: 'w' }]);
    expect(screen.getByText(/1 sent, 1 waiting/)).toBeVisible();
  });

  it('says so when this build sends nothing', async () => {
    reports = { ...OFF, usage: true, sends: false };
    await show();
    expect(screen.getByText(/isn’t an official release/)).toBeInTheDocument();
  });
});

describe('Report a problem', () => {
  const field = () => screen.getByRole<HTMLTextAreaElement>('textbox', { name: 'Your report' });
  const open = async (value: Problem | null = PROBLEM) => {
    problem = value;
    render(<><ReportProblemDialog /><ToastHost /></>);
    await act(() => useReportsStore.getState().openProblem());
  };

  it('shows the whole report and posts nothing itself', async () => {
    await open();
    expect(field()).toHaveFocus();
    for (const part of ['VNCove 0.9.0', 'macOS 27 aarch64', 'version 0.8.0', 'unwrap_none at src/saves/mod.rs:12', 'vncove::saves::restore']) {
      expect(field().value).toContain(part);
    }
    fireEvent.change(field(), { target: { value: 'My own words & more' } });
    fireEvent.click(screen.getByRole('button', { name: 'Open on GitHub' }));
    await waitFor(() => expect(backend.opened).toHaveBeenCalledTimes(1));
    const url = new URL(backend.opened.mock.calls[0][0]);
    expect(url.pathname).toMatch(/\/issues\/new$/);
    expect(url.searchParams.get('description')).toBe('My own words & more');
    expect([...url.searchParams.keys()]).toEqual(['template', 'version', 'description']);
  });

  it('pastes a report that is too long for a link', async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', { value: { writeText }, configurable: true });
    await open();
    const long = 'é'.repeat(4000);
    fireEvent.change(field(), { target: { value: long } });
    fireEvent.click(screen.getByRole('button', { name: 'Open on GitHub' }));
    await waitFor(() => expect(backend.opened).toHaveBeenCalled());
    expect(writeText).toHaveBeenCalledWith(long);
    expect(backend.opened.mock.calls[0][0].length).toBeLessThan(1000);
  });

  it('offers automatic reports unticked, and only a deliberate answer turns them on', async () => {
    await open();
    const always = screen.getByRole('checkbox', { name: 'Send crash reports automatically from now on' });
    expect(always).not.toBeChecked();
    fireEvent.click(always);
    fireEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(chosen()).toEqual([]);
    expect(called('answer_unexpected_close')).toBe(1);

    await act(() => useReportsStore.getState().openProblem());
    expect(screen.getByRole('checkbox')).not.toBeChecked();
    fireEvent.click(screen.getByRole('checkbox'));
    fireEvent.click(screen.getByRole('button', { name: 'Don’t report' }));
    await waitFor(() => expect(chosen()).toEqual([{ crash: true, usage: false }]));
    expect(backend.opened).not.toHaveBeenCalled();
  });

  it('still opens when VNCove can add nothing', async () => {
    await open(null);
    expect(screen.getByRole('dialog', { name: 'Report a problem' })).toBeInTheDocument();
    expect(field().value).toContain('What happened:');
    expect(screen.queryByRole('checkbox')).toBeNull();
  });
});

describe('the app', () => {
  const start = async (at = '/') => {
    render(<MemoryRouter initialEntries={[at]}><App /></MemoryRouter>);
    await act(async () => {});
  };

  it('asks about an unexpected close once setup is done', async () => {
    problem = PROBLEM;
    useUiPrefsStore.setState({ isSetupWizardOpen: true });
    await start();
    expect(screen.queryByRole('dialog', { name: /closed unexpectedly/ })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Skip tour' }));
    expect(await screen.findByRole('dialog', { name: 'VNCove closed unexpectedly last time. Report it?' })).toBeInTheDocument();
  });

  it('does not ask after a normal close', async () => {
    problem = { ...PROBLEM, unexpected: false };
    useUiPrefsStore.setState({ hasCompletedSetup: true });
    await start();
    expect(called('get_problem')).toBe(1);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('offers a report instead of an empty window when the interface breaks', async () => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    backend.tauri = true;
    const error = Object.assign(new TypeError('Secret Garden'), {
      stack: 'TypeError: Secret Garden\n    at x (http://tauri.localhost/assets/index-Ab_1.js:3:40)',
    });
    const Broken = () => { throw error; };
    render(<ErrorBoundary><Broken /></ErrorBoundary>);
    expect(screen.getByRole('alert')).toBeInTheDocument();
    expect(backend.invoke).toHaveBeenCalledWith('note_interface_error', { fault: 'TypeError', places: ['assets/index-Ab_1.js:3:40'] });
    expect(JSON.stringify(backend.invoke.mock.calls)).not.toContain('Secret');
    fireEvent.click(screen.getByRole('button', { name: 'Report a problem…' }));
    expect(await screen.findByRole('dialog', { name: 'Report a problem' })).toBeInTheDocument();
  });
});

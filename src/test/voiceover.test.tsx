// Regressions from the VoiceOver pass. Each one was heard (or not heard) in the app.
import { act, cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, useNavigate } from 'react-router-dom';
import { afterEach, expect, test, vi } from 'vitest';
import { AppHelpModal } from '../components/AppHelpModal';
import { GameCard } from '../components/GameCard';
import { ModalDialog } from '../components/ModalDialog';
import { SaveHistory } from '../components/SaveHistory';
import { SearchBar } from '../components/SearchBar';
import { SetupWizardModal } from '../components/SetupWizardModal';
import { ToastHost } from '../components/ToastHost';
import { MOCK_GAMES } from '../data/mockData';
import { useRouteFocus } from '../hooks/useRouteFocus';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { showToast } from '../utils/toast';

vi.mock('../hooks/useTauri', async (load) => ({
  ...await load<typeof import('../hooks/useTauri')>(),
  safeInvoke: async (command: string) => command === 'save_history'
    ? { moments: [{ id: 1, at: '2026-01-02T09:30:00Z', reason: 'Before you played', pinned: false, progress: false,
        single: false, slots: [{ index: 0, slot: '1-1', label: null, auto: false, missing: false }] }], undo: null, selected: null }
    : null,
}));

afterEach(cleanup);

test('the setup tour takes focus and announces each step', () => {
  useUiPrefsStore.setState({ isSetupWizardOpen: true, hasCompletedSetup: false });
  render(<SetupWizardModal />);
  const first = screen.getByRole('heading', { level: 3, name: 'Welcome to VNCove' });
  expect(first).toHaveFocus();
  expect(first).toHaveAccessibleDescription(/Step 1 of /);
  fireEvent.click(screen.getByRole('button', { name: 'Continue' }));
  const second = screen.getByRole('heading', { level: 3, name: 'Spoilers' });
  expect(second).toHaveFocus();
  expect(second).toHaveAccessibleDescription(/Step 2 of /);
  useUiPrefsStore.setState({ isSetupWizardOpen: false });
});

test('a multi-step dialog moves focus to the new step instead of dropping it', () => {
  const dialog = (step: string) => (
    <ModalDialog isOpen title="Add title" subtitle={`Step ${step}`} focusKey={step} onClose={() => {}}>
      <button key={step}>Next from {step}</button>
    </ModalDialog>
  );
  const { rerender } = render(dialog('source'));
  screen.getByRole('button', { name: 'Next from source' }).focus();
  rerender(dialog('identity'));
  expect(screen.getByText('Step identity')).toHaveFocus();
});

test('the toast live regions exist before the first toast arrives without nesting live roles', () => {
  const { container } = render(<ToastHost />);
  const polite = container.querySelector('[aria-live="polite"]');
  const assertive = container.querySelector('[aria-live="assertive"]');
  expect(polite).not.toBeNull();
  expect(assertive).not.toBeNull();
  act(() => {
    showToast('Backup created', 'success');
    showToast('Could not save', 'error');
  });
  expect(polite).toHaveTextContent('Backup created');
  expect(assertive).toHaveTextContent('Could not save');
  expect(container.querySelector('[aria-live] [role="status"], [aria-live] [role="alert"]')).toBeNull();
  for (const btn of screen.getAllByRole('button', { name: 'Dismiss' })) fireEvent.click(btn);
});

test('a restore confirmation is focused so its warning is read', async () => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  render(<SaveHistory gameId="story" reveal={false} onChanged={async () => {}} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByRole('button', { name: 'Restore all saves' }));
  expect(screen.getByText(/Replace all current slots/)).toHaveFocus();
});

test('the matching-title count is announced', () => {
  render(<SearchBar resultCount={0} />);
  expect(screen.getByRole('status')).toHaveTextContent('0 matching titles');
});

test.each([['grid', {}], ['featured', { featured: true }]])('a %s card links to its title once', (_, props) => {
  render(<MemoryRouter><GameCard game={{ ...MOCK_GAMES[0], title: 'Solo' }} {...props} /></MemoryRouter>);
  expect(screen.getAllByRole('link')).toHaveLength(1);
  expect(screen.getByRole('heading', { name: 'Solo' })).toBeInTheDocument();
});

test('help sections say which one is selected', () => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  useUiPrefsStore.setState({ isHelpModalOpen: true });
  render(<AppHelpModal />);
  expect(screen.getByRole('button', { name: 'About' })).toHaveAttribute('aria-pressed', 'true');
  expect(screen.getByRole('button', { name: 'Shortcuts' })).toHaveAttribute('aria-pressed', 'false');
  useUiPrefsStore.setState({ isHelpModalOpen: false });
});

test('a new page moves focus to its heading, even when it loads late', async () => {
  let go!: (path: string) => void;
  function App() {
    go = useNavigate();
    useRouteFocus();
    return <><button>Stays</button><main /></>;
  }
  const { container } = render(<MemoryRouter><App /></MemoryRouter>);
  expect(document.body).toHaveFocus();
  act(() => go('/settings'));
  const heading = document.createElement('h1');
  heading.textContent = 'Settings';
  container.querySelector('main')!.append(heading);
  await waitFor(() => expect(heading).toHaveFocus());
});

test('closing the setup tour puts focus on the page heading', () => {
  useUiPrefsStore.setState({ isSetupWizardOpen: true, hasCompletedSetup: false });
  render(<><main><h1>Library</h1></main><SetupWizardModal /></>);
  act(() => useUiPrefsStore.setState({ isSetupWizardOpen: false }));
  expect(screen.getByRole('heading', { name: 'Library' })).toHaveFocus();
});

test('the setup tour traps Tab focus and restarts on step 1 when reopened', () => {
  useUiPrefsStore.setState({ isSetupWizardOpen: true, hasCompletedSetup: false });
  render(<><button>Outside</button><SetupWizardModal /></>);
  const continueBtn = screen.getByRole('button', { name: 'Continue' });
  fireEvent.click(continueBtn);
  expect(screen.getByRole('heading', { level: 3, name: 'Spoilers' })).toHaveFocus();
  const nextBtn = screen.getByRole('button', { name: 'Continue' });
  nextBtn.focus();
  fireEvent.keyDown(window, { key: 'Tab' });
  expect(document.activeElement).not.toBe(screen.getByRole('button', { name: 'Outside' }));
  expect(screen.getByRole('dialog').contains(document.activeElement)).toBe(true);
  fireEvent.keyDown(window, { key: 'Tab', shiftKey: true });
  expect(nextBtn).toHaveFocus();
  act(() => useUiPrefsStore.setState({ isSetupWizardOpen: false }));
  act(() => useUiPrefsStore.setState({ isSetupWizardOpen: true }));
  expect(screen.getByRole('heading', { level: 3, name: 'Welcome to VNCove' })).toHaveFocus();
  useUiPrefsStore.setState({ isSetupWizardOpen: false });
});

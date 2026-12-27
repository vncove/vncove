import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { SaveHistory } from './SaveHistory';
import { safeInvoke } from '../hooks/useTauri';
import { showToast } from '../utils/toast';

vi.mock('../hooks/useTauri', () => ({ safeInvoke: vi.fn(), isTauri: () => true }));
vi.mock('../stores/launchStore', () => ({
  useLaunchStore: (selector: (s: { running: object }) => boolean) => selector({ running: {} }),
}));
vi.mock('../utils/toast', () => ({ showToast: vi.fn() }));
const invoke = vi.mocked(safeInvoke);
const moment = {
  id: 42,
  at: '2026-01-02T09:30:00Z',
  reason: 'Before you played',
  pinned: false,
  progress: true,
  slots: [{ index: 5, slot: 'auto-1', label: 'Hidden scene', auto: true, missing: true }],
};
const listing = { moments: [moment], undo: null, selected: null };
beforeEach(() => {
  invoke.mockReset().mockResolvedValue(listing);
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
});
afterEach(cleanup);

test('recover a missing slot by its original index without revealing scene data', async () => {
  const changed = vi.fn().mockResolvedValue(undefined);
  render(<SaveHistory gameId="story" reveal={false} onChanged={changed} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  const panel = within(screen.getByRole('dialog'));
  fireEvent.click(panel.getByText('Missing slots'));
  fireEvent.click(panel.getByText(/Before you played/));
  expect(screen.queryByText(/Hidden scene/)).toBeNull();
  expect(invoke).toHaveBeenCalledTimes(1);
  invoke.mockResolvedValueOnce({ ...listing, selected: '2-3', undo: 'copy to 2-3' });
  expect(panel.getByText('Recover to empty slot')).toHaveAccessibleName(/Recover to empty slot.*auto-1.*Before you played/);
  expect(panel.getByText('Recover to empty slot')).not.toHaveAccessibleName(/Hidden scene/);
  fireEvent.click(panel.getByText('Recover to empty slot'));
  await waitFor(() => expect(changed).toHaveBeenCalledWith('2-3'));
  expect(invoke).toHaveBeenLastCalledWith('save_history', {
    gameId: 'story',
    action: 'copy',
    moment: 42,
    index: 5,
  });
  fireEvent.click(screen.getByRole('button', { name: 'Undo copy to 2-3' }));
  await waitFor(() => expect(changed).toHaveBeenLastCalledWith(null));
});

test('tells two copies of the same slot apart', async () => {
  const copy = { index: 1, slot: '1-1', label: null, auto: false, missing: false, second_copy: false };
  invoke.mockResolvedValue({ ...listing, moments: [{ ...moment, slots: [copy, { ...copy, index: 2, second_copy: true }] }] });
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  const panel = within(screen.getByRole('dialog'));
  fireEvent.click(panel.getByText(/Before you played/));
  expect(panel.getByText('Save 1-1')).toBeInTheDocument();
  expect(panel.getByText('Save 1-1 · Ren’Py’s second copy')).toBeInTheDocument();
  expect(panel.getAllByRole('button', { name: /from save 1-1, Ren’Py’s second copy/ })).toHaveLength(1);
});

test('counts one save as one save', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  expect(within(screen.getByRole('dialog')).getByText(/Before you played/)).toHaveTextContent(/· 1 save$/);
});

test('whole-session changes require explicit confirmation and never include progress implicitly', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByText('Restore all saves'));
  expect(screen.getByText(/Gallery and endings stay unchanged/)).toBeVisible();
  fireEvent.click(screen.getByText('Cancel'));
  expect(invoke).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByText('Restore gallery and endings'));
  fireEvent.click(screen.getByText('Confirm restore'));
  await waitFor(() =>
    expect(invoke).toHaveBeenLastCalledWith(
      'save_history',
      expect.objectContaining({ action: 'progress', moment: 42 }),
    ),
  );
});

test('a restore warns that other devices keep the slots it removes', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  const warning = /other device still has them/;
  fireEvent.click(screen.getByText('Restore gallery and endings'));
  expect(screen.queryByText(warning)).toBeNull();
  fireEvent.click(screen.getByText('Restore all saves'));
  expect(screen.getByText(warning)).toHaveTextContent(/saved there again/);
});

test('a restore that worked still says what the reader has to know', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn().mockResolvedValue(undefined)} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByText('Restore all saves'));
  invoke.mockResolvedValueOnce({ ...listing, notice: 'The dates are gone.' });
  fireEvent.click(screen.getByText('Confirm restore'));
  await waitFor(() => expect(showToast).toHaveBeenLastCalledWith('The dates are gone.', 'info'));
});

test('a no-op restore keeps its real message and restores focus even when spoilers are hidden', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  const restoreBtn = screen.getByRole('button', { name: 'Restore all saves' });
  fireEvent.click(restoreBtn);
  invoke.mockRejectedValueOnce('These saves already match.');
  fireEvent.click(screen.getByRole('button', { name: 'Confirm restore' }));
  const panel = within(screen.getByRole('dialog'));
  expect(await panel.findByRole('alert')).toHaveTextContent('These saves already match.');
  expect(panel.queryByText(/Close the game/)).toBeNull();
  await waitFor(() => expect(restoreBtn).toHaveFocus());
});

test('unknown backend errors stay redacted when spoilers are hidden', async () => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByRole('button', { name: 'Restore all saves' }));
  invoke.mockRejectedValueOnce('Unsafe save entry: secret-chapter.save');
  fireEvent.click(screen.getByRole('button', { name: 'Confirm restore' }));
  const panel = within(screen.getByRole('dialog'));
  expect(await panel.findByRole('alert')).toHaveTextContent(
    'Could not complete the save operation. Close the game and try again.',
  );
  expect(panel.queryByText(/secret-chapter/)).toBeNull();
});

test.each([
  'Close the game first.',
  'The original save folder is unavailable. No changes made.',
  'No available slot',
  'Saves changed during restore. Please retry. A safety copy is available in History. Check the live slots before continuing.',
])('a fixed message is shown even when spoilers are hidden: %s', async (message) => {
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByRole('button', { name: 'Restore all saves' }));
  invoke.mockRejectedValueOnce(message);
  fireEvent.click(screen.getByRole('button', { name: 'Confirm restore' }));
  const panel = within(screen.getByRole('dialog'));
  expect(await panel.findByRole('alert')).toHaveTextContent(message);
});

test('brings a question into view with its answers', async () => {
  const seen = vi.fn();
  Element.prototype.scrollIntoView = function () { seen(this.textContent); };
  render(<SaveHistory gameId="story" reveal={false} onChanged={vi.fn()} />);
  await screen.findByText(/Last safety copy/);
  fireEvent.click(screen.getByRole('button', { name: 'History' }));
  fireEvent.click(screen.getByText(/Before you played/));
  fireEvent.click(screen.getByText('Restore all saves'));
  expect(seen).toHaveBeenCalledOnce();
  expect(seen.mock.lastCall?.[0]).toMatch(/Replace all current slots.*Confirm restore.*Cancel/);
  expect(screen.getByText(/Replace all current slots/)).toHaveFocus();
  Reflect.deleteProperty(Element.prototype, 'scrollIntoView');
});

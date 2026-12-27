import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import * as tauriHook from '../hooks/useTauri';
import { MOCK_GAMES } from '../data/mockData';
import { PrivateCopy } from '../types';
import { PrivateCopyPanel } from './PrivateCopyPanel';

const game = { ...MOCK_GAMES[0], sandboxed: true };

describe('PrivateCopyPanel', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  let copy: PrivateCopy | null;
  beforeEach(() => {
    copy = { path: '/copies/one', bytes: 226 * 1024 * 1024, shares_space: false };
    invoke.mockReset();
    invoke.mockImplementation(async (command) => (command === 'get_private_copy' ? copy : undefined) as any);
  });
  const resets = () => invoke.mock.calls.filter(([command]) => command === 'reset_private_copy');

  it('shows nothing for a title that has none', async () => {
    copy = null;
    const { container } = render(<PrivateCopyPanel game={game} />);
    await waitFor(() => expect(invoke).toHaveBeenCalled());
    expect(container).toBeEmptyDOMElement();
  });

  it('tells how much space the copy will take before it is made', async () => {
    copy = { path: null, bytes: 226 * 1024 * 1024, shares_space: false };
    render(<PrivateCopyPanel game={game} />);
    expect(await screen.findByText(/the first time you open it.*up to 226 MB/)).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });

  it('says when the copy takes little space of its own', async () => {
    copy = { path: '/copies/one', bytes: 226 * 1024 * 1024, shares_space: true };
    render(<PrivateCopyPanel game={game} />);
    expect(await screen.findByText(/shares its space with the installed game/)).toBeInTheDocument();
    expect(screen.queryByText(/226 MB/)).toBeNull();
  });

  it('shows nothing for a title that can’t be opened in its sandbox', async () => {
    const { container, rerender } = render(<PrivateCopyPanel game={game} />);
    await screen.findByText('Private copy');
    rerender(<PrivateCopyPanel game={game} blocked />);
    expect(container).toBeEmptyDOMElement();
  });

  it('says so before a reset that History can’t take back', async () => {
    invoke.mockImplementation(async (command, args) => {
      if (command === 'get_private_copy') return copy as any;
      if (command === 'reset_private_copy' && !args?.anyway) throw 'TOO_MUCH_TO_KEEP';
      return undefined as any;
    });
    render(<PrivateCopyPanel game={game} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Reset the copy' }));
    expect(screen.getByText(/History keeps/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    expect(await screen.findByText(/more than History can keep/)).toBeInTheDocument();
    expect(screen.queryByText(/History keeps/)).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Reset anyway' }));
    await waitFor(() => expect(resets().map(([, args]) => args?.anyway)).toEqual([false, true]));
  });

  it('resets the copy only after a second yes', async () => {
    render(<PrivateCopyPanel game={game} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Reset the copy' }));
    expect(resets()).toHaveLength(0);
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(resets()).toHaveLength(0);
    fireEvent.click(screen.getByRole('button', { name: 'Reset the copy' }));
    fireEvent.click(screen.getByRole('button', { name: 'Reset' }));
    await waitFor(() => expect(resets()).toEqual([['reset_private_copy', { gameId: game.id, anyway: false }]]));
  });
});

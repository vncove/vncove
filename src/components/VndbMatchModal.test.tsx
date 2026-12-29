import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as tauriHook from '../hooks/useTauri';
import { MOCK_GAMES } from '../data/mockData';
import { VndbSuggestion } from '../types';
import { VndbMatchModal } from './VndbMatchModal';

describe('VndbMatchModal', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  it('pre-selects the best VNDB match and lets the user confirm link in single mode', async () => {
    const linkedCalls: Array<{ gameId: string; vndbId: string }> = [];
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'suggest_vndb_match') {
        const res: VndbSuggestion = {
          extracted_title: 'Echoes of the Stars',
          query_titles: ['Echoes of the Stars'],
          candidates: [
            {
              id: 'v9000100',
              title: 'Echoes of the Stars',
              developer: 'Example Works',
              description: null,
              score: 0.96,
              image_url: null,
              dev_status_label: 'Completed',
              matched_query: 'Echoes of the Stars',
            },
          ],
          auto_linked_id: 'v9000100',
        };
        return res;
      }
      if (cmd === 'link_vndb') {
        linkedCalls.push({
          gameId: String(args?.gameId),
          vndbId: String(args?.vndbId),
        });
        return { ...MOCK_GAMES[0], vndb_id: String(args?.vndbId) };
      }
      return null;
    });

    const onClose = vi.fn();
    const onLinked = vi.fn();

    render(
      <VndbMatchModal
        isOpen
        games={[{ ...MOCK_GAMES[0], vndb_id: null }]}
        onClose={onClose}
        onLinked={onLinked}
      />
    );

    await waitFor(() => {
      expect(screen.getByText('Echoes of the Stars')).toBeInTheDocument();
      expect(screen.getByText('Best match')).toBeInTheDocument();
    });

    const linkBtn = screen.getByRole('button', { name: 'Link to VNDB' });
    expect(linkBtn).not.toBeDisabled();
    fireEvent.click(linkBtn);

    await waitFor(() => {
      expect(linkedCalls).toEqual([{ gameId: MOCK_GAMES[0].id, vndbId: 'v9000100' }]);
      expect(onLinked).toHaveBeenCalledTimes(1);
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('steps through a batch queue with Link & Next and Skip', async () => {
    const games = [
      { ...MOCK_GAMES[0], id: 'g1', title: 'First Novel', vndb_id: null },
      { ...MOCK_GAMES[0], id: 'g2', title: 'Second Novel', vndb_id: null },
    ];
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd, args) => {
      if (cmd === 'suggest_vndb_match') {
        const gid = String(args?.gameId);
        return {
          extracted_title: gid === 'g1' ? 'First Novel' : 'Second Novel',
          query_titles: [gid === 'g1' ? 'First Novel' : 'Second Novel'],
          candidates: [
            {
              id: gid === 'g1' ? 'v1' : 'v2',
              title: gid === 'g1' ? 'First Novel' : 'Second Novel',
              developer: null,
              description: null,
              image_url: null,
              dev_status_label: null,
              score: 0.95,
              matched_query: gid === 'g1' ? 'First Novel' : 'Second Novel',
            },
          ],
          auto_linked_id: gid === 'g1' ? 'v1' : 'v2',
        } satisfies VndbSuggestion;
      }
      if (cmd === 'link_vndb') {
        return { ...games[0], vndb_id: String(args?.vndbId) };
      }
      return null;
    });

    const onFinished = vi.fn();
    const onClose = vi.fn();

    render(
      <VndbMatchModal
        isOpen
        games={games}
        onClose={onClose}
        onFinished={onFinished}
      />
    );

    await waitFor(() => {
      expect(screen.getByText(/Title 1 of 2/i)).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Link and next' }));

    await waitFor(() => {
      expect(screen.getByText(/Title 2 of 2/i)).toBeInTheDocument();
    });

    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));

    await waitFor(() => {
      expect(onFinished).toHaveBeenCalledWith({ linked: 1, skipped: 1 });
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('keeps its place when more titles are added, and starts over for a new list', async () => {
    const [first, second, third] = ['one', 'two', 'three'].map((id) => ({ ...MOCK_GAMES[0], id, title: `Paper Boat ${id}`, vndb_id: null }));
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue({ extracted_title: '', query_titles: [], candidates: [], auto_linked_id: null });
    const modal = (games: typeof MOCK_GAMES) => <VndbMatchModal isOpen={games.length > 0} games={games} onClose={() => {}} />;
    const { rerender } = render(modal([first, second]));
    fireEvent.click(await screen.findByRole('button', { name: 'Skip' }));
    expect(await screen.findByDisplayValue(second.title)).toBeInTheDocument();
    rerender(modal([first, second, third]));
    expect(await screen.findByDisplayValue(second.title)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
    expect(await screen.findByDisplayValue(third.title)).toBeInTheDocument();
    expect(invoke.mock.calls.map(([, args]) => args?.gameId)).toEqual(['one', 'two', 'three']);

    // Another list, while it is open or after it was closed.
    rerender(modal([second, first]));
    expect(await screen.findByDisplayValue(second.title)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
    expect(await screen.findByDisplayValue(first.title)).toBeInTheDocument();
    rerender(modal([]));
    rerender(modal([second, first, third]));
    expect(await screen.findByDisplayValue(second.title)).toBeInTheDocument();
  });

  it('asks for confirmation before Finish later skips remaining titles', async () => {
    const confirmSpy = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const games = [
      { ...MOCK_GAMES[0], id: 'g1', title: 'First Novel', vndb_id: null },
      { ...MOCK_GAMES[0], id: 'g2', title: 'Second Novel', vndb_id: null },
    ];
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue({
      extracted_title: 'First Novel',
      query_titles: ['First Novel'],
      candidates: [],
      auto_linked_id: null,
    } satisfies VndbSuggestion);

    const onClose = vi.fn();
    render(<VndbMatchModal isOpen games={games} onClose={onClose} />);

    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Finish later' })).toBeInTheDocument();
    });

    // Declining keeps modal open
    fireEvent.click(screen.getByRole('button', { name: 'Finish later' }));
    await waitFor(() => expect(confirmSpy).toHaveBeenCalledTimes(1));
    expect(onClose).not.toHaveBeenCalled();

    // Confirming closes modal
    confirmSpy.mockReturnValue(true);
    fireEvent.click(screen.getByRole('button', { name: 'Finish later' }));
    await waitFor(() => expect(onClose).toHaveBeenCalledTimes(1));
  });

  it.each([
    'VNDB unavailable (503)',
    'VNDB couldn’t be reached. Check your connection and try again.',
  ])('says why there are no suggestions: %s', async (reason) => {
    vi.spyOn(tauriHook, 'safeInvoke').mockRejectedValue(reason);
    render(<VndbMatchModal isOpen games={[{ ...MOCK_GAMES[0], vndb_id: null }]} onClose={() => {}} />);
    const shown = `${reason.replace(/\.$/, '')}. You can search manually or skip for now.`;
    expect(await screen.findByRole('alert')).toHaveTextContent(shown);
  });
});

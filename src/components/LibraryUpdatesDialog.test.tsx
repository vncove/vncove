import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { LibraryUpdatesDialog } from './LibraryUpdatesDialog';
import type { Game } from '../types';

const game = (id: string, title: string) => ({ id, title }) as Game;
const item = (game_id: string, remote: string, skipped: boolean) => ({
  game_id, source: 'itch.io', current_version: '1.0', remote_version: remote, remote_url: 'https://x.itch.io/y',
  has_update: true, message: '', skipped,
});

describe('LibraryUpdatesDialog', () => {
  it('lists skipped versions separately and still lets the reader install them', () => {
    const onUpdate = vi.fn();
    render(
      <MemoryRouter>
        <LibraryUpdatesDialog
          games={[game('a', 'Alpha'), game('b', 'Beta')]}
          progress={null}
          error={null}
          result={{ checked: 2, found: 1, errors: 0, failures: [], results: [item('a', '1.1', false), item('b', '2.0', true)] }}
          onClose={() => {}}
          onRetry={() => {}}
          onUpdate={onUpdate}
        />
      </MemoryRouter>
    );
    expect(screen.getByText('1 update available')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Update Alpha' })).toBeInTheDocument();
    expect(screen.getByText('Skipped versions (1)')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Update Beta anyway' }));
    expect(onUpdate).toHaveBeenCalledWith(expect.objectContaining({ id: 'b' }), 'https://x.itch.io/y');
  });

  it('replaces raw reqwest network errors with plain-language guidance', () => {
    render(
      <MemoryRouter>
        <LibraryUpdatesDialog
          games={[game('a', 'Alpha')]}
          progress={null}
          error={null}
          result={{
            checked: 0,
            found: 0,
            errors: 1,
            failures: [
              ['a', 'request failed: error sending request for url (https://studio.itch.io/story)'],
            ],
            results: [],
          }}
          onClose={() => {}}
          onRetry={() => {}}
          onUpdate={() => {}}
        />
      </MemoryRouter>
    );

    expect(
      screen.getByText(
        'Couldn’t reach this update source. Check your internet connection and try again, or verify the saved URL.'
      )
    ).toBeInTheDocument();
    expect(screen.queryByText(/error sending request/i)).not.toBeInTheDocument();
  });
});

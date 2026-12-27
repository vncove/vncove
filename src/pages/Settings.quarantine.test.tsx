import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock('../hooks/useTauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/useTauri')>();
  return {
    ...actual,
    safeInvoke: (command: string, args?: Record<string, unknown>) => invokeMock(command, args),
  };
});

vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));

import { Settings } from './Settings';

describe('Settings new or changed games toggle', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    invokeMock.mockImplementation(async (command: string) =>
      command === 'get_ask_unverified' ? false : null,
    );
  });

  it('shows the saved choice and saves changes', async () => {
    render(
      <MemoryRouter>
        <Settings />
      </MemoryRouter>,
    );
    const toggle = screen.getByRole('checkbox', { name: 'Ask before opening new or changed games' });
    await waitFor(() => expect(toggle).not.toBeChecked());

    fireEvent.click(toggle);
    expect(toggle).toBeChecked();
    expect(invokeMock).toHaveBeenCalledWith('set_ask_unverified', { enabled: true });
  });
});

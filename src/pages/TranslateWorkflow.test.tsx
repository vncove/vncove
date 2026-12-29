import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import * as useTauriModule from '../hooks/useTauri';
import { TranslateWorkflow } from './TranslateWorkflow';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

describe('TranslateWorkflow', () => {
  let available: boolean;
  const invoked = vi.fn();
  const open = () => {
    vi.spyOn(useTauriModule, 'safeInvoke').mockImplementation(async (command: string) => {
      invoked(command);
      if (command === 'get_game') return { id: 'g1', title: 'Paper Lantern' };
      if (command === 'apple_translate_available') return available;
      if (command === 'pick_file') return '/maps/es.json';
      if (command === 'read_string_map_file') return { Hello: 'Hola' };
      if (command === 'extract_text_units') return [];
      return null;
    });
    render(
      <MemoryRouter initialEntries={['/game/g1/translate']}>
        <Routes>
          <Route path="/game/:id/translate" element={<TranslateWorkflow />} />
        </Routes>
      </MemoryRouter>,
    );
  };
  beforeEach(() => {
    available = true;
    invoked.mockClear();
  });
  afterEach(() => vi.restoreAllMocks());

  it('says which scripts it can read before the scan', async () => {
    open();
    await screen.findByText('Paper Lantern');
    expect(screen.getByText(/only for games that come with separate \.rpy script files/)).toBeInTheDocument();
  });

  it('names one place to download the languages', async () => {
    open();
    expect(await screen.findByText(/only for games that come with separate \.rpy script files/)).toHaveTextContent(
      'download both languages in System Settings → General → Language & Region → Translation Languages',
    );
  });

  it('explains a scan that finds nothing, and names the way that still works', async () => {
    open();
    fireEvent.click(await screen.findByRole('button', { name: 'Start translating' }));
    const message = await screen.findByText(/No dialogue found in separate \.rpy files/);
    expect(message).toHaveTextContent('packed in an archive (.rpa) or compiled (.rpyc)');
    expect(message).toHaveTextContent('import a finished translation file (.json)');
    const log = within(screen.getByLabelText('Progress'));
    expect(log.queryByText(/Found 0/)).not.toBeInTheDocument();
    expect(log.getByText('Nothing to translate.')).toBeInTheDocument();
  });

  it('says what is missing without Apple’s tools, and still takes a translation file', async () => {
    available = false;
    open();
    expect(await screen.findByText(/needs macOS 15 or later and Apple’s Command Line Tools/)).toHaveTextContent('xcode-select --install');
    const start = screen.getByRole('button', { name: 'Start translating' });
    expect(start).toBeDisabled();
    fireEvent.click(start);
    fireEvent.click(screen.getByRole('button', { name: /Import translation file/ }));
    expect(await screen.findByRole('button', { name: 'Install and turn on' })).toBeEnabled();
    expect(invoked).not.toHaveBeenCalledWith('run_apple_translate_batch');
  });
});

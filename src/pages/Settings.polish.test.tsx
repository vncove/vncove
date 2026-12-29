import { describe, it, expect, vi, beforeEach } from 'vitest';
import { render, screen, fireEvent, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { useThemeStore } from '../stores/themeStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';

const invokeMock = vi.hoisted(() => vi.fn());

vi.mock('../hooks/useTauri', async (importOriginal) => {
  const actual = await importOriginal<typeof import('../hooks/useTauri')>();
  return {
    ...actual,
    safeInvoke: (command: string, args?: Record<string, unknown>) => invokeMock(command, args),
  };
});

vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));

import * as paths from '../utils/paths';
import { Settings } from './Settings';
import { SetupWizardModal } from '../components/SetupWizardModal';

describe('Settings polish & accessibility', () => {
  beforeEach(() => {
    invokeMock.mockReset();
    useThemeStore.setState({ activeThemeId: 'artisan' });
    invokeMock.mockImplementation(async (command: string) => {
      if (command === 'list_renpy_sdks') return [];
      if (command === 'list_renpy_sdk_catalog') {
        return [
          {
            version: '8.5.3',
            label: 'Ren’Py 8.5.3 · Current',
            blurb: 'Latest stable Ren’Py 8.',
            tier: 'current',
            approx_mb: 140,
            download_url: 'https://www.renpy.org/dl/8.5.3/renpy-8.5.3-sdk.zip',
            installed: false,
            installed_id: null,
            installed_path: null,
          },
          {
            version: '7.8.3',
            label: 'Ren’Py 7.8.3 · Legacy',
            blurb: 'Last Ren’Py 7 line.',
            tier: 'legacy',
            approx_mb: 155,
            download_url: 'https://www.renpy.org/dl/7.8.3/renpy-7.8.3-sdk.zip',
            installed: false,
            installed_id: null,
            installed_path: null,
          },
        ];
      }
      return null;
    });
  });

  it('keeps the spoiler choice in the setup tour while Settings is open behind it', async () => {
    useUiPrefsStore.setState({ isSetupWizardOpen: true });
    render(<MemoryRouter><Settings /><SetupWizardModal /></MemoryRouter>);
    const tour = within(screen.getByRole('dialog', { name: /VNCove|setup/i }));
    fireEvent.click(tour.getByText('Continue'));
    const [inTour, inSettings] = [tour.getAllByRole('radio'), screen.getAllByRole('radio', { hidden: true })];
    const choices = [inTour, inSettings.filter((radio) => !inTour.includes(radio) && /Strict|Balanced|Light|Off/.test(radio.closest('label')?.textContent ?? ''))];
    expect(choices.map((radios) => radios.length)).toEqual([4, 4]);
    for (const { textContent } of inTour.map((radio) => radio.closest('label')!)) {
      fireEvent.click(tour.getByText((_, node) => node?.tagName === 'LABEL' && node.textContent === textContent));
      for (const radios of choices) {
        const checked = radios.filter((radio) => (radio as HTMLInputElement).checked);
        expect(checked.map((radio) => radio.closest('label')!.textContent)).toEqual([textContent]);
      }
    }
    useUiPrefsStore.setState({ isSetupWizardOpen: false });
  });

  it('asks for the sync folder with its own folder window', async ({ onTestFinished }) => {
    const support = vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
    onTestFinished(() => { support.mockRestore(); });
    useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'external_folder', cloudSyncPath: '' });
    render(
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    );
    const row = screen.getByText('Sync folder').parentElement!;
    fireEvent.click(within(row).getByRole('button', { name: 'Choose…' }));
    await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('pick_sync_folder', undefined));
    expect(invokeMock).not.toHaveBeenCalledWith('pick_game_folder', undefined);
    useUiPrefsStore.setState({ cloudSyncEnabled: false });
  });

  it.each([
    ['/settings#settings-renpy-sdk', ['settings-renpy-sdk', 'settings-renpy-sdk']],
    ['/settings', []],
  ])('opens %s at the right place, also once the list has loaded', async (address, scrolled) => {
    const seen: string[] = [];
    const before = Element.prototype.scrollIntoView;
    Element.prototype.scrollIntoView = function () { seen.push(this.id); };
    try {
      render(<MemoryRouter initialEntries={[address]}><Settings /></MemoryRouter>);
      await screen.findByRole('button', { name: 'Download Ren’Py 8.5.3 · Current' });
      expect(seen).toEqual(scrolled);
    } finally {
      Element.prototype.scrollIntoView = before;
    }
  });

  it('gives SDK catalog Download buttons explicit versioned aria-labels', async () => {
    render(
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    );

    expect(
      await screen.findByRole('button', { name: 'Download Ren’Py 8.5.3 · Current' })
    ).toBeInTheDocument();
    expect(
      screen.getByRole('button', { name: 'Download Ren’Py 7.8.3 · Legacy' })
    ).toBeInTheDocument();
    expect(screen.getByText(/~155 MB/)).toBeInTheDocument();
  });

  it('supports arrow-key navigation across Appearance theme options', async () => {
    render(
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    );

    const listbox = screen.getByRole('listbox', { name: 'Theme' });
    const options = within(listbox).getAllByRole('option');
    expect(options).toHaveLength(3);
    expect(options[0]).toHaveAttribute('aria-selected', 'true');

    options[0].focus();
    fireEvent.keyDown(options[0], { key: 'ArrowRight' });
    expect(options[1]).toHaveAttribute('aria-selected', 'true');
    expect(options[1]).toHaveFocus();

    fireEvent.keyDown(options[1], { key: 'ArrowDown' });
    expect(options[2]).toHaveAttribute('aria-selected', 'true');
    expect(options[2]).toHaveFocus();

    fireEvent.keyDown(options[2], { key: 'ArrowLeft' });
    expect(options[1]).toHaveAttribute('aria-selected', 'true');
    expect(options[1]).toHaveFocus();

    fireEvent.keyDown(options[1], { key: 'ArrowUp' });
    expect(options[0]).toHaveAttribute('aria-selected', 'true');
    expect(options[0]).toHaveFocus();

    for (const [key, from, to] of [
      ['ArrowLeft', 0, 2], ['ArrowRight', 2, 0], ['End', 0, 2], ['Home', 2, 0],
    ] as const) {
      fireEvent.keyDown(options[from], { key });
      expect(options[to]).toHaveFocus();
      expect(options.filter(option => option.tabIndex === 0)).toEqual([options[to]]);
      expect(options[to]).toHaveAttribute('aria-selected', 'true');
    }

    await waitFor(() =>
      expect(screen.getByRole('button', { name: 'Download Ren’Py 8.5.3 · Current' })).toBeInTheDocument()
    );
  });

  it('says what the setup tour covers', async () => {
    render(
      <MemoryRouter>
        <Settings />
      </MemoryRouter>
    );
    await waitFor(() =>
      expect(
        screen.getByText('See the first steps again: spoilers, your library folder, and where saves are kept.')
      ).toBeInTheDocument()
    );
    // As Help and the Help menu call it.
    expect(screen.getByRole('button', { name: 'Relaunch Setup Tour' })).toBeInTheDocument();
  });

  it('names the library folder buttons', async () => {
    render(<MemoryRouter><Settings /></MemoryRouter>);
    for (const name of ['Open library folder', 'Copy library folder path', 'Change library folder…']) {
      expect(await screen.findByRole('button', { name })).toBeInTheDocument();
    }
  });

});

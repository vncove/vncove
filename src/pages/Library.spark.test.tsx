import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Library } from './Library';
import type { Game } from '../types';
import { MOCK_GAMES } from '../data/mockData';
import { useLibraryStore } from '../stores/libraryStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import * as paths from '../utils/paths';
import * as tauri from '../hooks/useTauri';

vi.mock('@tauri-apps/api/event', () => ({ listen: async () => () => {} }));

afterEach(() => {
  vi.restoreAllMocks();
  useLibraryStore.setState(useLibraryStore.getInitialState());
  useUiPrefsStore.setState(useUiPrefsStore.getInitialState());
});

const OLD: Game = { ...MOCK_GAMES[0], id: 'old', title: 'Paper Lighthouse', vndb_id: null };
const NEW: Game = { ...OLD, id: 'new', title: 'Harbor of Glass' };
const LINKED: Game = { ...OLD, id: 'linked', title: 'Quiet Orchard', vndb_id: 'v900001' };

/** The library after **Copy saves only** in the Spark window has added two titles. */
async function importFromSpark({ failed = [] as object[], matchVndb = true, reload = null as Promise<unknown> | null } = {}) {
  vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
  useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'spark', cloudSyncPath: '' });
  useLibraryStore.setState({ games: [OLD] });
  let library = [OLD];
  const original = tauri.safeInvoke;
  const invoke = vi.spyOn(tauri, 'safeInvoke').mockImplementation((async (command: string, args?: Record<string, any>) => {
    if (command === 'get_all_games') {
      if (library.length > 1) await reload;
      return library;
    }
    if (command === 'scan_icloud_spark_games') {
      return [{ folder_name: 'HarborOfGlass', title: 'Harbor of Glass', engine: 'renpy', save_count: 1, latest_save_time: null,
        itch_url: null, already_in_library: false, is_installed: false, local_game_id: null, has_screenshot: false }];
    }
    if (command === 'pull_all_icloud_spark_games') {
      library = [OLD, NEW, LINKED];
      return { copied: 2, downloaded: 0, added: ['new', 'linked'], failed };
    }
    if (command === 'suggest_vndb_match') return { extracted_title: '', query_titles: [], candidates: [], auto_linked_id: null };
    return original(command, args).catch(() => null);
  }) as typeof tauri.safeInvoke);
  render(<MemoryRouter><Library /></MemoryRouter>);
  fireEvent.click((await screen.findAllByRole('button', { name: /Spark/ }))[0]);
  if (!matchVndb) fireEvent.click(await screen.findByRole('checkbox', { name: /on VNDB afterwards/ }));
  const copy = await screen.findByText('Copy saves only (1)');
  await act(async () => { fireEvent.click(copy); });
  if (!reload) await waitFor(() => expect(useLibraryStore.getState().games).toHaveLength(3));
  return () => invoke.mock.calls.filter(([command]) => command === 'suggest_vndb_match').map(([, args]) => args?.gameId);
}

it('looks up new titles on VNDB after a Spark import, and only those', async () => {
  const lookedUp = await importFromSpark();
  expect(await screen.findByRole('dialog', { name: 'Match on VNDB' })).toBeVisible();
  expect(screen.queryByRole('dialog', { name: 'Import Spark saves' })).toBeNull();
  expect(lookedUp()).toEqual(['new']);
});

it('keeps what failed on screen, and looks up the new titles after that', async () => {
  const lookedUp = await importFromSpark({ failed: [{ title: 'Silver Kite', saves_copied: false, reason: 'No room left.' }] });
  expect(await screen.findByRole('alert')).toHaveTextContent('No room left.');
  expect(lookedUp()).toEqual([]);
  fireEvent.click(screen.getAllByRole('button', { name: 'Close' })[0]);
  expect(await screen.findByRole('dialog', { name: 'Match on VNDB' })).toBeVisible();
  expect(lookedUp()).toEqual(['new']);
});

it('sends VNDB nothing if the reader does not want it', async () => {
  const lookedUp = await importFromSpark({ matchVndb: false });
  expect(screen.queryByRole('dialog', { name: 'Match on VNDB' })).toBeNull();
  expect(lookedUp()).toEqual([]);
});

it('goes by the box when the window closes, not when the import ran', async () => {
  const lookedUp = await importFromSpark({ failed: [{ title: 'Silver Kite', saves_copied: true, reason: 'No download found.' }] });
  await screen.findByRole('alert');
  fireEvent.click(screen.getByRole('checkbox', { name: /on VNDB afterwards/ }));
  fireEvent.click(screen.getAllByRole('button', { name: 'Close' })[0]);
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(lookedUp()).toEqual([]);
});

describe('when the window closes while the library is still loading', () => {
  const spark = () => screen.queryByRole('dialog', { name: 'Import Spark saves' });
  const box = () => screen.findByRole('checkbox', { name: /on VNDB afterwards/ });
  const CLOSE: [string, () => void][] = [
    ['X', () => fireEvent.click(spark()!.querySelector('.close-btn')!)],
    ['Close', () => fireEvent.click(spark()!.querySelector('.cancel-btn')!)],
    ['Escape', () => fireEvent.keyDown(document, { key: 'Escape' })],
    ['a click outside', () => fireEvent.click(spark()!.parentElement!)],
  ];
  /** Import, and close before the library has loaded. `finish` lets it load, or fail to. */
  const closeEarly = async (matchVndb: boolean, close: () => void, failed: object[] = []) => {
    let finish!: { load: () => void; fail: (why: string) => void };
    const reload = new Promise<void>((load, fail) => { finish = { load, fail }; });
    const lookedUp = await importFromSpark({ matchVndb, reload, failed });
    await waitFor(() => expect(spark()!.querySelector('.cancel-btn')).toBeEnabled());
    close();
    expect(spark()).toBeNull();
    return { lookedUp, finish };
  };
  const settle = (act_: () => void) => act(async () => { act_(); await new Promise((done) => setTimeout(done, 20)); });

  it.each(CLOSE)('sends VNDB nothing if the box was unticked: %s', async (_, close) => {
    const { lookedUp, finish } = await closeEarly(false, close);
    await settle(finish.load);
    expect(useLibraryStore.getState().games).toHaveLength(3);
    expect(screen.queryByRole('dialog', { name: 'Match on VNDB' })).toBeNull();

    // Nor later: the next window starts ticked, but nothing of this import waits for it.
    fireEvent.click(screen.getAllByRole('button', { name: /Spark/ })[0]);
    expect(await box()).toBeChecked();
    await settle(close);
    expect(lookedUp()).toEqual([]);
  });

  it.each(CLOSE)('still looks new titles up if it was ticked: %s', async (_, close) => {
    const { lookedUp, finish } = await closeEarly(true, close);
    await settle(finish.load);
    expect(await screen.findByRole('dialog', { name: 'Match on VNDB' })).toBeVisible();
    expect(lookedUp()).toEqual(['new']);
  });

  it.each([[true, ['new']], [false, []]])('goes by the box also if something failed: %s', async (ticked, expected) => {
    const { lookedUp, finish } = await closeEarly(ticked, CLOSE[0][1], [{ title: 'Silver Kite', saves_copied: false, reason: 'No room left.' }]);
    await settle(finish.load);
    expect(lookedUp()).toEqual(expected);
  });

  it('leaves a window alone that was opened since', async () => {
    const { lookedUp, finish } = await closeEarly(false, CLOSE[0][1]);
    fireEvent.click(screen.getAllByRole('button', { name: /Spark/ })[0]);
    expect(await box()).toBeChecked();
    await settle(finish.load);
    expect(spark()).toBeVisible();
    expect(lookedUp()).toEqual([]);
  });

  it.each([true, false])('looks nothing up if the library fails to load: %s', async (ticked) => {
    vi.spyOn(console, 'error').mockImplementation(() => {});
    const { lookedUp, finish } = await closeEarly(ticked, CLOSE[0][1]);
    await settle(() => finish.fail('database is locked'));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(lookedUp()).toEqual([]);
  });
});

it('starts ticked again for the next import', async () => {
  const lookedUp = await importFromSpark({ matchVndb: false });
  fireEvent.click(screen.getAllByRole('button', { name: 'Close' })[0]);
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(screen.getAllByRole('button', { name: /Spark/ })[0]);
  expect(await screen.findByRole('checkbox', { name: /on VNDB afterwards/ })).toBeChecked();
  // Nothing of the import before waits for this window to close.
  fireEvent.click(screen.getAllByRole('button', { name: 'Close' })[0]);
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(lookedUp()).toEqual([]);
});

describe('two imports, one after the other', () => {
  const [A, B, ELSEWHERE] = ['a', 'b', 'elsewhere'].map((id) => ({ ...OLD, id, title: `Paper Boat ${id}` }));
  const settle = () => act(async () => { await new Promise((done) => setTimeout(done, 20)); });
  let library: Game[];
  let failed: object[];
  /** How the next load of the library goes. */
  let reload: () => Promise<unknown>;
  let lookedUp: () => unknown[];

  beforeEach(async () => {
    vi.spyOn(paths, 'isICloudSyncSupported').mockReturnValue(true);
    vi.spyOn(console, 'error').mockImplementation(() => {});
    useUiPrefsStore.setState({ cloudSyncEnabled: true, cloudSyncPlatform: 'spark', cloudSyncPath: '' });
    [library, failed, reload] = [[OLD], [], async () => {}];
    const invoke = vi.spyOn(tauri, 'safeInvoke').mockImplementation((async (command: string) => {
      if (command === 'get_all_games') return reload().then(() => library);
      if (command === 'scan_icloud_spark_games') {
        return [{ folder_name: 'PaperBoat', title: 'Paper Boat', engine: 'renpy', save_count: 1, latest_save_time: null,
          itch_url: null, already_in_library: false, is_installed: false, local_game_id: null, has_screenshot: false }];
      }
      if (command === 'pull_all_icloud_spark_games') {
        const next = library.includes(A) ? B : A;
        library = [...library, next];
        return { copied: 1, downloaded: 0, added: [next.id], failed };
      }
      if (command === 'suggest_vndb_match') return { extracted_title: '', query_titles: [], candidates: [], auto_linked_id: null };
      return null;
    }) as typeof tauri.safeInvoke);
    lookedUp = () => invoke.mock.calls.filter(([command]) => command === 'suggest_vndb_match').map(([, args]) => args?.gameId);
    render(<MemoryRouter><Library /></MemoryRouter>);
    await settle();
  });

  const openSpark = async () => {
    fireEvent.click(screen.getAllByRole('button', { name: /Spark/ })[0]);
    return screen.findByRole('checkbox', { name: /on VNDB afterwards/ });
  };
  const copy = async () => {
    fireEvent.click(await screen.findByText('Copy saves only (1)'));
    await settle();
  };
  const close = () => fireEvent.click(document.querySelector('.icloud-pull-modal .cancel-btn')!);

  it.each(['fails', 'is slow'])('keeps the choice of the first if its library load %s', async (how) => {
    let load!: () => void;
    fireEvent.click(await openSpark());
    reload = () => (how === 'fails' ? Promise.reject('database is locked') : new Promise<void>((done) => { load = done; }));
    await copy();
    close();
    reload = async () => {};
    expect(await openSpark()).toBeChecked();
    await copy();
    expect(await screen.findByRole('dialog', { name: 'Match on VNDB' })).toBeVisible();
    expect(useLibraryStore.getState().games.map((game) => game.id)).toEqual(['old', 'a', 'b']);
    load?.();
    await settle();
    expect(lookedUp()).toEqual(['b']);
  });

  it('leaves out a title that was added another way meanwhile', async () => {
    await openSpark();
    let load!: () => void;
    reload = () => new Promise<void>((done) => { load = done; });
    await copy();
    library = [...library, ELSEWHERE];
    load();
    expect(await screen.findByRole('dialog', { name: 'Match on VNDB' })).toBeVisible();
    await settle();
    expect(useLibraryStore.getState().games).toHaveLength(3);
    expect(lookedUp()).toEqual(['a']);
  });

  it('adds titles that load late after those that waited, and goes on where it was', async () => {
    await openSpark();
    failed = [{ title: 'Silver Kite', saves_copied: false, reason: 'No room left.' }];
    await copy();
    let load!: () => void;
    reload = () => new Promise<void>((done) => { load = done; });
    await copy();
    close();
    await settle();
    expect(lookedUp()).toEqual(['a']);
    load();
    await settle();
    expect(screen.getByDisplayValue(A.title)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Skip' }));
    expect(await screen.findByDisplayValue(B.title)).toBeInTheDocument();
    expect(lookedUp()).toEqual(['a', 'b']);
  });
});

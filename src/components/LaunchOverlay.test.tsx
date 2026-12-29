import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter, useLocation } from 'react-router-dom';
import * as tauriHook from '../hooks/useTauri';
import { useLaunchStore } from '../stores/launchStore';
import { MOCK_GAMES } from '../data/mockData';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { AppHelpModal } from './AppHelpModal';
import { LaunchOverlay } from './LaunchOverlay';

vi.mock('@tauri-apps/api/event', () => ({ listen: vi.fn().mockResolvedValue(() => {}) }));

const statusLine = () => document.querySelector('.launch-status');

describe('LaunchOverlay approval prompt', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  const first = {
    token: 'abc',
    changed: false,
    downloaded: true,
    copy_bytes: null as number | null,
    findings: ['game/evil.rpy:2: Runs a system command'],
    findings_count: 1,
  };
  let approval: typeof first = first;

  beforeEach(() => {
    act(() => useLaunchStore.getState().dismiss());
    invoke.mockReset();
    approval = first;
    invoke.mockImplementation(async (command, args) => {
      if (command === 'launch_game' && !args?.approval) throw 'NEEDS_APPROVAL';
      if (command === 'launch_game') return { confirmed: false, message: 'stopped here' } as any;
      if (command === 'get_launch_approval') return approval as any;
      return [] as any;
    });
    render(<MemoryRouter><LaunchOverlay /></MemoryRouter>);
  });

  const launches = () => invoke.mock.calls.filter(([command]) => command === 'launch_game');

  // WebKit leaves the items of a list out of a description, and VoiceOver then reads none of them.
  it('has the findings read with the question', async () => {
    approval = { ...first, findings: Array.from({ length: 7 }, (_, i) => `game/part${i}.rpy: Starts another program`), findings_count: 7 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    for (const described of [screen.getByRole('alertdialog'), screen.getByRole('button', { name: 'Don’t open' })]) {
      expect(described).toHaveAccessibleDescription(/noticed:.*part0\.rpy: Starts.*part4\.rpy: Starts.*And 2 more\./);
      for (const id of described.getAttribute('aria-describedby')!.split(' ')) {
        expect(document.getElementById(id)!.querySelector('ul, ol, li, [role^="list"]')).toBeNull();
      }
    }
  });

  it('gives every finding before the reader decides, also without a mouse', async () => {
    const findings = Array.from({ length: 40 }, (_, i) => `game/part${i}.rpy: Starts another program`);
    approval = { ...first, findings, findings_count: 40 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    const more = screen.getByRole('button', { name: 'Show all 40 findings' });
    expect(more).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(more);
    expect(more).toHaveAttribute('aria-expanded', 'true');
    const all = screen.getByRole('region', { name: 'All 40 findings' });
    // It scrolls, and only something with focus scrolls by keyboard.
    expect(all).toHaveAttribute('tabindex', '0');
    expect(Array.from(all.querySelectorAll('li'), (item) => item.textContent)).toEqual(findings);
    // The list is long, so it isn't read out as part of the question.
    expect(screen.getByRole('alertdialog')).toHaveAccessibleDescription(expect.not.stringContaining('part5.rpy'));
    expect(more.compareDocumentPosition(screen.getByRole('button', { name: 'Open game' }))).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
    fireEvent.click(screen.getByRole('button', { name: 'Hide findings' }));
    expect(screen.queryByRole('region', { name: 'All 40 findings' })).toBeNull();
    act(() => useLaunchStore.getState().dismiss());
    approval = first;
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(screen.queryByRole('button', { name: /findings/ })).toBeNull();
  });

  it('says how many findings there are when it only gets the first ones', async () => {
    // Two files can look the same, since VNCove replaces characters that mislead.
    approval = { ...first, findings: Array.from({ length: 200 }, () => '“a�.bat”: Unexpected helper script'), findings_count: 5100 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(screen.getByRole('alertdialog')).toHaveAccessibleDescription(/And 5,095 more\./);
    fireEvent.click(screen.getByRole('button', { name: 'Show the first 200 of 5,100 findings' }));
    const list = screen.getByRole('region', { name: 'The first 200 of 5,100 findings' });
    expect(list.querySelectorAll('li')).toHaveLength(200);
  });

  it('starts every question with the full list closed', async () => {
    approval = { ...first, findings: Array.from({ length: 7 }, (_, i) => `game/part${i}.rpy: Starts another program`), findings_count: 7 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    fireEvent.click(screen.getByRole('button', { name: 'Show all 7 findings' }));
    act(() => useLaunchStore.getState().dismiss());
    approval = { ...approval, token: 'def' };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[1]));
    expect(screen.getByRole('button', { name: 'Show all 7 findings' })).toHaveAttribute('aria-expanded', 'false');
    expect(screen.queryByRole('region', { name: 'All 7 findings' })).toBeNull();
  });

  it.each([
    ['Macintosh', true, true],
    ['Macintosh', false, false],
    ['Windows NT 10.0', true, false],
    ['X11; Linux x86_64', true, false],
  ])('on %s with the sandbox %s, names the open gap: %s', async (system, sandboxed, named) => {
    vi.spyOn(window.navigator, 'userAgent', 'get').mockReturnValue(system);
    await act(() => useLaunchStore.getState().openTitle({ ...MOCK_GAMES[0], sandboxed }));
    const gap = 'The game can ask macOS to open a web page or another installed app, which then runs outside the sandbox.';
    const said = screen.getByRole('alertdialog').textContent!.includes(gap);
    expect(said).toBe(named);
  });

  it('explains the problem and opens nothing when declined', async () => {
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(statusLine()).toHaveTextContent('Open this game for the first time?');
    expect(screen.getByText('game/evil.rpy:2: Runs a system command')).toBeInTheDocument();
    expect(screen.queryByRole('alert')).toBeNull();
    const decline = screen.getByRole('button', { name: 'Don’t open' });
    expect(decline).toHaveFocus();
    fireEvent.click(decline);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(launches()).toHaveLength(1);
  });

  it('keeps the chosen save slot when the reader opens it anyway', async () => {
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0], { slot: '1-1' }));
    fireEvent.click(screen.getByRole('button', { name: 'Open game' }));
    await waitFor(() => expect(launches()).toHaveLength(2));
    expect(launches()[1][1]).toEqual({ id: MOCK_GAMES[0].id, loadSlot: '1-1', approval: 'abc' });
  });

  it('says when approved files have changed, and never calls a game harmless', async () => {
    approval = { ...first, changed: true, findings: [], findings_count: 0 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(statusLine()).toHaveTextContent('This game’s files have changed');
    expect(screen.getByText(/playing with the sandbox off.*rewrite some of its own files.*Open it only if you know/)).toBeInTheDocument();
    expect(screen.getByText(/noticed nothing unusual. That doesn’t mean the game is harmless/)).toBeInTheDocument();
  });

  it('tells how much space a private copy takes before it is made', async () => {
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(screen.queryByText(/private copy/)).toBeNull();
    act(() => useLaunchStore.getState().dismiss());
    approval = { ...first, copy_bytes: 226 * 1024 * 1024 };
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(screen.getByText(/private copy.*up to 226 MB/)).toBeInTheDocument();
  });

  it('stops when the files can’t be checked', async () => {
    invoke.mockImplementation(async (command) => {
      if (command === 'launch_game') throw 'NEEDS_APPROVAL';
      if (command === 'get_launch_approval') throw 'disk error';
      return [] as any;
    });
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(statusLine()).toHaveTextContent('Couldn’t open');
    expect(screen.queryByRole('button', { name: 'Open game' })).toBeNull();
  });
});

describe('LaunchOverlay save questions', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  const launches = () =>
    invoke.mock.calls.filter(([command]) => command === 'launch_game').map(([, args]) => args);
  const id = MOCK_GAMES[0].id;
  let refuse: (args: any) => string | null;

  beforeEach(() => {
    act(() => useLaunchStore.getState().dismiss());
    invoke.mockReset();
    invoke.mockImplementation(async (command, args) => {
      if (command !== 'launch_game') return [] as any;
      const why = refuse(args);
      if (why) throw why;
      return { confirmed: false, message: 'stopped here' } as any;
    });
    render(<MemoryRouter><LaunchOverlay /></MemoryRouter>);
  });

  it('offers the game’s own load screen for a save the game would ask about', async () => {
    refuse = (args) => (args.loadSlot ? 'SAVE_NOT_TRUSTED' : null);
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0], { slot: '1-1' }));
    expect(statusLine()).toHaveTextContent('This save was made somewhere else');
    expect(screen.getByText(/load slot 1-1 from its own Load screen/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Don’t open' })).toHaveFocus();
    fireEvent.click(screen.getByRole('button', { name: 'Open the main menu' }));
    await waitFor(() => expect(launches()).toHaveLength(2));
    expect(launches()[1]).toEqual({ id, loadSlot: null, approval: null });
  });

  it('says that some saves may be missing, and why, and offers the main menu', async () => {
    refuse = (args) => (args.withoutSaves ? (args.loadSlot ? 'SAVE_NOT_TRUSTED' : null) : 'SAVES_LEFT_BEHIND: disk: full');
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0], { slot: '1-1' }));
    expect(statusLine()).toHaveTextContent('Some saves may be missing from the sandbox');
    expect(screen.queryByText(/as if you never played/)).not.toBeInTheDocument();
    expect(screen.getByText('disk: full')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(launches()).toHaveLength(2));
    expect(launches()[1]).toEqual({ id, loadSlot: '1-1', approval: null });

    // The slot may be one of those, or an older copy. The main menu shows what is there.
    fireEvent.click(await screen.findByRole('button', { name: 'Open the main menu' }));
    await waitFor(() => expect(launches()).toHaveLength(3));
    expect(launches()[2]).toEqual({ id, loadSlot: null, approval: null, withoutSaves: true });
  });
});

function Where() {
  const { pathname, hash, state } = useLocation();
  return <p data-testid="where">{`${pathname}${hash} ${JSON.stringify(state)}`}</p>;
}

describe('LaunchOverlay missing folder', () => {
  it('gives the reason at once and offers Replace install', async () => {
    act(() => useLaunchStore.getState().dismiss());
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (command) => {
      if (command === 'launch_game') throw 'GAME_MISSING';
      return [] as any;
    });
    render(<MemoryRouter><LaunchOverlay /><Where /></MemoryRouter>);
    const game = { ...MOCK_GAMES[0], engine: 'renpy' as const };
    await act(() => useLaunchStore.getState().openTitle(game));

    expect(screen.getByText(/can’t find this title’s folder/)).toBeInTheDocument();
    expect(screen.queryByText(/GAME_MISSING/)).toBeNull();
    // Another SDK can't help a game that isn't there.
    expect(screen.queryByText(/Ren’Py SDK/)).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Replace game files…' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByTestId('where')).toHaveTextContent(`/game/${game.id} {"replaceInstall":true}`);
  });

  it('says that a title has only saves, and how to add the game', async () => {
    act(() => useLaunchStore.getState().dismiss());
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (command) => {
      if (command === 'launch_game') throw 'NO_GAME_FILES';
      return [] as any;
    });
    render(<MemoryRouter><LaunchOverlay /><Where /></MemoryRouter>);
    const game = { ...MOCK_GAMES[0], engine: 'renpy' as const, missing_build: true, itch_url: null };
    await act(() => useLaunchStore.getState().openTitle(game, { slot: '1-1' }));

    expect(screen.getByRole('alertdialog')).toHaveTextContent('No game files yet');
    expect(screen.getByText(/add the game’s folder or ZIP/)).toBeInTheDocument();
    expect(screen.queryByText(/NO_GAME_FILES|Ren’Py SDK/)).toBeNull();
    expect(screen.queryByRole('button', { name: 'Retry' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Return to library' })).toHaveFocus();

    fireEvent.click(screen.getByRole('button', { name: 'Add game files…' }));
    expect(screen.getByTestId('where')).toHaveTextContent(`/game/${game.id} {"replaceInstall":true}`);
  });
});

describe('LaunchOverlay Ren’Py SDK', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  const game = { ...MOCK_GAMES[0], engine: 'renpy' as const, pinned_runtime: null };
  const sdk = (version: string) => ({ id: version, label: `Ren’Py ${version}`, path: `/sdks/${version}`, version });
  const launches = () => invoke.mock.calls.filter(([command]) => command === 'launch_game').map(([, args]) => args);
  const sdks = () => screen.getByRole('combobox', { name: 'Ren’Py SDK' });
  const retry = () => screen.getByRole('button', { name: 'Retry with this SDK' });
  /** What VNCove says when everything it started has ended again. */
  const CLOSED = 'The game closed right after it started. Try again. If it keeps closing, import it again from the original download.';
  let suited: { version: string | null; path: string | null; in_catalog: boolean; newer_than_registered?: string; download?: { version: string; approx_mb: number } };
  let installed: string[];
  let launch: (args: any) => unknown;

  beforeEach(() => {
    act(() => useLaunchStore.getState().dismiss());
    launch = () => { throw CLOSED; };
    installed = ['8.5.3', '7.8.3'];
    invoke.mockReset();
    invoke.mockImplementation(async (command, args) => {
      if (command === 'launch_game') return launch(args) as any;
      if (command === 'get_launch_approval') return { token: 'abc', changed: false, downloaded: false, copy_bytes: null, findings: [], findings_count: 0 } as any;
      if (command === 'suited_renpy_sdk') return suited as any;
      return (command === 'list_renpy_sdks' ? installed.map(sdk) : []) as any;
    });
    render(<MemoryRouter><LaunchOverlay /><Where /></MemoryRouter>);
  });

  it('starts from the one of the game’s own series, not the newest', async () => {
    suited = { version: '7.3.5', path: '/sdks/7.8.3', in_catalog: true };
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText(/made with Ren’Py 7\.3\.5/)).toBeInTheDocument();
    expect(sdks()).toHaveValue('/sdks/7.8.3');
  });

  it.each([
    [{ version: '9.1.0', path: null, in_catalog: true }, /made with Ren’Py 9\.1\.0.*none of your SDKs/],
    [{ version: null, path: null, in_catalog: false }, /can’t tell which version/],
  ])('picks none when none suits: %o', async (match, reason) => {
    suited = match;
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText(reason)).toBeInTheDocument();
    expect(sdks()).toHaveValue('');
    expect(retry()).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Download an SDK in Settings' })).toBeInTheDocument();
    fireEvent.change(sdks(), { target: { value: '/sdks/8.5.3' } });
    expect(retry()).toBeEnabled();
    fireEvent.click(screen.getByRole('button', { name: 'Download an SDK in Settings' }));
    expect(screen.getByTestId('where')).toHaveTextContent('/settings#settings-renpy-sdk');
  });

  describe('with an SDK to download', () => {
    const getIt = () => screen.findByRole('button', { name: 'Download Ren’Py 7.8.3 and open' });
    let finish: { ok: () => void; fail: (why: string) => void };
    let announced: Element[];

    beforeEach(async () => {
      installed = [];
      suited = { version: '7.3.5', path: null, in_catalog: true, download: { version: '7.8.3', approx_mb: 155 } };
      const answer = invoke.getMockImplementation()!;
      invoke.mockImplementation((command, args) => command === 'download_renpy_sdk'
        ? new Promise((ok, fail) => { finish = { ok: () => ok(sdk('7.8.3') as any), fail }; })
        : answer(command, args));
      await act(() => useLaunchStore.getState().openTitle(game, { slot: '1-1' }));
      const button = await getIt();
      announced = [...document.querySelectorAll('.launch-sdk-panel [role="status"]')];
      expect(announced.map((line) => line.textContent)).toEqual(['']);
      button.focus();
      fireEvent.click(button);
      expect(invoke).toHaveBeenCalledWith('download_renpy_sdk', { version: '7.8.3' });
    });

    it('keeps focus on the button and says that it is downloading', async () => {
      const button = screen.getByRole('button', { name: 'Downloading…' });
      expect(button).toHaveFocus();
      expect(button).toHaveAttribute('aria-disabled', 'true');
      expect(button).toBeEnabled();
      fireEvent.click(button);
      expect(invoke.mock.calls.filter(([command]) => command === 'download_renpy_sdk')).toHaveLength(1);
      // Only a line that was there before its text is read out.
      expect(announced[0].isConnected).toBe(true);
      expect(announced[0]).toHaveTextContent('Downloading Ren’Py 7.8.3…');
      await act(async () => finish.fail('Download failed: offline'));
      expect(await getIt()).toHaveFocus();
      expect(announced[0]).toBeEmptyDOMElement();
    });

    it('names it, and opens the game with it', async () => {
      expect(document.querySelector('.launch-sdk-copy')).toHaveTextContent('made with Ren’Py 7.3.5. VNCove can run it with Ren’Py 7.8.3, which it downloads from renpy.org (about 155 MB).');
      launch = () => new Promise(() => {});
      await act(async () => finish.ok());
      await waitFor(() => expect(launches()).toHaveLength(2));
      expect(launches()[1]).toMatchObject({ loadSlot: '1-1', runtime: '/sdks/7.8.3' });
    });

    it('opens nothing once the reader has left', async () => {
      act(() => useLaunchStore.getState().dismiss());
      await act(async () => finish.ok());
      expect(launches()).toHaveLength(1);
    });

    it.each([
      ['another game has failed', { ...game, id: 'other' }, false],
      ['the game is opening again', game, true],
    ])('opens nothing once %s', async (_, next, opens) => {
      if (opens) launch = () => new Promise(() => {});
      await act(async () => {
        useLaunchStore.getState().dismiss();
        const opening = useLaunchStore.getState().openTitle(next);
        if (!opens) await opening;
      });
      expect(useLaunchStore.getState().phase).toBe(opens ? 'starting' : 'failed');
      await act(async () => finish.ok());
      expect(launches()).toHaveLength(2);
      expect(useLaunchStore.getState().game?.id).toBe(next.id);
    });

    it('says why a download failed, and can try again', async () => {
      await act(async () => finish.fail('Download failed: offline'));
      expect(screen.getByRole('alert')).toHaveTextContent('Download failed: offline');
      expect(await getIt()).toBeEnabled();
    });
  });

  it.each([
    [[], 'This game was made with Ren’Py 6.99.14, and VNCove has no SDK for that version.'],
    [['8.5.3'], 'This game was made with Ren’Py 6.99.14, and VNCove has no SDK for that version. You can still try one of yours, but the game will probably not open.'],
  ])('offers no download when there is none for the version: %o', async (have, text) => {
    installed = have;
    suited = { version: '6.99.14', path: null, in_catalog: false };
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText(/no SDK for that version/)).toHaveTextContent(text, { normalizeWhitespace: true });
    expect(document.querySelector('.launch-sdk-copy')!.textContent).toBe(text);
    expect(screen.queryByRole('button', { name: /Download an SDK/ })).toBeNull();
    expect(screen.queryAllByRole('combobox')).toHaveLength(have.length);
  });

  it('says why an older SDK than last time isn’t picked', async () => {
    suited = { version: '7.4.2', path: null, in_catalog: true, newer_than_registered: '7.8.3' };
    installed = ['7.4.2'];
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText(/last played this game with Ren’Py 7\.8\.3, and an older version may not load its saves/)).toBeInTheDocument();
    expect(screen.queryByText(/none of your SDKs/)).toBeNull();
    expect(sdks()).toHaveValue('');
    expect(screen.getByRole('button', { name: 'Download an SDK in Settings' })).toBeInTheDocument();
  });

  it.each([
    'Close the game first.',
    'VNCove is still busy with this title. Try again in a moment.',
    'Couldn’t start /Games/Python Module/renpy.sh: Permission denied (os error 13)',
    'Couldn’t start /data/renpy_sdks/renpy-8.5.3-sdk/renpy.sh: Permission denied (os error 13)',
    'Couldn’t start /Games/Title/Title.exe: No such file or directory (os error 2)',
    'Couldn’t copy /Games/Title/lib/python3.9/codec.py: No space left on device (os error 28)',
    'Couldn’t find this app’s main program. Try importing the title again.',
    'Couldn’t confirm the title opened. Try Open again.',
    'VNCove needs bubblewrap for its sandbox.',
    'database is locked',
  ])('offers no SDK for an error that one can’t help with: %s', async (why) => {
    suited = { version: '7.3.5', path: '/sdks/7.8.3', in_catalog: true };
    launch = () => { throw why; };
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText('Couldn’t open')).toBeInTheDocument();
    expect(screen.queryByText(/Ren’Py 7\.3\.5/)).toBeNull();
    expect(screen.queryByRole('button', { name: /SDK/ })).toBeNull();
    expect(invoke.mock.calls.some(([command]) => command === 'suited_renpy_sdk')).toBe(false);
  });

  it.each([
    CLOSED,
    'This Windows game was made with Ren’Py 7.3.5. To open it on this Mac, download an SDK for Ren’Py 7 in Settings. Sandbox can stay on.',
    'This Windows game may open with a Ren’Py SDK, and Sandbox can stay on.',
    'You last played this Windows game with Ren’Py 7.8.3, and an older version may not load its saves.',
    'This title looks like a Windows build. Install Wine, Whisky, or CrossOver to run it on this Mac.',
    'Wine launch failed: Bad file descriptor (os error 9)',
    'This Ren\'Py title is a Mac build. Register a Windows Ren\'Py SDK in Settings → Ren’Py engine versions to run it natively on Windows.',
    'This Ren\'Py title has no Linux version for this computer. Install a Ren\'Py runtime in Settings → Ren’Py engine versions to play it.',
    'Couldn’t find a way to open this Ren\'Py title.',
    'Couldn’t find a Windows executable for this Ren\'Py title.',
    'Ren\'Py SDK not found or incomplete: /data/renpy_sdks/renpy-8.5.3-sdk',
    'This Ren\'Py runtime is incomplete. Install it again in Settings → Ren’Py engine versions.',
    'Couldn’t start /Games/Title/renpy: Bad CPU type in executable (os error 86)',
    'Couldn’t start /games/title/title.sh: Exec format error (os error 8)',
    'Couldn’t start C:\\Games\\Title\\Title.exe: %1 is not a valid Win32 application. (os error 193)',
  ])('offers an SDK where one can help: %s', async (why) => {
    suited = { version: '7.3.5', path: '/sdks/7.8.3', in_catalog: true };
    launch = () => { throw why; };
    await act(() => useLaunchStore.getState().openTitle(game));
    expect(await screen.findByText(/made with Ren’Py 7\.3\.5\. Choose an SDK/)).toBeInTheDocument();
    expect(retry()).toBeEnabled();
  });

  it('tries the SDK, also after a question, without pinning it', async () => {
    suited = { version: '7.3.5', path: '/sdks/7.8.3', in_catalog: true };
    await act(() => useLaunchStore.getState().openTitle(game, { slot: '1-1' }));
    await screen.findByText(/made with Ren’Py/);
    launch = (args) => { throw args.approval ? CLOSED : 'NEEDS_APPROVAL'; };
    await act(async () => { fireEvent.click(retry()); });
    fireEvent.click(await screen.findByRole('button', { name: 'Open game' }));
    await waitFor(() => expect(launches()).toHaveLength(3));
    expect(launches().slice(1)).toEqual([
      { id: game.id, loadSlot: '1-1', approval: null, runtime: '/sdks/7.8.3' },
      { id: game.id, loadSlot: '1-1', approval: 'abc', runtime: '/sdks/7.8.3' },
    ]);
    expect(await screen.findByText('Couldn’t open')).toBeInTheDocument();
    expect(invoke.mock.calls.some(([command]) => command === 'update_game')).toBe(false);
    await act(async () => { fireEvent.click(screen.getByRole('button', { name: 'Retry' })); });
    expect(launches()[3]).not.toHaveProperty('runtime');
  });
});

describe('LaunchOverlay reading today', () => {
  it('shows the time already saved today, also right after a restart', async () => {
    act(() => useLaunchStore.getState().dismiss());
    const now = new Date();
    const today = [now.getFullYear(), now.getMonth() + 1, now.getDate()].map((n) => String(n).padStart(2, '0')).join('-');
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(true);
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (command) => {
      if (command === 'launch_game') return { confirmed: true, soft_confirm: true, pid: 1, message: 'ok' } as any;
      if (command === 'get_daily_reading_stats') return [{ date: today, total_secs: 17 * 60 }] as any;
      return [] as any;
    });
    render(<MemoryRouter><LaunchOverlay /></MemoryRouter>);
    await act(() => useLaunchStore.getState().openTitle(MOCK_GAMES[0]));
    expect(await screen.findByText('17m')).toBeInTheDocument();
  });
});

describe('LaunchOverlay tips', () => {
  async function tipsSeen(engine: 'renpy' | 'godot') {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async () => ({ confirmed: true, soft_confirm: true }) as any);
    const random = vi.spyOn(Math, 'random');
    const view = render(<MemoryRouter><LaunchOverlay /></MemoryRouter>);
    const seen: string[] = [];
    for (let i = 0; i < 20; i += 1) {
      random.mockReturnValue(i / 20);
      act(() => useLaunchStore.getState().dismiss());
      await act(() => useLaunchStore.getState().openTitle({ ...MOCK_GAMES[0], engine }));
      seen.push(view.container.querySelector('.launch-tip')?.textContent ?? '');
    }
    random.mockRestore();
    view.unmount();
    return seen.join(' ');
  }

  it('keeps Ren’Py tips to Ren’Py titles', async () => {
    expect(await tipsSeen('renpy')).toMatch(/Ren’Py/);
    const other = await tipsSeen('godot');
    expect(other).not.toMatch(/Ren’Py/);
    expect(other).toMatch(/Save often/);
  });
});

describe('LaunchOverlay as a dialog', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  const launches = () => invoke.mock.calls.filter(([command]) => command === 'launch_game');
  const game = MOCK_GAMES[0];
  let launch: () => Promise<unknown>;

  beforeEach(() => {
    act(() => useLaunchStore.getState().dismiss());
    useLaunchStore.setState({ running: {} });
    invoke.mockReset();
    launch = () => Promise.reject('NEEDS_APPROVAL');
    invoke.mockImplementation(async (command) => {
      if (command === 'launch_game') return launch() as any;
      if (command === 'get_launch_approval') return { token: 'abc', changed: false, downloaded: false, copy_bytes: null, findings: [], findings_count: 0 } as any;
      return [] as any;
    });
    render(
      <MemoryRouter>
        <button type="button">Open</button>
        <button type="button">Elsewhere</button>
        <LaunchOverlay />
      </MemoryRouter>
    );
  });

  const opener = () => screen.getByRole('button', { name: 'Open' });
  const button = (name: string) => screen.getByRole('button', { name });
  const openFromButton = async (opts?: { slot?: string }) => {
    opener().focus();
    await act(() => useLaunchStore.getState().openTitle(game, opts));
  };
  const escape = () => fireEvent.keyDown(document.activeElement ?? document.body, { key: 'Escape' });
  const shown = () => document.querySelector('.launch-overlay');

  it('keeps Tab inside the approval question', async () => {
    await openFromButton();
    button('Open game').focus();
    fireEvent.keyDown(document.activeElement!, { key: 'Tab' });
    expect(button('Don’t open')).toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: 'Tab', shiftKey: true });
    expect(button('Open game')).toHaveFocus();
  });

  it('pulls focus back when something behind it takes it', async () => {
    await openFromButton();
    act(() => button('Elsewhere').focus());
    expect(button('Don’t open')).toHaveFocus();
  });

  it('declines on Escape, never approves, and returns to Open', async () => {
    await openFromButton();
    escape();
    expect(shown()).toBeNull();
    expect(launches()).toHaveLength(1);
    expect(opener()).toHaveFocus();
  });

  it('returns to Open after Don’t open', async () => {
    await openFromButton();
    fireEvent.click(button('Don’t open'));
    expect(opener()).toHaveFocus();
  });

  it('declines a question about saves on Escape', async () => {
    launch = () => Promise.reject('SAVE_NOT_TRUSTED');
    await openFromButton({ slot: '1-1' });
    escape();
    expect(shown()).toBeNull();
    expect(launches()).toHaveLength(1);
    expect(opener()).toHaveFocus();
  });

  it('moves to an error, gives the reason with the focused control, and closes on Escape', async () => {
    launch = () => Promise.reject('GAME_MISSING');
    await openFromButton();
    const dialog = screen.getByRole('alertdialog');
    const reason = /Couldn’t open.*can’t find this title’s folder/;
    // WebKit leaves a live region out of a description, so the line described here mustn't be one.
    expect(dialog.querySelector('#launch-status')).not.toHaveAttribute('role');
    expect(dialog).toHaveAccessibleDescription(reason);
    expect(button('Retry')).toHaveFocus();
    expect(button('Retry')).toHaveAccessibleDescription(reason);
    escape();
    expect(shown()).toBeNull();
    expect(opener()).toHaveFocus();
  });

  it('names the dialog with Opening…, so that it is heard as an approved title opens', async () => {
    launch = () => new Promise(() => {});
    opener().focus();
    await act(async () => { void useLaunchStore.getState().openTitle(game); });
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveFocus();
    // What a live region gets now is lost: the screen reader is busy announcing the dialog.
    expect(dialog).toHaveAccessibleName(`${game.title} Opening…`);
    expect(screen.getByRole('status')).toBeEmptyDOMElement();
  });

  it('announces what follows through a region that stays, inside the dialog', async () => {
    await openFromButton();
    const live = screen.getByRole('status');
    expect(live).toBeEmptyDOMElement();
    launch = () => new Promise(() => {});
    await act(async () => { fireEvent.click(button('Open game')); });
    expect(screen.getByRole('dialog')).toHaveAccessibleName(`${game.title} Opening…`);
    act(() => useLaunchStore.setState({ phase: 'confirming' }));
    // A region that appears with its text already in it isn't announced.
    expect(screen.getByRole('status')).toBe(live);
    expect(screen.getByRole('dialog')).toContainElement(live);
    expect(live).toHaveTextContent('Almost there…');
    expect(screen.getByRole('dialog')).toHaveAccessibleName(game.title);
  });

  it('gives an error once, through the dialog, not as an alert too', async () => {
    launch = () => Promise.reject('it broke');
    await openFromButton();
    expect(screen.getByRole('alertdialog')).toHaveAccessibleDescription(/Couldn’t open.*Open Details to see the error/);
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByText('it broke')).toBeNull();
  });

  const unopened = 'The sandbox couldn’t start, so this title wasn’t opened. ';
  it.each([
    `${unopened}This system doesn’t let Bubblewrap create a sandbox (user namespaces are restricted). See “Sandbox on Linux” in VNCove’s documentation. Details: bwrap: setting up uid map: Permission denied`,
    `${unopened}On Linux the sandbox needs Bubblewrap. Install the “bubblewrap” package, then try again.`,
    `${unopened}Bubblewrap stopped before the sandbox was ready. bwrap: Can't mount proc`,
    'This title can’t be sandboxed because its files are loose in “/home/reader/Downloads”, together with other things. Move the game into a folder of its own and relink it.',
  ])('says why the sandbox stopped it, and offers no SDK: %s', async (reason) => {
    launch = () => Promise.reject(reason);
    await openFromButton();
    const dialog = screen.getByRole('alertdialog');
    expect(dialog.querySelector('.launch-error')).toHaveTextContent(reason);
    expect(dialog).toHaveAccessibleDescription(expect.stringContaining(reason));
    expect(screen.queryByText(/SDK/)).toBeNull();
  });

  it.each([
    'This Windows game needs Wine, and VNCove can’t sandbox Wine. It would run with full access to your files. Turn Sandbox off for this title only if you trust where it came from.',
    'This Windows game may open with a Ren’Py SDK, and Sandbox can stay on. VNCove can’t tell which version it needs, so try one for Ren’Py 8, then one for Ren’Py 7. If neither works, it needs Wine, and VNCove can’t sandbox Wine. It would run with full access to your files. Turn Sandbox off for this title only if you trust where it came from.',
  ])('says why a game that needs Wine wasn’t opened, and still offers an SDK, which avoids Wine: %s', async (reason) => {
    launch = () => Promise.reject(reason);
    await openFromButton();
    expect(screen.getByRole('alertdialog').querySelector('.launch-error')).toHaveTextContent(reason);
    expect(await screen.findByRole('button', { name: 'Download an SDK in Settings' })).toBeInTheDocument();
  });

  it('lets Help open over it: Escape and Tab stay with Help, and focus comes back', async () => {
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
    HTMLDialogElement.prototype.close = function () { this.open = false; };
    render(<AppHelpModal />);
    await openFromButton();
    act(() => useUiPrefsStore.getState().openHelpModal());
    const help = screen.getByRole('dialog', { name: /Help/ });
    expect(button('Close help')).toHaveFocus();

    fireEvent.keyDown(document.activeElement!, { key: 'Tab', shiftKey: true });
    expect(help).toContainElement(document.activeElement as HTMLElement);
    expect(button('Close help')).not.toHaveFocus();
    fireEvent.keyDown(document.activeElement!, { key: 'Tab' });
    expect(button('Close help')).toHaveFocus();

    escape();
    expect(screen.queryByRole('dialog', { name: /Help/ })).toBeNull();
    expect(useLaunchStore.getState().phase).toBe('approval');
    expect(launches()).toHaveLength(1);
    expect(button('Don’t open')).toHaveFocus();

    escape();
    expect(shown()).toBeNull();
    expect(opener()).toHaveFocus();
  });

  it('ignores Escape while a title is opening or running', async () => {
    let started!: (value: unknown) => void;
    launch = () => new Promise((resolve) => { started = resolve; });
    opener().focus();
    let opening!: Promise<void>;
    await act(async () => { opening = useLaunchStore.getState().openTitle(game); });
    expect(screen.getByRole('dialog')).toHaveFocus();
    escape();
    expect(useLaunchStore.getState().phase).toBe('starting');

    await act(async () => {
      started({ confirmed: true, soft_confirm: true, pid: 1, message: 'Still loading' });
      await opening;
    });
    escape();
    expect(useLaunchStore.getState().phase).toBe('ready');
    expect(useLaunchStore.getState().running[game.id]).toBeDefined();

    // The title quitting takes the screen away, and focus goes back.
    act(() => useLaunchStore.getState().markExited(game.id));
    expect(shown()).toBeNull();
    expect(opener()).toHaveFocus();
  });

  it('remembers Open across a question that is answered and then fails', async () => {
    await openFromButton();
    launch = () => Promise.reject('it broke');
    await act(async () => { fireEvent.click(button('Open game')); });
    await waitFor(() => expect(button('Retry')).toHaveFocus());
    escape();
    expect(opener()).toHaveFocus();
  });
});

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import * as tauriHook from '../hooks/useTauri';
import { MOCK_GAMES } from '../data/mockData';
import { GameCharacter, GameRoute } from '../types';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { capsForEngine } from '../utils/engine';
import { CharactersPanel, parseScanNotes } from './CharactersPanel';

function makeChar(over: Partial<GameCharacter>): GameCharacter {
  return {
    id: 'c',
    game_id: '1',
    vndb_id: null,
    name: 'Someone',
    original_name: null,
    role: 'main',
    voice_actor: null,
    description: null,
    image_url: null,
    blood_type: null,
    height: null,
    spoiler_level: 0,
    notes: null,
    sort_order: 0,
    aliases: null,
    revealed_name: null,
    is_met: false,
    user_notes: null,
    ...over,
  };
}

const scanned: GameCharacter[] = [
  makeChar({ id: '1-local-hero', name: 'Hero', role: 'protagonist', is_met: true, notes: "Lines: 900 | Ren'Py var: mc" }),
  makeChar({
    id: '1-local-friend',
    name: 'Friend',
    is_met: true,
    notes: "Lines: 1200 | Ren'Py var: f | Color: #224466",
    image_url: 'composite:/g/images/Friend/torso.webp|/g/images/Friend/coat.webp|/g/images/Friend/face.webp',
  }),
  makeChar({ id: '1-local-rival', name: 'Rival', notes: "Lines: 40 | Ren'Py var: r" }),
];

describe('CharactersPanel', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    useUiPrefsStore.setState({ spoilerAccess: { story: true } });
  });

  function setup(initial: GameCharacter[], game = { ...MOCK_GAMES[0], vndb_id: null }, metOnly = false) {
    let current = initial;
    const onChange = vi.fn((next: GameCharacter[]) => {
      current = next;
      view.rerender(panel());
    });
    const panel = () => (
      <CharactersPanel
        game={game}
        metOnly={metOnly}
        hasLiveSaves={false}
        caps={capsForEngine('renpy')}
        characters={current}
        loading={false}
        routes={[]}
        onCharactersChange={onChange}
        onToggleRouteStatus={() => {}}
        onGoToOverview={() => {}}
      />
    );
    const view = render(panel());
    return { onChange, unmount: view.unmount };
  }

  it('gives no number of characters to remove while some are hidden', () => {
    const confirm = vi.spyOn(window, 'confirm').mockReturnValue(false);
    const cast = scanned.map((c) => ({ ...c, user_notes: 'Mine' }));
    const ask = (metOnly: boolean, met = false) => {
      const view = setup(met ? cast.map((c) => ({ ...c, is_met: true })) : cast, undefined, metOnly);
      fireEvent.click(screen.getByText('Remove all characters…'));
      view.unmount();
      return String(confirm.mock.lastCall?.[0]);
    };
    // By the reader's spoiler settings, and by the page's own filter.
    for (const metOnly of [true, false]) {
      const text = ask(metOnly);
      expect(text).toContain('remove all characters from');
      expect(text).toContain('Your notes on them will be deleted.');
      expect(text.replace(MOCK_GAMES[0].title, '')).not.toMatch(/\d/);
    }
    const all = ask(true, true);
    expect(all).toContain('remove all 3 characters from');
    expect(all).toContain('Your notes on 3 characters will be deleted.');
  });

  it('keeps unverified cast private even after a previous opt-out and scopes peeks to this visit', () => {
    useUiPrefsStore.setState({ spoilerAccess: { covers: true, cast: true } });
    localStorage.setItem('vncove.cast.progression.1', '0');
    localStorage.setItem('vncove.cast.spoilers.1', '2');
    const cast = [makeChar({ name: 'Future', vndb_id: 'c1', role: 'protagonist',
      description: 'Secret biography', revealed_name: 'Secret identity' })];
    const view = setup(cast, undefined, true);
    expect(screen.getByText(/No saves found/)).toBeInTheDocument();
    expect(screen.queryByText('Future')).toBeNull();
    fireEvent.click(screen.getByText('Show unmet characters for now'));
    expect(screen.getByText('Future')).toBeInTheDocument();
    expect(document.body.innerHTML).not.toContain('Secret');
    fireEvent.click(screen.getByText('Hide unmet characters'));
    expect(screen.queryByText('Future')).toBeNull();
    fireEvent.click(screen.getByText('Show unmet characters for now'));
    view.unmount();
    setup(cast, undefined, true);
    expect(screen.queryByText('Future')).toBeNull();
    expect(localStorage.getItem('vncove.cast.progression.1')).toBe('0');
  });

  it('keeps hidden cards local to one game across rescans and restores without editing the cast', () => {
    const first = setup(scanned);
    fireEvent.click(screen.getByRole('button', { name: 'Hide Friend from Characters' }));
    expect(screen.queryByText('Friend')).toBeNull();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(first.onChange).not.toHaveBeenCalled();
    first.unmount();

    const other = setup(scanned, { ...MOCK_GAMES[1], vndb_id: null });
    expect(screen.getByText('Friend')).toBeInTheDocument();
    other.unmount();

    const refreshed = setup(scanned.map(c => ({ ...c })));
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'Friend' } });
    expect(screen.queryByText('Friend')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Hidden (1)' }));
    expect(screen.queryByText('Rival')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Unhide Friend' }));
    expect(screen.getByRole('button', { name: 'Met Friend' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByText('Back to cast')).toBeNull();
    expect(refreshed.onChange).not.toHaveBeenCalled();
  });

  it('keeps unmet names private inside Hidden and keeps manual hides when revealing unmet names', () => {
    const game = MOCK_GAMES[0];
    localStorage.setItem(`vncove.cast.hidden.${game.id}`, JSON.stringify([scanned[2].id]));
    setup(scanned);
    fireEvent.click(screen.getByText('Hidden (1)'));
    expect(screen.queryByText('Rival')).toBeNull();
    fireEvent.click(screen.getByText('Show unmet characters for now'));
    expect(screen.getByText('Rival')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Back to cast'));
    expect(screen.queryByText('Rival')).toBeNull();
  });

  it('can hide the entire cast from details and bring it back', () => {
    setup([scanned[0]]);
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByRole('button', { name: 'Hide character' }));
    expect(screen.getByText('All characters are hidden')).toBeInTheDocument();
    fireEvent.click(screen.getByText('Hidden (1)'));
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByRole('button', { name: 'Unhide' }));
    expect(screen.getByText('Hero')).toBeInTheDocument();
    expect(screen.queryByText('Hidden (1)')).toBeNull();
  });

  it('shows native scan progress and clears it when the cast arrives', async () => {
    let finish!: (rows: GameCharacter[]) => void;
    const pending = new Promise<GameCharacter[]>(resolve => { finish = resolve; });
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockReturnValue(pending);
    setup([]);
    fireEvent.click(screen.getByRole('button', { name: /scan game files/i }));
    expect(screen.getByRole('progressbar')).not.toHaveAttribute('value');
    const channel = invoke.mock.calls.find(([cmd]) => cmd === 'scan_game_characters')![1]!.onProgress;
    act(() => channel.onmessage(['Matching portraits', 12, 121]));
    expect(screen.getByRole('progressbar', { name: 'Matching portraits' })).toHaveAttribute('value', '12');
    expect(screen.getByText(/12 of 121/)).toBeInTheDocument();
    await act(async () => finish(scanned));
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  it('keeps the cast concealed when saves have no recognized speakers', () => {
    setup([makeChar({ name: 'Future speaker', notes: 'Progress: Save dialogue' })]);
    expect(screen.queryByText('Future speaker')).toBeNull();
    expect(screen.getByText('1 unmet character hidden')).toBeInTheDocument();
  });

  it('parses the facts a script scan stores in notes', () => {
    expect(parseScanNotes("Lines: 42 | Ren'Py var: e | Color: #c8ffc8")).toEqual({
      lines: 42,
      varName: 'e',
      color: '#c8ffc8',
    });
    expect(parseScanNotes('Primary heroine route.')).toEqual({ lines: 0 });
    // A colour value is used in inline styles; anything that isn't a hex colour is ignored.
    expect(parseScanNotes('Color: red; background: url(x)').color).toBeUndefined();
  });

  it('offers a game-file scan when there is no cast, and shows what it finds', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string) => {
      if (cmd === 'scan_game_characters') return scanned as never;
      return undefined as never;
    });
    setup([]);

    // Offered once, as the empty state's main action.
    fireEvent.click(screen.getAllByRole('button', { name: /scan game files/i })[0]);

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('scan_game_characters', { gameId: '1', onProgress: expect.anything() });
      expect(screen.getByText('Friend')).toBeInTheDocument();
    });

    // The portrait is composited on a single canvas.
    const composite = screen.getByRole('img', { name: 'Friend' });
    expect(composite.querySelector('canvas')).toBeInTheDocument();
    expect(screen.getByText(/1,200 lines/)).toBeInTheDocument();

    // The scan found save progress, so unmet characters start hidden.
    expect(screen.getByText('1 unmet character hidden')).toBeInTheDocument();
    expect(screen.queryByText('Rival')).not.toBeInTheDocument();
  });

  it('protects a scanned cast before the first save and honors the show-all preference', () => {
    const cast = [makeChar({ id: '1-local-b', name: 'Bryn', notes: "Ren'Py var: b" })];
    const view = setup(cast);
    expect(screen.queryByText('Bryn')).toBeNull();
    expect(screen.getByText('1 unmet character hidden')).toBeInTheDocument();
    view.unmount();
    localStorage.setItem('vncove.cast.progression.1', '0');
    setup(cast);
    expect(screen.getByText('Bryn')).toBeInTheDocument();
  });

  it('does not hide the whole cast when nothing tracks who has been met', () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    setup([
      makeChar({ id: 'v1', vndb_id: 'c1', name: 'Hero', role: 'protagonist' }),
      makeChar({ id: 'v2', vndb_id: 'c2', name: 'Aria Vance', role: 'primary' }),
      makeChar({ id: 'v3', vndb_id: 'c3', name: 'Lyra' }),
    ]);

    expect(screen.getByText('Aria Vance')).toBeInTheDocument();
    expect(screen.getByText('Lyra')).toBeInTheDocument();
    expect(screen.queryByText('1 unmet character hidden')).not.toBeInTheDocument();
  });

  it('marks a hidden character as met and keeps hidden names out of search', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    setup(scanned);

    // Searching for a hidden character's name must not reveal that they exist.
    fireEvent.change(screen.getByRole('searchbox', { name: /filter cast/i }), { target: { value: 'Rival' } });
    expect(screen.getByText('No characters match')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /clear filters/i }));

    fireEvent.click(screen.getByRole('button', { name: /show unmet characters/i }));
    fireEvent.click(screen.getByRole('button', { name: 'Met Rival' }));

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('toggle_character_met', { id: '1-local-rival', isMet: true });
      expect(screen.getByText('Rival')).toBeInTheDocument();
    });
  });

  it('keeps custom descriptions while dropping repeated scan facts', () => {
    setup([
      { ...scanned[0], description: 'Protagonist and viewpoint character in the story (900 spoken lines).' },
      { ...scanned[1], description: 'Keeper of the map room.' },
    ]);
    expect(screen.queryByText(/viewpoint character/)).not.toBeInTheDocument();
    expect(screen.getByText('Keeper of the map room.')).toBeInTheDocument();
  });

  it('groups hidden characters and lets readers browse without marking anyone met', () => {
    const cast = [...scanned, makeChar({ id: 'other', name: 'Other' })];
    const { onChange, unmount } = setup(cast);
    expect(screen.getByText('2 unmet characters hidden')).toBeInTheDocument();
    expect(screen.queryByText('Other')).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /show unmet characters/i }));
    expect(screen.getByText('Other')).toBeInTheDocument();
    unmount();
    setup(cast);
    expect(screen.getByText('2 unmet characters hidden')).toBeInTheDocument();
    expect(onChange).not.toHaveBeenCalled();
  });

  it('hides and restores a mismatched portrait without editing the cast', () => {
    const { onChange, unmount } = setup(scanned);
    fireEvent.click(screen.getByText('Friend'));
    fireEvent.click(screen.getByRole('button', { name: 'Hide portrait' }));
    unmount();
    setup(scanned);
    fireEvent.click(screen.getByText('Friend'));
    expect(screen.queryByRole('img', { name: 'Friend' })).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Show portrait' }));
    expect(screen.getAllByRole('img', { name: 'Friend' }).length).toBeGreaterThan(0);
    expect(onChange).not.toHaveBeenCalled();
  });

  it('chooses a gallery portrait, keeps notes and the override across rescans, and resets it', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd) => {
      if (cmd === 'list_game_art') return [
        { path: '/art/hero.png', name: 'Hero.png', folder: 'portraits', character_id: scanned[0].id },
        { path: '/art/other.png', name: 'Alternate.png', folder: 'portraits', is_favorite: true },
        { path: '/art/rival.png', name: 'Rival.png', folder: 'portraits', character_id: scanned[2].id },
        { path: '/art/finale.png', name: 'Finale.png', folder: 'ending', spoiler_level: 0 },
      ] as never;
      if (cmd === 'scan_game_characters') return scanned as never;
      return null as never;
    });
    const { unmount } = setup(scanned);
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.change(screen.getByLabelText('Your notes'), { target: { value: 'Draft' } });
    fireEvent.click(screen.getByText('Choose portrait'));
    expect(await screen.findByTitle('Hero.png')).toBeInTheDocument();
    expect(screen.queryByTitle('Rival.png')).not.toBeInTheDocument();
    expect(screen.queryByTitle('Finale.png')).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Gallery filter'), { target: { value: 'favorites' } });
    expect(screen.queryByTitle('Hero.png')).not.toBeInTheDocument();
    fireEvent.click(screen.getByTitle('Alternate.png'));
    fireEvent.click(screen.getByText('Use portrait'));
    expect(screen.getByLabelText('Your notes')).toHaveValue('Draft');
    fireEvent.keyDown(document, { key: 'Escape' });
    await waitFor(() => expect(invoke).toHaveBeenCalledWith('update_character_notes', { id: scanned[0].id, userNotes: 'Draft' }));
    fireEvent.click(screen.getByText('Rescan game files'));
    await waitFor(() => expect(screen.getByText('Rescan game files')).toBeEnabled());
    unmount();
    setup(scanned);
    expect(screen.getByRole('img', { name: 'Hero' })).toBeInTheDocument();
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByText('Use automatic portrait'));
    expect(screen.queryByRole('img', { name: 'Hero' })).not.toBeInTheDocument();
  });

  it('conceals a chosen ending image when the spoiler level is lowered', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async cmd =>
      (cmd === 'list_game_art' ? [{ name: 'Finale.png', path: '/art/finale.png', category: 'event' }] : null) as never);
    setup(scanned);
    const level = screen.getByLabelText('Spoiler visibility');
    fireEvent.change(level, { target: { value: '2' } });
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByText('Choose portrait'));
    fireEvent.click(await screen.findByTitle('Finale.png'));
    fireEvent.click(screen.getByText('Use portrait'));
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(screen.getByRole('img', { name: 'Hero' })).toBeInTheDocument();
    fireEvent.change(level, { target: { value: '0' } });
    expect(screen.queryByRole('img', { name: 'Hero' })).not.toBeInTheDocument();
    fireEvent.change(level, { target: { value: '2' } });
    expect(screen.getByRole('img', { name: 'Hero' })).toBeInTheDocument();
  });

  it('prioritizes name folders over menu images and conceals unmet folders without database links', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async cmd => (cmd === 'list_game_art' ? [
      { name: 'frame.png', folder: 'gui', path: '/gui/frame.png' },
      { name: 'normal.webp', folder: 'images/rival', path: '/images/rival/normal.webp' },
      { name: 'smile.webp', folder: 'images/hero', path: '/images/hero/smile.webp' },
    ] : null) as never);
    setup(scanned);
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByText('Choose portrait'));
    const smile = await screen.findByTitle('smile.webp');
    expect(smile.parentElement?.firstElementChild).toBe(smile);
    expect(screen.queryByTitle('normal.webp')).not.toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Gallery filter'), { target: { value: 'matched' } });
    expect(screen.getByTitle('smile.webp')).toBeInTheDocument();
    expect(screen.queryByTitle('frame.png')).not.toBeInTheDocument();
  });

  it('offers extraction for empty galleries and cancels without changing the portrait', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd) =>
      (cmd === 'extract_game_art' ? [{ name: 'New.png', path: '/art/new.png' }] : []) as never);
    setup(scanned);
    fireEvent.click(screen.getByText('Hero'));
    fireEvent.click(screen.getByText('Choose portrait'));
    fireEvent.click(await screen.findByText('Extract game art'));
    fireEvent.click(await screen.findByTitle('New.png'));
    expect(invoke).toHaveBeenCalledWith('extract_game_art', { gameId: '1' });
    fireEvent.click(screen.getByText('Cancel'));
    expect(screen.getByText('Choose portrait')).toBeInTheDocument();
    expect(screen.queryByText('Use automatic portrait')).not.toBeInTheDocument();
  });

  it('keeps the crop centered during zoom, saves it per image, and supports cancel and reset', async () => {
    vi.stubGlobal('IntersectionObserver', undefined);
    vi.stubGlobal('Image', class {
      naturalWidth = 600;
      naturalHeight = 800;
      onload?: () => void;
      set src(_value: string) { queueMicrotask(() => this.onload?.()); }
    });
    const context = vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue({
      clearRect: vi.fn(), drawImage: vi.fn(),
    } as unknown as CanvasRenderingContext2D);
    try {
      const hero = { ...scanned[0], image_url: '/art/hero.png' };
      const { unmount } = setup([hero]);
      const open = async () => {
        fireEvent.click(screen.getByText('Crop & position'));
        await waitFor(() => expect(screen.getByText('Save crop')).toBeEnabled());
      };
      fireEvent.click(screen.getByText('Hero'));
      fireEvent.change(screen.getByLabelText('Your notes'), { target: { value: 'Draft' } });
      await open();
      fireEvent.change(screen.getByLabelText('Horizontal position'), { target: { value: '0.1' } });
      fireEvent.change(screen.getByLabelText('Vertical position'), { target: { value: '-0.2' } });
      fireEvent.change(screen.getByLabelText('Zoom'), { target: { value: '2' } });
      expect(screen.getByLabelText('Horizontal position')).toHaveValue('0.2');
      expect(screen.getByLabelText('Vertical position')).toHaveValue('-0.4');
      fireEvent.click(screen.getByText('Save crop'));
      expect(screen.getByLabelText('Your notes')).toHaveValue('Draft');
      const transforms = document.querySelectorAll('.portrait-transform');
      expect(transforms).toHaveLength(2);
      transforms.forEach(el => expect(el).toHaveStyle({ transform: 'translate(20%, -40%) scale(2)' }));
      unmount();
      const other = setup([{ ...hero, image_url: '/art/replacement.png' }]);
      expect(document.querySelector('.portrait-transform')).toBeNull();
      other.unmount();
      setup([hero]);
      fireEvent.click(screen.getByText('Hero'));
      await open();
      expect(screen.getByLabelText('Zoom')).toHaveValue('2');
      fireEvent.click(screen.getByText('Fit whole image'));
      expect(screen.getByLabelText('Zoom')).toHaveValue('1');
      fireEvent.click(screen.getByText('Cancel'));
      await open();
      expect(screen.getByLabelText('Zoom')).toHaveValue('2');
      fireEvent.click(screen.getByText('Remove crop'));
      expect(document.querySelector('.portrait-transform')).toBeNull();
    } finally {
      context.mockRestore();
      vi.unstubAllGlobals();
    }
  });

  it('loads layers in order and falls back to initials when a composite loses its face', async () => {
    const layers: HTMLImageElement[] = [];
    vi.stubGlobal('IntersectionObserver', undefined);
    vi.stubGlobal('Image', class {
      constructor() {
        const img = document.createElement('img');
        layers.push(img);
        return img;
      }
    });
    try {
      setup(scanned);
      expect(layers.map((img) => img.getAttribute('src'))).toEqual([
        '/g/images/Friend/torso.webp', '/g/images/Friend/coat.webp', '/g/images/Friend/face.webp',
      ]);
      fireEvent.load(layers[0]);
      fireEvent.load(layers[1]);
      fireEvent.error(layers[2]);
      expect(await screen.findByText('F')).toBeInTheDocument();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('saves a notes draft when the dossier is closed without pressing Save', async () => {
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    setup(scanned);

    // Clicking the card body opens the dossier too.
    fireEvent.click(screen.getByText('Friend'));
    const notes = await screen.findByRole('textbox', { name: 'Your notes' });
    fireEvent.change(notes, { target: { value: 'Knows more than she says' } });
    fireEvent.keyDown(document, { key: 'Escape' });

    await waitFor(() => {
      expect(invoke).toHaveBeenCalledWith('update_character_notes', {
        id: '1-local-friend',
        userNotes: 'Knows more than she says',
      });
    });
  });

  it('keeps source notes behind the spoiler setting and remembers the level', async () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    setup([makeChar({ id: 'v3', vndb_id: 'c3', name: 'Lyra', notes: 'Reveals true origin in late game.' })]);

    fireEvent.click(screen.getByRole('button', { name: /view details & notes for lyra/i }));
    expect(await screen.findByText('Source note')).toBeInTheDocument();
    expect(screen.queryByText('Reveals true origin in late game.')).not.toBeInTheDocument();

    fireEvent.keyDown(document, { key: 'Escape' });
    fireEvent.change(screen.getByLabelText('Spoiler visibility'), { target: { value: '1' } });
    fireEvent.click(screen.getByText('Lyra'));
    expect(screen.getByText('Reveals true origin in late game.')).toBeInTheDocument();
    expect(localStorage.getItem('vncove.cast.spoilers.1')).toBe('1');
  });

  it('uses singular wording for a single line of dialogue', () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    setup([makeChar({ id: 'one', name: 'Extra', notes: "Lines: 1 | Ren'Py var: x" })]);
    expect(screen.getByText(/^\s*1 line\s*$/)).toBeInTheDocument();
  });

  it('keeps routes the Routes tab hides out of the dossier', () => {
    vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue(undefined as never);
    const route = (over: Partial<GameRoute>): GameRoute => ({
      id: 'r',
      game_id: '1',
      character_id: 'v2',
      route_name: 'Secret',
      ending_type: 'other',
      status: 'unlocked',
      sort_order: 0,
      ...over,
    });
    render(
      <CharactersPanel
        game={{ ...MOCK_GAMES[0], vndb_id: null }}
        caps={capsForEngine('renpy')}
        characters={[makeChar({ id: 'v2', name: 'Aria Vance', role: 'primary', is_met: true })]}
        loading={false}
        routes={[
          route({ id: 'a', route_name: 'Aria route' }),
          route({ id: 'b', route_name: 'Aria: the twist', ending_type: 'true', is_spoiler: true }),
          route({ id: 'c', route_name: 'Aria: done twist', is_spoiler: true, status: 'completed' }),
        ]}
        onCharactersChange={() => {}}
        onToggleRouteStatus={() => {}}
        onGoToOverview={() => {}}
        routeSpoilerPolicy="marked"
      />
    );

    expect(screen.getByText('1/3 reached')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /view details & notes for aria vance/i }));
    expect(screen.getByText('Aria route')).toBeInTheDocument();
    expect(screen.getByText('Aria: done twist')).toBeInTheDocument();
    expect(screen.queryByText('Aria: the twist')).not.toBeInTheDocument();
    expect(screen.getByText('Hidden route')).toBeInTheDocument();
    // A route with no specific kind gets no "OTHER" badge, and a hidden one shows no kind.
    expect(screen.queryByText(/^other$/i)).not.toBeInTheDocument();
    expect(screen.queryByText('True ending')).not.toBeInTheDocument();
  });

  it('shows hidden details in the editor on request, keeps them when untouched, and returns to the profile', async () => {
    useUiPrefsStore.setState({ spoilerAccess: { cast: true } });
    const invoke = vi.spyOn(tauriHook, 'safeInvoke').mockResolvedValue([] as never);
    setup([makeChar({ id: 'a', name: 'Friend', is_met: true, aliases: 'Pal', description: 'Keeps a secret' })]);
    const edit = () => fireEvent.click(screen.getByRole('button', { name: 'Edit details' }));
    const saved = () => (invoke.mock.calls.filter(([cmd]) => cmd === 'upsert_game_character').slice(-1)[0][1] as any).character;
    fireEvent.click(screen.getByText('Friend'));
    edit();
    expect(screen.getByLabelText(/Also known as/)).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await screen.findByRole('dialog', { name: 'Friend' });
    expect(saved()).toMatchObject({ aliases: 'Pal', description: 'Keeps a secret' });

    edit();
    fireEvent.click(screen.getByRole('button', { name: 'Show hidden details' }));
    expect(screen.getByLabelText(/Also known as/)).toHaveValue('Pal');
    fireEvent.change(screen.getByLabelText('Description'), { target: { value: 'Changed' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save changes' }));
    await screen.findByRole('dialog', { name: 'Friend' });
    expect(saved()).toMatchObject({ aliases: 'Pal', description: 'Changed' });
  });
});

import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { within, render, screen, fireEvent, waitFor } from '@testing-library/react';
import { describe, it, expect, vi, beforeEach } from 'vitest';
import { MemoryRouter, Route, Routes } from 'react-router-dom';
import { ArtShelf } from './ArtShelf';
import * as tauriHook from '../hooks/useTauri';
import { Game, GameCharacter, GalleryImage } from '../types';

const mockGame: Game = {
  id: 'game-123',
  title: 'Kettle;Teapot',
  path: '/path/to/kettleteapot',
  engine: 'renpy',
  status: 'reading',
  dev_status: 'completed',
  date_added: '2026-01-01',
  play_time_secs: 7200,
  sandboxed: false,
  managed_install: false,
  block_network: false,
  override_annoyances: false,
  a11y_tts: false,
  a11y_fonts: false,
  a11y_translate: false,
  auto_extract_art: true,
  auto_extract_music: false,
  cover_image: null,
  vndb_id: null,
  rating: null,
  notes: null,
  last_played: null,
  version: null,
  itch_url: null,
  patreon_url: null,
  vndb_rating: null,
  vndb_description: null,
  developer: null,
  publishers: null,
  vndb_length: null,
  vndb_relations: null,
  pinned_runtime: null,
  last_update_check_at: null,
  tweaks: null,
  keep_old_versions: 'ask',
  route_tracking_mode: null,
  tags: [],
};

const mockCharacters: GameCharacter[] = [
  {
    id: 'char-ambrose',
    game_id: 'game-123',
    name: 'Ambrose Quill',
    role: 'protagonist',
    spoiler_level: 0,
    sort_order: 1,
    is_met: true,
    aliases: 'Night Owl,Quill',
  },
  {
    id: 'char-marisol',
    game_id: 'game-123',
    name: 'Odette Marisol',
    role: 'main',
    spoiler_level: 0,
    sort_order: 2,
    is_met: true,
    aliases: 'Archivist,Assistant',
  },
];

const mockArtImages: GalleryImage[] = [
  {
    id: 'art-1',
    game_id: 'game-123',
    path: '/path/to/images/bg/kitchen.png',
    name: 'kitchen.png',
    folder: 'images/bg',
    category: 'bg',
    spoiler_level: 0,
    is_favorite: false,
    width: 1920,
    height: 1080,
    file_size_bytes: 1200000,
  },
  {
    id: 'art-2',
    game_id: 'game-123',
    path: '/path/to/images/cg/true_ending_reunion.png',
    name: 'true_ending_reunion.png',
    folder: 'images/cg',
    category: 'cg',
    character_id: 'char-marisol',
    character_name: 'Odette Marisol',
    spoiler_level: 2,
    is_favorite: true,
    width: 1920,
    height: 1080,
    file_size_bytes: 2500000,
    user_notes: 'They meet again at the harbor',
  },
  {
    id: 'art-3',
    game_id: 'game-123',
    path: '/path/to/images/sprites/marisol/marisol_pose.png',
    name: 'marisol_pose.png',
    folder: 'images/sprites/marisol',
    category: 'sprite',
    character_id: 'char-marisol',
    character_name: 'Odette Marisol',
    spoiler_level: 0,
    is_favorite: false,
    width: 800,
    height: 1200,
    file_size_bytes: 400000,
  },
  {
    id: 'art-4',
    game_id: 'game-123',
    path: '/path/to/art/character/mar/clothes/sweater_r.png',
    name: 'sweater_r.png',
    folder: 'art/character/mar/clothes',
    category: 'sprite',
    character_id: 'char-marisol',
    character_name: 'Odette Marisol',
    spoiler_level: 0,
    is_favorite: false,
    width: 800,
    height: 1200,
    file_size_bytes: 120000,
  },
  {
    id: 'art-5',
    game_id: 'game-123',
    path: '/path/to/art/character/mar/face/head_smile_r.png',
    name: 'head_smile_r.png',
    folder: 'art/character/mar/face',
    category: 'sprite',
    character_id: 'char-marisol',
    character_name: 'Odette Marisol',
    spoiler_level: 0,
    is_favorite: false,
    width: 400,
    height: 400,
    file_size_bytes: 80000,
  },
];

describe('ArtShelf UI & Character-View Patterns', () => {
  beforeEach(() => {
    useUiPrefsStore.setState({ spoilerAccess: { art: true } });
    vi.clearAllMocks();
    localStorage.clear();
    vi.spyOn(tauriHook, 'safeInvoke').mockImplementation(async (cmd: string, _args: any) => {
      if (cmd === 'get_game') return mockGame;
      if (cmd === 'list_game_characters') return mockCharacters;
      if (cmd === 'list_game_art') return mockArtImages;
      if (cmd === 'toggle_art_favorite') return null;
      if (cmd === 'update_art_notes') return null;
      return null;
    });
  });

  it('hides exact copies and restores their original files when unstacked', async () => {
    const first = { ...mockArtImages[0], path: '/bg/forest.png', folder: 'bg', name: 'forest.png' };
    const copy = { ...first, id: 'copy', path: '/bg/woods.png', name: 'woods.png' };
    vi.mocked(tauriHook.safeInvoke).mockImplementation(async (cmd: string): Promise<any> => {
      if (cmd === 'get_game') return mockGame;
      if (cmd === 'list_game_art') return [first, copy];
      if (cmd === 'art_duplicate_groups') return [[first.path, copy.path]];
      return null;
    });
    render(<MemoryRouter initialEntries={['/game/game-123/art']}>
      <Routes><Route path="/game/:id/art" element={<ArtShelf />} /></Routes>
    </MemoryRouter>);
    expect(await screen.findByText(/1 exact copy hidden/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Stack similar' }));
    expect(screen.getByText('forest.png')).toBeInTheDocument();
    expect(screen.getByText('woods.png')).toBeInTheDocument();
  });

  it('changes pose and expression, excludes hidden options and resets the look', async () => {
    const parts = ['standing_base_r', 'waving_base_r', 'head_smile_r', 'head_sad_r', 'head_secret_r']
      .map((stem, index) => {
        const folder = 'art/character/mar/' + (index < 2 ? 'base' : 'face');
        return { ...mockArtImages[2], id: stem, folder, name: stem + '.png',
          path: '/' + folder + '/' + stem + '.png', spoiler_level: index === 4 ? 2 : 0 };
      });
    vi.mocked(tauriHook.safeInvoke).mockImplementation(async (cmd: string): Promise<any> => {
      if (cmd === 'get_game') return mockGame;
      if (cmd === 'list_game_characters') return mockCharacters;
      if (cmd === 'list_game_art') return parts;
      return null;
    });
    render(<MemoryRouter initialEntries={['/game/game-123/art']}>
      <Routes><Route path="/game/:id/art" element={<ArtShelf />} /></Routes>
    </MemoryRouter>);
    fireEvent.click(await screen.findByRole('button', { name: /Odette Marisol/ }));
    const poses = within(screen.getByRole('group', { name: 'Pose' }));
    fireEvent.click(poses.getByText('Standing'));
    expect(screen.queryByText(/Start → end|End → start/i)).toBeNull();
    const options = () => within(screen.getByLabelText('Standing Expression')).getAllByRole('button');
    expect(options()).toHaveLength(2);
    const alternate = options().find(button => button.getAttribute('aria-pressed') === 'false')!;
    fireEvent.click(alternate);
    expect(alternate).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(poses.getByText('Waving'));
    expect(screen.queryByLabelText('Standing Expression')).toBeNull();
    fireEvent.click(poses.getByText('Standing'));
    const chosen = () => options().find(button => button.title === alternate.title);
    expect(chosen()).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByText('Reset looks'));
    expect(chosen()).toHaveAttribute('aria-pressed', 'false');
  });

  it('keeps reading history independent of spoiler overrides', async () => {
    vi.mocked(tauriHook.safeInvoke).mockImplementation(async (cmd: string): Promise<any> => {
      if (cmd === 'get_game') return mockGame;
      if (cmd === 'get_route_guide') return { progress_found: true, seen_keys: ['reunion'] };
      if (cmd === 'list_game_art') return [mockArtImages[1], {
        ...mockArtImages[1], id: 'later', name: 'balcony.png', path: '/cg/balcony.png',
      }];
      return null;
    });
    render(<MemoryRouter initialEntries={['/game/game-123/art']}>
      <Routes><Route path="/game/:id/art" element={<ArtShelf />} /></Routes>
    </MemoryRouter>);
    expect(await screen.findByText(/1 of 2 story images look like scenes you’ve reached/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Full/i }));
    expect(screen.getByText(/1 of 2 story images look like scenes you’ve reached/)).toBeInTheDocument();
  });

  it('renders Art Shelf with 3-tier graduated spoiler shield and categories', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    // Wait for title and data
    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    // Check header 3-tier spoiler controls
    expect(screen.getByRole('button', { name: 'Hidden' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Minor/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Full/i })).toBeInTheDocument();

    // Check categories
    expect(screen.getByRole('button', { name: /All Art/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Favorites/i })).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: /Sprites/i }).length).toBeGreaterThan(0);

    // Check Cast Members section
    expect(screen.getByRole('heading', { name: 'Cast' })).toBeInTheDocument();
    // Only cast with art to show are listed; Ambrose has none.
    expect(screen.getByRole('button', { name: /Odette Marisol/ })).toBeInTheDocument();
    expect(screen.queryByText('Ambrose Quill')).toBeNull();
    expect(screen.getAllByText('Odette Marisol').length).toBeGreaterThan(0);
  });

  it('obscures major spoilers with frosted curtain in Safe mode and reveals on Peek', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    // In Safe mode, true_ending_reunion.png (spoiler_level 2) should have a Spoiler tag
    const spoilerTags = screen.getAllByText(/Spoiler/i);
    expect(spoilerTags.length).toBeGreaterThan(0);

    // Click Peek on the spoiler
    const peekBtn = screen.getByRole('button', { name: /Peek/i });
    fireEvent.click(peekBtn);

    // Now it should be unblurred inline without native alert popups
    expect(screen.queryByRole('button', { name: /Peek/i })).toBeNull();
  });

  it('switches spoiler shield level to Full and removes all curtains', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    // Switch to Full
    const fullBtn = screen.getByRole('button', { name: /Full/i });
    fireEvent.click(fullBtn);

    // No spoiler curtains or peek buttons should remain
    expect(screen.queryByRole('button', { name: /Peek/i })).toBeNull();
  });

  it('filters gallery by character cast selection', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    // Initially backgrounds and cast art are shown
    expect(screen.getByText('kitchen.png')).toBeInTheDocument();
    expect(screen.getByText('marisol_pose.png')).toBeInTheDocument();

    // Click on Odette Marisol in the sidebar cast list
    const marisolBtn = screen.getByRole('button', { name: /Odette Marisol/i });
    fireEvent.click(marisolBtn);

    // True character view: clothes / expressions / sprites stay separate; backgrounds out
    expect(screen.getByText('Main cast')).toBeInTheDocument();
    expect(screen.getAllByRole('heading', { name: 'Odette Marisol' }).length).toBeGreaterThan(0);
    expect(screen.getByRole('heading', { name: 'Clothes' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Expressions' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Sprites' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'CGs' })).toBeInTheDocument();
    expect(screen.getByText('sweater_r.png')).toBeInTheDocument();
    expect(screen.getByText('head_smile_r.png')).toBeInTheDocument();
    expect(screen.getByText('marisol_pose.png')).toBeInTheDocument();
    expect(screen.queryByText('kitchen.png')).toBeNull();
  });

  it('defaults to gallery sort and offers explore focuses', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    const sort = screen.getByLabelText('Sort') as HTMLSelectElement;
    expect(sort.value).toBe('gallery');
    expect(screen.getByRole('option', { name: /Story scenes first/i })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Gallery' })).toHaveAttribute('aria-selected', 'true');
    expect(screen.getByRole('tab', { name: 'Layers' })).toBeInTheDocument();
  });

  it('opens rich Lightbox with inspector drawer and reader scene notes', async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );

    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });

    // Click on kitchen.png card to open Lightbox
    const kitchenCard = screen.getByText('kitchen.png').closest('.arts-card')!;
    fireEvent.click(kitchenCard);

    // Lightbox dialog should open
    expect(screen.getByRole('dialog', { name: /Image viewer/i })).toBeInTheDocument();
    expect(screen.getByText('1920 × 1080')).toBeInTheDocument();

    // Toggle Inspector
    const inspectorBtn = screen.getByRole('button', { name: /Details & notes/i });
    expect(inspectorBtn).toHaveAttribute('aria-label', 'Details & notes');
    expect(screen.getByRole('button', { name: 'Favorite' })).toHaveAttribute('aria-label', 'Favorite');
    fireEvent.click(inspectorBtn);

    // Inspector section should be visible
    expect(screen.getByRole('heading', { name: 'Details' })).toBeInTheDocument();
    expect(screen.getByRole('textbox', { name: 'Your notes' })).toBeInTheDocument();
  });

  const renderShelf = async () => {
    render(
      <MemoryRouter initialEntries={['/game/game-123/art']}>
        <Routes>
          <Route path="/game/:id/art" element={<ArtShelf />} />
        </Routes>
      </MemoryRouter>
    );
    await waitFor(() => {
      expect(screen.getByText('Kettle;Teapot')).toBeInTheDocument();
    });
  };

  it('keeps every category listed and in place when a view has nothing in it', async () => {
    await renderShelf();
    const categories = () => screen.getByRole('navigation', { name: 'Browse art' })
      .querySelectorAll('section:first-child li').length;
    await screen.findByRole('tab', { name: 'New' });
    const before = categories();
    expect(before).toBeGreaterThan(2);
    fireEvent.click(screen.getByRole('tab', { name: 'New' }));
    expect(screen.getByText(/Nothing new yet/)).toBeInTheDocument();
    expect(categories()).toBe(before);
    fireEvent.click(screen.getByRole('tab', { name: 'Layers' }));
    expect(categories()).toBe(before);
    expect(screen.getByRole('button', { name: 'Stack similar' })).toBeDisabled();
  });

  it('leaves out folders with nothing in the current view', async () => {
    await renderShelf();
    const names = () => [...screen.getByRole('navigation', { name: 'Browse art' })
      .querySelectorAll('.arts-folder-list li')].map((row) => row.textContent);
    await screen.findByRole('tab', { name: 'Everything' });
    fireEvent.click(screen.getByRole('tab', { name: 'Everything' }));
    expect(names().length).toBeGreaterThan(1);
    fireEvent.click(screen.getByRole('tab', { name: 'New' }));
    expect(names()).toEqual([]);
  });

  it('keeps art and filenames out of a direct visit until explicitly revealed', async () => {
    useUiPrefsStore.setState({ spoilerAccess: {} });
    await renderShelf();
    expect(await screen.findByText('Artwork hidden')).toBeInTheDocument();
    expect(document.body.innerHTML).not.toContain('marisol_pose.png');
    fireEvent.click(screen.getByRole('button', { name: /Reveal art shelf/i }));
    expect(await screen.findByRole('button', { name: 'Open marisol_pose.png' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Hide art shelf/i })).toHaveFocus();
    fireEvent.click(screen.getByRole('button', { name: /Hide art shelf/i }));
    expect(document.body.innerHTML).not.toContain('marisol_pose.png');
  });

  it('keeps a spoiler covered, and its filename out of sight, when stepping through the viewer', async () => {
    await renderShelf();

    // The filename is a spoiler of its own, so the card does not print it.
    expect(screen.queryByText('true_ending_reunion.png')).toBeNull();

    fireEvent.click(screen.getByRole('button', { name: 'Open marisol_pose.png' }));
    const viewer = screen.getByRole('dialog', { name: /Image viewer/i });
    for (let i = 0; i < mockArtImages.length; i++) {
      if (screen.queryByRole('button', { name: 'Show image' })) break;
      fireEvent.keyDown(window, { key: 'ArrowRight' });
    }
    expect(viewer).toHaveTextContent('Hidden image');
    expect(viewer).not.toHaveTextContent('true_ending_reunion.png');

    fireEvent.click(screen.getByRole('button', { name: 'Show image' }));
    expect(viewer).toHaveTextContent('true_ending_reunion.png');
  });

  it('excludes unlinked, flat source layers of unmet characters from search and the viewer', async () => {
    const spy = vi.mocked(tauriHook.safeInvoke);
    const base = spy.getMockImplementation()!;
    spy.mockImplementation(async (cmd: string, args?: any) => {
      if (cmd === 'list_game_characters') return [{
        ...mockCharacters[1], name: 'Juniper', is_met: false, notes: 'Progress: Save dialogue',
      }] as never;
      if (cmd === 'list_game_art') return ['juniper blue smile.png', 'curtain.png', 'chair.png'].map(name => ({
        ...mockArtImages[0], id: name, name, path: '/images/' + name, folder: 'images', category: 'other',
      })) as never;
      return base(cmd, args) as never;
    });
    await renderShelf();
    fireEvent.click(await screen.findByRole('tab', {name: /Layers/}));
    expect(document.body.innerHTML).not.toContain('juniper blue smile.png');
    fireEvent.click(screen.getByRole('button', {name: 'Open chair.png'}));
    fireEvent.keyDown(window, { key: 'ArrowRight' });
    expect(screen.getByRole('dialog')).toHaveTextContent('curtain.png');
    fireEvent.keyDown(window, { key: 'ArrowRight' });
    expect(screen.getByRole('dialog')).toHaveTextContent('chair.png');
    fireEvent.keyDown(window, { key: 'Escape' });
    fireEvent.change(screen.getByLabelText('Search art'), {target: {value: 'juniper'}});
    expect(document.body.innerHTML).not.toContain('juniper blue smile.png');
    expect(screen.queryByRole('button', {name: 'Open hidden image'})).toBeNull();
  });

  it('does not name a character the reader has not met', async () => {
    // Saved dialogue enables protection without a manual preference.
    const spy = vi.mocked(tauriHook.safeInvoke);
    const base = spy.getMockImplementation()!;
    spy.mockImplementation(async (cmd: string, args?: any) => {
      if (cmd === 'list_game_characters') {
        return mockCharacters.map((c) => (c.id === 'char-marisol' ? { ...c, is_met: false, notes: 'Progress: Save dialogue' } : c)) as never;
      }
      return base(cmd, args) as never;
    });
    await renderShelf();

    expect(screen.queryByText('Odette Marisol')).toBeNull();
    expect(screen.getByText(/1 character you haven’t met yet is hidden/)).toBeInTheDocument();
    // Her sprite's filename would name her, so it is covered too, at every spoiler level.
    expect(screen.queryByText('marisol_pose.png')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Full' }));
    expect(screen.queryByText('marisol_pose.png')).toBeNull();
  });

  it('saves a notes draft when the viewer moves on without pressing Save', async () => {
    await renderShelf();
    fireEvent.click(screen.getByRole('button', { name: 'Open kitchen.png' }));
    fireEvent.click(screen.getByRole('button', { name: /Details & notes/i }));
    fireEvent.change(screen.getByLabelText('Your notes'), { target: { value: 'The kitchen at dusk' } });
    fireEvent.keyDown(window, { key: 'Escape' });

    await waitFor(() => {
      expect(tauriHook.safeInvoke).toHaveBeenCalledWith('update_art_notes', {
        artId: 'art-1',
        notes: 'The kitchen at dusk',
      });
    });
    expect(screen.queryByRole('dialog', { name: /Image viewer/i })).toBeNull();
  });

  it('does not treat "friend" or "weekend" in a filename as an ending', async () => {
    const spy = vi.mocked(tauriHook.safeInvoke);
    const base = spy.getMockImplementation()!;
    spy.mockImplementation(async (cmd: string, args?: any) => {
      if (cmd === 'list_game_art') {
        return [
          { path: '/a/cg/friend_picnic.png', name: 'friend_picnic.png', folder: 'cg', category: 'cg' },
          { path: '/a/cg/weekend.png', name: 'weekend.png', folder: 'cg', category: 'cg' },
          { path: '/a/cg/bad_end_02.png', name: 'bad_end_02.png', folder: 'cg', category: 'cg' },
        ] as never;
      }
      // Soft-unlock needs route tokens; these CGs are otherwise locked until seen.
      if (cmd === 'get_route_guide') {
        return {
          progress_found: true,
          routes: [{ name: 'Common', key: 'common', finished: false, seen_labels: 2 }],
          seen_keys: ['friend_picnic', 'weekend', 'bad_end_02'],
        } as never;
      }
      return base(cmd, args) as never;
    });
    await renderShelf();

    // CGs are minor spoilers — visible under Minor once soft-unlocked; endings stay covered.
    fireEvent.click(screen.getByRole('button', { name: /Minor/i }));

    await waitFor(() => {
      expect(screen.getByText('friend_picnic.png')).toBeInTheDocument();
    });
    expect(screen.getByText('weekend.png')).toBeInTheDocument();
    expect(screen.queryByText('bad_end_02.png')).toBeNull();
    expect(screen.getAllByRole('button', { name: /Peek/i }).length).toBeGreaterThanOrEqual(1);
  });

  it('keeps gallery UI chrome, unnumbered scene layers, and duplicate sprite poses out of the Gallery wall', async () => {
    const spy = vi.mocked(tauriHook.safeInvoke);
    const base = spy.getMockImplementation()!;
    spy.mockImplementation(async (cmd: string, args?: any) => {
      if (cmd === 'list_game_art') {
        return [
          { path: '/g/gallery/vandrel_cg_hover.png', name: 'vandrel_cg_hover.png', folder: 'gallery', category: 'cg' },
          { path: '/g/art/character/ba/Wren_Adult_3/Scene_2/Wren_Scene.png', name: 'Wren_Scene.png', folder: 'art/character/ba/Wren_Adult_3/Scene_2', category: 'event' },
          { path: '/g/images/sprites/marisol/pose_a.png', name: 'pose_a.png', folder: 'images/sprites/marisol', category: 'sprite', character_id: 'char-marisol', character_name: 'Odette Marisol' },
          { path: '/g/images/sprites/marisol/pose_b.png', name: 'pose_b.png', folder: 'images/sprites/marisol', category: 'sprite', character_id: 'char-marisol', character_name: 'Odette Marisol' },
          { path: '/g/images/bg/kitchen.png', name: 'kitchen.png', folder: 'images/bg', category: 'bg' },
        ] as never;
      }
      return base(cmd, args) as never;
    });
    await renderShelf();

    await waitFor(() => {
      expect(screen.getByText('kitchen.png')).toBeInTheDocument();
    });
    expect(screen.queryByText('vandrel_cg_hover.png')).toBeNull();
    expect(screen.queryByText('Wren_Feet.png')).toBeNull();
    // Poses are stacked on the wall rather than dropped
    expect(screen.getByText('2×')).toBeInTheDocument();
    expect(screen.queryByText('pose_b.png')).toBeNull();

    // Clicking the 2x badge expands just that stack inline, and Fold collapses it back
    fireEvent.click(screen.getByRole('button', { name: /Show all 2 versions/i }));
    await waitFor(() => {
      expect(screen.getByText('pose_b.png')).toBeInTheDocument();
    });
    fireEvent.click(screen.getAllByRole('button', { name: /Collapse stack/i })[0]);
    await waitFor(() => {
      expect(screen.queryByText('pose_b.png')).toBeNull();
    });

    // Unstacking globally reveals every pose
    fireEvent.click(screen.getByRole('button', { name: 'Stack similar' }));
    await waitFor(() => {
      expect(screen.getByText('pose_b.png')).toBeInTheDocument();
    });
  });
});

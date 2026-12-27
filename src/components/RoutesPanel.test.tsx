import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import {
  MOCK_CHARACTERS,
  MOCK_GAMES,
  MOCK_ROUTES,
  MOCK_ROUTE_CHOICES,
  MOCK_ROUTE_GUIDE,
  MOCK_ROUTE_MAP,
  MOCK_SAVES,
} from '../data/mockData';
import { GameCharacter, GameRoute, GameRouteChoice, RouteMap, RouteSpoilerPolicy } from '../types';
import { capsForEngine } from '../utils/engine';
import { RoutesPanel } from './RoutesPanel';

describe('RoutesPanel', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
  });

  function setup(
    over: {
      routes?: GameRoute[];
      choices?: GameRouteChoice[];
      characters?: GameCharacter[];
      policy?: RouteSpoilerPolicy;
      guide?: RouteMap | null;
    } = {}
  ) {
    const handlers = {
      onSaveRoute: vi.fn(async (_route: GameRoute) => true),
      onDeleteRoute: vi.fn(async (_id: string) => true),
      onSaveChoice: vi.fn(async (_choice: GameRouteChoice) => true),
      onDeleteChoice: vi.fn(async (_id: string) => true),
      onSpoilerPolicyChange: vi.fn(),
      onLoadSave: vi.fn(),
      onScanRoutes: vi.fn(async () => MOCK_ROUTE_MAP),
      onAddMany: vi.fn(async (_routes: GameRoute[], _choices: GameRouteChoice[]) => true),
      onClearAll: vi.fn(async () => ({ routes: over.routes ?? MOCK_ROUTES, choices: over.choices ?? MOCK_ROUTE_CHOICES })),
      onRestore: vi.fn(async (_snapshot: { routes: GameRoute[]; choices: GameRouteChoice[] }) => true),
    };
    render(
      <RoutesPanel
        game={MOCK_GAMES[0]}
        caps={{ ...capsForEngine('renpy'), continue_supported: true }}
        characters={over.characters ?? MOCK_CHARACTERS.filter((c) => c.game_id === '1')}
        routes={over.routes ?? MOCK_ROUTES}
        choices={over.choices ?? MOCK_ROUTE_CHOICES}
        loading={false}
        saves={MOCK_SAVES}
        spoilerPolicy={over.policy ?? 'marked'}
        guide={over.guide ?? null}
        {...handlers}
      />
    );
    return handlers;
  }

  const addMenu = (item: string | RegExp) => {
    fireEvent.click(screen.getByRole('button', { name: /^Add$/ }));
    fireEvent.click(screen.getByRole('menuitem', { name: item }));
  };

  it('resets every route only after a spelled-out warning, and can undo it', async () => {
    const h = setup({ policy: 'off' });
    fireEvent.click(screen.getByRole('button', { name: /Reset routes/ }));

    const dialog = screen.getByRole('dialog', { name: 'Reset all routes?' });
    const warning = within(dialog).getByRole('alert');
    expect(warning).toHaveTextContent(`${MOCK_ROUTES.length} routes, 2 marked as reached`);
    expect(warning).toHaveTextContent(`${MOCK_ROUTE_CHOICES.length} decision`);
    expect(dialog).toHaveTextContent(/Not affected: your game saves/);

    // Nothing happens until the reader confirms they understand.
    const confirm = within(dialog).getByRole('button', { name: 'Reset routes' });
    expect(confirm).toBeDisabled();
    fireEvent.click(confirm);
    expect(h.onClearAll).not.toHaveBeenCalled();

    fireEvent.click(within(dialog).getByRole('checkbox'));
    fireEvent.click(confirm);
    await waitFor(() => expect(h.onClearAll).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());

    const banner = screen.getByRole('status');
    expect(banner).toHaveTextContent(`Removed ${MOCK_ROUTES.length} routes`);
    fireEvent.click(within(banner).getByRole('button', { name: 'Undo' }));
    await waitFor(() =>
      expect(h.onRestore).toHaveBeenCalledWith({ routes: MOCK_ROUTES, choices: MOCK_ROUTE_CHOICES })
    );
    await waitFor(() => expect(screen.queryByText(/Routes reset/)).not.toBeInTheDocument());
  });

  it('cancelling the reset changes nothing', () => {
    const h = setup();
    fireEvent.click(screen.getByRole('button', { name: /Reset routes/ }));
    fireEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(h.onClearAll).not.toHaveBeenCalled();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('groups routes by character and reports overall progress', () => {
    setup({ policy: 'off' });

    expect(screen.getByText('2 of 5 reached')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Routes reached' })).toHaveAttribute('aria-valuenow', '2');

    const aria = screen.getByRole('region', { name: 'Aria Vance' });
    expect(within(aria).getByText('Aria: Starlit Promise')).toBeInTheDocument();
    expect(within(aria).getByText('Aria: Drifting Apart')).toBeInTheDocument();
    expect(within(aria).getByText('Bad ending')).toBeInTheDocument();

    const story = screen.getByRole('region', { name: 'Story' });
    expect(within(story).getByText('Common Route')).toBeInTheDocument();
    expect(within(story).getByText('The Lost Fleet')).toBeInTheDocument();
  });

  it('hides only routes marked as spoilers, and never one already reached', () => {
    setup({
      routes: MOCK_ROUTES.map((r) =>
        r.id === 'r5' ? { ...r, status: 'completed' } : r.id === 'r2' ? { ...r, status: 'unlocked', is_spoiler: true } : r
      ),
    });

    // A reached true ending stays readable even though it is marked.
    expect(screen.getByText('The Lost Fleet')).toBeInTheDocument();
    // A bad ending is not hidden just for being bad.
    expect(screen.getByText('Aria: Drifting Apart')).toBeInTheDocument();
    // A good ending the reader marked is hidden, without leaking its name or kind.
    expect(screen.queryByText('Aria: Starlit Promise')).not.toBeInTheDocument();
    // Lyra has not been met, and this cast does track who has been met.
    expect(screen.queryByText('Lyra: Emergent Heart')).not.toBeInTheDocument();
    expect(screen.getByRole('region', { name: '??? (Not met)' })).toBeInTheDocument();
    expect(screen.getByText('Hidden route 1')).toBeInTheDocument();
    expect(screen.getByText('Hidden route 2')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: 'Reveal: Hidden route 1' }));
    expect(screen.getByText('Aria: Starlit Promise')).toBeInTheDocument();
  });

  it('does not treat everyone as unmet when nothing tracks who has been met', () => {
    setup({
      characters: MOCK_CHARACTERS.filter((c) => c.game_id === '1').map((c) => ({ ...c, is_met: false })),
    });

    expect(screen.getByRole('region', { name: 'Lyra' })).toBeInTheDocument();
    expect(screen.getByText('Lyra: Emergent Heart')).toBeInTheDocument();
    expect(screen.getByText('Aria: Drifting Apart')).toBeInTheDocument();
  });

  it('hides every unreached route in blind mode and switches level from the header', () => {
    const { onSpoilerPolicyChange } = setup({ policy: 'unreached' });

    expect(screen.getByText('Common Route')).toBeInTheDocument();
    expect(screen.getByText('Aria: Starlit Promise')).toBeInTheDocument();
    expect(screen.queryByText('Aria: Drifting Apart')).not.toBeInTheDocument();
    expect(screen.queryByText('The Lost Fleet')).not.toBeInTheDocument();
    expect(screen.getAllByText(/^Hidden route \d$/)).toHaveLength(3);

    const spoilers = screen.getByRole('combobox', { name: 'Spoilers' });
    expect(spoilers).toHaveValue('unreached');
    fireEvent.change(spoilers, { target: { value: 'off' } });
    expect(onSpoilerPolicyChange).toHaveBeenCalledWith('off');
  });

  it('marks a route reached from its checkbox', () => {
    const { onSaveRoute } = setup({ policy: 'off' });
    fireEvent.click(screen.getByRole('checkbox', { name: 'Reached: Aria: Drifting Apart' }));
    expect(onSaveRoute).toHaveBeenCalledWith(expect.objectContaining({ id: 'r3', status: 'completed' }));
  });

  it('shows a route’s decisions on demand and keeps outcomes behind a click', () => {
    setup();

    expect(screen.queryByText(/Help Aria decode the star charts/)).not.toBeInTheDocument();
    // Starlit Promise and Drifting Apart each have one; open the first.
    fireEvent.click(screen.getAllByRole('button', { name: '1 decision' })[0]);
    expect(screen.getByText(/Help Aria decode the star charts/)).toBeInTheDocument();

    expect(screen.queryByText(/Raises Aria affection/)).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /show outcome/i }));
    expect(screen.getByText(/Raises Aria affection/)).toBeInTheDocument();

    // Decisions with no route have their own section.
    const loose = screen.getByRole('region', { name: 'Other decisions' });
    expect(within(loose).getByText(/Answer the distress beacon/)).toBeInTheDocument();
  });

  it('adds a route through a labelled dialog and picks the character from the name', async () => {
    const { onSaveRoute } = setup({ policy: 'off' });

    addMenu('Route…');
    const dialog = screen.getByRole('dialog', { name: 'Add route' });
    fireEvent.change(within(dialog).getByLabelText('Name (required)'), { target: { value: 'Aria secret ending' } });
    expect(within(dialog).getByLabelText('Character')).toHaveValue('c1');
    expect(within(dialog).getByLabelText('Kind')).toHaveValue('other');
    fireEvent.change(within(dialog).getByLabelText('Kind'), { target: { value: 'true' } });
    fireEvent.click(within(dialog).getByRole('checkbox', { name: /this route is a spoiler/i }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add route' }));

    await waitFor(() => {
      expect(onSaveRoute).toHaveBeenCalledWith(
        expect.objectContaining({
          route_name: 'Aria secret ending',
          character_id: 'c1',
          ending_type: 'true',
          is_spoiler: true,
          status: 'unlocked',
          sort_order: 5,
        })
      );
    });
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('edits a route in place and asks before deleting it', async () => {
    const { onSaveRoute, onDeleteRoute } = setup({ policy: 'off' });

    fireEvent.click(screen.getByRole('button', { name: 'Edit Aria: Starlit Promise' }));
    let dialog = screen.getByRole('dialog', { name: 'Edit route' });
    fireEvent.change(within(dialog).getByLabelText('Notes'), { target: { value: 'Needs 3 affection' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save changes' }));
    await waitFor(() => {
      // The attached save and reached state survive an edit.
      expect(onSaveRoute).toHaveBeenCalledWith(
        expect.objectContaining({ id: 'r2', notes: 'Needs 3 affection', status: 'completed', save_slot_id: '1-2' })
      );
    });

    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    fireEvent.click(screen.getByRole('button', { name: 'Edit Aria: Starlit Promise' }));
    dialog = screen.getByRole('dialog', { name: 'Edit route' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
    expect(onDeleteRoute).not.toHaveBeenCalled();
    expect(within(dialog).getByRole('alert')).toHaveTextContent('Its decisions move to Other decisions.');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Delete route' }));
    await waitFor(() => expect(onDeleteRoute).toHaveBeenCalledWith('r2'));
  });

  it('adds a decision to a route, inheriting the route’s character', async () => {
    const { onSaveChoice } = setup({ policy: 'off' });

    addMenu('Decision…');
    const dialog = screen.getByRole('dialog', { name: 'Add decision' });
    expect(within(dialog).getByLabelText('Leads to')).toHaveValue('');
    fireEvent.change(within(dialog).getByLabelText('Leads to'), { target: { value: 'r4' } });
    fireEvent.change(within(dialog).getByLabelText('What you chose (required)'), { target: { value: 'Stay silent' } });
    fireEvent.change(within(dialog).getByLabelText('Effect'), { target: { value: 'bad' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add decision' }));

    await waitFor(() => {
      expect(onSaveChoice).toHaveBeenCalledWith(
        expect.objectContaining({ choice_text: 'Stay silent', choice_type: 'bad', route_id: 'r4', character_id: 'c3' })
      );
    });
  });

  it('offers every way to start in one place when nothing is tracked', () => {
    setup({ routes: [], choices: [] });

    expect(screen.getByText('No routes yet')).toBeInTheDocument();
    // Nothing to filter or add to yet, so the header stays bare.
    expect(screen.queryByRole('button', { name: /^Add$/ })).not.toBeInTheDocument();
    expect(screen.queryByRole('combobox', { name: 'Spoilers' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /find routes in the game files/i })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /a route for each main character/i })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /add routes by hand/i }));
    expect(screen.getByRole('dialog', { name: 'Add route' })).toBeInTheDocument();
  });

  it('adds a route for each chosen main character, hiding the ones not met', async () => {
    const { onAddMany } = setup({ routes: [], choices: [] });

    fireEvent.click(screen.getByRole('button', { name: /a route for each main character/i }));
    const dialog = screen.getByRole('dialog', { name: 'A route for each main character' });
    // Lyra has not been met: masked on screen while spoilers are hidden.
    expect(within(dialog).getByRole('checkbox', { name: /^Aria Vance/ })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /^\?\?\? \(Not met\)/ })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /also add a common route/i })).toBeChecked();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add 3 routes' }));

    await waitFor(() => expect(onAddMany).toHaveBeenCalledTimes(1));
    const [routes, choices] = onAddMany.mock.calls[0];
    expect(routes.map((r) => [r.route_name, r.character_id, r.is_spoiler])).toEqual([
      ['Common route', null, false],
      ['Aria Vance route', 'c1', false],
      ['Lyra route', 'c3', true],
    ]);
    expect(choices).toEqual([]);
  });

  it('keeps every add action behind one menu that works from the keyboard', () => {
    setup({ policy: 'off' });

    const button = screen.getByRole('button', { name: /^Add$/ });
    expect(button).toHaveAttribute('aria-haspopup', 'menu');
    fireEvent.click(button);
    const items = screen.getAllByRole('menuitem').map((i) => i.textContent);
    expect(items).toEqual([
      'Route…',
      'Decision…',
      'Routes from the game files…',
    ]);
    // Every lead here already has a route, so "A route for each main character…" would open
    // a dialog with nothing to add; it is only offered while someone still lacks one.
    expect(screen.getAllByRole('menuitem')[0]).toHaveFocus();
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'ArrowDown' });
    expect(screen.getAllByRole('menuitem')[1]).toHaveFocus();
    fireEvent.keyDown(screen.getByRole('menu'), { key: 'Escape' });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(button).toHaveFocus();
    // The old per-group and per-row add buttons are gone.
    expect(screen.queryByRole('button', { name: /add a route for/i })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /add a decision to/i })).not.toBeInTheDocument();
  });

  it('reviews a script scan and adds only what is ticked, wired to the right routes', async () => {
    const { onScanRoutes, onAddMany } = setup({ routes: [], choices: [] });

    fireEvent.click(screen.getByRole('button', { name: /find routes in the game files/i }));
    const dialog = await screen.findByRole('dialog', { name: 'Routes found in the game files' });
    expect(onScanRoutes).toHaveBeenCalledTimes(1);

    // Confident proposals start ticked; the unsure one does not.
    expect(within(dialog).getByRole('checkbox', { name: /^Common route/ })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /^Aria Vance route/ })).toBeChecked();
    const unsure = within(dialog).getByRole('checkbox', { name: /^Lyra route: with Aria Vance/ });
    expect(unsure).not.toBeChecked();
    expect(within(dialog).getByText(/VNCove is not sure about this one/)).toBeInTheDocument();
    // Choices are never imported or listed here: they live in the Choice guide.
    expect(within(dialog).queryByText(/Bunk with Aria/)).not.toBeInTheDocument();
    expect(within(dialog).getByText(/appear in the Choice guide as you reach them/)).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('checkbox', { name: /^Lyra route(?!:)/ }));
    fireEvent.click(within(dialog).getByRole('button', { name: 'Add 2 routes' }));

    await waitFor(() => expect(onAddMany).toHaveBeenCalledTimes(1));
    const [routes, choices] = onAddMany.mock.calls[0];
    expect(routes.map((r) => [r.route_name, r.character_id, r.is_spoiler])).toEqual([
      ['Common route', null, false],
      ['Aria Vance route', 'c1', true],
    ]);
    expect(choices).toEqual([]);
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
  });

  it('does not offer again what a scan finds already on the list', async () => {
    const existing: GameRoute = { ...MOCK_ROUTES[0], id: 'x1', route_name: 'aria vance route', character_id: 'c1' };
    const { onAddMany } = setup({
      routes: [existing],
      choices: [{ ...MOCK_ROUTE_CHOICES[2], choice_text: 'Answer the distress beacon' }],
      policy: 'off',
    });

    addMenu('Routes from the game files…');
    const dialog = await screen.findByRole('dialog', { name: 'Routes found in the game files' });
    const already = within(dialog).getByRole('checkbox', { name: /^Aria Vance route/ });
    expect(already).toBeDisabled();
    expect(within(dialog).getByText('Already on your list.')).toBeInTheDocument();

    fireEvent.click(within(dialog).getByRole('button', { name: 'Add 2 routes' }));
    await waitFor(() => expect(onAddMany).toHaveBeenCalledTimes(1));
    const [routes] = onAddMany.mock.calls[0];
    expect(routes.filter((r) => r.id !== 'x1').map((r) => r.route_name)).toEqual(['Common route', 'Lyra route']);
    // The route already on the list is linked to the script, not added again.
    expect(routes.find((r) => r.id === 'x1')).toEqual(expect.objectContaining({ script_key: 'sel:route:Route.Aria' }));
  });

  it('shows progress read from the game and offers to tick off finished routes', () => {
    const { onSaveRoute } = setup({
      policy: 'off',
      routes: MOCK_ROUTES.map((r) => (r.id === 'r4' ? { ...r, script_key: 'sel:route:Route.Lyra' } : r)),
      guide: {
        ...MOCK_ROUTE_MAP,
        decisions: [],
        progress_found: true,
        seen_total: 9,
        routes: [
          // Matched by name and character: a route added before scan keys existed.
          { ...MOCK_ROUTE_MAP.routes[1], key: 'end:drift', name: 'Aria: Drifting Apart', character_id: 'c1', seen_labels: 5, labels: 5, finished: true },
          // Matched by its scan key even though the names differ.
          { ...MOCK_ROUTE_MAP.routes[2], key: 'sel:route:Route.Lyra', name: 'Lyra route', character_id: 'c3', seen_labels: 3, labels: 12, finished: false },
        ],
      },
    });

    expect(screen.getByText(/Finished in the game/)).toBeInTheDocument();
    expect(screen.getByText('25% read')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Mark 1 finished route as reached' }));
    expect(onSaveRoute).toHaveBeenCalledWith(expect.objectContaining({ id: 'r3', status: 'completed' }));
  });

  it('links scanned routes to the script and ticks those already finished in the game', async () => {
    const { onAddMany } = setup({ routes: [MOCK_ROUTES[0]], choices: [] });

    addMenu('Routes from the game files…');
    const dialog = await screen.findByRole('dialog', { name: 'Routes found in the game files' });
    // The mock scan reports the Lyra route as partly read.
    expect(within(dialog).getByText(/25% read/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: /^Add/ }));

    await waitFor(() => expect(onAddMany).toHaveBeenCalledTimes(1));
    const [routes] = onAddMany.mock.calls[0];
    const lyra = routes.find((r) => r.route_name === 'Lyra route');
    // Already started, so not hidden as a spoiler; linked by its scan key.
    expect(lyra).toEqual(expect.objectContaining({ script_key: 'sel:route:Route.Lyra', is_spoiler: false }));
    // The existing "Common Route" is re-linked to the script rather than added again.
    expect(routes.find((r) => r.id === MOCK_ROUTES[0].id)).toEqual(expect.objectContaining({ script_key: 'common' }));
  });

  it('reveals guide choices as the reader reaches them, a route at a time', () => {
    setup({ guide: MOCK_ROUTE_GUIDE });

    fireEvent.click(screen.getByRole('tab', { name: /Choice guide/ }));
    expect(screen.getByRole('tab', { name: /Choice guide/ })).toHaveAttribute('aria-selected', 'true');
    // The game says that the menus of 8 of the 33 choices were answered.
    expect(screen.getByText(/8 of 33 choices/)).toBeInTheDocument();

    // A route nobody has started is numbered, not named, and its choices are only counted.
    expect(screen.queryByText('Aria Vance route')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Route not started yet/ })).toHaveTextContent('1 ahead');

    const lyra = screen.getByRole('button', { name: /Lyra: Emergent Heart/ });
    expect(lyra).toHaveTextContent('7 choices shown');
    expect(lyra).toHaveTextContent('24 ahead');
    fireEvent.click(lyra);
    // Seen choices are grouped by day; the ones ahead are not listed.
    expect(screen.getByRole('heading', { name: 'Day 4' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Day 5' })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /Show 24 choices ahead/ }));
    expect(screen.getByRole('heading', { name: 'Day 8' })).toBeInTheDocument();
    expect(screen.getAllByText('Not reached').length).toBe(24);
  });

  it('says when VNCove can’t tell whether some choices were offered', () => {
    setup({ guide: { ...MOCK_ROUTE_GUIDE, unclear_choices: 3 } });
    fireEvent.click(screen.getByRole('tab', { name: /Choice guide/ }));
    expect(screen.getByText(/You may have already seen 3 more, but your save data/)).toBeInTheDocument();
    cleanup();
    setup({ guide: MOCK_ROUTE_GUIDE });
    fireEvent.click(screen.getByRole('tab', { name: /Choice guide/ }));
    expect(screen.queryByText(/may have already seen/)).not.toBeInTheDocument();
  });

  it('searches only the choices you can see', () => {
    setup({ guide: MOCK_ROUTE_GUIDE, policy: 'off' });
    fireEvent.click(screen.getByRole('tab', { name: /Choice guide/ }));

    const search = screen.getByRole('searchbox', { name: /Search choices you can see/ });
    fireEvent.change(search, { target: { value: 'memories' } });
    // Matching sections open by themselves; every listed choice matches.
    const shown = screen.getAllByText(/memories/);
    expect(shown.length).toBe(6);
    expect(screen.queryByText(/Bunk with Aria/)).not.toBeInTheDocument();
  });
});

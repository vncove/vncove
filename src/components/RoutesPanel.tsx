import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useMemo, useState, type FormEvent } from 'react';
import { createPortal } from 'react-dom';
import {
  IconCheck,
  IconChevronDown,
  IconChevronUp,
  IconEdit,
  IconEye,
  IconGitBranch,
  IconPlay,
  IconPlus,
  IconSave,
  IconSearch,
  IconSparkles,
  IconTrash,
} from './Icons';
import { ChoiceGuide } from './ChoiceGuide';
import { MenuButton } from './MenuButton';
import { ModalDialog } from './ModalDialog';
import { RouteScanDialog, routeIdentity, type RouteScanSelection } from './RouteScanDialog';
import {
  CoreCapabilities,
  Game,
  GameCharacter,
  GameRoute,
  GameRouteChoice,
  RouteMap,
  RouteProgressReport,
  RouteSnapshot,
  RouteSpoilerPolicy,
  SaveSlot,
} from '../types';
import { toAssetUrl } from '../utils/paths';
import './RoutesPanel.css';

interface RoutesPanelProps {
  game: Game;
  caps: CoreCapabilities;
  characters: GameCharacter[];
  routes: GameRoute[];
  choices: GameRouteChoice[];
  loading: boolean;
  /** Live (non-backup) saves that can be attached to a route or decision. */
  saves: SaveSlot[];
  spoilerPolicy: RouteSpoilerPolicy;
  onSpoilerPolicyChange: (policy: RouteSpoilerPolicy) => void;
  /** Each resolves true when the change was stored. */
  onSaveRoute: (route: GameRoute) => Promise<boolean>;
  onDeleteRoute: (id: string) => Promise<boolean>;
  onSaveChoice: (choice: GameRouteChoice) => Promise<boolean>;
  onDeleteChoice: (id: string) => Promise<boolean>;
  /** Draft a route map from the game's scripts. Absent when the engine can't be scanned. */
  onScanRoutes?: () => Promise<RouteMap | null>;
  /** Store several new routes and decisions in one go (a scan, or a route per character). */
  onAddMany: (routes: GameRoute[], choices: GameRouteChoice[]) => Promise<boolean>;
  /** Remove every tracked route and decision. Resolves with what was removed, or null on failure. */
  onClearAll?: () => Promise<RouteSnapshot | null>;
  /** Put back what a reset removed. */
  onRestore?: (snapshot: RouteSnapshot) => Promise<boolean>;
  onLoadSave?: (slotId: string) => void;
  /** Routes and choices read from the game's own files, with the reader's progress. */
  guide?: RouteMap | null;
  /** True when the title ships protected/encrypted archives that cannot be scanned. */
  protectedArchives?: boolean;
}

/** A kind is optional: plenty of routes are just routes. 'other' is "no specific kind". */
const ENDING_LABEL: Record<string, string> = {
  other: 'No specific kind',
  good: 'Good ending',
  normal: 'Normal ending',
  true: 'True ending',
  bad: 'Bad ending',
};

const SPOILER_OPTIONS: Array<{ value: RouteSpoilerPolicy; label: string }> = [
  { value: 'marked', label: 'Hide routes marked as spoilers' },
  { value: 'unreached', label: 'Hide every route not reached' },
  { value: 'off', label: 'Show everything' },
];

const CHECKPOINT_LABEL: Record<string, string> = {
  start: 'Start of route',
  end: 'Ending',
  decision: 'Key decision',
  bad_end: 'Bad ending',
  checkpoint: 'Checkpoint',
};

const EFFECT_LABEL: Record<string, string> = {
  good: 'Good',
  bad: 'Bad',
  route_lock: 'Locks route',
  neutral: 'Neutral',
};

/** Keeps a save that is attached but no longer in the live save list. */
const KEEP_SAVE = '__keep__';

const endingKey = (type: string) => (type in ENDING_LABEL ? type : 'other');
const effectKey = (type: string) => (type in EFFECT_LABEL ? type : 'neutral');
const slotKey = (s: SaveSlot) => s.load_slot_id || s.slot_name;
const slotName = (s: SaveSlot) => s.display_name || s.slot_name;
const newId = (prefix: string) =>
  typeof crypto !== 'undefined' && crypto.randomUUID ? crypto.randomUUID() : `${prefix}_${Date.now().toString(36)}`;

function plural(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? '' : 's'}`;
}

interface RouteDraft {
  id: string | null;
  name: string;
  characterId: string;
  type: string;
  notes: string;
  isSpoiler: boolean;
  saveId: string;
  checkpoint: string;
}

interface ChoiceDraft {
  id: string | null;
  text: string;
  type: string;
  routeId: string;
  outcome: string;
  saveId: string;
}

export function RoutesPanel({
  game,
  caps,
  characters,
  routes,
  choices,
  loading,
  saves,
  spoilerPolicy,
  onSpoilerPolicyChange,
  onSaveRoute,
  onDeleteRoute,
  onSaveChoice,
  onDeleteChoice,
  onScanRoutes,
  onAddMany,
  onClearAll,
  onRestore,
  onLoadSave,
  guide,
  protectedArchives = false,
}: RoutesPanelProps) {
  const showSaves = useUiPrefsStore(s => s.spoilerAccess.saves === true);
  const visibleSlot = (slot: SaveSlot) => showSaves ? slotName(slot) : `Save ${saves.indexOf(slot) + 1}`;
  const progress = useMemo<RouteProgressReport | null>(
    () =>
      guide
        ? {
            found: Boolean(guide.progress_found),
            seen_total: guide.seen_total ?? 0,
            routes: guide.routes.map((r) => ({
              key: r.key,
              name: r.name,
              character_id: r.character_id,
              seen: r.seen_labels ?? 0,
              total: r.labels,
              finished: Boolean(r.finished),
            })),
          }
        : null,
    [guide]
  );
  const hasGuide = Boolean(guide && guide.decisions.length > 0);
  const [view, setView] = useState<'routes' | 'guide'>('routes');
  const [revealedRoutes, setRevealedRoutes] = useState<Record<string, boolean>>({});
  const [revealedOutcomes, setRevealedOutcomes] = useState<Record<string, boolean>>({});
  const [openDecisions, setOpenDecisions] = useState<Record<string, boolean>>({});
  const [routeDraft, setRouteDraft] = useState<RouteDraft | null>(null);
  const [choiceDraft, setChoiceDraft] = useState<ChoiceDraft | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [busy, setBusy] = useState(false);
  const [scanning, setScanning] = useState(false);
  const [scanMap, setScanMap] = useState<RouteMap | null>(null);
  const canScan = Boolean(onScanRoutes);
  const [castOpen, setCastOpen] = useState(false);
  const [resetOpen, setResetOpen] = useState(false);
  const [resetAck, setResetAck] = useState(false);
  const [lastReset, setLastReset] = useState<RouteSnapshot | null>(null);

  // What a reset would remove, spelled out so nobody clears more than they meant to.
  const resetSummary = useMemo(
    () => ({
      routes: routes.length,
      reached: routes.filter((r) => r.status === 'completed').length,
      decisions: choices.length,
      withSaves: routes.filter((r) => r.save_slot_id).length + choices.filter((c) => c.save_slot_id).length,
      withNotes: routes.filter((r) => r.notes?.trim()).length + choices.filter((c) => c.consequence_notes?.trim()).length,
    }),
    [routes, choices]
  );

  const openReset = () => {
    setResetAck(false);
    setResetOpen(true);
  };

  const confirmReset = async () => {
    if (!onClearAll || !resetAck) return;
    setBusy(true);
    const removed = await onClearAll();
    setBusy(false);
    if (!removed) return;
    setResetOpen(false);
    setRouteDraft(null);
    setChoiceDraft(null);
    setRevealedRoutes({});
    setRevealedOutcomes({});
    setOpenDecisions({});
    setLastReset(removed.routes.length + removed.choices.length > 0 ? removed : null);
  };

  const undoReset = async () => {
    if (!lastReset || !onRestore) return;
    setBusy(true);
    const ok = await onRestore(lastReset);
    setBusy(false);
    if (ok) setLastReset(null);
  };

  const runScan = async () => {
    if (!onScanRoutes || scanning) return;
    setScanning(true);
    const map = await onScanRoutes();
    setScanning(false);
    if (map) setScanMap(map);
  };

  const applyScan = async ({ routes: picked, markSpoilers }: RouteScanSelection) => {
    if (!scanMap) return;
    // Proposed routes already on the list keep their id and are linked to the script.
    const idByKey = new Map<string, string>();
    for (const p of scanMap.routes) {
      const existing = routes.find(
        (r) => routeIdentity(r.route_name, r.character_id) === routeIdentity(p.name, p.character_id)
      );
      if (existing) idByKey.set(p.key, existing.id);
    }
    // Link routes already on the list to the script, so progress can find them from now on.
    const relinked: GameRoute[] = routes
      .filter((r) => !r.script_key)
      .flatMap((r) => {
        const p = scanMap.routes.find((x) => idByKey.get(x.key) === r.id);
        return p ? [{ ...r, script_key: p.key }] : [];
      });
    const knownChar = (id?: string | null) => (id && characters.some((c) => c.id === id) ? id : null);
    const baseOrder = routes.reduce((max, r) => Math.max(max, r.sort_order), -1) + 1;
    const newRoutes: GameRoute[] = picked.map((p, i) => {
      const id = newId('route');
      idByKey.set(p.key, id);
      return {
        id,
        game_id: game.id,
        character_id: knownChar(p.character_id),
        route_name: p.name,
        ending_type: p.ending_type in ENDING_LABEL ? p.ending_type : 'other',
        status: 'unlocked',
        sort_order: baseOrder + i,
        notes: null,
        save_file_path: null,
        save_slot_id: null,
        save_name: null,
        save_checkpoint_type: null,
        // The shared opening is not a secret, and nor is a route you've already started.
        is_spoiler: markSpoilers && p.key !== 'common' && p.key !== 'main' && !p.seen_labels,
        script_key: p.key,
        // Finished in the game already: no need to tick it by hand.
        ...(p.finished ? { status: 'completed' } : {}),
      };
    });
    setBusy(true);
    const ok = await onAddMany([...newRoutes, ...relinked], []);
    setBusy(false);
    if (ok) setScanMap(null);
  };

  const canLoad = Boolean(caps.continue_supported && onLoadSave);
  const charById = useMemo(() => new Map(characters.map((c) => [c.id, c])), [characters]);
  const routeById = useMemo(() => new Map(routes.map((r) => [r.id, r])), [routes]);

  const choicesByRoute = useMemo(() => {
    const map = new Map<string, GameRouteChoice[]>();
    const loose: GameRouteChoice[] = [];
    for (const c of [...choices].sort((a, b) => a.sort_order - b.sort_order)) {
      if (c.route_id && routeById.has(c.route_id)) {
        map.set(c.route_id, [...(map.get(c.route_id) ?? []), c]);
      } else {
        loose.push(c);
      }
    }
    return { map, loose };
  }, [choices, routeById]);

  // One section per character, story-wide routes first: the grouping is the structure,
  // so nobody has to read a badge on every row to see whose route it is.
  const groups = useMemo(() => {
    const sorted = [...routes].sort((a, b) => a.sort_order - b.sort_order);
    const out: Array<{ key: string; char: GameCharacter | null; routes: GameRoute[] }> = [];
    const story = sorted.filter((r) => !r.character_id || !charById.has(r.character_id));
    if (story.length > 0) out.push({ key: 'story', char: null, routes: story });
    for (const c of characters) {
      const own = sorted.filter((r) => r.character_id === c.id);
      if (own.length > 0) out.push({ key: c.id, char: c, routes: own });
    }
    return out;
  }, [routes, characters, charById]);

  const reached = routes.filter((r) => r.status === 'completed').length;

  // "Not met" only means something once something records who has been met (a Ren'Py save
  // scan, or the reader ticking characters off). Without that every character is unmet and
  // every character route would be hidden, so the rule stays off.
  const hasMetTracking = useMemo(
    () => characters.some((c) => c.is_met && c.role !== 'protagonist'),
    [characters]
  );
  const outcomesHidden = spoilerPolicy !== 'off';

  const isCharConcealed = (c: GameCharacter | null | undefined) =>
    Boolean(c && spoilerPolicy !== 'off' && hasMetTracking && !c.is_met && c.role !== 'protagonist');

  // What counts as a spoiler is the reader's call per route, never inferred from the kind:
  // a bad ending is not a secret in most games, and a plainly named branch can be one.
  // A route you have reached is never hidden from you.
  const isRouteHidden = (r: GameRoute) =>
    spoilerPolicy !== 'off' &&
    !revealedRoutes[r.id] &&
    r.status !== 'completed' &&
    (spoilerPolicy === 'unreached' ||
      Boolean(r.is_spoiler) ||
      isCharConcealed(r.character_id ? charById.get(r.character_id) : null));

  // Numbered so hidden rows can be told apart without leaking the name or the kind.
  const hiddenOrdinal = new Map<string, number>();
  for (const g of groups) {
    for (const r of g.routes) if (isRouteHidden(r)) hiddenOrdinal.set(r.id, hiddenOrdinal.size + 1);
  }
  const hiddenRouteName = (r: GameRoute) =>
    hiddenOrdinal.size > 1 ? `Hidden route ${hiddenOrdinal.get(r.id) ?? ''}`.trim() : 'Hidden route';

  const savedSlotFor = (slotId?: string | null) => (slotId ? saves.find((s) => slotKey(s) === slotId) : undefined);

  // Progress read from the game, matched by the scan key a route was added with, or else by
  // name and character for routes added before that existed.
  const progressOf = (r: GameRoute) => {
    if (!progress?.found) return undefined;
    return (
      progress.routes.find((p) => r.script_key && p.key === r.script_key) ??
      progress.routes.find(
        (p) => !r.script_key && routeIdentity(p.name, p.character_id) === routeIdentity(r.route_name, r.character_id)
      )
    );
  };

  // ---- a route for each main character --------------------------------------

  const leads = useMemo(() => characters.filter((c) => c.role === 'primary' || c.role === 'main'), [characters]);
  const hasRoute = (c: GameCharacter) => routes.some((r) => r.character_id === c.id);
  const hasStoryRoute = routes.some((r) => !r.character_id);
  const [castPicked, setCastPicked] = useState<Record<string, boolean>>({});
  const [castCommon, setCastCommon] = useState(false);

  const openCast = () => {
    setCastPicked(Object.fromEntries(leads.map((c) => [c.id, !hasRoute(c)])));
    setCastCommon(!hasStoryRoute);
    setCastOpen(true);
  };

  const castRoutes = (): GameRoute[] => {
    const base = routes.reduce((max, r) => Math.max(max, r.sort_order), -1) + 1;
    const blank = { game_id: game.id, status: 'unlocked', notes: null, save_file_path: null, save_slot_id: null, save_name: null, save_checkpoint_type: null };
    const out: GameRoute[] = [];
    if (castCommon && !hasStoryRoute) {
      out.push({ ...blank, id: newId('route'), character_id: null, route_name: 'Common route', ending_type: 'other', sort_order: base, is_spoiler: false });
    }
    for (const c of leads) {
      if (!castPicked[c.id] || hasRoute(c)) continue;
      out.push({
        ...blank,
        id: newId('route'),
        character_id: c.id,
        route_name: `${c.name} route`,
        ending_type: 'other',
        sort_order: base + out.length,
        // Who has a route can be a spoiler of its own: hide the ones for people not met yet.
        is_spoiler: hasMetTracking && !c.is_met,
      });
    }
    return out;
  };

  const submitCast = async () => {
    const list = castRoutes();
    if (list.length === 0) return;
    setBusy(true);
    const ok = await onAddMany(list, []);
    setBusy(false);
    if (ok) setCastOpen(false);
  };

  // ---- route editor -------------------------------------------------------

  const openRouteEditor = (r?: GameRoute, characterId = '') => {
    setConfirmDelete(false);
    setRouteDraft(
      r
        ? {
            id: r.id,
            name: r.route_name,
            characterId: r.character_id && charById.has(r.character_id) ? r.character_id : '',
            type: endingKey(r.ending_type),
            notes: r.notes || '',
            isSpoiler: Boolean(r.is_spoiler),
            saveId: savedSlotFor(r.save_slot_id)?.id ?? (r.save_slot_id ? KEEP_SAVE : ''),
            checkpoint: r.save_checkpoint_type || 'start',
          }
        : {
            id: null,
            name: '',
            characterId,
            type: 'other',
            notes: '',
            isSpoiler: false,
            saveId: '',
            checkpoint: 'start',
          }
    );
  };

  const onRouteNameChange = (name: string) => {
    if (!routeDraft) return;
    let characterId = routeDraft.characterId;
    // Typing "Aria route" on a new route picks Aria, saving a trip to the second field.
    if (!routeDraft.id && !characterId && name.trim().length >= 3) {
      const lower = name.toLowerCase();
      const match = characters.find((c) => {
        const full = c.name.toLowerCase();
        const first = full.split(' ')[0];
        return (full.length >= 3 && lower.includes(full)) || (first.length >= 3 && lower.includes(first));
      });
      if (match) characterId = match.id;
    }
    setRouteDraft({ ...routeDraft, name, characterId });
  };

  const submitRoute = async (e: FormEvent) => {
    e.preventDefault();
    if (!routeDraft || !routeDraft.name.trim()) return;
    const existing = routeDraft.id ? routeById.get(routeDraft.id) : undefined;
    const slot = saves.find((s) => s.id === routeDraft.saveId);
    const keep = routeDraft.saveId === KEEP_SAVE && existing;
    const route: GameRoute = {
      id: existing?.id ?? newId('route'),
      game_id: game.id,
      status: existing?.status ?? 'unlocked',
      sort_order: existing?.sort_order ?? routes.reduce((max, r) => Math.max(max, r.sort_order), -1) + 1,
      route_name: routeDraft.name.trim(),
      character_id: routeDraft.characterId || null,
      ending_type: routeDraft.type,
      notes: routeDraft.notes.trim() || null,
      is_spoiler: routeDraft.isSpoiler,
      save_slot_id: slot ? slotKey(slot) : keep ? existing.save_slot_id : null,
      save_name: slot ? slotName(slot) : keep ? existing.save_name : null,
      save_file_path: slot ? slot.file_path : keep ? existing.save_file_path : null,
      save_checkpoint_type: slot || keep ? routeDraft.checkpoint : null,
    };
    setBusy(true);
    const ok = await onSaveRoute(route);
    setBusy(false);
    if (ok) setRouteDraft(null);
  };

  const deleteRoute = async () => {
    if (!routeDraft?.id) return;
    setBusy(true);
    const ok = await onDeleteRoute(routeDraft.id);
    setBusy(false);
    if (ok) setRouteDraft(null);
  };

  const toggleReached = (r: GameRoute) =>
    void onSaveRoute({ ...r, status: r.status === 'completed' ? 'unlocked' : 'completed' });

  // ---- decision editor ----------------------------------------------------

  const openChoiceEditor = (c?: GameRouteChoice, routeId = '') => {
    setConfirmDelete(false);
    setChoiceDraft(
      c
        ? {
            id: c.id,
            text: c.choice_text,
            type: effectKey(c.choice_type),
            routeId: c.route_id && routeById.has(c.route_id) ? c.route_id : '',
            outcome: c.consequence_notes || '',
            saveId: savedSlotFor(c.save_slot_id)?.id ?? (c.save_slot_id ? KEEP_SAVE : ''),
          }
        : { id: null, text: '', type: 'good', routeId, outcome: '', saveId: '' }
    );
  };

  const submitChoice = async (e: FormEvent) => {
    e.preventDefault();
    if (!choiceDraft || !choiceDraft.text.trim()) return;
    const existing = choiceDraft.id ? choices.find((c) => c.id === choiceDraft.id) : undefined;
    const slot = saves.find((s) => s.id === choiceDraft.saveId);
    const route = choiceDraft.routeId ? routeById.get(choiceDraft.routeId) : undefined;
    const choice: GameRouteChoice = {
      id: existing?.id ?? newId('choice'),
      game_id: game.id,
      sort_order: existing?.sort_order ?? choices.reduce((max, c) => Math.max(max, c.sort_order), -1) + 1,
      route_id: route?.id ?? null,
      // The character follows the route; a decision with no route keeps whatever it had.
      character_id: route ? route.character_id ?? null : existing?.character_id ?? null,
      choice_text: choiceDraft.text.trim(),
      choice_type: choiceDraft.type,
      consequence_notes: choiceDraft.outcome.trim() || null,
      save_slot_id: slot ? slotKey(slot) : choiceDraft.saveId === KEEP_SAVE ? existing?.save_slot_id ?? null : null,
    };
    setBusy(true);
    const ok = await onSaveChoice(choice);
    setBusy(false);
    if (ok) {
      if (choice.route_id) setOpenDecisions((o) => ({ ...o, [choice.route_id as string]: true }));
      setChoiceDraft(null);
    }
  };

  const deleteChoice = async () => {
    if (!choiceDraft?.id) return;
    setBusy(true);
    const ok = await onDeleteChoice(choiceDraft.id);
    setBusy(false);
    if (ok) setChoiceDraft(null);
  };

  // ---- pieces -------------------------------------------------------------

  const renderDecision = (c: GameRouteChoice) => {
    const outcomeHidden = Boolean(c.consequence_notes) && outcomesHidden && !revealedOutcomes[c.id];
    const slot = savedSlotFor(c.save_slot_id);
    return (
      <li key={c.id} className={`rt-decision rt-effect-${effectKey(c.choice_type)}`}>
        <span className="rt-effect">{EFFECT_LABEL[effectKey(c.choice_type)]}</span>
        <div className="rt-decision-text">
          <span className="rt-choice">“{c.choice_text}”</span>
          {c.consequence_notes &&
            (outcomeHidden ? (
              <button
                type="button"
                className="rt-btn rt-btn-reveal"
                onClick={() => setRevealedOutcomes((o) => ({ ...o, [c.id]: true }))}
              >
                <IconEye size={12} /> Show outcome
              </button>
            ) : (
              <span className="rt-outcome">{c.consequence_notes}</span>
            ))}
        </div>
        <div className="rt-row-actions">
          {c.save_slot_id && canLoad && (
            <button
              type="button"
              className="rt-btn"
              title={showSaves ? `Continue from the save “${slot ? slotName(slot) : c.save_slot_id}”` : 'Continue from the attached save'}
              aria-label={`Load the save for “${c.choice_text}”`}
              onClick={() => onLoadSave?.(c.save_slot_id as string)}
            >
              <IconPlay size={11} /> Load save
            </button>
          )}
          <button
            type="button"
            className="rt-btn"
            aria-label={`Edit decision “${c.choice_text}”`}
            onClick={() => openChoiceEditor(c)}
          >
            <IconEdit size={12} /> Edit
          </button>
        </div>
      </li>
    );
  };

  const renderRoute = (r: GameRoute) => {
    const done = r.status === 'completed';
    const hidden = isRouteHidden(r);
    const name = hidden ? hiddenRouteName(r) : r.route_name;
    const decisions = choicesByRoute.map.get(r.id) ?? [];
    const open = Boolean(openDecisions[r.id]) && !hidden;
    return (
      <li key={r.id} className={`rt-route${done ? ' is-reached' : ''}${hidden ? ' is-hidden' : ''}`}>
        <div className="rt-route-main">
          <input
            type="checkbox"
            className="rt-check"
            checked={done}
            onChange={() => toggleReached(r)}
            aria-label={`Reached: ${name}`}
            title={done ? 'Reached. Click to undo.' : 'Mark as reached'}
          />
          <div className="rt-route-text">
            <span className="rt-route-name">{name}</span>
            {!hidden && endingKey(r.ending_type) !== 'other' && (
              <span className={`rt-ending rt-ending-${endingKey(r.ending_type)}`}>
                {ENDING_LABEL[endingKey(r.ending_type)]}
              </span>
            )}
            {!hidden && progressOf(r) && <RouteProgressNote row={progressOf(r)!} done={done} onMark={() => toggleReached(r)} />}
            {!hidden && r.is_spoiler && !done && (
              <span className="rt-muted" title="You marked this route as a spoiler">
                Marked spoiler
              </span>
            )}
            {hidden && decisions.length > 0 && (
              <span className="rt-muted">{plural(decisions.length, 'decision')} hidden</span>
            )}
            {!hidden && r.notes && <p className="rt-route-notes">{r.notes}</p>}
            {!hidden && r.save_slot_id && (
              <div className="rt-route-meta">
                <span
                  className="rt-save"
                  title={`${CHECKPOINT_LABEL[r.save_checkpoint_type || ''] ?? 'Save'}: ${showSaves ? r.save_name || r.save_slot_id : 'Attached save'}`}
                >
                  <IconSave size={12} />
                  <span className="rt-save-name">{showSaves ? r.save_name || r.save_slot_id : 'Attached save'}</span>
                  {canLoad && (
                    <button
                      type="button"
                      className="rt-btn rt-btn-accent"
                      aria-label={`Load the save for ${r.route_name}`}
                      onClick={() => onLoadSave?.(r.save_slot_id as string)}
                    >
                      <IconPlay size={11} /> Load
                    </button>
                  )}
                </span>
              </div>
            )}
          </div>
          <div className="rt-row-actions">
            {hidden ? (
              <button
                type="button"
                className="rt-btn rt-btn-reveal"
                aria-label={`Reveal: ${name}`}
                onClick={() => setRevealedRoutes((o) => ({ ...o, [r.id]: true }))}
              >
                <IconEye size={12} /> Reveal
              </button>
            ) : (
              <>
                {decisions.length > 0 && (
                  <button
                    type="button"
                    className="rt-btn"
                    aria-expanded={open}
                    onClick={() => setOpenDecisions((o) => ({ ...o, [r.id]: !o[r.id] }))}
                  >
                    {open ? <IconChevronUp size={12} /> : <IconChevronDown size={12} />}
                    {plural(decisions.length, 'decision')}
                  </button>
                )}
                <button
                  type="button"
                  className="rt-btn"
                  aria-label={`Edit ${r.route_name}`}
                  onClick={() => openRouteEditor(r)}
                >
                  <IconEdit size={12} /> Edit
                </button>
              </>
            )}
          </div>
        </div>
        {open && (
          <div className="rt-decisions">
            <ul className="rt-decision-list">{decisions.map(renderDecision)}</ul>
            <button type="button" className="rt-btn rt-btn-quiet" onClick={() => openChoiceEditor(undefined, r.id)}>
              <IconPlus size={12} /> Add decision
            </button>
          </div>
        )}
      </li>
    );
  };

  const saveOptions = (current: string) => (
    <>
      <option value="">No save</option>
      {current === KEEP_SAVE && <option value={KEEP_SAVE}>Keep the attached save</option>}
      {saves.map((s) => (
        <option key={s.id} value={s.id}>
          {visibleSlot(s)}
        </option>
      ))}
    </>
  );

  const isEmpty = routes.length === 0 && choices.length === 0;
  const finishedUnticked = routes.filter((r) => r.status !== 'completed' && progressOf(r)?.finished);

  return (
    <section className="panel routes-panel rt-panel" aria-label="Routes & Endings">
      <header className="rt-head">
        <div className="rt-head-text">
          <h3>Routes &amp; Endings</h3>
          {routes.length > 0 ? (
            <div className="rt-progress">
              <div
                className="rt-progress-track"
                role="progressbar"
                aria-label="Routes reached"
                aria-valuemin={0}
                aria-valuemax={routes.length}
                aria-valuenow={reached}
              >
                <div className="rt-progress-fill" style={{ width: `${(reached / routes.length) * 100}%` }} />
              </div>
              <span className="rt-progress-label">
                {reached} of {routes.length} reached
              </span>
            </div>
          ) : (
            <p className="panel-lead">Keep track of the routes and endings you’ve reached, and the choices that led there.</p>
          )}
        </div>
        {(!isEmpty || hasGuide) && (
          <div className="rt-head-actions">
            <label className="rt-spoiler-select">
              <span>Spoilers</span>
              <select
                value={spoilerPolicy}
                onChange={(e) => onSpoilerPolicyChange(e.target.value as RouteSpoilerPolicy)}
              >
                {SPOILER_OPTIONS.map((o) => (
                  <option key={o.value} value={o.value}>
                    {o.label}
                  </option>
                ))}
              </select>
            </label>
            {finishedUnticked.length > 0 && (
              <button
                type="button"
                className="rt-btn rt-btn-tall rt-btn-finished"
                title="These routes are finished according to the game’s own progress file"
                onClick={() => finishedUnticked.forEach((r) => toggleReached(r))}
              >
                <IconCheck size={13} /> Mark {plural(finishedUnticked.length, 'finished route')} as reached
              </button>
            )}
            {onClearAll && !isEmpty && (
              <button
                type="button"
                className="rt-btn rt-btn-tall rt-btn-reset"
                onClick={openReset}
                disabled={busy}
                title="Remove every route and decision you’ve tracked for this game"
              >
                <IconTrash size={12} /> Reset routes…
              </button>
            )}
            <MenuButton
              label="Add"
              className="btn-primary rt-btn-primary"
              items={[
                { label: 'Route…', onSelect: () => openRouteEditor() },
                { label: 'Decision…', onSelect: () => openChoiceEditor() },
                ...(canScan
                  ? [{
                      label: protectedArchives
                        ? 'Routes from the game files (protected archives)'
                        : scanning
                          ? 'Reading the scripts…'
                          : 'Routes from the game files…',
                      onSelect: () => void runScan(),
                      divider: true,
                      disabled: scanning || protectedArchives,
                    }]
                  : []),
                // Offered only while someone still lacks a route: otherwise it opens a dialog with nothing to add.
                ...(leads.some((c) => !hasRoute(c))
                  ? [{ label: 'A route for each main character…', onSelect: openCast, divider: !canScan }]
                  : []),
              ]}
            >
              <IconPlus size={13} /> Add <IconChevronDown size={12} />
            </MenuButton>
          </div>
        )}
      </header>

      {lastReset && (
        <div className="rt-undo-banner" role="status">
          <span>
            Routes reset. Removed {plural(lastReset.routes.length, 'route')} and{' '}
            {plural(lastReset.choices.length, 'decision')}.
          </span>
          {onRestore && (
            <button type="button" className="btn-primary" onClick={() => void undoReset()} disabled={busy}>
              Undo
            </button>
          )}
          <button
            type="button"
            className="btn-ghost"
            onClick={() => setLastReset(null)}
            disabled={busy}
            aria-label="Dismiss"
          >
            Dismiss
          </button>
        </div>
      )}

      {hasGuide && (
        <div
          className="rt-views"
          role="tablist"
          aria-label="Routes view"
          onKeyDown={(e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
            e.preventDefault();
            const next = view === 'routes' ? 'guide' : 'routes';
            setView(next);
            document.getElementById(`rt-tab-${next}`)?.focus();
          }}
        >
          <button
            type="button"
            role="tab"
            id="rt-tab-routes"
            aria-selected={view === 'routes'}
            aria-controls="rt-view-panel"
            tabIndex={view === 'routes' ? 0 : -1}
            className="rt-view-tab"
            onClick={() => setView('routes')}
          >
            Your routes <span className="rt-view-count">{routes.length}</span>
          </button>
          <button
            type="button"
            role="tab"
            id="rt-tab-guide"
            aria-selected={view === 'guide'}
            aria-controls="rt-view-panel"
            tabIndex={view === 'guide' ? 0 : -1}
            className="rt-view-tab"
            onClick={() => setView('guide')}
          >
            Choice guide{' '}
            <span className="rt-view-count">
              {guide!.progress_found
                ? `${guide!.decisions.filter((d) => d.seen).length}/${guide!.decisions.length}`
                : guide!.decisions.length}
            </span>
          </button>
        </div>
      )}

      <div id="rt-view-panel" role={hasGuide ? 'tabpanel' : undefined} aria-labelledby={hasGuide ? `rt-tab-${view}` : undefined}>
      {hasGuide && view === 'guide' ? (
        <ChoiceGuide guide={guide!} spoilerPolicy={spoilerPolicy} />
      ) : loading && isEmpty ? (
        <p className="rt-empty">Loading routes…</p>
      ) : isEmpty ? (
        <div className="rt-empty">
          <IconGitBranch size={28} />
          <h4>No routes yet</h4>
          <p>Pick how you’d like to start. You can add, rename or delete routes at any time.</p>
          <div className="rt-start-options">
            {canScan && (
              <button
                type="button"
                className={`rt-start-option${protectedArchives ? '' : ' is-primary'}`}
                onClick={() => void runScan()}
                disabled={scanning || protectedArchives}
                title={protectedArchives ? 'Unavailable: this title uses protected archives' : undefined}
              >
                <IconSearch size={18} />
                <span>
                  <strong>{scanning ? 'Reading the scripts…' : 'Find routes in the game files'}</strong>
                  <span>
                    {protectedArchives
                      ? 'Unavailable: this title uses protected archives.'
                      : 'VNCove reads this game’s scripts and suggests routes and key choices for you to review.'}
                  </span>
                </span>
              </button>
            )}
            {leads.length > 0 && (
              <button type="button" className={`rt-start-option${canScan && !protectedArchives ? '' : ' is-primary'}`} onClick={openCast}>
                <IconSparkles size={18} />
                <span>
                  <strong>A route for each main character</strong>
                  <span>One route per lead, named after them. Best for dating sims and otome games.</span>
                </span>
              </button>
            )}
            <button
              type="button"
              className={`rt-start-option${(canScan && !protectedArchives) || leads.length > 0 ? '' : ' is-primary'}`}
              onClick={() => openRouteEditor()}
            >
              <IconPlus size={18} />
              <span>
                <strong>Add routes by hand</strong>
                <span>Start empty and add each route or ending as you find it.</span>
              </span>
            </button>
          </div>
        </div>
      ) : (
        <div className="rt-groups">
          {groups.map((g) => {
            const concealed = isCharConcealed(g.char);
            const title = g.char ? (concealed ? '??? (Not met)' : g.char.name) : 'Story';
            const done = g.routes.filter((r) => r.status === 'completed').length;
            const headingId = `rt-group-${g.key}`;
            return (
              <section key={g.key} className="rt-group" aria-labelledby={headingId}>
                <header className="rt-group-head">
                  {g.char &&
                    (g.char.image_url && !concealed && !g.char.image_url.startsWith('composite:') ? (
                      <img src={toAssetUrl(g.char.image_url) || undefined} alt="" className="rt-avatar" />
                    ) : (
                      <span className={`rt-avatar${concealed ? ' is-concealed' : ''}`} aria-hidden>
                        {concealed ? '?' : (g.char.name[0] || '?').toUpperCase()}
                      </span>
                    ))}
                  <h4 id={headingId}>{title}</h4>
                  <span className="rt-group-count">
                    {done === g.routes.length && <IconCheck size={11} />} {done}/{g.routes.length} reached
                  </span>
                </header>
                <ul className="rt-route-list">{g.routes.map(renderRoute)}</ul>
              </section>
            );
          })}

          {choicesByRoute.loose.length > 0 && (
            <section className="rt-group" aria-labelledby="rt-group-loose">
              <header className="rt-group-head">
                <h4 id="rt-group-loose">Other decisions</h4>
                <span className="rt-group-count">Not tied to a route</span>
              </header>
              <ul className="rt-decision-list">{choicesByRoute.loose.map(renderDecision)}</ul>
            </section>
          )}
        </div>
      )}
      </div>

      {/* The detail page animates with a transform, which would trap a fixed overlay inside
          the panel; portal the dialogs to <body> so they centre on the window. */}
      {createPortal(
        <>
          <ModalDialog
            isOpen={resetOpen}
            title="Reset all routes?"
            subtitle={`This clears your route tracking for ${game.title}.`}
            onClose={() => setResetOpen(false)}
            busy={busy}
            className="rt-dialog rt-reset-dialog"
          >
            {resetOpen && (
              <div className="rt-form">
                <div className="rt-reset-warning" role="alert">
                  <strong>This will delete:</strong>
                  <ul>
                    <li>
                      {plural(resetSummary.routes, 'route')}
                      {resetSummary.reached > 0 && `, ${resetSummary.reached} marked as reached`}
                    </li>
                    <li>{plural(resetSummary.decisions, 'decision')}</li>
                    {resetSummary.withNotes > 0 && (
                      <li>
                        Your notes on {resetSummary.withNotes}{' '}
                        {resetSummary.withNotes === 1 ? 'route or decision' : 'routes and decisions'}
                      </li>
                    )}
                    {resetSummary.withSaves > 0 && (
                      <li>{plural(resetSummary.withSaves, 'link')} to a save (the saves themselves are kept)</li>
                    )}
                  </ul>
                </div>
                <p className="rt-hint rt-reset-safe">
                  Not affected: your game saves, the game’s files, the character list, and the Choice guide read from
                  the game’s scripts. You can undo this right after, until you leave this page.
                </p>
                <label className="rt-checkbox">
                  <input
                    type="checkbox"
                    data-autofocus
                    checked={resetAck}
                    onChange={(e) => setResetAck(e.target.checked)}
                  />
                  <span>I understand my route tracking for this game will be removed.</span>
                </label>
                <div className="rt-form-actions">
                  <span className="rt-spacer" />
                  <button type="button" className="btn-ghost" onClick={() => setResetOpen(false)} disabled={busy}>
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn-primary rt-btn-danger"
                    disabled={busy || !resetAck}
                    onClick={() => void confirmReset()}
                  >
                    {busy ? 'Resetting…' : 'Reset routes'}
                  </button>
                </div>
              </div>
            )}
          </ModalDialog>
          <ModalDialog
            isOpen={castOpen}
            title="A route for each main character"
            subtitle="Pick who gets a route. Each one is named after the character; rename it any time."
            onClose={() => setCastOpen(false)}
            busy={busy}
            className="rt-dialog"
          >
            {castOpen && (
              <div className="rt-form">
                <fieldset className="rt-scan-group">
                  <legend>Characters</legend>
                  <ul className="rt-scan-list">
                    {leads.map((c, i) => {
                      const already = hasRoute(c);
                      const unmet = hasMetTracking && !c.is_met;
                      return (
                        <li key={c.id}>
                          <label className="rt-checkbox">
                            <input
                              type="checkbox"
                              data-autofocus={i === leads.findIndex((x) => !hasRoute(x)) ? true : undefined}
                              checked={already || Boolean(castPicked[c.id])}
                              disabled={already}
                              onChange={(e) => setCastPicked({ ...castPicked, [c.id]: e.target.checked })}
                            />
                            <span>
                              {unmet && spoilerPolicy !== 'off' ? '??? (Not met)' : c.name}
                              <span className="rt-hint">
                                {already
                                  ? 'Already has a route.'
                                  : unmet
                                    ? 'Not met yet, so the route is marked as a spoiler.'
                                    : c.role === 'primary'
                                      ? 'Lead'
                                      : 'Main cast'}
                              </span>
                            </span>
                          </label>
                        </li>
                      );
                    })}
                  </ul>
                </fieldset>
                {!hasStoryRoute && (
                  <label className="rt-checkbox">
                    <input type="checkbox" checked={castCommon} onChange={(e) => setCastCommon(e.target.checked)} />
                    <span>
                      Also add a common route
                      <span className="rt-hint">The shared opening every route starts from.</span>
                    </span>
                  </label>
                )}
                <div className="rt-form-actions">
                  <span className="rt-spacer" />
                  <button type="button" className="btn-ghost" onClick={() => setCastOpen(false)} disabled={busy}>
                    Cancel
                  </button>
                  <button
                    type="button"
                    className="btn-primary"
                    disabled={busy || castRoutes().length === 0}
                    onClick={() => void submitCast()}
                  >
                    {castRoutes().length === 0 ? 'Nothing to add' : `Add ${plural(castRoutes().length, 'route')}`}
                  </button>
                </div>
              </div>
            )}
          </ModalDialog>
          <RouteScanDialog
            map={scanMap}
            characters={characters}
            existingRoutes={routes}
            busy={busy}
            onClose={() => setScanMap(null)}
            onApply={(selection) => void applyScan(selection)}
          />
          <ModalDialog
            isOpen={routeDraft !== null}
            title={routeDraft?.id ? 'Edit route' : 'Add route'}
            onClose={() => setRouteDraft(null)}
            busy={busy}
            className="rt-dialog"
          >
            {routeDraft && (
              <form className="rt-form" onSubmit={(e) => void submitRoute(e)}>
                <div className="rt-field">
                  <label htmlFor="rt-route-name">Name (required)</label>
                  <input
                    id="rt-route-name"
                    type="text"
                    data-autofocus
                    required
                    value={routeDraft.name}
                    onChange={(e) => onRouteNameChange(e.target.value)}
                  />
                  <p className="rt-hint">For example “Aria route”, “Friendship ending” or “Chapter 3 branch”.</p>
                </div>
                <div className="rt-field-row">
                  <div className="rt-field">
                    <label htmlFor="rt-route-char">Character</label>
                    <select
                      id="rt-route-char"
                      value={routeDraft.characterId}
                      onChange={(e) => setRouteDraft({ ...routeDraft, characterId: e.target.value })}
                    >
                      <option value="">Story (no character)</option>
                      {characters.map((c) => (
                        <option key={c.id} value={c.id}>
                          {c.name}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="rt-field">
                    <label htmlFor="rt-route-type">Kind</label>
                    <select
                      id="rt-route-type"
                      value={routeDraft.type}
                      onChange={(e) => setRouteDraft({ ...routeDraft, type: e.target.value })}
                    >
                      {Object.entries(ENDING_LABEL).map(([value, label]) => (
                        <option key={value} value={value}>
                          {label}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
                <div className="rt-field">
                  <label htmlFor="rt-route-notes">Notes</label>
                  <textarea
                    id="rt-route-notes"
                    rows={2}
                    value={routeDraft.notes}
                    onChange={(e) => setRouteDraft({ ...routeDraft, notes: e.target.value })}
                  />
                </div>
                <label className="rt-checkbox">
                  <input
                    type="checkbox"
                    checked={routeDraft.isSpoiler}
                    onChange={(e) => setRouteDraft({ ...routeDraft, isSpoiler: e.target.checked })}
                  />
                  <span>
                    This route is a spoiler
                    <span className="rt-hint">Hidden until you reach it, unless spoilers are set to “Show everything”.</span>
                  </span>
                </label>
                {(saves.length > 0 || routeDraft.saveId === KEEP_SAVE) && (
                  <div className="rt-field-row">
                    <div className="rt-field">
                      <label htmlFor="rt-route-save">Attached save</label>
                      <select
                        id="rt-route-save"
                        value={routeDraft.saveId}
                        onChange={(e) => setRouteDraft({ ...routeDraft, saveId: e.target.value })}
                      >
                        {saveOptions(routeDraft.saveId)}
                      </select>
                    </div>
                    {routeDraft.saveId && (
                      <div className="rt-field">
                        <label htmlFor="rt-route-checkpoint">The save is at the</label>
                        <select
                          id="rt-route-checkpoint"
                          value={routeDraft.checkpoint}
                          onChange={(e) => setRouteDraft({ ...routeDraft, checkpoint: e.target.value })}
                        >
                          {Object.entries(CHECKPOINT_LABEL).map(([value, label]) => (
                            <option key={value} value={value}>
                              {label}
                            </option>
                          ))}
                        </select>
                      </div>
                    )}
                  </div>
                )}
                {confirmDelete ? (
                  <div className="rt-form-actions rt-confirm" role="alert">
                    <span>
                      Delete this route?
                      {(choicesByRoute.map.get(routeDraft.id || '')?.length ?? 0) > 0 &&
                        ' Its decisions move to Other decisions.'}
                    </span>
                    <span className="rt-spacer" />
                    <button type="button" className="btn-ghost" onClick={() => setConfirmDelete(false)} disabled={busy}>
                      Keep
                    </button>
                    <button type="button" className="btn-primary rt-btn-danger" onClick={() => void deleteRoute()} disabled={busy}>
                      Delete route
                    </button>
                  </div>
                ) : (
                  <div className="rt-form-actions">
                    {routeDraft.id && (
                      <button type="button" className="btn-ghost rt-delete" onClick={() => setConfirmDelete(true)} disabled={busy}>
                        <IconTrash size={13} /> Delete
                      </button>
                    )}
                    <span className="rt-spacer" />
                    <button type="button" className="btn-ghost" onClick={() => setRouteDraft(null)} disabled={busy}>
                      Cancel
                    </button>
                    <button type="submit" className="btn-primary" disabled={busy || !routeDraft.name.trim()}>
                      {routeDraft.id ? 'Save changes' : 'Add route'}
                    </button>
                  </div>
                )}
              </form>
            )}
          </ModalDialog>

          <ModalDialog
            isOpen={choiceDraft !== null}
            title={choiceDraft?.id ? 'Edit decision' : 'Add decision'}
            onClose={() => setChoiceDraft(null)}
            busy={busy}
            className="rt-dialog"
          >
            {choiceDraft && (
              <form className="rt-form" onSubmit={(e) => void submitChoice(e)}>
                <div className="rt-field">
                  <label htmlFor="rt-choice-text">What you chose (required)</label>
                  <input
                    id="rt-choice-text"
                    type="text"
                    data-autofocus
                    required
                    value={choiceDraft.text}
                    onChange={(e) => setChoiceDraft({ ...choiceDraft, text: e.target.value })}
                  />
                  <p className="rt-hint">The option as the game words it, for example “Take his hand”.</p>
                </div>
                <div className="rt-field-row">
                  <div className="rt-field">
                    <label htmlFor="rt-choice-route">Leads to</label>
                    <select
                      id="rt-choice-route"
                      value={choiceDraft.routeId}
                      onChange={(e) => setChoiceDraft({ ...choiceDraft, routeId: e.target.value })}
                    >
                      <option value="">Not tied to a route</option>
                      {groups.flatMap((g) => g.routes).map((r) => (
                        <option key={r.id} value={r.id}>
                          {isRouteHidden(r) ? hiddenRouteName(r) : r.route_name}
                        </option>
                      ))}
                    </select>
                  </div>
                  <div className="rt-field">
                    <label htmlFor="rt-choice-type">Effect</label>
                    <select
                      id="rt-choice-type"
                      value={choiceDraft.type}
                      onChange={(e) => setChoiceDraft({ ...choiceDraft, type: e.target.value })}
                    >
                      {Object.entries(EFFECT_LABEL).map(([value, label]) => (
                        <option key={value} value={value}>
                          {label}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>
                <div className="rt-field">
                  <label htmlFor="rt-choice-outcome">What happened</label>
                  <input
                    id="rt-choice-outcome"
                    type="text"
                    value={choiceDraft.outcome}
                    onChange={(e) => setChoiceDraft({ ...choiceDraft, outcome: e.target.value })}
                  />
                  <p className="rt-hint">Kept behind “Show outcome” while spoilers are hidden.</p>
                </div>
                {(saves.length > 0 || choiceDraft.saveId === KEEP_SAVE) && (
                  <div className="rt-field">
                    <label htmlFor="rt-choice-save">Save made just before choosing</label>
                    <select
                      id="rt-choice-save"
                      value={choiceDraft.saveId}
                      onChange={(e) => setChoiceDraft({ ...choiceDraft, saveId: e.target.value })}
                    >
                      {saveOptions(choiceDraft.saveId)}
                    </select>
                  </div>
                )}
                {confirmDelete ? (
                  <div className="rt-form-actions rt-confirm" role="alert">
                    <span>Delete this decision?</span>
                    <span className="rt-spacer" />
                    <button type="button" className="btn-ghost" onClick={() => setConfirmDelete(false)} disabled={busy}>
                      Keep
                    </button>
                    <button type="button" className="btn-primary rt-btn-danger" onClick={() => void deleteChoice()} disabled={busy}>
                      Delete decision
                    </button>
                  </div>
                ) : (
                  <div className="rt-form-actions">
                    {choiceDraft.id && (
                      <button type="button" className="btn-ghost rt-delete" onClick={() => setConfirmDelete(true)} disabled={busy}>
                        <IconTrash size={13} /> Delete
                      </button>
                    )}
                    <span className="rt-spacer" />
                    <button type="button" className="btn-ghost" onClick={() => setChoiceDraft(null)} disabled={busy}>
                      Cancel
                    </button>
                    <button type="submit" className="btn-primary" disabled={busy || !choiceDraft.text.trim()}>
                      {choiceDraft.id ? 'Save changes' : 'Add decision'}
                    </button>
                  </div>
                )}
              </form>
            )}
          </ModalDialog>
        </>,
        document.body
      )}
    </section>
  );
}

/** "Read 27 of 32 scenes", or "Finished in the game" with a one-click tick. */
function RouteProgressNote({
  row,
  done,
  onMark,
}: {
  row: RouteProgressReport['routes'][number];
  done: boolean;
  onMark: () => void;
}) {
  if (row.finished && !done) {
    return (
      <span className="rt-progress-note is-finished">
        Finished in the game ·{' '}
        <button type="button" className="rt-link-btn" onClick={onMark}>
          Mark reached
        </button>
      </span>
    );
  }
  if (done || row.seen === 0 || row.total === 0) return null;
  const pct = Math.min(99, Math.round((row.seen / row.total) * 100));
  return (
    <span className="rt-progress-note" title={`${row.seen} of ${row.total} scenes seen, from the game’s progress file`}>
      <span className="rt-mini-track" aria-hidden>
        <span style={{ width: `${pct}%` }} />
      </span>
      {pct}% read
    </span>
  );
}

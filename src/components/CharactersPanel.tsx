import { concealedSave } from '../utils/spoilerSave';
import { SpoilerSection } from './Spoilers';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { appearanceSource, spriteLayout } from '../utils/spriteLayout';
import { useEffect, useMemo, useRef, useState, type CSSProperties } from 'react';
import { createPortal } from 'react-dom';
import {
  IconCheck,
  IconEdit,
  IconEye,
  IconEyeOff,
  IconGitBranch,
  IconPlay,
  IconPlus,
  IconRefresh,
  IconSearch,
  IconTrash,
} from './Icons';
import { AssembledSceneThumb } from './AssembledSceneThumb';
import { PortraitCrop, FramedPortrait, type PortraitFrame } from './PortraitCrop';
import { PortraitPicker, type PortraitChoice } from './PortraitPicker';
import { ModalDialog } from './ModalDialog';
import { Channel } from '@tauri-apps/api/core';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import { CoreCapabilities, Game, GameCharacter, GameRoute, RouteSpoilerPolicy, SaveSlot, SavesListing } from '../types';
import { formatError, toAssetUrl } from '../utils/paths';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import { hasEncounterTracking, isCharacterConcealed, progressionKey as progressionStorageKey } from '../utils/castProgression';
import './CharactersPanel.css';

import { ScanStatus, type ScanProgress } from './CastScanStatus';

type RoleFilter = 'all' | 'leads' | 'main' | 'side';
type MetFilter = 'all' | 'met' | 'unmet';
type SortKey = 'role' | 'lines' | 'name' | 'met';
type SpoilerLevel = 0 | 1 | 2;

interface CharactersPanelProps {
  game: Game;
  caps: CoreCapabilities;
  characters: GameCharacter[];
  loading: boolean;
  automaticProgress?: ScanProgress | null;
  metOnly?: boolean;
  hasLiveSaves?: boolean | null;
  routes: GameRoute[];
  onCharactersChange: (next: GameCharacter[]) => void;
  onToggleRouteStatus: (route: GameRoute) => void;
  /** Continue from the save attached to a route, when the engine supports it. */
  onLoadRouteSave?: (route: GameRoute) => void;
  onLoadSave?: (slotId: string) => void;
  onGoToOverview: () => void;
  /** The Routes tab's spoiler setting, so the dossier never shows a route that tab hides. */
  routeSpoilerPolicy?: RouteSpoilerPolicy;
  /** True when the title ships protected/encrypted archives that cannot be scanned. */
  protectedArchives?: boolean;
}

const ROUTE_KIND_LABEL: Record<string, string> = {
  good: 'Good ending',
  normal: 'Normal ending',
  true: 'True ending',
  bad: 'Bad ending',
};

const ROLE_RANK: Record<string, number> = { protagonist: 0, primary: 1, main: 2, side: 3, appears: 4 };

function roleLabel(role: string): string {
  switch (role) {
    case 'protagonist':
      return 'Protagonist';
    case 'primary':
      return 'Lead';
    case 'main':
      return 'Main cast';
    default:
      return 'Supporting';
  }
}

function plural(n: number, word: string): string {
  return `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
}

function roleClass(role: string): string {
  return role === 'primary' ? 'role-primary' : role === 'protagonist' ? 'role-protag' : 'role-main';
}

/** Facts the local script scan stores in `notes` ("Lines: 42 | Ren'Py var: e | Color: #c8ffc8"). */
export function parseScanNotes(notes?: string | null): { lines: number; varName?: string; color?: string } {
  const out: { lines: number; varName?: string; color?: string } = { lines: 0 };
  for (const part of (notes || '').split('|')) {
    const [rawKey, ...rest] = part.split(':');
    const key = rawKey.trim().toLowerCase();
    const value = rest.join(':').trim();
    if (!value) continue;
    if (key === 'lines') out.lines = parseInt(value, 10) || 0;
    else if (key === "ren'py var") out.varName = value;
    else if (key === 'color' && /^#?[0-9a-f]{3,8}$/i.test(value)) {
      out.color = value.startsWith('#') ? value : `#${value}`;
    }
  }
  return out;
}

function isScanNotes(notes?: string | null): boolean {
  return /(^|\|)\s*(Lines|Ren'Py var|Color):/i.test(notes || '');
}

function splitAliases(aliases?: string | null): string[] {
  return (aliases || '')
    .split(',')
    .map((a) => a.trim())
    .filter(Boolean);
}

function Portrait({
  src,
  name,
  layout,
  custom,
  frame,
  variant = 'card',
}: {
  src?: string | null;
  name: string;
  layout?: import('../types').SpriteLayout;
  custom?: boolean;
  frame?: PortraitFrame;
  variant?: 'card' | 'detail';
}) {
  const [failed, setFailed] = useState(false);
  useEffect(() => setFailed(false), [src]);

  const imgClass = variant === 'detail' ? 'char-detail-portrait' : 'char-portrait';
  const placeholderClass = variant === 'detail' ? 'char-detail-placeholder' : 'char-portrait-placeholder';

  if (!src || failed) {
    return (
      <div className={placeholderClass} aria-hidden>
        {(name?.[0] || '?').toUpperCase()}
      </div>
    );
  }

  if (frame) {
    return <FramedPortrait key={src} src={src} name={name} layout={layout} frame={frame}
      onFailure={() => setFailed(true)} />;
  }

  // Layered sprites (body + outfit + face) arrive as `composite:<path>|<path>|…`, bottom layer first.
  const composite = src.startsWith('composite:');
  if (custom || layout || composite || /[/\\_]character[/\\_]npc[/\\_]/i.test(src) || /(?:^|[\\/_])sprites?[\\/_]/i.test(src)) {
    return (
      <AssembledSceneThumb
        key={src}
        layout={layout}
        layers={composite ? src.slice('composite:'.length).split('|').map((p) => p.trim()) : [src]}
        alt={name}
        className="char-portrait-composite"
        portrait
        onFailure={() => setFailed(true)}
      />
    );
  }

  return (
    <img
      src={toAssetUrl(src) || undefined}
      alt={name}
      className={imgClass}
      style={/[/\\_]portrait[/\\_][a-z]+_[a-d]\.(png|webp)$/i.test(src)
        ? { objectFit: 'contain', objectPosition: 'center' } : undefined}
      loading="lazy"
      onError={() => setFailed(true)}
    />
  );
}

function renderDescription(text: string | null | undefined, level: SpoilerLevel): string {
  const raw = text || '';
  return level === 0
    ? raw.replace(/\[spoiler\][\s\S]*?\[\/spoiler\]/gi, '…')
    : raw.replace(/\[spoiler\]([\s\S]*?)\[\/spoiler\]/gi, ' $1 ');
}

// The scanner also writes a sentence repeating the role and dialogue count.
function castDescription(person: GameCharacter, level: SpoilerLevel): string {
  const text = person.description ?? '';
  if (isScanNotes(person.notes) && /^(?:Protagonist and viewpoint character in the story(?: \(\d+ spoken lines\))?|(?:Featured|Supporting) cast member (?:in the visual novel|with \d+ spoken dialogue lines))\.$/.test(text)) {
    return '';
  }
  return person.spoiler_level > level ? '' : renderDescription(text, level);
}

interface EditorDraft {
  id: string | null;
  name: string;
  role: string;
  aliases: string;
  description: string;
  privateAlias?: string;
  /** Kept out of sight by the spoiler settings until the reader asks to see them. */
  aliasesHidden?: boolean;
  descriptionHidden?: boolean;
  is_met: boolean;
}

const EMPTY_DRAFT: EditorDraft = { id: null, name: '', role: 'main', aliases: '', description: '', is_met: true };

export function CharactersPanel(props: CharactersPanelProps) {
  return <GameCharactersPanel key={props.game.id} {...props} />;
}

function GameCharactersPanel({
  game,
  caps,
  characters,
  loading,
  automaticProgress,
  metOnly = false,
  hasLiveSaves,
  routes,
  onCharactersChange,
  onToggleRouteStatus,
  onLoadRouteSave,
  onLoadSave,
  onGoToOverview,
  routeSpoilerPolicy = 'marked',
  protectedArchives = false,
}: CharactersPanelProps) {
  // Remembered per game, like Progression Mode, so a reader's choice survives leaving the tab.
  const spoilerKey = `vncove.cast.spoilers.${game.id}`;
  const [peek, setPeek] = useState(false);
  const protectedCast = metOnly && !peek;
  const [spoilerLevel, setSpoilerLevelState] = useState<SpoilerLevel>(() => {
    if (metOnly) return 0;
    try {
      const raw = localStorage.getItem(spoilerKey);
      return raw === '1' ? 1 : raw === '2' ? 2 : 0;
    } catch {
      return 0;
    }
  });
  const setSpoilerLevel = (level: SpoilerLevel) => {
    setSpoilerLevelState(level);
    setRevealed({});
    if (metOnly) return;
    try {
      localStorage.setItem(spoilerKey, String(level));
    } catch {
      /* storage unavailable */
    }
  };
  const [search, setSearch] = useState('');
  const [roleFilter, setRoleFilter] = useState<RoleFilter>('all');
  const [metFilter, setMetFilter] = useState<MetFilter>('all');
  const showStory = useUiPrefsStore(s => s.spoilerAccess.story === true);
  const showSaves = useUiPrefsStore(s => s.spoilerAccess.saves === true);
  const [rawSaves, setGameSaves] = useState<SaveSlot[]>([]);
  const gameSaves = useMemo(() => showSaves ? rawSaves : rawSaves.map(concealedSave), [rawSaves, showSaves]);
  const [pickingSave, setPickingSave] = useState(false);
  const savesLoadedForRef = useRef<string | null>(null);
  const [sortKey, setSortKey] = useState<SortKey>('role');
  const [busy, setBusy] = useState<'scan' | 'vndb' | null>(null);
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});
  const [detailId, setDetailId] = useState<string | null>(null);
  const [notesDraft, setNotesDraft] = useState('');
  const [notesSaved, setNotesSaved] = useState(false);
  const [editor, setEditor] = useState<EditorDraft | null>(null);
  const [savingEditor, setSavingEditor] = useState(false);
  const [picking, setPicking] = useState(false);
  const [cropping, setCropping] = useState(false);
  const cropKey = `vncove.cast.crops.${game.id}`;
  const [crops, setCrops] = useState<Record<string, { src: string; frame: PortraitFrame }>>(() => {
    try { return JSON.parse(localStorage.getItem(cropKey) || '{}') ?? {}; }
    catch { return {}; }
  });
  const saveCrop = (id: string, src: string, frame?: PortraitFrame) => {
    const next = { ...crops };
    if (frame) next[id] = { src, frame };
    else delete next[id];
    try {
      localStorage.setItem(cropKey, JSON.stringify(next));
      setCrops(next);
      setCropping(false);
    } catch {
      showToast('Could not save the crop on this device.', 'error');
    }
  };
  const portraitKey = `vncove.cast.portraits.${game.id}`;
  const [portraits, setPortraits] = useState<Record<string, PortraitChoice>>(() => {
    try { return JSON.parse(localStorage.getItem(portraitKey) || '{}') ?? {}; }
    catch { return {}; }
  });
  const [hiddenPortraits, setHiddenPortraits] = useState<Record<string, boolean>>(() => {
    try {
      return JSON.parse(localStorage.getItem('cast.hiddenPortraits') || '{}') ?? {};
    } catch {
      return {};
    }
  });
  const togglePortrait = (id: string) => {
    const next = { ...hiddenPortraits };
    if (next[id]) delete next[id];
    else next[id] = true;
    setHiddenPortraits(next);
    try {
      localStorage.setItem('cast.hiddenPortraits', JSON.stringify(next));
    } catch {
      showToast('Portrait preference applies only until you leave this page.', 'error');
    }
  };

  const choosePortrait = (id: string, choice?: PortraitChoice) => {
    const next = { ...portraits };
    if (choice) next[id] = choice;
    else delete next[id];
    try {
      localStorage.setItem(portraitKey, JSON.stringify(next));
      setPortraits(next);
      if (hiddenPortraits[id]) togglePortrait(id);
      setPicking(false);
    } catch {
      showToast('Could not save the portrait on this device.', 'error');
    }
  };
  const portraitLevel = useMemo(() => {
    try {
      const stored = localStorage.getItem(`vncove.art.spoilers.${game.id}`);
      return stored === null ? spoilerLevel : Math.min(spoilerLevel, Number(stored) || 0);
    } catch { return spoilerLevel; }
  }, [game.id, spoilerLevel]);
  const portraitFor = (c: GameCharacter) => {
    if (hiddenPortraits[c.id]) return null;
    const choice = portraits[c.id];
    return choice && choice.level <= portraitLevel ? choice.path : c.image_url;
  };

  const cropFor = (c: GameCharacter) => {
    const crop = crops[c.id];
    return crop && crop.src === portraitFor(c) ? crop.frame : undefined;
  };
  const layoutFor = (c: GameCharacter) => portraitFor(c) === c.image_url
    ? spriteLayout(c.notes) : portraits[c.id]?.layout;

  const canScan = Boolean(caps.character_scan);
  const hasVndb = Boolean(game.vndb_id);

  // A save may exist before the first recognized speaker. Keep the cast
  // concealed in that case and honor an explicit per-game preference.
  const progressionKey = progressionStorageKey(game.id);
  const [progressionChoice, setProgressionChoice] = useState<boolean | null>(() => {
    try {
      const raw = localStorage.getItem(progressionKey);
      return raw === null ? null : raw === '1';
    } catch {
      return null;
    }
  });
  const hasMetTracking = useMemo(
    () => characters.some(hasEncounterTracking),
    [characters]
  );
  const progressionMode = metOnly ? protectedCast : progressionChoice ?? hasMetTracking;
  const setProgressionMode = (on: boolean) => {
    setProgressionChoice(on);
    try {
      localStorage.setItem(progressionKey, on ? '1' : '0');
    } catch {
      /* storage unavailable */
    }
  };

  const isConcealed = (c: GameCharacter) => isCharacterConcealed(c, progressionMode);
  const nameRevealed = (c: GameCharacter) => spoilerLevel === 2 || Boolean(revealed[c.id]);

  const hiddenKey = `vncove.cast.hidden.${game.id}`;
  const [hiddenIds, setHiddenIds] = useState<Set<string>>(() => {
    try {
      const ids: unknown = JSON.parse(localStorage.getItem(hiddenKey) ?? '[]');
      if (Array.isArray(ids)) return new Set(ids.filter(id => typeof id === 'string'));
    } catch { /* Storage unavailable or malformed. */ }
    return new Set<string>();
  });
  const [browsingHidden, setBrowsingHidden] = useState(false);
  // Keep the complete list for edits and rescans. Filter before counting, searching or rendering.
  const known = useMemo(() => protectedCast ? characters.filter(c => c.is_met) : characters,
    [characters, protectedCast]);
  const hiddenCount = known.filter(c => hiddenIds.has(c.id)).length;
  const showHidden = browsingHidden && hiddenCount > 0;
  const group = useMemo(() => known.filter(c => hiddenIds.has(c.id) === showHidden),
    [known, hiddenIds, showHidden]);

  const counts = useMemo(() => {
    const met = group.filter((c) => c.is_met || c.role === 'protagonist').length;
    return {
      all: group.length,
      leads: group.filter((c) => c.role === 'protagonist' || c.role === 'primary').length,
      main: group.filter((c) => c.role === 'main').length,
      side: group.filter((c) => (ROLE_RANK[c.role] ?? 3) >= 3).length,
      met,
      unmet: group.length - met,
    };
  }, [group]);

  const visible = useMemo(() => {
    const q = search.trim().toLowerCase();
    const list = group.filter((c) => {
      const rank = ROLE_RANK[c.role] ?? 3;
      if (roleFilter === 'leads' && rank > 1) return false;
      if (roleFilter === 'main' && c.role !== 'main') return false;
      if (roleFilter === 'side' && rank < 3) return false;
      const met = c.is_met || c.role === 'protagonist';
      if (metFilter === 'met' && !met) return false;
      if (metFilter === 'unmet' && met) return false;
      if (!q) return true;
      // Searching must not leak who a hidden character is.
      if (progressionMode && !met) return false;
      const haystack = [
        c.name,
        c.original_name === c.revealed_name ? null : c.original_name,
        c.voice_actor,
        ...splitAliases(showStory ? c.aliases : null).filter((alias) => alias.toLowerCase() !== c.revealed_name?.toLowerCase()),
        showStory && castDescription(c, spoilerLevel),
        c.user_notes,
        spoilerLevel === 2 || revealed[c.id] ? c.revealed_name : null,
      ]
        .filter(Boolean)
        .join(' ')
        .toLowerCase();
      return haystack.includes(q);
    });

    const lines = (c: GameCharacter) => parseScanNotes(c.notes).lines;
    const byRole = (a: GameCharacter, b: GameCharacter) =>
      (ROLE_RANK[a.role] ?? 3) - (ROLE_RANK[b.role] ?? 3) || a.sort_order - b.sort_order;
    return [...list].sort((a, b) => {
      if (sortKey === 'name') return a.name.localeCompare(b.name);
      if (sortKey === 'lines') return lines(b) - lines(a) || byRole(a, b);
      if (sortKey === 'met') {
        return Number(b.is_met || b.role === 'protagonist') - Number(a.is_met || a.role === 'protagonist') || byRole(a, b);
      }
      return byRole(a, b);
    });
  }, [group, search, roleFilter, metFilter, sortKey, progressionMode, spoilerLevel, revealed, showStory]);

  const edited = editor?.id ? known.find((c) => c.id === editor.id) ?? null : null;
  const detail = detailId ? known.find((c) => c.id === detailId) ?? null : null;
  const detailPortrait = detail && portraitFor(detail);
  const detailAliases = splitAliases(detail?.aliases).filter(alias =>
    alias.toLowerCase() !== detail?.revealed_name?.toLowerCase());
  const concealedCount = visible.filter(isConcealed).length;
  const cards = concealedCount > 0 ? visible.filter((person) => !isConcealed(person)) : visible;

  useEffect(() => {
    setNotesDraft(detail?.user_notes || '');
    setNotesSaved(false);
    // Only reset when a different dossier is opened, not on every list refresh.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [detailId]);

  const patchCharacter = (id: string, patch: Partial<GameCharacter>) =>
    onCharactersChange(characters.map((c) => (c.id === id ? { ...c, ...patch } : c)));

  const [scanProgress, setScanProgress] = useState<ScanProgress>(['Starting scan', 0, 0]);
  const handleScan = async () => {
    setScanProgress(['Starting scan', 0, 0]);
    setBusy('scan');
    try {
      const onProgress = isTauri() ? new Channel<ScanProgress>(setScanProgress) : undefined;
      const list = (await safeInvoke<GameCharacter[]>('scan_game_characters', { gameId: game.id, onProgress })) || [];
      onCharactersChange(list);
      const met = list.filter((c) => c.is_met && c.role !== 'protagonist').length;
      showToast(
        protectedCast ? 'Character progress updated.' : `Found ${plural(list.length, 'character')} in the game files${met ? ` · ${met} marked as met` : ''}`,
        'success'
      );
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setBusy(null);
    }
  };

  const handleSyncVndb = async () => {
    setBusy('vndb');
    try {
      const list = (await safeInvoke<GameCharacter[]>('refresh_game_characters', { gameId: game.id })) || [];
      onCharactersChange(list);
      showToast(protectedCast ? 'Character profiles updated.' : `Updated ${plural(list.length, 'character')} from VNDB`, 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setBusy(null);
    }
  };

  const handlePinSave = async (c: GameCharacter, slotId: string | null) => {
    try {
      await safeInvoke('pin_character_save', { id: c.id, saveSlotId: slotId });
      onCharactersChange(characters.map((x) => (x.id === c.id ? { ...x, pinned_save_id: slotId } : x)));
      setPickingSave(false);
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  useEffect(() => {
    if (!detailId || savesLoadedForRef.current === game.id) return;
    let cancelled = false;
    savesLoadedForRef.current = game.id;
    void safeInvoke<SavesListing>('get_saves', { gameId: game.id })
      .then((listing) => {
        if (!cancelled) {
          setGameSaves((listing?.slots || []).filter((s) => !s.is_backup && s.kind !== 'persistent'));
        }
      })
      .catch(() => {
        if (!cancelled) {
          savesLoadedForRef.current = null;
          setGameSaves([]);
        }
      });
    return () => { cancelled = true; };
  }, [detailId, game.id]);

  useEffect(() => {
    savesLoadedForRef.current = null;
    setGameSaves([]);
  }, [game.id]);

  const handleToggleMet = async (c: GameCharacter) => {
    const next = !c.is_met;
    if (progressionChoice === null) setProgressionChoice(progressionMode);
    patchCharacter(c.id, { is_met: next });
    try {
      await safeInvoke('toggle_character_met', { id: c.id, isMet: next });
    } catch (e) {
      patchCharacter(c.id, { is_met: c.is_met });
      showToast(formatError(e), 'error');
    }
  };

  const notesDirty = detail !== null && notesDraft.trim() !== (detail.user_notes || '').trim();

  const handleSaveNotes = async (announce = false) => {
    if (!detail) return;
    const cleaned = notesDraft.trim();
    try {
      await safeInvoke('update_character_notes', { id: detail.id, userNotes: cleaned || null });
      patchCharacter(detail.id, { user_notes: cleaned || null });
      setNotesSaved(true);
      if (announce) showToast(`Notes on ${detail.name} saved`, 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  // Closing the dossier must never drop a draft: save it on the way out.
  const closeDetail = () => {
    if (notesDirty) void handleSaveNotes(true);
    setDetailId(null);
    setPickingSave(false);
    setRevealed({});
  };

  const handleDelete = async (c: GameCharacter) => {
    const linked = routes.filter((r) => r.character_id === c.id).length;
    const ok = await confirmAction(
      `Remove ${isConcealed(c) ? 'this character' : c.name} from the cast list?` +
        (c.user_notes ? '\n\nYour notes on them will be deleted.' : '') +
        (linked ? `\n\n${linked} route${linked === 1 ? '' : 's'} linked to them will be unlinked (not deleted).` : ''),
      { title: 'Remove character', kind: 'warning', okLabel: 'Remove', cancelLabel: 'Cancel' }
    );
    if (!ok) return;
    try {
      await safeInvoke('delete_game_character', { id: c.id });
      onCharactersChange(characters.filter((x) => x.id !== c.id));
      if (detailId === c.id) setDetailId(null);
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleClearAll = async () => {
    // How many there are in all would tell how many the reader hasn't met.
    const someUnmet = known.length < characters.length || characters.some(isConcealed);
    const withNotes = characters.filter((c) => Boolean(c.user_notes?.trim())).length;
    const ok = await confirmAction(
      `Are you sure you want to remove all ${someUnmet ? 'characters' : plural(characters.length, 'character')} from ${game.title}?` +
        (withNotes ? `\n\nYour notes on ${someUnmet ? 'them' : plural(withNotes, 'character')} will be deleted.` : '') +
        '\n\nYou can scan game files again anytime to rebuild the cast list.',
      { title: 'Remove all characters…', kind: 'warning', okLabel: 'Remove all', cancelLabel: 'Cancel' }
    );
    if (!ok) return;
    try {
      await safeInvoke('clear_game_characters', { gameId: game.id });
      onCharactersChange([]);
      setDetailId(null);
      showToast('Removed all characters', 'info');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  // Editing starts from the profile, so closing the editor goes back to it.
  const closeEditor = () => {
    setEditor(null);
    if (editor?.id) setDetailId(editor.id);
  };

  const openEditor = (c?: GameCharacter) =>
    setEditor(
      c
        ? {
            id: c.id,
            name: c.name,
            role: c.role,
            aliases: splitAliases(c.aliases).filter(a => spoilerLevel === 2 ||
              a.toLowerCase() !== c.revealed_name?.toLowerCase()).join(', '),
            privateAlias: spoilerLevel < 2 ? splitAliases(c.aliases).find(a =>
              a.toLowerCase() === c.revealed_name?.toLowerCase()) : undefined,
            aliasesHidden: !showStory,
            descriptionHidden: !showStory || c.spoiler_level > spoilerLevel ||
              (spoilerLevel === 0 && /\[spoiler\]/i.test(c.description || '')),
            description: c.description || '',
            is_met: c.is_met,
          }
        : EMPTY_DRAFT
    );

  const handleSaveEditor = async () => {
    if (!editor) return;
    const name = editor.name.trim();
    if (!name) return;
    const existing = editor.id ? characters.find((c) => c.id === editor.id) : undefined;
    const record: GameCharacter = {
      ...(existing ?? {
        id: `${game.id}-manual-${Date.now().toString(36)}`,
        game_id: game.id,
        vndb_id: null,
        original_name: null,
        voice_actor: null,
        image_url: null,
        blood_type: null,
        height: null,
        spoiler_level: 0,
        notes: null,
        sort_order: characters.reduce((max, c) => Math.max(max, c.sort_order), 0) + 1,
        revealed_name: null,
        user_notes: null,
      }),
      name,
      role: editor.role,
      aliases: existing && editor.aliasesHidden ? existing.aliases : [editor.aliases.trim(), editor.privateAlias].filter(Boolean).join(', ') || null,
      description: editor.descriptionHidden && existing ? existing.description : editor.description.trim() || null,
      is_met: editor.is_met || editor.role === 'protagonist',
    };
    setSavingEditor(true);
    try {
      await safeInvoke('upsert_game_character', { character: record });
      onCharactersChange(existing ? characters.map((c) => (c.id === record.id ? record : c)) : [...characters, record]);
      closeEditor();
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setSavingEditor(false);
    }
  };

  const clearFilters = () => {
    setSearch('');
    setRoleFilter('all');
    setMetFilter('all');
  };

  const switchGroup = (hidden: boolean) => {
    clearFilters();
    setBrowsingHidden(hidden);
  };

  const toggleHidden = (id: string) => {
    const next = new Set(hiddenIds);
    if (next.delete(id)) {
      if (hiddenCount === 1) switchGroup(false);
    } else {
      next.add(id);
    }
    setHiddenIds(next);
    try {
      localStorage.setItem(hiddenKey, JSON.stringify([...next]));
    } catch {
      showToast('Character visibility applies only until you leave this page.', 'error');
    }
  };

  const renderRouteBadge = (c: GameCharacter) => {
    const charRoutes = routes.filter((r) => r.character_id === c.id);
    if (charRoutes.length === 0) return null;
    const done = charRoutes.filter((r) => r.status === 'completed').length;
    return (
      <span className="char-route-badge" title={`${done} of ${charRoutes.length} routes reached`}>
        <IconGitBranch size={11} /> {done}/{charRoutes.length} reached
      </span>
    );
  };

  const chip = <T extends string>(value: T, current: T, set: (v: T) => void, label: string) => (
    <button
      key={value}
      type="button"
      className={`filter-chip ${current === value ? 'is-active' : ''}`}
      aria-pressed={current === value}
      onClick={() => set(value)}
    >
      {label}
    </button>
  );

  return (
    <section className="panel characters-panel" aria-label="Characters">
      <header className="characters-head">
        <div>
          <h3>Characters</h3>
          {characters.length > 0 && <p className="panel-lead">{showHidden && 'Hidden · '}{protectedCast ? plural(counts.met, 'character') + ' met' : `${counts.met} of ${counts.all} met`}</p>}
        </div>
        <div className="characters-head-actions">
          {canScan && characters.length > 0 && (
            <button
              type="button"
              className="btn-outline btn-refresh-chars"
              onClick={() => void handleScan()}
              disabled={loading || busy !== null || protectedArchives}
              title={
                protectedArchives
                  ? 'Unavailable: this title uses protected archives'
                  : 'Read character names, portraits and who you’ve met from the game’s scripts and saves'
              }
            >
              <IconSearch size={13} /> {busy === 'scan' ? 'Scanning…' : 'Rescan game files'}
            </button>
          )}
          {characters.length === 0 ? null : (
            <>
              {(!canScan || protectedArchives) && (
                hasVndb ? (
                  <button
                    type="button"
                    className="btn-outline btn-refresh-chars"
                    onClick={() => void handleSyncVndb()}
                    disabled={busy !== null}
                    title="Get the latest characters and pictures from VNDB"
                  >
                    <IconRefresh size={13} /> {busy === 'vndb' ? 'Updating…' : 'Update from VNDB'}
                  </button>
                ) : (
                  <button
                    type="button"
                    className="btn-outline btn-refresh-chars"
                    onClick={onGoToOverview}
                    title="Link this game to VNDB in the Overview tab first, then get its characters here"
                  >
                    <IconRefresh size={13} /> Link VNDB in Overview
                  </button>
                )
              )}
              <details className="characters-more-menu">
                <summary className="btn-outline btn-refresh-chars" aria-label="More character options">
                  More
                </summary>
                <div className="characters-more-popover">
                  {canScan && !protectedArchives && (
                    hasVndb ? (
                      <button
                        type="button"
                        className="characters-more-item"
                        onClick={(e) => {
                          e.currentTarget.closest('details')?.removeAttribute('open');
                          void handleSyncVndb();
                        }}
                        disabled={busy !== null}
                        title="Get the latest characters and pictures from VNDB"
                      >
                        <IconRefresh size={13} /> {busy === 'vndb' ? 'Updating…' : 'Update from VNDB'}
                      </button>
                    ) : (
                      <button
                        type="button"
                        className="characters-more-item"
                        onClick={(e) => {
                          e.currentTarget.closest('details')?.removeAttribute('open');
                          onGoToOverview();
                        }}
                        title="Link this game to VNDB in the Overview tab first, then get its characters here"
                      >
                        <IconRefresh size={13} /> Link VNDB in Overview
                      </button>
                    )
                  )}
                  <button
                    type="button"
                    className="characters-more-item is-danger"
                    onClick={(e) => {
                      e.currentTarget.closest('details')?.removeAttribute('open');
                      void handleClearAll();
                    }}
                    disabled={busy !== null}
                    title="Remove all characters for this title"
                  >
                    <IconTrash size={13} /> Remove all characters…
                  </button>
                </div>
              </details>
            </>
          )}
          <button
            type="button"
            className="btn-outline btn-add-char"
            onClick={() => openEditor()}
            title="Add a character by hand"
          >
            <IconPlus size={13} /> Add character
          </button>
        </div>
      </header>
      {automaticProgress ? <ScanStatus progress={automaticProgress} /> :
        busy === 'scan' && <ScanStatus progress={scanProgress} />}

      {metOnly && !loading && !automaticProgress && (
        <div className="cast-progress-hint">
          <span>{peek ? 'Unmet characters are visible until you leave this tab.'
            : canScan && !protectedArchives && hasLiveSaves === false
              ? 'No saves found. Play the game, make a save, then rescan as you progress to see characters you’ve met.'
              : canScan && !protectedArchives
                ? 'Only characters you’ve met are shown. Rescan as you progress.'
                : 'Only characters marked as met are shown. You can add characters by hand.'}</span>
          {characters.length > 0 && <button type="button" className="btn-outline" aria-pressed={peek}
            onClick={() => {
              clearFilters();
              setBrowsingHidden(false);
              setSpoilerLevel(0);
              setPeek(!peek);
            }}>{peek ? 'Hide unmet characters' : 'Show unmet characters for now'}</button>}
        </div>
      )}
      {known.length > 0 && (
        <div className="characters-toolbar">
          <div className="characters-search-row">
            <input
              type="search"
              placeholder="Search names, voices or notes…"
              aria-label="Filter cast"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              className="characters-search-input"
            />
            {hiddenCount > 0 && (
              <button type="button" className="btn-outline btn-sm" onClick={() => switchGroup(!showHidden)}>
                {showHidden ? 'Back to cast' : `Hidden (${hiddenCount})`}
              </button>
            )}
            <div className="character-sort-group">
              <select
                className="filter-select char-sort-select"
                aria-label="Sort characters"
                value={sortKey}
                onChange={(e) => setSortKey(e.target.value as SortKey)}
              >
                <option value="role">Sort: Story role</option>
                <option value="lines">Sort: Most dialogue lines</option>
                <option value="name">Sort: Name (A–Z)</option>
                <option value="met">Sort: Met first</option>
              </select>
            </div>
          </div>
          <div className="characters-controls-row">
            <select className="filter-select char-sort-select" aria-label="Filter by role" value={roleFilter}
              onChange={e => setRoleFilter(e.target.value as RoleFilter)}>
              <option value="all">All roles</option>
              {counts.leads > 0 && <option value="leads">Leads ({counts.leads})</option>}
              {counts.main > 0 && <option value="main">Main cast ({counts.main})</option>}
              {counts.side > 0 && <option value="side">Supporting ({counts.side})</option>}
            </select>
            {!protectedCast && <div className="filter-chips-group" role="group" aria-label="Filter by encounter status">

              {chip<MetFilter>('all', metFilter, setMetFilter, 'All')}
              {chip<MetFilter>('met', metFilter, setMetFilter, `Met (${counts.met})`)}
              {chip<MetFilter>('unmet', metFilter, setMetFilter, `Not met (${counts.unmet})`)}
            </div>}
            <div className="cast-privacy">
              <label>
                <select className="filter-select char-sort-select" aria-label="Spoiler visibility" value={spoilerLevel}
                  onChange={e => setSpoilerLevel(Number(e.target.value) as SpoilerLevel)}>
                  <option value="0">Hide spoilers</option>
                  <option value="1">Show minor spoilers</option>
                  <option value="2">Show all spoilers</option>
                </select>
              </label>
            {!metOnly && <label
              className="progression-mode-toggle"
              title="Hide the names, portraits and details of characters you haven’t met yet"
            >
              <input
                type="checkbox"
                checked={progressionMode}
                onChange={(e) => setProgressionMode(e.target.checked)}
                aria-label="Progression mode: hide characters you haven’t met"
              />
              <span className="toggle-box">
                Hide unmet characters
              </span>
            </label>}
            </div>
          </div>
          <span className="sr-only" role="status">
            {cards.length === known.length
              ? `${plural(characters.length, 'character')} shown`
              : `${cards.length} of ${plural(known.length, 'character')} shown`}
          </span>
        </div>
      )}

      {(automaticProgress || busy === 'scan') && !characters.length ? null : loading && characters.length === 0 ? (
        <div className="characters-loading">Loading characters…</div>
      ) : characters.length === 0 ? (
        <div className="characters-empty">
          <h4>No characters yet</h4>
          <p>
            {canScan && !protectedArchives
              ? 'Scan the game files to find characters and portraits.'
              : protectedArchives
                ? hasVndb
                  ? 'Game file scanning isn’t available for protected archives. Import characters from VNDB or add them yourself.'
                  : 'Game file scanning isn’t available for protected archives. Link this title to VNDB in Overview or add characters yourself.'
                : hasVndb
                  ? 'Import characters from VNDB or add them yourself.'
                  : 'Link this game to VNDB in Overview or add characters yourself.'}
          </p>
          <div className="characters-empty-actions">
            {canScan && (
              <button
                type="button"
                className={protectedArchives ? 'btn-outline' : 'btn-primary'}
                onClick={() => void handleScan()}
                disabled={loading || busy !== null || protectedArchives}
                title={protectedArchives ? 'Unavailable: this title uses protected archives' : undefined}
              >
                <IconSearch size={14} /> {busy === 'scan' ? 'Scanning…' : 'Scan game files'}
              </button>
            )}
            {hasVndb ? (
              <button
                type="button"
                className={canScan && !protectedArchives ? 'btn-outline' : 'btn-primary'}
                onClick={() => void handleSyncVndb()}
                disabled={busy !== null}
              >
                <IconRefresh size={14} /> {busy === 'vndb' ? 'Updating…' : 'Get from VNDB'}
              </button>
            ) : (
              <button type="button" className="btn-outline" onClick={onGoToOverview}>
                Link VNDB in Overview
              </button>
            )}
          </div>
        </div>
      ) : known.length === 0 ? (
        <div className="characters-empty"><h4>You haven’t met anyone yet</h4></div>
      ) : group.length === 0 ? (
        <div className="characters-empty">
          <h4>All characters are hidden</h4>
          <p>Open Hidden to bring characters back to the cast.</p>
        </div>
      ) : visible.length === 0 ? (
        <div className="characters-empty">
          <h4>No characters match</h4>
          <p>
            {search.trim() && progressionMode && counts.unmet > 0
              ? 'Search only includes characters you’ve met.'
              : 'Try a different search or filter.'}
          </p>
          <div className="characters-empty-actions">
            <button type="button" className="btn-outline" onClick={clearFilters}>
              Clear filters
            </button>
          </div>
        </div>
      ) : (
        <div className="dossier-grid">
          {cards.map((char) => {
            const scan = parseScanNotes(char.notes);
            const desc = castDescription(char, spoilerLevel);
            const met = char.is_met || char.role === 'protagonist';

            return (
              <article
                key={char.id}
                className={`character-card is-openable${scan.color ? ' has-scan-accent' : ''}`}
                // Pointer shortcut only: the "Details & notes" button is the keyboard path.
                onClick={(e) => {
                  if ((e.target as HTMLElement).closest('button, a, input, select, textarea')) return;
                  setDetailId(char.id);
                }}
                style={
                  scan.color
                    ? ({ ['--char-scan-accent']: scan.color } as CSSProperties)
                    : undefined
                }
              >
                <div className="char-portrait-col">
                  <Portrait frame={cropFor(char)} custom={portraitFor(char) === portraits[char.id]?.path} layout={layoutFor(char)} src={portraitFor(char)} name={char.name} />
                </div>
                <div className="char-info-col">
                  <div className="char-top-row">
                    <h4 className="char-name">
                      <button type="button" aria-label={`View details & notes for ${char.name}`} onClick={() => setDetailId(char.id)}>
                        {char.name}
                      </button>
                    </h4>
                    <div className="char-card-badges">
                      <span className={`char-role-badge ${roleClass(char.role)}`}>{roleLabel(char.role)}</span>
                      {renderRouteBadge(char)}
                    </div>
                  </div>
                  {spoilerLevel === 2 && char.revealed_name && <p className="char-desc">{char.revealed_name}</p>}
                  {showStory && desc && <p className="char-desc">{desc}</p>}
                  {char.voice_actor && <p className="char-desc">Voiced by {char.voice_actor}</p>}
                  <div className="cast-stats">
                    {showStory && scan.lines > 0 && <span>{plural(scan.lines, 'line')}</span>}
                    {char.user_notes && <span title="You wrote a note"><IconEdit size={13} /></span>}
                  </div>
                  <div className="cast-actions">
                    {char.role !== 'protagonist' && (
                      <button type="button" className="cast-met" aria-pressed={met}
                        aria-label={`Met ${char.name}`} onClick={() => void handleToggleMet(char)}>
                        {met ? <IconCheck size={14} /> : <IconPlus size={14} />} {met ? 'Met' : 'Mark as met'}
                      </button>
                    )}
                    <button type="button" className="cast-visibility"
                      title={showHidden ? 'Unhide' : 'Hide character'}
                      aria-label={showHidden ? `Unhide ${char.name}` : `Hide ${char.name} from Characters`}
                      onClick={() => toggleHidden(char.id)}>
                      {showHidden ? 'Unhide' : <IconEyeOff size={15} />}
                    </button>
                  </div>
                </div>
              </article>
            );
          })}
          {concealedCount > 0 && (
            <div className="char-hidden-summary">
              <span>{plural(concealedCount, 'unmet character')} hidden</span>
              <button type="button" className="btn-outline" onClick={() => setProgressionChoice(false)}>
                Show unmet characters for now
              </button>
            </div>
          )}
        </div>
      )}

      {/* The detail page animates with a transform, which would trap a fixed overlay inside
          the panel; portal the dialogs to <body> so they centre on the window. */}
      {createPortal(
        <>
      <ModalDialog
        isOpen={detail !== null && !picking && !cropping}
        title={detail?.name || 'Character'}
        subtitle={detail ? roleLabel(detail.role) : undefined}
        onClose={closeDetail}
        className="character-detail-modal cast-profile"
      >
        {detail && (
          <>
            <div className="char-portrait-settings">
              <div className="char-detail-portrait-col">
                <Portrait frame={cropFor(detail)} custom={portraitFor(detail) === portraits[detail.id]?.path} layout={layoutFor(detail)} src={portraitFor(detail)} name={detail.name} variant="detail" />
              </div>
              <div className="char-portrait-actions">
                <button className="btn-outline btn-sm" type="button" onClick={() => setPicking(true)}>Choose portrait</button>
                {detailPortrait && (
                  <button className="btn-outline btn-sm" type="button" onClick={() => setCropping(true)}>Crop &amp; position</button>
                )}
                {(detail.image_url || portraits[detail.id]) && (
                  <button type="button" className="btn-outline btn-sm" onClick={() => togglePortrait(detail.id)}>
                    {hiddenPortraits[detail.id] ? 'Show portrait' : 'Hide portrait'}
                  </button>
                )}
                {portraits[detail.id] && (
                  <button type="button" className="btn-outline btn-sm" onClick={() => choosePortrait(detail.id)}>Use automatic portrait</button>
                )}
              </div>
              {portraits[detail.id]?.level > portraitLevel && <small>Selected portrait hidden by spoiler settings</small>}
            </div>
            <div className="cast-profile-content" key={detail.id}>
              <div className="char-detail-main-info">
                {detail.original_name && (nameRevealed(detail) || detail.original_name !== detail.revealed_name) && (
                  <div className="char-detail-title-row">
                    <span className="char-detail-orig-name">{detail.original_name}</span>
                  </div>
                )}

                {detail.revealed_name && (
                  <div className="cast-identity">
                    {nameRevealed(detail) && <strong>{detail.revealed_name}</strong>}
                    {spoilerLevel < 2 && (
                      <button type="button" className="btn-outline"
                        onClick={() => setRevealed(r => ({ ...r, [detail.id]: !r[detail.id] }))}>
                        {revealed[detail.id] ? 'Hide identity' : 'Reveal identity'}
                      </button>
                    )}
                  </div>
                )}

                <div className="char-detail-meta-grid">
                  {showStory && detailAliases.length > 0 && (
                    <div className="meta-grid-item full-width">
                      <span className="meta-item-label">Also known as</span>
                      <span className="meta-item-val">
                        {detailAliases.join(', ')}
                      </span>
                    </div>
                  )}
                  {detail.voice_actor && (
                    <div className="meta-grid-item">
                      <span className="meta-item-label">Voice actor</span>
                      <span className="meta-item-val">{detail.voice_actor}</span>
                    </div>
                  )}
                  {detail.height && (
                    <div className="meta-grid-item">
                      <span className="meta-item-label">Height</span>
                      <span className="meta-item-val">{detail.height} cm</span>
                    </div>
                  )}
                  {detail.blood_type && (
                    <div className="meta-grid-item">
                      <span className="meta-item-label">Blood type</span>
                      <span className="meta-item-val">{detail.blood_type}</span>
                    </div>
                  )}
                  {showSaves && portraitFor(detail) && portraitFor(detail) === detail.image_url && appearanceSource(detail.notes) && (
                    <div className="meta-item">
                      <span className="meta-item-label">Appearance at scan</span>
                      <span className="meta-item-val">{appearanceSource(detail.notes)}</span>
                    </div>
                  )}
                  {showStory && parseScanNotes(detail.notes).lines > 0 && (
                    <div className="meta-grid-item">
                      <span className="meta-item-label">Dialogue</span>
                      <span className="meta-item-val">
                        {plural(parseScanNotes(detail.notes).lines, 'line')}
                      </span>
                    </div>
                  )}
                  {spoilerLevel === 2 && parseScanNotes(detail.notes).varName && (
                    <div className="meta-grid-item">
                      <span className="meta-item-label">Script name</span>
                      <span className="meta-item-val mono">{parseScanNotes(detail.notes).varName}</span>
                    </div>
                  )}
                  {detail.notes && !isScanNotes(detail.notes) && (
                    <div className="meta-grid-item full-width">
                      <span className="meta-item-label">Source note</span>
                      {/* Source notes routinely hint at twists, so they follow the spoiler setting. */}
                      {spoilerLevel >= Math.max(1, detail.spoiler_level || 0) ? (
                        <span className="meta-item-val">{detail.notes}</span>
                      ) : (
                        <span className="meta-item-val meta-item-hidden">Hidden</span>
                      )}
                    </div>
                  )}
                </div>
              </div>

              {castDescription(detail, spoilerLevel) && (
                <SpoilerSection key={detail.id} group="story" label="character biography">
                <div className="char-detail-desc-section">
                  <div className="notes-section-head">
                    <h4>About</h4>
                  </div>
                  <p className="char-detail-desc-text">{castDescription(detail, spoilerLevel)}</p>
                </div>
                </SpoilerSection>
              )}

              <div className="char-detail-notes-section">
                <div className="notes-section-head">
                  <h4 id="char-notes-heading">Your notes</h4>
                  {notesSaved ? (
                    <span className="notes-saved-indicator" role="status">
                      <IconCheck size={12} /> Saved
                    </span>
                  ) : (
                    <span className="notes-lead">Saves when you close</span>
                  )}
                </div>
                <textarea
                  className="char-user-notes-textarea"
                  aria-labelledby="char-notes-heading"
                  rows={3}
                  placeholder="Add a note…"
                  value={notesDraft}
                  onChange={(e) => {
                    setNotesDraft(e.target.value);
                    setNotesSaved(false);
                  }}
                />
                <div className="char-notes-actions">
                  <button
                    type="button"
                    className="btn-primary btn-sm"
                    onClick={() => void handleSaveNotes()}
                    disabled={notesSaved || !notesDirty}
                  >
                    Save notes
                  </button>
                </div>
              </div>

              {(() => {
                const charRoutes = routes.filter((r) => r.character_id === detail.id);
                if (charRoutes.length === 0) return null;
                return (
                  <div className="char-detail-routes-section">
                    <h4>
                      <span>Routes</span>
                      <span className="char-routes-progress">
                        {charRoutes.filter((r) => r.status === 'completed').length}/{charRoutes.length} reached
                      </span>
                    </h4>
                    <ul className="char-detail-routes-list">
                      {charRoutes.map((cr) => {
                        // Same rule as the Routes tab: reached routes are never hidden.
                        const hidden =
                          routeSpoilerPolicy !== 'off' &&
                          cr.status !== 'completed' &&
                          (routeSpoilerPolicy === 'unreached' || Boolean(cr.is_spoiler));
                        const kind = ROUTE_KIND_LABEL[cr.ending_type];
                        return (
                        <li key={cr.id} className="char-detail-route-row">
                          <label className="route-check-label">
                            <input
                              type="checkbox"
                              checked={cr.status === 'completed'}
                              onChange={() => onToggleRouteStatus(cr)}
                            />
                            <span className={hidden ? 'route-name-hidden' : undefined}>
                              {hidden ? 'Hidden route' : cr.route_name}
                            </span>
                          </label>
                          <div className="char-route-row-actions">
                            {!hidden && kind && (
                              <span className={`ending-badge ending-${cr.ending_type}`}>{kind}</span>
                            )}
                            {cr.save_slot_id && onLoadRouteSave && (
                              <button
                                type="button"
                                className="btn-sm route-save-load-btn"
                                onClick={() => onLoadRouteSave(cr)}
                                title="Continue from this save"
                              >
                                <IconPlay size={10} /> Load
                              </button>
                            )}
                          </div>
                        </li>
                        );
                      })}
                    </ul>
                  </div>
                );
              })()}

              {(() => {
                const metSource = showSaves && detail.notes
                  ?.split('|')
                  .map((p) => p.trim())
                  .find((p) => p.startsWith('Met:'))
                  ?.slice(4)
                  .trim();
                const nameLow = detail.name.trim().toLowerCase();
                const nameRe = nameLow.length >= 3
                  ? new RegExp(`\\b${nameLow.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`, 'i')
                  : null;
                const pageMatches = nameRe
                  ? gameSaves.filter(
                      (s) =>
                        (s.page_name && nameRe.test(s.page_name)) ||
                        (s.display_name && nameRe.test(s.display_name))
                    )
                  : [];
                const pinnedSlot = detail.pinned_save_id
                  ? gameSaves.find(
                      (s) => s.load_slot_id === detail.pinned_save_id || s.id === detail.pinned_save_id
                    )
                  : undefined;
                const slotLabel = (s: SaveSlot) => {
                  const base = (showSaves && s.load_slot_id) || s.slot_name.replace(/\.save$/i, '');
                  const parts = [
                    s.page_name ? `[${s.page_name}]` : null,
                    s.display_name ? `${base}:` : base,
                    s.display_name ? `${s.display_name.replace(/\s+/g, ' ').trim()}` : null,
                  ].filter(Boolean);
                  return parts.join(' ');
                };
                if (!metSource && gameSaves.length === 0) return null;
                return (
                  <div className="char-detail-saves-section">
                    <div className="char-saves-head">
                      <h4>Saves &amp; Progress</h4>
                      <div className="char-saves-head-right">
                        {metSource && (
                          <span className="char-met-source">
                            Encountered: <strong>{metSource}</strong>
                          </span>
                        )}
                        {gameSaves.length > 0 && !pinnedSlot && (
                          <button
                            type="button"
                            className="btn-outline btn-sm"
                            onClick={() => setPickingSave((v) => !v)}
                          >
                            {pickingSave ? 'Cancel' : 'Pin a save…'}
                          </button>
                        )}
                      </div>
                    </div>
                    {gameSaves.length > 0 && (pinnedSlot || pickingSave) && (
                      <div className="char-pinned-save-block">
                        {pinnedSlot && (
                          <div className="char-save-card">
                            <div className="char-save-thumb">
                              {pinnedSlot.screenshot ? (
                                <img
                                  src={pinnedSlot.screenshot.startsWith('data:') ? pinnedSlot.screenshot : toAssetUrl(pinnedSlot.screenshot) || ''}
                                  alt=""
                                />
                              ) : (
                                <span className="char-save-thumb-empty">No preview</span>
                              )}
                            </div>
                            <div className="char-save-info">
                              <div className="char-save-title">
                                {pinnedSlot.page_name && <span className="char-save-page-badge">{pinnedSlot.page_name}</span>}
                                <span>{pinnedSlot.display_name?.replace(/\s+/g, ' ').trim() || pinnedSlot.load_slot_id || pinnedSlot.slot_name.replace(/\.save$/i, '')}</span>
                              </div>
                              <span className="char-save-meta">
                                {(showSaves && pinnedSlot.load_slot_id) || pinnedSlot.slot_name.replace(/\.save$/i, '')}
                                {pinnedSlot.timestamp ? ` · ${new Date(pinnedSlot.timestamp).toLocaleDateString()}` : ''}
                              </span>
                            </div>
                            <div className="char-save-actions">
                              {onLoadSave && (
                                <button
                                  type="button"
                                  className="btn-sm route-save-load-btn"
                                  onClick={() => onLoadSave(pinnedSlot.load_slot_id || pinnedSlot.id)}
                                  title="Continue from pinned save"
                                >
                                  <IconPlay size={10} /> Load
                                </button>
                              )}
                              <button
                                type="button"
                                className="btn-outline btn-sm"
                                onClick={() => setPickingSave((v) => !v)}
                              >
                                {pickingSave ? 'Close' : 'Change'}
                              </button>
                              <button
                                type="button"
                                className="btn-ghost btn-sm"
                                onClick={() => void handlePinSave(detail, null)}
                                title="Unpin save"
                              >
                                Unpin
                              </button>
                            </div>
                          </div>
                        )}
                        {pickingSave && (
                          <div className="char-save-picker-grid" role="group" aria-label="Choose a save to pin">
                            {gameSaves.map((s) => {
                              const val = s.load_slot_id || s.id;
                              const isSelected = detail.pinned_save_id === val || detail.pinned_save_id === s.id;
                              const title = s.display_name?.replace(/\s+/g, ' ').trim() || s.load_slot_id || s.slot_name.replace(/\.save$/i, '');
                              return (
                                <button
                                  type="button"
                                  key={s.id}
                                  className={`char-save-picker-item${isSelected ? ' is-selected' : ''}`}
                                  aria-pressed={isSelected}
                                  onClick={() => void handlePinSave(detail, val)}
                                >
                                  <div className="char-save-picker-thumb">
                                    {s.screenshot ? (
                                      <img
                                        src={s.screenshot.startsWith('data:') ? s.screenshot : toAssetUrl(s.screenshot) || ''}
                                        alt=""
                                        loading="lazy"
                                      />
                                    ) : (
                                      <span className="char-save-thumb-empty">No preview</span>
                                    )}
                                  </div>
                                  <div className="char-save-picker-meta">
                                    <span className="char-save-picker-title">
                                      {s.page_name && <span className="char-save-page-badge">{s.page_name}</span>}
                                      {title}
                                    </span>
                                    <span className="char-save-meta">
                                      {(showSaves && s.load_slot_id) || s.slot_name.replace(/\.save$/i, '')}
                                      {s.timestamp ? ` · ${new Date(s.timestamp).toLocaleDateString()}` : ''}
                                    </span>
                                  </div>
                                </button>
                              );
                            })}
                          </div>
                        )}
                      </div>
                    )}
                    {pageMatches.length > 0 && (
                      <ul className="char-matched-saves-list">
                        {pageMatches.slice(0, 5).map((s) => (
                          <li key={s.id} className="char-detail-route-row">
                            <span className="char-matched-save-label">{slotLabel(s)}</span>
                            {onLoadSave && (
                              <button
                                type="button"
                                className="btn-sm route-save-load-btn"
                                onClick={() => onLoadSave(s.load_slot_id || s.id)}
                                title="Continue from this save"
                              >
                                <IconPlay size={10} /> Load
                              </button>
                            )}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                );
              })()}

            </div>

            <div className="char-detail-modal-footer">
              {detail.role !== 'protagonist' && (
                <button
                  type="button"
                  className={`btn-met-status large ${detail.is_met ? 'is-met' : ''}`}
                  aria-pressed={detail.is_met}
                  aria-label={`Met ${detail.name}`}
                  onClick={() => void handleToggleMet(detail)}
                >
                  {detail.is_met ? <IconCheck size={13} /> : <IconEyeOff size={13} />}
                  <span aria-hidden>{detail.is_met ? 'Met' : 'Not met'}</span>
                </button>
              )}
              <span className="char-footer-spacer" />
              <button type="button" className="btn-outline btn-sm" onClick={() => {
                closeDetail();
                toggleHidden(detail.id);
              }}>
                {hiddenIds.has(detail.id) ? <IconEye size={12} /> : <IconEyeOff size={12} />}
                {hiddenIds.has(detail.id) ? 'Unhide' : 'Hide character'}
              </button>
              <button
                type="button"
                className="btn-outline btn-sm"
                onClick={() => {
                  // Close dossier first so Edit doesn’t stack a second modal on top
                  // of it (that looked like the settings panel opening off-center).
                  closeDetail();
                  openEditor(detail);
                }}
              >
                <IconEdit size={12} /> Edit details
              </button>
              <button type="button" className="btn-outline btn-sm" onClick={() => void handleDelete(detail)}>
                <IconTrash size={12} /> Remove
              </button>
            </div>
          </>
        )}
      </ModalDialog>

      {detail && cropping && detailPortrait && (
        <ModalDialog isOpen title={`Adjust portrait for ${detail.name}`} className="cast-crop-modal"
          onClose={() => setCropping(false)}>
          <PortraitCrop src={detailPortrait} name={detail.name} layout={layoutFor(detail)}
            initial={cropFor(detail)} onCancel={() => setCropping(false)}
            onSave={frame => saveCrop(detail.id, detailPortrait, frame)} />
        </ModalDialog>
      )}

      {detail && picking && (
        <ModalDialog isOpen title={`Choose a portrait for ${detail.name}`} className="cast-picker-modal"
          onClose={() => setPicking(false)}>
          <PortraitPicker gameId={game.id} character={detail} cast={characters} progression={progressionMode}
            level={portraitLevel} canExtract={caps.art_gallery} onCancel={() => setPicking(false)}
            onChoose={choice => choosePortrait(detail.id, choice)} />
        </ModalDialog>
      )}

      <ModalDialog
        isOpen={editor !== null}
        title={editor?.id ? 'Edit character' : 'Add character'}
        subtitle={edited?.name}
        onClose={closeEditor}
        busy={savingEditor}
        className={edited ? 'character-detail-modal cast-profile' : 'character-editor-modal'}
      >
        {editor && (
          <form
            className={`char-editor-form${edited ? ' is-profile' : ''}`}
            onSubmit={(e) => {
              e.preventDefault();
              void handleSaveEditor();
            }}
          >
            {edited && (
              <div className="char-portrait-settings">
                <div className="char-detail-portrait-col">
                  <Portrait frame={cropFor(edited)} custom={portraitFor(edited) === portraits[edited.id]?.path} layout={layoutFor(edited)} src={portraitFor(edited)} name={edited.name} variant="detail" />
                </div>
              </div>
            )}
            <div className="char-editor-fields">
            <div className="char-form-row">
              <div className="char-form-group">
                <label htmlFor="char-editor-name">Name (required)</label>
                <input
                  id="char-editor-name"
                  type="text"
                  data-autofocus
                  value={editor.name}
                  onChange={(e) => setEditor({ ...editor, name: e.target.value })}
                  required
                />
              </div>
              <div className="char-form-group">
                <label htmlFor="char-editor-role">Role</label>
                <select
                  id="char-editor-role"
                  value={editor.role}
                  onChange={(e) => setEditor({ ...editor, role: e.target.value })}
                >
                  <option value="protagonist">Protagonist</option>
                  <option value="primary">Lead</option>
                  <option value="main">Main cast</option>
                  <option value="side">Supporting</option>
                </select>
              </div>
            </div>
            {(editor.aliasesHidden || editor.descriptionHidden) && (
              <div className="char-editor-hidden">
                <span>Some details are hidden by your spoiler settings.</span>
                <button
                  type="button"
                  className="btn-outline btn-sm"
                  onClick={() => {
                    setEditor({ ...editor, aliasesHidden: false, descriptionHidden: false });
                    // This button goes away, so keep the keyboard in the form.
                    requestAnimationFrame(() => document.getElementById('char-editor-aliases')?.focus());
                  }}
                >
                  <IconEye size={12} /> Show hidden details
                </button>
              </div>
            )}
            <div className="char-form-group">
              <label htmlFor="char-editor-aliases">Also known as (comma-separated)</label>
              <input
                id="char-editor-aliases"
                type="text"
                disabled={editor.aliasesHidden}
                placeholder={editor.aliasesHidden ? 'Hidden by your spoiler settings' : undefined}
                value={editor.aliasesHidden ? '' : editor.aliases}
                onChange={(e) => setEditor({ ...editor, aliases: e.target.value })}
              />
            </div>
            <div className="char-form-group">
              <label htmlFor="char-editor-desc">Description</label>
              <textarea
                id="char-editor-desc"
                className="char-textarea"
                rows={4}
                value={editor.descriptionHidden ? '' : editor.description}
                disabled={editor.descriptionHidden}
                placeholder={editor.descriptionHidden ? 'Hidden by your spoiler settings' : undefined}
                onChange={(e) => setEditor({ ...editor, description: e.target.value })}
              />
            </div>
            {editor.role !== 'protagonist' && (
              <label className="char-checkbox-label">
                <input
                  type="checkbox"
                  checked={editor.is_met}
                  onChange={(e) => setEditor({ ...editor, is_met: e.target.checked })}
                />
                I’ve met this character in the story
              </label>
            )}
            </div>
            <div className={edited ? 'char-detail-modal-footer' : 'char-form-actions'}>
              {edited && <span className="char-footer-spacer" />}
              <button type="button" className={edited ? 'btn-outline' : 'btn-ghost'} onClick={closeEditor} disabled={savingEditor}>
                Cancel
              </button>
              <button type="submit" className="btn-primary" disabled={savingEditor || !editor.name.trim()}>
                {savingEditor ? 'Saving…' : editor.id ? 'Save changes' : 'Add character'}
              </button>
            </div>
          </form>
        )}
      </ModalDialog>
        </>,
        document.body
      )}
    </section>
  );
}

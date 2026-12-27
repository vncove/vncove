import { useVisitReveal } from '../components/Spoilers';
import { loadCast, ScanStatus, type ScanProgress } from '../components/CastScanStatus';
import { appearanceSource } from '../utils/spriteLayout';
import { isLocalizedDuplicate, effectiveSpoilerLevel, normalizeImage, characterMatchKeys, imageMatchesKeys, isStoryBeatArt, artCharacterResolver, hidesCastArt } from '../utils/artVisibility';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import { Lightbox } from '../components/Lightbox';
import { safeInvoke } from '../hooks/useTauri';
import { useLaunchStore } from '../stores/launchStore';
import { useLibraryStore } from '../stores/libraryStore';
import { GalleryImage, Game, GameCharacter, RouteMap } from '../types';
import { formatError, toAssetUrl } from '../utils/paths';
import { naturalCompare } from '../utils/artStack';
import { showToast } from '../utils/toast';
import { isCharacterConcealed, progressionModeFor } from '../utils/castProgression';
import {
  classifySpriteKind,
  pathLooksLikeScenePack,
  SPRITE_KIND_META,
  type SpriteKind,
} from '../utils/artLayers';
import {
  SPRITE_PART_WORDS,
  SPRITE_ROOT_WORDS,
  wordTokens,
} from '../utils/artClassify';
import {
  assembleScenes,
  assembledAsGalleryImage,
  type AssembledScene,
} from '../utils/sceneAssemble';
import {
  assembleCharacterLooks,
  castCodesFor,
  lookAsGalleryImage,
  type AssembledLook,
} from '../utils/characterAssemble';
import { hayMatchesTokens, tokensFromRouteProgress } from '../utils/artSoftUnlock';
import { computeImageDHash } from '../utils/artHash';
import { distinctArt, stackArtImages, type ArtStack } from '../utils/artStack';
import { AssembledSceneThumb } from '../components/AssembledSceneThumb';
import {
  IconChevronLeft,
  IconStar,
  IconShield,
  IconAlertTriangle,
  IconAlertCircle,
  IconEye,
  IconRefresh,
  IconSearch,
} from '../components/Icons';
import './ArtShelf.css';

type CategoryId = 'all' | 'favorites' | 'cg' | 'bg' | 'sprite' | 'event' | 'ui' | 'other';

const CATEGORIES: { id: CategoryId; label: string }[] = [
  { id: 'all', label: 'All art' },
  { id: 'favorites', label: 'Favorites' },
  { id: 'cg', label: 'CGs' },
  { id: 'bg', label: 'Backgrounds' },
  { id: 'sprite', label: 'Sprites' },
  { id: 'event', label: 'Events' },
  { id: 'ui', label: 'UI' },
  { id: 'other', label: 'Other' },
];

const PAGE_SIZE = 72;
const SCENE_PAGE_SIZE = 36;

const CATEGORY_LABEL: Record<string, string> = {
  cg: 'CG',
  bg: 'Background',
  sprite: 'Sprite',
  event: 'Event',
  ui: 'UI',
  other: 'Other',
};

function roleLabel(role: string): string {
  if (role === 'protagonist') return 'Protagonist';
  if (role === 'primary') return 'Lead';
  if (role === 'main') return 'Main cast';
  return 'Supporting';
}

function plural(n: number, word: string): string {
  return `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
}

/** Dossier / hero thumbs that are modular body stacks without a face plate. */
function isLikelyHeadlessPortrait(url: string | null | undefined): boolean {
  if (!url) return true;
  const paths = url.startsWith('composite:') ? url.slice(10).split('|') : [url];
  const joined = paths.join(' ').toLowerCase();
  if (/portrait_base/.test(joined)) return true;
  const hasFace = /(?:^|[\/_])(?:face|head|mane)(?:[\/_]|$)|portrait\/[^/]*_[a-d]\.|\/[a-z]+_[a-d]\./i.test(
    joined
  );
  if (!hasFace && /_base_/.test(joined) && paths.length >= 1) return true;
  return false;
}

const CATEGORY_SORT_WEIGHT: Record<string, number> = {
  cg: 0,
  event: 1,
  sprite: 2,
  bg: 3,
  ui: 4,
  other: 5,
};

/** What the shelf is for right now — finished gallery vs archive dump vs favorites. */
type BrowseFocus = 'gallery' | 'explore' | 'favorites' | 'new' | 'layers';

const BROWSE_FOCUS: { id: BrowseFocus; label: string; hint: string }[] = [
  { id: 'gallery', label: 'Gallery', hint: 'Finished CGs, scenes and portraits' },
  { id: 'explore', label: 'Everything', hint: 'Finished pictures and the loose parts they’re made of' },
  { id: 'new', label: 'New', hint: 'Added since you last opened this shelf' },
  { id: 'layers', label: 'Layers', hint: 'The loose parts: clothes, faces and scene pieces' },
];

/**
 * Numbered composite plates inside a scene pack. Category may be cg/event after
 * classify, but the Gallery wall should show the assembled scene — not every layer.
 */
function isScenePackCompositeLayer(img: GalleryImage): boolean {
  const folder = (img.folder || '').replace(/\\/g, '/');
  if (!pathLooksLikeScenePack(folder)) return false;
  const kind = classifySpriteKind({ ...img, category: 'sprite' });
  return kind === 'scene_layer' || kind === 'detail';
}

/** Finished pieces a reader wants on a gallery wall — not wardrobe dumps or UI chrome. */
function isGalleryPiece(img: GalleryImage): boolean {
  if (isScenePackCompositeLayer(img)) return false;
  const cat = (img.category || '').toLowerCase();
  if (cat === 'cg' || cat === 'event' || cat === 'bg') return true;
  if (cat === 'sprite') {
    const kind = classifySpriteKind(img);
    return kind === 'portrait' || kind === 'sprite';
  }
  return false;
}

/** Raw extract noise: scene packs, clothes/face plates, UI. */
function isSourceDump(img: GalleryImage): boolean {
  if (isScenePackCompositeLayer(img)) return true;
  const cat = (img.category || '').toLowerCase();
  if (cat === 'ui' || cat === 'other') return true;
  if (cat !== 'sprite') return false;
  const kind = classifySpriteKind(img);
  return (
    kind === 'scene_layer' ||
    kind === 'clothes' ||
    kind === 'expression' ||
    kind === 'body' ||
    kind === 'detail'
  );
}

function compareArtSmart(a: GalleryImage, b: GalleryImage): number {
  const ca = CATEGORY_SORT_WEIGHT[(a.category || 'other').toLowerCase()] ?? 9;
  const cb = CATEGORY_SORT_WEIGHT[(b.category || 'other').toLowerCase()] ?? 9;
  if (ca !== cb) return ca - cb;
  const na = (a.character_name || '\uffff').toLowerCase();
  const nb = (b.character_name || '\uffff').toLowerCase();
  if (na !== nb) return na.localeCompare(nb);
  const fa = a.folder || '';
  const fb = b.folder || '';
  if (fa !== fb) return naturalCompare(fa, fb);
  return naturalCompare(a.name, b.name);
}

/** Gallery explore: favorites → from your reading → CGs/events → portraits → rest. */
function galleryRank(img: GalleryImage, fromReading: boolean): number {
  if (img.is_favorite) return 0;
  if (fromReading) return 1;
  const cat = (img.category || '').toLowerCase();
  if (cat === 'cg') return 2;
  if (cat === 'event') return 3;
  if (cat === 'sprite') {
    const kind = classifySpriteKind(img);
    if (kind === 'portrait') return 4;
    if (kind === 'sprite') return 5;
    if (kind === 'scene_layer') return 8;
    return 7;
  }
  if (cat === 'bg') return 6;
  return 9;
}

function compareArtGallery(
  a: GalleryImage,
  b: GalleryImage,
  isFromReading: (img: GalleryImage) => boolean
): number {
  const ra = galleryRank(a, isFromReading(a));
  const rb = galleryRank(b, isFromReading(b));
  if (ra !== rb) return ra - rb;
  return compareArtSmart(a, b);
}

function sceneGroupLabel(folder: string): string {
  if (!folder) return 'Loose files';
  const parts = folder.replace(/\\/g, '/').split('/').filter(Boolean);
  // Prefer the scene-pack folder under a cast id (`MordanBanquet`, `Sorrel_Date_Clothes`).
  for (let i = parts.length - 1; i >= 0; i--) {
    const tokens = wordTokens(parts[i]);
    if (tokens.some((t) => SPRITE_PART_WORDS.has(t))) continue;
    if (tokens.some((t) => SPRITE_ROOT_WORDS.has(t))) continue;
    return parts[i];
  }
  return parts[parts.length - 1] || 'Loose files';
}

/** Avoid blank mid-crops: tall sprites/layers use contain + top; wide CGs/BGs stay cover. */
function thumbPresentation(
  img: GalleryImage,
  spriteKind: SpriteKind | null
): { fit: 'cover' | 'contain'; pos: 'top' | 'center'; frame: string } {
  const cat = (img.category || 'other').toLowerCase();
  const w = img.width || 0;
  const h = img.height || 0;
  const tall = w > 0 && h > 0 ? h / w >= 1.1 : false;
  const wide = w > 0 && h > 0 ? w / h >= 1.25 : false;

  if (cat === 'bg' || cat === 'cg' || cat === 'event') {
    return { fit: 'cover', pos: 'center', frame: wide || (!w && !h) ? 'frame-wide' : 'frame-square' };
  }
  if (cat === 'ui') {
    return { fit: 'contain', pos: 'center', frame: 'frame-square' };
  }

  // Sprites, portraits, faces, clothes, scene layers — usually transparent & upright.
  if (cat === 'sprite' || spriteKind) {
    const portraitish =
      spriteKind === 'portrait' ||
      spriteKind === 'expression' ||
      spriteKind === 'body' ||
      spriteKind === 'sprite' ||
      tall;
    if (portraitish || !wide) {
      return { fit: 'contain', pos: 'top', frame: 'frame-portrait' };
    }
    return { fit: 'contain', pos: 'center', frame: 'frame-wide' };
  }

  if (tall) return { fit: 'contain', pos: 'top', frame: 'frame-portrait' };
  return { fit: 'cover', pos: 'center', frame: 'frame-wide' };
}

type CharacterSectionId = SpriteKind | 'cg' | 'event';

const CHARACTER_SECTIONS: {
  id: CharacterSectionId;
  label: string;
  categories: string[];
  spriteKind?: SpriteKind;
}[] = [
  // Story art first — wardrobe plates fold under Looks when assembled.
  { id: 'cg', label: 'CGs', categories: ['cg'] },
  { id: 'event', label: 'Events', categories: ['event'] },
  { id: 'portrait', label: 'Portraits', categories: ['sprite'], spriteKind: 'portrait' },
  { id: 'sprite', label: 'Sprites', categories: ['sprite'], spriteKind: 'sprite' },
  { id: 'expression', label: 'Expressions', categories: ['sprite'], spriteKind: 'expression' },
  { id: 'body', label: 'Bodies', categories: ['sprite'], spriteKind: 'body' },
  { id: 'clothes', label: 'Clothes', categories: ['sprite'], spriteKind: 'clothes' },
  { id: 'detail', label: 'Shading & details', categories: ['sprite'], spriteKind: 'detail' },
  { id: 'scene_layer', label: 'Scene layers', categories: ['sprite'], spriteKind: 'scene_layer' },
];

function folderLabel(folder: string): string {
  if (!folder) return 'Main folder';
  const cleaned = folder
    .replace(/\\/g, '/')
    .replace(/^(?:art\/character|images\/sprites|images|art)\//i, '');
  return cleaned || folder;
}

type NavKey =
  | { kind: 'category'; id: CategoryId }
  | { kind: 'folder'; path: string };

type SortOrder = 'smart' | 'gallery' | 'favorites' | 'recent' | 'name' | 'size' | 'folder';
type SpoilerLevel = 0 | 1 | 2;

const SPOILER_LEVELS = [
  [0, 'Hidden', IconShield, 'Hide spoilers and lock scenes from routes you haven’t started'],
  [1, 'Minor', IconAlertTriangle, 'Unlock scenes from your routes; keep endings and mature art hidden'],
  [2, 'Full', IconAlertCircle, 'Show every image'],
] as const;

const TILE_SIZES = [
  ['sm', 'S', 'Small tiles'],
  ['md', 'M', 'Medium tiles'],
  ['lg', 'L', 'Large tiles'],
] as const;

export function ArtShelf() {
  const { id: gameId } = useParams<{ id: string }>();
  const [showArt, artToggle] = useVisitReveal('art', gameId, () => {
    setRevealed(new Set());
    setSpoilerLevelState(0);
    setQuery('');
    setLightboxIndex(null);
    setLightboxAssembled(null);
  });
  // The reveal button moves between the page and its header, so keyboard focus has to follow it.
  const pageRef = useRef<HTMLDivElement | null>(null);
  const wasShown = useRef(showArt);
  useEffect(() => {
    if (wasShown.current === showArt) return;
    wasShown.current = showArt;
    pageRef.current?.querySelector<HTMLElement>('.arts-reveal button')?.focus({ preventScroll: true });
  }, [showArt]);
  const navigate = useNavigate();
  const updateGame = useLibraryStore((s) => s.updateGame);

  const [searchParams] = useSearchParams();
  const [game, setGame] = useState<Game | null>(null);
  const [characters, setCharacters] = useState<GameCharacter[]>([]);
  const [allImages, setImages] = useState<GalleryImage[]>([]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState(() => searchParams.get('q') || '');
  // Remembered per game, like the Characters tab's spoiler setting.
  const spoilerKey = `vncove.art.spoilers.${gameId ?? ''}`;
  const [spoilerLevel, setSpoilerLevelState] = useState<SpoilerLevel>(() => {
    try {
      if (!showArt) return 0;
      const raw = localStorage.getItem(spoilerKey);
      return raw === '1' ? 1 : raw === '2' ? 2 : 0;
    } catch {
      return 0;
    }
  });
  const setSpoilerLevel = (level: SpoilerLevel) => {
    setSpoilerLevelState(level);
    if (artToggle) return;
    try {
      localStorage.setItem(spoilerKey, String(level));
    } catch {
      /* storage unavailable */
    }
  };
  const [selectedCharacter, setSelectedCharacter] = useState<string>(
    () => searchParams.get('char') || 'all'
  );
  const sortKey = `vncove.art.sort.${gameId ?? ''}`;
  const [sortOrder, setSortOrderState] = useState<SortOrder>(() => {
    try {
      const raw = localStorage.getItem(sortKey);
      if (
        raw === 'smart' ||
        raw === 'gallery' ||
        raw === 'favorites' ||
        raw === 'recent' ||
        raw === 'name' ||
        raw === 'size' ||
        raw === 'folder'
      ) {
        return raw;
      }
      if (raw === 'default') return 'gallery';
    } catch {
      /* storage unavailable */
    }
    return 'gallery';
  });
  const setSortOrder = (order: SortOrder) => {
    setSortOrderState(order);
    try {
      localStorage.setItem(sortKey, order);
    } catch {
      /* storage unavailable */
    }
  };
  const visitKey = `vncove.art.visited.${gameId ?? ''}`;
  const [lastVisitIso] = useState<string | null>(() => {
    try {
      return localStorage.getItem(visitKey);
    } catch {
      return null;
    }
  });
  const [routeMap, setRouteMap] = useState<RouteMap | null>(null);
  const [lookSlot, setLookSlot] = useState('');
  const [tileSize, setTileSize] = useState<'sm' | 'md' | 'lg'>('md');
  const stackKey = `vncove.art.stack.${gameId ?? ''}`;
  const [stackSimilar, setStackSimilarState] = useState<boolean>(() => {
    try {
      const raw = localStorage.getItem(stackKey);
      return raw === null ? true : raw === '1';
    } catch {
      return true;
    }
  });
  const setStackSimilar = (next: boolean) => {
    setStackSimilarState(next);
    try {
      localStorage.setItem(stackKey, next ? '1' : '0');
    } catch {
      /* storage unavailable */
    }
  };
  const [revealed, setRevealed] = useState<Set<string>>(() => new Set());
  const [copies, setCopies] = useState<Map<string, number>>(() => new Map());
  const [indexedGame, setIndexedGame] = useState<{ id: string } | null>(null);
  const [focusedLook, setFocusedLook] = useState('');
  const [lookChoices, setLookChoices] = useState<Record<string, Record<string, string>>>({});
  useEffect(() => {
    if (!gameId || indexedGame?.id !== gameId) return;
    let cancelled = false;
    void safeInvoke<string[][]>('art_duplicate_groups', { gameId }).then((groups) => {
      if (cancelled || !groups) return;
      const index = new Map<string, number>();
      groups.forEach((paths, id) => paths.forEach((path) => index.set(path, id)));
      setCopies(index);
    }).catch(() => { /* Filename and visual stacking remain available. */ });
    return () => { cancelled = true; };
  }, [gameId, indexedGame]);

  const [dHashes, setDHashes] = useState<Map<string, string>>(() => new Map());
  const dHashAttemptedRef = useRef<Set<string>>(new Set());
  const [expandedStacks, setExpandedStacks] = useState<Set<string>>(() => new Set());
  const toggleStackExpand = (stackId: string) =>
    setExpandedStacks((prev) => {
      const next = new Set(prev);
      if (next.has(stackId)) next.delete(stackId);
      else next.add(stackId);
      return next;
    });

  const [nav, setNav] = useState<NavKey>(() => {
    const cat = searchParams.get('cat') as CategoryId | null;
    if (cat && CATEGORIES.some((c) => c.id === cat)) {
      return { kind: 'category', id: cat };
    }
    const folder = searchParams.get('folder');
    if (folder) {
      return { kind: 'folder', path: folder };
    }
    return { kind: 'category', id: 'all' };
  });

  const focusKey = `vncove.art.focus.${gameId ?? ''}`;
  const [browseFocus, setBrowseFocusState] = useState<BrowseFocus>(() => {
    try {
      const raw = localStorage.getItem(focusKey);
      if (raw === 'gallery' || raw === 'explore' || raw === 'favorites' || raw === 'new' || raw === 'layers') {
        return raw;
      }
    } catch {
      /* storage unavailable */
    }
    return 'gallery';
  });
  const setBrowseFocus = (focus: BrowseFocus) => {
    setBrowseFocusState(focus);
    try {
      localStorage.setItem(focusKey, focus);
    } catch {
      /* storage unavailable */
    }
    if (focus === 'favorites') {
      setNav({ kind: 'category', id: 'favorites' });
    } else {
      setNav((prev) =>
        prev.kind === 'category' && prev.id === 'favorites'
          ? { kind: 'category', id: 'all' }
          : prev
      );
    }
  };

  const [visibleCount, setVisibleCount] = useState(PAGE_SIZE);
  const [assembledVisibleCount, setAssembledVisibleCount] = useState(SCENE_PAGE_SIZE);
  const [lightboxIndex, setLightboxIndex] = useState<number | null>(null);
  /** When set, lightbox browses assembled CGs instead of the raw gallery list. */
  const [lightboxAssembled, setLightboxAssembled] = useState<GalleryImage[] | null>(null);
  const sentinelRef = useRef<HTMLDivElement | null>(null);

  const backToGame = () => {
    if (gameId) navigate(`/game/${gameId}`);
    else navigate('/');
  };

  const [castProgress, setCastProgress] = useState<ScanProgress | null>(null);
  const portraitRevision = useLaunchStore((s) => gameId ? s.portraitRevision[gameId] : undefined);
  useEffect(() => {
    if (!gameId) return;
    let cancelled = false;
    setCastProgress(['Checking character progress', 0, 0]);
    void loadCast(gameId, progress => { if (!cancelled) setCastProgress(progress); })
      .then((chars) => { if (!cancelled) setCharacters(chars || []); })
      .catch(() => { if (!cancelled) setCharacters([]); })
      .finally(() => { if (!cancelled) setCastProgress(null); });
    return () => { cancelled = true; };
  }, [gameId, portraitRevision]);

  const load = useCallback(async () => {
    if (!gameId) return;
    setLoading(true);
    setError(null);
    try {
      const g = await safeInvoke<Game>('get_game', { id: gameId });
      setGame(g);

      const imgs = await safeInvoke<GalleryImage[]>('list_game_art', { gameId });
      dHashAttemptedRef.current.clear();
      setDHashes(new Map());
      setCopies(new Map());
      setIndexedGame({ id: gameId });
      setImages((imgs || []).map(normalizeImage));
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLoading(false);
    }
  }, [gameId]);

  useEffect(() => {
    void load();
  }, [load]);

  // Stamp visit on leave so "New" means since last time you opened this shelf.
  useEffect(() => {
    if (!gameId) return;
    return () => {
      try {
        localStorage.setItem(visitKey, new Date().toISOString());
      } catch {
        /* storage unavailable */
      }
    };
  }, [gameId, visitKey]);

  // Soft "from your reading" tokens via route progress (seen labels → folder/name match).
  useEffect(() => {
    if (!gameId) return;
    let cancelled = false;
    void (async () => {
      try {
        const map = await safeInvoke<RouteMap | null>('get_route_guide', { gameId });
        if (!cancelled) setRouteMap(map);
      } catch {
        if (!cancelled) setRouteMap(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [gameId, portraitRevision]);

  const seenTokens = useMemo(
    () => tokensFromRouteProgress(routeMap, characters.flatMap((c) => [c.name, ...(c.aliases || '').split(',')])),
    [routeMap, characters]
  );

  useEffect(() => {
    setVisibleCount(PAGE_SIZE);
    setAssembledVisibleCount(SCENE_PAGE_SIZE);
  }, [nav, query, selectedCharacter, sortOrder, browseFocus]);

  // The Characters tab hides people the reader hasn't met; the gallery must not name them either.
  const progressionMode = useMemo(
    () => (gameId ? progressionModeFor(gameId, characters) : false),
    [gameId, characters]
  );
  const cast = useMemo(() => {
    const concealed = characters.filter((c) => isCharacterConcealed(c, progressionMode));
    const concealedIds = new Set(concealed.map((c) => c.id));
    const resolveChar = artCharacterResolver(characters);
    const counts = new Map<string, number>();
    const hiddenPaths = new Set<string>();

    for (const img of allImages) {
      const who = resolveChar(img);
      if (hidesCastArt(img, who, concealedIds)) {
        hiddenPaths.add(img.path);
        continue;
      }
      if (who) counts.set(who.id, (counts.get(who.id) || 0) + 1);
    }

    const roleWeight = (role: string) =>
      role === 'protagonist' || role === 'primary' || role === 'main' ? 0 : 1;
    const open = characters
      .filter((c) => !concealedIds.has(c.id) && (counts.get(c.id) || 0) > 0)
      .map((char) => ({ char, count: counts.get(char.id) || 0 }))
      .sort(
        (a, b) =>
          roleWeight(a.char.role) - roleWeight(b.char.role) ||
          b.count - a.count ||
          a.char.name.localeCompare(b.char.name)
      );
    return { open, concealed, hiddenPaths };
  }, [characters, allImages, progressionMode]);

  // Exclude unencountered cast before indexing folders, composing scenes,
  // searching, and building the viewer sequence. A layer can identify a
  // character by its filename even when the engine labels it Other.
  const images = useMemo(
    () => allImages.filter(img => !cast.hiddenPaths.has(img.path)),
    [allImages, cast.hiddenPaths]
  );

  /** Layer packs → one default composite each (variant A / unlettered). */
  const assembledScenes = useMemo(() => assembleScenes(images), [images]);
  const assembledFolderSet = useMemo(
    () => new Set(assembledScenes.map((s) => s.folder)),
    [assembledScenes]
  );

  const isNewSinceVisit = useCallback(
    (img: GalleryImage) => {
      if (!lastVisitIso || !img.created_at) return false;
      return img.created_at > lastVisitIso;
    },
    [lastVisitIso]
  );

  const focusImages = useMemo(() => {
    const castScoped = selectedCharacter !== 'all';
    return images.filter((img) => {
      if (browseFocus === 'favorites') return Boolean(img.is_favorite);
      if (browseFocus === 'new') return isNewSinceVisit(img);
      if (!castScoped && browseFocus === 'gallery') {
        if (assembledFolderSet.has(img.folder || '')) return false;
        if (isLocalizedDuplicate(img.folder || '')) return false;
        return isGalleryPiece(img);
      }
      if (!castScoped && browseFocus === 'layers') return isSourceDump(img);
      return true;
    });
  }, [images, browseFocus, selectedCharacter, assembledFolderSet, isNewSinceVisit]);

  const categoryCounts = useMemo(() => {
    const c: Record<string, number> = {
      all: focusImages.length,
      favorites: images.filter((img) => img.is_favorite).length,
    };
    for (const img of focusImages) {
      const cat = img.category || 'other';
      c[cat] = (c[cat] || 0) + 1;
    }
    if (
      selectedCharacter === 'all' &&
      (browseFocus === 'gallery' || browseFocus === 'explore')
    ) {
      for (const scene of assembledScenes) {
        c.all += 1;
        c[scene.category] = (c[scene.category] || 0) + 1;
      }
    }
    return c;
  }, [focusImages, images, assembledScenes, browseFocus, selectedCharacter]);

  // Every category this game has stays listed, even at 0, so the page doesn't move when the
  // reader switches between Gallery, New and Layers.
  const shownCategories = useMemo(
    () =>
      new Set<string>([
        'all',
        'favorites',
        ...images.map((img) => img.category || 'other'),
        ...assembledScenes.map((scene) => scene.category),
      ]),
    [images, assembledScenes]
  );

  // Only folders with something in this view: a folder's name can hint at a scene.
  const folders = useMemo(() => {
    const map = new Map<string, number>();
    for (const img of focusImages) {
      const f = img.folder || '';
      map.set(f, (map.get(f) || 0) + 1);
    }
    return [...map.entries()]
      .sort((a, b) => {
        if (!a[0]) return 1;
        if (!b[0]) return -1;
        return a[0].localeCompare(b[0]) || b[1] - a[1];
      })
      .map(([path, count]) => ({ path, count }));
  }, [focusImages]);

  const isCharacterHidden = useCallback((img: GalleryImage) => cast.hiddenPaths.has(img.path), [cast]);

  /** A folder named after someone not met yet ("sprites/lyra") is shown without its name. */
  const isFolderHidden = useCallback(
    (folder: string) => {
      if (cast.concealed.length === 0 || !folder) return false;
      const tokens = new Set(folder.split('/').flatMap(wordTokens));
      return cast.concealed.some((c) =>
        [c.name, ...(c.aliases || '').split(',')]
          .flatMap((n) => n.toLowerCase().trim().split(/\s+/))
          .some((part) => part.length >= 3 && tokens.has(part))
      );
    },
    [cast]
  );

  const isFromReading = useCallback(
    (img: GalleryImage) => {
      // Ranking badge: route tokens, or CGs already linked to someone you've met.
      if (hayMatchesTokens(`${img.folder || ''} ${img.name}`, seenTokens)) return true;
      if (img.character_id) {
        const who = characters.find((c) => c.id === img.character_id);
        if (who?.is_met) {
          const cat = (img.category || '').toLowerCase();
          if (cat === 'cg' || cat === 'event') return true;
        }
      }
      return false;
    },
    [characters, seenTokens]
  );

  /**
   * Soft unlock: story CGs / scene packs stay locked until route progress matches
   * (or Spoilers → Full). Wardrobe + met-cast stills stay open. Meeting a cast
   * member alone must not dump their entire CG set.
   */
  const isSoftUnlocked = useCallback(
    (img: GalleryImage) => {
      if (spoilerLevel === 2) return true;
      if (img.is_favorite) return true;
      if (cast.hiddenPaths.has(img.path)) return false;
      if (!isStoryBeatArt(img)) return true;
      return hayMatchesTokens(`${img.folder || ''} ${img.name}`, seenTokens);
    },
    [spoilerLevel, cast.hiddenPaths, seenTokens]
  );

  const isSpoiler = useCallback(
    (img: GalleryImage) => {
      if (revealed.has(img.path)) return false;
      // Unmet characters stay covered at every spoiler level, as they do on the Characters tab.
      if (cast.hiddenPaths.has(img.path)) return true;
      if (spoilerLevel === 2) return false;
      // Soft-lock unread route art even when its spoiler_level would otherwise show.
      if (!isSoftUnlocked(img)) return true;
      const level = effectiveSpoilerLevel(img);
      if (spoilerLevel === 0) return level > 0;
      return level >= 2;
    },
    [spoilerLevel, revealed, cast, isSoftUnlocked]
  );

  const reveal = (img: GalleryImage) =>
    setRevealed((prev) => {
      const next = new Set(prev);
      next.add(img.path);
      return next;
    });

  const handleToggleFavorite = async (img: GalleryImage) => {
    const nextFav = !img.is_favorite;
    const apply = (fav: boolean) =>
      setImages((prev) => prev.map((x) => (x.path === img.path ? { ...x, is_favorite: fav } : x)));
    apply(nextFav);
    if (img.id) {
      try {
        await safeInvoke('toggle_art_favorite', { artId: img.id, favorite: nextFav });
      } catch {
        apply(!nextFav);
        showToast('Couldn’t update the favorite. Try again.', 'error');
      }
    }
  };

  const matchingImages = useMemo(() => {
    const q = query.trim().toLowerCase();
    const charObj =
      selectedCharacter === 'all'
        ? null
        : characters.find((c) => c.name === selectedCharacter || c.id === selectedCharacter) ?? null;
    const charKeys = charObj ? characterMatchKeys(charObj) : null;
    const list = images.filter((img) => {
      // Cast view keeps the full wardrobe/expression breakdown; focus chips apply to the wall.
      const castScoped = selectedCharacter !== 'all';
      if (browseFocus === 'favorites' || (nav.kind === 'category' && nav.id === 'favorites')) {
        if (!img.is_favorite) return false;
      } else if (browseFocus === 'new') {
        if (!isNewSinceVisit(img)) return false;
      } else if (!castScoped && browseFocus === 'gallery') {
        if (assembledFolderSet.has(img.folder || '')) return false;
        if (isLocalizedDuplicate(img.folder || '')) return false;
        if (!isGalleryPiece(img)) return false;
      } else if (!castScoped && browseFocus === 'layers') {
        if (!isSourceDump(img)) return false;
      }

      if (nav.kind === 'category') {
        if (nav.id === 'favorites') {
          if (!img.is_favorite) return false;
        } else if (nav.id !== 'all') {
          if ((img.category || 'other') !== nav.id) return false;
        }
      } else if ((img.folder || '') !== nav.path) {
        return false;
      }

      if (selectedCharacter !== 'all') {
        if (
          !charObj ||
          !charKeys ||
          !imageMatchesKeys(img, charKeys, charObj.id, charObj.name, charObj.notes)
        ) {
          return false;
        }
      }

      if (q) {
        // Searching must not reveal which images belong to someone not met yet.
        const hay = (
          isCharacterHidden(img)
            ? img.user_notes || ''
            : `${img.name} ${img.folder || ''} ${img.character_name || ''} ${img.user_notes || ''}`
        ).toLowerCase();
        if (!hay.includes(q)) return false;
      }

      return true;
    });

    const sorted = list.sort((a, b) => {
      if (sortOrder === 'size') return (b.file_size_bytes || 0) - (a.file_size_bytes || 0);
      if (sortOrder === 'folder') {
        return naturalCompare(a.folder || '', b.folder || '') || naturalCompare(a.name, b.name);
      }
      if (sortOrder === 'name') return naturalCompare(a.name, b.name);
      if (sortOrder === 'recent') {
        return (b.created_at || '').localeCompare(a.created_at || '') || compareArtSmart(a, b);
      }
      if (sortOrder === 'favorites') {
        if (Boolean(a.is_favorite) !== Boolean(b.is_favorite)) return a.is_favorite ? -1 : 1;
        return compareArtGallery(a, b, isFromReading);
      }
      if (sortOrder === 'smart') {
        if (Boolean(a.is_favorite) !== Boolean(b.is_favorite)) return a.is_favorite ? -1 : 1;
        return compareArtSmart(a, b);
      }
      // gallery (default) — story art wall
      return compareArtGallery(a, b, isFromReading);
    });

    // Pose permutations are collapsed by stacking (see artStack.ts), not dropped here.
    return sorted;
  }, [
    images,
    nav,
    query,
    selectedCharacter,
    sortOrder,
    characters,
    isCharacterHidden,
    browseFocus,
    isNewSinceVisit,
    isFromReading,
    assembledFolderSet,
  ]);

  const filtered = useMemo(() =>
    stackSimilar && browseFocus !== 'layers'
      ? distinctArt(matchingImages, copies, isSpoiler)
      : matchingImages,
    [matchingImages, copies, stackSimilar, browseFocus, isSpoiler]);
  const copyCount = matchingImages.length - filtered.length;

  /** Source dumps matching the current cast/folder/search — for the collapsible archive under Gallery. */
  const sourceDumpCount = useMemo(() => {
    if (browseFocus !== 'gallery') return 0;
    const q = query.trim().toLowerCase();
    const charObj =
      selectedCharacter === 'all'
        ? null
        : characters.find((c) => c.name === selectedCharacter || c.id === selectedCharacter) ?? null;
    const charKeys = charObj ? characterMatchKeys(charObj) : null;
    return images.filter((img) => {
      if (!isSourceDump(img)) return false;
      if (nav.kind === 'category' && nav.id !== 'all' && nav.id !== 'favorites') {
        if ((img.category || 'other') !== nav.id) return false;
      } else if (nav.kind === 'folder' && (img.folder || '') !== nav.path) {
        return false;
      }
      if (
        charObj &&
        charKeys &&
        !imageMatchesKeys(img, charKeys, charObj.id, charObj.name, charObj.notes)
      ) {
        return false;
      }
      if (q) {
        const hay = `${img.name} ${img.folder || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    }).length;
  }, [browseFocus, images, nav, query, selectedCharacter, characters]);

  const selectedCharObj = useMemo(() => {
    if (selectedCharacter === 'all') return null;
    return (
      characters.find((c) => c.name === selectedCharacter || c.id === selectedCharacter) ?? null
    );
  }, [characters, selectedCharacter]);

  const filteredAssembled = useMemo(() => {
    if (assembledScenes.length === 0) return [] as AssembledScene[];
    // Gallery wall + Everything; Layers/Favorites/New browse the raw grid instead.
    if (browseFocus === 'layers' || browseFocus === 'favorites' || browseFocus === 'new') {
      return [] as AssembledScene[];
    }
    if (nav.kind === 'category') {
      if (nav.id === 'favorites' || nav.id === 'ui' || nav.id === 'bg' || nav.id === 'sprite' || nav.id === 'other') {
        return [];
      }
    }

    const q = query.trim().toLowerCase();
    const charObj = selectedCharObj;
    const charKeys = charObj ? characterMatchKeys(charObj) : null;

    const list = assembledScenes.filter((scene) => {
      if (nav.kind === 'category') {
        if (nav.id === 'cg' && scene.category !== 'cg') return false;
        if (nav.id === 'event' && scene.category !== 'event') return false;
      } else if (nav.kind === 'folder') {
        const folder = scene.folder.replace(/\\/g, '/');
        const path = nav.path.replace(/\\/g, '/');
        if (folder !== path && !folder.startsWith(path ? `${path}/` : '')) return false;
      }

      if (charObj && charKeys) {
        const asImg = assembledAsGalleryImage(scene);
        if (!imageMatchesKeys(asImg, charKeys, charObj.id, charObj.name, charObj.notes)) {
          return false;
        }
      }

      if (q) {
        const hay = `${scene.title} ${scene.folder} ${scene.character_name || ''}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }

      return true;
    });

    return list.sort((a, b) => {
      const sa = hayMatchesTokens(`${a.folder} ${a.title}`, seenTokens) ? 0 : 1;
      const sb = hayMatchesTokens(`${b.folder} ${b.title}`, seenTokens) ? 0 : 1;
      if (sa !== sb) return sa - sb;
      if (a.category !== b.category) return a.category === 'cg' ? -1 : 1;
      return naturalCompare(a.title, b.title);
    });
  }, [assembledScenes, nav, query, selectedCharObj, browseFocus, seenTokens]);

  const characterView = useMemo(() => {
    if (!selectedCharObj) return null;
    const kindOf = new Map<string, SpriteKind>();
    for (const img of filtered) {
      if ((img.category || '').toLowerCase() === 'sprite') {
        kindOf.set(img.path, classifySpriteKind(img));
      }
    }
    const sections = CHARACTER_SECTIONS.map((section) => {
      const items = filtered.filter((img) => {
        const cat = (img.category || 'other').toLowerCase();
        if (!section.categories.includes(cat)) return false;
        if (section.spriteKind) return kindOf.get(img.path) === section.spriteKind;
        return true;
      });
      const groups = new Map<string, GalleryImage[]>();
      for (const img of items) {
        // Layer packs (clothes/face/…) stay one group; scene packs keep their folder name.
        const label =
          section.spriteKind &&
          ['clothes', 'expression', 'body', 'detail', 'portrait'].includes(section.spriteKind)
            ? SPRITE_KIND_META[section.spriteKind].label
            : sceneGroupLabel(img.folder || '');
        const list = groups.get(label) || [];
        list.push(img);
        groups.set(label, list);
      }
      const grouped = [...groups.entries()]
        .sort((a, b) => naturalCompare(a[0], b[0]))
        .map(([label, imgs]) => ({
          label,
          images: imgs.sort((a, b) => naturalCompare(a.name, b.name)),
        }));
      return { ...section, items, grouped };
    }).filter((s) => s.items.length > 0);

    const kindCounts: Partial<Record<SpriteKind, number>> = {};
    for (const kind of kindOf.values()) {
      kindCounts[kind] = (kindCounts[kind] || 0) + 1;
    }
    const counts = {
      portrait: kindCounts.portrait || 0,
      expression: kindCounts.expression || 0,
      body: kindCounts.body || 0,
      clothes: kindCounts.clothes || 0,
      sprite: kindCounts.sprite || 0,
      detail: kindCounts.detail || 0,
      scene_layer: kindCounts.scene_layer || 0,
      cg: filtered.filter((i) => i.category === 'cg').length,
      event: filtered.filter((i) => i.category === 'event').length,
    };
    return { char: selectedCharObj, sections, counts };
  }, [selectedCharObj, filtered]);

  const assembledLooks = useMemo(() => {
    if (!selectedCharObj) return [] as AssembledLook[];
    const available = images.filter((img) => !isSpoiler(img));
    const codes = castCodesFor(selectedCharObj, available, characterMatchKeys(selectedCharObj), characters, images);
    return assembleCharacterLooks(available, selectedCharObj, codes, lookChoices[selectedCharObj.id]);
  }, [selectedCharObj, characters, images, isSpoiler, lookChoices]);

  const fullBodyLooks = useMemo(
    () => assembledLooks.filter((l) => l.kind === 'full'),
    [assembledLooks]
  );
  const editableLooks = fullBodyLooks.filter((look) => look.options?.length);
  const activePose = editableLooks.find((look) => look.id === focusedLook) ?? editableLooks[0];
  const slots = activePose?.options ?? [];
  const currentSlot = slots.find(({ slot }) => slot === lookSlot) ?? slots[0];
  const bustLooks = useMemo(
    () => assembledLooks.filter((l) => l.kind === 'bust'),
    [assembledLooks]
  );

  type DisplayStack = ArtStack & { parentStackId?: string };

  const expandSelectedStacks = useCallback(
    (stacks: ArtStack[]): DisplayStack[] => {
      if (expandedStacks.size === 0) return stacks;
      const out: DisplayStack[] = [];
      for (const st of stacks) {
        if (st.items.length > 1 && expandedStacks.has(st.id)) {
          for (const item of st.items) {
            out.push({
              id: `${st.id}::${item.path}`,
              cover: item,
              items: [item],
              label: item.name,
              parentStackId: st.id,
            });
          }
        } else {
          out.push(st);
        }
      }
      return out;
    },
    [expandedStacks]
  );

  const stackedFiltered = useMemo<DisplayStack[]>(() => {
    if (stackSimilar && !selectedCharObj && browseFocus !== 'layers') {
      return expandSelectedStacks(stackArtImages(filtered, dHashes, isSpoiler));
    }
    return filtered.map((img) => ({
      id: img.path,
      cover: img,
      items: [img],
      label: img.name,
    }));
  }, [stackSimilar, selectedCharObj, browseFocus, filtered, dHashes, isSpoiler, expandSelectedStacks]);

  const storyUnlockSummary = useMemo(() => {
    if (seenTokens.size === 0) return null;
    // Reading tokens are estimates. Peeking, favoriting or disabling spoilers is not progress.
    const story = [
      ...distinctArt(matchingImages.filter(isStoryBeatArt), copies, (img) =>
        !hayMatchesTokens(`${img.folder || ''} ${img.name}`, seenTokens)),
      ...filteredAssembled.map(assembledAsGalleryImage),
    ];
    if (!story.length) return null;
    const matched = story.filter((img) =>
      hayMatchesTokens(`${img.folder || ''} ${img.name}`, seenTokens)).length;
    return `${matched} of ${story.length} story images look like scenes you’ve reached`;
  }, [seenTokens, matchingImages, filteredAssembled, copies]);

  // Progressive perceptual dHash for same-folder candidates so 99% visually similar
  // images with different filenames also merge into stacks.
  useEffect(() => {
    if (!stackSimilar || browseFocus === 'layers' || filtered.length < 2) return;
    const byBucket = new Map<string, GalleryImage[]>();
    for (const img of filtered.slice(0, visibleCount + 48)) {
      if (isSpoiler(img)) continue;
      const key = `${(img.category || 'other').toLowerCase()}|${(img.folder || '').toLowerCase()}`;
      const list = byBucket.get(key) || [];
      list.push(img);
      byBucket.set(key, list);
    }
    const candidates = [...byBucket.values()]
      .filter((list) => list.length >= 2)
      .flat()
      .filter((img) => !dHashAttemptedRef.current.has(img.path));
    if (candidates.length === 0) return;

    let cancelled = false;
    void (async () => {
      for (let i = 0; i < candidates.length; i += 48) {
        if (cancelled) return;
        const chunk = candidates.slice(i, i + 48);
        const updates = new Map<string, string>();
        for (let offset = 0; offset < chunk.length; offset += 6) {
          const batch = chunk.slice(offset, offset + 6);
          const hashes = await Promise.all(batch.map((img) => computeImageDHash(img.path)));
          if (cancelled) return;
          hashes.forEach((hash, index) => {
            if (hash) updates.set(batch[index].path, hash);
          });
        }
        for (const img of chunk) dHashAttemptedRef.current.add(img.path);
        if (updates.size) setDHashes((prev) => new Map([...prev, ...updates]));
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [stackSimilar, browseFocus, filtered, visibleCount, isSpoiler]);

  const shownStacks = stackedFiltered.slice(0, visibleCount);
  const hasMore = visibleCount < stackedFiltered.length;

  useEffect(() => {
    const el = sentinelRef.current;
    if (!el || !hasMore) return;
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setVisibleCount((n) => Math.min(n + PAGE_SIZE, stackedFiltered.length));
        }
      },
      { rootMargin: '240px' }
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, [hasMore, stackedFiltered.length, shownStacks.length]);

  // The viewer has nothing to show once a filter change empties the list under it.
  useEffect(() => {
    if (lightboxIndex === null) return;
    if (lightboxAssembled) {
      if (lightboxAssembled.length === 0) {
        setLightboxIndex(null);
        setLightboxAssembled(null);
      }
      return;
    }
    if (filtered.length === 0) setLightboxIndex(null);
  }, [lightboxIndex, filtered.length, lightboxAssembled]);

  const handleExtract = async () => {
    if (!gameId) return;
    setBusy(true);
    setError(null);
    try {
      const imgs = await safeInvoke<GalleryImage[]>('extract_game_art', { gameId });
      const list = (imgs || []).map(normalizeImage);
      dHashAttemptedRef.current.clear();
      setDHashes(new Map());
      setCopies(new Map());
      setIndexedGame({ id: gameId });
      setExpandedStacks(new Set());
      setImages(list);
      if (game && !game.auto_extract_art) {
        try {
          await updateGame({ id: gameId, auto_extract_art: true });
        } catch {
          /* optional */
        }
      }
      showToast(
        list.length ? `Found ${plural(list.length, 'image')}` : 'No images found in this game’s files',
        list.length ? 'success' : 'info'
      );
      setNav({ kind: 'category', id: 'all' });
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showArt ? msg : 'Could not extract artwork.', 'error');
    } finally {
      setBusy(false);
    }
  };

  const openImage = (img: GalleryImage, stack?: ArtStack) => {
    if (stack && stack.items.length > 1) {
      const idx = stack.items.findIndex((x) => x.path === img.path);
      setLightboxAssembled(stack.items);
      setLightboxIndex(idx >= 0 ? idx : 0);
      return;
    }
    setLightboxAssembled(null);
    const idx = filtered.findIndex((x) => x.path === img.path);
    setLightboxIndex(idx >= 0 ? idx : 0);
  };

  const openAssembled = (scene: AssembledScene) => {
    const imgs = filteredAssembled.map(assembledAsGalleryImage);
    const idx = imgs.findIndex((x) => x.id === scene.id);
    setLightboxAssembled(imgs);
    setLightboxIndex(idx >= 0 ? idx : 0);
  };

  const openAssembledLook = (look: AssembledLook) => {
    if (!selectedCharObj) return;
    const imgs = assembledLooks
      .map((item) => lookAsGalleryImage(item, selectedCharObj));
    const idx = imgs.findIndex((x) => x.id === look.id);
    setLightboxAssembled(imgs);
    setLightboxIndex(idx >= 0 ? idx : 0);
  };

  const isAssembledSpoiler = useCallback(
    (scene: AssembledScene) => {
      const asImg = assembledAsGalleryImage(scene);
      if (revealed.has(asImg.path)) return false;
      if (isSpoiler(asImg)) return true;
      // Composite paths aren't in cast.hiddenPaths — check linked cast / layer paths.
      if (scene.character_id && cast.concealed.some((c) => c.id === scene.character_id)) return true;
      if (scene.layers.some(isSpoiler)) return true;
      return false;
    },
    [isSpoiler, cast, revealed]
  );

  const selectCharacter = (nameOrId: string) => {
    const match = characters.find((c) => c.name === nameOrId || c.id === nameOrId);
    setSelectedCharacter(match?.id || nameOrId);
    if (nav.kind === 'category' && nav.id !== 'all' && nav.id !== 'favorites') {
      setNav({ kind: 'category', id: 'all' });
    }
  };

  const clearFilters = () => {
    setQuery('');
    setSelectedCharacter('all');
    setNav({ kind: 'category', id: 'all' });
    setBrowseFocus('gallery');
  };

  const title = characterView
    ? characterView.char.name
    : nav.kind === 'category'
      ? CATEGORIES.find((c) => c.id === nav.id)?.label || 'All art'
      : isFolderHidden(nav.path)
        ? 'Hidden folder'
        : folderLabel(nav.path);

  const renderArtCard = (img: GalleryImage, stack?: DisplayStack) => {
    const stackCount = stack && stack.items.length > 1 ? stack.items.length : 0;
    const historyCount = stackCount && seenTokens.size && stack?.items.every(isStoryBeatArt)
      ? stack.items.filter((item) => hayMatchesTokens(`${item.folder} ${item.name}`, seenTokens)).length
      : null;
    const parentStackId = stack?.parentStackId;
    const spoiler = isSpoiler(img);
    const fromReading = !spoiler && isFromReading(img);
    const softLocked = spoiler && !isSoftUnlocked(img) && !cast.hiddenPaths.has(img.path);
    const who =
      !spoiler && !characterView && img.character_name ? img.character_name : null;
    const spriteKind =
      (img.category || '').toLowerCase() === 'sprite' ? classifySpriteKind(img) : null;
    const thumb = thumbPresentation(img, spriteKind);
    return (
      <li
        key={img.path}
        className={`arts-card ${spoiler ? 'is-spoiler' : ''} ${fromReading ? 'is-from-reading' : ''} ${stackCount > 1 ? 'is-stack' : ''} ${thumb.frame}`}
        onClick={(e) => {
          if ((e.target as HTMLElement).closest('button')) return;
          openImage(img, stack);
        }}
      >
        <div className={`arts-thumb-container fit-${thumb.fit} pos-${thumb.pos}`}>
          {!spoiler && (
            <img
              src={toAssetUrl(img.path) || undefined}
              alt=""
              loading="lazy"
              decoding="async"
              className="arts-img"
            />
          )}
          <button
            type="button"
            className="arts-open-btn"
            aria-label={
              spoiler
                ? 'Open hidden image'
                : stackCount > 1
                  ? `Open ${img.name} (${stackCount} versions)`
                  : `Open ${img.name}`
            }
            onClick={() => openImage(img, stack)}
          />

          <button
            type="button"
            className={`btn-card-fav ${img.is_favorite ? 'is-favorited' : ''}`}
            aria-pressed={Boolean(img.is_favorite)}
            aria-label={spoiler ? 'Favorite this hidden image' : `Favorite ${img.name}`}
            title={img.is_favorite ? 'Remove from favorites' : 'Add to favorites'}
            onClick={() => void handleToggleFavorite(img)}
          >
            <IconStar size={14} filled={Boolean(img.is_favorite)} />
          </button>

          {stackCount > 1 && stack && (
            <button
              type="button"
              className="arts-stack-badge"
              title={`Show all ${stackCount} versions`}
              aria-label={`Show all ${stackCount} versions`}
              onClick={() => toggleStackExpand(stack.id)}
            >
              {stackCount}×{historyCount !== null && !spoiler && ` · ${historyCount} of ${stackCount} reached`}
            </button>
          )}
          {parentStackId && (
            <button
              type="button"
              className="arts-stack-badge is-expanded"
              title="Show as one picture again"
              aria-label="Collapse stack"
              onClick={() => toggleStackExpand(parentStackId)}
            >
              Fold
            </button>
          )}

          {fromReading && !spoiler && (
            <span className="arts-seen-badge" title="From a route or character you’ve started">
              In your playthrough
            </span>
          )}

          {spoiler && (
            <div className="arts-spoiler-curtain">
              <span className="arts-spoiler-tag">
                <IconAlertTriangle size={12} /> {softLocked ? 'Locked' : 'Spoiler'}
              </span>
              <button
                type="button"
                className="btn-reveal-peek"
                onClick={() => reveal(img)}
                title={
                  softLocked
                    ? 'Look at this scene now. It stays unlocked once you play its route'
                    : 'Show this image without changing the spoiler setting'
                }
              >
                <IconEye size={12} /> Peek
              </button>
            </div>
          )}
        </div>

        <div className="arts-card-meta">
          <div className="arts-meta-line">
            <span className="arts-thumb-name" title={spoiler ? undefined : img.name}>
              {spoiler ? (softLocked ? 'Locked scene' : 'Hidden image') : img.name}
            </span>
            {characterView && spriteKind ? (
              <span className={`cat-pill cat-kind-${spriteKind}`}>
                {SPRITE_KIND_META[spriteKind].pill}
              </span>
            ) : (
              img.category && (
                <span className={`cat-pill cat-${img.category}`}>
                  {CATEGORY_LABEL[img.category] ?? img.category}
                </span>
              )
            )}
          </div>
          {(who || (!spoiler && img.folder)) && (
            <div className="arts-meta-sub">
              {who && <span className="arts-char-pill">{who}</span>}
              {!spoiler && img.folder && (
                <span className="arts-thumb-folder" title={img.folder}>
                  {characterView ? sceneGroupLabel(img.folder) : img.folder}
                </span>
              )}
            </div>
          )}
        </div>
      </li>
    );
  };

  const renderAssembledCard = (scene: AssembledScene) => {
    const asImg = assembledAsGalleryImage(scene);
    const spoiler = isAssembledSpoiler(scene);
    const fromReading = hayMatchesTokens(`${scene.folder} ${scene.title}`, seenTokens);
    const softLocked = spoiler && !isSoftUnlocked(asImg) && !cast.hiddenPaths.has(asImg.path);
    const who =
      !spoiler && !characterView && scene.character_name ? scene.character_name : null;
    return (
      <li
        key={scene.id}
        className={`arts-card frame-wide ${spoiler ? 'is-spoiler' : ''} ${fromReading ? 'is-from-reading' : ''}`}
        onClick={(e) => {
          if ((e.target as HTMLElement).closest('button')) return;
          openAssembled(scene);
        }}
      >
        <div className="arts-thumb-container fit-cover pos-center">
          {!spoiler && (
            <AssembledSceneThumb
              layers={scene.layers.map((l) => l.path)}
              alt={scene.title}
              className="arts-assembled-thumb"
            />
          )}
          <button
            type="button"
            className="arts-open-btn"
            aria-label={spoiler ? 'Open hidden scene' : `Open assembled ${scene.title}`}
            onClick={() => openAssembled(scene)}
          />
          {fromReading && !spoiler && (
            <span className="arts-seen-badge" title="Matches a route you’ve started">
              In your playthrough
            </span>
          )}
          {spoiler && (
            <div className="arts-spoiler-curtain">
              <span className="arts-spoiler-tag">
                <IconAlertTriangle size={12} /> {softLocked ? 'Locked' : 'Spoiler'}
              </span>
              <button
                type="button"
                className="btn-reveal-peek"
                onClick={() => reveal(asImg)}
                title={
                  softLocked
                    ? 'Look at this scene now. It stays unlocked once you play its route'
                    : 'Show this scene without changing the spoiler setting'
                }
              >
                <IconEye size={12} /> Peek
              </button>
            </div>
          )}
        </div>
        <div className="arts-card-meta">
          <div className="arts-meta-line">
            <span className="arts-thumb-name" title={spoiler ? undefined : scene.title}>
              {spoiler ? (softLocked ? 'Locked scene' : 'Hidden scene') : scene.title}
            </span>
            <span className="cat-pill cat-assembled">Assembled</span>
            <span className={`cat-pill cat-${scene.category}`}>
              {CATEGORY_LABEL[scene.category] ?? scene.category}
            </span>
          </div>
          {(who || (!spoiler && scene.folder)) && (
            <div className="arts-meta-sub">
              {who && <span className="arts-char-pill">{who}</span>}
              {!spoiler && (
                <span className="arts-thumb-folder" title={scene.folder}>
                  {plural(scene.layers.length, 'layer')}
                </span>
              )}
            </div>
          )}
        </div>
      </li>
    );
  };

  const renderLookCard = (look: AssembledLook) => (
    <li
      key={look.id}
      className={`arts-look-card arts-look-${look.kind}`}
      onClick={(e) => {
        if ((e.target as HTMLElement).closest('button, label, select')) return;
        openAssembledLook(look);
      }}
    >
      <div className="arts-look-stage">
        <AssembledSceneThumb
          layout={look.layout}
          layers={look.layers.map((l) => l.path)}
          alt={look.title}
          className="arts-assembled-thumb"
          align={look.kind === 'full' ? 'bottom' : 'center'}
        />
        <button
          type="button"
          className="arts-open-btn"
          aria-label={`Open ${look.title}`}
          onClick={() => openAssembledLook(look)}
        />
      </div>
      <div className="arts-look-meta">
        <span className="arts-look-title">{look.title}</span>
        <span className="arts-look-sub">
          {look.kind === 'bust' ? 'Side portrait' : 'Full sprite'}
        </span>
      </div>
    </li>
  );

  const assembledLooksSection =
    characterView && assembledLooks.length > 0 ? (
      <section className="arts-looks-section" aria-label="Character looks">
        <div className="arts-char-section-head">
          <h3>Looks</h3>
          <span>{plural(assembledLooks.length, 'appearance')}</span>
        </div>
        {selectedCharObj && activePose && currentSlot && (
          <div className="arts-wardrobe">
            <div className="arts-look-stage">
              <AssembledSceneThumb layers={activePose.layers.map(l => l.path)} align="bottom"
                className="arts-assembled-thumb" alt={activePose.title} />
              <button type="button" className="arts-open-btn" aria-label={`Open ${activePose.title}`}
                onClick={() => openAssembledLook(activePose)} />
            </div>
            <div className="arts-wardrobe-panel">
              <div className="arts-wardrobe-row" role="group" aria-label="Pose">
                <strong>Pose</strong>
                {editableLooks.length === 1 ? <span>{activePose.title}</span> : editableLooks.map(look => (
                  <button key={look.id} type="button" className="btn-toolbar-chip"
                    aria-pressed={activePose.id === look.id}
                    onClick={() => setFocusedLook(look.id)}>{look.title}</button>
                ))}
                <button type="button" className="btn-toolbar-chip arts-wardrobe-reset"
                  disabled={!lookChoices[selectedCharObj.id]}
                  onClick={() => setLookChoices(prev => {
                    const next = { ...prev };
                    delete next[selectedCharObj.id];
                    return next;
                  })}>Reset looks</button>
              </div>
              <div className="arts-wardrobe-row" role="group" aria-label="Customize">
                {slots.map(({ slot }) => (
                  <button type="button" key={slot} className="arts-focus-chip"
                    aria-pressed={currentSlot.slot === slot}
                    onClick={() => setLookSlot(slot)}>{slot}</button>
                ))}
              </div>
              <div className="arts-wardrobe-grid" role="group" key={activePose.id + currentSlot.slot}
                aria-label={`${activePose.title} ${currentSlot.slot}`}>
                {[...(currentSlot.allowSeparates ? [{ path: '', name: 'Separate pieces' }] : []),
                  ...currentSlot.choices].map(({ path, name }) => {
                  const { slot, selected } = currentSlot;
                  const label = name.replace(/\.[^.]+$/, '').split(/[_-]+/)
                    .filter(word => ![activePose.pose, slot.toLowerCase(), 'head', 'face', 'base', 'r', 'l']
                      .includes(word.toLowerCase())).join(' ').replace(/([a-z])([A-Z])/g, '$1 $2').replace(/^./, c => c.toUpperCase()) || name;
                  const layers = activePose.previewLayers?.(slot, path) ?? activePose.layers;
                  return (
                    <button type="button" key={path} title={name} aria-pressed={selected === path}
                      onClick={() => setLookChoices(prev => ({ ...prev, [selectedCharObj.id]: {
                        ...prev[selectedCharObj.id], [`${activePose.pose}:${slot}`]: path,
                      } }))}>
                      <AssembledSceneThumb layers={layers.map(l => l.path)} align="bottom"
                        maxEdge={slot === 'Expression' ? 900 : 300} portrait={slot === 'Expression'}
                        focus={slot === 'Expression' ? path : undefined} className="arts-wardrobe-sample" />
                      <span>{label}</span>
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        )}
        {bustLooks.length > 0 && (
          <ul className="arts-looks-rail arts-looks-bust" aria-label="Side portraits">
            {bustLooks.map(renderLookCard)}
          </ul>
        )}
        {fullBodyLooks.length > editableLooks.length && (
          <ul className="arts-looks-rail arts-looks-full" aria-label="Full-body looks">
            {fullBodyLooks.filter(look => !look.options?.length).map(renderLookCard)}
          </ul>
        )}
      </section>
    ) : null;

  const shownAssembled = filteredAssembled.slice(0, assembledVisibleCount);
  const hasMoreAssembled = assembledVisibleCount < filteredAssembled.length;

  const assembledSection =
    filteredAssembled.length > 0 ? (
      <section className="arts-assembled-section arts-gallery-wall" aria-label="Assembled scenes">
        <div className="arts-char-section-head">
          <h3>{browseFocus === 'gallery' ? 'Scene gallery' : 'Assembled scenes'}</h3>
          <span>{plural(filteredAssembled.length, 'scene')}</span>
        </div>
        <p className="arts-assembled-blurb">
          Put together from the game’s separate layers. Scenes from routes you’ve started come first.
        </p>
        <ul className={`arts-grid size-${browseFocus === 'gallery' ? 'lg' : tileSize}`}>
          {shownAssembled.map((scene) => renderAssembledCard(scene))}
        </ul>
        {hasMoreAssembled && (
          <div className="arts-more">
            <button
              type="button"
              className="btn-outline"
              onClick={() =>
                setAssembledVisibleCount((n) => Math.min(n + SCENE_PAGE_SIZE, filteredAssembled.length))
              }
            >
              Show more scenes · {(filteredAssembled.length - assembledVisibleCount).toLocaleString()} left
            </button>
          </div>
        )}
      </section>
    ) : null;

  if (!gameId) {
    return (
      <div className="arts-page">
        <p className="arts-error">Missing game.</p>
      </div>
    );
  }

  const hasArt = allImages.length > 0;

  return (
    <div className="arts-page" ref={pageRef}>
      <header className="arts-head">
        <button type="button" className="btn-outline arts-back" onClick={backToGame}>
          <IconChevronLeft size={14} /> Back to game
        </button>
        <div className="arts-title-block">
          <p className="arts-kicker">Art Shelf</p>
          <h1>{game?.title || (loading ? 'Loading…' : 'Art')}</h1>
          <p className="arts-lede">
            {hasArt && !showArt
              ? 'Pictures, filenames and character lists are hidden.'
              : hasArt
              ? `${plural(allImages.length, 'image')} from this game’s files. Gallery shows finished pictures, and Layers shows the loose parts they’re made of.`
              : 'CGs, backgrounds and character sprites from this game, in one gallery.'}
          </p>
        </div>
        {hasArt && showArt && (
          <div className="arts-head-actions">
            {artToggle && <span className="arts-reveal">{artToggle}</span>}
            <div className="spoiler-toggle-group" role="group" aria-label="Spoiler protection level">
              <span className="spoiler-toggle-label">Spoilers:</span>
              {SPOILER_LEVELS.map(([level, label, Icon, hint]) => (
                <button
                  key={level}
                  type="button"
                  className={`btn-spoiler-level ${spoilerLevel === level ? 'is-active' : ''}`}
                  aria-pressed={spoilerLevel === level}
                  onClick={() => setSpoilerLevel(level)}
                  title={hint}
                >
                  <Icon size={13} /> {label}
                </button>
              ))}
            </div>

            <button
              type="button"
              className="btn-outline arts-reextract"
              disabled={busy}
              onClick={() => void handleExtract()}
              title="Read the game’s files again and pick up any new images"
            >
              <IconRefresh size={13} /> {busy ? 'Extracting…' : 'Re-extract'}
            </button>
          </div>
        )}
      </header>

      {error && (
        <div className="arts-alert" role="alert">
          <p>{showArt ? error : 'Could not load artwork. Reveal previews to see file details.'}</p>
        </div>
      )}

      {castProgress && showArt ? <ScanStatus progress={castProgress} /> : loading ? (
        <div className="arts-loading" role="status">
          Loading art shelf…
        </div>
      ) : !hasArt ? (
        <div className="arts-empty">
          <h2>No art here yet</h2>
          <p>
            VNCove can pull this game’s CGs, backgrounds and character sprites into a gallery you can browse,
            favorite and add notes to. Previews follow your spoiler preferences.
          </p>
          <button type="button" className="btn-primary" disabled={busy} onClick={() => void handleExtract()}>
            {busy ? 'Extracting…' : 'Extract art'}
          </button>
        </div>
      ) : !showArt ? (
        <div className="arts-empty">
          <h2>Artwork hidden</h2>
          <p>
            It may show scenes you haven’t read yet. Reveal it for this visit, or choose what every game shows in
            Settings.
          </p>
          <span className="arts-reveal">{artToggle}</span>
        </div>
      ) : (
        <>
        <div className="arts-focus-bar" role="tablist" aria-label="Browse focus">
          {BROWSE_FOCUS.map((f) => (
            <button
              key={f.id}
              type="button"
              role="tab"
              className={`arts-focus-chip ${browseFocus === f.id ? 'is-active' : ''}`}
              aria-selected={browseFocus === f.id}
              title={f.hint}
              onClick={() => setBrowseFocus(f.id)}
            >
              {f.label}
            </button>
          ))}
        </div>
        <div className="arts-layout">
          <nav className="arts-nav" aria-label="Browse art">
            <section>
              <h2>Category</h2>
              <ul>
                {CATEGORIES.map((c) => {
                  const count = categoryCounts[c.id] ?? 0;
                  if (!shownCategories.has(c.id)) return null;
                  const active = nav.kind === 'category' && nav.id === c.id;
                  return (
                    <li key={c.id}>
                      <button
                        type="button"
                        className={active ? 'is-active' : undefined}
                        aria-current={active ? 'true' : undefined}
                        onClick={() => {
                          setNav({ kind: 'category', id: c.id });
                          setSelectedCharacter('all');
                        }}
                      >
                        <span>{c.label}</span>
                        <span className="arts-count">{count}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>

            {(cast.open.length > 0 || cast.concealed.length > 0) && (() => {
              const isLead = (role: string) =>
                role === 'protagonist' || role === 'primary' || role === 'main';
              const leads = cast.open.filter(({ char }) => isLead(char.role));
              const supporting = cast.open.filter(({ char }) => !isLead(char.role));
              const foldSupporting = leads.length > 0 && supporting.length > 0 && cast.open.length > 8;
              const primaryList = foldSupporting ? leads : cast.open;
              const supportingActive = supporting.some(
                ({ char }) => selectedCharacter === char.name || selectedCharacter === char.id
              );
              const renderCastItem = ({ char, count }: { char: GameCharacter; count: number }) => {
                const active = selectedCharacter === char.name || selectedCharacter === char.id;
                return (
                  <li key={char.id}>
                    <button
                      type="button"
                      className={active ? 'is-active' : undefined}
                      aria-current={active ? 'true' : undefined}
                      title={`${char.name} · ${roleLabel(char.role)}`}
                      onClick={() => selectCharacter(char.id)}
                    >
                      <span className="arts-char-name">{char.name}</span>
                      <span className="arts-count">{count}</span>
                    </button>
                  </li>
                );
              };
              return (
                <section>
                  <h2>Cast</h2>
                  <ul className="arts-character-list">
                    {cast.open.length > 0 && (
                      <li>
                        <button
                          type="button"
                          className={selectedCharacter === 'all' ? 'is-active' : undefined}
                          aria-current={selectedCharacter === 'all' ? 'true' : undefined}
                          onClick={() => setSelectedCharacter('all')}
                        >
                          <span>Everyone</span>
                        </button>
                      </li>
                    )}
                    {primaryList.map(renderCastItem)}
                  </ul>
                  {foldSupporting && (
                    <details className="arts-folder-fold arts-cast-fold" open={supportingActive}>
                      <summary className="arts-folder-summary">
                        <span className="arts-subfold-label">Supporting cast</span>
                        <span className="arts-count">{supporting.length}</span>
                      </summary>
                      <ul className="arts-character-list">
                        {supporting.map(renderCastItem)}
                      </ul>
                    </details>
                  )}
                  {cast.concealed.length > 0 && (
                    <p className="arts-nav-note">
                      {plural(cast.concealed.length, 'character')} you haven’t met yet{' '}
                      {cast.concealed.length === 1 ? 'is' : 'are'} hidden, along with their art.
                    </p>
                  )}
                </section>
              );
            })()}

            {folders.length > 1 && (
              <section>
                {folders.length > 12 ? (
                  <details className="arts-folder-fold" open={nav.kind === 'folder'}>
                    <summary className="arts-folder-summary">
                      <h2>Folder</h2>
                      <span className="arts-count">{folders.length}</span>
                    </summary>
                    <ul className="arts-folder-list">
                      {folders.map((f) => {
                        const active = nav.kind === 'folder' && nav.path === f.path;
                        return (
                          <li key={f.path || '__root'}>
                            <button
                              type="button"
                              className={active ? 'is-active' : undefined}
                              aria-current={active ? 'true' : undefined}
                              title={isFolderHidden(f.path) ? undefined : folderLabel(f.path)}
                              onClick={() => setNav({ kind: 'folder', path: f.path })}
                            >
                              <span className="arts-folder-name">
                                {isFolderHidden(f.path) ? 'Hidden folder' : folderLabel(f.path)}
                              </span>
                              <span className="arts-count">{f.count}</span>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  </details>
                ) : (
                  <>
                    <h2>Folder</h2>
                    <ul className="arts-folder-list">
                      {folders.map((f) => {
                        const active = nav.kind === 'folder' && nav.path === f.path;
                        return (
                          <li key={f.path || '__root'}>
                            <button
                              type="button"
                              className={active ? 'is-active' : undefined}
                              aria-current={active ? 'true' : undefined}
                              title={isFolderHidden(f.path) ? undefined : folderLabel(f.path)}
                              onClick={() => setNav({ kind: 'folder', path: f.path })}
                            >
                              <span className="arts-folder-name">
                                {isFolderHidden(f.path) ? 'Hidden folder' : folderLabel(f.path)}
                              </span>
                              <span className="arts-count">{f.count}</span>
                            </button>
                          </li>
                        );
                      })}
                    </ul>
                  </>
                )}
              </section>
            )}
          </nav>

          <section className="arts-main" aria-label={title}>
            <div className="arts-toolbar">
              <div className="arts-toolbar-meta">
                <h2>{title}</h2>
                <p role="status">
                  {characterView
                    ? [
                        assembledLooks.length > 0 && plural(assembledLooks.length, 'assembled look'),
                        characterView.counts.portrait > 0 &&
                          plural(characterView.counts.portrait, 'portrait'),
                        characterView.counts.cg > 0 && plural(characterView.counts.cg, 'CG'),
                        characterView.counts.event > 0 && plural(characterView.counts.event, 'event'),
                        characterView.counts.sprite > 0 && plural(characterView.counts.sprite, 'sprite'),
                        copyCount > 0 && `${copyCount} exact ${copyCount === 1 ? 'copy' : 'copies'} hidden`,
                      ]
                        .filter(Boolean)
                        .join(' · ') || 'No cast art'
                    : [
                        filteredAssembled.length > 0 && plural(filteredAssembled.length, 'assembled scene'),
                        filtered.length > 0 && plural(filtered.length, 'image'),
                        copyCount > 0 && `${copyCount} exact ${copyCount === 1 ? 'copy' : 'copies'} hidden`,
                        storyUnlockSummary,
                      ]
                        .filter(Boolean)
                        .join(' · ') || 'Nothing here'}
                </p>
              </div>

              <div className="arts-toolbar-controls">
                <label className="arts-search">
                  <IconSearch size={14} className="search-icon" />
                  <input
                    type="search"
                    aria-label="Search art"
                    placeholder="Search art…"
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />
                </label>

                <div className="arts-toolbar-right">
                  <label className="arts-control-group">
                    <span className="control-label">Sort</span>
                    <select
                      className="filter-select arts-select"
                      value={sortOrder}
                      onChange={(e) => setSortOrder(e.target.value as SortOrder)}
                    >
                      <option value="gallery">Story scenes first</option>
                      <option value="smart">Type, then character</option>
                      <option value="favorites">Favorites first</option>
                      <option value="recent">Newest first</option>
                      <option value="name">Name (A–Z)</option>
                      <option value="size">Largest file first</option>
                      <option value="folder">Folder</option>
                    </select>
                  </label>

                  <button
                    type="button"
                    className={`btn-toolbar-chip arts-stack-toggle ${stackSimilar && browseFocus !== 'layers' ? 'is-active' : ''}`}
                    aria-pressed={stackSimilar && browseFocus !== 'layers'}
                    disabled={browseFocus === 'layers'}
                    title={
                      browseFocus === 'layers'
                        ? 'Layers always shows every file'
                        : 'Hides exact copies and groups similar pictures. Turn it off to see every file.'
                    }
                    onClick={() => setStackSimilar(!stackSimilar)}
                  >
                    Stack similar
                  </button>

                  <div className="arts-tile-size-group" role="group" aria-label="Tile size">
                    {TILE_SIZES.map(([size, letter, label]) => (
                      <button
                        key={size}
                        type="button"
                        className={`btn-tile-size ${tileSize === size ? 'is-active' : ''}`}
                        aria-pressed={tileSize === size}
                        aria-label={label}
                        title={label}
                        onClick={() => setTileSize(size)}
                      >
                        {letter}
                      </button>
                    ))}
                  </div>
                </div>
              </div>
            </div>

            {filtered.length === 0 && filteredAssembled.length === 0 ? (
              <div className="arts-none">
                <p>
                  {browseFocus === 'favorites' ||
                  (nav.kind === 'category' && nav.id === 'favorites' && !query.trim())
                    ? 'No favorites yet. Star an image to keep it here.'
                    : browseFocus === 'new'
                      ? lastVisitIso
                        ? 'Nothing new since your last visit. After the game updates, choose Re-extract to look for more.'
                        : 'Nothing new yet. Art added after this visit will show up here.'
                      : browseFocus === 'gallery'
                        ? 'No finished pictures here. Try Everything or Layers, or pick someone from the cast.'
                        : browseFocus === 'layers'
                          ? 'No layers match this filter.'
                          : 'No images match this search and filter.'}
                </p>
                <div className="arts-none-actions">
                  {browseFocus !== 'gallery' && (
                    <button type="button" className="btn-outline" onClick={() => setBrowseFocus('gallery')}>
                      Open Gallery
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn-outline"
                    onClick={() => {
                      clearFilters();
                      setBrowseFocus('explore');
                    }}
                  >
                    Show everything
                  </button>
                </div>
              </div>
            ) : characterView ? (
              <div className="arts-character-view">
                <header className="arts-char-hero">
                  {(() => {
                    // Prefer finished busts; full-body stacks are OK when faced. Never show headless dossier thumbs.
                    const lookHero = activePose || fullBodyLooks.find((look) => look.pose === 'composite')
                      || bustLooks[0] || fullBodyLooks[0];
                    if (lookHero && lookHero.layers.length > 0) {
                      return (
                        <AssembledSceneThumb
                          layout={lookHero.layout}
                          layers={lookHero.layers.map((l) => l.path)}
                          className={`arts-char-portrait arts-char-portrait-baked ${lookHero.kind === 'full' ? 'is-full' : 'is-bust'}`}
                          align={lookHero.kind === 'full' ? 'top' : 'center'}
                          alt=""
                        />
                      );
                    }
                    // Never bypass gallery visibility by loading an unresolved native portrait.
                    const heroSrc = appearanceSource(characterView.char.notes) ? null : characterView.char.image_url;
                    if (heroSrc?.startsWith('composite:')) {
                      return <AssembledSceneThumb key={heroSrc} layers={heroSrc.slice(10).split('|')}
                        className="arts-char-portrait arts-char-portrait-baked" portrait />;
                    }
                    if (!heroSrc || isLikelyHeadlessPortrait(heroSrc)) {
                      return <div className="arts-char-portrait is-empty" aria-hidden />;
                    }
                    return (
                      <img
                        className="arts-char-portrait"
                        src={toAssetUrl(heroSrc) || undefined}
                        alt=""
                      />
                    );
                  })()}
                  <div className="arts-char-hero-copy">
                    <p className="arts-char-role">{roleLabel(characterView.char.role)}</p>
                    <h3>{characterView.char.name}</h3>
                    {characterView.char.aliases && (
                      <p className="arts-char-aliases">{characterView.char.aliases}</p>
                    )}
                    <p className="arts-char-breakdown">
                      {[
                        fullBodyLooks.length > 0 && plural(fullBodyLooks.length, 'look'),
                        filteredAssembled.length > 0 &&
                          plural(filteredAssembled.length, 'assembled scene'),
                        characterView.counts.cg > 0 && plural(characterView.counts.cg, 'CG'),
                        characterView.counts.event > 0 && plural(characterView.counts.event, 'event'),
                      ]
                        .filter(Boolean)
                        .join(' · ') || 'Cast art'}
                    </p>
                  </div>
                </header>

                {assembledLooksSection}
                {assembledSection}

                {(() => {
                  let remaining = visibleCount;
                  const featureIds = new Set(['cg', 'event', 'portrait', 'sprite']);
                  const renderSection = (
                    section: (typeof characterView.sections)[number]
                  ) => {
                    if (remaining <= 0) return null;
                    const visibleGroups: Array<{ label: string; images: GalleryImage[] }> = [];
                    for (const group of section.grouped) {
                      if (remaining <= 0) break;
                      const slice = group.images.slice(0, remaining);
                      remaining -= slice.length;
                      if (slice.length) visibleGroups.push({ label: group.label, images: slice });
                    }
                    if (visibleGroups.length === 0) return null;
                    return (
                      <section key={section.id} className="arts-char-section" aria-label={section.label}>
                        <div className="arts-char-section-head">
                          <h3>{section.label}</h3>
                          <span>{plural(section.items.length, 'image')}</span>
                        </div>
                        {visibleGroups.map((group) => {
                          const groupStacks = stackSimilar && browseFocus !== 'layers'
                            ? expandSelectedStacks(stackArtImages(group.images, dHashes, isSpoiler))
                            : group.images.map((img) => ({
                                id: img.path,
                                cover: img,
                                items: [img],
                                label: img.name,
                              }));
                          return (
                            <div key={`${section.id}-${group.label}`} className="arts-char-group">
                              {section.grouped.length > 1 && (
                                <h4 className="arts-char-group-label">{group.label}</h4>
                              )}
                              <ul className={`arts-grid size-${tileSize}`}>
                                {groupStacks.map((st) => renderArtCard(st.cover, st))}
                              </ul>
                            </div>
                          );
                        })}
                      </section>
                    );
                  };

                  // Finished story art first, then stills — never bury CGs under wardrobe labels.
                  const featureOrder = ['cg', 'event', 'portrait', 'sprite'] as const;
                  const featured = featureOrder
                    .map((id) => characterView.sections.find((s) => s.id === id))
                    .filter((s): s is (typeof characterView.sections)[number] => !!s);
                  const pieces = characterView.sections.filter((s) => !featureIds.has(s.id));
                  const foldPieces = assembledLooks.length > 0 && pieces.length > 0;

                  return (
                    <>
                      {featured.map(renderSection)}
                      {foldPieces ? (
                        <details className="arts-pieces-fold">
                          <summary>
                            Clothes and other parts
                            <span>
                              {plural(
                                pieces.reduce((n, s) => n + s.items.length, 0),
                                'file'
                              )}
                            </span>
                          </summary>
                          {pieces.map(renderSection)}
                        </details>
                      ) : (
                        pieces.map(renderSection)
                      )}
                      {hasMore && (
                        <div className="arts-more" ref={sentinelRef}>
                          <button
                            type="button"
                            className="btn-outline"
                            onClick={() =>
                              setVisibleCount((n) => Math.min(n + PAGE_SIZE, filtered.length))
                            }
                          >
                            Show more · {(filtered.length - visibleCount).toLocaleString()} left
                          </button>
                        </div>
                      )}
                    </>
                  );
                })()}
              </div>
            ) : (
              <>
                {assembledSection}

                {stackedFiltered.length > 0 && (() => {
                  const splitBySection =
                    browseFocus === 'gallery' &&
                    nav.kind === 'category' &&
                    nav.id === 'all' &&
                    !query.trim();
                  if (splitBySection) {
                    const wallSections = [
                      {
                        id: 'story',
                        label: 'CGs and events',
                        items: shownStacks.filter(
                          (s) => s.cover.category === 'cg' || s.cover.category === 'event'
                        ),
                      },
                      {
                        id: 'cast',
                        label: 'Portraits and sprites',
                        items: shownStacks.filter((s) => s.cover.category === 'sprite'),
                      },
                      {
                        id: 'bg',
                        label: 'Backgrounds',
                        items: shownStacks.filter((s) => s.cover.category === 'bg'),
                      },
                    ].filter((sec) => sec.items.length > 0);

                    return (
                      <>
                        {wallSections.map((sec) => (
                          <section
                            key={sec.id}
                            className="arts-library-section"
                            aria-label={sec.label}
                          >
                            <div className="arts-char-section-head">
                              <h3>{sec.label}</h3>
                              <span>{plural(sec.items.length, stackSimilar ? 'picture' : 'image')}</span>
                            </div>
                            <ul className={`arts-grid size-${tileSize}`}>
                              {sec.items.map((stack) => renderArtCard(stack.cover, stack))}
                            </ul>
                          </section>
                        ))}
                        {hasMore && (
                          <div className="arts-more" ref={sentinelRef}>
                            <button
                              type="button"
                              className="btn-outline"
                              onClick={() =>
                                setVisibleCount((n) => Math.min(n + PAGE_SIZE, stackedFiltered.length))
                              }
                            >
                              Show more · {(stackedFiltered.length - visibleCount).toLocaleString()} left
                            </button>
                          </div>
                        )}
                      </>
                    );
                  }

                  return (
                    <section className="arts-library-section" aria-label="Library">
                      <ul className={`arts-grid size-${tileSize}`}>
                        {shownStacks.map((stack) => renderArtCard(stack.cover, stack))}
                      </ul>

                      {hasMore && (
                        <div className="arts-more" ref={sentinelRef}>
                          <button
                            type="button"
                            className="btn-outline"
                            onClick={() =>
                              setVisibleCount((n) => Math.min(n + PAGE_SIZE, stackedFiltered.length))
                            }
                          >
                            Show more · {(stackedFiltered.length - visibleCount).toLocaleString()} left
                          </button>
                        </div>
                      )}
                    </section>
                  );
                })()}

                {browseFocus === 'gallery' && sourceDumpCount > 0 && (
                  <div className="arts-source-fold">
                    <p>
                      {plural(sourceDumpCount, 'source file')} not shown here. Source files are the loose parts a
                      game puts together into full pictures.
                    </p>
                    <button type="button" className="btn-outline" onClick={() => setBrowseFocus('layers')}>
                      Show layers
                    </button>
                  </div>
                )}
              </>
            )}
          </section>
        </div>
        </>
      )}

      {showArt && lightboxIndex !== null &&
        (lightboxAssembled
          ? lightboxAssembled.length > 0
          : filtered.length > 0) && (
        <Lightbox
          images={lightboxAssembled ?? filtered}
          initialIndex={lightboxIndex}
          gameId={gameId}
          onClose={() => {
            setLightboxIndex(null);
            setLightboxAssembled(null);
          }}
          isConcealed={(img) => {
            const scene = assembledScenes.find((item) => item.id === img.id);
            return scene ? isAssembledSpoiler(scene) : isSpoiler(img);
          }}
          onReveal={reveal}
          hideCharacter={isCharacterHidden}
          onImageUpdated={(updated) => {
            if (updated.path.startsWith('composite:')) return;
            setImages((prev) =>
              prev.map((img) => (img.path === updated.path ? { ...img, ...updated } : img))
            );
          }}
          onSelectCharacterFilter={selectCharacter}
        />
      )}
    </div>
  );
}

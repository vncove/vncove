import { SpoilerSection, useVisitReveal } from '../components/Spoilers';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { loadCast, type ScanProgress } from '../components/CastScanStatus';
import { PrivateCopyPanel } from '../components/PrivateCopyPanel';
import { ProtectionChip, ProtectionPanel, useProtection } from '../components/ProtectionPanel';
import { latestPlayableSlot, sandboxSaveCopy } from '../utils/saveSlots';
import { useEffect, useState, useRef, useMemo, useCallback } from 'react';
import { useParams, useNavigate, useLocation } from 'react-router-dom';
import { safeInvoke, isTauri } from '../hooks/useTauri';
import {
  CoreCapabilities,
  DetectedUpdate,
  Game,
  GameCharacter,
  GameLink,
  GameRoute,
  GameRouteChoice,
  GalleryImage,
  ICloudDownloadProgress,
  ReadingSession,
  ReadingToolsStatus,
  RenpySdk,
  SandboxInfo,
  SecurityReport,
  SaveMigrationSummary,
  SaveSlot,
  SavesListing,
  SaveLocation,
  TrackItem,
  UpdateCheckResult,
  UpdateGame,
  VndbResult,
  type RenpyTweaks,
  type ScriptLengthEstimate,
  DEFAULT_RENPY_TWEAKS,
  RECOMMENDED_RENPY_TWEAKS,
  SPEEDRUN_RENPY_TWEAKS,
  parseRenpyTweaks,
  countActiveRenpyTweaks,
  routeSpoilerPolicy,
  type RouteMap,
  type RouteSnapshot,
  type RouteSpoilerPolicy,
} from '../types';
import { StatusBadge } from '../components/StatusBadge';
import { DevStatusChip } from '../components/DevStatusChip';
import { VndbMatchModal } from '../components/VndbMatchModal';
import { normalizeGame, useLibraryStore } from '../stores/libraryStore';
import { UpdateWizard } from '../components/UpdateWizard';
import { ModalDialog } from '../components/ModalDialog';
import { isSaveScreenshot } from '../utils/cover';
import { toAssetUrl, formatError, openInFileManager, showInFileManager } from '../utils/paths';
import { safeExternalUrl } from '../utils/externalUrl';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import { useLaunchStore } from '../stores/launchStore';
import { useShelvesStore } from '../stores/shelvesStore';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { capsForEngine, engineLabel } from '../utils/engine';
import {
  READING_OPTIONS,
  WORK_OPTIONS,
  normalizeWorkDisplayLabel,
} from '../utils/statusCopy';
import {
  IconChevronLeft,
  IconChevronRight,
  IconSparkles,
  IconZap,
  IconTerminal,
  IconDesktop,
  IconGamepad,
  IconSave,
  IconStar,
  IconClock,
  IconBuilding,
  IconGlobe,
  IconGitBranch,
  IconCheck,
  IconBook,
  IconExternalLink,
  IconChevronDown,
  IconChevronUp,
  IconX,
  IconPlay,
  IconTrash,
} from '../components/Icons';
import { CharactersPanel } from '../components/CharactersPanel';
import { RoutesPanel } from '../components/RoutesPanel';
import { formatCheckTime, formatPlayTime } from '../utils/libraryFilter';
import { isPlausibleRemoteVersion } from '../utils/version';
import { CoverImage } from '../components/CoverImage';
import { extractCoverPalette, type CoverPalette } from '../utils/palette';
import {
  calculateReadingVelocity,
  formatDurationHours,
  offsetMinutesForPercent,
  resolveStoryLength,
  SCRIPT_READING_WPM,
} from '../utils/readingVelocity';
import './GameDetail.css';

const RATING_LABELS: Record<number, string> = {
  1: '1 star · Disappointing',
  2: '2 stars · Mediocre',
  3: '3 stars · Good',
  4: '4 stars · Great',
  5: '5 stars · Masterpiece',
};

function providerLabel(p: string): string {
  switch (p) {
    case 'itch':
      return 'itch.io';
    case 'patreon':
      return 'Patreon';
    case 'github':
      return 'GitHub';
    default:
      return p || 'Custom';
  }
}

function resolveReleaseUrl(
  pendingUrl: string | null | undefined,
  links: GameLink[],
  game: Game | null
): string | null {
  if (pendingUrl?.trim()) return pendingUrl.trim();
  const primary = links.find((l) => l.is_primary_update && l.url.trim());
  if (primary) return primary.url.trim();
  const release = links.find((l) => l.role === 'release' && l.url.trim());
  if (release) return release.url.trim();
  if (links[0]?.url?.trim()) return links[0].url.trim();
  if (game?.itch_url?.trim()) return game.itch_url.trim();
  if (game?.patreon_url?.trim()) return game.patreon_url.trim();
  return null;
}

// Whole words only, so titles like "Demon Lord" or "Samples of Spring" are not treated as demos.
const DEMO_WORDS = /\b(?:demo|trial|prologue|sample)\b|体験版|先行版/gi;
const DEMO_TITLE = /\b(?:demo|trial|prologue|sample)\b|体験版|先行版/i;
const countLabel = (n: number, noun: string) => `${n} ${noun}${n === 1 ? '' : 's'}`;

export function GameDetail() {
  const showStory = useUiPrefsStore(s => s.spoilerAccess.story === true);
  const showCast = useUiPrefsStore(s => s.spoilerAccess.cast === true);
  const showRoutes = useUiPrefsStore(s => s.spoilerAccess.routes === true);
  const showSaves = useUiPrefsStore(s => s.spoilerAccess.saves === true);
  const { id } = useParams<{ id: string }>();
  const [showCovers, coverToggle] = useVisitReveal('covers', id);
  const navigate = useNavigate();
  const updateGame = useLibraryStore((s) => s.updateGame);
  const deleteGame = useLibraryStore((s) => s.deleteGame);
  const fetchPendingUpdates = useLibraryStore((s) => s.fetchPendingUpdates);
  const libraryGames = useLibraryStore((s) => s.games);
  const lists = useShelvesStore((s) => s.lists);
  const fetchLists = useShelvesStore((s) => s.fetchLists);
  const openAssign = useCollectionEditorStore((s) => s.openAssign);
  const [game, setGame] = useState<Game | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [notes, setNotes] = useState('');
  const [notesSaveState, setNotesSaveState] = useState<'idle' | 'saving' | 'saved' | 'error'>(
    'idle'
  );
  const [vndbOpen, setVndbOpen] = useState(false);
  const [vndbQuery, setVndbQuery] = useState('');
  const [vndbResults, setVndbResults] = useState<VndbResult[]>([]);
  const [vndbSearchedQuery, setVndbSearchedQuery] = useState<string | null>(null);
  const [vndbSearchError, setVndbSearchError] = useState<string | null>(null);
  const [vndbLoading, setVndbLoading] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [deleteMode, setDeleteMode] = useState<'game' | 'all'>('game');
  const notesTimer = useRef<ReturnType<typeof setTimeout> | null>(null);

  const [vndbMatchModalOpen, setVndbMatchModalOpen] = useState(false);
  const [protectedArchives, setProtectedArchives] = useState(false);
  const [protectedNoticeDismissed, setProtectedNoticeDismissed] = useState(false);

  const [editOpen, setEditOpen] = useState(false);
  const [editSaving, setEditSaving] = useState(false);
  const [updateOpen, setUpdateOpen] = useState(false);
  const [updateCheckMsg, setUpdateCheckMsg] = useState<string | null>(null);
  const [updateAvailable, setUpdateAvailable] = useState(false);
  const [pendingRemoteVersion, setPendingRemoteVersion] = useState<string | null>(null);
  const [pendingRemoteUrl, setPendingRemoteUrl] = useState<string | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [updateHistory, setUpdateHistory] = useState<DetectedUpdate[]>([]);
  const [sourceLinks, setSourceLinks] = useState<GameLink[]>([]);
  const [newLinkUrl, setNewLinkUrl] = useState('');
  const [linkBusy, setLinkBusy] = useState(false);
  const [artCount, setArtCount] = useState(0);
  const [musicCount, setMusicCount] = useState(0);
  const [transferringDemoSaves, setTransferringDemoSaves] = useState(false);

  // Detect related demo game on shelf (if current game is a full release)
  const relatedDemo = useMemo(() => {
    if (!game) return null;
    const isCurrentDemo = DEMO_TITLE.test(game.title);
    if (isCurrentDemo) return null;

    // Check explicit shelf link first
    const linkMatch = sourceLinks.find(
      (l) => l.provider === 'shelf' && l.url.startsWith('shelf://game/')
    );
    if (linkMatch) {
      const demoId = linkMatch.url.replace('shelf://game/', '');
      const found = libraryGames.find((g) => g.id === demoId);
      if (found) return found;
    }

    // Match by VNDB ID or stripped base title
    const cleanCurrent = game.title
      .toLowerCase()
      .replace(/[^a-z0-9]/g, '');
    return (
      libraryGames.find((g) => {
        if (g.id === game.id) return false;
        const isDemo = DEMO_TITLE.test(g.title);
        if (!isDemo) return false;
        if (game.vndb_id && g.vndb_id && game.vndb_id === g.vndb_id) return true;
        const cleanDemo = g.title
          .toLowerCase()
          .replace(DEMO_WORDS, '')
          .replace(/[^a-z0-9]/g, '');
        return Boolean(cleanCurrent && cleanDemo === cleanCurrent);
      }) ?? null
    );
  }, [game, sourceLinks, libraryGames]);

  const handleTransferDemoSaves = async () => {
    if (!game || !relatedDemo) return;
    if (!await confirmAction(
      `Copy saves and backups from “${relatedDemo.title}” to “${game.title}”? Files that already exist here are kept, and reading time stays unchanged.`,
      { title: 'Transfer demo saves', okLabel: 'Copy saves', cancelLabel: 'Cancel', kind: 'info' }
    )) return;
    setTransferringDemoSaves(true);
    try {
      const summary = await safeInvoke<SaveMigrationSummary>('transfer_game_saves', {
        sourceGameId: relatedDemo.id,
        targetGameId: game.id,
      });
      showToast(
        `Copied ${countLabel(summary?.saves_copied ?? 0, 'save')} and ${countLabel(summary?.backups_copied ?? 0, 'backup')} from “${relatedDemo.title}”.` +
          (summary?.conflicts_skipped ? ` Kept ${countLabel(summary.conflicts_skipped, 'existing file')}.` : ''),
        'success'
      );
      void safeInvoke<SavesListing>('get_saves', { gameId: game.id }).then((listing) => {
        if (listing?.capabilities) setCaps(listing.capabilities);
        setContinueSlot(latestPlayableSlot(listing));
      });
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setTransferringDemoSaves(false);
    }
  };
  const [sandboxInfo, setSandboxInfo] = useState<SandboxInfo | null>(null);
  const [saveLocation, setSaveLocation] = useState<SaveLocation | null>(null);
  const sandboxSaves = sandboxSaveCopy(saveLocation);
  const [securityReport, setSecurityReport] = useState<SecurityReport | null>(null);
  const anomalies = securityReport?.anomalies ?? [];
  const unusual = anomalies.find((anomaly) => anomaly.file_path);
  /** What the scan says about the whole game: that it couldn't check all of it. */
  const unchecked = anomalies.find((anomaly) => !anomaly.file_path);
  const [installs, setInstalls] = useState(0);
  // A title that opens may do so because the reader changed what stopped it.
  const isOpen = useLaunchStore((s) => Boolean(id && s.running[id]));
  const protection = useProtection(game, installs, isOpen);
  const auditFiles = (gameId: string) =>
    void safeInvoke<SecurityReport>('audit_game_security', { gameId })
      .then((rep) => setSecurityReport(rep))
      .catch(() => setSecurityReport(null));
  const [showSandboxConfirmModal, setShowSandboxConfirmModal] = useState(false);
  const [sdks, setSdks] = useState<RenpySdk[]>([]);
  const [optBusy, setOptBusy] = useState(false);
  const [fontBusy, setFontBusy] = useState(false);
  const [readingTools, setReadingTools] = useState<ReadingToolsStatus | null>(null);
  const [caps, setCaps] = useState<CoreCapabilities>(() => capsForEngine('other'));
  const [continueSlot, setContinueSlot] = useState<string | null>(null);
  const { hash, pathname, state: linkState, key: linkKey } = useLocation();
  // The launch screen sends the reader here when the title's folder is missing.
  useEffect(() => {
    if (!linkState?.replaceInstall || game?.id !== id) return;
    setUpdateOpen(true);
    navigate(pathname, { replace: true, state: null });
  }, [linkKey, game?.id]);
  const sourceInput = useRef<HTMLInputElement>(null);
  const [activeTab, setActiveTab] = useState<'overview' | 'characters' | 'routes' | 'journal' | 'tools' | 'builds'>(hash === '#sources' ? 'builds' : 'overview');
  useEffect(() => {
    if (hash === '#sources' && game?.id && activeTab === 'builds') {
      sourceInput.current?.focus();
      sourceInput.current?.scrollIntoView?.({ block: 'center' });
    }
  }, [hash, game?.id, activeTab]);
  const tabStripRef = useRef<HTMLDivElement>(null);
  const detailRootRef = useRef<HTMLDivElement>(null);

  // Mark the page as scrolling so hover effects don't flicker as cards pass
  // under a stationary pointer.
  useEffect(() => {
    const root = detailRootRef.current;
    if (!root) return;
    let timer: ReturnType<typeof setTimeout> | null = null;
    const onScroll = () => {
      root.classList.add('is-scrolling');
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => root.classList.remove('is-scrolling'), 120);
    };
    root.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      root.removeEventListener('scroll', onScroll);
      if (timer) clearTimeout(timer);
    };
  }, []);

  // Tab strip: flag which edges have more tabs scrolled out of sight so CSS can fade them.
  useEffect(() => {
    const strip = tabStripRef.current;
    if (!strip) return;
    const sync = () => {
      const max = strip.scrollWidth - strip.clientWidth;
      const fade = [
        strip.scrollLeft > 1 ? 'start' : '',
        strip.scrollLeft < max - 1 ? 'end' : '',
      ]
        .filter(Boolean)
        .join(' ');
      if (fade) strip.dataset.fade = fade;
      else delete strip.dataset.fade;
    };
    sync();
    strip.addEventListener('scroll', sync, { passive: true });
    const ro = typeof ResizeObserver !== 'undefined' ? new ResizeObserver(sync) : null;
    ro?.observe(strip);
    return () => {
      strip.removeEventListener('scroll', sync);
      ro?.disconnect();
    };
  }, []);

  // Keep the active tab visible without re-scrolling on every unrelated re-render.
  useEffect(() => {
    const strip = tabStripRef.current;
    if (!strip) return;
    strip
      .querySelector<HTMLElement>('[aria-selected="true"]')
      ?.scrollIntoView?.({ block: 'nearest', inline: 'nearest' });
  }, [activeTab]);

  const handleTabKeyDown = (e: React.KeyboardEvent<HTMLDivElement>) => {
    const keys = ['ArrowLeft', 'ArrowRight', 'Home', 'End'];
    if (!keys.includes(e.key)) return;
    const tabs = Array.from(
      e.currentTarget.querySelectorAll<HTMLButtonElement>('[role="tab"]')
    );
    const current = tabs.findIndex((t) => t === document.activeElement);
    if (current < 0) return;
    e.preventDefault();
    const next =
      e.key === 'Home'
        ? 0
        : e.key === 'End'
          ? tabs.length - 1
          : (current + (e.key === 'ArrowRight' ? 1 : -1) + tabs.length) % tabs.length;
    tabs[next].focus();
    tabs[next].click();
  };
  const [coverPalette, setCoverPalette] = useState<CoverPalette | null>(null);

  // Characters (X-Ray Lite)
  const [characters, setCharacters] = useState<GameCharacter[]>([]);
  const [castProgress, setCastProgress] = useState<ScanProgress | null>(null);
  const [charactersLoading, setCharactersLoading] = useState(false);

  // Reading Sessions Journal
  const [sessions, setSessions] = useState<ReadingSession[]>([]);
  const [sessionsLoading, setSessionsLoading] = useState(false);
  const [editingSessionId, setEditingSessionId] = useState<string | null>(null);
  const [editingSessionNotes, setEditingSessionNotes] = useState('');
  const [routes, setRoutes] = useState<GameRoute[]>([]);
  const [routesLoading, setRoutesLoading] = useState(false);
  const [hasLiveSaves, setHasLiveSaves] = useState<boolean | null>(null);
  const [availableSaves, setAvailableSaves] = useState<SaveSlot[]>([]);
  const [routeChoices, setRouteChoices] = useState<GameRouteChoice[]>([]);
  const [routeChoicesLoading, setRouteChoicesLoading] = useState(false);
  const [synopsisExpanded, setSynopsisExpanded] = useState(false);
  const [isAddingTag, setIsAddingTag] = useState(false);
  const [relationsExpanded, setRelationsExpanded] = useState(false);
  const [hoverRating, setHoverRating] = useState<number | null>(null);

  const velocity = useMemo(
    () => (game ? calculateReadingVelocity(game) : null),
    [
      game?.status,
      game?.play_time_secs,
      game?.vndb_length,
      game?.length_override_minutes,
      game?.script_length_minutes,
      game?.progress_offset_minutes,
    ]
  );

  // Length used for progress: manual override, then VNDB, then the script estimate.
  const storyLength = useMemo(
    () => (game ? resolveStoryLength(game) : null),
    [game?.vndb_length, game?.length_override_minutes, game?.script_length_minutes]
  );
  // Script estimates reuse the same script reader as the character scan.
  const canEstimateFromScript = caps.character_scan;
  const [lengthEditing, setLengthEditing] = useState(false);
  const [lengthDraft, setLengthDraft] = useState('');
  const [lengthBusy, setLengthBusy] = useState(false);

  const applyLengthFields = (patch: Partial<Game>) => {
    if (!game) return;
    const gid = game.id;
    setGame((prev) => (prev ? { ...prev, ...patch } : prev));
    useLibraryStore.setState((state) => ({
      games: state.games.map((x) => (x.id === gid ? { ...x, ...patch } : x)),
    }));
  };

  const saveLengthOverride = async (minutes: number | null) => {
    if (!game) return;
    setLengthBusy(true);
    try {
      await safeInvoke('set_game_length_override', { gameId: game.id, minutes });
      applyLengthFields({ length_override_minutes: minutes });
      setLengthEditing(false);
      showToast(minutes == null ? 'Your length was cleared' : 'Length saved', minutes == null ? 'info' : 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setLengthBusy(false);
    }
  };

  const submitLengthDraft = () => {
    const hours = parseFloat(lengthDraft);
    if (!Number.isFinite(hours) || hours <= 0 || hours > 1000) {
      showToast('Enter a length between 0.1 and 1000 hours', 'error');
      return;
    }
    void saveLengthOverride(Math.max(1, Math.round(hours * 60)));
  };

  const [progressEditing, setProgressEditing] = useState(false);
  const [progressDraft, setProgressDraft] = useState('');

  const saveProgressOffset = async (minutes: number | null) => {
    if (!game) return;
    setLengthBusy(true);
    try {
      await safeInvoke('set_game_progress_offset', { gameId: game.id, minutes });
      applyLengthFields({ progress_offset_minutes: minutes });
      setProgressEditing(false);
      showToast(minutes == null ? 'Progress now follows tracked time' : 'Progress updated', minutes == null ? 'info' : 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setLengthBusy(false);
    }
  };

  const submitProgressDraft = () => {
    if (!game || !storyLength) return;
    const pct = parseFloat(progressDraft);
    if (!Number.isFinite(pct) || pct < 0 || pct > 99) {
      showToast('Enter how far through you are, from 0 to 99 percent', 'error');
      return;
    }
    void saveProgressOffset(offsetMinutesForPercent(pct, storyLength.secs, game.play_time_secs));
  };

  const estimateLengthFromScript = async () => {
    if (!game) return;
    setLengthBusy(true);
    try {
      const est = await safeInvoke<ScriptLengthEstimate>('estimate_game_script_length', {
        gameId: game.id,
      });
      applyLengthFields({
        script_length_minutes: est.minutes,
        script_word_count: est.word_count,
      });
      showToast(
        `Script estimate: ~${formatDurationHours(est.minutes * 60)} (${est.word_count.toLocaleString()} words)`,
        'success'
      );
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setLengthBusy(false);
    }
  };

  const relations = useMemo(() => {
    return (game?.vndb_relations || '')
      .split('\n')
      .map((l) => l.trim())
      .filter(Boolean);
  }, [game?.vndb_relations]);

  const parsedRelations = useMemo(() => {
    return relations.map((line) => {
      const parts = line.split(' — ');
      if (parts.length >= 2) {
        return {
          type: parts[0].trim(),
          title: parts.slice(1).join(' — ').trim(),
          raw: line,
        };
      }
      const colonParts = line.split(': ');
      if (colonParts.length >= 2) {
        return {
          type: colonParts[0].trim(),
          title: colonParts.slice(1).join(': ').trim(),
          raw: line,
        };
      }
      return {
        type: 'Related',
        title: line,
        raw: line,
      };
    });
  }, [relations]);

  const findLibraryGameForRelation = useCallback(
    (relTitle: string) => {
      const norm = relTitle.toLowerCase().trim();
      return libraryGames.find(
        (g) => g.id !== game?.id && g.title.toLowerCase().trim() === norm
      );
    },
    [libraryGames, game?.id]
  );

  const coverAllowed = showSaves || !isSaveScreenshot(game?.cover_image);
  const coverUrl = showCovers && coverAllowed && toAssetUrl(game?.cover_image);

  useEffect(() => {
    if (coverUrl) {
      void extractCoverPalette(coverUrl).then(setCoverPalette);
    } else {
      setCoverPalette(null);
    }
  }, [coverUrl]);

  const fetchRoutes = useCallback(async () => {
    if (!id) return;
    setRoutesLoading(true);
    try {
      const list = await safeInvoke<GameRoute[]>('list_game_routes', { gameId: id });
      setRoutes(list || []);
    } catch (e) {
      console.error('Failed to fetch routes', e);
    } finally {
      setRoutesLoading(false);
    }
  }, [id]);

  const fetchRouteChoices = useCallback(async () => {
    if (!id) return;
    setRouteChoicesLoading(true);
    try {
      const list = await safeInvoke<GameRouteChoice[]>('list_game_route_choices', { gameId: id });
      setRouteChoices(list || []);
    } catch (e) {
      console.error('Failed to fetch route choices', e);
      setRouteChoices([]);
    } finally {
      setRouteChoicesLoading(false);
    }
  }, [id]);

  const portraitRevision = useLaunchStore((s) => id ? s.portraitRevision[id] : undefined);
  const vndbIdRef = useRef(game?.vndb_id);
  vndbIdRef.current = game?.vndb_id;
  const vndbFallbackRanRef = useRef<string | null>(null);

  useEffect(() => {
    if (!id) return;
    let cancelled = false;
    vndbFallbackRanRef.current = null;
    setCharactersLoading(true);
    setCastProgress(null);
    void (async () => {
      try {
        let list = await loadCast(id, progress => {
          if (!cancelled) setCastProgress(progress);
        });
        if (!cancelled && !list?.length && vndbIdRef.current) {
          vndbFallbackRanRef.current = vndbIdRef.current;
          list = await safeInvoke<GameCharacter[]>('refresh_game_characters', { gameId: id });
        }
        if (!cancelled) setCharacters(list || []);
      } catch (error) {
        if (!cancelled) {
          console.error('Failed to fetch characters', error);
          setCharacters([]);
        }
      } finally {
        if (!cancelled) { setCharactersLoading(false); setCastProgress(null); }
      }
    })();
    return () => { cancelled = true; };
  }, [id, portraitRevision]);

  useEffect(() => {
    const vndbId = game?.vndb_id;
    if (!id || !vndbId || charactersLoading || characters.length > 0 || vndbFallbackRanRef.current === vndbId) {
      return;
    }
    let cancelled = false;
    vndbFallbackRanRef.current = vndbId;
    setCharactersLoading(true);
    void (async () => {
      try {
        const list = await safeInvoke<GameCharacter[]>('refresh_game_characters', { gameId: id });
        if (!cancelled && list?.length) setCharacters(list);
      } catch (error) {
        if (!cancelled) console.error('Failed to fetch VNDB characters', error);
      } finally {
        if (!cancelled) setCharactersLoading(false);
      }
    })();
    return () => { cancelled = true; };
  }, [id, game?.vndb_id, charactersLoading, characters.length]);

  const fetchSessions = useCallback(async () => {
    if (!id) return;
    setSessionsLoading(true);
    try {
      const list = await safeInvoke<ReadingSession[]>('list_reading_sessions', { gameId: id, limit: 100 });
      setSessions(list || []);
    } catch (e) {
      console.error('Failed to fetch reading sessions', e);
      setSessions([]);
    } finally {
      setSessionsLoading(false);
    }
  }, [id]);

  const handleDeleteSession = async (sessionId: string) => {
    const ok = await confirmAction('Delete this reading session from history?', {
      title: 'Delete reading session',
      kind: 'warning',
      okLabel: 'Delete',
      cancelLabel: 'Cancel',
    });
    if (!ok) return;
    try {
      await safeInvoke('delete_reading_session', { id: sessionId });
      await fetchSessions();
      showToast('Reading session deleted', 'info');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleSaveSessionNotes = async (sessionId: string) => {
    try {
      await safeInvoke('update_reading_session_notes', { id: sessionId, notes: editingSessionNotes });
      setEditingSessionId(null);
      await fetchSessions();
      showToast('Session notes saved', 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  useEffect(() => {
    void fetchRoutes();
    void fetchRouteChoices();
    void fetchSessions();
  }, [fetchRoutes, fetchRouteChoices, fetchSessions]);

  useEffect(() => {
    if (activeTab !== 'routes' || !id) return;
    void safeInvoke<SavesListing>('get_saves', { gameId: id })
      .then((listing) => {
        const live = (listing?.slots ?? []).filter((s) => !s.is_backup);
        setAvailableSaves(live);
      })
      .catch(() => setAvailableSaves([]));
  }, [activeTab, id]);

  const saveRoute = async (route: GameRoute): Promise<boolean> => {
    const isNew = !routes.some((r) => r.id === route.id);
    try {
      await safeInvoke('upsert_game_route', { route });
      await fetchRoutes();
      if (isNew) showToast(`Added: ${route.route_name}`, 'success');
      return true;
    } catch (err) {
      showToast(formatError(err), 'error');
      return false;
    }
  };

  const spoilerPolicy = routeSpoilerPolicy(game?.route_spoiler_policy);
  const changeSpoilerPolicy = async (policy: RouteSpoilerPolicy) => {
    if (!id) return;
    const previous = game?.route_spoiler_policy ?? null;
    setGame((prev) => (prev ? { ...prev, route_spoiler_policy: policy } : prev));
    try {
      await safeInvoke('set_game_route_spoiler_policy', { gameId: id, policy });
    } catch (err) {
      setGame((prev) => (prev ? { ...prev, route_spoiler_policy: previous } : prev));
      showToast(formatError(err), 'error');
    }
  };

  // Routes and every choice from the game's scripts, with progress from its own files.
  const [routeGuide, setRouteGuide] = useState<RouteMap | null>(null);
  const fetchRouteGuide = useCallback(async () => {
    if (!id || game?.engine !== 'renpy') return;
    try {
      setRouteGuide((await safeInvoke<RouteMap | null>('get_route_guide', { gameId: id })) ?? null);
    } catch {
      // The guide is a bonus: without it, routes are tracked by hand as before.
      setRouteGuide(null);
    }
  }, [id, game?.engine]);

  // Read on entering the Routes tab, and again when the game starts or closes, for what was just played.
  const playing = useLaunchStore((s) => (id ? Boolean(s.running[id]) : false));
  useEffect(() => {
    if (activeTab === 'routes') void fetchRouteGuide();
  }, [activeTab, fetchRouteGuide, playing]);

  const scanRoutes = async (): Promise<RouteMap | null> => {
    if (!id) return null;
    try {
      return (await safeInvoke<RouteMap>('scan_game_routes', { gameId: id })) ?? null;
    } catch (err) {
      showToast(formatError(err), 'error');
      return null;
    }
  };

  const addRoutesAndChoices = async (newRoutes: GameRoute[], newChoices: GameRouteChoice[]): Promise<boolean> => {
    if (!id) return false;
    try {
      // All or nothing: a failure part-way never leaves half a scan behind.
      await safeInvoke('save_game_routes_batch', { gameId: id, routes: newRoutes, choices: newChoices });
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      void fetchRouteGuide();
      // Routes already on the list are only re-linked to the script, not added.
      const added = newRoutes.filter((r) => !routes.some((x) => x.id === r.id)).length;
      const parts = [
        added > 0 ? `${added} route${added === 1 ? '' : 's'}` : '',
        newChoices.length > 0 ? `${newChoices.length} decision${newChoices.length === 1 ? '' : 's'}` : '',
      ].filter(Boolean);
      showToast(parts.length > 0 ? `Added ${parts.join(' and ')}` : 'Routes linked to the game files', 'success');
      return true;
    } catch (err) {
      // Some may have been stored before the failure: show what is really there.
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      showToast(formatError(err), 'error');
      return false;
    }
  };

  // Clears only the reader's own route tracking; saves and game files are never touched.
  const clearAllRoutes = async (): Promise<RouteSnapshot | null> => {
    if (!id) return null;
    try {
      const removed = await safeInvoke<RouteSnapshot>('clear_game_routes', { gameId: id });
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      return removed ?? { routes: [], choices: [] };
    } catch (err) {
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      showToast(formatError(err), 'error');
      return null;
    }
  };

  const restoreRoutes = async (snapshot: RouteSnapshot): Promise<boolean> => {
    if (!id) return false;
    try {
      await safeInvoke('save_game_routes_batch', { gameId: id, routes: snapshot.routes, choices: snapshot.choices });
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      showToast('Routes restored', 'success');
      return true;
    } catch (err) {
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      showToast(formatError(err), 'error');
      return false;
    }
  };

  const handleToggleRouteStatus = (route: GameRoute) =>
    saveRoute({ ...route, status: route.status === 'completed' ? 'unlocked' : 'completed' });

  const deleteRoute = async (routeId: string): Promise<boolean> => {
    try {
      await safeInvoke('delete_game_route', { id: routeId });
      await Promise.all([fetchRoutes(), fetchRouteChoices()]);
      showToast('Route deleted', 'info');
      return true;
    } catch (err) {
      showToast(formatError(err), 'error');
      return false;
    }
  };

  const saveChoice = async (choice: GameRouteChoice): Promise<boolean> => {
    try {
      await safeInvoke('upsert_game_route_choice', { choice });
      await fetchRouteChoices();
      return true;
    } catch (err) {
      showToast(formatError(err), 'error');
      return false;
    }
  };

  const deleteChoice = async (choiceId: string): Promise<boolean> => {
    try {
      await safeInvoke('delete_game_route_choice', { id: choiceId });
      await fetchRouteChoices();
      showToast('Decision deleted', 'info');
      return true;
    } catch (err) {
      showToast(formatError(err), 'error');
      return false;
    }
  };

  const openTitle = useLaunchStore((s) => s.openTitle);
  const phase = useLaunchStore((s) => s.phase);
  const overlayGameId = useLaunchStore((s) => s.game?.id);
  const isRunning = useLaunchStore((s) => (id ? Boolean(s.running[id]?.ready) : false));
  const isLaunchingTracked = useLaunchStore((s) =>
    id ? Boolean(s.running[id] && !s.running[id]?.ready) : false
  );
  const launchingThis = phase !== 'idle' && overlayGameId === id;

  // Session finalization refreshes the library asynchronously after the
  // running flag clears. Keep the open page and its unsaved edits in place.
  useEffect(() => useLibraryStore.subscribe((state, previous) => {
    if (!id || state.games === previous.games) return;
    const updated = state.games.find(g => g.id === id);
    if (!updated) return;
    const { status, last_played, play_time_secs, pinned_runtime } = updated;
    setGame(current => {
      if (current?.id !== id || (current.status === status &&
          current.last_played === last_played && current.play_time_secs === play_time_secs &&
          current.pinned_runtime === pinned_runtime)) return current;
      return { ...current, status, last_played, play_time_secs, pinned_runtime };
    });
  }), [id]);

  const saveEngine = game?.id === id ? game?.engine : undefined;
  const saveSandboxed = game?.sandboxed;
  useEffect(() => {
    setContinueSlot(null);
    setHasLiveSaves(null);
    if (!id || !saveEngine) return;
    let cancelled = false;
    void safeInvoke<SavesListing>('get_saves', { gameId: id })
      .then((listing) => {
        if (cancelled) return;
        setCaps(listing?.capabilities ?? capsForEngine(saveEngine));
        setContinueSlot(latestPlayableSlot(listing));
        setHasLiveSaves(listing?.slots?.some(s => !s.is_backup && s.kind !== 'persistent') ?? null);
        setSaveLocation(listing?.save_location ?? null);
      })
      .catch(() => {
        if (!cancelled) setCaps(capsForEngine(saveEngine));
      });
    return () => { cancelled = true; };
  }, [id, saveEngine, saveSandboxed, isRunning]);

  const [downloadingBuild, setDownloadingBuild] = useState(false);
  const [buildDlProgress, setBuildDlProgress] = useState<ICloudDownloadProgress | null>(null);

  const isMissingBuild = game?.missing_build === true;
  // Without an address, Open says how to add the game’s files.
  const canDownload = isMissingBuild && Boolean(game?.itch_url);

  const openLabel = isRunning
    ? 'Running'
    : canDownload
      ? downloadingBuild
        ? 'Downloading…'
        : 'Download'
      : launchingThis || isLaunchingTracked
        ? 'Opening…'
        : 'Open';
  const [editForm, setEditForm] = useState({
    title: '',
    developer: '',
    version: '',
    engine: 'other' as Game['engine'],
    dev_status: 'unknown' as Game['dev_status'],
    itch_url: '',
    patreon_url: '',
  });

  const refreshReadingTools = async (gameId: string) => {
    try {
      const st = await safeInvoke<ReadingToolsStatus>('get_reading_tools_status', { gameId });
      setReadingTools(st || null);
    } catch {
      setReadingTools(null);
    }
  };

  useEffect(() => {
    void fetchLists();
  }, [fetchLists]);

  useEffect(() => {
    const fetchGame = async () => {
      if (!id) return;
      setLoading(true);
      setError(null);
      setVndbMatchModalOpen(false);
      setVndbOpen(false);
      setVndbResults([]);
      setVndbSearchedQuery(null);
      setVndbSearchError(null);
      setUpdateCheckMsg(null);
      setUpdateAvailable(false);
      setPendingRemoteVersion(null);
      setPendingRemoteUrl(null);
      setUpdateHistory([]);
      setSourceLinks([]);
      setNewLinkUrl('');
      setArtCount(0);
      setMusicCount(0);
      setSandboxInfo(null);
      setSaveLocation(null);
      try {
        const data = await safeInvoke<Game | null>('get_game', { id });
        if (!data) {
          setGame(null);
        } else {
          const g = normalizeGame(data);
          setGame(g);
          setNotes(g.notes || '');
          setNotesSaveState('idle');
          setVndbQuery(g.title || '');
          setCaps(capsForEngine(g.engine));
          setContinueSlot(null);
          setProtectedArchives(false);
          setProtectedNoticeDismissed(false);
          void safeInvoke<boolean>('game_has_protected_archives', { gameId: g.id })
            .then((flag) => setProtectedArchives(Boolean(flag)))
            .catch(() => setProtectedArchives(false));
          void safeInvoke<DetectedUpdate[]>('get_game_updates', { gameId: id })
            .then((list) => {
              const rows = list || [];
              setUpdateHistory(rows);
              const pending = rows.find((u) => u.status === 'pending');
              if (pending) {
                setUpdateAvailable(true);
                setPendingRemoteVersion(pending.version);
                setPendingRemoteUrl(pending.url);
                setUpdateCheckMsg(
                  pending.version
                    ? `Update available: ${pending.version}${g.version ? ` (you have ${g.version})` : ''}`
                    : 'Update available'
                );
              }
            })
            .catch(() => setUpdateHistory([]));
          void safeInvoke<GameLink[]>('list_game_links', { gameId: id })
            .then((links) => setSourceLinks(links || []))
            .catch(() => setSourceLinks([]));
          setEditForm({
            title: g.title || '',
            developer: g.developer || '',
            version: g.version || '',
            engine: g.engine,
            dev_status: g.dev_status ?? 'unknown',
            itch_url: g.itch_url || '',
            patreon_url: g.patreon_url || '',
          });
          void safeInvoke<GalleryImage[]>('list_game_art', { gameId: g.id })
            .then((imgs) => setArtCount((imgs || []).length))
            .catch(() => setArtCount(0));
          void safeInvoke<TrackItem[]>('list_game_music', { gameId: g.id })
            .then((tracks) => setMusicCount((tracks || []).length))
            .catch(() => setMusicCount(0));
          void refreshReadingTools(g.id);
          void safeInvoke<SandboxInfo>('get_sandbox_info', { gameId: g.id })
            .then((info) => setSandboxInfo(info))
            .catch(() => setSandboxInfo(null));
          auditFiles(g.id);
          void safeInvoke<RenpySdk[]>('list_renpy_sdks')
            .then((list) => setSdks(list || []))
            .catch(() => setSdks([]));
        }
      } catch (e) {
        setError(formatError(e));
        console.error(e);
      } finally {
        setLoading(false);
      }
    };
    fetchGame();
  }, [id]);

  // VNDB matching now runs inside VndbMatchModal when requested by the user.

  // A slow cover arrives after the title was linked.
  useEffect(
    () =>
      useLibraryStore.subscribe(({ games }, { games: before }) => {
        const cover = games.find((g) => g.id === id)?.cover_image;
        if (cover && cover !== before.find((g) => g.id === id)?.cover_image) {
          setGame((prev) => (prev && prev.id === id ? { ...prev, cover_image: cover } : prev));
        }
      }),
    [id]
  );

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    if (isTauri() && game?.id) {
      import('@tauri-apps/api/event').then(({ listen }) => {
        listen<ICloudDownloadProgress>('icloud-download-progress', (event) => {
          if (
            event.payload.folder_name === game.id ||
            event.payload.title.toLowerCase() === game.title.toLowerCase()
          ) {
            setBuildDlProgress(event.payload);
          }
        }).then((un) => {
          unlisten = un;
        });
      });
    }
    return () => {
      unlisten?.();
    };
  }, [game?.id, game?.title]);

  const handleDownloadBuild = async () => {
    if (!game || downloadingBuild) return;
    setDownloadingBuild(true);
    showToast(`Downloading build for ${game.title}…`, 'info');
    try {
      const updated = await safeInvoke<Game>('download_game_build', { gameId: game.id });
      if (updated) {
        setGame(normalizeGame(updated));
      }
      showToast(`Installed ${game.title}! Ready to play.`, 'success');
      void useLibraryStore.getState().fetchGames();
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setDownloadingBuild(false);
      setBuildDlProgress(null);
    }
  };

  // A click doesn't focus a button in WebKit. Focus it, so the launch screen can give focus back.
  const pressed = (action: () => void) => (e: React.MouseEvent<HTMLButtonElement>) => {
    e.currentTarget.focus();
    action();
  };

  const handleLaunch = () => {
    if (!game) return;
    if (canDownload) {
      void handleDownloadBuild();
      return;
    }
    if (launchingThis && !isRunning) return;
    void openTitle(game);
  };

  const handleContinue = () => {
    if (!game || !continueSlot) return;
    if (launchingThis && !isRunning) return;
    void openTitle(game, { slot: continueSlot });
  };

  const handleNotesChange = (value: string) => {
    setNotes(value);
    if (!game) return;
    if (notesTimer.current) clearTimeout(notesTimer.current);
    setNotesSaveState('saving');
    notesTimer.current = setTimeout(async () => {
      try {
        const updated = await updateGame({ id: game.id, notes: value });
        if (updated) {
          setGame(updated);
          setNotesSaveState('saved');
          window.setTimeout(() => {
            setNotesSaveState((s) => (s === 'saved' ? 'idle' : s));
          }, 1600);
        } else {
          setNotesSaveState('error');
          showToast("Couldn't save notes", 'error');
        }
      } catch (e) {
        setNotesSaveState('error');
        showToast(formatError(e), 'error');
      }
    }, 600);
  };

  const handleRating = async (star: number | null) => {
    if (!game) return;
    const next = star === null ? null : (game.rating === star ? null : star);
    const updated = await updateGame({ id: game.id, rating: next });
    if (updated) setGame(normalizeGame(updated));
  };

  const handleStatusChange = async (status: Game['status']) => {
    if (!game) return;
    const updated = await updateGame({ id: game.id, status });
    if (updated) setGame(updated);
  };

  const handleDelete = async () => {
    if (!game) return;
    setDeleting(true);
    setError(null);
    try {
      await deleteGame(game.id, deleteMode);
      navigate('/', { replace: true });
    } catch (e) {
      setError(formatError(e));
      setConfirmDelete(false);
    } finally {
      setDeleting(false);
    }
  };

  const refreshSandboxInfo = (gameId: string) => {
    void safeInvoke<SandboxInfo>('get_sandbox_info', { gameId })
      .then((info) => setSandboxInfo(info))
      .catch(() => setSandboxInfo(null));
  };

  const patchOptions = async (patch: Omit<UpdateGame, 'id'>) => {
    if (!game) return;
    setOptBusy(true);
    try {
      const updated = await updateGame({ id: game.id, ...patch });
      if (updated) {
        setGame(normalizeGame(updated));
        if ('sandboxed' in patch || 'block_network' in patch) {
          refreshSandboxInfo(game.id);
        }
      }
    } finally {
      setOptBusy(false);
    }
  };

  const handleSandboxToggle = async () => {
    if (!game) return;
    if (game.sandboxed) {
      setShowSandboxConfirmModal(true);
    } else {
      setOptBusy(true);
      try {
        const updated = await safeInvoke<Game>('toggle_game_sandbox', {
          gameId: game.id,
          enabled: true,
        });
        if (updated) {
          setGame(normalizeGame(updated));
          refreshSandboxInfo(game.id);
          showToast(
            game.engine === 'renpy'
              ? 'Sandbox turned on. Save slots copied, but gallery unlocks, endings and preferences stay outside it'
              : 'Sandbox turned on for this title',
            'info'
          );
        }
      } catch (e) {
        showToast(formatError(e), 'error');
      } finally {
        setOptBusy(false);
      }
    }
  };

  const confirmSwitchToSystemSaves = async () => {
    if (!game) return;
    setShowSandboxConfirmModal(false);
    setOptBusy(true);
    try {
      const updated = await safeInvoke<Game>('toggle_game_sandbox', {
        gameId: game.id,
        enabled: false,
      });
      if (updated) {
        setGame(normalizeGame(updated));
        refreshSandboxInfo(game.id);
        showToast(
          game.engine === 'renpy'
            ? 'Sandbox turned off. Save slots copied to your system folder, but gallery unlocks, endings and preferences stay in the sandbox'
            : 'Sandbox turned off. Saves copied to your system folder',
          'info'
        );
      }
    } catch (e) {
      showToast(formatError(e), 'error');
    } finally {
      setOptBusy(false);
    }
  };

  const handleRevealSandbox = async () => {
    if (!game) return;
    try {
      await safeInvoke('reveal_sandbox_folder', { gameId: game.id });
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const currentTweaks = useMemo(() => parseRenpyTweaks(game?.tweaks), [game?.tweaks]);

  const handleUpdateTweak = async (key: keyof RenpyTweaks, val: boolean) => {
    if (!game) return;
    const next = { ...currentTweaks, [key]: val };
    await patchOptions({ tweaks: JSON.stringify(next) });
  };

  const handleApplyPreset = async (preset: RenpyTweaks) => {
    if (!game) return;
    await patchOptions({ tweaks: JSON.stringify(preset) });
  };

  const refreshLinks = async (gameId: string) => {
    try {
      const links = await safeInvoke<GameLink[]>('list_game_links', { gameId });
      setSourceLinks(links || []);
    } catch {
      /* ignore */
    }
  };

  const refreshHistory = async (gameId: string) => {
    try {
      const rows = await safeInvoke<DetectedUpdate[]>('get_game_updates', { gameId });
      setUpdateHistory(rows || []);
      const pending = (rows || []).find((u) => {
        if (u.status !== 'pending') return false;
        // Hide noise labels until backend reconcile clears them
        if (u.source !== 'github' && u.version && !isPlausibleRemoteVersion(u.version, game?.version)) {
          return false;
        }
        return true;
      });
      setUpdateAvailable(Boolean(pending));
      setPendingRemoteVersion(pending?.version ?? null);
      setPendingRemoteUrl(pending?.url ?? null);
    } catch {
      /* ignore */
    }
  };

  const handleCheckUpdates = async () => {
    if (!game) return;
    setCheckingUpdate(true);
    setUpdateCheckMsg(null);
    try {
      const res = await safeInvoke<UpdateCheckResult>('check_game_updates', {
        gameId: game.id,
      });
      if (res.has_update && res.skipped) {
        // Like "Skip This Version" in other updaters: say so once, but don't bring the banner back.
        setUpdateAvailable(false);
        setUpdateCheckMsg(`Version ${res.remote_version} is available. You skipped it; use Install update… under Game settings to install it anyway.`);
        setGame((g) => (g ? { ...g, last_update_check_at: new Date().toISOString() } : g));
        return;
      }
      if (!res.has_update && (!res.remote_version || !res.current_version)) {
        setUpdateCheckMsg(res.message);
        if (updateAvailable) showToast(res.message, 'info');
        return;
      }
      setUpdateAvailable(Boolean(res.has_update));
      setPendingRemoteVersion(res.has_update ? res.remote_version : null);
      setPendingRemoteUrl(res.has_update ? res.remote_url : null);
      setUpdateCheckMsg(
        res.has_update
          ? `${res.message}${res.current_version || game.version ? ` · you have ${res.current_version || game.version}` : ''}`
          : res.message
      );
      setGame((g) =>
        g
          ? {
              ...g,
              last_update_check_at: new Date().toISOString(),
            }
          : g
      );
      await refreshHistory(game.id);
      void fetchPendingUpdates();
    } catch (e) {
      setUpdateCheckMsg(formatError(e));
      if (updateAvailable) showToast(formatError(e), 'error');
    } finally {
      setCheckingUpdate(false);
    }
  };

  const handleDismissUpdate = async () => {
    if (!game) return;
    try {
      await safeInvoke('dismiss_game_update', { gameId: game.id });
      setUpdateAvailable(false);
      setPendingRemoteVersion(null);
      setPendingRemoteUrl(null);
      setUpdateCheckMsg(pendingRemoteVersion
        ? `Skipped version ${pendingRemoteVersion}. You’ll see the next newer release.`
        : 'Update skipped. You’ll see the next newer release.');
      await refreshHistory(game.id);
      void fetchPendingUpdates();
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleAddLink = async () => {
    if (!game || !newLinkUrl.trim()) return;
    setLinkBusy(true);
    try {
      await safeInvoke<GameLink>('add_game_link', {
        request: {
          game_id: game.id,
          url: newLinkUrl.trim(),
        },
      });
      setNewLinkUrl('');
      await refreshLinks(game.id);
      const refreshed = await safeInvoke<Game | null>('get_game', { id: game.id });
      if (refreshed) setGame(normalizeGame(refreshed));
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLinkBusy(false);
    }
  };

  const handleDeleteLink = async (linkId: string) => {
    if (!game) return;
    setLinkBusy(true);
    try {
      await safeInvoke('delete_game_link', { linkId });
      await refreshLinks(game.id);
      const refreshed = await safeInvoke<Game | null>('get_game', { id: game.id });
      if (refreshed) setGame(normalizeGame(refreshed));
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLinkBusy(false);
    }
  };

  const handleSetPrimaryLink = async (link: GameLink) => {
    if (!game) return;
    setLinkBusy(true);
    try {
      await safeInvoke<GameLink>('update_game_link', {
        request: {
          id: link.id,
          game_id: game.id,
          url: link.url,
          label: link.label,
          role: link.role,
          check_mode: link.check_mode,
          provider: link.provider,
          extra_json: link.extra_json,
          is_primary_update: true,
        },
      });
      await refreshLinks(game.id);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLinkBusy(false);
    }
  };

  const handleToggleLinkCheck = async (link: GameLink) => {
    if (!game) return;
    const next =
      link.check_mode === 'none'
        ? link.provider === 'github'
          ? 'github_releases'
          : 'html_scrape'
        : 'none';
    setLinkBusy(true);
    try {
      await safeInvoke<GameLink>('update_game_link', {
        request: {
          id: link.id,
          game_id: game.id,
          url: link.url,
          label: link.label,
          role: link.role,
          check_mode: next,
          provider: link.provider,
          extra_json: link.extra_json,
          is_primary_update: next !== 'none' && !sourceLinks.some(
            other => other.id !== link.id && other.is_primary_update && other.check_mode !== 'none'
          ),
        },
      });
      await refreshLinks(game.id);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLinkBusy(false);
    }
  };

  const handleInjectFonts = async () => {
    if (!id) return;
    try {
      const selected = await safeInvoke<string | null>('pick_file', { wanted: 'font' });
      if (!selected) return;

      setFontBusy(true);
      await safeInvoke('apply_fonts', { gameId: id, fontPaths: [selected] });
      showToast('Readable font on for next launch', 'success');
      await refreshReadingTools(id);
    } catch (e) {
      showToast(`Couldn’t apply font: ${formatError(e)}`, 'error');
    } finally {
      setFontBusy(false);
    }
  };

  const handleDisableFonts = async () => {
    if (!id) return;
    try {
      setFontBusy(true);
      await safeInvoke('disable_fonts', { gameId: id });
      showToast('Custom font removed. The game’s fonts return on the next launch', 'success');
      await refreshReadingTools(id);
    } catch (e) {
      showToast(`Couldn’t remove font: ${formatError(e)}`, 'error');
    } finally {
      setFontBusy(false);
    }
  };

  const handleApplyFontPreset = async (preset: string) => {
    if (!id) return;
    try {
      setFontBusy(true);
      await safeInvoke('apply_font_preset', { gameId: id, preset });
      showToast('Readable font preset applied for next launch', 'success');
      await refreshReadingTools(id);
    } catch (e) {
      showToast(`Couldn’t apply font preset: ${formatError(e)}`, 'error');
    } finally {
      setFontBusy(false);
    }
  };

  const handleQuickTranslateToggle = async () => {
    if (!id || !readingTools) return;
    try {
      if (readingTools.translation_active) {
        await safeInvoke('disable_translation', { gameId: id });
        // Keep a11y_translate in sync with the disk state
        await updateGame({ id, a11y_translate: false });
        showToast('Translation off for next launch', 'success');
      } else if (readingTools.translation_has_pack) {
        await safeInvoke('re_enable_translation', {
          gameId: id,
          lang: readingTools.translation_lang,
        });
        await updateGame({ id, a11y_translate: true });
        showToast('Translation on for next launch', 'success');
      } else {
        navigate(`/game/${id}/translate`);
        return;
      }
      await refreshReadingTools(id);
    } catch (e) {
      showToast(formatError(e), 'error');
    }
  };

  const handleVndbSearch = async () => {
    const q = vndbQuery.trim();
    if (!q) return;
    setVndbLoading(true);
    setError(null);
    setVndbSearchError(null);
    try {
      const results = await safeInvoke<VndbResult[]>('search_vndb', { query: q });
      setVndbResults(results || []);
      setVndbSearchedQuery(q);
    } catch (e) {
      // Shown beside the search, which is far below the page banner.
      setVndbResults([]);
      setVndbSearchedQuery(null);
      setVndbSearchError(formatError(e));
    } finally {
      setVndbLoading(false);
    }
  };

  const handleVndbLink = async (vndbId: string) => {
    if (!game) return;
    setVndbLoading(true);
    setError(null);
    try {
      const updated = await safeInvoke<Game>('link_vndb', {
        gameId: game.id,
        vndbId,
      });
      if (updated) {
        const g = normalizeGame(updated);
        setGame(g);
        useLibraryStore.setState((state) => ({
          games: state.games.map((x) => (x.id === g.id ? g : x)),
        }));
      }
      setVndbOpen(false);
      setVndbSearchedQuery(null);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setVndbLoading(false);
    }
  };

  const handleEditSave = async () => {
    if (!game) return;
    setEditSaving(true);
    setError(null);
    try {
      const patch: UpdateGame = {
        id: game.id,
        title: editForm.title.trim() || game.title,
        developer: editForm.developer.trim() || null,
        version: editForm.version.trim() || null,
        engine: editForm.engine,
        dev_status: editForm.dev_status,
        itch_url: editForm.itch_url.trim() || null,
        patreon_url: editForm.patreon_url.trim() || null,
      };
      const updated = await updateGame(patch);
      if (updated) {
        const g = normalizeGame(updated);
        setGame(g);
        setCaps(capsForEngine(g.engine));
        setVndbQuery(g.title || '');
        setEditOpen(false);
        void safeInvoke<SavesListing>('get_saves', { gameId: g.id })
          .then((listing) => {
            if (listing?.capabilities) setCaps(listing.capabilities);
            setContinueSlot(latestPlayableSlot(listing));
          })
          .catch(() => {});
      }
    } catch (e) {
      setError(formatError(e));
    } finally {
      setEditSaving(false);
    }
  };

  if (loading) {
    return (
      <div className="detail-loading">
        <p>Opening title…</p>
      </div>
    );
  }
  if (!game) {
    return (
      <div className="detail-loading detail-not-found">
        <p>{error || 'Title not found'}</p>
        <button type="button" className="btn-secondary" onClick={() => navigate('/')}>
          Back to library
        </button>
      </div>
    );
  }

  const playValue = formatPlayTime(game.play_time_secs);
  const addedDate = game.date_added
    ? new Date(game.date_added).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
    : '—';
  const lastPlayed = game.last_played
    ? new Date(game.last_played).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' })
    : 'Never';
  const engLabel = engineLabel(game.engine);
  const gameCollections = lists.filter((l) => l.game_ids.includes(game.id));
  const collectionBtnLabel =
    gameCollections.length === 0
      ? 'Add to collection'
      : gameCollections.length === 1
        ? `Collection: ${gameCollections[0].name}`
        : `${gameCollections.length} collections`;

  const workStatusKey = game.dev_status ?? null;

  // Match suggestions now open in VndbMatchModal instead of an inline top banner.

  const openVndbSearch = () => {
    setVndbOpen(true);
    setVndbQuery((q) => q || game.title || '');
  };

  const releaseDownloadUrl = resolveReleaseUrl(pendingRemoteUrl, sourceLinks, game);
  const relatedInstalls =
    game.vndb_id != null && game.vndb_id !== ''
      ? libraryGames.filter(
          (g) => g.id !== game.id && g.vndb_id && g.vndb_id === game.vndb_id
        )
      : [];
  const showRemoteVer = pendingRemoteVersion && (
    pendingRemoteUrl?.startsWith('https://github.com/') ||
    isPlausibleRemoteVersion(pendingRemoteVersion, game.version)
  );

  return (
    <div
      className="game-detail"
      ref={detailRootRef}
      style={
        coverPalette
          ? ({
              '--ambient-glow': coverPalette.ambientGlow,
              '--ambient-dominant': coverPalette.dominant,
            } as React.CSSProperties)
          : undefined
      }
    >
      <div className="detail-hero-backdrop-wrap" aria-hidden>
        {coverUrl && (
          <div
            className="detail-hero-backdrop-img"
            style={{ backgroundImage: `url("${coverUrl}")` }}
          />
        )}
        <div
          className="detail-ambient-glow"
          style={
            coverPalette
              ? {
                  background: `radial-gradient(ellipse 65% 80% at 20% 25%, ${coverPalette.ambientGlow} 0%, transparent 70%),
                               radial-gradient(ellipse 50% 60% at 75% 20%, ${coverPalette.subtleTint} 0%, transparent 65%)`,
                }
              : undefined
          }
        />
        <div className="detail-hero-backdrop-fade" />
      </div>
      <div className="detail-cq">
      {error && (
        <div className="detail-alert" role="alert">
          <span>{error}</span>
          <button type="button" className="btn-outline" onClick={() => setError(null)}>
            Dismiss
          </button>
        </div>
      )}

      {protectedArchives && !protectedNoticeDismissed && (
        <div className="detail-notice" role="note" aria-label="Protected archives notice">
          <span>
            <strong>Protected archives detected.</strong> Launching, saves, playtime, journal, and manual tracking work normally. To respect creator choices, VNCove does not decrypt or bypass protected game archives for automatic art, music, cast, length, or route scanning.
          </span>
          <button
            type="button"
            className="btn-outline"
            onClick={() => setProtectedNoticeDismissed(true)}
          >
            Dismiss
          </button>
        </div>
      )}

      <div className="detail-spread">
        <button type="button" className="detail-back" onClick={() => navigate('/')}>
          <IconChevronLeft size={14} /> Library
        </button>

        <header className="detail-header">
          <h1 className="detail-title">{game.title}</h1>
          {game.cover_image && coverAllowed && coverToggle}
          <div className="detail-chips">
            <StatusBadge status={game.status ?? 'unread'} />
            {isMissingBuild && (
              <span className="detail-chip detail-chip-missing-build">No game files</span>
            )}
            {workStatusKey && workStatusKey !== 'completed' && (
              <DevStatusChip status={workStatusKey} className="detail-chip" />
            )}
            <span className="detail-chip detail-chip-muted">{engLabel}</span>
            {game.version && (
              <span className="detail-chip detail-chip-muted" title="Installed version">
                v{game.version}
              </span>
            )}
            {game.sandboxed && (
              <span
                className={`detail-chip ${sandboxSaves.tone === 'inside' ? 'detail-chip-sandbox' : sandboxSaves.tone === 'outside' ? 'detail-chip-warn' : 'detail-chip-muted'}`}
                title={showSaves && saveLocation ? `${sandboxSaves.detail} ${saveLocation.path}` : sandboxSaves.detail}
              >
                {sandboxSaves.label}
              </span>
            )}
            <ProtectionChip protection={protection} />
            {securityReport?.signature &&
              (typeof securityReport.signature === 'object' ||
                (securityReport.signature !== 'unknown' && game.engine !== 'other')) && (
              <span
                className="detail-chip detail-chip-muted"
                title={
                  typeof securityReport.signature === 'object'
                    ? `Signed by Apple Developer: ${securityReport.signature.apple_developer}`
                    : 'Indie visual novel release'
                }
              >
                {typeof securityReport.signature === 'object' ? 'Apple signed' : 'Indie build'}
              </span>
            )}
            {securityReport?.severity === 'flagged' && (
              <span className="detail-chip detail-chip-warn" title="Unexpected helper scripts detected in game folder">
                Review files
              </span>
            )}
          </div>
        </header>

        <div className="detail-rail">
          <div className="detail-cover">
            {coverUrl ? (
              <CoverImage src={coverUrl} loading="eager" />
            ) : (
              <div className="detail-cover-fall" aria-hidden>{game.title?.[0] || '?'}</div>
            )}
          </div>

          <div className="detail-actions">
            <div className="detail-action-cluster detail-action-primary">
              <button
                type="button"
                className="btn-primary"
                onClick={pressed(handleLaunch)}
                disabled={launchingThis && !isRunning}
                aria-busy={launchingThis && !isRunning}
              >
                {openLabel}
              </button>
              {caps.continue_supported && continueSlot && (
                <button
                  type="button"
                  className="btn-secondary"
                  onClick={pressed(handleContinue)}
                  disabled={launchingThis && !isRunning}
                  title={showSaves ? `Continue from latest save (${continueSlot})` : 'Continue from latest save'}
                >
                  Continue
                </button>
              )}
              <button
                type="button"
                className="btn-secondary detail-saves-btn"
                onClick={() => navigate(`/game/${game.id}/saves`)}
              >
                <IconSave size={16} /> Saves
              </button>
            </div>

            <div className="detail-action-cluster detail-action-secondary">
              <label className="detail-reading-field">
                <span className="sr-only">Your reading</span>
                <select
                  className="filter-select detail-status-row"
                  value={game.status ?? 'unread'}
                  onChange={(e) => handleStatusChange(e.target.value as Game['status'])}
                  aria-label="Your reading"
                  title="How far you are in the story"
                >
                  {READING_OPTIONS.map((opt) => (
                    <option key={opt.value} value={opt.value}>
                      {opt.label}
                    </option>
                  ))}
                </select>
              </label>

              <button
                type="button"
                className="btn-outline detail-collection-btn"
                onClick={() => openAssign(game.id)}
                title={
                  gameCollections.length
                    ? gameCollections.map((l) => l.name).join(', ')
                    : 'Add this title to a collection'
                }
              >
                <span>{collectionBtnLabel}</span>
              </button>
            </div>

            {!updateAvailable && (
              <div className="detail-action-cluster">
                <button
                  type="button"
                  className="btn-outline"
                  onClick={() => void handleCheckUpdates()}
                  disabled={checkingUpdate}
                >
                  {checkingUpdate ? 'Checking…' : 'Check for updates'}
                </button>
                <div className="detail-manage-meta" role="status">
                  {updateCheckMsg || (game.last_update_check_at && `Checked ${formatCheckTime(game.last_update_check_at)}`)}
                </div>
              </div>
            )}
            {updateAvailable && (
              <div className="detail-update-banner" role="status">
                <div className="detail-update-banner-head">
                  <p className="detail-update-banner-kicker">Update available</p>
                  <button
                    type="button"
                    className="detail-update-dismiss"
                    disabled={checkingUpdate}
                    onClick={() => void handleDismissUpdate()}
                  >
                    Skip this version
                  </button>
                </div>
                <p className="detail-update-banner-body">
                  {showRemoteVer ? (
                    <>
                      <span className="detail-update-ver-label">Available </span>
                      <span className="detail-update-ver">{pendingRemoteVersion}</span>
                      {game.version && (
                        <span className="detail-update-ver-gap">
                          {' '}
                          · you have{' '}
                          <span className="detail-update-ver-local">{game.version}</span>
                        </span>
                      )}
                    </>
                  ) : game.version ? (
                    <>
                      A newer build may be listed on the release page
                      <span className="detail-update-ver-gap">
                        {' '}
                        · you have{' '}
                        <span className="detail-update-ver-local">{game.version}</span>
                      </span>
                    </>
                  ) : (
                    updateCheckMsg || 'A newer build may be listed on the release page.'
                  )}
                </p>
                <div className="detail-update-banner-actions">
                  <button
                    type="button"
                    className="btn-primary"
                    onClick={() => setUpdateOpen(true)}
                  >
                    {releaseDownloadUrl ? 'Download & install…' : 'Install build…'}
                  </button>
                  <button
                    type="button"
                    className="btn-outline"
                    onClick={() => void handleCheckUpdates()}
                    disabled={checkingUpdate}
                  >
                    {checkingUpdate ? 'Checking…' : 'Recheck'}
                  </button>
                </div>
              </div>
            )}
            <button
              type="button"
              className="detail-remove-btn"
              onClick={() => {
                setDeleteMode('game');
                setConfirmDelete(true);
              }}
            >
              <IconTrash size={14} /> Remove from library…
            </button>
          </div>
        </div>

        <div className="detail-body">
          {isMissingBuild && (
            <div className="detail-missing-build-banner" role="region" aria-label="Game files missing">
              <div className="detail-missing-build-info">
                <strong>Your saves are here, but the game isn’t</strong>
                <p>
                  VNCove got your saves and screenshots from Spark. To read on this computer, {canDownload
                    ? 'download the game from itch.io, or add a folder or ZIP you already have.'
                    : 'add the game’s folder or ZIP. VNCove can also download it if you add its itch.io address under Edit details.'}
                </p>
              </div>
              {buildDlProgress && downloadingBuild ? (
                <div className="detail-dl-progress">
                  <div className="detail-dl-track">
                    <div
                      className="detail-dl-bar"
                      style={{ width: `${Math.min(100, Math.max(2, buildDlProgress.percent))}%` }}
                    />
                  </div>
                  <div className="detail-dl-meta">
                    <span>{buildDlProgress.message}</span>
                    <span>{Math.round(buildDlProgress.percent)}%</span>
                  </div>
                </div>
              ) : (
                <>
                  <button
                    type="button"
                    className={canDownload ? 'btn-secondary' : 'btn-primary'}
                    onClick={() => setUpdateOpen(true)}
                    disabled={downloadingBuild}
                  >
                    Add game files…
                  </button>
                  {canDownload && (
                    <button
                      type="button"
                      className="btn-primary"
                      onClick={handleDownloadBuild}
                      disabled={downloadingBuild}
                    >
                      {downloadingBuild ? 'Downloading…' : 'Download game'}
                    </button>
                  )}
                </>
              )}
            </div>
          )}

          <div
            className="detail-tabs"
            role="tablist"
            aria-label="Title sections"
            ref={tabStripRef}
            onKeyDown={handleTabKeyDown}
          >
            <button
              type="button"
              role="tab"
              id="detail-tab-overview"
              aria-selected={activeTab === 'overview'}
              aria-controls="detail-tabpanel"
              tabIndex={activeTab === 'overview' ? 0 : -1}
              className={`detail-tab ${activeTab === 'overview' ? 'is-active' : ''}`}
              onClick={() => setActiveTab('overview')}
            >
              Overview
            </button>
            <button
              type="button"
              role="tab"
              id="detail-tab-characters"
              aria-selected={activeTab === 'characters'}
              aria-controls="detail-tabpanel"
              tabIndex={activeTab === 'characters' ? 0 : -1}
              className={`detail-tab ${activeTab === 'characters' ? 'is-active' : ''}`}
              onClick={() => setActiveTab('characters')}
            >
              <span>Characters</span>
              {showCast && characters.some(c => c.is_met) && (
                <span className="detail-tab-badge">{characters.filter(c => c.is_met).length}</span>
              )}
            </button>
            <button
              type="button"
              role="tab"
              id="detail-tab-routes"
              aria-selected={activeTab === 'routes'}
              aria-controls="detail-tabpanel"
              tabIndex={activeTab === 'routes' ? 0 : -1}
              className={`detail-tab ${activeTab === 'routes' ? 'is-active' : ''}`}
              onClick={() => setActiveTab('routes')}
            >
              <span>Routes &amp; Endings</span>
              {showRoutes && routes.length > 0 && (
                <span className="detail-tab-badge">
                  {routes.filter((r) => r.status === 'completed').length}/{routes.length}
                </span>
              )}
            </button>
            <button
              type="button"
              role="tab"
              id="detail-tab-journal"
              aria-selected={activeTab === 'journal'}
              aria-controls="detail-tabpanel"
              tabIndex={activeTab === 'journal' ? 0 : -1}
              className={`detail-tab ${activeTab === 'journal' ? 'is-active' : ''}`}
              onClick={() => setActiveTab('journal')}
            >
              <span>Reading Journal</span>
              {sessions.length > 0 && (
                <span className="detail-tab-badge">{sessions.length}</span>
              )}
            </button>
            {(caps.art_gallery || caps.fonts_layer || caps.translate_batch || caps.music_extractor) && (
              <button
                type="button"
                role="tab"
                id="detail-tab-tools"
                aria-selected={activeTab === 'tools'}
                aria-controls="detail-tabpanel"
                tabIndex={activeTab === 'tools' ? 0 : -1}
                className={`detail-tab ${activeTab === 'tools' ? 'is-active' : ''}`}
                onClick={() => setActiveTab('tools')}
              >
                Reading Tools
              </button>
            )}
            <button
              type="button"
              role="tab"
              id="detail-tab-builds"
              aria-selected={activeTab === 'builds'}
              aria-controls="detail-tabpanel"
              tabIndex={activeTab === 'builds' ? 0 : -1}
              className={`detail-tab ${activeTab === 'builds' ? 'is-active' : ''}`}
              onClick={() => setActiveTab('builds')}
            >
              Game settings
            </button>
          </div>

          <div
            className={`detail-panels${
              activeTab === 'characters' ||
              activeTab === 'routes' ||
              activeTab === 'journal' ||
              activeTab === 'tools'
                ? ' is-wide'
                : ''
            }`}
          >
            <div
              className="panel-stack"
              role="tabpanel"
              id="detail-tabpanel"
              aria-labelledby={`detail-tab-${activeTab}`}
            >
              {activeTab === 'overview' && (
                <>
                  {velocity && (
                    <section className="panel velocity-panel" aria-label="Your progress">
                      <div className="velocity-head">
                        <div>
                          <h3 className="velocity-title">Your progress</h3>
                          <p className="velocity-subtitle">{velocity.formattedProgress}</p>
                        </div>
                        {velocity.formattedRemaining && (
                          <span className="velocity-badge">{velocity.formattedRemaining}</span>
                        )}
                      </div>
                      <div
                        className={`velocity-bar-track${velocity.hasEstimate || game.status === 'finished' ? '' : ' is-unknown'}`}
                        role="progressbar"
                        aria-label="Story progress"
                        aria-valuenow={velocity.hasEstimate || game.status === 'finished' ? velocity.progressPct : undefined}
                        aria-valuetext={velocity.hasEstimate || game.status === 'finished' ? undefined : 'Length unknown'}
                        aria-valuemin={0}
                        aria-valuemax={100}
                        title={velocity.formattedProgress}
                      >
                        <div
                          className={`velocity-bar-fill ${game.status === 'finished' ? 'is-finished' : ''}`}
                          style={{ width: `${velocity.progressPct}%` }}
                        />
                      </div>
                      <div className="velocity-footer">
                        <span>
                          {game.status === 'finished'
                            ? 'Story completed'
                            : velocity.hasEstimate
                              ? ''
                              : 'Length unknown, so no percentage yet'}
                        </span>
                        {velocity.adjustmentSecs !== 0 && game.status !== 'finished' && (
                          <span className="velocity-adjust-note">
                            {velocity.adjustmentSecs > 0
                              ? `Includes ${formatDurationHours(velocity.adjustmentSecs)} read outside VNCove`
                              : `Adjusted down by ${formatDurationHours(-velocity.adjustmentSecs)}`}
                          </span>
                        )}
                      </div>
                      {storyLength && game.status !== 'finished' && (
                        <div className="velocity-length velocity-progress-adjust">
                          {progressEditing ? (
                            <form
                              className="velocity-length-form"
                              onSubmit={(e) => {
                                e.preventDefault();
                                submitProgressDraft();
                              }}
                            >
                              <label htmlFor="progress-percent-input">How far through are you? (%)</label>
                              <input
                                id="progress-percent-input"
                                type="number"
                                inputMode="decimal"
                                min={0}
                                max={99}
                                step={1}
                                autoFocus
                                value={progressDraft}
                                onChange={(e) => setProgressDraft(e.target.value)}
                              />
                              <button type="submit" className="btn-sm btn-primary" disabled={lengthBusy}>
                                Save
                              </button>
                              <button
                                type="button"
                                className="btn-sm btn-ghost"
                                onClick={() => setProgressEditing(false)}
                              >
                                Cancel
                              </button>
                            </form>
                          ) : (
                            <>
                              <p className="velocity-length-source">
                                {velocity.adjustmentSecs !== 0
                                  ? 'Progress set manually. Time you play from here adds to it.'
                                  : 'Read part of this elsewhere or skipped ahead? Set where you are.'}
                              </p>
                              <div className="velocity-length-actions">
                                <button
                                  type="button"
                                  className="btn-sm btn-ghost"
                                  disabled={lengthBusy}
                                  onClick={() => {
                                    setProgressDraft(String(velocity.progressPct));
                                    setProgressEditing(true);
                                  }}
                                >
                                  Set my progress
                                </button>
                                {velocity.adjustmentSecs !== 0 && (
                                  <button
                                    type="button"
                                    className="btn-sm btn-ghost"
                                    disabled={lengthBusy}
                                    onClick={() => void saveProgressOffset(null)}
                                  >
                                    Use tracked time only
                                  </button>
                                )}
                              </div>
                            </>
                          )}
                        </div>
                      )}
                      <div className="velocity-length">
                        {lengthEditing ? (
                          <form
                            className="velocity-length-form"
                            onSubmit={(e) => {
                              e.preventDefault();
                              submitLengthDraft();
                            }}
                          >
                            <label htmlFor="length-override-input">Typical length in hours</label>
                            <input
                              id="length-override-input"
                              type="number"
                              inputMode="decimal"
                              min={0.1}
                              max={1000}
                              step={0.1}
                              autoFocus
                              value={lengthDraft}
                              onChange={(e) => setLengthDraft(e.target.value)}
                            />
                            <button type="submit" className="btn-sm btn-primary" disabled={lengthBusy}>
                              Save
                            </button>
                            <button
                              type="button"
                              className="btn-sm btn-ghost"
                              onClick={() => setLengthEditing(false)}
                            >
                              Cancel
                            </button>
                          </form>
                        ) : (
                          <>
                            <p className="velocity-length-source" data-length-source={storyLength?.source ?? 'unknown'}>
                              {storyLength?.source === 'manual' && (
                                <>
                                  <strong>Your length: {formatDurationHours(storyLength.secs)}</strong>
                                  <span> Set manually.</span>
                                </>
                              )}
                              {storyLength?.source === 'vndb' && (
                                <strong>VNDB typical length: {game.vndb_length}</strong>
                              )}
                              {storyLength?.source === 'script' && (
                                <>
                                  <strong>
                                    Estimated from this game&rsquo;s script: ~{formatDurationHours(storyLength.secs)}
                                  </strong>
                                  <span>
                                    {' '}
                                    {game.script_word_count
                                      ? `${game.script_word_count.toLocaleString()} words of dialogue and narration`
                                      : 'Dialogue and narration'}{' '}
                                    at {SCRIPT_READING_WPM} words per minute, counting every route, so one
                                    playthrough is usually shorter.
                                  </span>
                                </>
                              )}
                              {!storyLength && (
                                <>
                                  <strong>Length unknown.</strong>
                                  <span>
                                    {' '}
                                    {game.vndb_length
                                      ? `VNDB lists it as “${game.vndb_length}”.`
                                      : game.vndb_id
                                        ? 'VNDB has no length for this title.'
                                        : 'VNCove can look up a length once this title is linked to VNDB.'}{' '}
                                    {canEstimateFromScript && !protectedArchives
                                      ? 'Set one yourself or estimate it from the script.'
                                      : protectedArchives
                                        ? 'Script length isn’t available for protected archives. Set one yourself to track progress.'
                                        : 'Set one yourself to track progress.'}
                                  </span>
                                </>
                              )}
                            </p>
                            <div className="velocity-length-actions">
                              <button
                                type="button"
                                className="btn-sm btn-ghost"
                                disabled={lengthBusy}
                                onClick={() => {
                                  setLengthDraft(
                                    storyLength ? String(Math.round((storyLength.secs / 3600) * 10) / 10) : ''
                                  );
                                  setLengthEditing(true);
                                }}
                              >
                                {storyLength?.source === 'manual' ? 'Edit length' : 'Set length'}
                              </button>
                              {storyLength?.source === 'manual' && (
                                <button
                                  type="button"
                                  className="btn-sm btn-ghost"
                                  disabled={lengthBusy}
                                  onClick={() => void saveLengthOverride(null)}
                                >
                                  Clear my length
                                </button>
                              )}
                              {canEstimateFromScript && storyLength?.source !== 'manual' && (
                                <button
                                  type="button"
                                  className="btn-sm btn-ghost"
                                  disabled={lengthBusy || protectedArchives}
                                  title={
                                    protectedArchives
                                      ? 'Not available: the game’s files are locked'
                                      : undefined
                                  }
                                  onClick={() => void estimateLengthFromScript()}
                                >
                                  {lengthBusy
                                    ? 'Reading script…'
                                    : game.script_length_minutes
                                      ? 'Re-estimate from script'
                                      : 'Estimate from script'}
                                </button>
                              )}
                            </div>
                          </>
                        )}
                      </div>
                    </section>
                  )}
                  <section className="panel overview-panel" aria-label="Visual novel overview">
                    {/* Hero Quick-Facts Strip */}
                    {(game.vndb_rating != null || game.vndb_length || storyLength || game.developer || game.publishers || (showRoutes && routes.length > 0)) && (
                      <div className="vn-hero-facts" role="region" aria-label="Quick facts">
                        {game.vndb_rating != null && (
                          <div className="vn-hero-fact-card">
                            <span className="vn-fact-label">VNDB Score</span>
                            <div className="vn-fact-value vn-fact-rating-val">
                              <IconStar size={14} filled className="vn-fact-star" />
                              <strong>{game.vndb_rating.toFixed(1)}</strong>
                              <span className="vn-fact-sub">/ 10</span>
                            </div>
                          </div>
                        )}
                        {(storyLength || game.vndb_length) && (
                          <div className="vn-hero-fact-card">
                            <span className="vn-fact-label">
                              {storyLength?.source === 'manual'
                                ? 'Your Length'
                                : storyLength?.source === 'script'
                                  ? 'Script Estimate'
                                  : 'Typical Length'}
                            </span>
                            <div className="vn-fact-value">
                              <span className="vn-fact-icon"><IconClock size={14} /></span>
                              <span>
                                {storyLength?.source === 'manual'
                                  ? formatDurationHours(storyLength.secs)
                                  : storyLength?.source === 'script'
                                    ? `~${formatDurationHours(storyLength.secs)}`
                                    : game.vndb_length}
                              </span>
                            </div>
                          </div>
                        )}
                        {game.developer && (
                          <div className="vn-hero-fact-card">
                            <span className="vn-fact-label">Developer</span>
                            <div className="vn-fact-value" title={game.developer}>
                              <span className="vn-fact-icon"><IconBuilding size={14} /></span>
                              <span className="vn-fact-truncate">{game.developer}</span>
                            </div>
                          </div>
                        )}
                        {game.publishers && (
                          <div className="vn-hero-fact-card">
                            <span className="vn-fact-label">Publishers</span>
                            <div className="vn-fact-value" title={game.publishers}>
                              <span className="vn-fact-icon"><IconGlobe size={14} /></span>
                              <span className="vn-fact-truncate">{game.publishers}</span>
                            </div>
                          </div>
                        )}
                        {showRoutes && routes.length > 0 && (
                          <div
                            className="vn-hero-fact-card vn-hero-fact-clickable"
                            role="button"
                            tabIndex={0}
                            onClick={() => setActiveTab('routes')}
                            onKeyDown={(e) => {
                              if (e.key === 'Enter' || e.key === ' ') {
                                e.preventDefault();
                                setActiveTab('routes');
                              }
                            }}
                            title="View routes and story branches"
                          >
                            <span className="vn-fact-label">Routes</span>
                            <div className="vn-fact-value">
                              <span className="vn-fact-icon"><IconGitBranch size={14} /></span>
                              <span>{routes.filter((r) => r.status === 'completed').length}/{routes.length} reached</span>
                            </div>
                          </div>
                        )}
                      </div>
                    )}

                    <SpoilerSection key={id} group="story">
                    <div className="overview-story-panel">
                      <div className="overview-panel-head">
                        <h3 className="overview-panel-title">About the Story</h3>
                        {game.vndb_id ? (
                          <a
                            className="vndb-verified-badge"
                            href={`https://vndb.org/${game.vndb_id}`}
                            target="_blank"
                            rel="noreferrer"
                            title={`View "${game.title}" on the Visual Novel Database`}
                          >
                            <span className="vndb-badge-dot"><IconCheck size={11} /></span>
                            <span className="vndb-badge-text">VNDB {game.vndb_id}</span>
                            <span className="vndb-badge-arrow"><IconExternalLink size={12} /></span>
                          </a>
                        ) : null}
                      </div>

                      {!game.vndb_id && (
                        <div className="vndb-discover-card">
                          <div className="vndb-discover-icon">
                            <IconBook size={28} />
                          </div>
                          <div className="vndb-discover-content">
                            <h4>Visual Novel Database (VNDB)</h4>
                            <p>
                              Find cover art, synopsis, rating, and tags on VNDB. You’ll review and confirm the match before linking.
                            </p>
                            <div className="vndb-discover-actions">
                              <button
                                type="button"
                                className="btn-primary"
                                onClick={() => setVndbMatchModalOpen(true)}
                              >
                                Auto-match on VNDB
                              </button>
                              <button type="button" className="btn-outline" onClick={openVndbSearch}>
                                Search manually
                              </button>
                            </div>
                          </div>
                        </div>
                      )}

                      {game.vndb_description ? (
                        <div className="synopsis-wrap">
                          <p className={`synopsis-text ${!synopsisExpanded && game.vndb_description.length > 380 ? 'is-clamped' : ''}`}>
                            {game.vndb_description}
                          </p>
                          {game.vndb_description.length > 380 && (
                            <button
                              type="button"
                              className="synopsis-toggle-btn"
                              onClick={() => setSynopsisExpanded((v) => !v)}
                              aria-expanded={synopsisExpanded}
                            >
                              {synopsisExpanded ? (
                                <>Show less <IconChevronUp size={12} /></>
                              ) : (
                                <>Read full synopsis <IconChevronDown size={12} /></>
                              )}
                            </button>
                          )}
                        </div>
                      ) : game.vndb_id ? (
                        <p className="panel-empty">No synopsis recorded on VNDB for this title.</p>
                      ) : null}
                    </div>

                    {/* Themes & Tags */}
                    <div className="overview-tags-section">
                      <div className="overview-tags-head">
                        <h4 className="overview-subhead">Themes & Tags</h4>
                        {!isAddingTag && (
                          <button
                            type="button"
                            className="vn-tag-add-trigger"
                            onClick={() => setIsAddingTag(true)}
                          >
                            + Add Tag
                          </button>
                        )}
                      </div>

                      <div className="overview-tags-cloud">
                        {(game.tags || []).map((tag) => (
                          <span key={tag} className="vn-tag-pill">
                            <button
                              type="button"
                              className="vn-tag-pill-btn"
                              title={`Filter library by tag "${tag}"`}
                              onClick={() => {
                                useLibraryStore.getState().setTagFilters([tag]);
                                useLibraryStore.getState().setActiveListId(null);
                                navigate('/');
                              }}
                            >
                              <span className="vn-tag-hash">#</span>
                              {tag}
                            </button>
                            <button
                              type="button"
                              className="vn-tag-remove-btn"
                              aria-label={`Remove tag ${tag}`}
                              onClick={() => {
                                void updateGame({
                                  id: game.id,
                                  tags: (game.tags || []).filter((t) => t !== tag),
                                }).then((g) => {
                                  if (g) setGame(normalizeGame(g));
                                });
                              }}
                            >
                              <IconX size={10} />
                            </button>
                          </span>
                        ))}

                        {isAddingTag && (
                          <form
                            className="vn-tag-inline-form"
                            onSubmit={(e) => {
                              e.preventDefault();
                              const form = e.currentTarget;
                              const input = form.elements.namedItem('tag') as HTMLInputElement;
                              const t = input.value.trim();
                              if (!t || (game.tags || []).includes(t)) {
                                setIsAddingTag(false);
                                return;
                              }
                              void updateGame({
                                id: game.id,
                                tags: [...(game.tags || []), t],
                              }).then((g) => {
                                if (g) setGame(normalizeGame(g));
                                setIsAddingTag(false);
                              });
                            }}
                          >
                            <input
                              name="tag"
                              type="text"
                              placeholder="e.g. Mystery, Sci-Fi…"
                              aria-label="New tag"
                              maxLength={48}
                              autoFocus
                            />
                            <button type="submit" className="btn-sm btn-primary">
                              Save
                            </button>
                            <button
                              type="button"
                              className="btn-sm btn-ghost"
                              onClick={() => setIsAddingTag(false)}
                            >
                              Cancel
                            </button>
                          </form>
                        )}

                        {(game.tags || []).length === 0 && !isAddingTag && (
                          <span className="overview-empty-hint">No tags added yet. Organize your library with custom themes.</span>
                        )}
                      </div>
                    </div>

                    {/* Franchise Universe & Relations */}
                    {parsedRelations.length > 0 && (
                      <div className="overview-relations-section">
                        <div className="overview-relations-head">
                          <h4 className="overview-subhead">
                            Franchise Universe & Relations
                            <span className="overview-subhead-count">{parsedRelations.length}</span>
                          </h4>
                          {parsedRelations.length > 4 && (
                            <button
                              type="button"
                              className="relations-toggle-btn"
                              onClick={() => setRelationsExpanded((v) => !v)}
                            >
                              {relationsExpanded ? (
                                <>Show fewer <IconChevronUp size={12} /></>
                              ) : (
                                <>View all ({parsedRelations.length}) <IconChevronDown size={12} /></>
                              )}
                            </button>
                          )}
                        </div>

                        <div className="vn-relations-grid">
                          {(relationsExpanded ? parsedRelations : parsedRelations.slice(0, 4)).map((rel, idx) => {
                            const shelfMatch = findLibraryGameForRelation(rel.title);
                            return (
                              <div key={`${rel.title}-${idx}`} className={`vn-relation-card ${shelfMatch ? 'is-on-shelf' : ''}`}>
                                <div className="vn-relation-header">
                                  <span className={`vn-relation-badge badge-${rel.type.toLowerCase().replace(/[^a-z0-9]/g, '-')}`}>
                                    {rel.type}
                                  </span>
                                  {shelfMatch && (
                                    <span className="vn-relation-shelf-pill">
                                      <IconCheck size={11} /> In your library
                                    </span>
                                  )}
                                </div>
                                <div className="vn-relation-title" title={rel.title}>
                                  {rel.title}
                                </div>
                                <div className="vn-relation-actions">
                                  {shelfMatch ? (
                                    <button
                                      type="button"
                                      className="vn-relation-action-btn btn-jump"
                                      onClick={() => navigate(`/game/${shelfMatch.id}`)}
                                    >
                                      Open in VNCove <IconChevronRight size={14} />
                                    </button>
                                  ) : (
                                    <a
                                      className="vn-relation-action-btn btn-vndb"
                                      href={`https://vndb.org/v?q=${encodeURIComponent(rel.title)}`}
                                      target="_blank"
                                      rel="noreferrer"
                                    >
                                      Find on VNDB <IconExternalLink size={12} />
                                    </a>
                                  )}
                                </div>
                              </div>
                            );
                          })}
                        </div>
                      </div>
                    )}

                    </SpoilerSection>

                    {/* Other editions / installs on shelf */}
                    {relatedInstalls.length > 0 && (
                      <div className="detail-related">
                        <p className="detail-related-label">Other editions in your library</p>
                        <ul className="detail-related-list">
                          {relatedInstalls.map((r) => (
                            <li key={r.id}>
                              <button
                                type="button"
                                className="detail-related-chip"
                                onClick={() => navigate(`/game/${r.id}`)}
                                title={r.path}
                              >
                                {r.title}
                                {r.version ? (
                                  <span className="detail-related-ver">v{r.version}</span>
                                ) : null}
                              </button>
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}

                    {/* Overview Actions */}
                    <div className="about-actions">
                      <button
                        type="button"
                        className="btn-outline"
                        onClick={() => {
                          setEditOpen((v) => !v);
                          if (!editOpen && game) {
                            setEditForm({
                              title: game.title || '',
                              developer: game.developer || '',
                              version: game.version || '',
                              engine: game.engine,
                              dev_status: game.dev_status ?? 'unknown',
                              itch_url: game.itch_url || '',
                              patreon_url: game.patreon_url || '',
                            });
                          }
                        }}
                      >
                        {editOpen ? 'Close edit' : 'Edit details'}
                      </button>
                      {game.vndb_id ? (
                        <>
                          <button
                            type="button"
                            className="btn-outline"
                            onClick={() => setVndbOpen((v) => !v)}
                          >
                            {vndbOpen ? 'Close search' : 'Relink VNDB'}
                          </button>
                          <a
                            className="vndb-ext"
                            href={`https://vndb.org/${game.vndb_id}`}
                            target="_blank"
                            rel="noreferrer"
                          >
                            Open on VNDB <IconExternalLink size={12} />
                          </a>
                        </>
                      ) : (
                        <button
                          type="button"
                          className="btn-outline"
                          onClick={() => setVndbOpen((v) => !v)}
                        >
                          {vndbOpen ? 'Close search' : 'Link VNDB'}
                        </button>
                      )}
                    </div>
                  </section>
              </>
            )}

            {activeTab === 'tools' && (caps.art_gallery || caps.fonts_layer || caps.translate_batch || caps.music_extractor) && (
              <section className="panel reading-tools" aria-label="Reading tools">
                  <header className="reading-tools-head">
                    <h3>Reading tools</h3>
                    <p>Change how this game looks and reads. The game’s own files are kept, so you can always turn these off.</p>
                  </header>

                  {caps.fonts_layer && (
                    <div className="rt-row">
                      <div className="rt-copy">
                        <span className="rt-label">Fonts</span>
                        <strong>
                          {readingTools?.fonts_active ? 'Custom font on' : 'Game default fonts'}
                        </strong>
                      </div>
                      <div className="rt-actions font-actions-group">
                        <select
                          className="filter-select font-preset-select"
                          aria-label="Font preset"
                          disabled={fontBusy}
                          value=""
                          onChange={(e) => {
                            if (e.target.value) void handleApplyFontPreset(e.target.value);
                          }}
                        >
                          <option value="" disabled>
                            Choose a font…
                          </option>
                          <option value="sans">Plain (sans serif)</option>
                          <option value="serif">Book (serif)</option>
                          <option value="dyslexic">OpenDyslexic (for dyslexia)</option>
                          <option value="cjk">Clear Japanese, Chinese and Korean</option>
                        </select>
                        <button
                          type="button"
                          className="btn-outline"
                          disabled={fontBusy}
                          onClick={() => void handleInjectFonts()}
                          title="Use a .ttf or .otf file from your computer"
                          aria-label={fontBusy ? undefined : 'Browse for a font file'}
                        >
                          {fontBusy ? 'Applying…' : 'Browse…'}
                        </button>
                        {readingTools?.fonts_active && (
                          <button
                            type="button"
                            className="btn-outline"
                            disabled={fontBusy}
                            onClick={() => void handleDisableFonts()}
                            title="Go back to the game’s own fonts"
                          >
                            Use game’s fonts
                          </button>
                        )}
                      </div>
                    </div>
                  )}

                  {caps.translate_batch && (
                    <div className={`rt-row${protectedArchives ? ' rt-row-disabled' : ''}`}>
                      <div className="rt-copy">
                        <span className="rt-label">Translation</span>
                        <strong>
                          {protectedArchives
                            ? 'Not available: the game’s files are locked'
                            : readingTools?.translation_active
                              ? `On · ${readingTools.translation_lang || 'pack'}`
                              : readingTools?.translation_has_pack
                                ? `Off, ready to use${
                                    readingTools.translation_lines
                                      ? ` (${readingTools.translation_lines})`
                                      : ''
                                  }`
                                : 'Not set up yet'}
                        </strong>
                      </div>
                      <div className="rt-actions">
                        {!protectedArchives &&
                          (readingTools?.translation_has_pack ||
                            readingTools?.translation_active) && (
                            <button
                              type="button"
                              className="btn-outline"
                              onClick={() => void handleQuickTranslateToggle()}
                              aria-label={`${readingTools?.translation_active ? 'Turn off' : 'Turn on'} translation`}
                            >
                              {readingTools?.translation_active ? 'Turn off' : 'Turn on'}
                            </button>
                          )}
                        <button
                          type="button"
                          className="btn-primary"
                          disabled={protectedArchives}
                          title={
                            protectedArchives
                              ? 'Not available: the game’s files are locked'
                              : undefined
                          }
                          aria-label={!readingTools?.translation_has_pack && !readingTools?.translation_active ? `Set up… translation for ${game.title}` : `Manage translation for ${game.title}`}
                          onClick={() => id && navigate(`/game/${id}/translate`)}
                        >
                          {readingTools?.translation_has_pack || readingTools?.translation_active
                            ? 'Manage…'
                            : 'Set up…'}
                        </button>
                      </div>
                    </div>
                  )}

                  {caps.art_gallery && (
                    <div
                      className={`rt-row${protectedArchives && artCount === 0 ? ' rt-row-disabled' : ''}`}
                    >
                      <div className="rt-copy">
                        <span className="rt-label">Art shelf</span>
                        <strong>
                          {artCount > 0
                            ? `${artCount} ${artCount === 1 ? "image" : "images"}`
                            : protectedArchives
                              ? 'Not available: the game’s files are locked'
                              : 'Not set up yet'}
                        </strong>
                      </div>
                      <div className="rt-actions">
                        <button
                          type="button"
                          className="btn-primary"
                          disabled={protectedArchives && artCount === 0}
                          title={
                            protectedArchives && artCount === 0
                              ? 'Not available: the game’s files are locked'
                              : undefined
                          }
                          aria-label={artCount === 0 ? `Set up… Art Shelf for ${game.title}` : undefined}
                          onClick={() => id && navigate(`/game/${id}/art`)}
                        >
                          {artCount > 0 ? 'Open shelf' : 'Set up…'}
                        </button>
                      </div>
                    </div>
                  )}

                  {caps.music_extractor && (
                    <div
                      className={`rt-row${protectedArchives && musicCount === 0 ? ' rt-row-disabled' : ''}`}
                    >
                      <div className="rt-copy">
                        <span className="rt-label">Music shelf</span>
                        <strong>
                          {musicCount > 0
                            ? `${musicCount} ${musicCount === 1 ? 'track' : 'tracks'}`
                            : protectedArchives
                              ? 'Not available: the game’s files are locked'
                              : 'Not set up yet'}
                        </strong>
                      </div>
                      <div className="rt-actions">
                        <button
                          type="button"
                          className="btn-primary"
                          disabled={protectedArchives && musicCount === 0}
                          title={
                            protectedArchives && musicCount === 0
                              ? 'Not available: the game’s files are locked'
                              : undefined
                          }
                          aria-label={musicCount === 0 ? `Set up… Music Shelf for ${game.title}` : undefined}
                          onClick={() => id && navigate(`/game/${id}/music`)}
                        >
                          {musicCount > 0 ? 'Open shelf' : 'Set up…'}
                        </button>
                      </div>
                    </div>
                  )}
                </section>
            )}

            {activeTab === 'builds' && (
              <>
                <section className="panel" aria-label="Title options">
                <h3>Options</h3>
                <p className="panel-lead">
                  How this game runs on your computer.
                </p>

                {anomalies.length > 0 && (
                  <div className="security-advisory-card">
                    <div className="security-advisory-header">
                      <strong>{unusual ? 'Unusual file in game folder' : 'Some files weren’t checked'}</strong>
                    </div>
                    {unchecked && <p>{unchecked.description}</p>}
                    {unusual && <p>
                      VNCove noticed a helper script, “{unusual.file_path}”, that isn’t part of {game.engine === 'other' ? 'a standard release' : `standard ${engineLabel(game.engine)} releases`}. It may be harmless. Check where the game came from before playing.
                    </p>}
                    <div className="security-advisory-actions">
                      <button
                        type="button"
                        className="btn-secondary"
                        onClick={() => void safeInvoke('open_path_in_file_manager', { path: game.path })}
                      >
                        {showInFileManager()}
                      </button>
                    </div>
                  </div>
                )}

                <div className="sandbox-row">
                  <div>
                    <strong>Sandbox</strong>
                    <p>
                      {game.sandboxed
                        ? sandboxSaves.detail
                        : 'This title saves to your system folders, outside VNCove.'}
                    </p>
                    {game.engine === 'renpy' && (
                      <p>
                        Save slots are copied when you switch this. Gallery unlocks, seen text, endings and preferences aren’t. To get them back, switch back.
                      </p>
                    )}
                    {sandboxInfo?.sandboxed && (
                      <div className="sandbox-meta-row">
                        {sandboxInfo.size_bytes > 0 && (
                          <span className="sandbox-size">
                            {(sandboxInfo.size_bytes / (1024 * 1024)).toFixed(1)} MB in VNCove
                          </span>
                        )}
                        <button
                          type="button"
                          className="sandbox-reveal-btn"
                          onClick={() => void handleRevealSandbox()}
                          title="Open the sandbox folder in file manager"
                        >
                          {showInFileManager()}
                        </button>
                      </div>
                    )}
                  </div>
                  <button
                    type="button"
                    className={`sandbox-toggle ${game.sandboxed ? 'on' : ''}`}
                    onClick={() => {
                      if (!optBusy) void handleSandboxToggle();
                    }}
                    // Not `disabled` while it changes: the web view would drop focus to the page.
                    aria-disabled={optBusy}
                    role="switch"
                    aria-checked={game.sandboxed}
                    aria-label="Sandbox"
                  >
                    {game.sandboxed ? 'On' : 'Off'}
                  </button>
                </div>
                <ProtectionPanel protection={protection} />
                <PrivateCopyPanel game={game} blocked={protection?.level === 'blocked'} installs={installs} />

                <div className="game-options-grid" style={{ marginTop: 'var(--space-3)' }}>
                  <label className="wizard-check">
                    <input
                      type="checkbox"
                      checked={game.block_network}
                      disabled={!game.sandboxed || optBusy}
                      onChange={() =>
                        void patchOptions({ block_network: !game.block_network })
                      }
                    />
                    <div>
                      <strong>Block network</strong>
                      <p className="wizard-hint" style={{ margin: '2px 0 0 0' }}>
                        {game.sandboxed
                          ? 'Few visual novels need the internet. Allow it only if this one does.'
                          : 'Needs the sandbox. While that is off, the game can use the internet.'}
                      </p>
                    </div>
                  </label>
                </div>

                {/* Engine Quality-of-Life & Tweaks */}
                {game.engine === 'renpy' ? (
                  <div className="tweaks-panel">
                    <div className="tweaks-header">
                      <div className="tweaks-title-row">
                        <h4>Ren’Py options</h4>
                        <span className="tweaks-count-badge">
                          {countActiveRenpyTweaks(currentTweaks)} active
                        </span>
                      </div>
                      <p className="tweaks-description">
                        Change how this game skips, looks and runs. They take effect the next time you open it, and not every game follows all of them.
                      </p>
                      <div className="tweaks-preset-row">
                        <span className="tweaks-preset-label">Quick choices</span>
                        <button
                          type="button"
                          className="tweak-preset-btn"
                          disabled={optBusy}
                          onClick={() => void handleApplyPreset(RECOMMENDED_RENPY_TWEAKS)}
                          title="Saves before choices, lets you scroll back, skips logos, sharpens and outlines text, keeps more history and ignores gamepads"
                        >
                          <IconSparkles size={15} /> Recommended
                        </button>
                        <button
                          type="button"
                          className="tweak-preset-btn"
                          disabled={optBusy}
                          onClick={() => void handleApplyPreset(SPEEDRUN_RENPY_TWEAKS)}
                          title="Skips text you haven’t read, skips on after choices, and shows text at once"
                        >
                          <IconZap size={15} /> Fast skipping
                        </button>
                        <button
                          type="button"
                          className="tweak-preset-btn is-reset"
                          disabled={optBusy}
                          onClick={() => void handleApplyPreset(DEFAULT_RENPY_TWEAKS)}
                          title="Turn all of these off"
                        >
                          Reset
                        </button>
                      </div>
                    </div>

                    <div className="tweaks-section-grid">
                      {/* Category: Flow & Skipping */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconPlay size={14} /></span>
                          <strong>Text and skipping</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.skip_unseen}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('skip_unseen', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Skip text you haven’t read</div>
                              <div className="tweak-subtext">Skipping normally stops at new text</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.skip_after_choices}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('skip_after_choices', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Keep skipping after a choice</div>
                              <div className="tweak-subtext">Skipping normally stops once you choose</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.fast_skip}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('fast_skip', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Skip faster</div>
                              <div className="tweak-subtext">No wait between lines while skipping</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.bypass_hard_pauses}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('bypass_hard_pauses', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Click through pauses</div>
                              <div className="tweak-subtext">Even the ones the game makes you wait for</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.instant_text}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('instant_text', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Show text at once</div>
                              <div className="tweak-subtext">Whole lines instead of letter by letter</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.autosave_on_choice}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('autosave_on_choice', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Save before choices</div>
                              <div className="tweak-subtext">Makes an automatic save just before each choice</div>
                            </div>
                          </label>
                        </div>
                      </div>

                      {/* Category: Display & Visuals */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconDesktop size={15} /></span>
                          <strong>Window and startup</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.skip_splashscreen}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('skip_splashscreen', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Skip opening logos</div>
                              <div className="tweak-subtext">Goes straight to the main menu. This can also skip warnings the game shows first.</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.force_windowed}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('force_windowed', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Open in a window</div>
                              <div className="tweak-subtext">Even if the game wants to fill the screen</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.crisp_retina_text}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('crisp_retina_text', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Sharper text</div>
                              <div className="tweak-subtext">For blurry text on 4K and Retina screens</div>
                            </div>
                          </label>
                        </div>
                      </div>

                      {/* Category: Navigation & Safety */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconClock size={14} /></span>
                          <strong>Going back</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.restore_rollback}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('restore_rollback', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Let me scroll back</div>
                              <div className="tweak-subtext">Even if the game turned going back off</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.extended_history}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('extended_history', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Longer text history</div>
                              <div className="tweak-subtext">Keeps the last 1,000 lines</div>
                            </div>
                          </label>
                        </div>
                      </div>

                      {/* Category: Typography & Readability */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconBook size={15} /></span>
                          <strong>Easier to read</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.dyslexic_font}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('dyslexic_font', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">OpenDyslexic font</div>
                              <div className="tweak-subtext">A font made for readers with dyslexia</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.larger_text}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('larger_text', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Larger text</div>
                              <div className="tweak-subtext">Story text 25% larger, names 20%</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.high_contrast_text}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('high_contrast_text', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Outline around text</div>
                              <div className="tweak-subtext">Keeps white text readable over bright pictures</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.solid_textbox}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('solid_textbox', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Darker text box</div>
                              <div className="tweak-subtext">Hides more of the picture behind the text</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.auto_forward_pacing}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('auto_forward_pacing', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Comfortable auto-read speed</div>
                              <div className="tweak-subtext">Sets how long each line stays when the text moves on by itself</div>
                            </div>
                          </label>
                        </div>
                      </div>

                      {/* Category: Hardware & Stability */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconGamepad size={15} /></span>
                          <strong>Sound, gamepad and Steam</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.disable_joystick}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('disable_joystick', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Ignore gamepads</div>
                              <div className="tweak-subtext">Stops scrolling caused by a drifting stick</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.audio_buffer_fix}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('audio_buffer_fix', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Fix crackling sound</div>
                              <div className="tweak-subtext">Uses a larger sound buffer. This can help with Wine or a busy computer.</div>
                            </div>
                          </label>

                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.offline_mode}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('offline_mode', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Run without Steam</div>
                              <div className="tweak-subtext">For games that can. Steam features may not work.</div>
                            </div>
                          </label>
                        </div>
                      </div>
                      {/* Apart from the reading choices: only for making or fixing a game. */}
                      <div className="tweaks-group">
                        <div className="tweaks-group-header">
                          <span className="tweaks-group-icon"><IconTerminal size={15} /></span>
                          <strong>For developers</strong>
                        </div>
                        <div className="tweaks-group-items">
                          <label className="wizard-check tweak-check-item">
                            <input
                              type="checkbox"
                              checked={currentTweaks.developer_tools}
                              disabled={optBusy}
                              onChange={(e) => void handleUpdateTweak('developer_tools', e.target.checked)}
                            />
                            <div>
                              <div className="tweak-title">Developer tools</div>
                              <div className="tweak-subtext">Shift+O opens the Ren’Py console, Shift+D the developer menu</div>
                            </div>
                          </label>
                        </div>
                      </div>
                    </div>
                  </div>
                ) : (
                  caps.override_annoyances && (
                    <div className="game-options-grid">
                      <label className="wizard-check">
                        <input
                          type="checkbox"
                          checked={game.override_annoyances}
                          disabled={optBusy}
                          onChange={() =>
                            void patchOptions({ override_annoyances: !game.override_annoyances })
                          }
                        />
                        Open in a window, even if the game wants to fill the screen
                      </label>
                    </div>
                  )
                )}

                <div className="game-options-grid">
                  {caps.art_gallery && (
                    <label className="wizard-check">
                      <input
                        type="checkbox"
                        checked={game.auto_extract_art}
                        disabled={optBusy}
                        onChange={() =>
                          void patchOptions({ auto_extract_art: !game.auto_extract_art })
                        }
                      />
                      Add new art to the Art Shelf when the game updates
                    </label>
                  )}
                  {caps.music_extractor && (
                    <label className="wizard-check">
                      <input
                        type="checkbox"
                        checked={game.auto_extract_music}
                        disabled={optBusy}
                        onChange={() =>
                          void patchOptions({ auto_extract_music: !game.auto_extract_music })
                        }
                      />
                      Add new music to the Music Shelf when the game updates
                    </label>
                  )}
                  {caps.a11y_tts && (
                    <label className="wizard-check">
                      <input
                        type="checkbox"
                        checked={game.a11y_tts}
                        disabled={optBusy}
                        onChange={() => void patchOptions({ a11y_tts: !game.a11y_tts })}
                      />
                      Read text aloud
                    </label>
                  )}
                </div>

                {caps.runtime_pin && (sdks.length > 0 || game.pinned_runtime) && (
                  <label className="wizard-field game-options-sdk">
                    Ren’Py version to run it with
                    <select
                      value={game.pinned_runtime || ''}
                      disabled={optBusy}
                      onChange={(e) =>
                        void patchOptions({ pinned_runtime: e.target.value || null })
                      }
                    >
                      <option value="">
                        {readingTools?.detected_engine_version
                          ? `Choose for me (game uses ${readingTools.detected_engine_version})`
                          : 'Choose for me'}
                      </option>
                      {sdks.map((s) => (
                        <option key={s.id} value={s.path}>
                          {s.label}
                        </option>
                      ))}
                      {game.pinned_runtime &&
                        !sdks.some((s) => s.path === game.pinned_runtime) && (
                          <option value={game.pinned_runtime}>{game.pinned_runtime}</option>
                        )}
                    </select>
                  </label>
                )}

              </section>

              <section className="panel">
                <h3>Updates and sources</h3>
                <div className="detail-manage detail-manage-inline">
                  <div className="detail-manage-tools">
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={() => setUpdateOpen(true)}
                    >
                      {releaseDownloadUrl ? 'Install update…' : 'Replace game files…'}
                    </button>
                  </div>
                  {relatedDemo && (
                    <div className="detail-demo-companion-banner">
                      <div className="detail-demo-companion-text">
                        <strong>You also have the demo: {relatedDemo.title}</strong>
                        <p>Copy its saves and backups to this game. Nothing you already have here is changed.</p>
                      </div>
                      <button
                        type="button"
                        className="btn-secondary"
                        onClick={() => void handleTransferDemoSaves()}
                        disabled={transferringDemoSaves}
                      >
                        {transferringDemoSaves ? 'Copying…' : 'Copy saves'}
                      </button>
                    </div>
                  )}
                  {(game.last_update_check_at || (updateCheckMsg && !updateAvailable)) && (
                    <p className="detail-manage-meta">
                      {game.last_update_check_at && (
                        <span>Checked {formatCheckTime(game.last_update_check_at)}</span>
                      )}
                      {updateCheckMsg && !updateAvailable && (
                        <span className="detail-manage-meta-msg">{updateCheckMsg}</span>
                      )}
                    </p>
                  )}

                  <div className="detail-manage-section">
                    <header className="detail-manage-section-head">
                      <h4 className="detail-manage-section-title">Old versions</h4>
                    </header>
                    <label className="wizard-field" style={{ maxWidth: '360px' }}>
                      After an update, the old game folder
                      <select
                        value={game.keep_old_versions || 'ask'}
                        disabled={optBusy}
                        onChange={(e) => {
                          const val = e.target.value;
                          void patchOptions({ keep_old_versions: val });
                        }}
                      >
                        <option value="ask">Ask me each time</option>
                        <option value="always">Always keep</option>
                        <option value="never">Always delete</option>
                      </select>
                    </label>
                  </div>

                  <div className="detail-manage-section">
                    <header className="detail-manage-section-head">
                      <h4 className="detail-manage-section-title">Sources</h4>
                      <p className="detail-manage-section-hint">
                        Add the page this game comes from, and VNCove can check it for new versions. Use
                        the itch.io or GitHub page itself, not a download link. For other sites, turn on
                        Check for updates. It only works if the page shows a version number. With more
                        than one page, Check this first picks which one VNCove looks at.
                      </p>
                    </header>
                    {sourceLinks.length === 0 ? (
                      <p className="detail-manage-empty">
                        No sources yet. Add one below, then try Check for updates.
                      </p>
                    ) : (
                      <ul className="detail-sources-list">
                        {sourceLinks.map((link) => (
                          <li key={link.id} className="detail-source-row">
                            <div className="detail-source-main">
                              <div className="detail-source-tags">
                                <span className="detail-source-provider">
                                  {providerLabel(link.provider)}
                                </span>
                                {link.is_primary_update && (
                                  <span className="detail-source-tag detail-source-tag-primary">
                                    Checked first
                                  </span>
                                )}
                                <span
                                  className={
                                    link.check_mode === 'none'
                                      ? 'detail-source-tag'
                                      : 'detail-source-tag detail-source-tag-check'
                                  }
                                >
                                  {link.check_mode === 'none' ? 'Link only' : 'Checks for updates'}
                                </span>
                              </div>
                              {safeExternalUrl(link.url) ? (
                                <a
                                  className="detail-source-url"
                                  href={safeExternalUrl(link.url)!}
                                  target="_blank"
                                  rel="noreferrer"
                                  title={link.url}
                                >
                                  {link.label || link.url.replace(/^https?:\/\//, '')}
                                </a>
                              ) : (
                                <span className="detail-source-url" title={link.url}>
                                  {link.label || link.url}
                                </span>
                              )}
                            </div>
                            <div className="detail-source-actions">
                              {!link.is_primary_update && link.check_mode !== 'none' && (
                                <button
                                  type="button"
                                  className="detail-source-action"
                                  disabled={linkBusy}
                                  onClick={() => void handleSetPrimaryLink(link)}
                                >
                                  Check this first
                                </button>
                              )}
                              <button
                                type="button"
                                className="detail-source-action"
                                disabled={linkBusy}
                                onClick={() => void handleToggleLinkCheck(link)}
                              >
                                {link.check_mode === 'none' ? 'Check for updates' : 'Don’t check'}
                              </button>
                              <button
                                type="button"
                                className="detail-source-action detail-source-action-danger"
                                disabled={linkBusy}
                                onClick={() => void handleDeleteLink(link.id)}
                              >
                                Remove
                              </button>
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}
                    <form
                      className="detail-source-add"
                      onSubmit={(e) => {
                        e.preventDefault();
                        void handleAddLink();
                      }}
                    >
                      <input
                        type="url"
                        value={newLinkUrl}
                        onChange={(e) => setNewLinkUrl(e.target.value)}
                        placeholder="https://creator.itch.io/title"
                        ref={sourceInput}
                        aria-label="Source URL"
                      />
                      <button
                        type="submit"
                        className="btn-secondary"
                        disabled={linkBusy || !newLinkUrl.trim()}
                      >
                        Add
                      </button>
                    </form>
                  </div>

                  {updateHistory.length > 0 && (
                    <details className="detail-history">
                      <summary><IconChevronRight size={13} />History ({updateHistory.length})</summary>
                      <ul className="detail-history-list">
                        {updateHistory.slice(0, 12).map((row) => (
                          <li key={row.id} className="detail-history-row">
                            <span className={`detail-history-status is-${row.status}`}>
                              {row.status}
                            </span>
                            {row.notes && row.notes.includes('previous version kept') && (
                              <span
                                className="detail-history-status"
                                style={{
                                  background: 'var(--paper-raised, rgba(255,255,255,0.08))',
                                  color: 'var(--ink, inherit)',
                                  border: '1px solid var(--border-subtle, rgba(255,255,255,0.15))',
                                }}
                              >
                                Kept old version
                              </span>
                            )}
                            <span className="detail-history-body">
                              {row.version && <strong>{row.version}</strong>}
                              {row.source && <span> · {row.source}</span>}
                              {row.detected_at && (
                                <span className="detail-history-when">
                                  {' '}
                                  · {formatCheckTime(row.detected_at) || row.detected_at}
                                </span>
                              )}
                              {row.notes && (
                                <span className="detail-history-notes">: {row.notes}</span>
                              )}
                            </span>
                          </li>
                        ))}
                      </ul>
                    </details>
                  )}
                </div>
              </section>
            </>
          )}

          {activeTab === 'overview' && (
            <>
              {editOpen && (
                <section className="panel edit-panel">
                  <h3>Edit details</h3>
                  <div className="edit-form">
                    <label>
                      Title
                      <input
                        value={editForm.title}
                        onChange={(e) => setEditForm((f) => ({ ...f, title: e.target.value }))}
                      />
                    </label>
                    <label>
                      Developer
                      <input
                        value={editForm.developer}
                        onChange={(e) => setEditForm((f) => ({ ...f, developer: e.target.value }))}
                        placeholder="Studio or author"
                      />
                    </label>
                    <label>
                      Version
                      <input
                        value={editForm.version}
                        onChange={(e) => setEditForm((f) => ({ ...f, version: e.target.value }))}
                        placeholder="e.g. 1.2"
                      />
                    </label>
                    <label>
                      Engine
                      <select
                        value={editForm.engine}
                        onChange={(e) =>
                          setEditForm((f) => ({
                            ...f,
                            engine: e.target.value as Game['engine'],
                          }))
                        }
                      >
                        {(
                          [
                            'renpy',
                            'rpgmaker',
                            'unity',
                            'kirikiri',
                            'tyrano',
                            'godot',
                            'other',
                          ] as const
                        ).map((eng) => (
                          <option key={eng} value={eng}>
                            {engineLabel(eng)}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label>
                      Game status
                      <select
                        value={editForm.dev_status}
                        onChange={(e) =>
                          setEditForm((f) => ({
                            ...f,
                            dev_status: e.target.value as Game['dev_status'],
                          }))
                        }
                      >
                        {WORK_OPTIONS.map((opt) => (
                          <option key={opt.value} value={opt.value}>
                            {opt.label}
                          </option>
                        ))}
                      </select>
                      <small className="field-hint">Is the story finished, or is the creator still working on it?</small>
                    </label>
                    <label>
                      itch.io URL
                      <input
                        value={editForm.itch_url}
                        onChange={(e) => setEditForm((f) => ({ ...f, itch_url: e.target.value }))}
                        placeholder="https://…"
                      />
                    </label>
                    <label>
                      Patreon URL
                      <input
                        value={editForm.patreon_url}
                        onChange={(e) =>
                          setEditForm((f) => ({ ...f, patreon_url: e.target.value }))
                        }
                        placeholder="https://…"
                      />
                    </label>
                  </div>
                  <div className="edit-form-actions">
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={handleEditSave}
                      disabled={editSaving}
                    >
                      {editSaving ? 'Saving…' : 'Save'}
                    </button>
                    <button
                      type="button"
                      className="btn-outline"
                      onClick={() => setEditOpen(false)}
                      disabled={editSaving}
                    >
                      Cancel
                    </button>
                  </div>
                </section>
              )}

              {vndbOpen && (
                <section className="panel">
                  <h3>Find on VNDB</h3>
                  <p>Search sends the text below to VNDB.</p>
                  <div className="vndb-search">
                    <input
                      value={vndbQuery}
                      onChange={(e) => setVndbQuery(e.target.value)}
                      onKeyDown={(e) => e.key === 'Enter' && handleVndbSearch()}
                      placeholder="Search title…"
                      aria-label="Search title on VNDB"
                    />
                    <button
                      type="button"
                      className="btn-secondary"
                      onClick={handleVndbSearch}
                      disabled={vndbLoading}
                    >
                      {vndbLoading ? '…' : 'Search'}
                    </button>
                  </div>
                  <ul className="vndb-results">
                    {vndbResults.map((r) => (
                      <li key={r.id}>
                        {showCovers && r.image_url && (
                          <div className="vndb-result-thumb">
                            <CoverImage src={r.image_url} />
                          </div>
                        )}
                        <div className="vndb-result-main">
                          <strong>{r.title}</strong>
                          <span className="vndb-result-meta">
                            {[
                              r.developer,
                              normalizeWorkDisplayLabel(r.dev_status_label),
                              r.rating != null ? r.rating.toFixed(1) : null,
                            ]
                              .filter(Boolean)
                              .join(' · ')}
                          </span>
                          {showStory && r.description && (
                            <p className="vndb-result-desc">
                              {r.description.length > 160
                                ? `${r.description.slice(0, 160)}…`
                                : r.description}
                            </p>
                          )}
                        </div>
                        <button
                          type="button"
                          className="btn-outline"
                          aria-label={`Link ${r.title}`}
                          onClick={() => handleVndbLink(r.id)}
                          disabled={vndbLoading}
                        >
                          Link
                        </button>
                      </li>
                    ))}
                    {!vndbLoading && vndbResults.length === 0 && (
                      <li className="vndb-results-hint">
                        {vndbSearchError ? (
                          <span role="alert">{vndbSearchError}</span>
                        ) : vndbSearchedQuery ? (
                          <>
                            No VNDB matches found for <strong>{vndbSearchedQuery}</strong>. Try a
                            shorter search term or a VNDB ID (like <code>v999999</code>).
                          </>
                        ) : (
                          'Search to see matches.'
                        )}
                      </li>
                    )}
                  </ul>
                </section>
              )}

              <section className="panel">
                <div className="notes-head">
                  <h3>Notes</h3>
                  <span
                    className={`notes-save-state is-${notesSaveState}`}
                    aria-live="polite"
                  >
                    {notesSaveState === 'saving' && 'Saving…'}
                    {notesSaveState === 'saved' && 'Saved'}
                    {notesSaveState === 'error' && 'Not saved'}
                  </span>
                </div>
                <textarea
                  className="notes-area"
                  placeholder="Private notes for this title…"
                  aria-label="Private notes for this title"
                  value={notes}
                  onChange={(e) => handleNotesChange(e.target.value)}
                />
              </section>
            </>
          )}

          {activeTab === 'routes' && (
            <SpoilerSection key={`routes-${id}`} group="routes">
            <RoutesPanel
              game={game}
              caps={caps}
              characters={characters}
              routes={routes}
              choices={routeChoices}
              loading={routesLoading || routeChoicesLoading}
              saves={availableSaves}
              spoilerPolicy={spoilerPolicy}
              onSpoilerPolicyChange={(policy) => void changeSpoilerPolicy(policy)}
              onSaveRoute={saveRoute}
              onDeleteRoute={deleteRoute}
              onSaveChoice={saveChoice}
              onDeleteChoice={deleteChoice}
              onScanRoutes={game.engine === 'renpy' ? scanRoutes : undefined}
              protectedArchives={protectedArchives}
              onAddMany={addRoutesAndChoices}
              onClearAll={clearAllRoutes}
              onRestore={restoreRoutes}
              guide={routeGuide}
              onLoadSave={caps.continue_supported ? (slot) => void openTitle(game, { slot }) : undefined}
            />
            </SpoilerSection>
          )}

          {activeTab === 'characters' && (
            <SpoilerSection key={`cast-${id}`} group="cast">
            <CharactersPanel
              game={game}
              caps={caps}
              characters={characters}
              loading={charactersLoading}
              metOnly={showCast && !showRoutes}
              hasLiveSaves={hasLiveSaves}
              automaticProgress={castProgress}
              routes={showRoutes ? routes : []}
              onCharactersChange={setCharacters}
              onToggleRouteStatus={(r) => void handleToggleRouteStatus(r)}
              onLoadRouteSave={
                caps.continue_supported ? (r) => void openTitle(game, { slot: r.save_slot_id }) : undefined
              }
              onLoadSave={
                caps.continue_supported ? (slot) => void openTitle(game, { slot }) : undefined
              }
              onGoToOverview={() => setActiveTab('overview')}
              routeSpoilerPolicy={spoilerPolicy}
              protectedArchives={protectedArchives}
            />
            </SpoilerSection>
          )}

          {activeTab === 'journal' && (
            <section className="panel journal-panel" aria-label="Reading journal">
              <header className="journal-head">
                <div>
                  <h3>Reading journal</h3>
                  <p className="panel-lead">
                    Each time you read, with your notes.
                  </p>
                </div>
                {sessions.length > 0 && (
                  <div className="journal-stats-summary">
                    <span className="journal-stat-tag">
                      <strong>{sessions.length}</strong> {sessions.length === 1 ? 'session' : 'sessions'}
                    </span>
                    <span className="journal-stat-tag">
                      <strong>{formatPlayTime(sessions.reduce((acc, s) => acc + s.duration_secs, 0))}</strong> read
                    </span>
                  </div>
                )}
              </header>

              {sessionsLoading ? (
                <div className="journal-loading">Loading your journal…</div>
              ) : sessions.length === 0 ? (
                <div className="journal-empty">
                  <h4>Nothing here yet</h4>
                  <p>
                    Each time you open this game from VNCove, it’s added here with how long you read. You can
                    add a note to it.
                  </p>
                </div>
              ) : (
                <div className="session-timeline">
                  {sessions.map((sess) => {
                    const start = new Date(sess.started_at);
                    const formattedDate = start.toLocaleDateString(undefined, {
                      month: 'short',
                      day: 'numeric',
                      year: 'numeric',
                    });
                    const formattedTime = start.toLocaleTimeString(undefined, {
                      hour: 'numeric',
                      minute: '2-digit',
                    });
                    const durationMins = Math.round(sess.duration_secs / 60);
                    const durationLabel =
                      durationMins >= 60
                        ? `${Math.floor(durationMins / 60)}h ${durationMins % 60}m`
                        : `${durationMins}m`;

                    const isEditing = editingSessionId === sess.id;

                    return (
                      <div key={sess.id} className="session-card">
                        <div className="session-card-left">
                          <span className="session-date">{formattedDate}</span>
                          <span className="session-time">{formattedTime}</span>
                          <span className="session-duration-pill">
                            <IconClock size={12} /> {durationLabel}
                          </span>
                        </div>

                        <div className="session-card-body">
                          {isEditing ? (
                            <div className="session-edit-form">
                              <textarea
                                value={editingSessionNotes}
                                onChange={(e) => setEditingSessionNotes(e.target.value)}
                                placeholder="What happened, or what you thought of it…"
                                aria-label="Edit reading session notes"
                                className="session-notes-input"
                                rows={3}
                                autoFocus
                              />
                              <div className="session-edit-actions">
                                <button
                                  type="button"
                                  className="btn-sm btn-primary"
                                  onClick={() => void handleSaveSessionNotes(sess.id)}
                                >
                                  Save note
                                </button>
                                <button
                                  type="button"
                                  className="btn-sm btn-ghost"
                                  onClick={() => setEditingSessionId(null)}
                                >
                                  Cancel
                                </button>
                              </div>
                            </div>
                          ) : (
                            <div className="session-notes-view">
                              {sess.notes ? (
                                <p className="session-notes-text">“{sess.notes}”</p>
                              ) : (
                                <p className="session-notes-placeholder">No note</p>
                              )}
                              <button
                                type="button"
                                className="btn-edit-note"
                                aria-label={`${sess.notes ? 'Edit note' : 'Add note'} for ${game.title}, ${start.toLocaleString()}`}
                                onClick={() => {
                                  setEditingSessionId(sess.id);
                                  setEditingSessionNotes(sess.notes || '');
                                }}
                              >
                                {sess.notes ? 'Edit note' : 'Add note'}
                              </button>
                            </div>
                          )}
                        </div>

                        <div className="session-card-right">
                          <button
                            type="button"
                            className="session-delete-btn"
                            onClick={() => void handleDeleteSession(sess.id)}
                            title="Delete reading session"
                            aria-label={`Delete reading session for ${game.title}, ${start.toLocaleString()}`}
                          >
                            <IconTrash size={14} />
                          </button>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </section>
          )}
        </div>

            <div className="panel-stack detail-side-stack">
              <section className="panel">
                <h3>In your library</h3>
                <ul className="meta-list">
                  <li>
                    <span>Time read</span>
                    <strong>{playValue}</strong>
                  </li>
                  <li>
                    <span>Last opened</span>
                    <strong>{lastPlayed}</strong>
                  </li>
                  <li>
                    <span>Added</span>
                    <strong>{addedDate}</strong>
                  </li>
                  <li>
                    <span>Folder</span>
                    <div className="meta-folder-row">
                      <strong
                        className="path-text path-clickable"
                        title={`${game.path} · ${showInFileManager()}`}
                        onClick={() => void openInFileManager(game.path)}
                        role="button"
                        tabIndex={0}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            void openInFileManager(game.path);
                          }
                        }}
                      >
                        {game.path}
                      </strong>
                      <button
                        type="button"
                        className="meta-open-folder-btn"
                        onClick={() => void openInFileManager(game.path)}
                        title={showInFileManager()}
                        aria-label="Open game folder"
                      >
                        Open <IconExternalLink size={12} />
                      </button>
                    </div>
                  </li>
                </ul>
              </section>

              <section className="panel">
                <h3>Your rating</h3>
                <div
                  className="rating-stars"
                  role="radiogroup"
                  aria-label="Your rating"
                  onMouseLeave={() => setHoverRating(null)}
                >
                  {[1, 2, 3, 4, 5].map((star) => {
                    const isLit =
                      hoverRating !== null
                        ? hoverRating >= star
                        : game.rating != null && game.rating >= star;
                    return (
                      <span
                        key={star}
                        role="radio"
                        tabIndex={0}
                        aria-checked={game.rating === star}
                        className={`star${isLit ? ' active' : ''}`}
                        onMouseEnter={() => setHoverRating(star)}
                        onClick={() => void handleRating(star)}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter' || e.key === ' ') {
                            e.preventDefault();
                            void handleRating(star);
                          }
                        }}
                        aria-label={`${star} star${star === 1 ? '' : 's'}`}
                      >
                        <IconStar size={18} filled={isLit} />
                      </span>
                    );
                  })}
                </div>
                <div className="rating-caption-row">
                  <span className="rating-desc-text">
                    {hoverRating
                      ? RATING_LABELS[hoverRating]
                      : game.rating
                        ? RATING_LABELS[game.rating]
                        : 'Rate this title'}
                  </span>
                  {game.rating != null && (
                    <button
                      type="button"
                      className="rating-clear-btn"
                      onClick={() => void handleRating(null)}
                      title="Clear rating"
                    >
                      Clear
                    </button>
                  )}
                </div>
              </section>
            </div>
          </div>
        </div>
      </div>
      </div>

      <UpdateWizard
        isOpen={updateOpen}
        game={game}
        downloadUrl={releaseDownloadUrl}
        remoteVersion={pendingRemoteVersion}
        onClose={() => setUpdateOpen(false)}
        onComplete={async (g) => {
          setGame(normalizeGame(g));
          setInstalls((n) => n + 1);
          auditFiles(g.id);
          setUpdateAvailable(false);
          setPendingRemoteVersion(null);
          setPendingRemoteUrl(null);
          setUpdateCheckMsg('Install updated.');
          await refreshHistory(g.id);
          void fetchPendingUpdates();
          void safeInvoke<GalleryImage[]>('list_game_art', { gameId: g.id })
            .then((imgs) => setArtCount((imgs || []).length))
            .catch(() => setArtCount(0));
          void safeInvoke<TrackItem[]>('list_game_music', { gameId: g.id })
            .then((tracks) => setMusicCount((tracks || []).length))
            .catch(() => setMusicCount(0));
        }}
      />

      <VndbMatchModal
        isOpen={vndbMatchModalOpen}
        games={[game]}
        onClose={() => setVndbMatchModalOpen(false)}
        onLinked={(updated) => {
          const g = normalizeGame(updated);
          setGame(g);
          setVndbQuery(g.title || '');
          setEditForm((f) => ({
            ...f,
            title: g.title || f.title,
            developer: g.developer || '',
            version: g.version || f.version,
            dev_status: g.dev_status ?? f.dev_status,
          }));
          useLibraryStore.setState((state) => ({
            games: state.games.map((x) => (x.id === g.id ? g : x)),
          }));
        }}
      />

      <ModalDialog
        isOpen={confirmDelete}
        title={`Remove “${game.title}”?`}
        busy={deleting}
        onClose={() => setConfirmDelete(false)}
      >
        <div className="delete-mode-options" role="radiogroup" aria-label="What to remove">
          <label className={`delete-mode-option ${deleteMode === 'game' ? 'selected' : ''}`}>
            <input
              type="radio"
              name="deleteMode"
              data-autofocus={deleteMode === 'game' || undefined}
              checked={deleteMode === 'game'}
              onChange={() => setDeleteMode('game')}
              disabled={deleting}
            />
            <span>
              <strong>Remove title</strong>
              <small>
                Removes the library entry and cover. Keeps game files, saves, backups, sandbox data and any private copy.
              </small>
            </span>
          </label>
          <label className={`delete-mode-option ${deleteMode === 'all' ? 'selected' : ''}`}>
            <input
              type="radio"
              name="deleteMode"
              checked={deleteMode === 'all'}
              onChange={() => setDeleteMode('all')}
              disabled={deleting}
            />
            <span>
              <strong>Remove title and all data</strong>
              <small>
                Also deletes verified managed installs, saves, backups, sandbox data and any private copy. Linked or unverified installs stay on disk. Can’t be undone.
              </small>
            </span>
          </label>
        </div>
        <div className="delete-confirm-actions">
          <button
            type="button"
            className="btn-secondary"
            onClick={() => setConfirmDelete(false)}
            disabled={deleting}
          >
            Cancel
          </button>
          <button type="button" className="btn-danger" onClick={() => void handleDelete()} disabled={deleting}>
            {deleting ? 'Removing…' : deleteMode === 'all' ? 'Delete everything' : 'Remove title'}
          </button>
        </div>
      </ModalDialog>

      <ModalDialog
        isOpen={showSandboxConfirmModal}
        title="Turn off the sandbox?"
        busy={optBusy}
        onClose={() => setShowSandboxConfirmModal(false)}
      >
        <p className="wizard-hint" style={{ lineHeight: '1.5' }}>
          This game will be able to read, change and delete anything you can, including documents and passwords, and to use the internet. Turn it off only if you trust where the game came from.
        </p>
        <p className="wizard-hint" style={{ marginTop: '8px', lineHeight: '1.5' }}>
          Saves will go to your computer’s standard game folders. VNCove copies your existing {game.engine === 'renpy' ? 'save slots' : 'ones'} over.
        </p>
        {game.engine === 'renpy' && (
          <p className="wizard-hint" style={{ marginTop: '8px', lineHeight: '1.5' }}>
            Gallery unlocks, seen text, endings and preferences stay in the sandbox. To get them back, turn it on again.
          </p>
        )}
        <div className="modal-actions" style={{ marginTop: '20px', display: 'flex', gap: '8px', justifyContent: 'flex-end' }}>
          <button
            type="button"
            className="cancel-btn"
            data-autofocus
            onClick={() => setShowSandboxConfirmModal(false)}
            disabled={optBusy}
          >
            Cancel
          </button>
          <button
            type="button"
            className="submit-btn"
            onClick={() => void confirmSwitchToSystemSaves()}
            disabled={optBusy}
          >
            Turn off sandbox
          </button>
        </div>
      </ModalDialog>

    </div>
  );
}

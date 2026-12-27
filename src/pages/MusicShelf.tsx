import { useVisitReveal } from '../components/Spoilers';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router-dom';
import {
  IconChevronLeft,
  IconFolder,
  IconMusic,
  IconPause,
  IconPlay,
  IconRefresh,
  IconRepeat,
  IconShuffle,
  IconSkipBack,
  IconSkipForward,
  IconTrash,
  IconVolume,
  IconVolumeX,
} from '../components/Icons';
import { safeInvoke } from '../hooks/useTauri';
import { useLibraryStore } from '../stores/libraryStore';
import { Game, TrackItem } from '../types';
import { capsForEngine } from '../utils/engine';
import { formatError, toAssetUrl } from '../utils/paths';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import './MusicShelf.css';

type MusicCategoryId = 'all' | 'bgm' | 'vocal' | 'sfx' | 'voice' | 'other';

const CATEGORY_BADGES: Record<string, string> = {
  bgm: 'Music',
  vocal: 'Song',
  sfx: 'Sound',
  voice: 'Voice',
  other: 'Other',
};

const MUSIC_CATEGORIES: { id: MusicCategoryId; label: string }[] = [
  { id: 'all', label: 'All tracks' },
  { id: 'bgm', label: 'Background music' },
  { id: 'vocal', label: 'Songs and themes' },
  { id: 'sfx', label: 'Sound effects' },
  { id: 'voice', label: 'Voice clips' },
  { id: 'other', label: 'Other audio' },
];

const PLAYER_PREFS_KEY = 'vncove.music.player';

interface PlayerPrefs {
  volume: number;
  muted: boolean;
  repeat: RepeatMode;
  shuffle: boolean;
}

function loadPlayerPrefs(): PlayerPrefs {
  const fallback: PlayerPrefs = { volume: 0.8, muted: false, repeat: 'all', shuffle: false };
  try {
    const raw = JSON.parse(localStorage.getItem(PLAYER_PREFS_KEY) || 'null');
    if (!raw || typeof raw !== 'object') return fallback;
    return {
      volume: typeof raw.volume === 'number' ? Math.min(1, Math.max(0, raw.volume)) : fallback.volume,
      muted: Boolean(raw.muted),
      repeat: raw.repeat === 'off' || raw.repeat === 'one' ? raw.repeat : 'all',
      shuffle: Boolean(raw.shuffle),
    };
  } catch {
    return fallback;
  }
}

/** Typing targets and controls that already handle Space / arrow keys themselves. */
function isInteractiveTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) return false;
  return (
    target.isContentEditable ||
    ['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON', 'A'].includes(target.tagName)
  );
}

function formatTime(seconds: number): string {
  if (!Number.isFinite(seconds) || seconds < 0) return '0:00';
  const m = Math.floor(seconds / 60);
  const s = Math.floor(seconds % 60);
  return `${m}:${s.toString().padStart(2, '0')}`;
}

function formatBytes(bytes: number): string {
  if (bytes <= 0) return '0 B';
  if (bytes < 1024 * 1024) {
    return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }
  if (bytes < 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

type NavKey =
  | { kind: 'category'; id: MusicCategoryId }
  | { kind: 'folder'; path: string };

type RepeatMode = 'off' | 'all' | 'one';

export function MusicShelf() {
  const { id: gameId } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const updateGame = useLibraryStore((s) => s.updateGame);

  const [searchParams] = useSearchParams();
  const [game, setGame] = useState<Game | null>(null);
  const [showMusic, musicToggle] = useVisitReveal('music', gameId, () => {
    setQuery('');
    setNav({ kind: 'category', id: 'all' });
  });
  const [originalTracks, setTracks] = useState<TrackItem[]>([]);
  const tracks = useMemo(() => showMusic ? originalTracks : originalTracks.map((track, index) => ({
    ...track, title: `Track ${index + 1}`, name: '', folder: '',
  })), [originalTracks, showMusic]);
  const [loading, setLoading] = useState(true);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [query, setQuery] = useState(() => showMusic ? searchParams.get('q') || '' : '');
  const [includeVoice, setIncludeVoice] = useState(false);

  // Audio Playback State (Option A: Page-Scoped)
  const audioRef = useRef<HTMLAudioElement | null>(null);
  const [playingTrack, setCurrentTrack] = useState<TrackItem | null>(null);
  const currentTrack = tracks.find(track => track.path === playingTrack?.path) ?? null;
  const [isPlaying, setIsPlaying] = useState(false);
  const [currentTime, setCurrentTime] = useState(0);
  const [duration, setDuration] = useState(0);
  const initialPrefs = useMemo(loadPlayerPrefs, []);
  const [volume, setVolume] = useState(initialPrefs.volume);
  const [isMuted, setIsMuted] = useState(initialPrefs.muted);
  const [repeatMode, setRepeatMode] = useState<RepeatMode>(initialPrefs.repeat);
  const [isShuffle, setIsShuffle] = useState(initialPrefs.shuffle);
  const [unplayable, setUnplayable] = useState<Set<string>>(() => new Set());

  // The play queue is the list as it was when the reader pressed play, so browsing other
  // categories or typing in search doesn't change what comes next.
  const queueRef = useRef<TrackItem[]>([]);
  const historyRef = useRef<TrackItem[]>([]);
  const currentTrackRef = useRef<TrackItem | null>(null);
  const failStreakRef = useRef(0);
  const playNextRef = useRef<(auto?: boolean) => void>(() => {});

  const [nav, setNav] = useState<NavKey>(() => {
    const cat = searchParams.get('cat') as MusicCategoryId | null;
    if (cat && MUSIC_CATEGORIES.some((c) => c.id === cat)) {
      return { kind: 'category', id: cat };
    }
    const folder = searchParams.get('folder');
    if (showMusic && folder) {
      return { kind: 'folder', path: folder };
    }
    return { kind: 'category', id: 'all' };
  });

  const backToGame = () => {
    if (gameId) navigate(`/game/${gameId}`);
    else navigate('/');
  };

  // 1. Initial Load of Game & Tracks
  const load = useCallback(async () => {
    if (!gameId) return;
    setLoading(true);
    setError(null);
    try {
      const g = await safeInvoke<Game>('get_game', { id: gameId });
      setGame(g);
      const list = (await safeInvoke<TrackItem[]>('list_game_music', { gameId })) || [];
      setTracks(list);
      // Re-extracting should keep voice clips if the shelf already has them.
      if (list.some((t) => t.category === 'voice')) setIncludeVoice(true);
    } catch (e) {
      setError(formatError(e));
    } finally {
      setLoading(false);
    }
  }, [gameId]);

  useEffect(() => {
    void load();
  }, [load]);

  // 2. Audio Engine Setup & Teardown (Lifecycle cleanup stops audio on unmount)
  useEffect(() => {
    const audio = new Audio();
    audioRef.current = audio;
    audio.volume = volume;

    const handleTimeUpdate = () => setCurrentTime(audio.currentTime);
    // Some streams report Infinity/NaN until fully parsed; never feed that to the scrubber.
    const handleDuration = () => setDuration(Number.isFinite(audio.duration) ? audio.duration : 0);
    const handlePlay = () => setIsPlaying(true);
    const handlePause = () => setIsPlaying(false);
    const handlePlaying = () => {
      failStreakRef.current = 0;
    };
    const handleError = () => {
      const failed = currentTrackRef.current;
      if (!failed || !audio.getAttribute('src')) return;
      setIsPlaying(false);
      setUnplayable((prev) => new Set(prev).add(failed.path));
      failStreakRef.current += 1;
      // Skip ahead, but stop if the whole queue turns out to be unplayable.
      if (failStreakRef.current <= 1) {
        showToast(`Can’t play this track: the file is missing or its ${failed.format.toUpperCase()} audio isn’t supported here. Skipping.`, 'error');
      }
      if (failStreakRef.current < Math.max(1, queueRef.current.length)) {
        playNextRef.current(true);
      }
    };

    audio.addEventListener('timeupdate', handleTimeUpdate);
    audio.addEventListener('loadedmetadata', handleDuration);
    audio.addEventListener('durationchange', handleDuration);
    audio.addEventListener('play', handlePlay);
    audio.addEventListener('pause', handlePause);
    audio.addEventListener('playing', handlePlaying);
    audio.addEventListener('error', handleError);

    return () => {
      // Option A Guarantee: Stop playback cleanly when leaving the page
      audio.pause();
      audio.removeAttribute('src');
      audio.load();
      audio.removeEventListener('timeupdate', handleTimeUpdate);
      audio.removeEventListener('loadedmetadata', handleDuration);
      audio.removeEventListener('durationchange', handleDuration);
      audio.removeEventListener('play', handlePlay);
      audio.removeEventListener('pause', handlePause);
      audio.removeEventListener('playing', handlePlaying);
      audio.removeEventListener('error', handleError);
      audioRef.current = null;
    };
  }, []);

  // Sync volume & mute changes
  useEffect(() => {
    if (!audioRef.current) return;
    audioRef.current.volume = isMuted ? 0 : volume;
  }, [volume, isMuted]);

  // Remember player settings between visits.
  useEffect(() => {
    try {
      localStorage.setItem(
        PLAYER_PREFS_KEY,
        JSON.stringify({ volume, muted: isMuted, repeat: repeatMode, shuffle: isShuffle })
      );
    } catch {
      /* storage unavailable */
    }
  }, [volume, isMuted, repeatMode, isShuffle]);

  // 3. Category & Folder Grouping
  const categoryCounts = useMemo(() => {
    const map = new Map<MusicCategoryId, number>();
    for (const c of MUSIC_CATEGORIES) map.set(c.id, 0);
    map.set('all', tracks.length);
    for (const t of tracks) {
      const cat = (t.category as MusicCategoryId) || 'other';
      if (map.has(cat)) {
        map.set(cat, (map.get(cat) || 0) + 1);
      } else {
        map.set('other', (map.get('other') || 0) + 1);
      }
    }
    return map;
  }, [tracks]);

  const folders = useMemo(() => {
    const counts = new Map<string, number>();
    for (const t of tracks) {
      const f = t.folder || '';
      counts.set(f, (counts.get(f) || 0) + 1);
    }
    return Array.from(counts.entries())
      .map(([path, count]) => ({ path, count }))
      .sort((a, b) => {
        if (!a.path) return -1;
        if (!b.path) return 1;
        return a.path.localeCompare(b.path);
      });
  }, [tracks]);

  // 4. Filtered Tracks
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    return tracks.filter((t) => {
      if (nav.kind === 'category' && nav.id !== 'all') {
        const cat = (t.category || 'other').toLowerCase();
        if (cat !== nav.id) return false;
      } else if (showMusic && nav.kind === 'folder') {
        if ((t.folder || '') !== nav.path) return false;
      }
      if (q) {
        const haystack = `${t.title} ${t.name} ${t.folder} ${t.format}`.toLowerCase();
        if (!haystack.includes(q)) return false;
      }
      return true;
    });
  }, [tracks, nav, query, showMusic]);

  // 5. Track Playback Controls
  const startTrack = useCallback((track: TrackItem) => {
    const audio = audioRef.current;
    if (!audio) return;
    const assetUrl = toAssetUrl(track.path);
    if (!assetUrl) return;

    currentTrackRef.current = track;
    setCurrentTrack(track);
    setCurrentTime(0);
    setDuration(0);

    audio.src = assetUrl;
    audio.currentTime = 0;
    audio.play().catch((err) => {
      // Autoplay refusals land here; decode failures are handled by the 'error' listener.
      console.warn('Playback did not start:', err);
      setIsPlaying(false);
    });
  }, []);

  /** Play a track the reader picked from the visible list; that list becomes the queue. */
  const playFromList = useCallback(
    (track: TrackItem) => {
      queueRef.current = filtered;
      if (currentTrackRef.current) historyRef.current.push(currentTrackRef.current);
      failStreakRef.current = 0;
      startTrack(track);
    },
    [filtered, startTrack]
  );

  const stopPlayback = useCallback(() => {
    const audio = audioRef.current;
    if (audio) {
      audio.pause();
      audio.removeAttribute('src');
      audio.load();
    }
    currentTrackRef.current = null;
    queueRef.current = [];
    historyRef.current = [];
    setCurrentTrack(null);
    setIsPlaying(false);
    setCurrentTime(0);
    setDuration(0);
  }, []);

  const togglePlayPause = useCallback(() => {
    const audio = audioRef.current;
    if (!audio) return;

    if (!currentTrackRef.current) {
      if (filtered.length > 0) playFromList(filtered[0]);
      return;
    }

    if (audio.paused) {
      audio.play().catch(console.warn);
    } else {
      audio.pause();
    }
  }, [filtered, playFromList]);

  /** `auto` = the track ended or failed on its own (honours repeat-off at the end of the queue). */
  const playNext = useCallback(
    (auto = false) => {
      const queue = queueRef.current.length ? queueRef.current : filtered;
      if (!queue.length) return;
      const current = currentTrackRef.current;
      if (queueRef.current.length === 0) queueRef.current = queue;

      let next: TrackItem | undefined;
      if (isShuffle) {
        const others = queue.filter((t) => t.path !== current?.path);
        const pool = others.length ? others : queue;
        next = pool[Math.floor(Math.random() * pool.length)];
      } else {
        const idx = current ? queue.findIndex((t) => t.path === current.path) : -1;
        if (idx < queue.length - 1) next = queue[idx + 1];
        else if (repeatMode !== 'off' || !auto) next = queue[0];
      }
      if (!next) return;
      if (current) historyRef.current.push(current);
      if (historyRef.current.length > 200) historyRef.current.shift();
      startTrack(next);
    },
    [filtered, isShuffle, repeatMode, startTrack]
  );

  useEffect(() => {
    playNextRef.current = playNext;
  }, [playNext]);

  const playPrev = useCallback(() => {
    const audio = audioRef.current;
    if (audio && audio.currentTime > 3) {
      audio.currentTime = 0;
      return;
    }
    // Retrace what was actually heard (matters with shuffle on).
    const previous = historyRef.current.pop();
    if (previous) {
      startTrack(previous);
      return;
    }
    const queue = queueRef.current.length ? queueRef.current : filtered;
    if (!queue.length) return;
    const current = currentTrackRef.current;
    const idx = current ? queue.findIndex((t) => t.path === current.path) : -1;
    startTrack(queue[idx > 0 ? idx - 1 : queue.length - 1]);
  }, [filtered, startTrack]);

  // Auto-advance when track ends
  useEffect(() => {
    const audio = audioRef.current;
    if (!audio) return;

    const handleEnded = () => {
      if (repeatMode === 'one') {
        audio.currentTime = 0;
        audio.play().catch(console.warn);
      } else {
        playNext(true);
      }
    };

    audio.addEventListener('ended', handleEnded);
    return () => audio.removeEventListener('ended', handleEnded);
  }, [repeatMode, playNext]);

  const seekBy = useCallback((delta: number) => {
    const audio = audioRef.current;
    if (!audio || !currentTrackRef.current) return;
    const max = Number.isFinite(audio.duration) ? audio.duration : audio.currentTime + delta;
    const next = Math.min(Math.max(0, audio.currentTime + delta), Math.max(0, max));
    audio.currentTime = next;
    setCurrentTime(next);
  }, []);

  // Keyboard: Space play/pause · ←/→ seek 5s · Shift+←/→ previous/next · M mute
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.metaKey || e.ctrlKey || e.altKey || isInteractiveTarget(e.target)) return;
      if (e.key === ' ') {
        e.preventDefault();
        togglePlayPause();
      } else if (e.key === 'ArrowRight' && currentTrackRef.current) {
        e.preventDefault();
        if (e.shiftKey) playNext();
        else seekBy(5);
      } else if (e.key === 'ArrowLeft' && currentTrackRef.current) {
        e.preventDefault();
        if (e.shiftKey) playPrev();
        else seekBy(-5);
      } else if (e.key === 'm' || e.key === 'M') {
        setIsMuted((prev) => !prev);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [togglePlayPause, playNext, playPrev, seekBy]);

  // Hardware media keys / OS "Now Playing"
  useEffect(() => {
    if (typeof navigator === 'undefined' || !('mediaSession' in navigator)) return;
    const ms = navigator.mediaSession;
    if (currentTrack && typeof MediaMetadata !== 'undefined') {
      ms.metadata = new MediaMetadata({
        title: currentTrack.title,
        artist: game?.title || '',
        album: game?.title ? `${game.title} (Soundtrack)` : 'Soundtrack',
      });
    }
    const set = (action: MediaSessionAction, handler: (() => void) | null) => {
      try {
        ms.setActionHandler(action, handler);
      } catch {
        /* action not supported on this platform */
      }
    };
    set('play', () => void audioRef.current?.play().catch(console.warn));
    set('pause', () => audioRef.current?.pause());
    set('nexttrack', () => playNext());
    set('previoustrack', () => playPrev());
    return () => {
      (['play', 'pause', 'nexttrack', 'previoustrack'] as MediaSessionAction[]).forEach((a) => set(a, null));
    };
  }, [currentTrack, game?.title, playNext, playPrev]);

  const handleSeek = (e: React.ChangeEvent<HTMLInputElement>) => {
    const val = parseFloat(e.target.value);
    const audio = audioRef.current;
    if (!audio) return;
    audio.currentTime = val;
    setCurrentTime(val);
  };

  // 6. Extraction Action
  const handleExtract = async () => {
    if (!gameId) return;
    setBusy(true);
    setError(null);
    // Extraction replaces the files on disk, so nothing may be playing from them.
    stopPlayback();
    try {
      const list = await safeInvoke<TrackItem[]>('extract_game_music', {
        gameId,
        includeVoice,
      });
      setTracks(list || []);
      setUnplayable(new Set());
      if (game && !game.auto_extract_music) {
        // Keep the shelf current when the game updates (can be turned off in game options).
        await updateGame({ id: gameId, auto_extract_music: true }).catch(() => undefined);
        setGame((g) => (g ? { ...g, auto_extract_music: true } : g));
      }
      showToast(
        list?.length ? `Music shelf ready · ${list.length} ${list.length === 1 ? 'track' : 'tracks'}` : 'No music tracks found',
        list?.length ? 'success' : 'info'
      );
      setNav({ kind: 'category', id: 'all' });
    } catch (e) {
      const msg = formatError(e);
      setError(msg);
      showToast(showMusic ? msg : 'Could not extract music.', 'error');
    } finally {
      setBusy(false);
    }
  };

  // 7. Reveal in File Manager (Finder / Explorer)
  const handleRevealFolder = async () => {
    if (!gameId) return;
    try {
      await safeInvoke('open_game_music_folder', { gameId });
    } catch (e) {
      showToast(showMusic ? formatError(e) : 'Music operation failed.', 'error');
    }
  };

  const handleRevealTrack = async (track: TrackItem) => {
    try {
      await safeInvoke('reveal_art_in_file_manager', { filePath: track.path });
    } catch (e) {
      showToast(showMusic ? formatError(e) : 'Music operation failed.', 'error');
    }
  };

  const totalBytes = useMemo(() => tracks.reduce((sum, t) => sum + (t.size_bytes || 0), 0), [tracks]);

  // 8. Remove the extracted copies (the game's own files are untouched)
  const handleClearShelf = async () => {
    if (!gameId) return;
    const ok = await confirmAction(
      `Remove ${tracks.length} extracted ${tracks.length === 1 ? 'track' : 'tracks'} (${formatBytes(totalBytes)}) from the Music Shelf?\n\nThe game itself isn’t changed, and you can extract them again any time.`,
      { title: 'Clear Music Shelf', kind: 'warning', okLabel: 'Remove', cancelLabel: 'Cancel' }
    );
    if (!ok) return;
    stopPlayback();
    try {
      await safeInvoke('clear_game_music', { gameId });
      setTracks([]);
      setUnplayable(new Set());
      setNav({ kind: 'category', id: 'all' });
      if (game?.auto_extract_music) {
        // Otherwise the next update would quietly bring it all back.
        await updateGame({ id: gameId, auto_extract_music: false }).catch(() => undefined);
        setGame((g) => (g ? { ...g, auto_extract_music: false } : g));
      }
      showToast('Extracted music removed', 'success');
    } catch (e) {
      showToast(showMusic ? formatError(e) : 'Music operation failed.', 'error');
    }
  };

  const supported = !game || capsForEngine(game.engine).music_extractor !== false;

  const title = useMemo(() => {
    if (nav.kind === 'category') {
      return MUSIC_CATEGORIES.find((c) => c.id === nav.id)?.label || 'All tracks';
    }
    return nav.path || 'Main folder';
  }, [nav]);

  const shelf = (
    <div className="musics-page">
      <header className="musics-head">
        <button type="button" className="btn-outline musics-back" onClick={backToGame}>
          <IconChevronLeft size={14} /> Back to game
        </button>

        <div className="musics-title-block">
          <p className="musics-kicker">Music Shelf</p>
          <h1>{game?.title || 'Music'}</h1>
          <p className="musics-lede">Songs, background music and sound effects from this game’s files.</p>
        </div>

        <div className="musics-head-actions">
          {musicToggle}
          {tracks.length > 0 && (
            <>
              <button
                type="button"
                className="btn-outline"
                disabled={!showMusic}
                onClick={handleRevealFolder}
                title="Open the extracted soundtrack folder"
              >
                <IconFolder size={15} />
                <span>Open folder</span>
              </button>
              <button
                type="button"
                className="btn-outline"
                onClick={() => void handleClearShelf()}
                disabled={busy}
                title={`Free ${formatBytes(totalBytes)} by removing the extracted copies`}
              >
                <IconTrash size={15} />
                <span>Remove</span>
              </button>
              <button
                type="button"
                className="btn-outline"
                onClick={handleExtract}
                disabled={busy}
                title="Read the game files again and rebuild this shelf"
              >
                <IconRefresh size={15} />
                <span>{busy ? 'Extracting…' : 'Re-extract'}</span>
              </button>
              <label
                className="musics-check"
                title="Also pull character voice lines out of the game the next time you re-extract"
              >
                <input
                  type="checkbox"
                  checked={includeVoice}
                  onChange={(e) => setIncludeVoice(e.target.checked)}
                  disabled={busy}
                />
                <span>Include voice clips</span>
              </label>
            </>
          )}
        </div>
      </header>

      {error && (
        <div className="musics-alert" role="alert">
          <p>{showMusic ? error : 'Could not load music. Reveal track names to see file details.'}</p>
        </div>
      )}

      {loading ? (
        <div className="musics-loading">
          <p>Scanning music archives…</p>
        </div>
      ) : tracks.length === 0 && !supported ? (
        <div className="musics-empty">
          <h2>Music extraction isn’t available for this engine yet</h2>
          <p>
            For now VNCove can only take music out of Ren’Py games.
          </p>
        </div>
      ) : tracks.length === 0 ? (
        <div className="musics-empty">
          <h2>No music extracted yet</h2>
          <p>
            Copy the songs and background music out of the game’s archives so you can play them here.
          </p>
          <div style={{ display: 'flex', gap: 12, alignItems: 'center', marginTop: 8 }}>
            <label className="musics-check">
              <input
                type="checkbox"
                checked={includeVoice}
                onChange={(e) => setIncludeVoice(e.target.checked)}
              />
              <span>Include voice clips</span>
            </label>
          </div>
          <button
            type="button"
            className="btn-primary"
            onClick={handleExtract}
            disabled={busy}
            style={{ marginTop: 12 }}
          >
            <IconMusic size={16} />
            <span>{busy ? 'Extracting…' : 'Extract music'}</span>
          </button>
          {busy && (
            <p className="musics-busy-note" role="status">
              Reading the game’s archives. Large soundtracks can take a minute.
            </p>
          )}
        </div>
      ) : (
        <div className="musics-layout">
          <aside className="musics-nav" aria-label="Soundtrack groups">
            <section>
              <h3>Categories</h3>
              <ul>
                {MUSIC_CATEGORIES.map((c) => {
                  const count = categoryCounts.get(c.id) ?? 0;
                  const active = nav.kind === 'category' && nav.id === c.id;
                  if (count === 0 && c.id !== 'all' && !active) return null;
                  return (
                    <li key={c.id}>
                      <button
                        type="button"
                        className={active ? 'is-active' : undefined}
                        aria-current={active ? 'true' : undefined}
                        onClick={() => setNav({ kind: 'category', id: c.id })}
                      >
                        <span>{c.label}</span>
                        <span className="musics-count">{count}</span>
                      </button>
                    </li>
                  );
                })}
              </ul>
            </section>

            {showMusic && folders.length > 0 && (
              <section>
                <h3>Folders</h3>
                <ul className="musics-folder-list">
                  {folders.map((f) => {
                    const active = nav.kind === 'folder' && nav.path === f.path;
                    const label = f.path || 'Main folder';
                    return (
                      <li key={f.path || '__root'}>
                        <button
                          type="button"
                          className={active ? 'is-active' : undefined}
                          title={label}
                          onClick={() => setNav({ kind: 'folder', path: f.path })}
                        >
                          <span className="musics-folder-name">{label}</span>
                          <span className="musics-count">{f.count}</span>
                        </button>
                      </li>
                    );
                  })}
                </ul>
              </section>
            )}
          </aside>

          <section className="musics-main">
            <div className="musics-toolbar">
              <div className="musics-toolbar-meta">
                <h2>{title}</h2>
                <p>
                  {filtered.length === tracks.length
                    ? `${filtered.length} ${filtered.length === 1 ? 'track' : 'tracks'} · ${formatBytes(totalBytes)}`
                    : `${filtered.length} of ${tracks.length} ${tracks.length === 1 ? 'track' : 'tracks'}`}
                </p>
              </div>

              <div className="musics-toolbar-controls">
                <label className="musics-search">
                  <span className="sr-only">Search</span>
                  <input
                    type="search"
                    placeholder={showMusic ? "Search tracks…" : "Search by number or format…"}
                    value={query}
                    onChange={(e) => setQuery(e.target.value)}
                  />
                </label>
              </div>
            </div>

            {filtered.length === 0 ? (
              <div className="musics-empty-notice" style={{ padding: '24px 8px', color: 'var(--ink-soft)' }}>
                <p>{query.trim() ? `No tracks match “${query.trim()}” here.` : 'No tracks in this group.'}</p>
                {(query.trim() || nav.kind !== 'category' || nav.id !== 'all') && (
                  <button
                    type="button"
                    className="btn-ghost"
                    onClick={() => {
                      setQuery('');
                      setNav({ kind: 'category', id: 'all' });
                    }}
                  >
                    Show all tracks
                  </button>
                )}
              </div>
            ) : (
              <div className="musics-table-wrap">
                <div className="musics-track-list" role="list">
                  {filtered.map((track) => {
                    const isCur = currentTrack?.path === track.path;
                    const isCurPlaying = isCur && isPlaying;
                    const cantPlay = unplayable.has(track.path);
                    const activate = () => {
                      if (isCur) togglePlayPause();
                      else playFromList(track);
                    };
                    return (
                      <div
                        key={track.path}
                        className={`musics-track-row${isCur ? ' is-current' : ''}${cantPlay ? ' is-unplayable' : ''}`}
                        onClick={activate}
                        role="listitem"
                        title={cantPlay ? 'This file couldn’t be played here' : undefined}
                      >
                        <div className="musics-track-num">
                          <button
                            type="button"
                            className={`musics-play-trigger${isCurPlaying ? ' is-playing' : ''}`}
                            aria-label={`${isCurPlaying ? 'Pause' : 'Play'} ${track.title}`}
                            onClick={(e) => {
                              e.stopPropagation();
                              activate();
                            }}
                          >
                            {isCurPlaying ? (
                              <span className="musics-eq" aria-hidden>
                                <span className="musics-eq-bar" />
                                <span className="musics-eq-bar" />
                                <span className="musics-eq-bar" />
                              </span>
                            ) : (
                              <IconPlay size={11} />
                            )}
                          </button>
                        </div>

                        <div className="musics-track-info">
                          <span className="musics-track-title">{track.title}</span>
                          <div className="musics-track-sub">
                            <span className="musics-track-filename">{track.name}</span>
                            {track.folder ? <span>· {track.folder}</span> : null}
                          </div>
                        </div>

                        <span className={`musics-badge-cat musics-cat-${track.category || 'other'}`}>
                          {CATEGORY_BADGES[track.category || 'other'] ?? track.category}
                        </span>

                        <span className="musics-badge-format">{track.format}</span>

                        <span className="musics-track-size">{formatBytes(track.size_bytes)}</span>

                        <button
                          type="button"
                          className="musics-row-action"
                          disabled={!showMusic}
                          aria-label={`Show ${track.title} in folder`}
                          title="Show file in folder"
                          onClick={(e) => {
                            e.stopPropagation();
                            void handleRevealTrack(track);
                          }}
                        >
                          <IconFolder size={13} />
                        </button>
                      </div>
                    );
                  })}
                </div>
              </div>
            )}
          </section>
        </div>
      )}

    </div>
  );

  return (
    <div className="musics-shell">
      {shelf}
      {currentTrack && (
        <aside className="musics-dock" aria-label="Soundtrack player">
          <div className="musics-dock-info">
            <div className={`musics-dock-disc${isPlaying ? ' is-spinning' : ''}`}>
              <IconMusic size={16} style={{ color: 'var(--accent-contrast, #fff)' }} />
            </div>
            <div className="musics-dock-meta">
              <div className="musics-dock-title" title={currentTrack.title}>
                {currentTrack.title}
              </div>
              <div className="musics-dock-game">
                {MUSIC_CATEGORIES.find((c) => c.id === currentTrack.category)?.label || 'Audio'}
                {game?.title ? ` · ${game.title}` : ''}
              </div>
            </div>
          </div>

          <div className="musics-dock-center">
            <div className="musics-dock-buttons">
              <button
                type="button"
                className="musics-btn-round"
                onClick={playPrev}
                aria-label="Previous track"
              >
                <IconSkipBack size={15} />
              </button>

              <button
                type="button"
                className="musics-btn-play"
                onClick={togglePlayPause}
                aria-label={isPlaying ? 'Pause' : 'Play'}
              >
                {isPlaying ? <IconPause size={18} /> : <IconPlay size={18} />}
              </button>

              <button
                type="button"
                className="musics-btn-round"
                onClick={() => playNext()}
                aria-label="Next track"
              >
                <IconSkipForward size={15} />
              </button>
            </div>

            <div className="musics-dock-scrubber">
              <span className="musics-time">{formatTime(currentTime)}</span>
              <input
                type="range"
                className="musics-slider"
                min={0}
                max={duration || 1}
                step={0.1}
                value={duration ? Math.min(currentTime, duration) : 0}
                onChange={handleSeek}
                disabled={!duration}
                aria-label="Seek track position"
                aria-valuetext={`${formatTime(currentTime)} of ${formatTime(duration)}`}
              />
              <span className="musics-time is-end">{formatTime(duration)}</span>
            </div>
          </div>

          <div className="musics-dock-right">
            <button
              type="button"
              className={`musics-btn-toggle${repeatMode !== 'off' ? ' is-active' : ''}`}
              title={repeatMode === 'off' ? 'Repeat: off' : repeatMode === 'all' ? 'Repeat: whole list' : 'Repeat: this track'}
              onClick={() => {
                setRepeatMode((prev) => (prev === 'off' ? 'all' : prev === 'all' ? 'one' : 'off'));
              }}
              aria-label={`Repeat mode: ${repeatMode}`}
            >
              <IconRepeat size={16} />
              {repeatMode === 'one' && <span style={{ fontSize: 9, marginLeft: 2, fontWeight: 700 }}>1</span>}
            </button>

            <button
              type="button"
              className={`musics-btn-toggle${isShuffle ? ' is-active' : ''}`}
              title={`Shuffle: ${isShuffle ? 'On' : 'Off'}`}
              onClick={() => setIsShuffle((prev) => !prev)}
              aria-label={`Shuffle: ${isShuffle ? 'On' : 'Off'}`}
            >
              <IconShuffle size={16} />
            </button>

            <div className="musics-volume-wrap">
              <button
                type="button"
                className="musics-btn-toggle"
                onClick={() => setIsMuted((prev) => !prev)}
                aria-label={isMuted ? 'Unmute' : 'Mute'}
                title={isMuted ? 'Unmute (M)' : 'Mute (M)'}
              >
                {isMuted || volume === 0 ? <IconVolumeX size={16} /> : <IconVolume size={16} />}
              </button>
              <input
                type="range"
                className="musics-slider"
                min={0}
                max={1}
                step={0.01}
                value={isMuted ? 0 : volume}
                onChange={(e) => {
                  setVolume(parseFloat(e.target.value));
                  if (isMuted) setIsMuted(false);
                }}
                aria-label="Volume slider"
              />
            </div>
          </div>
        </aside>
      )}
    </div>
  );
}

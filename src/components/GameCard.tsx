import { useState, useCallback, useEffect, useMemo } from 'react';
import { Link, useNavigate } from 'react-router-dom';
import { Game, SavesListing } from '../types';
import { safeInvoke } from '../hooks/useTauri';
import { StatusBadge } from './StatusBadge';
import { DevStatusChip } from './DevStatusChip';
import { ContextMenu, ContextMenuItem } from './ContextMenu';
import { formatError } from '../utils/paths';
import { useCoverUrl } from '../utils/cover';
import { useLaunchStore } from '../stores/launchStore';
import { useLibraryStore } from '../stores/libraryStore';
import { useShelvesStore } from '../stores/shelvesStore';
import { useCollectionEditorStore } from '../stores/collectionEditorStore';
import { capsForEngine, engineLabel } from '../utils/engine';
import { showWorkChipOnCard } from '../utils/statusCopy';
import { formatPlayTime, formatLastPlayed } from '../utils/libraryFilter';
import { getTitlePalette } from '../utils/palette';
import { calculateReadingVelocity } from '../utils/readingVelocity';
import { latestPlayableSlot } from '../utils/saveSlots';
import { showToast } from '../utils/toast';
import { confirmAction } from '../utils/confirm';
import { CoverImage } from './CoverImage';
import { IconStar } from './Icons';
import './GameCard.css';

interface GameCardProps {
  game: Game;
  featured?: boolean;
  compact?: boolean;
  hasUpdate?: boolean;
}

export function GameCard({
  game,
  featured = false,
  compact = false,
  hasUpdate = false,
}: GameCardProps) {
  const coverFor = useCoverUrl();
  const navigate = useNavigate();
  const coverUrl = coverFor(game.cover_image);
  const openTitle = useLaunchStore((s) => s.openTitle);
  const deleteGame = useLibraryStore((s) => s.deleteGame);
  const lists = useShelvesStore((s) => s.lists);
  const addGamesToList = useShelvesStore((s) => s.addGamesToList);
  const removeGamesFromList = useShelvesStore((s) => s.removeGamesFromList);
  const openCreate = useCollectionEditorStore((s) => s.openCreate);
  const openAssign = useCollectionEditorStore((s) => s.openAssign);
  const phase = useLaunchStore((s) => s.phase);
  const overlayGameId = useLaunchStore((s) => s.game?.id);
  const launchingThis = phase !== 'idle' && overlayGameId === game.id;
  const isRunning = useLaunchStore((s) => Boolean(s.running[game.id]?.ready));
  const isLaunchingTracked = useLaunchStore((s) =>
    Boolean(s.running[game.id] && !s.running[game.id]?.ready)
  );
  const [downloading, setDownloading] = useState(false);
  const velocity = useMemo(
    () => calculateReadingVelocity(game),
    [game.status, game.play_time_secs, game.vndb_length, game.length_override_minutes, game.script_length_minutes, game.progress_offset_minutes]
  );
  const isMissingBuild = game?.missing_build === true;
  // Without an address, Open says how to add the game’s files.
  const canDownload = isMissingBuild && Boolean(game.itch_url);

  const [hasPlayableSave, setHasPlayableSave] = useState(false);
  useEffect(() => {
    setHasPlayableSave(false);
    if (!featured || isMissingBuild || !capsForEngine(game.engine).continue_supported) return;
    let cancelled = false;
    void safeInvoke<SavesListing>('get_saves', { gameId: game.id })
      .then((listing) => {
        if (!cancelled) setHasPlayableSave(Boolean(latestPlayableSlot(listing)));
      })
      .catch(() => {});
    return () => { cancelled = true; };
  }, [featured, game.id, game.engine, game.sandboxed, isMissingBuild, isRunning]);

  const handleDownload = async (e?: React.MouseEvent) => {
    e?.stopPropagation();
    e?.preventDefault();
    if (downloading) return;
    setDownloading(true);
    showToast(`Downloading ${game.title}…`, 'info');
    try {
      await safeInvoke<Game>('download_game_build', { gameId: game.id });
      showToast(`${game.title} is ready to open`, 'success');
      void useLibraryStore.getState().fetchGames();
    } catch (err) {
      showToast(formatError(err), 'error');
    } finally {
      setDownloading(false);
    }
  };

  const openLabel = isRunning
    ? 'Running'
    : canDownload
      ? downloading
        ? 'Downloading…'
        : 'Download'
      : launchingThis || isLaunchingTracked
        ? 'Opening…'
        : 'Open';

  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

  const handleLaunch = (e?: React.MouseEvent) => {
    e?.stopPropagation();
    e?.preventDefault();
    if (canDownload) {
      void handleDownload(e);
      return;
    }
    if (launchingThis && phase !== 'ready' && !isRunning) return;
    void openTitle(game);
  };

  const handleContinue = async (e?: React.MouseEvent) => {
    e?.stopPropagation();
    e?.preventDefault();
    if (launchingThis && phase !== 'ready' && !isRunning) return;
    try {
      const listing = await safeInvoke<SavesListing>('get_saves', { gameId: game.id });
      const slotId = latestPlayableSlot(listing);
      if (slotId) {
        void openTitle(game, { slot: slotId });
      } else {
        void openTitle(game);
      }
    } catch {
      void openTitle(game);
    }
  };

  const handleRemove = useCallback(async () => {
    const ok = await confirmAction(
      `Remove “${game.title}” from your library?\n\nRemoves the library entry and cover. Game files, saves and backups stay on disk.`,
      {
        title: 'Remove from library',
        kind: 'warning',
        okLabel: 'Remove',
        cancelLabel: 'Cancel',
      }
    );
    if (!ok) return;
    await deleteGame(game.id, 'game');
  }, [deleteGame, game.id, game.title]);

  const onContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    setMenu({ x: e.clientX, y: e.clientY });
  };

  const onCardKeyDown = (e: React.KeyboardEvent) => {
    if (e.key === ' ') {
      e.preventDefault();
      handleLaunch();
    }
  };

  const addToCollection = async (listId: string, name: string) => {
    try {
      await addGamesToList(listId, [game.id]);
      showToast(`Added to “${name}”`, 'success');
    } catch {
      showToast('Could not add to collection', 'error');
    }
  };

  const collectionItems: ContextMenuItem[] = [
    {
      id: 'col-manage',
      label: 'Collections…',
      onSelect: () => openAssign(game.id),
    },
    ...lists.slice(0, 6).map(
      (l): ContextMenuItem => ({
        id: `col-${l.id}`,
        label: l.name,
        checked: l.game_ids.includes(game.id),
        onSelect: () => {
          if (l.game_ids.includes(game.id)) {
            void removeGamesFromList(l.id, [game.id]).then(
              () => showToast(`Removed from “${l.name}”`, 'info'),
              () => showToast('Could not update collection', 'error')
            );
          } else {
            void addToCollection(l.id, l.name);
          }
        },
      })
    ),
    {
      id: 'col-new',
      label: 'New collection…',
      onSelect: () => openCreate([game.id]),
    },
  ];

  const menuItems: ContextMenuItem[] = [
    ...(canDownload
      ? [
          {
            id: 'dl-build',
            label: downloading ? 'Downloading…' : 'Download game',
            onSelect: () => {
              void handleDownload();
            },
          },
        ]
      : [
          {
            id: 'continue',
            label: 'Continue reading',
            onSelect: () => {
              void handleContinue();
            },
          },
          {
            id: 'open',
            label: 'Open main menu',
            onSelect: () => {
              void openTitle(game);
            },
          },
        ]),
    {
      id: 'details',
      label: 'View details',
      onSelect: () => navigate(`/game/${game.id}`),
    },
    {
      id: 'saves',
      label: 'Manage saves',
      onSelect: () => navigate(`/game/${game.id}/saves`),
    },
    ...collectionItems,
    {
      id: 'remove',
      label: 'Remove from library',
      danger: true,
      onSelect: () => {
        void handleRemove();
      },
    },
  ];

  const playLabel = formatPlayTime(game.play_time_secs);
  const initial = (game.title?.[0] || '?').toUpperCase();
  const titlePalette = getTitlePalette(game.title);
  const showWork = featured && showWorkChipOnCard(game.dev_status);

  const contextUi = menu ? (
    <ContextMenu x={menu.x} y={menu.y} items={menuItems} onClose={() => setMenu(null)} />
  ) : null;

  const openBtn = (
    <button
      type="button"
      className={`book-play${isRunning ? ' is-running' : ''}${compact ? '' : ' book-play-overlay'}`}
      onClick={handleLaunch}
      disabled={launchingThis && !isRunning}
      aria-label={`${openLabel} ${game.title}`}
    >
      {openLabel === 'Opening…' ? '…' : openLabel}
    </button>
  );

  if (compact) {
    return (
      <article className="book book-row" onContextMenu={onContextMenu}>
        <Link
          to={`/game/${game.id}`}
          className="book-row-main book-link"
          aria-label={`${game.title}, view details`}
          onKeyDown={onCardKeyDown}
        >
          <div className="book-spine-thumb">
            {coverUrl ? (
              <CoverImage src={coverUrl} />
            ) : (
              <div className={`book-glyph-thumb ${titlePalette}`} aria-hidden>
                {initial}
              </div>
            )}
          </div>
          <div className="book-row-body">
            <div className="book-row-top">
              <h3 className="book-title">{game.title}</h3>
              {game.rating != null && (
                <span className="book-rating">
                  <IconStar size={11} filled className="book-rating-star" />
                  {game.rating}
                </span>
              )}
              {game.developer && <span className="book-dev book-row-dev">{game.developer}</span>}
            </div>
            <div className="book-meta book-meta-cols">
              <StatusBadge status={game.status ?? 'unread'} />
              {isMissingBuild && (
                <span className="book-chip book-chip-missing-build">
                  <span className="book-chip-dot" aria-hidden />
                  No game files
                </span>
              )}
              {hasUpdate && (
                <span className="book-chip book-chip-update">
                  <span className="book-chip-dot" aria-hidden />
                  Update
                </span>
              )}
              <span className="book-engine">{engineLabel(game.engine)}</span>
              <span
                className={`book-row-progress${velocity.progressPct > 0 ? '' : ' is-empty'}`}
                title={velocity.progressPct > 0 ? velocity.formattedProgress : undefined}
                aria-hidden={velocity.progressPct <= 0}
              >
                <span className="book-row-progress-track">
                  <span
                    className={`book-row-progress-fill ${game.status === 'finished' ? 'is-finished' : ''}`}
                    style={{ width: `${Math.max(0, velocity.progressPct)}%` }}
                  />
                </span>
                <span className="book-row-progress-label">
                  {velocity.progressPct > 0 ? `${velocity.progressPct}%` : '0%'}
                </span>
              </span>
              <span className={`book-hours${playLabel === '—' ? ' is-empty' : ''}`}>
                {playLabel}
              </span>
              <span className="book-last">{formatLastPlayed(game.last_played)}</span>
            </div>
          </div>
        </Link>
        {openBtn}
        {contextUi}
      </article>
    );
  }

  if (featured) {
    const action = isRunning ? 'Running' : launchingThis ? 'Opening…' : hasPlayableSave ? 'Continue' : 'Open';
    return (
      <article className="book book-featured" onContextMenu={onContextMenu}>
        <div className="book-grid-body is-featured">
          <div className="book-cover">
            <Link
              to={`/game/${game.id}`}
              className="book-cover-hit"
              aria-label={`${game.title}, view details`}
              onKeyDown={onCardKeyDown}
            >
              {coverUrl ? (
                <CoverImage src={coverUrl} />
              ) : (
                <div className={`book-placeholder ${titlePalette}`} aria-hidden>
                  <div className="book-placeholder-inner">
                    <span className="book-glyph">{initial}</span>
                  </div>
                </div>
              )}
              <div className="book-shade" aria-hidden />
            </Link>
            {hasUpdate && (
              <div className="book-badges" aria-hidden>
                <span className="book-badge-update">Update</span>
              </div>
            )}
            {velocity.progressPct > 0 && (
              <div className="book-card-progress" title={velocity.formattedProgress}>
                <div
                  className={`book-card-progress-bar ${game.status === 'finished' ? 'is-finished' : ''}`}
                  style={{ width: `${velocity.progressPct}%` }}
                />
              </div>
            )}
          </div>
          <div className="book-info book-info-text">
            <div className="book-link" onClick={() => navigate(`/game/${game.id}`)}>
              <h3 className="book-title">{game.title}</h3>
            </div>
            <div className="book-meta">
              <StatusBadge status={game.status ?? 'unread'} />
              {showWork && <DevStatusChip status={game.dev_status} hideWhenComplete />}
              {isMissingBuild && (
                <span className="book-chip book-chip-missing-build">
                  <span className="book-chip-dot" aria-hidden />
                  No game files
                </span>
              )}
              {hasUpdate && (
                <span className="book-chip book-chip-update">
                  <span className="book-chip-dot" aria-hidden />
                  Update
                </span>
              )}
              {playLabel !== '—' && <span className="book-hours">{playLabel}</span>}
              {game.status !== 'finished' && velocity.formattedRemaining && (
                <span className="book-velocity-chip" title={velocity.formattedProgress}>
                  {velocity.formattedRemaining}
                </span>
              )}
            </div>
            <div className="book-featured-actions">
              {canDownload ? (
                <button
                  type="button"
                  className="book-play-action"
                  onClick={handleDownload}
                  disabled={downloading}
                  aria-label={`${downloading ? 'Downloading…' : 'Download'} ${game.title}`}
                  title="Download game build from itch.io"
                >
                  {downloading ? 'Downloading…' : 'Download'}
                </button>
              ) : (
                <>
                  <button
                    type="button"
                    className={`book-play-action${isRunning ? ' is-running' : ''}`}
                    onClick={hasPlayableSave && !isRunning ? handleContinue : handleLaunch}
                    disabled={launchingThis && !isRunning}
                    aria-label={`${action} ${game.title}`}
                    title={hasPlayableSave && !isRunning ? 'Continue from your latest save' : undefined}
                  >
                    {action}
                  </button>
                  {hasPlayableSave && <button
                    type="button"
                    className="book-sub-action"
                    onClick={handleLaunch}
                    disabled={launchingThis && !isRunning}
                    aria-label={`Main menu for ${game.title}`}
                    title="Open the game at its main menu"
                  >
                    Main menu
                  </button>}
                </>
              )}
            </div>
          </div>
        </div>
        {contextUi}
      </article>
    );
  }

  return (
    <article
      className="book"
      onContextMenu={onContextMenu}
    >
      <div className="book-grid-body">
        <div className="book-cover">
          <Link
            to={`/game/${game.id}`}
            className="book-cover-hit"
            aria-label={`${game.title}, view details`}
            onKeyDown={onCardKeyDown}
          >
            {coverUrl ? (
              <CoverImage src={coverUrl} />
            ) : (
              <div className={`book-placeholder ${titlePalette}`} aria-hidden>
                <div className="book-placeholder-inner">
                  <span className="book-glyph">{initial}</span>
                  <span className="book-placeholder-title">{game.title}</span>
                </div>
              </div>
            )}
            <div className="book-shade" aria-hidden />
          </Link>
          {hasUpdate && (
            <div className="book-badges" aria-hidden>
              <span className="book-badge-update">Update</span>
            </div>
          )}
          {velocity.progressPct > 0 && (
            <div className="book-card-progress" title={velocity.formattedProgress}>
              <div
                className={`book-card-progress-bar ${game.status === 'finished' ? 'is-finished' : ''}`}
                style={{ width: `${velocity.progressPct}%` }}
              />
            </div>
          )}
          {openBtn}
        </div>
        {/* Clickable for the mouse only: the cover is the one link to this title. */}
        <div
          className="book-info book-info-text book-link"
          onClick={() => navigate(`/game/${game.id}`)}
        >
          <h3 className="book-title">{game.title}</h3>
          <div className="book-meta">
            <StatusBadge status={game.status ?? 'unread'} />
            {isMissingBuild && (
              <span className="book-chip book-chip-missing-build">
                <span className="book-chip-dot" aria-hidden />
                No game files
              </span>
            )}
            {hasUpdate && (
              <span className="book-chip book-chip-update">
                <span className="book-chip-dot" aria-hidden />
                Update
              </span>
            )}
            {game.status !== 'finished' && velocity.formattedRemaining && (
              <span className="book-velocity-chip" title={velocity.formattedProgress}>
                {velocity.formattedRemaining}
              </span>
            )}
          </div>
        </div>
      </div>
      {contextUi}
    </article>
  );
}

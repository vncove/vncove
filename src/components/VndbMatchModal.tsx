import { IconCheck } from './Icons';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { useEffect, useRef, useState } from 'react';
import { safeInvoke } from '../hooks/useTauri';
import { Game, MatchCandidate, VndbResult, VndbSuggestion } from '../types';
import { engineLabel } from '../utils/engine';
import { confirmAction } from '../utils/confirm';
import { showToast } from '../utils/toast';
import { ModalDialog } from './ModalDialog';
import './ImportModal.css';

interface DisplayVndbMatch {
  id: string;
  title: string;
  developer?: string | null;
  image_url?: string | null;
  dev_status_label?: string | null;
  rating?: number | null;
  votecount?: number | null;
  score?: number;
}

function normalizeManualVndbId(raw: string): string | null {
  const trimmed = raw.trim();
  if (!trimmed) return null;
  const urlMatch = trimmed.match(/vndb\.org\/v(\d+)/i);
  if (urlMatch) return `v${urlMatch[1]}`;
  const idMatch = trimmed.match(/^v?(\d+)$/i);
  if (idMatch) return `v${idMatch[1]}`;
  return null;
}

export interface VndbMatchModalProps {
  isOpen: boolean;
  /** One game (from GameDetail) or a list of newly imported games (from Batch Import). */
  games: Game[];
  onClose: () => void;
  /** Called each time a game is successfully linked to VNDB. */
  onLinked?: (game: Game) => void | Promise<void>;
  /** Called when the queue completes or the user finishes early. */
  onFinished?: (stats: { linked: number; skipped: number }) => void;
}

export function VndbMatchModal({
  isOpen,
  games,
  onClose,
  onLinked,
  onFinished,
}: VndbMatchModalProps) {
  const showCovers = useUiPrefsStore(s => s.spoilerAccess.covers === true);
  const [index, setIndex] = useState(0);
  const [loading, setLoading] = useState(false);
  const [searching, setSearching] = useState(false);
  const [linking, setLinking] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const [candidates, setCandidates] = useState<MatchCandidate[]>([]);
  const [bestMatchId, setBestMatchId] = useState<string | null>(null);
  const [selectedVndb, setSelectedVndb] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [manualResults, setManualResults] = useState<VndbResult[]>([]);
  const [hasManualSearch, setHasManualSearch] = useState(false);
  const [brokenThumbs, setBrokenThumbs] = useState<Record<string, boolean>>({});

  const linkedCountRef = useRef(0);
  const skippedCountRef = useRef(0);
  const prefetchCacheRef = useRef<Map<string, Promise<VndbSuggestion | string | null>>>(new Map());
  const revisionRef = useRef(0);

  const isBatch = games.length > 1;
  const currentGame = games[index] ?? null;

  // Reset queue state whenever modal opens with a new list. Titles added to the end leave it where it is.
  const gamesKey = games.map((g) => g.id).join(',');
  const shownKey = useRef('');
  useEffect(() => {
    const isLonger = isOpen && shownKey.current !== '' && gamesKey.startsWith(`${shownKey.current},`);
    shownKey.current = isOpen ? gamesKey : '';
    if (!isOpen || isLonger) return;
    setIndex(0);
    linkedCountRef.current = 0;
    skippedCountRef.current = 0;
    prefetchCacheRef.current.clear();
  }, [isOpen, gamesKey]);

  // A failure resolves to what to say about it, so a prefetched one is not lost.
  const fetchSuggestion = (gameId: string): Promise<VndbSuggestion | string | null> => {
    const cached = prefetchCacheRef.current.get(gameId);
    if (cached) return cached;
    const promise = safeInvoke<VndbSuggestion>('suggest_vndb_match', {
      gameId,
      autoLink: false,
    }).catch((err) => String(err));
    prefetchCacheRef.current.set(gameId, promise);
    return promise;
  };

  // Load suggestions for the current game and pre-fetch the next one in the queue
  useEffect(() => {
    if (!isOpen || !currentGame) return;

    const rev = ++revisionRef.current;
    setLoading(true);
    setSearching(false);
    setLinking(false);
    setError(null);
    setCandidates([]);
    setBestMatchId(null);
    setSelectedVndb(null);
    setManualResults([]);
    setHasManualSearch(false);
    setBrokenThumbs({});
    setQuery(currentGame.title || '');

    void fetchSuggestion(currentGame.id).then((suggestion) => {
      if (rev !== revisionRef.current) return;
      setLoading(false);
      if (!suggestion || typeof suggestion === 'string') {
        const reason = suggestion || 'No suggestions from VNDB';
        setError(`${reason.replace(/\.$/, '')}. You can search manually or skip for now.`);
        return;
      }
      const list = suggestion.candidates ?? [];
      setCandidates(list);
      const topId =
        suggestion.auto_linked_id ??
        (list.length > 0 && list[0].score >= 0.85 ? list[0].id : null);
      setBestMatchId(topId);
      if (topId) {
        setSelectedVndb(topId);
      }
      if (suggestion.extracted_title && !currentGame.title) {
        setQuery(suggestion.extracted_title);
      }
    });

    // Pre-fetch next game in batch mode so advancing feels instant
    const nextGame = games[index + 1];
    if (nextGame) {
      void fetchSuggestion(nextGame.id);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [isOpen, currentGame?.id, index]);

  if (!isOpen || !currentGame) return null;

  const displayMatches: DisplayVndbMatch[] = (hasManualSearch ? manualResults : candidates).slice(
    0,
    25
  );

  const handleSearch = async () => {
    const raw = query.trim();
    if (!raw || searching) return;
    // Increment revision so any in-flight auto-suggest is cancelled and cannot overwrite manual results.
    const rev = ++revisionRef.current;
    setLoading(false);
    setSearching(true);
    setHasManualSearch(true);
    setBestMatchId(null);
    setSelectedVndb(null);
    setError(null);
    const normalizedId = normalizeManualVndbId(raw);
    const searchTerm = normalizedId ?? raw;
    try {
      const results = await safeInvoke<VndbResult[]>('search_vndb', {
        query: searchTerm,
      });
      if (rev !== revisionRef.current) return;
      const list = results ?? [];
      setManualResults(list);
      if (list.length === 1) {
        setSelectedVndb(list[0].id);
      } else if (list.length === 0 && normalizedId) {
        setSelectedVndb(normalizedId);
      }
    } catch (e) {
      if (rev === revisionRef.current) {
        setError(e instanceof Error ? e.message : String(e));
      }
    } finally {
      if (rev === revisionRef.current) setSearching(false);
    }
  };

  const finishQueue = () => {
    const stats = {
      linked: linkedCountRef.current,
      skipped: skippedCountRef.current,
    };
    if (isBatch && stats.linked > 0) {
      showToast(
        `Linked ${stats.linked} title${stats.linked === 1 ? '' : 's'} with VNDB`,
        'success'
      );
    }
    onFinished?.(stats);
    onClose();
  };

  const requestFinishLater = async () => {
    const remaining = games.length - index;
    const ok = await confirmAction(
      `Skip VNDB matching for the remaining ${remaining} title${remaining === 1 ? '' : 's'}?\n\nAll imported titles are already saved in your library. You can match any of them later from their title page.`,
      {
        title: 'Skip remaining VNDB matching?',
        kind: 'info',
        okLabel: 'Skip remaining',
        cancelLabel: 'Keep matching',
      }
    );
    if (!ok) return;
    finishQueue();
  };

  const advance = () => {
    if (index + 1 < games.length) {
      setIndex((i) => i + 1);
    } else {
      finishQueue();
    }
  };

  const directTypedVndbId = normalizeManualVndbId(query);
  const effectiveVndbId = selectedVndb ?? directTypedVndbId;

  const handleLink = async (overrideId?: string) => {
    const targetId = overrideId ?? effectiveVndbId;
    if (!targetId || linking) return;
    setLinking(true);
    setError(null);
    try {
      const updated = await safeInvoke<Game>('link_vndb', {
        gameId: currentGame.id,
        vndbId: targetId,
      });
      linkedCountRef.current += 1;
      if (updated) {
        await onLinked?.(updated);
      }
      if (!isBatch) {
        showToast('Linked to VNDB', 'success');
        onFinished?.({ linked: 1, skipped: 0 });
        onClose();
      } else {
        advance();
      }
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLinking(false);
    }
  };

  const handleSkip = () => {
    skippedCountRef.current += 1;
    if (!isBatch) {
      onClose();
    } else {
      advance();
    }
  };

  const subtitle = isBatch
    ? `Title ${index + 1} of ${games.length} · ${currentGame.title}`
    : `${currentGame.title} · ${engineLabel(currentGame.engine)}`;

  return (
    <ModalDialog
      isOpen={isOpen}
      title="Match on VNDB"
      subtitle={subtitle}
      onClose={isBatch ? () => void requestFinishLater() : onClose}
      busy={linking}
      className="wizard-modal"
    >
      {error && (
        <p className="modal-error" role="alert">
          {error}
        </p>
      )}

      <div className="wizard-body">
        <div className="wizard-search">
          <input
            aria-label="Search VNDB"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Title or VNDB ID (v999999)"
            onKeyDown={(e) => e.key === 'Enter' && void handleSearch()}
          />
          <button
            type="button"
            className="submit-btn"
            onClick={() => void handleSearch()}
            disabled={searching || !query.trim()}
          >
            {searching ? '…' : 'Search'}
          </button>
        </div>

        {(loading || searching) && (
          <div className="wizard-vndb-loading" role="status" aria-live="polite">
            <div className="import-spinner import-spinner-sm" aria-hidden />
            <span>Searching VNDB…</span>
          </div>
        )}

        {!loading && !searching && displayMatches.length > 0 && (
          <ul className="wizard-candidates wizard-candidates-visual">
            {displayMatches.map((c) => {
              const isSelected = selectedVndb === c.id;
              const isBest = bestMatchId === c.id;
              const meta = [
                c.developer,
                c.dev_status_label,
                typeof c.rating === 'number' ? `Rating ${c.rating.toFixed(1)}` : null,
                typeof c.votecount === 'number' && c.votecount > 0
                  ? `${c.votecount.toLocaleString()} votes`
                  : null,
                c.id,
              ]
                .filter(Boolean)
                .join(' · ');

              return (
                <li key={c.id}>
                  <button
                    type="button"
                    className={`wizard-cand-card ${isSelected ? 'active' : ''}`}
                    onClick={() => setSelectedVndb(c.id)}
                    onDoubleClick={() => void handleLink(c.id)}
                    aria-pressed={isSelected}
                  >
                    <div className="wizard-cand-thumb" aria-hidden>
                      {showCovers && c.image_url && !brokenThumbs[c.id] ? (
                        <img
                          src={c.image_url}
                          alt=""
                          loading="lazy"
                          onError={() => setBrokenThumbs((prev) => ({ ...prev, [c.id]: true }))}
                        />
                      ) : (
                        <span className="wizard-cand-thumb-fallback">VN</span>
                      )}
                    </div>
                    <div className="wizard-cand-info">
                      <div className="wizard-cand-title-row">
                        <span className="cand-title">{c.title}</span>
                        {isBest && <span className="wizard-match-pill">Best match</span>}
                      </div>
                      {meta && <span className="cand-meta">{meta}</span>}
                    </div>
                    {isSelected && (
                      <span className="wizard-cand-check" aria-hidden>
                        <IconCheck size={16} />
                      </span>
                    )}
                  </button>
                </li>
              );
            })}
          </ul>
        )}

        {!loading && !searching && displayMatches.length === 0 && !error && (
          <div className="wizard-empty-match">
            <p>No matches found on VNDB for {query || currentGame.title}.</p>
            <span>
              Try a shorter title, paste a VNDB ID (like <code>v999999</code>), or skip for now.
            </span>
          </div>
        )}

        <div className="wizard-nav">
          <div className="wizard-nav-left">
            <button type="button" className="cancel-btn" onClick={handleSkip} disabled={linking}>
              {isBatch ? 'Skip' : 'Cancel'}
            </button>
            {isBatch && (
              <button
                type="button"
                className="linkish"
                onClick={() => void requestFinishLater()}
                disabled={linking}
              >
                Finish later
              </button>
            )}
          </div>
          <button
            type="button"
            className="submit-btn"
            onClick={() => void handleLink()}
            disabled={!effectiveVndbId || linking}
          >
            {linking
              ? 'Linking…'
              : isBatch && index + 1 < games.length
                ? 'Link and next'
                : 'Link to VNDB'}
          </button>
        </div>
      </div>
    </ModalDialog>
  );
}

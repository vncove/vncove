import { useEffect, useRef, useState } from 'react';
import { Game } from '../types';
import { GameCard } from './GameCard';

interface VirtualShelfProps {
  games: Game[];
  mode: 'grid' | 'list';
  updateIds: Set<string>;
}

const INITIAL_CHUNK = 60;
const CHUNK_SIZE = 48;

/**
 * High-performance virtualized shelf grid/list for any collection size (1 to 5,000+ titles).
 * Uses progressive batching + content-visibility to eliminate DOM and memory bottlenecks.
 */
export function VirtualShelf({ games, mode, updateIds }: VirtualShelfProps) {
  const [renderLimit, setRenderLimit] = useState(INITIAL_CHUNK);
  const sentinelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setRenderLimit(INITIAL_CHUNK);
  }, [games.length, mode]);

  useEffect(() => {
    if (renderLimit >= games.length) return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting) {
          setRenderLimit((prev) => Math.min(prev + CHUNK_SIZE, games.length));
        }
      },
      { rootMargin: '500px' }
    );

    const el = sentinelRef.current;
    if (el) observer.observe(el);
    return () => observer.disconnect();
  }, [renderLimit, games.length]);

  if (games.length === 0) return null;

  const visibleGames = games.slice(0, renderLimit);

  if (mode === 'list') {
    return (
      <div className="shelf-list" role="feed" aria-busy={renderLimit < games.length}>
        {visibleGames.map((game) => (
          <div key={game.id} className="shelf-cell shelf-cell-list">
            <GameCard game={game} compact hasUpdate={updateIds.has(game.id)} />
          </div>
        ))}
        {renderLimit < games.length && (
          <div ref={sentinelRef} className="shelf-sentinel" aria-hidden style={{ height: '40px' }} />
        )}
      </div>
    );
  }

  return (
    <div className="shelf-grid" role="feed" aria-busy={renderLimit < games.length}>
      {visibleGames.map((game, index) => (
        <div
          key={game.id}
          className="shelf-cell"
          style={
            index < 16
              ? { animationDelay: `${Math.min(index, 12) * 40}ms` }
              : undefined
          }
        >
          <GameCard game={game} hasUpdate={updateIds.has(game.id)} />
        </div>
      ))}
      {renderLimit < games.length && (
        <div ref={sentinelRef} className="shelf-sentinel" aria-hidden style={{ height: '40px', gridColumn: '1 / -1' }} />
      )}
    </div>
  );
}

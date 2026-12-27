import './GameCardSkeleton.css';

interface GameCardSkeletonProps {
  count?: number;
  compact?: boolean;
}

export function GameCardSkeleton({ count = 6, compact = false }: GameCardSkeletonProps) {
  return (
    <div
      className={compact ? 'shelf-list' : 'shelf-grid'}
      aria-busy="true"
      aria-label="Loading library"
    >
      {Array.from({ length: count }, (_, i) => (
        <div
          key={i}
          className={`book-skel${compact ? ' book-skel-row' : ''}`}
          style={{ animationDelay: `${Math.min(i, 8) * 40}ms` }}
        >
          <div className="book-skel-cover" />
          <div className="book-skel-lines">
            <span className="book-skel-line" />
            <span className="book-skel-line short" />
          </div>
        </div>
      ))}
    </div>
  );
}

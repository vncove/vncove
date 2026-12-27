import { useNavigate } from 'react-router-dom';
import type { BatchUpdateCheckResult, Game } from '../types';
import { ModalDialog } from './ModalDialog';

export type CheckProgress = [completed: number, total: number, title: string];

function formatUpdateError(message: string): string {
  const trimmed = message.trim();
  if (!trimmed) return 'Couldn’t check this update source. Try again later.';
  if (
    /\b(timed out|operation timed out|timeout)\b/i.test(trimmed) &&
    /\b(request failed|error sending request|url\s*\(|reqwest|connect|network)\b/i.test(trimmed)
  ) {
    return 'The update check timed out. Check your internet connection and try again.';
  }
  if (
    /\b(request failed:|error sending request|error trying to connect|dns error|failed to lookup address|connection refused|network is unreachable|no route to host|temporary failure in name resolution)\b/i.test(
      trimmed
    )
  ) {
    return 'Couldn’t reach this update source. Check your internet connection and try again, or verify the saved URL.';
  }
  return trimmed;
}

interface Props {
  games: Game[];
  progress: CheckProgress | null;
  result: BatchUpdateCheckResult | null;
  error: string | null;
  onClose: () => void;
  onRetry: () => void;
  onUpdate: (game: Game, url: string | null) => void;
}

export function LibraryUpdatesDialog({ games, progress, result, error, onClose, onRetry, onUpdate }: Props) {
  const navigate = useNavigate();
  const [completed, total, title] = progress ?? [0, games.length, ''];
  const byId = new Map(games.map(game => [game.id, game]));
  const failures = new Map(result?.failures);
  const checked = new Map(result?.results.map(item => [item.game_id, item]));
  const skipped = games.filter(game => !checked.has(game.id) && !failures.has(game.id));
  const skippedVersions = result?.results.filter(item => item.has_update && item.skipped) ?? [];
  const uncertain = result?.results.filter(item => !item.remote_version || !item.current_version) ?? [];
  const sources = (game: Game) => (
    <button className="btn-outline" onClick={() => navigate(`/game/${game.id}#sources`)}>
      Set up sources for {game.title}
    </button>
  );

  return (
    <ModalDialog isOpen title="Library updates" onClose={onClose} className="library-check">
      {error ? <p role="alert">{formatUpdateError(error)}</p> : !result ? (
        <div role="status">
          <p>{title ? `Checking ${title}` : 'Preparing library…'}</p>
          <progress aria-label="Library scan" max={total || 1} value={progress ? completed : undefined} />
          <p>{completed} of {total} titles processed</p>
        </div>
      ) : (
        <>
          <div role="status">
            <h3>{result.found ? `${result.found} update${result.found === 1 ? '' : 's'} available`
              : !result.checked ? 'No sources enabled'
              : result.errors || uncertain.length ? 'Some titles need attention' : 'No updates found'}</h3>
            <p>{result.checked} checked · {result.errors} failed · {skipped.length} skipped</p>
          </div>
          {result.found > 0 && <p>Choose a release to open its download page and start the update wizard, or leave it for later.</p>}
          {result.results.filter(item => item.has_update && !item.skipped).map(item => {
            const game = byId.get(item.game_id);
            return game && (
              <div className="check-row" key={game.id}>
                <div><strong>{game.title}</strong><p>Installed {item.current_version} · Available {item.remote_version}</p></div>
                <button className="btn-primary" onClick={() => onUpdate(game, item.remote_url)}>Update {game.title}</button>
              </div>
            );
          })}
          {[...failures, ...uncertain.map(item => [item.game_id, item.message] as const)].map(([id, message]) => {
            const game = byId.get(id);
            return game && <div className="check-row" key={id}><p>{formatUpdateError(message)}</p>{sources(game)}</div>;
          })}
          <p>On the game’s page, open <strong>Game settings</strong> and add the game’s itch.io project page or GitHub repository. Enter the installed version under <strong>Overview</strong> in Edit details. Automatic checks are available in the app’s Settings.</p>
          {skippedVersions.length > 0 && (
            <details>
              <summary>Skipped versions ({skippedVersions.length})</summary>
              {skippedVersions.map(item => {
                const game = byId.get(item.game_id);
                return game && (
                  <div className="check-row" key={game.id}>
                    <div><strong>{game.title}</strong><p>Installed {item.current_version} · Skipped {item.remote_version}</p></div>
                    <button className="btn-outline" onClick={() => onUpdate(game, item.remote_url)}>Update {game.title} anyway</button>
                  </div>
                );
              })}
            </details>
          )}
          {skipped.length > 0 && (
            <details open={!result.checked}>
              <summary>Titles without an enabled source ({skipped.length})</summary>
              {skipped.map(game => <div className="check-row" key={game.id}>{sources(game)}</div>)}
            </details>
          )}
        </>
      )}
      <div className="check-row">
        {(error || !!result?.errors || !!uncertain.length) && <button className="btn-outline" onClick={onRetry}>Check again</button>}
        <button className="btn-secondary" onClick={onClose}>{result?.found ? 'Later' : result || error ? 'Close' : 'Hide progress'}</button>
      </div>
    </ModalDialog>
  );
}

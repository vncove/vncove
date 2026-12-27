import { useMemo, useState } from 'react';
import { ModalDialog } from './ModalDialog';
import { GameCharacter, GameRoute, ProposedRoute, RouteMap } from '../types';

export interface RouteScanSelection {
  routes: ProposedRoute[];
  markSpoilers: boolean;
}

interface RouteScanDialogProps {
  map: RouteMap | null;
  characters: GameCharacter[];
  existingRoutes: GameRoute[];
  busy: boolean;
  onClose: () => void;
  onApply: (selection: RouteScanSelection) => void;
}

const KIND_LABEL: Record<string, string> = {
  good: 'Good ending',
  normal: 'Normal ending',
  true: 'True ending',
  bad: 'Bad ending',
};


/** Reading pace the length estimate uses, so the two agree. */
const WORDS_PER_MINUTE = 180;

const norm = (s: string) => s.trim().toLowerCase();

/** Script names arrive wrapped in backticks; show them as code, not as raw punctuation. */
function withCode(text: string) {
  return text.split('`').map((part, i) => (i % 2 === 1 ? <code key={i}>{part}</code> : part));
}

/** Same identity rule the setup wizard uses: a name within a character. */
export function routeIdentity(name: string, characterId?: string | null): string {
  return `${characterId ?? ''}|${norm(name)}`;
}

function readingTime(words: number): string {
  const minutes = Math.round(words / WORDS_PER_MINUTE);
  if (minutes < 1) return '';
  if (minutes < 60) return `about ${minutes} min`;
  const hours = minutes / 60;
  return `about ${hours >= 10 ? Math.round(hours) : Math.round(hours * 10) / 10} h`;
}

const SHAPE_LEAD: Record<string, string> = {
  selector: 'This game sends you down a route with a choice, then checks that choice in later scenes.',
  endings: 'This game’s story forks and can stop in several different places.',
  linear: 'This game follows one path from start to finish.',
};

export function RouteScanDialog({
  map,
  characters,
  existingRoutes,
  busy,
  onClose,
  onApply,
}: RouteScanDialogProps) {
  const have = useMemo(
    () => new Set(existingRoutes.map((r) => routeIdentity(r.route_name, r.character_id))),
    [existingRoutes]
  );
  const isExisting = (r: ProposedRoute) => have.has(routeIdentity(r.name, r.character_id));

  // Ticked by default: what the scan is confident about and you don't already track.
  const [picked, setPicked] = useState<Record<string, boolean> | null>(null);
  const [markSpoilers, setMarkSpoilers] = useState(true);
  const [seenMap, setSeenMap] = useState<RouteMap | null>(null);
  if (map !== seenMap) {
    // A fresh scan resets the review.
    setSeenMap(map);
    setPicked(map ? Object.fromEntries(map.routes.map((r) => [r.key, r.suggested && !isExisting(r)])) : null);
    setMarkSpoilers(true);
  }

  if (!map || !picked) {
    return (
      <ModalDialog isOpen={false} title="Routes found in the game files" onClose={onClose}>
        {null}
      </ModalDialog>
    );
  }

  const chosenRoutes = map.routes.filter((r) => picked[r.key] && !isExisting(r));
  const charName = (id?: string | null) => (id ? characters.find((c) => c.id === id)?.name : undefined);
  const nothing = chosenRoutes.length === 0;
  const plural = (n: number, word: string) => `${n} ${word}${n === 1 ? '' : 's'}`;

  return (
    <ModalDialog
      isOpen
      title="Routes found in the game files"
      subtitle={SHAPE_LEAD[map.shape]}
      onClose={onClose}
      busy={busy}
      className="rt-dialog rt-scan-dialog"
    >
      <div className="rt-form">
        <p className="rt-hint">
          Read from {plural(map.stats.script_files, 'script file')}: {plural(map.stats.story_labels, 'scene')},{' '}
          {plural(map.stats.choices, 'choice')}. This is a draft. Tick what you want to track; you can rename or delete
          anything afterwards.
        </p>

        <fieldset className="rt-scan-group">
          <legend>Routes</legend>
          <ul className="rt-scan-list">
            {map.routes.map((r) => {
              const existing = isExisting(r);
              const seen =
                map.progress_found && r.finished
                  ? 'finished in the game'
                  : map.progress_found && r.seen_labels && r.labels
                    ? `${Math.min(99, Math.round((r.seen_labels / r.labels) * 100))}% read`
                    : '';
              const meta = [KIND_LABEL[r.ending_type], charName(r.character_id), readingTime(r.word_count), seen]
                .filter(Boolean)
                .join(' · ');
              return (
                <li key={r.key} className="rt-scan-row">
                  <label className="rt-checkbox">
                    <input
                      type="checkbox"
                      data-autofocus={r.key === map.routes.find((x) => !isExisting(x))?.key ? true : undefined}
                      checked={existing || Boolean(picked[r.key])}
                      disabled={existing}
                      onChange={(e) => setPicked({ ...picked, [r.key]: e.target.checked })}
                    />
                    <span>
                      {r.name}
                      {meta && <span className="rt-scan-meta"> · {meta}</span>}
                      <span className="rt-hint">
                        {existing
                          ? 'Already on your list.'
                          : withCode(`${r.reason}${r.confidence === 'low' ? ' VNCove is not sure about this one.' : ''}`)}
                      </span>
                    </span>
                  </label>
                </li>
              );
            })}
          </ul>
        </fieldset>

        {map.decisions.length > 0 && (
          <p className="rt-hint">
            The script has {plural(map.decisions.length, 'choice')} that change something. They aren’t added to your
            notes: they appear in the Choice guide as you reach them in the game.
          </p>
        )}

        <label className="rt-checkbox">
          <input type="checkbox" checked={markSpoilers} onChange={(e) => setMarkSpoilers(e.target.checked)} />
          <span>
            Mark the added routes as spoilers
            <span className="rt-hint">
              They come from parts of the script you may not have read. The common route and main story are never
              marked.
            </span>
          </span>
        </label>

        {map.notes.length > 0 && (
          <ul className="rt-scan-notes">
            {map.notes.map((n) => (
              <li key={n}>{withCode(n)}</li>
            ))}
          </ul>
        )}

        <div className="rt-form-actions">
          <span className="rt-spacer" />
          <button type="button" className="btn-ghost" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button
            type="button"
            className="btn-primary"
            disabled={busy || nothing}
            onClick={() => onApply({ routes: chosenRoutes, markSpoilers })}
          >
            {busy
              ? 'Adding…'
              : nothing
                ? 'Nothing to add'
                : `Add ${plural(chosenRoutes.length, 'route')}`}
          </button>
        </div>
      </div>
    </ModalDialog>
  );
}

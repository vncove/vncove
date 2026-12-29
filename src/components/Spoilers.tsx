import { useId, useState, type ReactNode } from 'react';
import { useUiPrefsStore, spoilerGroups, spoilerLevels, spoilerLabels, type SpoilerGroup } from '../stores/uiPrefsStore';
import './Spoilers.css';

/** The heading around it is the caller's, so the legend is only read aloud. */
export function SpoilerPreferences() {
  const radioName = useId();
  const allowed = useUiPrefsStore(s => s.spoilerAccess);
  const set = useUiPrefsStore(s => s.setSpoilerAccess);
  const active = Object.entries(spoilerLevels).find(([, access]) =>
    spoilerGroups.every(group => Boolean(access[group]) === Boolean(allowed[group]))
  )?.[0];
  return (
    <fieldset className="spoiler-prefs">
      <legend className="sr-only">Spoilers</legend>
      <p>Choose what every game shows without asking. You can still reveal anything while you browse.</p>
      <div className="spoiler-levels">
        {Object.entries(spoilerLevels).map(([level, access]) => (
          <label key={level}>
            <input type="radio" name={radioName} checked={active === level}
              onChange={() => set(access)} />
            <span><strong>{level}</strong>
              <small>{levelDescriptions[level]}</small>
            </span>
          </label>
        ))}
      </div>
      <details>
        <summary>{active ? 'Customize what appears' : 'Custom settings'}</summary>
        <div className="spoiler-options">
          {spoilerGroups.map(group => (
            <label key={group}>
              <input type="checkbox" checked={allowed[group] === true}
                onChange={e => set({ ...allowed, [group]: e.target.checked })} />
              {spoilerLabels[group]}
            </label>
          ))}
        </div>
      </details>
    </fieldset>
  );
}

const levelDescriptions: Record<string, string> = {
  Strict: 'Hide covers, characters and story details. Titles, collection names and progress can still give clues.',
  Balanced: 'Show covers and characters you’ve met. Keep story details hidden.',
  Light: 'Show covers, characters you’ve met, save previews and track names.',
  Off: 'Show everything. Characters you haven’t met can still be hidden by a game’s own filters.',
};

export function SpoilerSection({ group, children, label }: {
  group: SpoilerGroup; children: ReactNode; label?: string;
}) {
  const allowed = useUiPrefsStore(s => s.spoilerAccess[group] === true);
  const [open, setOpen] = useState(false);
  if (allowed) return <>{children}</>;
  const name = label ?? spoilerLabels[group];
  return <>
    <div className="spoiler-reveal">
      <span>{open ? 'Visible for this visit' : 'Possible spoilers'}</span>
      <button type="button" className="btn-outline" aria-expanded={open} onClick={() => setOpen(!open)}>
        {open ? 'Hide' : 'Reveal'} {name.toLowerCase()}
      </button>
    </div>
    {open && children}
  </>;
}

// A reveal is scoped to the current game and is never persisted.
export function useVisitReveal(group: SpoilerGroup, scope: string | undefined, onHide?: () => void) {
  const allowed = useUiPrefsStore(s => s.spoilerAccess[group] === true);
  const [revealed, setRevealed] = useState<string | null>(null);
  const open = revealed === scope;
  const toggle = allowed ? null : (
    <button type="button" className="btn-outline" aria-pressed={open}
      onClick={() => {
        if (open) onHide?.();
        setRevealed(open ? null : scope ?? null);
      }}>
      {open ? 'Hide' : 'Reveal'} {spoilerLabels[group].toLowerCase()}
    </button>
  );
  return [allowed || open, toggle] as const;
}

import { useMemo, useState } from 'react';
import { IconChevronDown, IconChevronUp, IconEye, IconSearch } from './Icons';
import { ProposedDecision, RouteMap, RouteSpoilerPolicy } from '../types';

interface ChoiceGuideProps {
  guide: RouteMap;
  spoilerPolicy: RouteSpoilerPolicy;
}

const EFFECT_LABEL: Record<string, string> = {
  good: 'Good',
  bad: 'Bad',
  route_lock: 'Locks route',
  neutral: 'Neutral',
};

/** Show a search box once there is more than a screenful of choices. */
const SEARCH_FROM = 20;

function plural(n: number, word: string): string {
  return `${n.toLocaleString()} ${word}${n === 1 ? '' : 's'}`;
}

/** "Day 2" before "Day 10"; scenes with no day or chapter last. */
function groupOrder(a: string, b: string): number {
  if (!a) return 1;
  if (!b) return -1;
  const [ka, na] = [a.replace(/\d+/g, ''), parseInt(a.replace(/\D+/g, ''), 10)];
  const [kb, nb] = [b.replace(/\d+/g, ''), parseInt(b.replace(/\D+/g, ''), 10)];
  return ka === kb ? na - nb : ka.localeCompare(kb);
}

interface Section {
  key: string;
  title: string;
  /** The script names this section; hidden until the reader starts it. */
  named: boolean;
  started: boolean;
  finished: boolean;
  choices: ProposedDecision[];
}

/**
 * Every choice in the game's script, revealed as the reader reaches it.
 *
 * Choices come from the script each time (they are never saved), filed under the route they
 * lead to. A choice is shown in full once the game says you've answered its menu; the rest are
 * only counted, and can be revealed one route at a time.
 */
export function ChoiceGuide({ guide, spoilerPolicy }: ChoiceGuideProps) {
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});
  const [query, setQuery] = useState('');

  const showAll = spoilerPolicy === 'off';

  const sections = useMemo<Section[]>(() => {
    const byRoute = new Map<string, ProposedDecision[]>();
    for (const d of guide.decisions) {
      const key = d.route_key && guide.routes.some((r) => r.key === d.route_key) ? d.route_key : '';
      byRoute.set(key, [...(byRoute.get(key) ?? []), d]);
    }
    const out: Section[] = [];
    for (const r of guide.routes) {
      const choices = byRoute.get(r.key);
      if (!choices?.length) continue;
      const started = (r.seen_labels ?? 0) > 0 || choices.some((c) => c.seen);
      out.push({
        key: r.key,
        title: r.name,
        named: r.key !== 'common' && r.key !== 'main',
        started,
        finished: Boolean(r.finished),
        choices,
      });
    }
    const loose = byRoute.get('');
    if (loose?.length) {
      out.push({
        key: '',
        title: guide.routes.length > 1 ? 'Choices on more than one route' : 'Choices',
        named: false,
        started: loose.some((c) => c.seen),
        finished: false,
        choices: loose,
      });
    }
    return out;
  }, [guide]);

  const seenCount = guide.decisions.filter((d) => d.seen).length;
  const isVisible = (s: Section, d: ProposedDecision) => showAll || d.seen || Boolean(revealed[s.key]);
  const visibleTotal = sections.reduce((n, s) => n + s.choices.filter((d) => isVisible(s, d)).length, 0);
  const q = query.trim().toLowerCase();
  const matches = (d: ProposedDecision) =>
    !q || [d.choice_text, d.prompt, d.outcome].some((t) => t?.toLowerCase().includes(q));

  // Routes nobody has started are numbered rather than named: the name can be the spoiler.
  const isNameHidden = (s: Section) => s.named && !showAll && !s.started && !revealed[s.key];
  const hiddenTotal = sections.filter(isNameHidden).length;
  let hiddenNo = 0;
  const titleOf = (s: Section) => {
    if (!isNameHidden(s)) return s.title;
    hiddenNo += 1;
    return hiddenTotal > 1 ? `Route not started yet ${hiddenNo}` : 'Route not started yet';
  };

  if (guide.decisions.length === 0) {
    return (
      <div className="rt-empty cg-empty">
        <h4>No choices to show</h4>
        <p>VNCove didn’t find any choices in this game’s script that change what happens.</p>
      </div>
    );
  }

  return (
    <div className="cg">
      <div className="cg-summary">
        <p>
          {guide.progress_found ? (
            <>
              You’ve reached{' '}
              <strong>
                {seenCount.toLocaleString()} of {plural(guide.decisions.length, 'choice')}
              </strong>
              .{' '}
              {showAll
                ? 'All of them are shown because of your spoiler setting.'
                : seenCount < guide.decisions.length &&
                  'The others are hidden until you reach them, but you can reveal them early.'}
              {Boolean(guide.unclear_choices) &&
                ` You may have already seen ${guide.unclear_choices!.toLocaleString()} more, but your save data doesn’t say for sure.`}
            </>
          ) : (
            <>
              <strong>{plural(guide.decisions.length, 'choice')}</strong> in this game’s script.{' '}
              {showAll
                ? 'Spoilers are set to show everything.'
                : 'VNCove hasn’t found your progress for this game yet, so they stay hidden until you reveal them.'}
            </>
          )}
        </p>
        {visibleTotal > SEARCH_FROM && (
          <label className="cg-search">
            <IconSearch size={14} />
            <span className="sr-only">Search choices you can see</span>
            <input
              type="search"
              placeholder="Search choices you can see"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </label>
        )}
      </div>

      <div className="cg-sections">
        {sections.map((s) => {
          const title = titleOf(s);
          const visible = s.choices.filter((d) => isVisible(s, d));
          const shown = visible.filter(matches);
          const ahead = s.choices.length - visible.length;
          if (q && shown.length === 0) return null;
          const expanded = Boolean(q) || Boolean(open[s.key]) || sections.length === 1;
          const good = visible.filter((d) => d.effect === 'good').length;
          const locks = visible.filter((d) => d.effect === 'route_lock').length;
          const bodyId = `cg-body-${s.key || 'loose'}`;

          const groups = new Map<string, ProposedDecision[]>();
          for (const d of shown) groups.set(d.group ?? '', [...(groups.get(d.group ?? '') ?? []), d]);
          const ordered = [...groups.entries()].sort(([a], [b]) => groupOrder(a, b));

          return (
            <section key={s.key || 'loose'} className="cg-section">
              <button
                type="button"
                className="cg-head"
                aria-expanded={expanded}
                aria-controls={bodyId}
                onClick={() => setOpen((o) => ({ ...o, [s.key]: !o[s.key] }))}
              >
                {expanded ? <IconChevronUp size={14} /> : <IconChevronDown size={14} />}
                <span className="cg-title">{title}</span>
                <span className="cg-counts">
                  {s.finished && <span className="cg-finished">Finished</span>}
                  {visible.length > 0 && <span>{plural(visible.length, 'choice')} shown</span>}
                  {ahead > 0 && <span>{ahead.toLocaleString()} ahead</span>}
                  {good > 0 && <span className="cg-good">{good} good</span>}
                  {locks > 0 && <span>{locks} {locks === 1 ? 'locks' : 'lock'} a route</span>}
                </span>
              </button>

              {expanded && (
                <div className="cg-body" id={bodyId}>
                  {ordered.map(([group, list]) => (
                    <div key={group || 'scenes'} className="cg-group">
                      {(ordered.length > 1 || group) && <h5>{group || 'Other scenes'}</h5>}
                      <ul>
                        {list.map((d) => (
                          <li key={d.key} className={`cg-choice rt-effect-${d.effect}`}>
                            <span className="rt-effect">{EFFECT_LABEL[d.effect] ?? 'Neutral'}</span>
                            <span className="cg-choice-text">
                              <span className="rt-choice">“{d.choice_text}”</span>
                              {d.outcome && <span className="rt-outcome">{d.outcome}</span>}
                              {d.prompt && <span className="cg-prompt">When asked: “{d.prompt}”</span>}
                            </span>
                            {!d.seen && <span className="cg-ahead-tag">Not reached</span>}
                          </li>
                        ))}
                      </ul>
                    </div>
                  ))}
                  {visible.length === 0 && (
                    <p className="rt-muted">You haven’t reached any of this route’s choices yet.</p>
                  )}
                  {!showAll && ahead > 0 && (
                    <button
                      type="button"
                      className="rt-btn rt-btn-reveal cg-reveal"
                      onClick={() => setRevealed((r) => ({ ...r, [s.key]: true }))}
                    >
                      <IconEye size={12} /> Show {plural(ahead, 'choice')} ahead (spoilers)
                    </button>
                  )}
                  {!showAll && revealed[s.key] && (
                    <button
                      type="button"
                      className="rt-btn rt-btn-quiet cg-reveal"
                      onClick={() => setRevealed((r) => ({ ...r, [s.key]: false }))}
                    >
                      Hide the choices ahead again
                    </button>
                  )}
                </div>
              )}
            </section>
          );
        })}
      </div>
    </div>
  );
}

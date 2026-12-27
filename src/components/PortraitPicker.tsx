import { useEffect, useMemo, useState } from 'react';
import type { GalleryImage, GameCharacter, RouteMap } from '../types';
import { safeInvoke } from '../hooks/useTauri';
import { formatError } from '../utils/paths';
import { artCharacterResolver, characterMatchKeys, effectiveSpoilerLevel, hidesCastArt, isLocalizedDuplicate, isStoryBeatArt, normalizeImage } from '../utils/artVisibility';
import { assembleCharacterLooks, castCodesFor, lookAsGalleryImage } from '../utils/characterAssemble';
import { hayMatchesTokens, tokensFromRouteProgress } from '../utils/artSoftUnlock';
import { isCharacterConcealed } from '../utils/castProgression';
import { distinctArt } from '../utils/artStack';
import { classifySpriteKind } from '../utils/artLayers';
import { AssembledSceneThumb } from './AssembledSceneThumb';

export interface PortraitChoice {
  layout?: GalleryImage['spriteLayout'];
  path: string;
  level: number;
}

interface Props {
  gameId: string;
  character: GameCharacter;
  cast: GameCharacter[];
  progression: boolean;
  level: number;
  canExtract: boolean;
  onChoose: (choice: PortraitChoice) => void;
  onCancel: () => void;
}

export function PortraitPicker({ gameId, character, cast, progression, level, canExtract, onChoose, onCancel }: Props) {
  const [images, setImages] = useState<GalleryImage[]>([]);
  const [copies, setCopies] = useState(new Map<string, number>());
  const [guide, setGuide] = useState<RouteMap | null>(null);
  const [error, setError] = useState('');
  const [busy, setBusy] = useState(true);
  const [extract, setExtract] = useState(false);
  const [retry, setRetry] = useState(0);
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<'all' | 'matched' | 'sprites' | 'favorites'>('all');
  const [limit, setLimit] = useState(48);
  const [selected, setSelected] = useState<GalleryImage | null>(null);
  const [failed, setFailed] = useState(new Set<string>());

  useEffect(() => {
    let active = true;
    setBusy(true);
    setError('');
    // Load gallery images immediately without blocking on the slower route guide parse.
    safeInvoke<GalleryImage[]>(extract ? 'extract_game_art' : 'list_game_art', { gameId })
      .then((art) => {
        if (!active) return;
        const list = art || [];
        setImages(list);
        if (list.length) {
          void safeInvoke<string[][]>('art_duplicate_groups', { gameId }).then(groups => {
            if (!active || !groups?.length) return;
            const index = new Map<string, number>();
            groups.forEach((paths, id) => paths.forEach(path => index.set(path, id)));
            setCopies(index);
          }).catch(() => { /* Keep all images if indexing isn't available. */ });
        }
      })
      .catch((e) => { if (active) setError(formatError(e)); })
      .finally(() => { if (active) setBusy(false); });

    void safeInvoke<RouteMap | null>('get_route_guide', { gameId })
      .then((guide) => {
        if (active) setGuide(guide);
      })
      .catch(() => { /* Route guide is optional for story-beat filtering. */ });
    return () => { active = false; };
  }, [gameId, extract, retry]);

  const seen = useMemo(
    () => tokensFromRouteProgress(guide, cast.flatMap((c) => [c.name, ...(c.aliases || '').split(',')])),
    [guide, cast]
  );

  const choices = useMemo(() => {
    const resolve = artCharacterResolver(cast);
    const matched: GalleryImage[] = [];
    const others: GalleryImage[] = [];
    const concealed = cast.filter(c => isCharacterConcealed(c, progression));
    const hiddenIds = new Set(concealed.map(c => c.id));
    const hiddenNames = new Set(concealed.map(c => c.name.toLowerCase()));
    let excluded = 0;
    const paths = new Set<string>();
    for (const raw of images) {
      if (!raw.path || paths.has(raw.path) || isLocalizedDuplicate(raw.folder || '')) continue;
      const img = normalizeImage(raw);
      const required = Math.max(effectiveSpoilerLevel(raw), effectiveSpoilerLevel(img));
      if (required > level) { excluded++; continue; }
      if (level < 2 && (isStoryBeatArt(raw) || isStoryBeatArt(img)) && !img.is_favorite &&
          !hayMatchesTokens(`${img.folder || ''} ${img.name}`, seen)) { excluded++; continue; }
      const owner = resolve(img);
      if (owner && img.category === 'other') img.category = 'sprite';
      if (hidesCastArt(img, owner, hiddenIds)) { excluded++; continue; }
      if (hiddenIds.has(img.character_id || '') || hiddenNames.has(img.character_name?.toLowerCase() || '')) { excluded++; continue; }
      paths.add(img.path);
      (owner?.id === character.id || img.character_id === character.id ? matched : others)
        .push({ ...img, spoiler_level: required as 0 | 1 | 2 });
    }
    const looks = assembleCharacterLooks(matched, character, castCodesFor(character, matched, characterMatchKeys(character), cast, images))
      .map(look => ({ ...lookAsGalleryImage(look, character),
        spoiler_level: Math.max(...look.layers.map(l => l.spoiler_level || 0)) as 0 | 1 | 2 }));
    const rank = (img: GalleryImage) => {
      if (img.is_favorite) return 0;
      if (img.category === 'ui' || img.category === 'bg') return 9;
      if (img.category !== 'sprite') return 4;
      const kind = classifySpriteKind(img);
      return kind === 'portrait' ? 1 : kind === 'sprite' ? 2 : 3;
    };
    // Always show this character's assembled looks and matched images strictly first,
    // followed by the rest of the gallery ranked by portrait/sprite quality.
    const sortBucket = (list: GalleryImage[]) =>
      [...list].sort((a, b) => rank(a) - rank(b));
    const charOrdered = [...new Map([...looks, ...sortBucket(matched)].map(img => [img.path, img])).values()];
    const otherOrdered = sortBucket(others);
    const all = [...new Map([...charOrdered, ...otherOrdered].map(img => [img.path, img])).values()];
    return { all, matches: new Set(charOrdered.map(img => img.path)), matchCount: charOrdered.length, excluded };
  }, [cast, character, images, progression, level, seen]);

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    const filtered = choices.all.filter(img => {
      if (filter === 'matched' && !choices.matches.has(img.path)) return false;
      if (filter === 'favorites' && !img.is_favorite) return false;
      if (filter === 'sprites' && img.category !== 'sprite') return false;
      return !q || `${img.name} ${img.folder || ''} ${img.character_name || ''}`.toLowerCase().includes(q);
    });
    return distinctArt(filtered, copies, () => false);
  }, [choices, query, filter, copies]);
  const reset = () => { setSelected(null); setLimit(48); };
  return (
    <div className="portrait-picker">
      {busy ? <p role="status">{extract ? 'Extracting art…' : 'Loading gallery…'}</p> : error ? (
        <div><p role="alert">{error}</p><button className="btn-outline" onClick={() => setRetry(n => n + 1)}>Try again</button></div>
      ) : !images.length ? (
        <div><p>{extract ? 'No images found in the game files.' : 'This game’s gallery is empty.'}</p>
          {canExtract && !extract && <button className="btn-outline" onClick={() => setExtract(true)}>Extract game art</button>}
        </div>
      ) : <>
        <div className="portrait-search">
          <input type="search" data-autofocus aria-label="Search gallery" placeholder="Search images or folders" value={query}
            onChange={e => { setQuery(e.target.value); reset(); }} />
          <select aria-label="Gallery filter" value={filter} onChange={e => { setFilter(e.target.value as 'all' | 'matched' | 'sprites' | 'favorites'); reset(); }}>
            <option value="all">All images ({choices.all.length})</option>
            <option value="matched">For {character.name} ({choices.matchCount})</option>
            <option value="sprites">Sprites</option>
            <option value="favorites">Favorites</option>
          </select>
        </div>
        {choices.excluded > 0 && <small>Some images are hidden. Check spoiler settings in Characters and Art Shelf.</small>}
        <div className="portrait-results" key={filter + query}>
          {!results.length && <p>No matching images</p>}
          {results.slice(0, limit).flatMap((img, idx) => {
            const isMatch = choices.matches.has(img.path);
            const prevIsMatch = idx > 0 && choices.matches.has(results[idx - 1].path);
            const showOtherHeader = filter === 'all' && !query.trim() && !isMatch && prevIsMatch;
            const caption = img.name.replace(/\.[^.]+$/, '').replace(/[_-]+/g, ' ');
            const items = [];
            if (showOtherHeader) {
              items.push(<div key="other-header" className="portrait-section-label">Other gallery images</div>);
            }
            items.push(
              <button type="button" key={img.path} aria-pressed={selected?.path === img.path} title={img.name}
                disabled={failed.has(img.path)} onClick={() => setSelected(img)}>
                <AssembledSceneThumb layout={img.spriteLayout} layers={img.path.replace(/^composite:/, '').split('|')} portrait
                  maxEdge={360} className="portrait-sample" onFailure={() => setFailed(prev => prev.has(img.path) ? prev : new Set(prev).add(img.path))} />
                <span className="portrait-caption">{failed.has(img.path) ? 'Unavailable' : caption}</span>
              </button>
            );
            return items;
          })}
          {limit < results.length && <button className="btn-outline more-portraits" onClick={() => setLimit(n => n + 48)}>Show more</button>}
        </div>
      </>}
      <div className="portrait-footer">
        <button className="btn-ghost" onClick={onCancel}>Cancel</button>
        <button className="btn-primary" disabled={!selected || failed.has(selected.path) || !results.includes(selected)}
          onClick={() => selected && onChoose({ path: selected.path, layout: selected.spriteLayout, level: selected.spoiler_level || 0 })}>Use portrait</button>
      </div>
    </div>
  );
}

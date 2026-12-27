import { useEffect, useMemo, useState } from 'react';
import { useLibraryStore } from '../stores/libraryStore';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { CoreInfo } from '../types';
import { DEFAULT_ENGINE_ORDER, engineLabel, loadCoresCatalog } from '../utils/engine';
import { READING_OPTIONS, WORK_OPTIONS, workLabel, type WorkStatus } from '../utils/statusCopy';
import type { RatingFilter, SortField } from '../utils/libraryFilter';
import { collectPopularTags } from '../utils/libraryFilter';
import { IconX } from './Icons';
import './SearchBar.css';

interface SearchBarProps {
  resultCount?: number;
  popularTags?: { tag: string; count: number }[];
}

export function SearchBar({ resultCount, popularTags }: SearchBarProps) {
  const {
    searchQuery,
    setSearchQuery,
    statusFilter,
    setStatusFilter,
    engineFilter,
    setEngineFilter,
    workStatusFilter,
    setWorkStatusFilter,
    tagFilters: selectedTags,
    toggleTagFilter,
    setTagFilters,
    ratingFilter,
    setRatingFilter,
    hasUpdateOnly,
    setHasUpdateOnly,
    unlinkedOnly,
    setUnlinkedOnly,
    clearFilters,
    games,
  } = useLibraryStore();

  const showStory = useUiPrefsStore(s => s.spoilerAccess.story === true);
  const tagFilters = showStory ? selectedTags : [];
  const viewMode = useUiPrefsStore((s) => s.viewMode);
  const setViewMode = useUiPrefsStore((s) => s.setViewMode);
  const sortBy = useUiPrefsStore((s) => s.sortBy);
  const sortOrder = useUiPrefsStore((s) => s.sortOrder);
  const setSort = useUiPrefsStore((s) => s.setSort);

  const [cores, setCores] = useState<CoreInfo[]>([]);
  const [filtersOpen, setFiltersOpen] = useState(false);
  const [draftSearch, setDraftSearch] = useState(searchQuery);

  useEffect(() => {
    void loadCoresCatalog().then(setCores);
  }, []);

  useEffect(() => {
    setDraftSearch(searchQuery);
  }, [searchQuery]);

  useEffect(() => {
    const t = window.setTimeout(() => {
      if (draftSearch !== searchQuery) setSearchQuery(draftSearch);
    }, 180);
    return () => window.clearTimeout(t);
  }, [draftSearch, searchQuery, setSearchQuery]);

  const engineOptions =
    cores.length > 0
      ? cores
      : DEFAULT_ENGINE_ORDER.map((id) => ({
          id,
          label: engineLabel(id),
          capabilities: {} as CoreInfo['capabilities'],
        }));

  const tags = showStory ? popularTags ?? collectPopularTags(games, 24) : [];

  const extraFilterCount =
    (workStatusFilter !== 'all' ? 1 : 0) +
    tagFilters.length +
    (ratingFilter !== 'all' ? 1 : 0) +
    (hasUpdateOnly ? 1 : 0) +
    (unlinkedOnly ? 1 : 0);

  const activeChips = useMemo(() => {
    const chips: { key: string; label: string; clear: () => void }[] = [];
    if (searchQuery.trim()) {
      chips.push({
        key: 'q',
        label: `“${searchQuery.trim()}”`,
        clear: () => {
          setDraftSearch('');
          setSearchQuery('');
        },
      });
    }
    if (statusFilter !== 'all') {
      const lab = READING_OPTIONS.find((o) => o.value === statusFilter)?.label ?? statusFilter;
      chips.push({ key: 'status', label: lab, clear: () => setStatusFilter('all') });
    }
    if (engineFilter !== 'all') {
      chips.push({
        key: 'engine',
        label: engineLabel(engineFilter as import('../types').EngineId),
        clear: () => setEngineFilter('all'),
      });
    }
    if (workStatusFilter !== 'all') {
      chips.push({
        key: 'work',
        label: workLabel(workStatusFilter as WorkStatus),
        clear: () => setWorkStatusFilter('all'),
      });
    }
    for (const tag of tagFilters) {
      chips.push({
        key: `tag-${tag}`,
        label: tag,
        clear: () => toggleTagFilter(tag),
      });
    }
    if (ratingFilter !== 'all') {
      const lab =
        ratingFilter === 'rated'
          ? 'Rated'
          : ratingFilter === 'unrated'
            ? 'Unrated'
            : `${ratingFilter}+ stars`;
      chips.push({ key: 'rating', label: lab, clear: () => setRatingFilter('all') });
    }
    if (hasUpdateOnly) {
      chips.push({ key: 'upd', label: 'Has an update', clear: () => setHasUpdateOnly(false) });
    }
    if (unlinkedOnly) {
      chips.push({ key: 'unlinked', label: 'Not linked to VNDB', clear: () => setUnlinkedOnly(false) });
    }
    return chips;
  }, [
    searchQuery,
    statusFilter,
    engineFilter,
    workStatusFilter,
    tagFilters,
    ratingFilter,
    hasUpdateOnly,
    unlinkedOnly,
    setSearchQuery,
    setStatusFilter,
    setEngineFilter,
    setWorkStatusFilter,
    toggleTagFilter,
    setRatingFilter,
    setHasUpdateOnly,
    setUnlinkedOnly,
  ]);

  return (
    <div className="toolbar-wrap">
      <div className="toolbar">
        <label className="toolbar-search">
          <span className="sr-only">{showStory ? 'Search titles, authors, tags' : 'Search titles and authors'}</span>
          <input
            id="shelf-search"
            type="search"
            autoComplete="off"
            autoCorrect="off"
            spellCheck={false}
            placeholder={showStory ? "Search titles, authors, tags…" : "Search titles and authors…"}
            value={draftSearch}
            onChange={(e) => setDraftSearch(e.target.value)}
            onKeyDown={(e) => {
              // Shortcuts are off while typing, so there has to be a key that leaves.
              if (e.key !== 'Escape') return;
              e.preventDefault();
              e.currentTarget.blur();
            }}
          />
        </label>

        <div className="toolbar-filters">
          <select
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value)}
            className="filter-select"
            aria-label="Your reading"
          >
            <option value="all">Any status</option>
            {READING_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>

          <select
            value={engineFilter}
            onChange={(e) => setEngineFilter(e.target.value)}
            className="filter-select"
            aria-label="Engine"
          >
            <option value="all">All engines</option>
            {engineOptions.map((c) => (
              <option key={c.id} value={c.id}>
                {c.label}
              </option>
            ))}
          </select>

          <select
            value={`${sortBy}-${sortOrder}`}
            onChange={(e) => {
              const [by, order] = e.target.value.split('-') as [SortField, 'asc' | 'desc'];
              setSort(by, order);
            }}
            className="filter-select"
            aria-label="Sort"
          >
            <option value="date_added-desc">Newest added</option>
            <option value="last_played-desc">Last opened first</option>
            <option value="last_played-asc">Last opened last</option>
            <option value="title-asc">Title A–Z</option>
            <option value="title-desc">Title Z–A</option>
            <option value="developer-asc">Developer A–Z</option>
            <option value="rating-desc">Top rated</option>
            <option value="play_time-desc">Most time read</option>
            <option value="play_time-asc">Least time read</option>
          </select>

          <button
            type="button"
            className={`toolbar-more-btn${filtersOpen ? ' is-on' : ''}`}
            onClick={() => setFiltersOpen((o) => !o)}
            aria-expanded={filtersOpen}
          >
            More{extraFilterCount > 0 ? ` · ${extraFilterCount}` : ''}
          </button>

          <div className="toolbar-view" role="group" aria-label="View mode">
            <button
              type="button"
              className={viewMode === 'grid' ? 'is-on' : ''}
              onClick={() => setViewMode('grid')}
              aria-pressed={viewMode === 'grid'}
            >
              Covers
            </button>
            <button
              type="button"
              className={viewMode === 'list' ? 'is-on' : ''}
              onClick={() => setViewMode('list')}
              aria-pressed={viewMode === 'list'}
            >
              List
            </button>
          </div>

          {typeof resultCount === 'number' && (
            <>
              <span className="toolbar-count" title="Matching titles" aria-hidden>
                {resultCount}
              </span>
              <span className="sr-only" role="status">
                {resultCount} matching {resultCount === 1 ? 'title' : 'titles'}
              </span>
            </>
          )}
        </div>
      </div>

      {filtersOpen && (
        <div className="toolbar-panel" role="region" aria-label="More filters">
          <div className="toolbar-panel-row">
            <label>
              Game status
              <select
                value={workStatusFilter}
                onChange={(e) => setWorkStatusFilter(e.target.value)}
                className="filter-select"
              >
                <option value="all">Any</option>
                {WORK_OPTIONS.map((opt) => (
                  <option key={opt.value} value={opt.value}>
                    {opt.label}
                  </option>
                ))}
              </select>
            </label>
            <label>
              Rating
              <select
                value={ratingFilter}
                onChange={(e) => setRatingFilter(e.target.value as RatingFilter)}
                className="filter-select"
              >
                <option value="all">Any</option>
                <option value="rated">Has rating</option>
                <option value="unrated">Unrated</option>
                <option value="3">3+ stars</option>
                <option value="4">4+ stars</option>
                <option value="5">5 stars</option>
              </select>
            </label>
            <label className="toolbar-check">
              <input
                type="checkbox"
                checked={hasUpdateOnly}
                onChange={(e) => setHasUpdateOnly(e.target.checked)}
              />
              Has an update
            </label>
            <label className="toolbar-check">
              <input
                type="checkbox"
                checked={unlinkedOnly}
                onChange={(e) => setUnlinkedOnly(e.target.checked)}
              />
              Not linked to VNDB
            </label>
          </div>
          {tags.length > 0 && (
            <div className="toolbar-tags" aria-label="Popular tags">
              {tags.map(({ tag, count }) => (
                <button
                  key={tag}
                  type="button"
                  className={`tag-chip${tagFilters.includes(tag) ? ' is-on' : ''}`}
                  onClick={() => toggleTagFilter(tag)}
                >
                  {tag}
                  <span>{count}</span>
                </button>
              ))}
              {tagFilters.length > 0 && (
                <button
                  type="button"
                  className="tag-chip tag-clear"
                  onClick={() => setTagFilters([])}
                >
                  Clear tags
                </button>
              )}
            </div>
          )}
        </div>
      )}

      {activeChips.length > 0 && (
        <div className="filter-chips" aria-label="Active filters">
          {activeChips.map((c) => (
            <button key={c.key} type="button" className="filter-chip" onClick={c.clear}>
              {c.label}
              <IconX size={11} aria-hidden />
            </button>
          ))}
            <button type="button" className="filter-chip filter-chip-clear" onClick={clearFilters}>
              Clear filters
            </button>
        </div>
      )}
    </div>
  );
}

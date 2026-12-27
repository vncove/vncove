// Sample library for the website library screenshot only. The app and its tests keep
// using src/data/mockData.ts; scripts/site-showcase/vite.config.ts swaps this
// module in. Covers are demo layouts using CC0 photos credited in ART in scripts/build-site.mjs.
import type { Game, GameCharacter, GameRoute, GameRouteChoice, ReadingSession, RouteMap, SaveSlot } from '../../src/types';
import {
  MOCK_CHARACTERS as BASE_CHARACTERS,
  MOCK_GAMES as BASE_GAMES,
  MOCK_ROUTE_GUIDE as BASE_GUIDE,
  MOCK_SAVES as BASE_SAVES,
} from '../../src/data/mockData';

export * from '../../src/data/mockData';

interface Showcase {
  id: string;
  title: string;
  cover: string;
  status: Game['status'];
  tags: string[];
  note?: string;
  /** Hours read, and the length the reader set. */
  hours: number;
  length: number;
  played: string | null;
}

const SHOWCASE: Showcase[] = [
  { id: '1', status: 'reading', note: '1-2 is right before Mira opens the letter', hours: 3.25, length: 8, played: '2026-08-24', title: 'Letters from the Lagoon', cover: 'lagoon.jpg', tags: ['mystery', 'romance'] },
  { id: '8', status: 'reading', note: 'who picked up the second time?', hours: 5.5, length: 12, played: '2026-12-13', title: 'Late Signal', cover: 'signal.jpg', tags: ['psychological horror', 'story rich'] },
  { id: '5', status: 'reading', note: 'caught up through ch. 3', hours: 2, length: 6, played: '2026-12-06', title: 'Platform Seven', cover: 'platform.jpg', tags: ['fantasy', 'adventure'] },
  { id: '2', status: 'finished', note: 'Already tried telling him about the footprints.', hours: 9.5, length: 9.5, played: '2026-11-29', title: 'A Quiet Winter', cover: 'winter.jpg', tags: ['thriller', 'mystery'] },
  { id: '3', status: 'finished', note: 'Missed the last ferry again.', hours: 4, length: 4, played: '2026-10-18', title: 'Across the Sound', cover: 'sound.jpg', tags: ['fairy tale'] },
  { id: '6', status: 'finished', hours: 14, length: 14, played: '2026-09-27', title: 'Hollow Wood', cover: 'hollow.jpg', tags: ['horror', 'strategy'] },
  { id: '4', status: 'on_hold', note: 'Sam’s route after this one', hours: 6, length: 15, played: '2026-07-12', title: 'All Through August', cover: 'august.jpg', tags: ['romance', 'yuri'] },
  { id: '7', status: 'unread', hours: 0, length: 5, played: null, title: 'Table for Two', cover: 'table.jpg', tags: ['slice of life'] },
];

export const MOCK_GAMES: Game[] = SHOWCASE.map((s, i) => {
  const base = BASE_GAMES.find((g) => g.id === s.id);
  if (!base) throw new Error(`No mock game ${s.id}`);
  return {
    ...base,
    play_time_secs: s.hours * 3600,
    length_override_minutes: s.length * 60,
    sandboxed: false,
    title: s.title,
    status: s.status,
    rating: null,
    dev_status: ['5', '7'].includes(s.id) ? 'in_development' : 'completed',
    path: `/Games/${s.title}`,
    developer: null,
    engine: 'renpy',
    cover_image: `/site/art/covers/${s.cover}`,
    date_added: `2026-06-${String(28 - i).padStart(2, '0')}T18:00:00Z`,
    last_played: s.played && `${s.played}T20:00:00Z`,
    itch_url: null,
    patreon_url: null,
    vndb_id: null,
    vndb_rating: null,
    vndb_description: null,
    notes: s.note ?? null,
    version: null,
    tags: s.tags,
  };
});

// Illustrative reader entries only. Avoid the base fixture’s unrelated plot and cast.
export const MOCK_SESSIONS: ReadingSession[] = [
  { id: 'day-2', game_id: '1', started_at: '2026-08-24T18:30:00Z', ended_at: '2026-08-24T20:00:00Z', duration_secs: 5400, notes: 'Asked for the letter back. She took the last boat home. Next time, let her read it.' },
  { id: 'day-1', game_id: '1', started_at: '2026-08-23T18:15:00Z', ended_at: '2026-08-23T20:00:00Z', duration_secs: 6300, notes: '1-2 is right before Mira opens the letter.' },
];

export const MOCK_CHARACTERS: GameCharacter[] = [
  {
    ...BASE_CHARACTERS[0], id: 'mira', game_id: '1', vndb_id: null, name: 'Mira', original_name: null, voice_actor: null,
    description: null, image_url: null, blood_type: null, height: null, notes: null, aliases: null, user_notes: null, is_met: true,
  },
];

const ending = (id: string, route_name: string, ending_type: string, over: Partial<GameRoute> = {}): GameRoute => ({
  id, game_id: '1', route_name, character_id: 'mira', ending_type, status: 'unlocked', sort_order: 0, notes: null,
  save_file_path: null, save_slot_id: null, save_name: null, save_checkpoint_type: null, is_spoiler: false, ...over,
});

export const MOCK_ROUTES: GameRoute[] = [
  ending('sealed', 'The Sealed Letter', 'normal', { status: 'completed', sort_order: 0 }),
  ending('minute', 'One More Minute', 'good', { sort_order: 1 }),
  ending('hidden', 'What the Tide Kept', 'true', { sort_order: 2, is_spoiler: true }),
];

const choice = (id: string, route_id: string, choice_text: string, consequence_notes: string | null, sort_order: number): GameRouteChoice => ({
  id, game_id: '1', route_id, character_id: 'mira', choice_text, choice_type: 'route_lock', consequence_notes,
  save_slot_id: '1-2', sort_order,
});

export const MOCK_ROUTE_CHOICES: GameRouteChoice[] = [
  choice('back', 'sealed', 'Ask for it back', 'Mira hands it over and takes the last boat home.', 0),
  choice('read', 'minute', 'Let her read it', null, 1),
];

// The base guide describes an unrelated game, so these samples have none.
export const MOCK_ROUTE_GUIDE: RouteMap = { ...BASE_GUIDE, routes: [], decisions: [], progress_found: false, seen_total: 0 };

export const MOCK_SAVES: SaveSlot[] = [
  {
    ...BASE_SAVES[0], slot_name: 'auto-1', load_slot_id: 'auto-1', file_path: '/Saves/auto-1.save', display_name: 'Chapter 2',
    timestamp: '2026-08-24T19:50:00Z', play_time_secs: 11400, size_bytes: 412000, screenshot: null,
  },
  {
    ...BASE_SAVES[1], display_name: 'Chapter 1',
    timestamp: '2026-08-23T19:55:00Z', play_time_secs: 6240, size_bytes: 398000, screenshot: null,
  },
];

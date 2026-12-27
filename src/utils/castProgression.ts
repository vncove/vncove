import { GameCharacter } from '../types';

export function hasEncounterTracking(c: GameCharacter): boolean {
  // Local scans can contain the entire story before the first save exists.
  // A VNDB-only cast still has no local encounter tracking.
  return (c.is_met && c.role !== 'protagonist') ||
    !!c.notes?.includes('Progress: Save dialogue') ||
    (c.id.includes('-local-') && !c.vndb_id && !!c.notes?.includes("Ren'Py var:"));
}

/** Where the Characters tab remembers a reader's Progression Mode choice for a game. */
export const progressionKey = (gameId: string) => `vncove.cast.progression.${gameId}`;

/**
 * Whether characters the reader hasn't met should stay hidden for this game.
 * An explicit choice wins; otherwise it is on once something tracks who has been met.
 */
export function progressionModeFor(gameId: string, characters: GameCharacter[]): boolean {
  try {
    const raw = localStorage.getItem(progressionKey(gameId));
    if (raw !== null) return raw === '1';
  } catch {
    /* storage unavailable */
  }
  return characters.some(hasEncounterTracking);
}

/** True when this character's name, portrait and art should not be shown yet. */
export function isCharacterConcealed(c: GameCharacter, progressionMode: boolean): boolean {
  return progressionMode && !c.is_met && c.role !== 'protagonist';
}

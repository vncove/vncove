import type { SaveLocation, SaveLocationKind, SavesListing } from '../types';

/** The backend lists saves newest first, down to the sub-second, so the first match is the latest. */
export function latestPlayableSlot(listing: SavesListing | null | undefined): string | null {
  return listing?.slots.find((slot) => !slot.is_backup && slot.kind !== 'persistent' && slot.load_slot_id)
    ?.load_slot_id ?? null;
}

/** What a sandboxed title's pages say about where its saves are. */
export interface SandboxSaveCopy {
  /** Short label for the title chip and the Saves page. */
  label: string;
  /** One or two sentences saying what VNCove found. */
  detail: string;
  /** Saves are `inside` the sandbox, `outside` it on the host, or neither claim applies. */
  tone: 'inside' | 'outside' | 'neutral';
}

const SANDBOX_SAVE_COPY: Record<SaveLocationKind | 'unknown', SandboxSaveCopy> = {
  sandbox: {
    label: 'Saves in VNCove',
    detail: 'This title’s latest save is inside its VNCove sandbox.',
    tone: 'inside',
  },
  host: {
    label: 'Saves in system folder',
    detail: 'This title’s latest save is in a system folder outside VNCove. The game can’t see it while the sandbox is on.',
    tone: 'outside',
  },
  game_folder: {
    label: 'Saves in game folder',
    detail: 'Sandbox is on, but this title’s latest save was found inside its game folder.',
    tone: 'neutral',
  },
  unknown: {
    label: 'No saves found yet',
    detail: 'VNCove hasn’t found any saves of this title yet.',
    tone: 'neutral',
  },
};

/**
 * Wording for a sandboxed title, chosen by where its newest save was found and not by the
 * sandbox setting: saves from before the sandbox was on can be anywhere.
 */
export function sandboxSaveCopy(location: SaveLocation | null | undefined): SandboxSaveCopy {
  return SANDBOX_SAVE_COPY[location?.kind ?? 'unknown'] ?? SANDBOX_SAVE_COPY.unknown;
}

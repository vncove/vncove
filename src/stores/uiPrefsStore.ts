export const spoilerLabels = {
  covers: 'Cover art',
  story: 'Synopsis, tags and related games',
  cast: 'Characters and portraits',
  routes: 'Routes, endings and choices',
  art: 'Art Shelf previews',
  music: 'Track names and folders',
  saves: 'Save names and screenshots',
  dialogue: 'Translation samples',
} as const;
export type SpoilerGroup = keyof typeof spoilerLabels;
type SpoilerAccess = Partial<Record<SpoilerGroup, boolean>>;

export const spoilerGroups = Object.keys(spoilerLabels) as SpoilerGroup[];
export const spoilerLevels: Record<string, SpoilerAccess> = {
  Strict: {},
  Balanced: { covers: true, cast: true },
  Light: { covers: true, cast: true, saves: true, music: true },
  Off: Object.fromEntries(spoilerGroups.map(group => [group, true])),
};

import { create } from 'zustand';
import { persist } from 'zustand/middleware';
import type { SortField } from '../utils/libraryFilter';
import type { KeepOldVersionsPolicy } from '../types';

const MIN_SCALE = 0.9;
const MAX_SCALE = 1.4;

export type ViewMode = 'grid' | 'list';

/** Supported cloud save sync modes (platform-agnostic external folder or third-party compatible layouts). */
export type CloudSyncPlatform = 'external_folder' | 'spark';

/** Hours between background library update checks. */
export type UpdateCheckIntervalHours = 6 | 12 | 24 | 48 | 168;

export const UPDATE_CHECK_INTERVAL_OPTIONS: {
  hours: UpdateCheckIntervalHours;
  label: string;
}[] = [
  { hours: 6, label: 'Every 6 hours' },
  { hours: 12, label: 'Every 12 hours' },
  { hours: 24, label: 'Once a day' },
  { hours: 48, label: 'Every 2 days' },
  { hours: 168, label: 'Once a week' },
];

interface UiPrefsState {
  uiScale: number;
  minimizeOnLaunch: boolean;
  viewMode: ViewMode;
  sortBy: SortField;
  sortOrder: 'asc' | 'desc';
  /** When true, VNCove periodically checks titles with checkable source links. */
  autoCheckUpdates: boolean;
  autoCheckUpdatesIntervalHours: UpdateCheckIntervalHours;
  /** Default policy when updating games: 'ask' | 'always' | 'never' */
  defaultKeepOldVersions: KeepOldVersionsPolicy;
  /** ISO timestamp of last successful automatic batch check. */
  lastAutoUpdateCheckAt: string | null;
  spoilerVersion: number;
  spoilerAccess: SpoilerAccess;
  setSpoilerAccess: (access: SpoilerAccess) => void;
  hasCompletedSetup: boolean;
  isSetupWizardOpen: boolean;
  isHelpModalOpen: boolean;
  /** Cloud save sync is opt-in and disabled by default. */
  cloudSyncEnabled: boolean;
  cloudSyncPlatform: CloudSyncPlatform;
  /** Custom sync folder path; empty string uses the platform's default folder. */
  cloudSyncPath: string;
  setUiScale: (n: number) => void;
  setMinimizeOnLaunch: (v: boolean) => void;
  setViewMode: (mode: ViewMode) => void;
  setSort: (by: SortField, order: 'asc' | 'desc') => void;
  setAutoCheckUpdates: (v: boolean) => void;
  setDefaultKeepOldVersions: (policy: KeepOldVersionsPolicy) => void;
  setAutoCheckUpdatesIntervalHours: (h: UpdateCheckIntervalHours) => void;
  setLastAutoUpdateCheckAt: (iso: string | null) => void;
  setHasCompletedSetup: (v: boolean) => void;
  openSetupWizard: () => void;
  closeSetupWizard: () => void;
  openHelpModal: () => void;
  closeHelpModal: () => void;
  setCloudSyncEnabled: (v: boolean) => void;
  setCloudSyncPlatform: (p: CloudSyncPlatform) => void;
  setCloudSyncPath: (path: string) => void;
}

function clampScale(n: number) {
  const rounded = Math.round(n * 20) / 20;
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, rounded));
}

function normalizeIntervalHours(n: unknown): UpdateCheckIntervalHours {
  const allowed: UpdateCheckIntervalHours[] = [6, 12, 24, 48, 168];
  const num = typeof n === 'number' ? n : Number(n);
  return (allowed.includes(num as UpdateCheckIntervalHours)
    ? num
    : 24) as UpdateCheckIntervalHours;
}

export function applyUiScale(uiScale: number) {
  if (typeof document === 'undefined') return;
  const scale = clampScale(uiScale);
  const root = document.documentElement;
  root.style.setProperty('--ui-scale', String(scale));
  const supportsZoom = 'zoom' in root.style;
  if (supportsZoom) {
    try {
      (root.style as CSSStyleDeclaration & { zoom?: string }).zoom = String(scale);
      root.style.fontSize = '14px';
      return;
    } catch {
      /* fallback to font-size below */
    }
  }
  root.style.fontSize = `calc(14px * ${scale})`;
}

export const useUiPrefsStore = create<UiPrefsState>()(
  persist(
    (set) => ({
      uiScale: 1,
      minimizeOnLaunch: false,
      viewMode: 'grid',
      sortBy: 'date_added',
      sortOrder: 'desc',
      autoCheckUpdates: false,
      autoCheckUpdatesIntervalHours: 24,
      defaultKeepOldVersions: 'ask',
      lastAutoUpdateCheckAt: null,
      spoilerVersion: 2,
      spoilerAccess: spoilerLevels.Balanced,
      setSpoilerAccess: (spoilerAccess) => set({ spoilerAccess }),
      hasCompletedSetup: false,
      isSetupWizardOpen: false,
      isHelpModalOpen: false,
      cloudSyncEnabled: false,
      cloudSyncPlatform: 'external_folder',
      cloudSyncPath: '',
      setUiScale: (n) => {
        const uiScale = clampScale(n);
        applyUiScale(uiScale);
        set({ uiScale });
      },
      setMinimizeOnLaunch: (minimizeOnLaunch) => set({ minimizeOnLaunch }),
      setViewMode: (viewMode) => set({ viewMode }),
      setSort: (sortBy, sortOrder) => set({ sortBy, sortOrder }),
      setAutoCheckUpdates: (autoCheckUpdates) => set({ autoCheckUpdates }),
      setDefaultKeepOldVersions: (defaultKeepOldVersions) => set({ defaultKeepOldVersions }),
      setAutoCheckUpdatesIntervalHours: (hours) =>
        set({ autoCheckUpdatesIntervalHours: normalizeIntervalHours(hours) }),
      setLastAutoUpdateCheckAt: (lastAutoUpdateCheckAt) => set({ lastAutoUpdateCheckAt }),
      setHasCompletedSetup: (hasCompletedSetup) => set({ hasCompletedSetup }),
      openSetupWizard: () => set({ isSetupWizardOpen: true }),
      closeSetupWizard: () => set({ isSetupWizardOpen: false }),
      openHelpModal: () => set({ isHelpModalOpen: true }),
      closeHelpModal: () => set({ isHelpModalOpen: false }),
      setCloudSyncEnabled: (cloudSyncEnabled) => set({ cloudSyncEnabled }),
      setCloudSyncPlatform: (cloudSyncPlatform) => set(state =>
        state.cloudSyncPlatform === cloudSyncPlatform ? state : { cloudSyncPlatform, cloudSyncPath: '' }
      ),
      setCloudSyncPath: (cloudSyncPath) => set({ cloudSyncPath }),
    }),
    {
      name: 'vncove-ui-prefs',
      merge: (persisted, current) => {
        const p = (persisted || {}) as Partial<UiPrefsState>;
        return {
          ...current,
          ...p,
          spoilerVersion: 2,
          // Migrate the old Balanced preset once. A custom covers-only selection must stay custom.
          spoilerAccess: p.spoilerAccess === undefined ||
            (!p.spoilerVersion && p.spoilerAccess?.covers === true && Object.keys(p.spoilerAccess).length === 1)
            ? spoilerLevels.Balanced : Object.fromEntries(Object.keys(spoilerLabels)
            .filter(key => p.spoilerAccess?.[key as SpoilerGroup] === true)
            .map(key => [key, true])),
          autoCheckUpdates: Boolean(p.autoCheckUpdates ?? current.autoCheckUpdates),
          autoCheckUpdatesIntervalHours: normalizeIntervalHours(
            p.autoCheckUpdatesIntervalHours ?? current.autoCheckUpdatesIntervalHours
          ),
          defaultKeepOldVersions:
            p.defaultKeepOldVersions === 'always' ||
            p.defaultKeepOldVersions === 'never' ||
            p.defaultKeepOldVersions === 'ask'
              ? p.defaultKeepOldVersions
              : 'ask',
          lastAutoUpdateCheckAt: p.lastAutoUpdateCheckAt ?? null,
          hasCompletedSetup: Boolean(p.hasCompletedSetup ?? false),
          cloudSyncEnabled: Boolean(p.cloudSyncEnabled ?? false),
          cloudSyncPlatform:
            p.cloudSyncPlatform === 'spark' || p.cloudSyncPlatform === 'external_folder'
              ? p.cloudSyncPlatform
              : 'external_folder',
          cloudSyncPath: typeof p.cloudSyncPath === 'string' ? p.cloudSyncPath : '',
          isSetupWizardOpen: false,
          isHelpModalOpen: false,
        };
      },
      onRehydrateStorage: () => (state) => {
        if (state?.uiScale != null) applyUiScale(state.uiScale);
        if (state && !state.hasCompletedSetup) {
          state.openSetupWizard();
        }
      },
    }
  )
);

export const UI_SCALE_MIN = MIN_SCALE;
export const UI_SCALE_MAX = MAX_SCALE;

import { useUiPrefsStore, type CloudSyncPlatform } from '../stores/uiPrefsStore';
import { isICloudSyncSupported } from './paths';

type SyncPreferences = {
  cloudSyncEnabled: boolean;
  cloudSyncPlatform: CloudSyncPlatform;
  cloudSyncPath: string;
};

function destination(prefs: SyncPreferences) {
  const isSpark = prefs.cloudSyncPlatform === 'spark';
  const customPath = prefs.cloudSyncPath.trim() ? prefs.cloudSyncPath : null;
  return {
    // Only Spark can auto-detect its root. An unconfigured external folder must
    // never fall through to the user's iCloud Drive.
    enabled: isICloudSyncSupported() && prefs.cloudSyncEnabled && (isSpark || !!customPath),
    isSpark,
    customPath,
  };
}

export function getCloudSync() {
  return destination(useUiPrefsStore.getState());
}

export function useCloudSync() {
  return destination({
    cloudSyncEnabled: useUiPrefsStore(s => s.cloudSyncEnabled),
    cloudSyncPlatform: useUiPrefsStore(s => s.cloudSyncPlatform),
    cloudSyncPath: useUiPrefsStore(s => s.cloudSyncPath),
  });
}

/** Said before every sync. Saves have no record of being deleted, except by a restore in VNCove. */
export const SYNC_WARNING =
  'Newer copies replace older ones after a backup. A slot deleted on one device comes back if the other device still has it, unless a restore here removed it.';

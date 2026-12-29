import { useEffect, useState } from 'react';
import { safeInvoke } from '../hooks/useTauri';
import type { SyncFolder } from '../types';

/** Says which folder VNCove uses, if that isn't plain from the sync folder that the reader chose. */
export function SyncFolderNote({ path }: { path: string | null }) {
  const [folder, setFolder] = useState<SyncFolder | null>(null);

  useEffect(() => {
    let isCurrent = true;
    setFolder(null);
    if (!path) return;
    void safeInvoke<SyncFolder | null>('get_sync_folder', { path })
      .then((found) => {
        if (isCurrent) setFolder(found);
      })
      // What is wrong with the folder is said where it is used.
      .catch(() => {});
    return () => {
      isCurrent = false;
    };
  }, [path]);

  if (folder?.unseen) {
    return (
      <p className="settings-help" role="note">
        <strong>There are saves in two folders.</strong> VNCove uses {folder.path} and doesn’t see the saves in{' '}
        {folder.unseen}. To use those instead, choose that folder as the sync folder in Settings. To use both, move
        the game folders into one of the two.
      </p>
    );
  }
  if (!folder?.is_inner) return null;
  return (
    <p className="settings-help" role="note">
      VNCove uses the Saves folder in it: {folder.path}
    </p>
  );
}

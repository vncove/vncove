import { isTauri } from '../hooks/useTauri';

export interface SdkProgress {
  message: string;
  /** Null while the size isn’t known. */
  pct: number | null;
}

/** Follow the download of a Ren’Py SDK. Returns how to stop. */
export function onSdkProgress(show: (progress: SdkProgress) => void): () => void {
  if (!isTauri()) return () => {};
  let stopped = false;
  let unlisten: (() => void) | undefined;
  void (async () => {
    try {
      const { listen } = await import('@tauri-apps/api/event');
      const stop = await listen<{ done: number; total: number; message: string }>('sdk-download-progress', ({ payload }) => {
        if (!payload) return;
        const { done, total, message } = payload;
        show({ message, pct: total > 0 ? Math.min(100, Math.round((done / total) * 100)) : null });
      });
      if (stopped) stop();
      else unlisten = stop;
    } catch {
      /* browser */
    }
  })();
  return () => {
    stopped = true;
    unlisten?.();
  };
}

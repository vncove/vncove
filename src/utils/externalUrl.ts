import { isTauri } from '../hooks/useTauri';

/** The address when it is a complete http(s) link, otherwise null. */
export function safeExternalUrl(url: string | null | undefined): string | null {
  const trimmed = url?.trim();
  if (!trimmed) return null;
  try {
    const { protocol } = new URL(trimmed);
    return protocol === 'https:' || protocol === 'http:' ? trimmed : null;
  } catch {
    return null;
  }
}

/** Open a web address in the default browser. Any other kind of link is ignored. */
export async function openExternalUrl(url: string): Promise<void> {
  const safe = safeExternalUrl(url);
  if (!safe) return;
  if (isTauri()) {
    try {
      const { openUrl } = await import('@tauri-apps/plugin-opener');
      await openUrl(safe);
      return;
    } catch {
      /* fall through */
    }
  }
  window.open(safe, '_blank', 'noopener,noreferrer');
}

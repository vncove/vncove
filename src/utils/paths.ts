import { convertFileSrc } from '@tauri-apps/api/core';
import { isTauri, safeInvoke } from '../hooks/useTauri';

/** Convert an absolute filesystem cover path into a browser-usable URL. */
export function toAssetUrl(path: string | null | undefined): string | null {
  if (!path) return null;
  if (path.startsWith('http://') || path.startsWith('https://') || path.startsWith('data:') || path.startsWith('asset:')) {
    return path;
  }
  if (isTauri()) {
    try {
      return convertFileSrc(path);
    } catch {
      return path;
    }
  }
  return path;
}

export function formatError(err: unknown): string {
  if (err instanceof Error) return err.message;
  if (typeof err === 'string') return err;
  try {
    return JSON.stringify(err);
  } catch {
    return String(err);
  }
}

export function getPlatformName(): string {
  if (typeof navigator === 'undefined') return 'this device';
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes('mac') || ua.includes('darwin')) return 'this Mac';
  if (ua.includes('win')) return 'this PC';
  if (ua.includes('linux')) return 'this device';
  return 'this device';
}

export function getOsName(): string {
  if (typeof navigator === 'undefined') return 'Desktop';
  const ua = navigator.userAgent.toLowerCase();
  if (ua.includes('mac') || ua.includes('darwin')) return 'macOS';
  if (ua.includes('win')) return 'Windows';
  if (ua.includes('linux')) return 'Linux';
  return 'Desktop';
}

/** What this system calls opening a folder in its file manager. */
export function showInFileManager(): string {
  if (isPlatformMac()) return 'Show in Finder';
  return isPlatformWindows() ? 'Show in File Explorer' : 'Show in file manager';
}

export function isPlatformMac(): boolean {
  if (typeof navigator === 'undefined') return true;
  const ua = navigator.userAgent.toLowerCase();
  return ua.includes('mac') || ua.includes('darwin');
}

export function isPlatformWindows(): boolean {
  if (typeof navigator === 'undefined') return false;
  return navigator.userAgent.toLowerCase().includes('win');
}

export function isPlatformLinux(): boolean {
  if (typeof navigator === 'undefined') return false;
  const ua = navigator.userAgent.toLowerCase();
  return ua.includes('linux') && !ua.includes('android');
}

/** iCloud Drive save synchronization is implemented on macOS. */
export function isICloudSyncSupported(): boolean {
  return isPlatformMac();
}

export function isTranslationSupported(): boolean {
  return isPlatformMac();
}

export function looksLikeAbsolutePath(p: string): boolean {
  return p.startsWith('/') || /^[A-Za-z]:[\\/]/.test(p) || p.startsWith('\\\\');
}

/** Open or reveal a directory or file in the OS file manager (Finder / Explorer). */
export async function openInFileManager(path: string): Promise<void> {
  if (!path) return;
  if (isTauri()) {
    await safeInvoke('open_path_in_file_manager', { path });
  } else {
    try {
      await navigator.clipboard?.writeText(path);
    } catch {
      // ignore
    }
  }
}

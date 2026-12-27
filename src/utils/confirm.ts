import { isTauri } from '../hooks/useTauri';

export interface ConfirmOptions {
  title?: string;
  kind?: 'info' | 'warning' | 'error';
  okLabel?: string;
  cancelLabel?: string;
}

/**
 * Cross-platform confirmation dialog.
 *
 * Inside Tauri 2 (especially macOS WKWebView), synchronous `window.confirm` can
 * return immediately before the native sheet is dismissed. Using `@tauri-apps/plugin-dialog`'s
 * async `confirm()` guarantees we actually wait for the user's choice.
 */
export async function confirmAction(
  message: string,
  options: ConfirmOptions = {}
): Promise<boolean> {
  if (
    import.meta.env.MODE !== 'test' &&
    isTauri() &&
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window
  ) {
    try {
      const { confirm } = await import('@tauri-apps/plugin-dialog');
      const result = await confirm(message, {
        title: options.title ?? 'VNCove',
        kind: options.kind ?? 'warning',
        okLabel: options.okLabel,
        cancelLabel: options.cancelLabel,
      });
      if (typeof result === 'boolean') {
        return result;
      }
    } catch {
      // Fall back to window.confirm if the dialog plugin is unavailable
    }
  }
  return window.confirm(message);
}

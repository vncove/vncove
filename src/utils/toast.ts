/** Lightweight app-wide toast/alert bus (no window.alert). */

export type ToastKind = 'error' | 'info' | 'success';

export interface ToastMessage {
  id: number;
  kind: ToastKind;
  text: string;
}

type Listener = (toasts: ToastMessage[]) => void;

let seq = 1;
let toasts: ToastMessage[] = [];
const listeners = new Set<Listener>();

function emit() {
  const snapshot = [...toasts];
  listeners.forEach((l) => l(snapshot));
}

/** With `stays`, it goes only when the reader dismisses it. */
export function showToast(text: string, kind: ToastKind = 'error', { stays = false } = {}) {
  const id = seq++;
  toasts = [...toasts, { id, kind, text }];
  emit();
  if (!stays) window.setTimeout(() => dismissToast(id), kind === 'error' ? 8000 : 4000);
}

export function dismissToast(id: number) {
  toasts = toasts.filter((t) => t.id !== id);
  emit();
}

export function subscribeToasts(listener: Listener): () => void {
  listeners.add(listener);
  listener([...toasts]);
  return () => listeners.delete(listener);
}

/** After an update has backed up what the new version doesn't have. */
export function filesKeptMessage(count: number) {
  const files = count === 1 ? 'One file of the old version isn’t in the new one. It is' : `${count} files of the old version aren’t in the new one. They are`;
  return `Update installed. ${files} now in Saves, under Old files. If the game misses a save, look there first.`;
}

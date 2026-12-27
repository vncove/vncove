import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { dismissToast, filesKeptMessage, showToast, subscribeToasts, type ToastMessage } from './toast';

let shown: ToastMessage[] = [];
let stop: () => void;
beforeEach(() => {
  vi.useFakeTimers();
  stop = subscribeToasts((toasts) => { shown = toasts; });
});
afterEach(() => {
  stop();
  vi.useRealTimers();
});

test('a notice that has to be read stays until it is dismissed', () => {
  showToast('Passing');
  showToast('The previous version stays in /Games/Old', 'info', { stays: true });
  vi.advanceTimersByTime(60 * 60 * 1000);
  expect(shown.map((toast) => toast.text)).toEqual(['The previous version stays in /Games/Old']);
  dismissToast(shown[0].id);
  expect(shown).toEqual([]);
});

test('says where the files of an old version went', () => {
  expect(filesKeptMessage(1)).toMatch(/One file .* It is now in Saves, under Old files/);
  expect(filesKeptMessage(12)).toMatch(/12 files .* They are now in Saves, under Old files/);
});

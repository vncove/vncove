import { isTauri, safeInvoke } from '../hooks/useTauri';
import type { CountedFeature } from '../types';

/** Names an error may be reported by. The same list is in `telemetry/message.rs`. */
const FAULTS = [
  'Error', 'TypeError', 'RangeError', 'ReferenceError', 'SyntaxError', 'URIError', 'EvalError',
  'AggregateError', 'DOMException',
];

/** The part of a stack that lists places. Chromium puts the error's name and message before it. */
function placesIn(error: Error): string {
  let stack = error.stack ?? '';
  const told = error.message ? stack.indexOf(`: ${error.message}`) : -1;
  if (told >= 0 && !stack.slice(0, told).includes('\n')) stack = stack.slice(told + 2 + error.message.length);
  const first = stack.search(/^\s+at /m);
  return first > 0 ? stack.slice(first) : stack;
}

/** What VNCove may note about an error in the interface: its kind, and places in its own files. */
export function describeError(error: unknown): { fault: string; places: string[] } | null {
  // VNCove's own messages to the reader are plain text, and not a crash.
  if (!(error instanceof Error) && !(typeof DOMException !== 'undefined' && error instanceof DOMException)) return null;
  const fault = error instanceof Error && FAULTS.includes(error.name) ? error.name
    : typeof DOMException !== 'undefined' && error instanceof DOMException ? 'DOMException' : 'Error';
  const places = placesIn(error).match(/assets\/[\w-]+\.js:\d+:\d+(?=\)?$)/gm) ?? [];
  return { fault, places: places.slice(0, 8) };
}

export function noteInterfaceError(error: unknown) {
  const noted = describeError(error);
  if (noted && isTauri()) void safeInvoke('note_interface_error', noted).catch(() => {});
}

/** Notes errors that nothing else handles. */
export function watchInterfaceErrors() {
  window.addEventListener('error', (event) => noteInterfaceError(event.error));
  window.addEventListener('unhandledrejection', (event) => noteInterfaceError(event.reason));
}

const FEATURES: [RegExp, CountedFeature][] = [
  [/^\/game\/[^/]+\/saves$/, 'save_manager'],
  [/^\/game\/[^/]+\/art$/, 'art_shelf'],
  [/^\/game\/[^/]+\/music$/, 'music_shelf'],
  [/^\/game\/[^/]+\/translate$/, 'translate'],
  [/^\/journal$/, 'journal'],
];

/** Which counted part of VNCove a page is. The address itself holds a title's ID and isn't sent. */
export function featureOf(pathname: string): CountedFeature | null {
  return FEATURES.find(([page]) => page.test(pathname))?.[1] ?? null;
}

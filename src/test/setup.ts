import '@testing-library/jest-dom/vitest';

// Polyfills / mocks for Tauri environment in Node/jsdom
if (typeof window !== 'undefined') {
  // Node reads its language data, and jsdom its default styles, when they are first asked for. At the
  // start of a run on Windows that has taken seconds. Here it doesn't count against the time limit of
  // the first test in a file.
  (1000).toLocaleString();
  new Date().toLocaleDateString();
  window.getComputedStyle(document.documentElement);

  // Mock window.__TAURI_INTERNALS__ if needed
  (window as unknown as { __TAURI_INTERNALS__?: Record<string, unknown> }).__TAURI_INTERNALS__ = {
    ipc: () => Promise.resolve(),
    invoke: () => Promise.resolve(),
    transformCallback: () => 0,
    metadata: {
      currentWindow: { label: 'main' },
    },
  };
}

import '@testing-library/jest-dom/vitest';

// Polyfills / mocks for Tauri environment in Node/jsdom
if (typeof window !== 'undefined') {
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

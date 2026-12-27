/// <reference types="vitest" />
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// @ts-expect-error process is a nodejs global
const host = process.env.TAURI_DEV_HOST;

// https://vite.dev/config/
export default defineConfig(async () => ({
  plugins: [react()],
  test: {
    globals: true,
    environment: 'jsdom',
    setupFiles: './src/test/setup.ts',
    // `.claude` can hold other copies of the source, whose tests don't belong here.
    exclude: ['**/node_modules/**', '**/dist/**', '.claude/**', 'src-tauri/**'],
  },
  build: {
    // Pinned to the default browser floor of Vite 7. Vite 8's default needs
    // Safari 16.4, and VNCove runs in the system webview (WKWebView, WebKitGTK),
    // which can be older. Raise this on purpose, not as part of a Vite upgrade.
    target: ["chrome107", "edge107", "firefox104", "safari16"],
  },

  // Vite options tailored for Tauri development and only applied in `tauri dev` or `tauri build`
  //
  // 1. prevent Vite from obscuring rust errors
  clearScreen: false,
  // 2. tauri expects a fixed port, fail if that port is not available
  server: {
    port: 1420,
    strictPort: true,
    // Prefer IPv4 — WKWebView often resolves `localhost` to 127.0.0.1; Vite's
    // default localhost bind can be IPv6-only and leave the window blank.
    host: host || "127.0.0.1",
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      // 3. tell Vite to ignore watching `src-tauri`
      ignored: ["**/src-tauri/**"],
    },
  },
}));

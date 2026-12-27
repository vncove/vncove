// Render the same SVG components as the desktop app at build time.
// No React, Vite client or icon bundle ships with the static pages.
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { createServer } from 'vite';
import { fileURLToPath } from 'node:url';

const server = await createServer({
  root: fileURLToPath(new URL('../', import.meta.url)),
  configFile: false,
  server: { middlewareMode: true, hmr: false, watch: null },
  optimizeDeps: { noDiscovery: true },
  oxc: { jsx: { runtime: 'automatic' } },
});
let icons;
try {
  icons = await server.ssrLoadModule('/src/components/Icons.tsx');
} finally {
  await server.close();
}

const topics = {
  index: 'Guide', install: 'DropTray', 'first-library': 'Folder',
  'renpy-on-mac': 'Desktop', 'backup-before-a-choice': 'ShieldCheck',
  'chapter-updates': 'Refresh', 'move-computers': 'Package',
  library: 'Books', 'game-page': 'Play', 'routes-and-journal': 'GitBranch',
  'save-manager': 'Save', 'spark-sync': 'Cloud', 'reading-tools': 'Music',
  settings: 'Settings', engines: 'Gamepad', 'renpy-saves': 'Folder', shortcuts: 'Zap', privacy: 'Lock',
  troubleshooting: 'HelpCircle', contributing: 'Edit', license: 'Scale',
  credits: 'Star',
  developers: 'Package',
};

export function topicIcon(slug) {
  const icon = icons['Icon' + topics[slug]];
  if (!icon) throw new Error('Missing guide icon for ' + slug);
  return renderToStaticMarkup(createElement(icon, { size: 32, className: 'topic-icon' }));
}

import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

// Include flags, keycaps and common text glyphs used as substitute icons.
// Keep ordinary prose punctuation and keyboard shortcut labels available.
const icon = /[\p{Extended_Pictographic}\p{Regional_Indicator}\p{Emoji_Modifier}\uFE0F\u20E3✓✔✕✖▸▶◀▲▼●◆✦✧]/u;

function decode(line) {
  return line.replace(/\\u\{([\da-f]+)\}|\\u([\da-f]{4})|&#x([\da-f]+);|&#(\d+);/gi,
    (match, point, unit, hex, decimal) => {
      const value = decimal ? Number(decimal) : parseInt(point || unit || hex, 16);
      return value <= 0x10ffff ? String.fromCodePoint(value) : match;
    });
}

test('app sources use custom icons without emoji or symbol substitutes', () => {
  const files = ['index.html'];
  for (const root of ['src', 'public', 'src-tauri/src']) {
    for (const path of readdirSync(root, { recursive: true })) {
      if (/\.(?:[cm]?[jt]sx?|css|html|svg|rs|json)$/.test(path) && !/\.test\./.test(path)) {
        files.push(join(root, path));
      }
    }
  }
  const violations = [];
  for (const file of files) {
    readFileSync(file, 'utf8').split('\n').forEach((line, index) => {
      if (line.trimStart().startsWith('//')) return;
      const source = file.endsWith('.css')
        ? line.replace(/\\([a-f\d]{1,6})\s?/gi, (_, hex) => `&#x${hex};`)
        : line;
      if (icon.test(decode(source))) {
        violations.push(`${file}:${index + 1} use a custom SVG or text label`);
      }
    });
  }
  expect(violations).toEqual([]);
});

test('app dependencies exclude common third-party icon sets', () => {
  const { dependencies, devDependencies } = JSON.parse(readFileSync('package.json', 'utf8'));
  const packs = /^(?:lucide(?:-react)?|react-icons|bootstrap-icons|font-awesome|@(?:fortawesome|heroicons|phosphor-icons|iconify|iconify-json)\/.+|@(?:tabler|radix-ui|mui)\/.*icons.*)$/;
  expect(Object.keys({ ...dependencies, ...devDependencies }).filter(name => packs.test(name))).toEqual([]);
});

test('shared icons render inside their bounds and stay hidden from screen readers', async () => {
  const { createElement } = await import('react');
  const { renderToStaticMarkup } = await import('react-dom/server');
  const { Resvg } = await import('@resvg/resvg-js');
  const icons = await import('../components/Icons');

  for (const [name, Icon] of Object.entries(icons)) {
    const variants = ['IconFlame', 'IconStar'].includes(name) ? [false, true] : [undefined];
    for (const filled of variants) {
      const label = filled ? name + ' filled' : name;
      const svg = renderToStaticMarkup(createElement(Icon, { xmlns: 'http://www.w3.org/2000/svg', size: 104, filled }));
      expect(svg, label).toContain('aria-hidden="true"');
      expect(svg, label).toContain('viewBox="0 0 24 24"');
      // Reveal clipped strokes by adding a one-unit margin at 4x resolution.
      const padded = svg.replace('0 0 24 24', '-1 -1 26 26');
      const { pixels } = new Resvg(padded, { font: { loadSystemFonts: false } }).render();
      let ink = 0;
      let outside = 0;
      for (let i = 0; i < pixels.length / 4; i++) {
        if (!pixels[4 * i + 3]) continue;
        ink++;
        const x = i % 104;
        const y = Math.floor(i / 104);
        if (x < 4 || x >= 100 || y < 4 || y >= 100) outside++;
      }
      expect(ink, label).toBeGreaterThan(0);
      expect(outside, label).toBe(0);
    }
  }
});

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

const read = (file) => readFileSync(join(process.cwd(), 'src', file), 'utf8');
const rule = (css, selector) => css.split(`${selector} {`)[1].split('}')[0];
const index = read('index.css');
const button = read('components/LaunchOverlay.css');

const base = rule(index, ':root');
const themes = {
  artisan: base,
  ...Object.fromEntries([...index.matchAll(/^html\[data-theme="(\w+)"\] \{([^}]*)\}/gm)].map(([, name, values]) => [name, values])),
};

/** The color a declaration such as `background: var(--danger)` has in a theme. */
function color(property, declarations, theme) {
  const token = declarations.match(new RegExp(`(?:^|\\s)${property}:\\s*var\\((--[\\w-]+)\\);`))[1];
  const value = [themes[theme], base].map((values) => values.match(new RegExp(`${token}:\\s*(#[0-9a-f]{6});`))?.[1]);
  return value[0] ?? value[1];
}

function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((at) => parseInt(hex.slice(at, at + 2), 16) / 255)
    .map((part) => (part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4));
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(one, other) {
  const [light, dark] = [luminance(one), luminance(other)].sort((a, b) => b - a);
  return (light + 0.05) / (dark + 0.05);
}

test('“Open game” is red and readable in every theme', () => {
  expect(Object.keys(themes)).toEqual(['artisan', 'midnight', 'sakura']);
  const normal = rule(button, '\n.launch-approve');
  const hover = rule(button, '\n.launch-approve:hover');
  for (const theme of Object.keys(themes)) {
    const text = color('color', normal, theme);
    const red = color('background', normal, theme);
    expect(contrast(text, red), theme).toBeGreaterThanOrEqual(4.5);
    expect(contrast(text, color('background', hover, theme)), `${theme}, hover`).toBeGreaterThanOrEqual(4.5);
    // The window behind it, which its edge has to stand out from.
    for (const behind of ['--paper', '--paper-raised', '--wall']) {
      expect(contrast(red, color('background', `background: var(${behind});`, theme)), `${theme}, ${behind}`).toBeGreaterThanOrEqual(3);
    }
    const [r, g, b] = [1, 3, 5].map((at) => parseInt(red.slice(at, at + 2), 16));
    expect(r, theme).toBeGreaterThan(1.5 * Math.max(g, b));
  }
});

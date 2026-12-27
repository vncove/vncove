import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';

const rule = (css, selector) => css.split(`${selector} {`)[1]?.split('}')[0] ?? '';
const color = (body, name) => body.match(new RegExp(`${name}:\\s*([^;]+);`))?.[1].trim() ?? '';

function luminance(hex) {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a, b) {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (light + 0.05) / (dark + 0.05);
}

test.each([':root', 'html[data-theme="midnight"]', 'html[data-theme="sakura"]'])(
  'writes success in readable green, not in the accent or error colour, in %s',
  (theme) => {
    const vars = rule(readFileSync('src/index.css', 'utf8'), theme);
    const used = color(rule(readFileSync('src/components/ToastHost.css', 'utf8'), '.toast-success'), '\\scolor');
    const text = color(vars, used.replace(/^var\((.*)\)$/, '$1'));
    const paper = color(vars, '--paper');
    expect(contrast(text, paper)).toBeGreaterThanOrEqual(4.5);
    const [r, g, b] = [1, 3, 5].map((i) => parseInt(text.slice(i, i + 2), 16));
    expect(g).toBeGreaterThan(r);
    expect(g).toBeGreaterThan(b);
  }
);

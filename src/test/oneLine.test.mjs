import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

const read = (file) => readFileSync(join(process.cwd(), 'src/components', file), 'utf8');

// jsdom has no layout, so guard the rules that a measurement in WebKit showed to matter.
test('the buttons on a library card keep their words on one line, and wrap as a whole', () => {
  const css = read('GameCard.css');
  for (const name of ['book-play-action', 'book-sub-action']) {
    const rule = css.match(new RegExp(`\\n\\.${name} \\{([^}]*)\\}`))[1];
    expect(rule, name).toMatch(/white-space:\s*nowrap;/);
  }
  expect(css.match(/\n\.book-featured-actions \{([^}]*)\}/)[1]).toMatch(/flex-wrap:\s*wrap;/);
});

test('the Spark window scrolls as a whole, and its list not once more inside it', () => {
  const css = read('ICloudPullModal.css').replace(/\/\*[\s\S]*?\*\//g, '');
  const scrolling = [...css.matchAll(/([^{}]+)\{([^}]*)\}/g)].filter(([, , rule]) => /overflow(-y)?:\s*(auto|scroll)/.test(rule));
  expect(scrolling.map(([, selector]) => selector.trim())).toEqual([]);
});

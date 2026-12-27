import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';

const css = readFileSync('src/pages/GameDetail.css', 'utf8');
const wrap = css.match(/\.detail-hero-backdrop-wrap\s*\{([^}]*)\}/)?.[1] ?? '';

// The page behind it is a gradient, so fading to any one colour leaves a visible edge.
test('the title page backdrop fades out completely at its lower end', () => {
  for (const property of ['-webkit-mask-image', 'mask-image']) {
    expect(wrap).toMatch(new RegExp(`(^|\\s)${property}:\\s*linear-gradient\\(180deg,[^;]*transparent 100%\\);`));
  }
});

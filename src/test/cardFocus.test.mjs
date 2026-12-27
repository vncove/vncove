import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

const css = readFileSync(join(process.cwd(), 'src/components/GameCard.css'), 'utf8');
const ring = css.match(/\.book-cover-hit:focus-visible::after\s*\{([^}]*)\}/)?.[1] ?? '';

// jsdom can't paint, so guard what keeps the ring visible: it has to sit inside the link,
// which the cover and grid cell can't clip, and above the art, which covers an outline.
test('the title link on a cover draws its keyboard focus ring over the art', () => {
  expect(ring).toMatch(/inset:\s*0;/);
  expect(ring).toMatch(/z-index:\s*3;/);
  expect(ring).toMatch(/border:\s*3px solid var\(--accent\)/);
});

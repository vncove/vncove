import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

const css = readFileSync(join(process.cwd(), 'src/pages/GameDetail.css'), 'utf8');
const hint = css.match(/\.vndb-results li\.vndb-results-hint\s*\{([^}]*)\}/)?.[1] ?? '';

// The message shares the result list with rows laid out as flex, which pulled its words apart.
// It needs the more specific selector and its own block layout.
test('a message in the VNDB results reads as a sentence, not as a result row', () => {
  expect(hint).toMatch(/display:\s*block/);
  expect(hint).toMatch(/border:\s*none/);
});

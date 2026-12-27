import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';

// The base `.detail-chip` rule sets a neutral colour and is declared after the state colours, so a
// single-class `.detail-chip-warn` / `.detail-chip-danger` ties on specificity and loses the
// cascade: "Not sandboxed" would never turn red. Compounding the class (`.detail-chip.detail-chip-*`)
// raises specificity so the state colour wins. This guards that fix.
const css = readFileSync(join('src', 'pages', 'GameDetail.css'), 'utf8');

describe('protection chip state colours outrank the base .detail-chip rule', () => {
  it('still has a base .detail-chip rule that sets a colour (so the compounding is needed)', () => {
    expect(css).toMatch(/\.detail-chip\s*\{[^}]*\bcolor\s*:/);
  });

  it('writes the warn and danger colours as compound selectors', () => {
    expect(css).toMatch(/\.detail-chip\.detail-chip-warn\s*\{/);
    expect(css).toMatch(/\.detail-chip\.detail-chip-danger\s*\{/);
  });

  it('does not leave the single-class form the base rule would override', () => {
    expect(css).not.toMatch(/(^|\n)\.detail-chip-warn\s*\{/);
    expect(css).not.toMatch(/(^|\n)\.detail-chip-danger\s*\{/);
  });
});

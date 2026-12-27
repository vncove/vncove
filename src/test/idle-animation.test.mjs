import { describe, it, expect } from 'vitest';
import { readFileSync } from 'node:fs';

// The badge is on every card of the Library, which stays open for hours. An endless animation there
// kept redrawing the page, and cost about a third of a processor core.
describe('the reading status badge', () => {
  it('stands still, so an idle Library costs nothing', () => {
    expect(readFileSync('src/components/StatusBadge.css', 'utf8')).not.toMatch(/animation|@keyframes/);
  });
});

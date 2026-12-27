import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, it } from 'vitest';

// Fallbacks for a status nobody chose must not claim one.
it('never guesses a development status in place of a missing one', () => {
  for (const file of ['stores/libraryStore.ts', 'pages/SaveManager.tsx', 'pages/GameDetail.tsx', 'hooks/useTauri.ts']) {
    const source = readFileSync(join(process.cwd(), 'src', file), 'utf8');
    expect(source, file).not.toMatch(/dev_status(\s+\?\?|:)\s*'(completed|in_development)'/);
  }
});

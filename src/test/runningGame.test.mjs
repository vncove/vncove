import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

const read = (file) => readFileSync(join(process.cwd(), file), 'utf8');

// An animation without an end is drawn again and again for as long as the game runs.
test.each([
  ['src/components/LaunchOverlay.css', '.launch-alive-dot'],
  ['src/components/Sidebar.css', '.rail-live-dot'],
  ['src/pages/Journal.css', '.journal-live-card'],
  ['src/pages/Journal.css', '.live-pulse-dot'],
])('%s: %s stands still while a game runs', (file, selector) => {
  const rules = read(file).split(`\n${selector} {`).slice(1).map((rest) => rest.split('}')[0]);
  expect(rules.length).toBeGreaterThan(0);
  expect(rules.join()).not.toMatch(/animation/);
});

test('every message names the same place to download languages', () => {
  const page = read('src/pages/TranslateWorkflow.tsx');
  const steps = page.match(/const GET_LANGUAGES = '(.+)\.';/)[1];
  const helper = read('src-tauri/native/apple_translate/main.swift');
  expect(helper.split(steps)).toHaveLength(3);
  for (const text of [page, helper, read('src-tauri/src/services/apple_translate.rs')]) {
    expect(text).not.toMatch(/Translate app|offline languages|language packs are/);
  }
});

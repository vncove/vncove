import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { expect, test } from 'vitest';

// Tauri names VNCove's data folder after this ID, and the Rust side checks its own copy of it.
const { identifier } = JSON.parse(readFileSync('src-tauri/tauri.conf.json', 'utf8'));

test('the app ID is the one of the public version', () => {
  expect(identifier).toBe('com.vncove.desktop');
});

test('every page and screen that shows the data folder shows the right one', () => {
  for (const file of ['src/components/SaveLocations.tsx', 'site/src/docs/privacy.html', 'site/docs/privacy.html']) {
    const text = readFileSync(file, 'utf8');
    for (const folder of ['~/Library/Application Support/', '%APPDATA%\\', '~/.local/share/']) {
      expect(text, file).toContain(folder + identifier);
    }
  }
});

test('nothing still names the data folder of the test builds', () => {
  const files = execFileSync('git', ['ls-files', '-z'], { encoding: 'utf8' }).split('\0').filter(Boolean);
  const old = ['com', 'vncove', 'vnreader'].join('.');
  expect(files.filter((file) => readFileSync(file, 'latin1').includes(old))).toEqual([]);
});

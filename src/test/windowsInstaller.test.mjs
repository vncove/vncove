import { readFileSync } from 'node:fs';
import { expect, it } from 'vitest';

const read = (path) => readFileSync(path, 'utf8');
const { bundle } = JSON.parse(read('src-tauri/tauri.conf.json'));

it('builds one Windows installer, without code under the LZMA module’s license', () => {
  expect(bundle.targets).toContain('nsis');
  expect(bundle.targets).not.toContain('msi');
  expect(bundle.windows.nsis.compression).toBe('zlib');
});

it('names only what that installer carries', () => {
  const notices = read('scripts/licenses/windows-installer.txt');
  expect(notices).toMatch(/NSIS 3\.13/);
  expect(notices).toMatch(/nsis-tauri-utils, MIT license/);
  for (const text of [notices, read('scripts/generate-notices.mjs'), read('ACKNOWLEDGEMENTS.md')]) {
    expect(text).not.toMatch(/WiX|Common Public License|Reciprocal/i);
  }
  for (const page of ['README.md', 'docs/RELEASING.md', 'site/src/docs/install.html']) {
    expect(read(page)).not.toMatch(/\.msi\b/i);
  }
});

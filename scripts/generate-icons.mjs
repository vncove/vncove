import { Resvg } from '@resvg/resvg-js';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = fileURLToPath(new URL('../', import.meta.url));
process.chdir(root);
// The app icon. `site/vncove.svg` is the same mark without its background.
const icon = 'public/favicon.svg';
fs.copyFileSync(icon, 'site/favicon.svg');
const master = 'public/vncove-1024.png';
fs.writeFileSync(master, new Resvg(fs.readFileSync(icon), {
  fitTo: { mode: 'width', value: 1024 },
}).render().asPng());
// Tauri also makes icons for phones and stores. Only those in the repository are replaced.
const icons = 'src-tauri/icons';
const made = fs.mkdtempSync(join(tmpdir(), 'vncove-icons-'));
try {
  execFileSync(process.execPath, ['node_modules/@tauri-apps/cli/tauri.js', 'icon', master, '-o', made], { stdio: 'inherit' });
  for (const name of fs.readdirSync(icons, { recursive: true })) {
    if (fs.statSync(join(icons, name)).isFile()) fs.copyFileSync(join(made, name), join(icons, name));
  }
} finally {
  fs.rmSync(made, { recursive: true });
}

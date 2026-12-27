#!/usr/bin/env node
// `npm run tauri …`: runs the Tauri CLI, then checks the signature of a Mac app that it built.

import { execFileSync, spawnSync } from 'node:child_process';
import { dirname, join } from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';
import { bundleFolder, checkBundles } from './check-mac-app.mjs';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const cli = join(root, 'node_modules', '@tauri-apps', 'cli', 'tauri.js');
const { status } = spawnSync(process.execPath, [cli, ...args], { stdio: 'inherit' });
if (status !== 0) process.exit(status ?? 1);

if (process.platform === 'darwin' && args[0] === 'build') {
  const metadata = execFileSync(
    'cargo',
    ['metadata', '--no-deps', '--format-version', '1', '--manifest-path', join(root, 'src-tauri', 'Cargo.toml')],
    { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 },
  );
  const bundle = bundleFolder(args, JSON.parse(metadata).target_directory);
  if (bundle) {
    try {
      checkBundles(bundle).forEach((path) => console.log(`Signature valid for the whole app: ${path}`));
    } catch (error) {
      console.error(error.message);
      process.exit(1);
    }
  }
}

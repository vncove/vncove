// Checks that a built Mac app is signed as a whole. macOS calls a downloaded app that isn't
// "damaged", and offers no way to open it. `tauri.mjs` runs this after every Mac build.

import { spawnSync } from 'node:child_process';
import { existsSync, mkdtempSync, readdirSync, rmdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

function run(program, ...args) {
  const { status, stdout, stderr, error } = spawnSync(program, args, { encoding: 'utf8' });
  if (error) throw error;
  return { ok: status === 0, text: `${stdout}${stderr}`.trim() };
}

/** Throws unless the signature of `app` is valid and covers every file in it. */
export function checkApp(app) {
  const verified = run('codesign', '--verify', '--deep', '--strict', '--all-architectures', '--verbose=2', app);
  // The linker signs each arm64 program by itself. That says nothing about the files around it.
  const shown = run('codesign', '--display', '--verbose=2', app);
  const sealed = /^Sealed Resources version=2 /m.test(shown.text) && /^Info\.plist entries=/m.test(shown.text);
  if (!verified.ok || !sealed) {
    throw new Error(`The signature of ${app} isn’t valid for the whole app, so macOS would call a download of it damaged.\n${verified.text}\n${shown.text}`);
  }
}

const inside = (folder, extension) =>
  existsSync(folder) ? readdirSync(folder).filter((name) => name.endsWith(extension)).map((name) => join(folder, name)) : [];

/** Check the apps in Tauri's `bundle` folder, and those in its disk images. Returns what it checked. */
export function checkBundles(bundle) {
  const apps = inside(join(bundle, 'macos'), '.app');
  apps.forEach(checkApp);
  const images = inside(join(bundle, 'dmg'), '.dmg');
  for (const image of images) {
    const mounted = mkdtempSync(join(tmpdir(), 'vncove-dmg-'));
    const attached = run('hdiutil', 'attach', '-nobrowse', '-readonly', '-noautoopen', '-mountpoint', mounted, image);
    try {
      if (!attached.ok) throw new Error(attached.text);
      const packed = inside(mounted, '.app');
      if (packed.length === 0) throw new Error('It holds no app.');
      packed.forEach(checkApp);
    } catch (error) {
      throw new Error(`${image}: ${error.message}`, { cause: error });
    } finally {
      if (attached.ok) run('hdiutil', 'detach', '-force', mounted);
      rmdirSync(mounted);
    }
  }
  const checked = [...apps, ...images];
  if (checked.length === 0) throw new Error(`There is no Mac app to check in ${bundle}.`);
  return checked;
}

/** Where `tauri <args>` puts its packages, or null if it makes none. */
export function bundleFolder(args, targetFolder) {
  const own = args.includes('--') ? args.slice(0, args.indexOf('--')) : args;
  if (own[0] !== 'build' || own.some((arg) => ['--no-bundle', '--help', '-h'].includes(arg))) return null;
  const at = own.findIndex((arg) => arg === '--target' || arg === '-t');
  const triple = at >= 0 ? own[at + 1] : own.find((arg) => arg.startsWith('--target='))?.split('=')[1];
  const profile = own.includes('--debug') || own.includes('-d') ? 'debug' : 'release';
  return join(targetFolder, triple ?? '', profile, 'bundle');
}

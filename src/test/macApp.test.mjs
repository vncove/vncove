import { execFileSync } from 'node:child_process';
import { chmodSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import { bundleFolder, checkApp, checkBundles } from '../../scripts/check-mac-app.mjs';

const json = (path) => JSON.parse(readFileSync(path, 'utf8'));

it('signs the whole Mac app, so that a downloaded one isn’t called damaged', () => {
  expect(json('src-tauri/tauri.conf.json').bundle.macOS).toMatchObject({ signingIdentity: '-', hardenedRuntime: false });
  // `npm run tauri build`, which the release uses too, then checks what it built.
  expect(json('package.json').scripts.tauri).toBe('node scripts/tauri.mjs');
});

describe('the oldest macOS, 14.0, which comes with Safari 17.0', () => {
  it('is what the app asks for', () => {
    expect(json('src-tauri/tauri.conf.json').bundle.macOS.minimumSystemVersion).toBe('14.0');
  });

  // Newer than that, and without them the app doesn't work, rather than only look plainer.
  // Vite changes newer syntax for old browsers, but doesn't add what they lack.
  const TOO_NEW = /@starting-style|@scope\b|@position-try|\banchor-name:|\blight-dark\(|\b(?:Promise\.(?:withResolvers|try)|(?:Object|Map)\.groupBy|Array\.fromAsync|URL\.parse|RegExp\.escape|AbortSignal\.any)\b|\brequestIdleCallback\(|\.(?:values|keys|entries|matchAll)\([^()]*\)\.(?:map|filter|some|every|find|reduce|flatMap|take|drop|toArray)\(/g;
  // On an object these give an array.
  const found = (text) => (text.replace(/\bObject\.(?:values|keys|entries)\([^()]*\)/g, '[]').match(TOO_NEW) ?? []);

  it('has all that the app’s pages use', () => {
    const files = readdirSync('src', { recursive: true }).filter((path) => /\.(?:tsx?|css)$/.test(path) && !/\.test\./.test(path));
    expect(files.length).toBeGreaterThan(100);
    expect(files.flatMap((path) => found(readFileSync(join('src', path), 'utf8')).map((name) => `${path}: ${name}`))).toEqual([]);
  });

  it('is checked by names that do turn up', () => {
    expect(found('@starting-style {}')).toHaveLength(1);
    expect(found('new Map().values().map(f)')).toHaveLength(1);
    expect(found('Object.values(x).map(f)')).toEqual([]);
  });
});

it('knows where a build puts its packages', () => {
  const at = (...args) => bundleFolder(args, '/t');
  expect(at('build')).toBe(join('/t', 'release', 'bundle'));
  for (const target of [['--target', 'x86_64-apple-darwin'], ['--target=x86_64-apple-darwin'], ['-t', 'x86_64-apple-darwin']]) {
    expect(at('build', ...target, '--debug')).toBe(join('/t', 'x86_64-apple-darwin', 'debug', 'bundle'));
  }
  for (const args of [['dev'], ['build', '--no-bundle'], ['build', '--help'], ['icon', 'build']]) expect(at(...args)).toBeNull();
});

describe.skipIf(process.platform !== 'darwin')('the check of a built Mac app', () => {
  let bundle;
  afterEach(() => rmSync(bundle, { recursive: true, force: true }));

  const build = () => {
    bundle = mkdtempSync(join(tmpdir(), 'mac-app-'));
    const app = join(bundle, 'macos', 'Sample.app');
    const write = (path, text) => writeFileSync(join(app, 'Contents', path), text);
    for (const folder of ['MacOS', 'Resources']) mkdirSync(join(app, 'Contents', folder), { recursive: true });
    write('Info.plist', '<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleExecutable</key><string>sample</string><key>CFBundleIdentifier</key><string>test.sample</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>');
    // A copy of a system program, so signed, but not together with this bundle.
    write('MacOS/sample', readFileSync('/usr/bin/true'));
    chmodSync(join(app, 'Contents/MacOS/sample'), 0o755);
    write('Resources/icon.icns', 'icon');
    return { app, write };
  };
  const sign = (path) => execFileSync('codesign', ['--force', '--sign', '-', path], { stdio: 'ignore' });

  it('passes only one whose every file is sealed', () => {
    const { app, write } = build();
    expect(() => checkApp(app)).toThrow(/signature/);
    sign(app);
    expect(() => checkApp(app)).not.toThrow();
    write('Resources/icon.icns', 'another');
    expect(() => checkApp(app)).toThrow(/signature/);
    sign(app);
    write('Resources/added.txt', '');
    expect(() => checkApp(app)).toThrow(/signature/);
  });

  it('also looks into the disk image, and wants something to check', () => {
    const { app, write } = build();
    const dmg = join(bundle, 'dmg');
    const pack = () => {
      rmSync(dmg, { recursive: true, force: true });
      mkdirSync(dmg);
      // Not compressed: that takes seconds more, both here and to open it.
      execFileSync('hdiutil', ['create', '-quiet', '-fs', 'HFS+', '-format', 'UDRW', '-srcfolder', join(bundle, 'macos'), join(dmg, 'Sample.dmg')]);
    };
    pack();
    sign(app);
    expect(() => checkBundles(bundle)).toThrow(/Sample\.dmg/);
    pack();
    expect(checkBundles(bundle)).toHaveLength(2);
    write('Resources/icon.icns', 'another');
    expect(() => checkBundles(bundle)).toThrow(/macos/);
    expect(() => checkBundles(join(bundle, 'none'))).toThrow(/no Mac app/);
  }, 30_000);
});

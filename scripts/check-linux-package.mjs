#!/usr/bin/env node
// Checks that a .deb or .rpm asks for everything its programs link to or start.
//
//   node scripts/check-linux-package.mjs VNCove_0.9.0_amd64.deb
//
// Run it on Linux, a .deb on the kind of system that built it. Needs `readelf`, and `rpm`,
// `rpm2cpio` and `cpio` for an .rpm.

import { execFileSync } from 'node:child_process';
import { closeSync, mkdtempSync, openSync, readdirSync, readSync, realpathSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';

/** What VNCove starts by name, as each kind of package asks for it. */
const PROGRAMS = {
  deb: ['bubblewrap', 'procps', 'xdg-utils'],
  rpm: ['bubblewrap', '/usr/bin/pgrep', '/usr/bin/ps', '/usr/bin/xdg-open'],
};
/** Parts of the C library, which has its own check. */
const C_LIBRARY = /^(ld-linux.*|lib(c|dl|m|pthread|rt)\.so\.\d+)$/;

const run = (program, ...args) => execFileSync(program, args, { encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'pipe'] });
const version = (text) => text.split('.').map(Number);
const newer = (a, b) => version(a)[0] - version(b)[0] || version(a)[1] - version(b)[1];

function isProgram(path) {
  const file = openSync(path);
  const start = Buffer.alloc(4);
  readSync(file, start, 0, 4, 0);
  closeSync(file);
  return start.toString('latin1') === '\x7fELF';
}

/** The packages here that own a library, by name and by the older names they stand in for. */
function owners(library) {
  const found = run('ldconfig', '-p').split('\n').find((line) => line.trim().startsWith(`${library} `));
  if (!found) return [];
  const path = found.split(' => ')[1];
  // The same file has two names where /lib is a link to /usr/lib.
  const line = [path, realpathSync(path), path.replace(/^\/usr/, '')].map((name) => {
    try {
      return run('dpkg', '-S', name);
    } catch {
      return '';
    }
  }).find(Boolean) ?? '';
  const name = line.split(':')[0];
  const provides = name && run('dpkg-query', '-W', '-f', '${Provides}', name);
  return [name, ...provides.split(',').map((other) => other.trim().split(' ')[0])].filter(Boolean);
}

const [file] = process.argv.slice(2);
const kind = file?.split('.').pop();
if (!(kind in PROGRAMS)) {
  console.error('Usage: check-linux-package.mjs <package.deb|package.rpm>');
  process.exit(2);
}

const folder = mkdtempSync(join(tmpdir(), 'vncove-package-'));
const missing = [];
try {
  if (kind === 'deb') run('dpkg-deb', '-x', file, folder);
  else run('sh', '-c', 'cd "$1" && rpm2cpio "$2" | cpio -idm --quiet', 'sh', folder, resolve(file));
  const asked = kind === 'deb' ? run('dpkg-deb', '-f', file, 'Depends').split(',') : run('rpm', '-qpR', file).split('\n');
  const asks = new Set(asked.map((one) => (kind === 'deb' ? one.trim().split(' ')[0] : one.trim())));

  const programs = readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name))
    .filter(isProgram);
  const libraries = new Set();
  let glibc = '0.0';
  for (const program of programs) {
    for (const [, name] of run('readelf', '-dW', program).matchAll(/\(NEEDED\).*\[(.+)\]/g)) libraries.add(name);
    for (const [, found] of run('readelf', '--dyn-syms', '-W', program).matchAll(/@GLIBC_(\d+\.\d+)/g)) {
      if (newer(found, glibc) > 0) glibc = found;
    }
  }
  if (!libraries.size) throw new Error('found no programs in this package');

  for (const library of [...libraries].filter((name) => !C_LIBRARY.test(name)).sort()) {
    const names = kind === 'deb' ? owners(library) : [`${library}()(64bit)`];
    if (!names.some((name) => asks.has(name))) missing.push(`${library} (${names.join(' or ') || 'owner unknown here'})`);
  }
  const promised = asked.join('\n').match(kind === 'deb' ? /libc6 \(>= ([\d.]+)/ : /libc\.so\.6\(GLIBC_([\d.]+)\)/)?.[1];
  if (!promised || newer(glibc, promised) > 0) missing.push(`glibc ${glibc} (asks for ${promised ?? 'none'})`);
  missing.push(...PROGRAMS[kind].filter((name) => !asks.has(name)));
  console.log(`${programs.length} programs, ${libraries.size} libraries, glibc ${glibc}`);
} finally {
  rmSync(folder, { recursive: true, force: true });
}
if (missing.length) {
  console.error(`${file} doesn't ask for:\n  ${missing.join('\n  ')}`);
  process.exit(1);
}
console.log(`${file} asks for everything it needs.`);

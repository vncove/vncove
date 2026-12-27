#!/usr/bin/env node

// The Tauri CLI refuses to build when an npm Tauri package and its Rust crate
// differ in major.minor (for example tauri 2.12.x with @tauri-apps/api 2.13.x).
// `tauri build` is too slow to run on every CI platform, so this checks the
// same pairs straight from the lockfiles.

import { existsSync, readFileSync } from 'node:fs';
import process from 'node:process';

// npm package -> Rust crate. The CLI itself is not compared with a crate.
const pairs = [
  ['@tauri-apps/api', 'tauri'],
  ['@tauri-apps/plugin-dialog', 'tauri-plugin-dialog'],
  ['@tauri-apps/plugin-fs', 'tauri-plugin-fs'],
  ['@tauri-apps/plugin-opener', 'tauri-plugin-opener'],
  ['@tauri-apps/plugin-shell', 'tauri-plugin-shell'],
];

function npmVersion(name) {
  const path = `node_modules/${name}/package.json`;
  if (!existsSync(path)) return null;
  return JSON.parse(readFileSync(path, 'utf8')).version;
}

function crateVersion(name) {
  const lock = readFileSync('src-tauri/Cargo.lock', 'utf8');
  const escaped = name.replace(/[-]/g, '\\-');
  const match = lock.match(new RegExp(`name = "${escaped}"\\nversion = "([^"]+)"`));
  return match ? match[1] : null;
}

function majorMinor(version) {
  return version.split('.').slice(0, 2).join('.');
}

const failures = [];
for (const [npmName, crateName] of pairs) {
  const npm = npmVersion(npmName);
  const crate = crateVersion(crateName);
  if (!npm || !crate) {
    console.log(`skip ${npmName} / ${crateName} (not installed or not locked)`);
    continue;
  }
  const ok = majorMinor(npm) === majorMinor(crate);
  console.log(`${ok ? 'ok  ' : 'FAIL'} ${npmName} ${npm} / ${crateName} ${crate}`);
  if (!ok) failures.push(`${npmName} ${npm} vs ${crateName} ${crate}`);
}

if (failures.length > 0) {
  console.error('\nTauri npm packages and Rust crates must share a major.minor version:');
  for (const line of failures) console.error(`  - ${line}`);
  process.exit(1);
}

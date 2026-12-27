#!/usr/bin/env node

import { execSync } from 'node:child_process';
import process from 'node:process';

const steps = [
  {
    name: 'TypeScript Compilation',
    cmd: 'npx tsc --noEmit',
  },
  {
    name: 'Frontend Tests (Vitest)',
    cmd: 'npm run test',
  },
  {
    name: 'Rust Backend Tests (Cargo test)',
    cmd: 'cargo test --manifest-path src-tauri/Cargo.toml',
  },
  {
    name: 'Rust Clippy Linter',
    cmd: 'cargo clippy --manifest-path src-tauri/Cargo.toml -- -D warnings',
  },
  {
    name: 'Tauri npm and Rust version match',
    cmd: 'node scripts/check-tauri-versions.mjs',
  },
];

console.log('Checking VNCove...\n');

let allPassed = true;
for (const step of steps) {
  process.stdout.write(`[Checking] ${step.name}... `);
  try {
    execSync(step.cmd, { stdio: 'pipe' });
    console.log(`\x1b[32mPASS\x1b[0m`);
  } catch (err) {
    console.log(`\x1b[31mFAIL\x1b[0m\n`);
    console.error(`Command failed: ${step.cmd}`);
    if (err.stdout) console.error(err.stdout.toString());
    if (err.stderr) console.error(err.stderr.toString());
    allPassed = false;
    break;
  }
}

if (!allPassed) {
  console.log('\n\x1b[31mA check failed.\x1b[0m');
  process.exit(1);
}

console.log('\n\x1b[32mAll checks passed.\x1b[0m\n');
process.exit(0);

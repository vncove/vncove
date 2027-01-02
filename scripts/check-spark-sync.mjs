#!/usr/bin/env node
// Checks Spark save sync from one end to the other, without a phone, iCloud or a display. Spark's
// folder and both devices are temporary folders, and a real Ren'Py makes and opens the saves.
//
//   npm run check:spark                       with the two Ren'Py versions below
//   npm run check:spark -- --renpy 8.5.3      with only this one
//   npm run check:spark -- --sdk <folder>     with an SDK you have
//   npm run check:spark -- --prove            also breaks a copy of the code on purpose, and fails
//                                             unless the check notices every time
//
// An SDK is downloaded once from renpy.org, checked and kept in ~/.cache/vncove/renpy.

import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { createReadStream, createWriteStream, existsSync } from 'node:fs';
import { copyFile, cp, mkdir, mkdtemp, readFile, rename, rm, writeFile } from 'node:fs/promises';
import { homedir, tmpdir } from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { Readable } from 'node:stream';
import { pipeline } from 'node:stream/promises';
import { parseArgs } from 'node:util';

const ROOT = path.resolve(import.meta.dirname, '..');
const TARGET = path.join(ROOT, 'src-tauri/target');
const RENPY_VERSIONS = ['8.5.3', '7.8.3'];
const ROUND_TRIP = 'renpy_opens_what_was_synced_on_both_devices';

const SYNC = 'src-tauri/src/saves/spark_sync.rs';
const FILES = 'src-tauri/src/game_files.rs';
// What to break for --prove: the file, the code there and what it becomes.
const BREAKS = {
  'the older save wins': [SYNC, 'match compare_times(remote_time, local_time) {\n                    std::cmp::Ordering::Greater => (&remote', 'match compare_times(local_time, remote_time) {\n                    std::cmp::Ordering::Greater => (&remote'],
  'the replaced save isn’t kept': [SYNC, 'if files.is_file(dst) {\n        if same_contents(files, src, dst)? { return Ok(()); }', 'if false {\n        if same_contents(files, src, dst)? { return Ok(()); }'],
  'quick saves are left out': [SYNC, '!lower.contains(".conflict_") && (lower.ends_with(".save") || lower.ends_with(".png"))', '!lower.contains(".conflict_") && !lower.starts_with("quick") && lower.ends_with(".save")'],
  'one of two saves with the same date wins': [SYNC, 'if a.hi <= b.lo {', 'if a.lo <= b.lo {'],
  'a similar title’s folder is used': [SYNC, "(!folder.contains([' ', '_']) && is(&spaced_at_capitals(folder))).then_some(2)", 'folder.to_lowercase().starts_with(&title).then_some(2)'],
  'saves that are the same are copied again': [SYNC, 'super::same_file_contents(files, left, right)', 'super::same_file_contents(files, left, right).map(|_| false)'],
  'iCloud replaces a missing chosen folder': [SYNC, 'Ok(Some(chosen_folder(chosen)?.path))', 'Ok(chosen_folder(chosen).ok().map(|folder| folder.path).or_else(detect_spark_icloud_dir))'],
  'only one of the game’s folders gets the synced save': [SYNC, 'for other in &others {\n        let (_, not_mirrored)', 'for other in &others[..0] {\n        let (_, not_mirrored)'],
  'only one of the game’s folders gets the chosen save': [SYNC, 'filter(|dir| dir != main);\n            for dir', 'filter(|dir| dir != main).take(0);\n            for dir'],
  'two titles share a folder': [SYNC, '    check_own_folder(game, library)?;\n', '    let _ = check_own_folder(game, library);\n'],
  'a sync goes ahead while the game is open': [SYNC, '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let restored', '    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let restored'],
  'a choice goes ahead while the game is open': [SYNC, '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let places', '    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let places'],
  'a linked save folder is followed': [FILES, 'self.check(dir).map_err(|_| {', 'self.check(dir).or(io::Result::Ok(())).map_err(|_| {'],
  'the history isn’t kept before a sync': [SYNC, '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let restored', '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    let restored'],
  'the history isn’t kept before a choice': [SYNC, '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    super::history::protect(game, app_data, "Before sync")?;\n    let places', '    super::history::require_closed(game)?;\n    super::check_save_folders(game, app_data)?;\n    let places'],
  'a sync ignores what the reader restored': [SYNC, 'let restored = restored_saves(game, app_data)?;\n    let removed', 'let restored = Restored::new();\n    let removed'],
  'comparing ignores what the reader restored': [SYNC, 'let restored = restored_saves(game, app_data)?;\n    let remote_dir', 'let restored = Restored::new();\n    let remote_dir'],
  'a sync brings back what a restore removed': [SYNC, 'let removed = super::history::removed(game, app_data)?;', 'let removed = Restored::new();'],
  'a choice isn’t noted': [SYNC, 'super::history::note_restored(game, app_data, &chosen)?;', 'drop(chosen);'],
  'a copy is cut short': [FILES, 'io::copy(&mut source, staged)?;\n            staged.set_modified(modified)', 'io::copy(&mut io::Read::take(&mut source, 4), staged)?;\n            staged.set_modified(modified)'],
  'a copy loses its date': [FILES, 'io::copy(&mut source, staged)?;\n            staged.set_modified(modified)', 'io::copy(&mut source, staged)?;\n            Ok(drop(modified))'],
};

const { values: options } = parseArgs({
  options: {
    renpy: { type: 'string', multiple: true },
    sdk: { type: 'string', multiple: true },
    prove: { type: 'boolean' },
  },
});

/** Run a program and return how it ended and all it said. */
function run(command, args, settings = {}) {
  return new Promise((resolve) => {
    const child = spawn(command, args, { cwd: ROOT, ...settings, stdio: ['ignore', 'pipe', 'pipe'] });
    let out = '';
    let said = '';
    child.stdout.on('data', (data) => { out += data; said += data; });
    child.stderr.on('data', (data) => { said += data; });
    child.on('error', (error) => resolve({ ok: false, out, said: `${said}${error.message}` }));
    child.on('close', (code) => resolve({ ok: code === 0, out, said }));
  });
}

async function sdk(version) {
  const folder = path.join(homedir(), '.cache/vncove/renpy');
  const ready = path.join(folder, `renpy-${version}-sdk`);
  if (existsSync(ready)) return ready;
  const catalog = await readFile(path.join(ROOT, 'src-tauri/src/renpy_sdk/catalog.rs'), 'utf8');
  const expected = catalog.match(new RegExp(`"${version.replaceAll(".", "\\.")}" => "([0-9a-f]{64})"`))?.[1];
  if (!expected) throw new Error(`No checksum for Ren’Py ${version} in renpy_sdk/catalog.rs. Use one that is there, or --sdk.`);
  console.log(`Downloading Ren’Py ${version}…`);
  await mkdir(folder, { recursive: true });
  const work = await mkdtemp(path.join(folder, 'download-'));
  try {
    const zip = path.join(work, 'sdk.zip');
    const answer = await fetch(`https://www.renpy.org/dl/${version}/renpy-${version}-sdk.zip`, { signal: AbortSignal.timeout(600_000) });
    if (!answer.ok) throw new Error(`renpy.org answered ${answer.status} for Ren’Py ${version}.`);
    await pipeline(Readable.fromWeb(answer.body), createWriteStream(zip));
    const hash = createHash('sha256');
    await pipeline(createReadStream(zip), hash);
    if (hash.digest('hex') !== expected) throw new Error(`The download of Ren’Py ${version} has the wrong checksum.`);
    const unzipped = await run('unzip', ['-q', zip, '-d', work]);
    if (!unzipped.ok) throw new Error(`Couldn’t unpack Ren’Py ${version}: ${unzipped.said}`);
    await rename(path.join(work, `renpy-${version}-sdk`), ready);
  } finally {
    await rm(work, { recursive: true, force: true });
  }
  return ready;
}

/** Build the tests of the code in `root`, and return the program, or what went wrong. */
async function build(root) {
  const args = ['test', '--manifest-path', path.join(root, 'src-tauri/Cargo.toml'), '--lib', '--no-run', '--message-format=json-render-diagnostics'];
  const built = await run('cargo', args, { env: { ...process.env, CARGO_TARGET_DIR: TARGET } });
  const lines = built.out.split('\n').filter((line) => line.startsWith('{')).map((line) => JSON.parse(line));
  const program = lines.findLast((line) => line.executable && line.target?.name === 'tauri_app_lib')?.executable;
  return built.ok && program ? { program } : { error: built.said.replace(/^\{.*$/gm, '') };
}

/** Run tests. Only all of them passing is a pass, so that none can go missing unnoticed. */
async function test(program, args, count, renpy) {
  const env = { ...process.env, ...(renpy && { VNCOVE_RENPY_SDK: renpy }) };
  const done = await run(program, [...args, '--nocapture'], { env });
  const passed = Number(done.said.match(/test result: ok\. (\d+) passed/)?.[1] ?? 0);
  const failed = [...new Set(done.said.match(/^ {4}[\w:]+$/gm) ?? [])].map((name) => name.split('::').at(-1));
  const ok = done.ok && passed === count;
  const said = done.ok && !ok ? `${done.said}\n${passed} tests passed instead of ${count}. If you added or removed one, change the number in this script.` : done.said;
  return { ok, said, failed: /test result: FAILED/.test(done.said) ? failed : [] };
}
/** How many tests have “spark” in their name, without the one that needs Ren'Py. */
const FILE_TESTS = 42;
const fileTests = (program) => test(program, ['spark'], FILE_TESTS);
const roundTrip = (program, renpy) => test(program, [ROUND_TRIP, '--ignored'], 1, renpy);

async function prove(renpy) {
  console.log('\nBreaking a copy of the code on purpose:');
  const copy = await mkdtemp(path.join(tmpdir(), 'vncove-spark-'));
  let missed = 0;
  try {
    const listed = await run('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard', 'src-tauri', 'scripts', 'package.json']);
    for (const file of listed.out.split('\0').filter((name) => name && existsSync(path.join(ROOT, name)))) {
      await cp(path.join(ROOT, file), path.join(copy, file));
    }
    // The copy has to pass as it is, or its failures below would prove nothing.
    const control = await build(copy);
    if (control.error) throw new Error(`The unbroken copy doesn’t build: ${control.error}`);
    for (const done of await Promise.all([fileTests(control.program), roundTrip(control.program, renpy)])) {
      if (!done.ok) throw new Error(`The unbroken copy fails: ${done.said}`);
    }
    console.log('  passes   the same copy, unbroken');
    // One build at a time, and the tests of the last one meanwhile.
    const running = [];
    for (const [index, [what, [file, from, to]]] of Object.entries(BREAKS).entries()) {
      const source = await readFile(path.join(ROOT, file), 'utf8');
      if (source.split(from).length !== 2) throw new Error(`“${what}” no longer fits ${file}. Update BREAKS in this script.`);
      await writeFile(path.join(copy, file), source.replace(from, () => to));
      const { program, error } = await build(copy);
      if (error) throw new Error(`“${what}” doesn’t build: ${error}`);
      const own = path.join(copy, `broken-${index}`);
      await copyFile(program, own);
      await writeFile(path.join(copy, file), source);
      running.push((async () => {
        const [files, trip] = await Promise.all([fileTests(own), roundTrip(own, renpy)]);
        // Only a test that failed counts, not one that couldn't run.
        const by = [...files.failed, ...trip.failed];
        if (!by.length) missed += 1;
        console.log(`  ${by.length ? 'noticed' : 'MISSED '}  ${what}${by.map((name) => `\n             ${name}`).join('')}`);
        if (!by.length && !(files.ok && trip.ok)) console.log(files.ok ? trip.said : files.said);
      })());
    }
    await Promise.all(running);
  } finally {
    await rm(copy, { recursive: true, force: true });
  }
  return missed === 0;
}

async function main() {
  if (process.platform !== 'darwin') throw new Error('This check needs a Mac, like Spark sync itself.');
  const versions = options.renpy ?? (options.sdk ? [] : RENPY_VERSIONS);
  const sdks = [...(options.sdk ?? []).map((folder) => path.resolve(folder)), ...await Promise.all(versions.map(sdk))];
  const start = Date.now();
  const { program, error } = await build(ROOT);
  if (error) throw new Error(`The tests don’t build:\n${error}`);

  const checks = [
    ['The window: cancelling syncs nothing', run('npx', ['vitest', 'run', 'src/pages/SaveManager.test.tsx'])],
    ['Matching, dates, missing and half-arrived saves', fileTests(program)],
    ...sdks.map((folder) => [`Saves made and opened by ${path.basename(folder)}`, roundTrip(program, folder)]),
  ];
  let ok = true;
  for (const [what, check] of checks) {
    const done = await check;
    console.log(`${done.ok ? 'PASS' : 'FAIL'}  ${what}`);
    for (const line of done.said.match(/^ {2}ok {2}.*$/gm) ?? []) console.log(`    ${line}`);
    if (!done.ok) console.log(done.said);
    ok &&= done.ok;
  }
  if (ok && options.prove) ok = await prove(sdks[0]);
  console.log(`\nSpark sync: ${ok ? 'PASS' : 'FAIL'} in ${Math.round((Date.now() - start) / 1000)} s`);
  return ok;
}

main().then((ok) => { process.exitCode = ok ? 0 : 1; }, (error) => {
  console.error(`\nSpark sync: FAIL\n${error.message}`);
  process.exitCode = 1;
});

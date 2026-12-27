import { readdirSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

/** The functions of a Rust module: their code and, for a command, how the interface calls them. */
function functions(source, module) {
  const code = source.split(/^#\[cfg\(test\)\]\nmod \w+ \{/m)[0].replace(/^\s*\/\/.*$/gm, '');
  return [...code.matchAll(/^([ \t]*)(?:pub(?:\([^)]*\))? )?(async )?fn (\w+)([^{;]*)\{/gm)].map((match) => {
    const [start, indent, isAsync, name, signature] = match;
    const above = code.slice(0, match.index).trimEnd().split('\n').reverse();
    const other = above.findIndex((line) => !line.trim().startsWith('#['));
    const command = above.slice(0, other < 0 ? above.length : other).find((line) => line.trim().startsWith('#[tauri::command'));
    return {
      name,
      module,
      isMethod: /^(?:<[^>]*>)?\(\s*(?:&(?:mut )?)?(?:mut )?self\b/.test(signature),
      body: code.slice(match.index + start.length, code.indexOf(`\n${indent}}`, match.index)),
      onMainThread: Boolean(command) && !isAsync && !command.includes('(async)'),
    };
  });
}

/** Whether `caller` calls `f`: by its name in the same module, else with its module or as a method. */
function calls(caller, f) {
  if (f.isMethod) return new RegExp(`\\.${f.name}\\(`).test(caller.body);
  const path = f.module === 'lib' ? 'crate' : f.module;
  return new RegExp(caller.module === f.module ? `(?<![\\w.:])${f.name}\\(` : `\\b${path}::${f.name}\\(`).test(caller.body);
}

/** The functions that wait for the title lock, themselves or through what they call. */
function waiting(all) {
  const found = all.filter((f) => f.module === 'title_lock' && f.name === 'hold');
  for (const f of found) {
    found.push(...all.filter((caller) => !found.includes(caller) && calls(caller, f)));
  }
  return found;
}

const commands = (files) =>
  waiting(files.flatMap(([module, source]) => functions(source, module)))
    .filter((f) => f.onMainThread)
    .map((f) => f.name);

const rust = readdirSync('src-tauri/src', { recursive: true })
  .map((file) => file.replaceAll('\\', '/'))
  .filter((file) => file.endsWith('.rs') && !file.endsWith('tests.rs'))
  .map((file) => [
    file.replace(/\/mod\.rs$/, '').replace(/\.rs$/, '').split('/').pop(),
    readFileSync(join('src-tauri/src', file), 'utf8'),
  ]);

// Another part of VNCove can hold the lock for up to 30 seconds, and a plain command runs on the
// thread that draws the window.
test('no command waits for the title lock on the main thread', () => {
  expect(commands(rust)).toEqual([]);
});

test('the check above finds a command that waits, however it gets to the lock', () => {
  const lock = ['title_lock', 'pub fn hold(id: &str) {\n    wait();\n}\n'];
  const approval = ['approval', 'impl Title {\n    pub fn edit<T>(&self, change: impl FnOnce() -> T) -> T {\n        title_lock::hold(&self.id);\n    }\n}\n'];
  const command = (attribute, name, body, kind = 'fn') => `#[tauri::command${attribute}]\npub ${kind} ${name}(id: String) {\n    ${body}\n}\n`;
  const lib = [
    command('', 'direct', 'let _held = title_lock::hold(&id);'),
    command('', 'edits', 'Title::new(&id).edit(|| fonts(&id));'),
    command('', 'through_another', 'edits(id)'),
    command('(async)', 'in_the_background', 'title_lock::hold(&id);'),
    command('', 'as_a_task', 'title_lock::hold(&id);', 'async fn'),
    command('', 'harmless', 'read(&id);'),
    'fn uncounted(id: String) {\n    title_lock::hold(&id);\n}\n',
  ].join('\n');
  const wrapper = ['commands', command('', 'counted', 'crate::uncounted(id)')];
  expect(commands([lock, approval, ['lib', lib], wrapper]).sort()).toEqual(['counted', 'direct', 'edits', 'through_another']);
});

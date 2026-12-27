import { createHash } from 'node:crypto';
import { readFileSync, readdirSync } from 'node:fs';
import { join } from 'node:path';
import { expect, test } from 'vitest';

// Nothing in VNCove is written for one title. These are titles, creator accounts and names from
// inside games that must not appear in its source, as `length:hash` of the name in lowercase
// letters and digits, so that this file does not name them. To add one:
//   node -e 'const k=process.argv[1].toLowerCase().replace(/[^\p{L}\p{N}]/gu,"");console.log(k.length+":"+require("crypto").createHash("sha256").update(k).digest("hex").slice(0,16))' "Name"
// Compatibility results in the docs may name the titles that were tried.
const BLOCKED = [
  '25:edb37311a4b6e80f', '11:138ec5ccb21a1138', '16:30d2ecc2dd66bb34', '13:5e9424f800603b7b',
  '15:b47e0ebdc85f911f', '18:3843e021aa7e2b96', '15:4c463b7e247cebf6', '9:ff58f1ca67652439',
  '13:dd9ed8d6ac0a9084', '19:ea69aac88ab38ab0', '6:0d567ad48e35b81c', '10:18bf233388646522',
  '12:8334f0dc169fc5e3', '12:f5b5ef07e802c7fc', '9:58cfb349e4c7f01e', '7:d6e822eb2261e4fa',
  '22:ef9e927555a66224', '8:d809fd8bfe5af79a', '4:0d4aeb2503895df7', '11:bada7313cd0a5b49',
  '7:f01b719ecaf6bc34', '10:af18c533052f47a9', '10:b5a8a83bc9bfa674', '9:aa8ddab61c78b041',
  '17:c29fbd17923e6c80', '6:57ee16ee6e1d85b8', '13:57440d9d2997205b', '15:3d64ce602da90649',
  '9:b2117912f074f3dc', '7:7842dd2680ccda06', '18:cabfadfcf9062ded', '6:3e3596b7805dc841',
  '11:7a866ecd140b6600', '7:d83fae7c205203cf', '5:82a672d4a5541ac9', '6:2651228672a5312c',
  '5:fe824cc2957a6922', '8:996f5c5aa3b1f466',
  // Names from inside games: characters, art files and scenes.
  '9:6082f31688c20df5', '9:ed2e327f3d4061e1', '9:701fdd9e02ae4fd3', '9:d383d5337516b8d0',
  '7:d09dc63e2271b759', '9:ca821e87d66609c5', '6:fb61a281ed528310', '13:71b0eae0bfb72103',
  '14:801f47764008300b', '6:ee5faaf198c80f7e',
  '11:1b8649a65689b2ba', '16:3fbedb5b3e45db4c',
];

// Titles that are also everyday phrases. In prose, with the later words in lowercase, they pass.
const EVERYDAY = new Set(['13:5e9424f800603b7b']);

// Made-up account names that examples and tests may use.
const PLACEHOLDERS = new Set(['www', 'api', 'img', 'static', 'example', 'creator', 'user', 'dev', 'studio', 'x']);
const MAX_WORDS = 6;

const blocked = new Set(BLOCKED);
const lengths = new Set(BLOCKED.map((entry) => Number(entry.split(':')[0])));
const seen = new Map();

const keyId = (key) => `${key.length}:${createHash('sha256').update(key).digest('hex').slice(0, 16)}`;

function isBlocked(key) {
  if (!lengths.has(key.length)) return false;
  let found = seen.get(key);
  if (found === undefined) {
    found = blocked.has(keyId(key));
    seen.set(key, found);
  }
  return found;
}

/** The words of a line, with `CamelCase`, `snake_case` and punctuation split apart. */
function words(line) {
  return line
    .replace(/(\p{Ll})(\p{Lu})/gu, '$1 $2')
    .replace(/(\p{Lu})(\p{Lu}\p{Ll})/gu, '$1 $2')
    .toLowerCase()
    .split(/[^\p{L}\p{N}]+/u)
    .filter(Boolean);
}

/** The words as a sentence would hold them: spaced, and only the first one perhaps capitalized. */
function inProse(line, [first, ...rest]) {
  const start = `[${first[0]}${first[0].toUpperCase()}]${first.slice(1)}`;
  return rest.length > 0 && new RegExp(`(?<![\\p{L}\\p{N}])${[start, ...rest].join(' ')}(?![\\p{L}\\p{N}])`, 'u').test(line);
}

export function violations(line) {
  const found = [];
  for (const [, account] of line.matchAll(/([a-z0-9][a-z0-9-]*)\.itch\.io/gi)) {
    if (!PLACEHOLDERS.has(account.toLowerCase())) found.push('an itch.io game address');
  }
  // As written and split, so both `PaperMoon` and `Paper Moon` are seen.
  const lists = [words(line), line.toLowerCase().split(/[^\p{L}\p{N}]+/u).filter(Boolean)];
  for (const list of lists) {
    for (let start = 0; start < list.length; start++) {
      let key = '';
      const run = list.slice(start, start + MAX_WORDS);
      for (let end = 0; end < run.length; end++) {
        key += run[end];
        if (isBlocked(key) && !(EVERYDAY.has(keyId(key)) && inProse(line, run.slice(0, end + 1)))) {
          found.push('a real title or creator');
        }
      }
    }
  }
  return [...new Set(found)];
}

test('the source names no real title, creator or itch.io game', () => {
  const files = ['index.html'];
  for (const root of ['src', 'src-tauri/src', 'src-tauri/native', 'scripts', 'public', 'site/src']) {
    for (const path of readdirSync(root, { recursive: true })) {
      const file = join(root, path);
      // The docs pages report which titles were tried. `scripts/local` is each developer's own.
      if (/^(?:site\/src\/docs|scripts\/local)\//.test(file.replaceAll('\\', '/'))) continue;
      if (/\.(?:[cm]?[jt]sx?|css|html|svg|rs|json|swift|py|sh|command|txt)$/.test(file)) files.push(file);
    }
  }
  const all = files.flatMap((file) =>
    readFileSync(file, 'utf8')
      .split('\n')
      .flatMap((line, index) => violations(line).map((what) => `${file}:${index + 1} ${what}`))
  );
  expect(all).toEqual([]);
}, 30_000);

test('the check sees a blocked name however it is written', () => {
  // A made-up name, blocked for this test only.
  blocked.add(`${'thelanternkeeper'.length}:${createHash('sha256').update('thelanternkeeper').digest('hex').slice(0, 16)}`);
  lengths.add('thelanternkeeper'.length);
  seen.clear();
  for (const line of ['"TheLanternKeeper"', 'title: The Lantern Keeper,', 'the_lantern_keeper.rpy', 'thelanternkeeper']) {
    expect(violations(line), line).toEqual(['a real title or creator']);
  }
  expect(violations('https://someone.' + 'itch.io/a-game')).toEqual(['an itch.io game address']);
  expect(violations('https://example.itch.io/a-game and https://itch.io/games')).toEqual([]);
});

test('an everyday phrase that is also a title passes as prose', () => {
  // A made-up title, blocked for this test only.
  const id = keyId('afterhours');
  blocked.add(id);
  EVERYDAY.add(id);
  lengths.add('afterhours'.length);
  seen.clear();
  for (const line of ['The shop is closed after hours.', 'After hours, the work stops.']) {
    expect(violations(line), line).toEqual([]);
  }
  for (const line of ['title: After Hours', '"AfterHours"', 'after_hours.rpy']) {
    expect(violations(line), line).toEqual(['a real title or creator']);
  }
});

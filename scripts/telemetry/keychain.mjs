#!/usr/bin/env node
// Stores a secret from standard input in this Mac's Keychain, so that it never appears on a command
// line:  keychain.mjs weekly-key < file
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { KEYCHAIN_SERVICE, run } from './posthog.mjs';

await run(import.meta.url, async ([account, ...rest]) => {
  if (!/^[a-z-]+$/.test(account ?? '') || rest.length > 0) throw new Error('Give one name, such as weekly-key.');
  const secret = readFileSync(0, 'utf8').trim();
  // `security -i` reads its commands from standard input. Quotes and backslashes would end the value.
  if (!/^[\x21-\x7e]+$/.test(secret) || /["\\]/.test(secret)) throw new Error('That isn’t a plain secret on one line.');
  const input = `add-generic-password -U -s ${KEYCHAIN_SERVICE} -a ${account} -w "${secret}"\n`;
  const { status } = spawnSync('/usr/bin/security', ['-i'], { input, stdio: ['pipe', 'ignore', 'ignore'] });
  if (status !== 0) throw new Error('The Keychain didn’t take it.');
  console.log(`Stored “${account}” under “${KEYCHAIN_SERVICE}”.`);
});

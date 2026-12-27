#!/usr/bin/env node
// Finds the source line of a place in the interface, such as assets/index-Ab1.js:1:2345. Check out
// the version that crashed first: this builds it again, and the same code gives the same file name.
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { SourceMap } from 'node:module';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { run } from './posthog.mjs';

await run(import.meta.url, async ([place, ...rest]) => {
  const [, file, line, column] = /^(assets\/[\w-]+\.js):(\d+):(\d+)$/.exec(place ?? '') ?? [];
  if (!file || rest.length > 0) throw new Error('Give one place, such as assets/index-Ab1.js:1:2345.');
  const { build } = await import('vite');
  const outDir = mkdtempSync(join(tmpdir(), 'vncove-locate-'));
  try {
    await build({ logLevel: 'error', build: { outDir, sourcemap: 'hidden', emptyOutDir: true } });
    let map;
    try {
      map = new SourceMap(JSON.parse(readFileSync(join(outDir, `${file}.map`), 'utf8')));
    } catch {
      throw new Error(`This version of the code doesn’t build ${file}. Check out the version from the report.`);
    }
    const { originalSource, originalLine, originalColumn } = map.findEntry(line - 1, column - 1);
    console.log(originalSource ? `${originalSource.replace(/^(\.\.\/)+/, '/').replace(`${process.cwd()}/`, '')}:${originalLine + 1}:${originalColumn + 1}` : 'Not in the source map.');
  } finally {
    rmSync(outDir, { recursive: true });
  }
});

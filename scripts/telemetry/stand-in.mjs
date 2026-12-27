#!/usr/bin/env node
// Takes PostHog's place on this computer and prints every message it gets, one per line. A build of
// VNCove that isn't an official release sends to it when started with
// VNCOVE_TELEMETRY_MOCK=http://127.0.0.1:8123
import { createServer } from 'node:http';
import { run } from './posthog.mjs';

await run(import.meta.url, async ([port = '8123']) => {
  createServer((request, response) => {
    const parts = [];
    request.on('data', (part) => parts.push(part)).on('end', () => {
      const { batch = [] } = JSON.parse(Buffer.concat(parts).toString() || '{}');
      for (const message of batch) console.log(JSON.stringify(message));
      response.writeHead(200, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify({ results: Object.fromEntries(batch.map(({ uuid }) => [uuid, { result: 'ok' }])) }));
    });
  }).listen(Number(port), '127.0.0.1', () => console.error(`Listening on http://127.0.0.1:${port}`));
});

#!/usr/bin/env node
// The weekly job: prints the summary, deletes the data of installs that asked for it, and writes a
// draft for each new crash. It posts nothing. The drafts wait in the state folder for the maintainer. `--dry-run` deletes and writes nothing.
import { existsSync } from 'node:fs';
import { join } from 'node:path';
import { PostHog, readState, run, stateFolder, WEEKLY_KEY, writeState } from './posthog.mjs';
import { asText, deletionRequests, fingerprint, summarize } from './summary.mjs';

/** Most that PostHog takes at once. */
const AT_ONCE = 1000;
/** Requests that may fail before the rest waits for the next run. */
const MOST_FAILURES = 3;
const MOST_DRAFTS = 10;

/** Asks PostHog to delete everything from installs that asked for it. Returns counts, never numbers.
 *  Whoever is still there at the next run is asked about again, so nothing has to be tried one by one. */
export async function handleDeletions(posthog) {
  const { open, asked } = await deletionRequests(posthog);
  const today = new Date().toISOString();
  const done = { date: today.slice(0, 10), asked: open.length, accepted: 0, gone: 0, failed: 0 };
  const problems = [];
  for (let at = 0; at < open.length; at += AT_ONCE) {
    const some = open.slice(at, at + AT_ONCE);
    if (problems.length >= MOST_FAILURES) {
      done.failed += some.length;
      continue;
    }
    try {
      const answer = await posthog.call('POST', 'persons/bulk_delete/', { distinct_ids: some, delete_events: true, delete_recordings: true });
      // Someone who was deleted meanwhile isn't found, and isn't a failure.
      const found = Math.min(answer.persons_found ?? some.length, some.length);
      const accepted = Math.min((answer.persons_queued_for_deletion ?? 0) + (answer.persons_deleted ?? 0), found);
      done.accepted += accepted;
      done.gone += some.length - found;
      done.failed += found - accepted;
      for (const install of some) asked[fingerprint(install)] ??= today;
    } catch (error) {
      done.failed += some.length;
      problems.push(error.message.replace(/[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}/g, '(install)'));
    }
    writeState('asked.json', asked);
  }
  if (open.length === 0) writeState('asked.json', asked);
  return { ...done, problems };
}

/** An issue about a crash, without anything that tells installs apart. */
export function draft(crash) {
  const steps = crash.trace.length > 0 ? crash.trace.map((name) => `- \`${name}\``) : ['- none, which is normal on Windows and for a hard crash'];
  return {
    name: `${crash.crash.replace(/[^A-Za-z0-9]+/g, '-').slice(0, 240)}.md`,
    text: [
      `# [Crash]: ${crash.crash}`,
      '',
      'From automatic crash reports. They hold no error text and nothing about the reader’s games. Anyone can send made-up ones, so check that the place exists.',
      '',
      `- Last seen at: \`${crash.place}\``,
      `- Versions: ${crash.versions}`,
      `- Systems: ${crash.systems}`,
      `- Last 7 days: ${crash.times} times`,
      '',
      'Where in VNCove’s code, innermost first:',
      ...steps,
      '',
    ].join('\n'),
  };
}

/** A Rust file that this copy of the repository has. Other places can't be looked up here. */
const exists = ({ place }) => !place.startsWith('src/') || existsSync(new URL(`../../src-tauri/${place.split(':')[0]}`, import.meta.url));

function writeDrafts(crashes) {
  const recent = crashes.filter((crash) => crash.is_new);
  const real = recent.filter(exists);
  // One that the maintainer edited or declined stays as it is.
  const open = real.map(draft).filter(({ name }) => !existsSync(join(stateFolder(), 'drafts', name)));
  return {
    written: open.slice(0, MOST_DRAFTS).map(({ name, text }) => writeState(join('drafts', name), text)),
    later: Math.max(open.length - MOST_DRAFTS, 0),
    unknown: recent.length - real.length,
  };
}

await run(import.meta.url, async (args) => {
  if (args.some((arg) => arg !== '--dry-run')) throw new Error('Use --dry-run or nothing.');
  const posthog = new PostHog(WEEKLY_KEY);
  const summary = await summarize(posthog);
  console.log(asText(summary));
  if (args.includes('--dry-run')) return;

  const { problems, ...done } = await handleDeletions(posthog);
  if (done.asked > 0) writeState('deletions.json', [...readState('deletions.json', []), done]);
  const { written, later, unknown } = writeDrafts(summary.crashes);
  console.log(`\nAsked PostHog to delete the data of ${done.asked} installs: ${done.accepted} accepted, ${done.gone} already gone, ${done.failed} failed.`);
  console.log(written.length > 0 ? `Drafts to review:\n${written.map((file) => `  ${file}`).join('\n')}` : 'No new drafts.');
  if (later > 0) console.log(`${later} more new crashes got no draft yet. The next run takes them.`);
  if (unknown > 0) console.log(`${unknown} new crashes got no draft, because VNCove has no such file here. They are made up, or from another version than this checkout.`);
  if (done.failed > 0) throw new Error(['Some deletions failed. The next run asks for them again.', ...problems].join('\n'));
});

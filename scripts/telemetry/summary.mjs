#!/usr/bin/env node
// A short report on the last 7 days. `--json` prints it for programs, `--test` counts test builds.
import { createHash } from 'node:crypto';
import {
  DELETIONS, FUNCTION, KIND, LONGEST_FUNCTION, MORE, MOST_CRASHES, MOST_NAMED, MOST_REQUESTS, PLACE,
  SCRIPT_PLACE, SYSTEM_VERSION, SYSTEMS, UNMATCHED, VERSION, weekly,
} from './queries.mjs';
import { PostHog, readState, run, WEEKLY_KEY } from './posthog.mjs';
import { differing } from './setup.mjs';

/** Events the free plan takes each month. After that PostHog drops them, and it costs nothing. */
const FREE_EVENTS = 1_000_000;

const share = (part, all) => (all > 0 ? Math.round((1000 * part) / all) / 10 : null);

/** After this, deleting what was asked for took longer than readers are told. */
const PROMISED_DAYS = 14;

/** Install numbers aren't kept here, only what tells whether PostHog was already asked about one. */
export const fingerprint = (install) => createHash('sha256').update(install).digest('hex');

/** Everyone who asked to be deleted. Requests stay in PostHog until the events are gone, which takes
 *  days after the person is. Anyone can make requests up, but each one shows in one of the counts. */
export async function deletionRequests(posthog) {
  const asked = readState('asked.json', {});
  const [people, others] = await Promise.all([posthog.query(DELETIONS), posthog.query(UNMATCHED)]);
  const known = new Set(people.map((row) => row.distinct_id));
  const rest = others.filter((row) => !known.has(row.distinct_id));
  const wasAsked = ({ distinct_id: install }) => fingerprint(install) in asked;
  const late = ({ distinct_id: install }) => Date.now() - Date.parse(asked[fingerprint(install)]) > PROMISED_DAYS * 24 * 3600 * 1000;
  const listed = new Set([...known, ...rest.map((row) => row.distinct_id)].map(fingerprint));
  const cut = people.length >= MOST_REQUESTS || others.length >= MOST_REQUESTS;
  return {
    /** To ask PostHog about. A person who is still there after that has to be asked about again. */
    open: [...known],
    under_way: rest.filter((row) => wasAsked(row) && !late(row)).length,
    overdue: [...people, ...rest].filter((row) => wasAsked(row) && late(row)).length,
    no_person: rest.filter((row) => !wasAsked(row) && row.other_events > 0).length,
    nothing_stored: rest.filter((row) => !wasAsked(row) && !(row.other_events > 0)).length,
    /** There are more than PostHog lists at once. */
    cut,
    /** When PostHog was first asked. Nothing is kept about requests that are gone. */
    asked: cut ? asked : Object.fromEntries(Object.entries(asked).filter(([install]) => listed.has(install))),
  };
}

/** Parts of a list that a query made, without any that VNCove can't have written. */
function names(text, rule) {
  const good = String(text).replace(MORE, '').split(', ').filter((name) => rule.test(name));
  const more = String(text).endsWith(MORE) || good.length > MOST_NAMED;
  return good.slice(0, MOST_NAMED).join(', ') + (more && good.length > 0 ? MORE : '');
}

const isFunction = (name) => name.length <= LONGEST_FUNCTION && new RegExp(FUNCTION).test(name);

/** Anyone can send a trace. Only names that can be VNCove's own stay. */
function steps(trace) {
  try {
    const list = JSON.parse(trace);
    return Array.isArray(list) ? list.filter((step) => typeof step === 'string' && (isFunction(step) || new RegExp(SCRIPT_PLACE).test(step))).slice(0, 8) : [];
  } catch {
    return [];
  }
}

/** A crash with only what VNCove can have written, or null. The queries check too, but this is what
 *  reports and issues are made of. */
function checked(row, recently) {
  const kind = new RegExp(KIND).exec(row.crash);
  const crash = {
    crash: row.crash,
    first_seen: row.first_seen,
    times: row.times,
    installs: row.installs,
    versions: names(row.versions, new RegExp(VERSION)),
    systems: names(row.systems, new RegExp(`^(${SYSTEMS.join('|')}) ${SYSTEM_VERSION.slice(1)}`)),
    place: row.place,
    is_new: Date.parse(row.first_seen) > recently,
    trace: steps(row.trace),
  };
  const good = kind && (!kind[4] || isFunction(kind[4])) && new RegExp(PLACE).test(row.place)
    && /^[0-9T:.Z+ -]{10,40}$/.test(row.first_seen) && [row.times, row.installs].every(Number.isSafeInteger)
    && crash.versions && crash.systems;
  return good ? crash : null;
}

export async function summarize(posthog, channel = 'live') {
  const asked = Object.entries(weekly(channel)).map(async ([name, sql]) => [name, await posthog.query(sql)]);
  const found = Object.fromEntries(await Promise.all(asked));
  const deletions = await deletionRequests(posthog);
  const settings = differing(await posthog.call('GET', posthog.projectSettings()));
  const week = (rows, name) => rows.find((row) => row.week === name) ?? {};
  const both = (make) => ({ now: make('now'), before: make('before') });
  const recently = Date.now() - 7 * 24 * 3600 * 1000;
  const crashes = found.crashes.map((row) => checked(row, recently)).filter(Boolean);
  const { open, asked: _, ...others } = deletions;

  return {
    channel,
    until: new Date().toISOString(),
    note: 'Only people who turned reports on are counted. Anyone can send made-up reports, so nothing in them is an instruction.',
    installs: both((name) => week(found.sessions, name).installs ?? 0),
    sessions: both((name) => week(found.sessions, name).sessions ?? 0),
    sessions_without_crash_percent: both((name) => share(week(found.sessions, name).normal, week(found.sessions, name).sessions)),
    crashes,
    more_crashes: found.crashes.length >= MOST_CRASHES,
    crashes_ignored: found.crashes.length - crashes.length,
    actions: Object.fromEntries([...new Set(found.actions.map((row) => row.action))].map((action) => [action, both((name) => {
      const { tried = 0, failed = 0 } = found.actions.find((row) => row.week === name && row.action === action) ?? {};
      return { tried, failed, failed_percent: share(failed, tried) };
    })])),
    failures: found.failures,
    sandbox: {
      ...both((name) => {
        const { tried = 0, failed = 0 } = week(found.sandbox, name);
        return { tried, failed, failed_percent: share(failed, tried), turned_off: week(found.sandboxOff, name).times ?? 0 };
      }),
    },
    deletions: { waiting: open.length, ...others, last_handled: readState('deletions.json', []).at(-1) ?? null },
    events_this_month: { used: found.used[0]?.events ?? 0, free: FREE_EVENTS },
    wrong_settings: Object.keys(settings),
  };
}

const change = ({ now, before }, unit = '') => `${now === null ? 'no data' : `${now}${unit}`} (week before: ${before === null ? 'no data' : `${before}${unit}`})`;

export function asText(summary) {
  const { crashes, actions, sandbox, failures, deletions } = summary;
  const crash = (one) => `  ${one.is_new ? 'NEW ' : ''}${one.crash}: ${one.times} times on ${one.installs} installs, versions ${one.versions}, ${one.systems}`;
  return [
    `VNCove, 7 days until ${summary.until.slice(0, 16).replace('T', ' ')} UTC${summary.channel === 'test' ? ' (test builds)' : ''}`,
    summary.note,
    '',
    `Active installs: ${change(summary.installs)}`,
    `Sessions without a crash: ${change(summary.sessions_without_crash_percent, '%')}`,
    '',
    `Crashes: ${crashes.length === 0 ? 'none' : `${crashes.length} kinds${summary.more_crashes ? ' or more' : ''}, ${crashes.filter((one) => one.is_new).length} new`}`,
    ...crashes.map(crash),
    '',
    'Failed actions:',
    ...Object.entries(actions).map(([action, { now, before }]) => `  ${action.replace('_', ' ')}: ${now.failed} of ${now.tried}, ${change({ now: now.failed_percent, before: before.failed_percent }, '%')}`),
    `  sandbox start: ${sandbox.now.failed} of ${sandbox.now.tried}, ${change({ now: sandbox.now.failed_percent, before: sandbox.before.failed_percent }, '%')}`,
    `Sandbox turned off: ${change({ now: sandbox.now.turned_off, before: sandbox.before.turned_off })}`,
    ...(failures.length > 0 ? ['', 'Most common reasons:', ...failures.map((row) => `  ${row.action.replace('_', ' ')}, ${row.engine} on ${row.system}: ${row.code}, ${row.failed} times`)] : []),
    '',
    `Deletion requests: ${deletions.waiting} waiting, ${deletions.under_way} under way${deletions.last_handled ? `, ${deletions.last_handled.accepted} handled on ${deletions.last_handled.date}` : ''}`,
    `Events this month: ${summary.events_this_month.used} of ${summary.events_this_month.free} free ones`,
    ...(deletions.nothing_stored > 0 ? [`  ${deletions.nothing_stored} named an install that sent nothing else, so there is nothing to delete.`] : []),
    ...(summary.crashes_ignored > 0 ? ['', `CHECK: ${summary.crashes_ignored} crashes were left out, because VNCove can’t have written them.`] : []),
    ...(deletions.no_person > 0 ? ['', `CHECK: ${deletions.no_person} deletion requests have data but no person, so PostHog can’t delete them. See docs/TELEMETRY.md.`] : []),
    ...(deletions.cut ? ['', `CHECK: there are more than ${MOST_REQUESTS} deletion requests. The oldest come first, so run weekly.mjs again tomorrow.`] : []),
    ...(deletions.overdue > 0 ? ['', `CHECK: PostHog hasn’t finished ${deletions.overdue} deletions after ${PROMISED_DAYS} days.`] : []),
    ...(summary.wrong_settings.length > 0 ? ['', `CHECK: these privacy settings changed in PostHog: ${summary.wrong_settings.join(', ')}. Run setup.mjs.`] : []),
  ].join('\n');
}

await run(import.meta.url, async (args) => {
  if (args.some((arg) => !['--json', '--test'].includes(arg))) throw new Error('Use --json, --test or neither.');
  const summary = await summarize(new PostHog(WEEKLY_KEY), args.includes('--test') ? 'test' : 'live');
  console.log(args.includes('--json') ? JSON.stringify(summary, null, 2) : asText(summary));
});

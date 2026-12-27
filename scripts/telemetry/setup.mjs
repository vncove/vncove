#!/usr/bin/env node
// Sets VNCove's PostHog project up, and can be run again at any time: it changes what differs and
// makes what is missing.
//
//   setup.mjs                  settings, dashboards and alerts for the real numbers
//   setup.mjs --check          only says which settings differ
//   setup.mjs --test           the same dashboards and alerts for test builds, named "Test: …"
//   setup.mjs --remove-test    removes those again
import { alerts, dashboards } from './queries.mjs';
import { PostHog, run, SETUP_KEY } from './posthog.mjs';

/** What VNCove doesn't use is off, and the IP address is thrown away. */
export const PROJECT_SETTINGS = {
  anonymize_ips: true,
  autocapture_opt_out: true,
  autocapture_exceptions_opt_in: false,
  autocapture_web_vitals_opt_in: false,
  capture_console_log_opt_in: false,
  capture_dead_clicks: false,
  capture_performance_opt_in: false,
  conversations_enabled: false,
  heatmaps_opt_in: false,
  inject_web_apps: false,
  proactive_tasks_enabled: false,
  session_recording_opt_in: false,
  surveys_opt_in: false,
  timezone: 'UTC',
};

/** Belong to the account and not to the project, so a project's key can't change them. */
const BY_HAND = 'Check by hand under Organization settings: AI training is off, AI data processing is off, public sharing is off, and “Discard client IP data” is on for new projects.';

/** Settings that aren't as they should be, as `{name: [is, should be]}`. PostHog has some as null when off. */
export function differing(project) {
  const wrong = Object.entries(PROJECT_SETTINGS).filter(([name, value]) => (value === false ? Boolean(project[name]) : project[name] !== value));
  return Object.fromEntries(wrong.map(([name, value]) => [name, [project[name], value]]));
}

const TAG = 'vncove-script';
const NOTE = 'Counts only people who turned reports on in VNCove, and says nothing about everyone else. Made by scripts/telemetry/setup.mjs, which overwrites changes made here.';

function insightBody({ name, description, sql, chart }, dashboard) {
  const source = { kind: 'HogQLQuery', query: sql };
  return {
    name,
    description,
    tags: [TAG],
    ...(dashboard && { dashboards: [dashboard] }),
    query: { kind: 'DataVisualizationNode', source, display: chart === 'line' ? 'ActionsLineGraph' : 'ActionsTable' },
  };
}

/** Makes `body` at `path`, or changes the one that has its name and this script's mark. */
async function put(posthog, path, existing, body) {
  const same = existing.find((one) => one.name === body.name && !one.deleted && (one.tags ?? [TAG]).includes(TAG));
  return same ? posthog.call('PATCH', `${path}${same.id}/`, body) : posthog.call('POST', path, body);
}

async function putDashboards(posthog, channel, prefix) {
  const [boards, insights] = [await posthog.all('dashboards/'), await posthog.all('insights/?basic=true')];
  const links = [];
  for (const { name, description, charts } of dashboards(channel)) {
    const board = await put(posthog, 'dashboards/', boards, { name: prefix + name, description, tags: [TAG], pinned: channel === 'live' });
    const isNew = !boards.some((one) => one.id === board.id);
    if (isNew) await posthog.call('POST', `dashboards/${board.id}/create_text_tile/`, { body: NOTE });
    for (const chart of charts) {
      await put(posthog, 'insights/', insights, insightBody({ ...chart, name: prefix + chart.name }, board.id));
    }
    links.push(`${prefix}${name}: ${posthog.api}/project/${posthog.project}/dashboard/${board.id}`);
  }
  return links;
}

async function putAlerts(posthog, channel, prefix) {
  const me = await posthog.call('GET', '/api/users/@me/');
  const [insights, existing] = [await posthog.all('insights/?basic=true'), await posthog.all('alerts/')];
  for (const { name, description, sql, column, label, above, every } of alerts(channel)) {
    const insight = await put(posthog, 'insights/', insights, insightBody({ name: `${prefix}Alert: ${name}`, description, sql, chart: 'table' }));
    await put(posthog, 'alerts/', existing, {
      name: prefix + name,
      insight: insight.id,
      subscribed_users: [me.id],
      enabled: true,
      calculation_interval: every,
      condition: { type: 'absolute_value' },
      threshold: { configuration: { type: 'absolute', bounds: { upper: above } } },
      config: { type: 'HogQLAlertConfig', evaluation: 'last_row', column, label_column: label },
    });
  }
}

/** Location lookup is a transformation of its own. VNCove also asks for none with every message. */
async function stopLocationLookup(posthog) {
  const found = await posthog.all('hog_functions/?type=transformation');
  for (const one of found.filter((f) => f.enabled)) {
    await posthog.call('PATCH', `hog_functions/${one.id}/`, { enabled: false });
    console.log(`Turned off the transformation “${one.name}”.`);
  }
}

async function removeTest(posthog) {
  for (const path of ['alerts/', 'dashboards/', 'insights/']) {
    const ours = (await posthog.all(path)).filter((one) => one.name?.startsWith('Test: ') && (one.tags ?? [TAG]).includes(TAG));
    for (const one of ours) {
      if (path === 'alerts/') await posthog.call('DELETE', `${path}${one.id}/`);
      else await posthog.call('PATCH', `${path}${one.id}/`, { deleted: true });
    }
    console.log(`Removed ${ours.length} test ${path.slice(0, -1)}.`);
  }
}

await run(import.meta.url, async (args) => {
  const known = ['--check', '--test', '--remove-test'];
  if (args.length > 1 || args.some((arg) => !known.includes(arg))) throw new Error(`Use one of: ${known.join(', ')}, or none.`);
  const posthog = new PostHog(SETUP_KEY);
  if (args[0] === '--remove-test') return removeTest(posthog);

  let wrong = differing(await posthog.call('GET', posthog.projectSettings()));
  for (const [name, [is, should]] of Object.entries(wrong)) console.log(`${name} is ${is}, should be ${should}`);
  if (args[0] === '--check') {
    console.log(Object.keys(wrong).length === 0 ? 'All project settings are right.' : 'Run setup.mjs to correct them.');
    console.log(BY_HAND);
    if (Object.keys(wrong).length > 0) process.exitCode = 1;
    return;
  }
  if (Object.keys(wrong).length > 0) {
    await posthog.call('PATCH', posthog.projectSettings(), Object.fromEntries(Object.entries(wrong).map(([name, [, should]]) => [name, should])));
    wrong = differing(await posthog.call('GET', posthog.projectSettings()));
    // Dashboards would only hide that the promise in PRIVACY.md isn't kept.
    if (Object.keys(wrong).length > 0) throw new Error(`PostHog didn’t take these settings: ${Object.keys(wrong).join(', ')}`);
  }
  await stopLocationLookup(posthog);

  const [channel, prefix] = args[0] === '--test' ? ['test', 'Test: '] : ['live', ''];
  const links = await putDashboards(posthog, channel, prefix);
  await putAlerts(posthog, channel, prefix);
  console.log([...links, `${alerts().length} alerts are on.`, BY_HAND].join('\n'));
});

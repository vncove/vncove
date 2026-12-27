// What the dashboards, alerts and the weekly summary ask for.
//
// The project key is in the app and anyone can send anything with it. So every query keeps only
// what VNCove itself could have sent. The rules are those of `src-tauri/src/telemetry/message.rs`.
// Every text and list is also capped, because the results are mailed and read by other programs.

export const ENGINES = ['renpy', 'rpgmaker', 'unity', 'kirikiri', 'tyrano', 'godot', 'other'];
export const SYSTEMS = ['macos', 'windows', 'linux', 'other'];
export const PROCESSORS = ['aarch64', 'x86_64', 'other'];
export const DISTRIBUTIONS = ['ubuntu', 'debian', 'fedora', 'arch', 'linuxmint', 'opensuse', 'manjaro', 'pop', 'nixos', 'steamos', 'other'];
export const FEATURES = ['save_manager', 'art_shelf', 'music_shelf', 'translate', 'journal'];
export const CODES = [
  'not_found', 'permission', 'read_only', 'disk_full', 'game_running', 'sandbox_start', 'sandbox_folder',
  'needs_wine', 'no_launcher', 'no_runtime', 'not_confirmed', 'bad_archive', 'too_large', 'wrong_engine',
  'unclear_place', 'changed', 'link', 'no_saves', 'not_verified', 'unsupported', 'timeout', 'database',
  'stopped', 'other',
];
export const FAULTS = [
  'unwrap_none', 'unwrap_error', 'out_of_bounds', 'arithmetic', 'borrow', 'assertion', 'unreachable', 'panic',
  'unexpected_close', 'Error', 'TypeError', 'RangeError', 'ReferenceError', 'SyntaxError', 'URIError',
  'EvalError', 'AggregateError', 'DOMException',
];

const list = (words) => `(${words.map((word) => `'${word}'`).join(', ')})`;
const property = (name) => `toString(properties.${name})`;
export const VERSION = '^[0-9]{1,4}[.][0-9]{1,4}[.][0-9]{1,4}(-(alpha|beta|rc)([.][0-9]{1,4})?)?$';
const RUST_FILE = 'src/[a-z0-9_/]{1,80}[.]rs';
const SCRIPT_FILE = 'assets/[A-Za-z0-9_-]{1,60}[.]js';
export const SCRIPT_PLACE = `^${SCRIPT_FILE}:[0-9]{1,7}:[0-9]{1,7}$`;
export const PLACE = `^(outside|${RUST_FILE}:[0-9]{1,7}|${SCRIPT_FILE}:[0-9]{1,7}:[0-9]{1,7})$`;
/** At most `LONGEST_FUNCTION` characters. */
export const FUNCTION = '^vncove(::[A-Za-z0-9_]+)+$';
export const LONGEST_FUNCTION = 120;
/** What `CRASH_KIND` makes. The function is in the last group. */
export const KIND = `^(${FAULTS.join('|')}) in (outside|${RUST_FILE}|${SCRIPT_FILE})( \\((vncove(::[A-Za-z0-9_]+)+)\\))?$`;
/** Versions or systems named for one crash. */
export const MOST_NAMED = 10;
export const MORE = ' and more';

export const SYSTEM_VERSION = `^([0-9]{1,4}|(${DISTRIBUTIONS.join('|')})( [0-9]{1,4})?)$`;

const FINISHED = ['import_finished', 'game_launched', 'sandbox_started', 'backup_finished', 'restore_finished', 'game_update_finished'];

/** `event` as sent by VNCove. `channel` is `live`, or `test` for the test copies. */
function from(event, channel) {
  const rules = [
    `event = '${event}'`,
    `properties.channel = '${channel}'`,
    `match(${property('app_version')}, '${VERSION}')`,
    `properties.system in ${list(SYSTEMS)}`,
    `match(${property('system_version')}, '${SYSTEM_VERSION}')`,
    `properties.processor in ${list(PROCESSORS)}`,
  ];
  if (event === 'crash') rules.push(`properties.error in ${list(FAULTS)}`, `match(${property('place')}, '${PLACE}')`);
  if (event === 'app_opened') rules.push("properties.result in ('normal', 'after_unexpected_close')");
  if (event === 'feature_opened') rules.push(`properties.feature in ${list(FEATURES)}`);
  if (event === 'sandbox_turned_off') rules.push(`properties.engine in ${list(ENGINES)}`);
  if (FINISHED.includes(event)) {
    rules.push(
      `properties.engine in ${list(ENGINES)}`,
      `(properties.result = 'ok' or (properties.result = 'failed' and properties.code in ${list(CODES)}))`,
    );
  }
  return `from events where ${rules.join(' and ')}`;
}

/** Lines move between versions, so a crash is known by its file and function. */
const FIRST_FUNCTION = `JSONExtractString(${property('trace')}, 1)`;
const CRASH_KIND = `concat(${property('error')}, ' in ', splitByChar(':', ${property('place')})[1], if(match(${FIRST_FUNCTION}, '${FUNCTION}') and length(${FIRST_FUNCTION}) <= ${LONGEST_FUNCTION}, concat(' (', ${FIRST_FUNCTION}, ')'), ''))`;
/** The last few of a sorted list, so that new versions stay in it. */
const named = (value) => `concat(arrayStringConcat(arraySlice(arraySort(groupUniqArray(${value})), -${MOST_NAMED}), ', '), if(uniq(${value}) > ${MOST_NAMED}, '${MORE}', ''))`;
const last = (days) => `timestamp > now() - interval ${days} day`;
const percent = (part, all) => `if(${all} = 0, null, round(100 * ${part} / ${all}, 1))`;
const worked = percent("countIf(properties.result = 'ok')", 'count()');

const ACTIONS = {
  launch: 'game_launched', import: 'import_finished', backup: 'backup_finished',
  restore: 'restore_finished', game_update: 'game_update_finished',
};

/** One row per finished action, whichever it was. */
const actions = (channel, days) => Object.entries(ACTIONS)
  .map(([action, event]) => `select '${action}' as action, timestamp, properties.result as result, properties.code as code, properties.engine as engine, properties.system as system ${from(event, channel)} and ${last(days)}`)
  .join(' union all ');

const ONLY = 'Counts only people who turned reports on.';

/** `chart` is how PostHog draws it: a line per column, or a table. */
export function dashboards(channel = 'live') {
  const f = (event) => from(event, channel);
  return [
    {
      name: 'Is VNCove healthy?',
      description: `Crashes, and whether the main actions work. ${ONLY}`,
      charts: [
        {
          name: 'Sessions without a crash (%)',
          description: `Of the times VNCove was opened, how often the time before had ended normally. Near 100 is good. ${ONLY}`,
          chart: 'line',
          sql: `select toDate(timestamp) as day, ${percent("countIf(properties.result = 'normal')", 'count()')} as without_crash ${f('app_opened')} and ${last(30)} group by day order by day`,
        },
        {
          name: 'New crashes, last 14 days',
          description: `Kinds of crash that arrived for the first time in the last 14 days, newest first. ${ONLY}`,
          chart: 'table',
          sql: `select ${CRASH_KIND} as crash, min(created_at) as first_seen, count() as times, uniq(distinct_id) as installs, ${named(property('app_version'))} as versions, ${named(property('system'))} as systems ${f('crash')} group by crash having first_seen > now() - interval 14 day order by first_seen desc limit 50`,
        },
        {
          name: 'Crashes by version and system, last 30 days',
          description: `How many crash reports each version sent on each system, and from how many installs. ${ONLY}`,
          chart: 'table',
          sql: `select properties.app_version as version, properties.system as system, count() as crashes, uniq(distinct_id) as installs ${f('crash')} and ${last(30)} group by version, system order by crashes desc limit 50`,
        },
        {
          name: 'What worked (%)',
          description: `How often opening a title, importing, backing up, restoring and updating worked, for each day. A gap means nobody tried. ${ONLY}`,
          chart: 'line',
          sql: `select toDate(timestamp) as day, ${Object.keys(ACTIONS).map((action) => `${percent(`countIf(action = '${action}' and result = 'ok')`, `countIf(action = '${action}')`)} as ${action}`).join(', ')} from (${actions(channel, 30)}) group by day order by day`,
        },
        {
          name: 'Why things failed, last 30 days',
          description: `Failed actions by reason, engine and system, most common first. ${ONLY}`,
          chart: 'table',
          sql: `select action, code, engine, system, count() as failed from (${actions(channel, 30)}) where result = 'failed' group by action, code, engine, system order by failed desc limit 50`,
        },
      ],
    },
    {
      name: 'Who uses it',
      description: `How many installs there are, and on what. ${ONLY}`,
      charts: [
        {
          name: 'Active installs',
          description: `Installs that opened VNCove on each day. One person with two computers counts twice. ${ONLY}`,
          chart: 'line',
          sql: `select toDate(timestamp) as day, uniq(distinct_id) as installs ${f('app_opened')} and ${last(30)} group by day order by day`,
        },
        {
          name: 'Returning installs by week',
          description: `Installs that opened VNCove in a week, and how many of them had also opened it in an earlier week. ${ONLY}`,
          chart: 'line',
          sql: `select week, count() as active, countIf(week > first_week) as returning from (select distinct_id, toStartOfWeek(timestamp) as week ${f('app_opened')} and ${last(180)} group by distinct_id, week) as weeks join (select distinct_id, toStartOfWeek(min(timestamp)) as first_week ${f('app_opened')} and ${last(180)} group by distinct_id) as firsts on weeks.distinct_id = firsts.distinct_id group by week order by week`,
        },
        {
          name: 'Versions, last 7 days',
          description: `How many installs opened each version of VNCove. ${ONLY}`,
          chart: 'table',
          sql: `select properties.app_version as version, uniq(distinct_id) as installs ${f('app_opened')} and ${last(7)} group by version order by installs desc limit 20`,
        },
        {
          name: 'Systems, last 30 days',
          description: `How many installs run on each system, with its main version and processor. ${ONLY}`,
          chart: 'table',
          sql: `select properties.system as system, properties.system_version as system_version, properties.processor as processor, uniq(distinct_id) as installs ${f('app_opened')} and ${last(30)} group by system, system_version, processor order by installs desc limit 50`,
        },
        {
          name: 'Engines, last 30 days',
          description: `Which engines the opened titles use, by launches and by installs. ${ONLY}`,
          chart: 'table',
          sql: `select properties.engine as engine, count() as launches, uniq(distinct_id) as installs ${f('game_launched')} and ${last(30)} group by engine order by installs desc limit 20`,
        },
        {
          name: 'Features, last 30 days',
          description: `How many installs opened each part of VNCove. ${ONLY}`,
          chart: 'table',
          sql: `select properties.feature as feature, uniq(distinct_id) as installs ${f('feature_opened')} and ${last(30)} group by feature order by installs desc limit 20`,
        },
      ],
    },
    {
      name: 'Sandbox',
      description: `Whether the sandbox starts, and where people turn it off. ${ONLY}`,
      charts: [
        {
          name: 'Sandbox starts that worked (%)',
          description: `How often the sandbox started when a title was opened in it. ${ONLY}`,
          chart: 'line',
          sql: `select toDate(timestamp) as day, ${worked} as worked ${f('sandbox_started')} and ${last(30)} group by day order by day`,
        },
        {
          name: 'Failed sandbox starts, last 30 days',
          description: `By system, engine and reason, most common first. ${ONLY}`,
          chart: 'table',
          sql: `select properties.system as system, properties.system_version as system_version, properties.engine as engine, properties.code as code, count() as failed, uniq(distinct_id) as installs ${f('sandbox_started')} and properties.result = 'failed' and ${last(30)} group by system, system_version, engine, code order by failed desc limit 50`,
        },
        {
          name: 'Sandbox turned off, last 30 days',
          description: `How often people turned the sandbox off for a title, by system and engine. ${ONLY}`,
          chart: 'table',
          sql: `select properties.system as system, properties.engine as engine, count() as times, uniq(distinct_id) as installs ${f('sandbox_turned_off')} and ${last(30)} group by system, engine order by times desc limit 50`,
        },
      ],
    },
  ];
}

/** One row with how many points more of an action failed in the last day than in the 14 before. */
const jump = (event, channel, atLeast) => {
  const today = 'timestamp > now() - interval 1 day';
  const failed = "properties.result = 'failed'";
  const share = (when) => `if(countIf(${when}) = 0, 0, 100 * countIf(${when} and ${failed}) / countIf(${when}))`;
  return `select if(countIf(${today}) < ${atLeast}, 0, round(${share(today)} - ${share(`not (${today})`)}, 1)) as jump, concat(toString(countIf(${today} and ${failed})), ' of ', toString(countIf(${today})), ' failed') as last_day ${from(event, channel)} and ${last(15)}`;
};

/** Few on purpose. The free plan allows five, and PostHog mails on every check that finds something. */
export function alerts(channel = 'live') {
  return [
    {
      name: 'New kind of crash',
      description: 'Mails when a kind of crash arrives that was never seen before.',
      sql: `select count() as new_crashes, arrayStringConcat(arraySlice(groupArray(crash), 1, 5), ', ') as crashes from (select ${CRASH_KIND} as crash, min(created_at) as first_seen ${from('crash', channel)} group by crash having first_seen > now() - interval 65 minute)`,
      column: 'new_crashes', label: 'crashes', above: 0, every: 'hourly',
    },
    {
      name: 'Jump in failed launches',
      description: 'Mails when 10 points more launches failed in the last day than in the two weeks before, with at least 20 launches.',
      sql: jump('game_launched', channel, 20),
      column: 'jump', label: 'last_day', above: 10, every: 'daily',
    },
    {
      name: 'Jump in failed restores',
      description: 'Mails when 10 points more restores failed in the last day than in the two weeks before, with at least 5 restores.',
      sql: jump('restore_finished', channel, 5),
      column: 'jump', label: 'last_day', above: 10, every: 'daily',
    },
  ];
}

/** Kinds of crash in one summary. */
export const MOST_CRASHES = 50;

/** Everything the weekly summary needs. Each compares the last 7 days with the 7 before. */
export function weekly(channel = 'live') {
  const week = "if(timestamp > now() - interval 7 day, 'now', 'before')";
  return {
    sessions: `select ${week} as week, count() as sessions, countIf(properties.result = 'normal') as normal, uniq(distinct_id) as installs ${from('app_opened', channel)} and ${last(14)} group by week`,
    actions: `select ${week} as week, action, count() as tried, countIf(result = 'failed') as failed from (${actions(channel, 14)}) group by week, action order by action`,
    failures: `select action, code, engine, system, count() as failed from (${actions(channel, 7)}) where result = 'failed' group by action, code, engine, system order by failed desc limit 10`,
    sandbox: `select ${week} as week, count() as tried, countIf(properties.result = 'failed') as failed ${from('sandbox_started', channel)} and ${last(14)} group by week`,
    sandboxOff: `select ${week} as week, count() as times ${from('sandbox_turned_off', channel)} and ${last(14)} group by week`,
    crashes: `select ${CRASH_KIND} as crash, min(created_at) as first_seen, countIf(${last(7)}) as times, uniqIf(distinct_id, ${last(7)}) as installs, ${named(property('app_version'))} as versions, ${named(`concat(${property('system')}, ' ', ${property('system_version')})`)} as systems, argMax(${property('place')}, created_at) as place, substring(argMax(${property('trace')}, created_at), 1, 1000) as trace ${from('crash', channel)} group by crash having times > 0 order by times desc limit ${MOST_CRASHES}`,
    used: "select count() as events from events where timestamp > toStartOfMonth(now())",
  };
}

/** The most rows PostHog returns. */
export const MOST_REQUESTS = 50_000;

/** Only a random number is an install number. */
const ASKED = "event = 'deletion_requested' and match(distinct_id, '^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$')";
const PEOPLE = '(select distinct_id from person_distinct_ids)';

/** Installs that asked to be deleted, oldest first. VNCove's request makes PostHog keep a person, and
 *  only people can be deleted. */
export const DELETIONS = `select distinct_id from events where ${ASKED} and distinct_id in ${PEOPLE} group by distinct_id order by min(created_at) limit ${MOST_REQUESTS}`;

/** Requests without a person: made up, or deleted while the events still wait for it. */
export const UNMATCHED = `select distinct_id, countIf(event != 'deletion_requested') as other_events from events where distinct_id in (select distinct_id from events where ${ASKED}) and distinct_id not in ${PEOPLE} group by distinct_id order by other_events > 0 desc, min(created_at) limit ${MOST_REQUESTS}`;

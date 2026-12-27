// Talks to PostHog's API. The key is read from this Mac's Keychain when it is needed, and is never
// printed, written to a file or put on a command line.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const KEYCHAIN_SERVICE = 'vncove-posthog';
/** Can change settings, dashboards and alerts. Only needed while `setup.mjs` runs. */
export const SETUP_KEY = 'setup-key';
/** Can run queries, read the project's settings and delete an install's data. */
export const WEEKLY_KEY = 'weekly-key';

const API = 'https://eu.posthog.com';

/** Account details, counts and drafts. Outside the repository, which is public.
 *  `VNCOVE_TELEMETRY_STATE` names another folder. */
export function stateFolder() {
  return process.env.VNCOVE_TELEMETRY_STATE ?? join(homedir(), '.vncove-telemetry');
}

export function readState(name, fallback) {
  const file = join(stateFolder(), name);
  return existsSync(file) ? JSON.parse(readFileSync(file, 'utf8')) : fallback;
}

export function writeState(name, text) {
  const file = join(stateFolder(), name);
  mkdirSync(join(file, '..'), { recursive: true, mode: 0o700 });
  writeFileSync(file, typeof text === 'string' ? text : `${JSON.stringify(text, null, 2)}\n`, { mode: 0o600 });
  return file;
}

function readKey(account) {
  try {
    const args = ['find-generic-password', '-s', KEYCHAIN_SERVICE, '-a', account, '-w'];
    return execFileSync('/usr/bin/security', args, { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  } catch {
    throw new Error(`There is no “${account}” in the Keychain under “${KEYCHAIN_SERVICE}”. See docs/TELEMETRY.md.`);
  }
}

/** A stand-in for PostHog on this computer, for tests. It gets a made-up key, never the real one. */
function standIn() {
  const url = process.env.VNCOVE_POSTHOG_STAND_IN;
  if (url && !/^http:\/\/127\.0\.0\.1:\d+$/.test(url)) throw new Error('A stand-in has to be on this computer.');
  return url;
}

export class PostHog {
  #key;

  constructor(account) {
    this.api = standIn() ?? API;
    this.#key = standIn() ? 'phx_stand_in' : readKey(account);
    const { organization, project } = readState('project.json', {});
    if (!organization || !project) throw new Error(`Put {"organization": "…", "project": 1} into ${join(stateFolder(), 'project.json')} first.`);
    this.organization = organization;
    this.project = project;
  }

  /** `path` is below the project unless it starts with `/api/`. */
  async call(method, path, body) {
    const url = `${this.api}${path.startsWith('/api/') ? path : `/api/projects/${this.project}/${path}`}`;
    for (let attempt = 1; ; attempt += 1) {
      const answer = await fetch(url, {
        method,
        headers: {
          Authorization: `Bearer ${this.#key}`,
          'User-Agent': 'vncove-telemetry-scripts',
          ...(body && { 'Content-Type': 'application/json' }),
        },
        body: body && JSON.stringify(body),
        redirect: 'error',
        signal: AbortSignal.timeout(60_000),
      });
      const busy = answer.status === 429 || (answer.status >= 500 && method === 'GET');
      if (busy && attempt < 4) {
        const wait = Number(answer.headers.get('retry-after')) || 2 ** attempt;
        await new Promise((done) => setTimeout(done, Math.min(wait, 60) * 1000));
        continue;
      }
      const text = await answer.text();
      if (!answer.ok) throw new Error(`${method} ${path}: PostHog answered ${answer.status}. ${text.slice(0, 300)}`);
      return text ? JSON.parse(text) : null;
    }
  }

  async all(path) {
    const found = [];
    for (let offset = 0; ; offset += 100) {
      const page = await this.call('GET', `${path}${path.includes('?') ? '&' : '?'}limit=100&offset=${offset}`);
      found.push(...page.results);
      if (!page.next || page.results.length === 0) return found;
    }
  }

  /** The rows of a query as objects. */
  async query(sql) {
    const { columns, results } = await this.call('POST', 'query/', { query: { kind: 'HogQLQuery', query: sql } });
    return results.map((row) => Object.fromEntries(columns.map((column, at) => [column, row[at]])));
  }

  projectSettings() {
    return `/api/organizations/${this.organization}/projects/${this.project}/`;
  }
}

/** Runs a script's `main`, and says what went wrong in one line. */
export async function run(url, main) {
  if (process.argv[1] !== fileURLToPath(url)) return;
  try {
    await main(process.argv.slice(2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}

import type { RouteMap } from '../types';
import { abbreviates } from './artClassify';

const ROUTE_TOKEN_STOP = new Set([
  'route',
  'sel',
  'end',
  'the',
  'and',
  'day',
  'days',
  'label',
  'scene',
  'true',
  'false',
  'none',
]);

function addProgressToken(out: Set<string>, part: string) {
  const p = part.toLowerCase();
  if (p.length < 3 || ROUTE_TOKEN_STOP.has(p)) return;
  if (/^\d+$/.test(p)) return;
  out.add(p);
}

/**
 * The words of the cast's names and their short forms. A label naming someone says who is in
 * a scene, not which of their scenes it is, so these never unlock art.
 */
export function castWords(names: string[]): Set<string> {
  const out = new Set<string>();
  for (const name of names) {
    for (const word of name.toLowerCase().split(/\s+/)) {
      if (/['’]s$/.test(word)) continue;
      const key = word.replace(/[^a-z0-9]/g, '');
      if (key.length < 3 || ROUTE_TOKEN_STOP.has(key)) continue;
      out.add(key);
      for (const length of [3, 4]) {
        const code = key.slice(0, length);
        if (abbreviates(code, key)) out.add(code);
      }
    }
  }
  return out;
}

/** Words that may stand between a name and its number: `mordan bad end 2` is Mordan's second. */
const BEFORE_NUMBER = '(?:ending|end|bad|good|true)*';

/** Add a word, with its number when `text` numbers it: `step 2` is `step#2`. */
function addWord(out: Set<string>, word: string, text: string) {
  const squashed = text.toLowerCase().replace(/[^a-z0-9]/g, '');
  const numbers = /^[a-z]+$/.test(word) ? [...squashed.matchAll(new RegExp(`${word}${BEFORE_NUMBER}(\\d+)`, 'g'))] : [];
  if (numbers.length === 0) addProgressToken(out, word);
  else if (!ROUTE_TOKEN_STOP.has(word)) for (const [, number] of numbers) addProgressToken(out, `${word}#${number}`);
}

/**
 * Scene stems from a Ren'Py seen label — not cast identity (that stays route-based).
 * Nothing is cut off the front of a word: with a name gone, `vandrelend1` would read as
 * `end1` and match every ending.
 */
export function tokensFromSeenKey(key: string, cast: Set<string>, out: Set<string> = new Set()): Set<string> {
  const raw = key.toLowerCase();
  const consider = (part: string) => {
    const cleaned = part.replace(/[^a-z0-9]/g, '');
    if (!cleaned || cast.has(cleaned)) return;
    addWord(out, cleaned, raw);
  };
  for (const part of raw.split(/[^a-z0-9]+/)) consider(part);
  for (const part of raw.split(/(?<=[a-z])(?=\d)|(?<=\d)(?=[a-z])/)) consider(part);
  return out;
}

/** Soft-unlock tokens from route progress + raw seen label keys. */
export function tokensFromRouteProgress(map: RouteMap | null, castNames: string[] = []): Set<string> {
  const out = new Set<string>();
  if (!map?.progress_found) return out;
  for (const r of map.routes || []) {
    if (!(r.finished || (r.seen_labels ?? 0) > 0)) continue;
    const route = `${r.name} ${r.key}`.toLowerCase();
    for (const part of route.split(/[^a-z0-9]+/)) addWord(out, part, route);
  }
  const cast = castWords([...castNames, ...(map.routes || []).map((route) => route.name)]);
  for (const key of map.seen_keys || []) {
    tokensFromSeenKey(key, cast, out);
  }
  return out;
}

/** True when `hay` has the token, and no other number where the token's number would be. */
function hayHasToken(hay: string, token: string): boolean {
  const [word, number] = token.split('#');
  if (word.length < 4) return false;
  for (let at = hay.indexOf(word); at >= 0; at = hay.indexOf(word, at + 1)) {
    const rest = hay.slice(at + word.length);
    if (number !== undefined) {
      // `mordan#1` is not `mordanend2` or `mordan bad end 2` either.
      const next = rest.match(/^(?:[^a-z0-9]|ending|end|bad|good|true)*(\d+)/);
      if (!next || Number(next[1]) === Number(number)) return true;
    } else if (!(/\d$/.test(word) && /^\d/.test(rest))) {
      return true;
    }
  }
  return false;
}

export function hayMatchesTokens(hay: string, tokens: Set<string>): boolean {
  if (!hay || tokens.size === 0) return false;
  const h = hay.toLowerCase();
  for (const t of tokens) {
    if (hayHasToken(h, t)) return true;
  }
  return false;
}

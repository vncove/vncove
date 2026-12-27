import { describe, expect, it } from 'vitest';
import { castWords, hayMatchesTokens, tokensFromRouteProgress, tokensFromSeenKey } from './artSoftUnlock';
import type { RouteMap } from '../types';

const read = (label: string, cast: string[] = []) => tokensFromSeenKey(label, castWords(cast));

describe('artSoftUnlock', () => {
  it('leaves a name glued to a scene word where it is', () => {
    const tokens = read('pellantern_d21', ['Pellam']);
    expect(tokens.has('pellantern')).toBe(true);
    expect(tokens.has('lantern')).toBe(false);
    expect(tokens.has('pellam')).toBe(false);
    expect(tokens.has('pel')).toBe(false);
  });

  it('does not treat intro cast labels as unlocking all cast art', () => {
    const tokens = read('Intro_Rooftop_Pellam', ['Pellam Vale']);
    expect(tokens.has('pellam')).toBe(false);
    expect(tokens.has('rooftop')).toBe(true);
  });

  it('matches scene packs from playthrough labels', () => {
    const map: RouteMap = {
      shape: 'selector',
      routes: [{ key: 'common', name: 'Common route', ending_type: 'other', confidence: 'medium', reason: '', labels: 10, word_count: 1, suggested: true, seen_labels: 1, finished: true }],
      decisions: [],
      notes: [],
      stats: {
        script_files: 1,
        labels: 1,
        story_labels: 1,
        menus: 0,
        choices: 0,
        endings: 0,
        flavour_menus: 0,
      },
      progress_found: true,
      seen_keys: ['pel_lantern2_d14', 'pel_orchard_a', 'Kayaking'],
    };
    const tokens = tokensFromRouteProgress(map, ['Pellam']);
    expect(hayMatchesTokens('Pellam Lantern2', tokens)).toBe(true);
    expect(hayMatchesTokens('art/character/pel/Special/Pellam_Lantern2', tokens)).toBe(true);
    expect(hayMatchesTokens('Pellam Orchard A', tokens)).toBe(true);
    expect(hayMatchesTokens('Kayaking', tokens)).toBe(true);
    // Unseen packs stay locked
    expect(hayMatchesTokens('Pellam Harbor', tokens)).toBe(false);
    expect(hayMatchesTokens('Pellam Lantern3', tokens)).toBe(false);
  });

  it('keeps every other ending hidden after one numbered ending', () => {
    const tokens = read('zorbleend1', ['Zorble', 'Mordan']);
    expect(hayMatchesTokens('images cg zorbleend1', tokens)).toBe(true);
    for (const other of ['cg zorbleend2', 'cg zorbleend 2', 'cg zorbleend10', 'cg mordanend1', 'cg badend1', 'cg normalend']) {
      expect(hayMatchesTokens(other, tokens), other).toBe(false);
    }
  });

  it('keeps a numbered route from unlocking the same name numbered differently', () => {
    const map = {
      progress_found: true,
      routes: [{ key: 'end:zorble1', name: 'Zorble 1', seen_labels: 1, finished: false }],
      seen_keys: ['zorbleend1'],
    } as unknown as RouteMap;
    const tokens = tokensFromRouteProgress(map, ['Zorble']);
    expect(hayMatchesTokens('cg zorbleend1', tokens)).toBe(true);
    expect(hayMatchesTokens('cg zorble picnic', tokens)).toBe(true);
    expect(hayMatchesTokens('cg zorbleend2', tokens)).toBe(false);
    expect(hayMatchesTokens('cg zorble 2', tokens)).toBe(false);
  });

  // The app names a route after its ending label: `Vandrel end 1` for `vandrel_end1`.
  it('keeps the other ending hidden with the route names the app gives', () => {
    for (const stem of ['vandrel', 'good']) {
      const map = {
        progress_found: true,
        routes: [{ key: `end:${stem}_end1`, name: `${stem[0].toUpperCase()}${stem.slice(1)} end 1`, seen_labels: 1, finished: true }],
        seen_keys: [`${stem}_end1`],
      } as unknown as RouteMap;
      const tokens = tokensFromRouteProgress(map, ['Vandrel']);
      expect(hayMatchesTokens(`cg ${stem}_end1`, tokens), stem).toBe(true);
      for (const other of [`cg ${stem}_end2`, `cg ${stem}end2`, `cg ${stem} end 2`]) {
        expect(hayMatchesTokens(other, tokens), other).toBe(false);
      }
    }
  });

  it('keeps later steps hidden after one numbered step', () => {
    for (const label of ['zorble_step2', 'zorblestep2', 'step2_beach', 'step_2_beach']) {
      const tokens = read(label, ['Zorble']);
      for (const later of ['cg step3', 'cg step 3', 'cg zorble step3', 'cg zorblestep3', 'step_3/01', 'cg step20']) {
        expect(hayMatchesTokens(later, tokens), `${label} → ${later}`).toBe(false);
      }
    }
    const tokens = read('step2_beach', ['Zorble']);
    expect(hayMatchesTokens('cg step2', tokens)).toBe(true);
    expect(hayMatchesTokens('cg step 02', tokens)).toBe(true);
  });

  it('keeps cast names and their short forms out of what a label unlocks', () => {
    const cast = castWords(['Zorble', "Dorian's Mom"]);
    expect([...cast]).toEqual(['zorble', 'zor', 'zorb', 'mom']);
    expect(tokensFromSeenKey('zorb_mom_lantern', cast)).toEqual(new Set(['lantern', 'zorbmomlantern']));
  });
});

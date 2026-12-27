import { describe, expect, it } from 'vitest';
import { spoilerLevels, useUiPrefsStore } from './uiPrefsStore';

describe('saved spoiler preferences', () => {
  it.each([
    ['legacy settings', {}, { covers: true, cast: true }],
    ['strict', { spoilerAccess: {} }, {}],
    ['custom', { spoilerAccess: { covers: false, music: true } }, { music: true }],
    ['light', { spoilerAccess: spoilerLevels.Light }, spoilerLevels.Light],
  ] as const)('restores %s on startup', async (_, state, expected) => {
    localStorage.setItem('vncove-ui-prefs', JSON.stringify({ state, version: 0 }));
    await useUiPrefsStore.persist.rehydrate();
    expect(useUiPrefsStore.getState().spoilerAccess).toEqual(expected);
  });
});

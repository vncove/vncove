import { describe, expect, it } from 'vitest';
import { useUiPrefsStore } from './uiPrefsStore';

describe('spoiler preference migration', () => {
  const initial = useUiPrefsStore.getInitialState();
  const restore = (saved: unknown) =>
    useUiPrefsStore.persist.getOptions().merge!(saved, initial).spoilerAccess;

  it('shows posters and the encounter-filtered cast for new and existing profiles', () => {
    expect(initial.spoilerAccess).toEqual({ covers: true, cast: true });
    expect(restore({ hasCompletedSetup: true })).toEqual({ covers: true, cast: true });
  });

  it('preserves strict and custom choices and requires explicit boolean consent', () => {
    expect(restore({ spoilerAccess: {} })).toEqual({});
    expect(restore({ spoilerAccess: { covers: true } })).toEqual({ covers: true, cast: true });
    expect(restore({ spoilerVersion: 2, spoilerAccess: { covers: true } })).toEqual({ covers: true });
    expect(restore({ spoilerAccess: { covers: false, music: true, routes: 'true', art: 1 } }))
      .toEqual({ music: true });
  });
});

it('starts with Help closed, even if it was open when the app closed', () => {
  const initial = useUiPrefsStore.getInitialState();
  const restored = useUiPrefsStore.persist.getOptions().merge!({ hasCompletedSetup: true, isHelpModalOpen: true }, initial);
  expect(restored.isHelpModalOpen).toBe(false);
});
